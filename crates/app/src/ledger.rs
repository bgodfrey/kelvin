use std::collections::BTreeMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::update_notice::{remember_in, section};

#[derive(Debug)]
pub enum Hint {
    Shown,
    Acted,
}

#[cfg(test)]
thread_local! {
    pub(crate) static RECORDED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub enum Event {
    Found { versions: Vec<String>, parts: usize },
    Imported { source_version: String, names: Vec<&'static str>, failed: usize },
    NewerTold(String),
    StartedFresh,
    FirstBoard { own: bool, open_ms: u64, footprints: usize, layers: i32 },
    FirstCheck { ms: u64, violations: usize },
    Keymap { preset: String, custom_keys: usize },
    Hint { id: String, shown_or_acted: Hint },
    Agent { stage: String },
    Reopened { from: String },
    Session,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct FoundRec {
    pub versions: Vec<String>,
    pub parts: usize,
    pub at: u64,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct ImportedRec {
    pub source_version: String,
    pub parts: usize,
    #[serde(default)]
    pub names: Vec<String>,
    pub failed: usize,
    pub at: u64,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct FirstBoardRec {
    pub own: bool,
    pub open_ms: u64,
    pub footprints: usize,
    pub layers: i32,
    pub at: u64,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct FirstCheckRec {
    pub ms: u64,
    pub violations: usize,
    pub at: u64,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct KeymapRec {
    pub preset: String,
    pub custom_keys: usize,
    pub at: u64,
}

#[derive(Debug, Default, Deserialize, serde::Serialize)]
pub struct HintCounts {
    pub shown: u64,
    pub acted: u64,
}

#[derive(Debug, Default)]
pub struct Ledger {
    pub first_launch_at: Option<u64>,
    pub sessions: u64,
    pub days: u64,
    pub newer_told: Vec<String>,
    pub hints_on: Option<bool>,
    pub ai: Option<bool>,
    pub found: Option<FoundRec>,
    pub imported: Option<ImportedRec>,
    pub started_fresh_at: Option<u64>,
    pub first_board: Option<FirstBoardRec>,
    pub first_check: Option<FirstCheckRec>,
    pub keymap: Option<KeymapRec>,
    pub hints: BTreeMap<String, HintCounts>,
    pub agents: BTreeMap<String, u64>,
    pub reopened: BTreeMap<String, u64>,
    pub old_format_told: Vec<String>,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

pub fn record(event: Event) {
    #[cfg(test)]
    if let Event::Hint { id, shown_or_acted } = &event {
        RECORDED.with(|log| log.borrow_mut().push(format!("{id}:{shown_or_acted:?}")));
    }
    if crate::dialogs::session_only() {
        return;
    }
    let Some(dir) = kelvin_engine::project::user_settings_dir() else { return };
    record_in(&dir, event, now_ms());
}

pub(crate) fn record_in(dir: &Path, event: Event, now: u64) {
    let mut held = read_in(dir);
    let at = now.saturating_sub(held.first_launch_at.unwrap_or(now));
    let (key, value) = match event {
        Event::Session => {
            let date = kelvin_engine::project::platform::local_time(UNIX_EPOCH + std::time::Duration::from_millis(now));
            let day = format!("{}-{}-{}", date.year, date.month, date.day);
            if let Err(error) = update(dir, |data| {
                if data["first_launch_at"].as_u64().is_none() {
                    data["first_launch_at"] = json!(now);
                }
                if data["last_day"].as_str() != Some(&day) {
                    data["last_day"] = json!(day);
                    data["days"] = json!(data["days"].as_u64().unwrap_or(0).saturating_add(1));
                }
                data["sessions"] = json!(data["sessions"].as_u64().unwrap_or(0).saturating_add(1));
            }) {
                eprintln!("kelvin: could not record this session: {error}");
            }
            return;
        }
        Event::Found { versions, parts } if held.found.is_none() => ("found", json!({ "versions": versions, "parts": parts, "at": at })),
        Event::NewerTold(version) if !held.newer_told.contains(&version) => {
            held.newer_told.push(version);
            ("newer_told", json!(held.newer_told))
        }
        Event::Imported { source_version, names, failed } if held.imported.is_none() => ("imported", json!({ "source_version": source_version, "parts": names.len(), "names": names, "failed": failed, "at": at })),
        Event::StartedFresh if held.started_fresh_at.is_none() => ("started_fresh_at", json!(at)),
        Event::FirstBoard { own, open_ms, footprints, layers } if held.first_board.is_none() => ("first_board", json!({ "own": own, "open_ms": open_ms, "footprints": footprints, "layers": layers, "at": at })),
        Event::FirstCheck { ms, violations } if held.first_check.is_none() => ("first_check", json!({ "ms": ms, "violations": violations, "at": at })),
        Event::Keymap { preset, custom_keys } if held.keymap.is_none() => ("keymap", json!({ "preset": preset, "custom_keys": custom_keys, "at": at })),
        Event::Hint { id, shown_or_acted } => {
            let counts = held.hints.entry(id).or_default();
            let count = match shown_or_acted {
                Hint::Shown => &mut counts.shown,
                Hint::Acted => &mut counts.acted,
            };
            *count = count.saturating_add(1);
            ("hint_counts", json!(held.hints))
        }
        Event::Agent { stage } if !held.agents.contains_key(&stage) => {
            held.agents.insert(stage, at);
            ("agents", json!(held.agents))
        }
        Event::Reopened { from } => {
            let count = held.reopened.entry(from).or_default();
            *count = count.saturating_add(1);
            ("reopened", json!(held.reopened))
        }
        _ => return,
    };
    remember_in(dir, "onboarding", key, value);
}

pub fn read() -> Ledger {
    if crate::dialogs::session_only() {
        return Ledger::default();
    }
    kelvin_engine::project::user_settings_dir().as_deref().map(read_in).unwrap_or_default()
}

pub(crate) fn read_in(dir: &Path) -> Ledger {
    let held = section(dir, "onboarding");
    fn field<T: serde::de::DeserializeOwned + Default>(held: &serde_json::Map<String, Value>, key: &str) -> T {
        held.get(key).and_then(|value| T::deserialize(value).ok()).unwrap_or_default()
    }
    Ledger {
        first_launch_at: field(&held, "first_launch_at"),
        sessions: field(&held, "sessions"),
        found: field(&held, "found"),
        imported: field(&held, "imported"),
        started_fresh_at: field(&held, "started_fresh_at"),
        first_board: field(&held, "first_board"),
        first_check: field(&held, "first_check"),
        keymap: field(&held, "keymap"),
        days: field(&held, "days"),
        newer_told: field(&held, "newer_told"),
        hints_on: field(&held, "hints"),
        ai: match held.get("ai").and_then(Value::as_str) {
            Some("on") => Some(true),
            Some("off") => Some(false),
            _ => field(&held, "ai"),
        },
        hints: field(&held, if held.contains_key("hint_counts") { "hint_counts" } else { "hints" }),
        agents: field(&held, "agents"),
        reopened: field(&held, "reopened"),
        old_format_told: field(&held, "old_format_told"),
    }
}

pub(crate) fn update(dir: &Path, change: impl FnOnce(&mut Value)) -> Result<(), String> {
    crate::kelvin_json::update(dir, |settings| {
        if !settings["onboarding"].is_object() {
            settings["onboarding"] = json!({});
        }
        change(&mut settings["onboarding"]);
    })
}

pub(crate) fn save_hints(dir: &Path, on: bool) -> Result<(), String> {
    update(dir, |data| {
        if data["hint_counts"].is_null() && data["hints"].is_object() {
            data["hint_counts"] = data["hints"].take();
        }
        data["hints"] = json!(on);
    })
}

pub(crate) fn remember_old_format(dir: &Path, project: &Path) -> bool {
    let hash = kelvin_engine::project::backup::sha256_hex(project.to_string_lossy().as_bytes());
    let mut told = read_in(dir).old_format_told;
    if told.contains(&hash) {
        return false;
    }
    told.push(hash);
    remember_in(dir, "onboarding", "old_format_told", json!(told));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_kelvin_json_does_not_stop_the_start() {
        let dir = crate::test_ref::scratch("ledger-broken");
        for text in ["", r#"{"onboarding":5}"#, r#"{"onboarding":{"sessions":"many","first_board":null}}"#] {
            std::fs::write(dir.join("kelvin.json"), text).unwrap();
            record_in(&dir, Event::Session, 5_000);
            assert_eq!(read_in(&dir).sessions, 1, "{text}");
            assert_eq!(read_in(&dir).first_board, None, "{text}");
        }
        for text in ["not json", "[]"] {
            std::fs::write(dir.join("kelvin.json"), text).unwrap();
            record_in(&dir, Event::Session, 5_000);
            assert_eq!(read_in(&dir).sessions, 0, "{text}");
            assert_eq!(std::fs::read_to_string(dir.join("kelvin.json")).unwrap(), text, "a file that is not a JSON object is left as it is: {text}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
