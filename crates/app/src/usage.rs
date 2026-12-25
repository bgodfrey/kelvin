use std::path::Path;

pub use kelvin_engine::usage::Counter;
use kelvin_engine::usage::{Seen, Timed, opted_out, report, today};
use serde_json::json;

use crate::shell::State;

#[derive(Default)]
pub struct Usage {
    day: Option<u64>,
}

pub fn choices(dir: &Path) -> (bool, bool) {
    crate::kelvin_json::try_read(dir).map_or((false, false), |settings| (settings["usage"]["share"] != false, settings["usage"]["improve"] != false))
}

pub fn save(dir: &Path, key: &str, on: bool) {
    crate::update_notice::remember_in(dir, "usage", key, json!(on));
    if !on {
        opted_out(dir);
    }
}

pub fn save_choices(dir: &Path, now: (bool, bool), before: (bool, bool)) {
    if now.0 != before.0 {
        save(dir, "share", now.0);
    }
    if now.1 != before.1 {
        save(dir, "improve", now.1);
    }
}

pub fn start(usage: &mut Usage) {
    if !crate::dialogs::session_only() {
        usage.day = Some(today());
        report(Seen::App(None));
    }
}

pub fn seen(s: &State, seen: Seen) {
    if s.usage.day.is_some() && !crate::dialogs::practice() {
        report(seen);
    }
}

pub fn took(s: &State, what: Timed, ms: u64) {
    let parts = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).map_or(0, |(_, board)| board.footprints.len());
    seen(s, Seen::Took { what, ms, parts });
}

pub fn counted(s: &State, counter: Counter) {
    seen(s, Seen::App(Some(counter)));
}

pub fn settled(s: &State, client: String, accepted: bool) {
    if s.tour.is_none() {
        seen(s, Seen::AgentEdit { client, accepted });
    }
}

pub fn in_use(s: &mut State) {
    let now = today();
    if s.usage.day.is_some_and(|day| day != now) && !crate::dialogs::practice() {
        s.usage.day = Some(now);
        report(Seen::App(None));
    }
}
