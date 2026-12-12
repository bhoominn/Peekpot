//! The rule: every sample lands in exactly one bucket. Numbers match the README.

pub const TICK: f64 = 15.0; // seconds between samples
pub const ACTIVE: f64 = 60.0; // keyboard or mouse in the last minute: you're doing something
pub const AWAY_AFTER: f64 = 5.0 * 60.0; // default: no input for 5 minutes is away, counted from your last input (see settings)
pub const QUIET_TURN: f64 = 5.0 * 60.0; // a running turn whose log goes quiet for 5 minutes stops counting
pub const COMMAND_PROMPT: f64 = 5.0; // a shell command that hasn't started 5 s after the call is waiting for approval
pub const QUICK_TOOL_PROMPT: f64 = 15.0; // a file read or edit still pending after 15 s is waiting for approval
pub const LONGEST_WAIT: f64 = 30.0 * 60.0; // a prompt left unanswered for 30 minutes stops counting
pub const DAY_START_HOUR: i64 = 5; // default: a day runs 5 AM to 5 AM, so a late night counts toward the day it started

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Bucket {
    Watching,
    Waiting,
    Alongside,
    Solo,
    Away,
}

impl Bucket {
    pub const ALL: [Bucket; 5] = [Bucket::Watching, Bucket::Waiting, Bucket::Alongside, Bucket::Solo, Bucket::Away];

    /// The key used in history.json.
    pub fn key(self) -> &'static str {
        match self {
            Bucket::Watching => "watching",
            Bucket::Waiting => "waiting",
            Bucket::Alongside => "alongside",
            Bucket::Solo => "solo",
            Bucket::Away => "away",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Bucket::Watching => "Watching the agent",
            Bucket::Waiting => "Waiting on you",
            Bucket::Alongside => "Working alongside",
            Bucket::Solo => "Working solo",
            Bucket::Away => "Away",
        }
    }
}

/// Every sample goes to exactly one bucket.
pub fn classify(locked: bool, idle: f64, agent_running: bool, agent_waiting: bool, in_agent_app: bool) -> Bucket {
    classify_with(crate::settings::away_after(), locked, idle, agent_running, agent_waiting, in_agent_app)
}

/// `away_after`: seconds without input before you count as away.
pub fn classify_with(away_after: f64, locked: bool, idle: f64, agent_running: bool, agent_waiting: bool, in_agent_app: bool) -> Bucket {
    if locked || idle >= away_after {
        return Bucket::Away;
    }
    if agent_waiting {
        return Bucket::Waiting; // an agent has stopped to ask you something
    }
    if !agent_running {
        return Bucket::Solo;
    }
    if idle < ACTIVE && !in_agent_app {
        return Bucket::Alongside;
    }
    Bucket::Watching // an agent is running and you're idle, or you're in the app it runs in
}

/// Seconds since the Unix epoch.
pub fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn away_comes_first() {
        assert_eq!(classify(true, 0.0, true, true, true), Bucket::Away);
        assert_eq!(classify(false, 300.0, true, true, true), Bucket::Away);
        assert_eq!(classify(false, 299.0, false, false, false), Bucket::Solo);
    }

    #[test]
    fn away_threshold_is_adjustable() {
        assert_eq!(classify_with(180.0, false, 200.0, false, false, false), Bucket::Away);
        assert_eq!(classify_with(600.0, false, 400.0, false, false, false), Bucket::Solo);
    }

    #[test]
    fn waiting_beats_running() {
        assert_eq!(classify(false, 1.0, true, true, false), Bucket::Waiting);
        assert_eq!(classify(false, 1.0, false, true, false), Bucket::Waiting);
    }

    #[test]
    fn watching_vs_alongside() {
        // typing in another app while an agent runs
        assert_eq!(classify(false, 10.0, true, false, false), Bucket::Alongside);
        // typing in the agent's own app
        assert_eq!(classify(false, 10.0, true, false, true), Bucket::Watching);
        // idle for over a minute
        assert_eq!(classify(false, 61.0, true, false, false), Bucket::Watching);
        // no agent
        assert_eq!(classify(false, 10.0, false, false, false), Bucket::Solo);
    }
}
