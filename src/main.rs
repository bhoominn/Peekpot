// Peekpot: how much of your day goes to watching an AI coding agent run?
// Every 15 seconds it asks two questions: is a Claude Code or Codex turn in progress (read from their
// own session logs), and are you using the keyboard or mouse? Each sample lands in one bucket:
// Watching the agent, Waiting on you, Working alongside, Working solo or Away.
// Agents run, you work. Nothing leaves your PC: no network, no accounts, no tracking.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod app;
mod gfx;
mod logs;
mod pot;
mod preview;
mod procs;
mod render;
mod rule;
mod sample;
mod sampler;
mod settings;
mod settings_ui;
mod settings_view;
mod store;
mod sys;
mod text;
mod ui;

use rule::Bucket;
use store::{duration, Store};
use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;

/// `--now`: what Peekpot sees right now, and why.
fn print_now() {
    let now = rule::now();
    let mut logs = logs::AgentLogs::new();
    // where a sample's time goes
    let t0 = std::time::Instant::now();
    let procs = procs::Processes::snapshot();
    let t_procs = t0.elapsed();
    let t1 = std::time::Instant::now();
    let _ = logs.turns(now, &procs);
    let t_logs = t1.elapsed();
    let t2 = std::time::Instant::now();
    let s = sample::Sample::take(&mut logs, now, false);
    println!("Timing:          processes {} ms, logs {} ms, whole sample {} ms", t_procs.as_millis(), t_logs.as_millis(), t2.elapsed().as_millis());
    let store = Store::load();
    let t = store.totals(&store::day_key(store::local(now)));
    let list = |v: &[&logs::Turn]| if v.is_empty() { "none".to_string() } else { sample::Sample::names(v).join(", ") };
    println!("Agents running:  {}", list(&s.running()));
    println!("Waiting on you:  {}", list(&s.waiting()));
    for turn in &s.turns {
        println!("  {}{}: {}", turn.agent, if turn.waiting { " (waiting on you)" } else { "" }, turn.log);
    }
    println!("Last input:      {}s ago", s.idle as i64);
    println!("Screen locked:   {}", if s.locked { "yes" } else { "no" });
    println!("Front app:       {}{}", s.front, if s.in_agent_app { " (an agent runs in it)" } else { "" });
    println!("This sample:     {}", s.bucket.title());
    let today: Vec<String> = Bucket::ALL.iter().map(|b| format!("{} {}", b.title(), duration(t.get(*b)))).collect();
    println!("Today so far:    {}. Agents ran {}.", today.join(", "), duration(t.agents()));
    println!("History:         {}", store::history_path().display());
}

/// `--icon <file.ico>`: writes the app icon (PNG images inside an .ico), so the repo needs no image files.
fn write_icon(path: &str) {
    let sizes = [16u32, 24, 32, 48, 64, 128, 256];
    let images: Vec<Vec<u8>> = sizes.iter().map(|&s| pot::app_icon(s).encode_png().expect("png")).collect();
    let mut ico = Vec::new();
    ico.extend_from_slice(&[0, 0, 1, 0]);
    ico.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (s, img) in sizes.iter().zip(&images) {
        ico.extend_from_slice(&[if *s >= 256 { 0 } else { *s as u8 }, if *s >= 256 { 0 } else { *s as u8 }, 0, 0, 1, 0, 32, 0]);
        ico.extend_from_slice(&(img.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for img in &images {
        ico.extend_from_slice(img);
    }
    std::fs::write(path, ico).expect("write icon");
    println!("Wrote {path}");
}

fn main() {
    settings::init();
    let args: Vec<String> = std::env::args().collect();
    let flag_value = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    if args.iter().any(|a| a == "--now") {
        sys::attach_console();
        print_now();
        return;
    }
    if let Some(dir) = flag_value("--preview") {
        sys::attach_console();
        preview::run(&dir, args.iter().any(|a| a == "--demo"));
        return;
    }
    if let Some(path) = flag_value("--icon") {
        sys::attach_console();
        write_icon(&path);
        return;
    }
    let trace = args.iter().any(|a| a == "--trace");
    if trace {
        sys::attach_console();
    }
    // One copy at a time, or two would count the same minutes into one history.
    unsafe {
        let _mutex = CreateMutexW(None, true, w!("Local\\Peekpot.SingleInstance"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            println!("{} is already running.", store::APP_NAME);
            return;
        }
        ui::run(trace, args.iter().any(|a| a == "--open"), args.iter().any(|a| a == "--settings"));
    }
}
