//! One sample: what the agents, the keyboard and mouse, and the front window say right now.

use crate::logs::{AgentLogs, Turn};
use crate::procs::Processes;
use crate::rule::*;
use crate::sys;

/// Set when the screen turns off (counts like a lock). Read by the sampling thread.
pub static DISPLAY_OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[derive(Clone)]
pub struct Sample {
    pub turns: Vec<Turn>,
    pub idle: f64,
    pub locked: bool,
    pub front: String,
    pub in_agent_app: bool,
    pub bucket: Bucket,
}

impl Default for Sample {
    fn default() -> Sample {
        Sample { turns: vec![], idle: 0.0, locked: false, front: String::new(), in_agent_app: false, bucket: Bucket::Away }
    }
}

impl Sample {
    pub fn running(&self) -> Vec<&Turn> {
        self.turns.iter().filter(|t| !t.waiting).collect()
    }
    pub fn waiting(&self) -> Vec<&Turn> {
        self.turns.iter().filter(|t| t.waiting).collect()
    }

    /// `display_off`: the screen was turned off, which counts like a lock.
    pub fn take(logs: &mut AgentLogs, now: f64, display_off: bool) -> Sample {
        let processes = Processes::snapshot();
        let turns = logs.turns(now, &processes);
        let idle = sys::idle_seconds();
        let locked = sys::screen_locked() || display_off;
        let fg = sys::foreground_pid();
        let front = fg
            .and_then(|p| processes.name_of(p))
            .map(|n| n.trim_end_matches(".exe").to_string())
            .unwrap_or_else(|| "?".into());
        let mut in_agent_app = false;
        if !turns.is_empty() {
            if let Some(p) = fg {
                in_agent_app = processes.agent_apps().contains(p, &processes);
            }
        }
        let mut s = Sample { turns, idle, locked, front, in_agent_app, bucket: Bucket::Away };
        s.bucket = classify(s.locked, s.idle, !s.running().is_empty(), !s.waiting().is_empty(), s.in_agent_app);
        s
    }

    pub fn names(turns: &[&Turn]) -> Vec<&'static str> {
        let mut n: Vec<&'static str> = turns.iter().map(|t| t.agent).collect();
        n.sort();
        n.dedup();
        n
    }

    /// "Claude Code is", "Claude Code and Codex are"
    pub fn who(turns: &[&Turn]) -> String {
        let n = Sample::names(turns);
        format!("{} {}", n.join(" and "), if n.len() > 1 { "are" } else { "is" })
    }

    pub fn status(&self) -> String {
        let (running, waiting) = (self.running(), self.waiting());
        if !waiting.is_empty() {
            let who = Sample::who(&waiting);
            return if self.bucket == Bucket::Away { format!("{who} waiting on you · you’re away") } else { format!("{who} waiting on you") };
        }
        if running.is_empty() {
            return "No agent running".into();
        }
        let who = Sample::who(&running);
        match self.bucket {
            Bucket::Watching => format!("{who} running · you’re watching"),
            Bucket::Alongside => format!("{who} running · you’re working alongside"),
            _ => format!("{who} running · you’re away"),
        }
    }
}
