//! History: %APPDATA%\Peekpot\history.json (first-seen time plus seconds per bucket per day).
//! `days` maps "yyyy-MM-dd" to seconds per bucket, plus "agents": seconds any agent was running.

use crate::rule::Bucket;
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const APP_NAME: &str = "Peekpot";

mod iso {
    use chrono::{DateTime, Utc};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(d: &DateTime<Utc>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&d.format("%Y-%m-%dT%H:%M:%SZ").to_string())
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<DateTime<Utc>, D::Error> {
        let s = String::deserialize(d)?;
        DateTime::parse_from_rfc3339(&s).map(|t| t.with_timezone(&Utc)).map_err(serde::de::Error::custom)
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct File {
    #[serde(rename = "firstSeen", with = "iso")]
    pub first_seen: DateTime<Utc>,
    pub days: BTreeMap<String, BTreeMap<String, i64>>,
}

/// `%APPDATA%\Peekpot`: where settings live, and the history unless you moved it.
pub fn default_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join(APP_NAME)
}

/// The folder holding `history.json`.
pub fn data_dir() -> PathBuf {
    match crate::settings::get().data_dir {
        Some(d) if !d.trim().is_empty() => PathBuf::from(d),
        _ => default_dir(),
    }
}

pub fn history_path() -> PathBuf {
    data_dir().join("history.json")
}

pub struct Store {
    pub file: File,
}

impl Store {
    pub fn load() -> Store {
        let path = history_path();
        if let Ok(data) = std::fs::read(&path) {
            if let Ok(f) = serde_json::from_slice::<File>(&data) {
                return Store { file: f };
            }
            // Never overwrite a history we can't read: keep it next to the new one.
            let stamp = Utc::now().timestamp();
            let _ = std::fs::rename(&path, path.with_file_name(format!("history.unreadable-{stamp}.json")));
        }
        Store { file: File { first_seen: Utc::now(), days: BTreeMap::new() } }
    }

    pub fn add(&mut self, secs: i64, key: &str, day: &str) {
        *self.file.days.entry(day.to_string()).or_default().entry(key.to_string()).or_insert(0) += secs;
    }

    pub fn save(&self) {
        let path = history_path();
        let _ = std::fs::create_dir_all(data_dir());
        if let Ok(json) = serde_json::to_vec_pretty(&self.file) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }

    pub fn totals(&self, day: &str) -> Totals {
        Totals { secs: self.file.days.get(day).cloned().unwrap_or_default() }
    }
}

/// The calendar day a moment belongs to: 2 AM on Friday still belongs to Thursday.
pub fn day_of(t: DateTime<Local>) -> NaiveDate {
    day_of_with(t, crate::settings::day_start_hour())
}

pub fn day_of_with(t: DateTime<Local>, start_hour: i64) -> NaiveDate {
    (t - Duration::hours(start_hour)).date_naive()
}

pub fn day_key(t: DateTime<Local>) -> String {
    day_of(t).format("%Y-%m-%d").to_string()
}

pub fn local(epoch: f64) -> DateTime<Local> {
    Local.timestamp_opt(epoch as i64, 0).single().unwrap_or_else(Local::now)
}

#[derive(Clone, Default, Hash)]
pub struct Totals {
    pub secs: BTreeMap<String, i64>,
}

impl Totals {
    pub fn get(&self, b: Bucket) -> f64 {
        *self.secs.get(b.key()).unwrap_or(&0) as f64
    }
    pub fn agents(&self) -> f64 {
        *self.secs.get("agents").unwrap_or(&0) as f64
    }
    pub fn at_pc(&self) -> f64 {
        self.get(Bucket::Watching) + self.get(Bucket::Waiting) + self.get(Bucket::Alongside) + self.get(Bucket::Solo)
    }
    /// Under a minute shows as 0m, so 0%.
    pub fn share(&self, b: Bucket) -> i64 {
        let at = self.at_pc();
        if at > 0.0 && self.get(b) >= 60.0 {
            (self.get(b) / at * 100.0).round() as i64
        } else {
            0
        }
    }
    pub fn merge(&mut self, other: &Totals) {
        for (k, v) in &other.secs {
            *self.secs.entry(k.clone()).or_insert(0) += v;
        }
    }
}

#[derive(Clone, Hash)]
pub struct WeekDay {
    pub label: String,
    pub totals: Totals,
    pub tracked: bool,
    pub is_today: bool,
}

pub fn last_seven_days(store: &Store, now: DateTime<Local>) -> Vec<WeekDay> {
    let today = day_of(now);
    let first = day_of(store.file.first_seen.with_timezone(&Local));
    (0..7)
        .map(|i| {
            let d = today + Duration::days(i - 6);
            let label = match d.weekday() {
                chrono::Weekday::Mon => "Mon",
                chrono::Weekday::Tue => "Tue",
                chrono::Weekday::Wed => "Wed",
                chrono::Weekday::Thu => "Thu",
                chrono::Weekday::Fri => "Fri",
                chrono::Weekday::Sat => "Sat",
                chrono::Weekday::Sun => "Sun",
            };
            WeekDay {
                label: label.to_string(),
                totals: store.totals(&d.format("%Y-%m-%d").to_string()),
                tracked: d >= first,
                is_today: i == 6,
            }
        })
        .collect()
}

pub fn duration(s: f64) -> String {
    let m = (s / 60.0) as i64;
    if m < 60 {
        return format!("{m}m");
    }
    if m % 60 == 0 {
        format!("{}h", m / 60)
    } else {
        format!("{}h {}m", m / 60, m % 60)
    }
}

pub fn spoken_duration(s: f64) -> String {
    let m = (s / 60.0) as i64;
    let (h, r) = (m / 60, m % 60);
    if m < 60 {
        return if m == 1 { "1 minute".into() } else { format!("{m} minutes") };
    }
    let hours = if h == 1 { "1 hour".to_string() } else { format!("{h} hours") };
    if r == 0 { hours } else { format!("{hours} {r} minutes") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(duration(0.0), "0m");
        assert_eq!(duration(59.0), "0m");
        assert_eq!(duration(3600.0), "1h");
        assert_eq!(duration(3660.0), "1h 1m");
        assert_eq!(spoken_duration(60.0), "1 minute");
        assert_eq!(spoken_duration(7500.0), "2 hours 5 minutes");
    }

    #[test]
    fn late_night_belongs_to_the_day_before() {
        let t = Local.with_ymd_and_hms(2026, 12, 11, 2, 0, 0).unwrap();
        assert_eq!(day_key(t), "2026-12-10");
        let t = Local.with_ymd_and_hms(2026, 12, 11, 5, 0, 0).unwrap();
        assert_eq!(day_key(t), "2026-12-11");
    }

    #[test]
    fn day_start_is_adjustable() {
        let t = Local.with_ymd_and_hms(2026, 12, 11, 2, 0, 0).unwrap();
        assert_eq!(day_of_with(t, 0).to_string(), "2026-12-11");
        assert_eq!(day_of_with(t, 3).to_string(), "2026-12-10");
    }

    #[test]
    fn reads_the_documented_format() {
        let json = r#"{"days":{"2026-12-10":{"watching":120,"agents":300}},"firstSeen":"2026-12-09T08:00:00Z"}"#;
        let f: File = serde_json::from_str(json).unwrap();
        assert_eq!(f.days["2026-12-10"]["watching"], 120);
    }
}
