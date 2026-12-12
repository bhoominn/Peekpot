//! User settings: `%APPDATA%\Peekpot\settings.json`. Every field has a default, so an older or partial file
//! (the first versions only stored `keepAwake`) still loads. One copy lives in a global; `update` saves.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Dark,
    Light,
}

/// How much of the desktop shows through: Clear lets more through, Smoked adds a darker (or frostier) tint.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Glass {
    Clear,
    #[default]
    Smoked,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Size {
    #[default]
    Compact,
    Roomy,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub theme: Theme,
    pub glass: Glass,
    pub size: Size,
    pub track_claude: bool,
    pub track_codex: bool,
    /// Minutes without keyboard or mouse before you count as away.
    pub away_minutes: u32,
    /// Hour a day starts, so a late night counts toward the day it began.
    pub day_start: u32,
    pub tooltip_time: bool,
    pub keep_awake: bool,
    /// Where `history.json` lives, when it isn't the default folder.
    pub data_dir: Option<String>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            theme: Theme::System,
            glass: Glass::Smoked,
            size: Size::Compact,
            track_claude: true,
            track_codex: true,
            away_minutes: (crate::rule::AWAY_AFTER / 60.0) as u32,
            day_start: crate::rule::DAY_START_HOUR as u32,
            tooltip_time: true,
            keep_awake: true,
            data_dir: None,
        }
    }
}

/// Settings always live in the default folder, even when the history is moved elsewhere.
pub fn settings_path() -> PathBuf {
    crate::store::default_dir().join("settings.json")
}

impl Settings {
    pub fn parse(data: &[u8]) -> Settings {
        serde_json::from_slice(data).unwrap_or_default()
    }

    pub fn load() -> Settings {
        std::fs::read(settings_path()).map(|d| Settings::parse(&d)).unwrap_or_default()
    }

    fn save(&self) {
        let path = settings_path();
        let _ = std::fs::create_dir_all(crate::store::default_dir());
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }
}

fn cell() -> &'static RwLock<Settings> {
    static CELL: OnceLock<RwLock<Settings>> = OnceLock::new();
    CELL.get_or_init(|| RwLock::new(Settings::default()))
}

/// Reads the file into the global. Call once at startup.
pub fn init() {
    if let Ok(mut s) = cell().write() {
        *s = Settings::load();
    }
}

pub fn get() -> Settings {
    cell().read().map(|s| s.clone()).unwrap_or_default()
}

/// Changes the global and saves it.
pub fn update(f: impl FnOnce(&mut Settings)) {
    if let Ok(mut s) = cell().write() {
        f(&mut s);
        s.save();
    }
}

pub fn reset() {
    update(|s| *s = Settings::default());
}

pub fn away_after() -> f64 {
    get().away_minutes.clamp(1, 60) as f64 * 60.0
}

pub fn day_start_hour() -> i64 {
    get().day_start.min(12) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_settings_file_still_loads() {
        let s = Settings::parse(br#"{"keepAwake": false}"#);
        assert!(!s.keep_awake);
        assert_eq!(s.away_minutes, 5);
        assert_eq!(s.theme, Theme::System);
        assert!(s.track_claude && s.track_codex);
    }

    #[test]
    fn garbage_falls_back_to_defaults() {
        assert_eq!(Settings::parse(b"not json"), Settings::default());
    }

    #[test]
    fn round_trips() {
        let s = Settings { theme: Theme::Dark, glass: Glass::Clear, size: Size::Roomy, away_minutes: 10, day_start: 0, data_dir: Some("D:\\x".into()), ..Settings::default() };
        let back = Settings::parse(&serde_json::to_vec(&s).unwrap());
        assert_eq!(back, s);
    }
}
