//! Sampling runs on its own thread: reading the agent logs and the process list takes a couple of hundred
//! milliseconds, and the tray icon must respond instantly. The UI thread asks for a sample, keeps going,
//! and is told when one is ready.

use crate::logs::AgentLogs;
use crate::rule::now;
use crate::sample::{Sample, DISPLAY_OFF};
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Mutex, OnceLock};

static LATEST: Mutex<Option<(Sample, f64)>> = Mutex::new(None);
static TX: OnceLock<mpsc::Sender<()>> = OnceLock::new();

/// Starts the worker. `notify` is called (from the worker) each time a new sample is ready.
pub fn start(notify: impl Fn() + Send + 'static) {
    let (tx, rx) = mpsc::channel::<()>();
    if TX.set(tx).is_err() {
        return;
    }
    std::thread::spawn(move || {
        let mut logs = AgentLogs::new();
        while rx.recv().is_ok() {
            while rx.try_recv().is_ok() {} // several requests while busy become one
            let t = now();
            let sample = Sample::take(&mut logs, t, DISPLAY_OFF.load(Ordering::Relaxed));
            if let Ok(mut l) = LATEST.lock() {
                *l = Some((sample, t));
            }
            notify();
        }
    });
}

/// Asks for a fresh sample. Returns at once.
pub fn request() {
    if let Some(tx) = TX.get() {
        let _ = tx.send(());
    }
}

/// The newest finished sample, if one hasn't been picked up yet.
pub fn take_latest() -> Option<(Sample, f64)> {
    LATEST.lock().ok().and_then(|mut l| l.take())
}
