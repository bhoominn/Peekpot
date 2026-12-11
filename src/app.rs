//! The app's state: one sample every 15 seconds, recorded into today's history.

use crate::logs::AgentLogs;
use crate::render::View;
use crate::rule::*;
use crate::sample::Sample;
use crate::store::{self, duration, Store};
use crate::sys;

pub struct App {
    pub logs: AgentLogs,
    pub store: Store,
    pub sample: Sample,
    pub keep_awake: bool,
    pub display_off: bool,
    trace: bool,
    last_tick: f64,
    awake_held: bool,
    // A quiet stretch that reaches 5 minutes is Away from its start, so remember what it was credited as.
    quiet_since: f64,
    quiet_ledger: Vec<(String, Bucket, i64)>,
}

fn settings_path() -> std::path::PathBuf {
    store::data_dir().join("settings.json")
}

fn load_keep_awake() -> bool {
    std::fs::read(settings_path())
        .ok()
        .and_then(|d| serde_json::from_slice::<serde_json::Value>(&d).ok())
        .and_then(|v| v.get("keepAwake").and_then(|b| b.as_bool()))
        .unwrap_or(true) // on unless you turn it off
}

impl App {
    pub fn new(trace: bool) -> App {
        App {
            logs: AgentLogs::new(),
            store: Store::load(),
            sample: Sample::default(),
            keep_awake: load_keep_awake(),
            display_off: false,
            trace,
            last_tick: now(),
            awake_held: false,
            quiet_since: f64::NEG_INFINITY,
            quiet_ledger: vec![],
        }
    }

    pub fn set_keep_awake(&mut self, on: bool) {
        self.keep_awake = on;
        let _ = std::fs::create_dir_all(store::data_dir());
        let _ = std::fs::write(settings_path(), format!("{{\"keepAwake\": {on}}}"));
        self.hold_awake();
    }

    pub fn running(&self) -> bool {
        !self.sample.running().is_empty()
    }

    pub fn tick(&mut self) {
        let t = now();
        let secs = (t - self.last_tick).min(2.0 * TICK).round() as i64; // don't count time the PC was asleep
        self.last_tick = t;
        self.sample = Sample::take(&mut self.logs, t, self.display_off);
        self.record(secs, t);
        self.hold_awake();
        if self.trace {
            let s = &self.sample;
            let agents = if s.turns.is_empty() {
                "none".to_string()
            } else {
                s.turns.iter().map(|t| format!("{}{}", t.agent, if t.waiting { " (waiting)" } else { "" })).collect::<Vec<_>>().join(", ")
            };
            println!(
                "{}  {:<9} +{}s  agents: {}  idle: {}s  front: {}{}{}",
                store::local(t).format("%H:%M:%S"),
                s.bucket.key(),
                secs,
                agents,
                s.idle as i64,
                s.front,
                if s.in_agent_app { " (agent's app)" } else { "" },
                if s.locked { "  locked" } else { "" }
            );
        }
    }

    fn record(&mut self, secs: i64, t: f64) {
        let last_input = t - self.sample.idle;
        if last_input - self.quiet_since > 1.0 {
            self.quiet_since = last_input;
            self.quiet_ledger.clear();
        }
        if secs <= 0 {
            return;
        }
        let day = store::day_key(store::local(t));
        let bucket = self.sample.bucket;
        if bucket == Bucket::Away {
            for (d, b, s) in std::mem::take(&mut self.quiet_ledger) {
                self.store.add(-s, b.key(), &d);
                self.store.add(s, Bucket::Away.key(), &d);
            }
        } else {
            self.quiet_ledger.push((day.clone(), bucket, secs));
        }
        self.store.add(secs, bucket.key(), &day);
        if self.running() {
            self.store.add(secs, "agents", &day);
        }
        self.store.save();
    }

    /// Asks Windows not to sleep from idleness while an agent runs (and the setting is on).
    pub fn hold_awake(&mut self) {
        let want = self.keep_awake && self.running();
        if want != self.awake_held {
            sys::hold_awake(want);
            self.awake_held = want;
        }
    }

    pub fn view(&self) -> View {
        let now = store::local(now());
        View {
            status: self.sample.status(),
            running: self.running(),
            waiting: !self.sample.waiting().is_empty(),
            bucket: (!self.sample.turns.is_empty()).then_some(self.sample.bucket),
            today: self.store.totals(&store::day_key(now)),
            week: store::last_seven_days(&self.store, now),
        }
    }

    pub fn tooltip(&self) -> String {
        let today = self.store.totals(&store::day_key(store::local(now())));
        format!("{} watching today · {}", duration(today.get(Bucket::Watching)), self.sample.status())
    }
}
