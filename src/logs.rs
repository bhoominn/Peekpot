//! Is an agent running, or waiting on you? Read the session logs Claude Code and Codex already write:
//! %USERPROFILE%\.claude\projects\**\*.jsonl and %USERPROFILE%\.codex\sessions\**\*.jsonl.

use crate::procs::{self, Processes};
use crate::rule::*;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Where a session's latest turn stands, read from the end of its log.
#[derive(Clone, Debug)]
pub enum TurnState {
    Done,
    /// The model is working, or a tool is running.
    Busy,
    /// A tool call that hasn't returned yet.
    Tool { name: String, since: f64, cwd: String },
}

#[derive(Clone, Debug)]
pub struct Turn {
    pub agent: &'static str,
    pub log: String,
    pub waiting: bool,
}

pub struct AgentLogs {
    seen: HashMap<String, (f64, TurnState)>,
    home: PathBuf,
}

impl AgentLogs {
    pub fn new() -> AgentLogs {
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
        AgentLogs { seen: HashMap::new(), home }
    }

    /// Sessions with a turn in progress right now, each running or waiting on you.
    pub fn turns(&mut self, now: f64, processes: &Processes) -> Vec<Turn> {
        let mut out = Vec::new();
        let cfg = crate::settings::get();
        for (agent, root, claude) in [("Claude Code", [".claude", "projects"], true), ("Codex", [".codex", "sessions"], false)] {
            if (claude && !cfg.track_claude) || (!claude && !cfg.track_codex) {
                continue;
            }
            let mut logs: Vec<(String, f64)> = recent_logs(&self.home.join(root[0]).join(root[1]), claude, now).into_iter().collect();
            logs.sort_by(|a, b| a.0.cmp(&b.0));
            for (log, last_write) in logs {
                let quiet = now - last_write >= QUIET_TURN;
                match self.state(&log, claude) {
                    TurnState::Done => continue,
                    TurnState::Busy => {
                        if !quiet {
                            out.push(Turn { agent, log, waiting: false });
                        }
                    }
                    TurnState::Tool { name, since, cwd } => {
                        if waits_on_you(&name, since, &cwd, now, processes) {
                            if now - since < LONGEST_WAIT {
                                out.push(Turn { agent, log, waiting: true });
                            }
                        } else if !quiet {
                            out.push(Turn { agent, log, waiting: false });
                        }
                    }
                }
            }
        }
        out
    }

    /// Looks back from the end of the log for the last line that starts, continues or ends a turn.
    fn state(&mut self, path: &str, claude: bool) -> TurnState {
        let Some(m) = mtime(Path::new(path)) else { return TurnState::Done };
        if let Some((seen_m, s)) = self.seen.get(path) {
            if *seen_m == m {
                return s.clone();
            }
        }
        let lines = tail(Path::new(path), 256 * 1024);
        // No marker in the last 256 KB: a turn is busy writing large tool output.
        let mut result = if lines.is_empty() { TurnState::Done } else { TurnState::Busy };
        for line in lines.iter().rev() {
            let marker = if claude { claude_marker(line) } else { codex_marker(line) };
            if let Some(r) = marker {
                result = r;
                break;
            }
        }
        self.seen.insert(path.to_string(), (m, result.clone()));
        result
    }
}

/// A tool call that hasn't come back is waiting on you when it asks you a question, when a tool that
/// finishes in a moment (reading or editing a file) is still pending, or when a shell command hasn't
/// started yet. A running command shows up as a new process of the session's claude process; a
/// permission prompt doesn't. Anything else (subagents, MCP tools, web fetches) counts as running.
pub fn waits_on_you(tool: &str, since: f64, cwd: &str, now: f64, processes: &Processes) -> bool {
    let age = now - since;
    if ["AskUserQuestion", "ExitPlanMode"].contains(&tool) {
        return true;
    }
    if ["Read", "Write", "Edit", "MultiEdit", "NotebookEdit", "TodoWrite"].contains(&tool) {
        return age > QUICK_TOOL_PROMPT;
    }
    if !(tool == "Bash" || tool == "PowerShell") || age <= COMMAND_PROMPT {
        return false;
    }
    let all = &processes.claude;
    let want = procs::normalize_path(cwd);
    // the session's own claude process, by folder
    let owners: Vec<u32> = all
        .iter()
        .copied()
        .filter(|&p| procs::working_directory(p).map(|d| procs::normalize_path(&d)) == Some(want.clone()))
        .collect();
    let candidates = if owners.is_empty() { all.clone() } else { owners };
    !candidates.iter().any(|&p| processes.has_child(p, since - 2.0))
}

fn mtime(p: &Path) -> Option<f64> {
    let t = std::fs::metadata(p).ok()?.modified().ok()?;
    t.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs_f64())
}

/// Logs written in the last 30 minutes, with their last write. Claude Code keeps a session's subagents
/// in <session>\subagents\, so their writes keep the parent session's turn alive.
fn recent_logs(root: &Path, claude: bool, now: f64) -> HashMap<String, f64> {
    let mut logs: HashMap<String, f64> = HashMap::new();
    let mut stack = vec![root.to_path_buf()];
    let horizon = QUIET_TURN.max(LONGEST_WAIT);
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "tool-results" {
                continue;
            }
            let path = entry.path();
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            // the directory listing already carries the write time on Windows, so this costs no extra syscall
            let Some(m) = entry.metadata().ok().and_then(|md| md.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs_f64()) else { continue };
            if now - m >= horizon {
                continue;
            }
            let mut log = path.to_string_lossy().to_string();
            if claude {
                for sep in ["\\subagents\\", "/subagents/"] {
                    if let Some(i) = log.find(sep) {
                        log = format!("{}.jsonl", &log[..i]);
                        break;
                    }
                }
            }
            let e = logs.entry(log).or_insert(0.0);
            *e = e.max(m);
        }
    }
    logs
}

fn tail(path: &Path, bytes: u64) -> Vec<String> {
    let Ok(mut f) = std::fs::File::open(path) else { return vec![] };
    let Ok(end) = f.seek(SeekFrom::End(0)) else { return vec![] };
    let start = end.saturating_sub(bytes);
    if f.seek(SeekFrom::Start(start)).is_err() {
        return vec![];
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return vec![];
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<String> = text.split('\n').filter(|l| !l.is_empty()).map(|l| l.trim_end_matches('\r').to_string()).collect();
    if start > 0 && !lines.is_empty() {
        lines.remove(0); // cut mid-line
    }
    lines
}

fn parse_stamp(s: &str) -> Option<f64> {
    chrono::DateTime::parse_from_rfc3339(s).ok().map(|t| t.timestamp_millis() as f64 / 1000.0)
}

/// Claude Code: your prompt or a tool result means the model is working, and a reply that stops for a
/// tool call means the tool runs next (or asks you first). A finished reply, the stop hook summary or an
/// interrupt ends the turn.
pub fn claude_marker(line: &str) -> Option<TurnState> {
    if !(line.contains("\"type\":\"user\"") || line.contains("\"type\":\"assistant\"") || line.contains("\"type\":\"system\"")) {
        return None;
    }
    let o: Value = serde_json::from_str(line).ok()?;
    if o.get("isSidechain").and_then(Value::as_bool) == Some(true) || o.get("isMeta").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let message = o.get("message");
    match o.get("type").and_then(Value::as_str) {
        Some("assistant") => {
            let Some(stop) = message.and_then(|m| m.get("stop_reason")).and_then(Value::as_str) else {
                return Some(TurnState::Busy); // still streaming
            };
            if stop != "tool_use" {
                return Some(TurnState::Done);
            }
            let call = message
                .and_then(|m| m.get("content"))
                .and_then(Value::as_array)
                .and_then(|c| c.iter().rev().find(|x| x.get("type").and_then(Value::as_str) == Some("tool_use")));
            let name = call.and_then(|c| c.get("name")).and_then(Value::as_str);
            let at = o.get("timestamp").and_then(Value::as_str).and_then(parse_stamp);
            let cwd = o.get("cwd").and_then(Value::as_str);
            match (name, at, cwd) {
                (Some(n), Some(a), Some(c)) => Some(TurnState::Tool { name: n.to_string(), since: a, cwd: c.to_string() }),
                _ => Some(TurnState::Busy),
            }
        }
        Some("user") => {
            let content = message.and_then(|m| m.get("content"));
            let texts: Vec<&str> = match content {
                Some(Value::String(s)) => vec![s.as_str()],
                Some(Value::Array(a)) => a.iter().filter_map(|x| x.get("text").and_then(Value::as_str)).collect(),
                _ => vec![],
            };
            let not_a_turn = ["[Request interrupted", "<local-command", "<command-name>", "<command-message>"];
            if texts.iter().any(|t| not_a_turn.iter().any(|p| t.starts_with(p))) {
                Some(TurnState::Done)
            } else {
                Some(TurnState::Busy)
            }
        }
        Some("system") => (o.get("subtype").and_then(Value::as_str) == Some("stop_hook_summary")).then_some(TurnState::Done),
        _ => None,
    }
}

/// Codex marks every turn with task_started and task_complete (or turn_aborted).
pub fn codex_marker(line: &str) -> Option<TurnState> {
    if !line.contains("\"event_msg\"") {
        return None;
    }
    let o: Value = serde_json::from_str(line).ok()?;
    if o.get("type").and_then(Value::as_str) != Some("event_msg") {
        return None;
    }
    match o.get("payload")?.get("type")?.as_str()? {
        "task_started" | "turn_started" => Some(TurnState::Busy),
        "task_complete" | "turn_complete" | "turn_aborted" => Some(TurnState::Done),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_turn_markers() {
        let prompt = r#"{"type":"user","message":{"role":"user","content":"fix it"},"timestamp":"2026-12-10T10:00:00.000Z"}"#;
        assert!(matches!(claude_marker(prompt), Some(TurnState::Busy)));
        let interrupted = r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user]"}]}}"#;
        assert!(matches!(claude_marker(interrupted), Some(TurnState::Done)));
        let finished = r#"{"type":"assistant","message":{"stop_reason":"end_turn","content":[]}}"#;
        assert!(matches!(claude_marker(finished), Some(TurnState::Done)));
        let tool = r#"{"type":"assistant","timestamp":"2026-12-10T10:00:00.500Z","cwd":"D:\\x","message":{"stop_reason":"tool_use","content":[{"type":"text","text":"ok"},{"type":"tool_use","name":"Bash"}]}}"#;
        match claude_marker(tool) {
            Some(TurnState::Tool { name, cwd, .. }) => {
                assert_eq!(name, "Bash");
                assert_eq!(cwd, "D:\\x");
            }
            other => panic!("{other:?}"),
        }
        let side = r#"{"type":"assistant","isSidechain":true,"message":{"stop_reason":"end_turn"}}"#;
        assert!(claude_marker(side).is_none());
    }

    #[test]
    fn codex_turn_markers() {
        let s = r#"{"type":"event_msg","payload":{"type":"task_started"}}"#;
        let c = r#"{"type":"event_msg","payload":{"type":"task_complete"}}"#;
        assert!(matches!(codex_marker(s), Some(TurnState::Busy)));
        assert!(matches!(codex_marker(c), Some(TurnState::Done)));
        assert!(codex_marker(r#"{"type":"response_item"}"#).is_none());
    }
}
