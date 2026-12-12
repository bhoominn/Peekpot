//! The app's state: one sample every 15 seconds, recorded into today's history.

use crate::render::View;
use crate::rule::*;
use crate::sample::Sample;
use crate::store::{self, duration, Store};
use crate::sys;

pub struct App {
    pub store: Store,
    pub sample: Sample,
    pub keep_awake: bool,
    /// Epoch seconds until which nothing is recorded; infinity means until you resume.
    pub paused_until: Option<f64>,
    trace: bool,
    last_tick: f64,
    awake_held: bool,
    // A quiet stretch that reaches 5 minutes is Away from its start, so remember what it was credited as.
    quiet_since: f64,
    quiet_ledger: Vec<(String, Bucket, i64)>,
}

impl App {
    pub fn new(trace: bool) -> App {
        App {
            store: Store::load(),
            sample: Sample::default(),
            keep_awake: crate::settings::get().keep_awake,
            paused_until: None,
            trace,
            last_tick: now(),
            awake_held: false,
            quiet_since: f64::NEG_INFINITY,
            quiet_ledger: vec![],
        }
    }

    pub fn set_keep_awake(&mut self, on: bool) {
        self.keep_awake = on;
        crate::settings::update(|s| s.keep_awake = on);
        self.hold_awake();
    }

    /// Stops recording for `secs` seconds, or until `resume` when `None`.
    pub fn pause(&mut self, secs: Option<f64>) {
        self.paused_until = Some(secs.map_or(f64::INFINITY, |s| now() + s));
        self.hold_awake();
    }

    pub fn resume(&mut self) {
        self.paused_until = None;
        self.last_tick = now(); // don't count the paused stretch
    }

    pub fn paused(&self) -> bool {
        self.paused_until.is_some_and(|u| now() < u)
    }

    /// Forgets every recorded day (the first-seen date restarts too).
    pub fn clear_history(&mut self) {
        self.store.file.days.clear();
        self.store.file.first_seen = chrono::Utc::now();
        self.quiet_ledger.clear();
        self.store.save();
    }

    /// Re-reads the history, after it was moved, cleared or its folder changed.
    pub fn reload_store(&mut self) {
        self.store = Store::load();
    }

    pub fn running(&self) -> bool {
        !self.sample.running().is_empty()
    }

    /// Takes in a finished sample (taken at `t` by the sampling thread): records it and updates the state.
    pub fn apply(&mut self, sample: Sample, t: f64) {
        let secs = (t - self.last_tick).min(2.0 * TICK).round() as i64; // don't count time the PC was asleep
        self.last_tick = t;
        if self.paused_until.is_some_and(|u| t >= u) {
            self.paused_until = None; // the pause ran out
        }
        self.sample = sample;
        if !self.paused() {
            self.record(secs, t);
        }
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
        let want = self.keep_awake && self.running() && !self.paused();
        if want != self.awake_held {
            sys::hold_awake(want);
            self.awake_held = want;
        }
    }

    pub fn view(&self) -> View {
        let now = store::local(now());
        View {
            status: self.status(),
            paused: self.paused(),
            running: self.running(),
            waiting: !self.sample.waiting().is_empty(),
            bucket: (!self.sample.turns.is_empty()).then_some(self.sample.bucket),
            today: self.store.totals(&store::day_key(now)),
            week: store::last_seven_days(&self.store, now),
        }
    }

    fn status(&self) -> String {
        match self.paused_until {
            Some(u) if self.paused() && u.is_finite() => format!("Tracking paused · resumes at {}", store::local(u).format("%H:%M")),
            Some(_) if self.paused() => "Tracking paused".into(),
            _ => self.sample.status(),
        }
    }

    pub fn tooltip(&self) -> String {
        if self.paused() {
            return "Peekpot · tracking paused".into();
        }
        if !crate::settings::get().tooltip_time {
            return "Peekpot".into();
        }
        let today = self.store.totals(&store::day_key(store::local(now())));
        format!("{} watching today · {}", duration(today.get(Bucket::Watching)), self.sample.status())
    }
}
