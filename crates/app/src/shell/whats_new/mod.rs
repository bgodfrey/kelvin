mod dial;
mod view;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use kelvin_engine::core::find_command;
use kelvin_engine::update_check::is_later;
use rune::{Live, Tx};
use serde::Deserialize;
use serde_json::{Value, json};

use super::dock::keeping_still;
use super::keymap::{Action, action_named};
use super::{State, View, open};

pub(super) use view::{canvas_ground, line, list};

pub(crate) const RUNNING: &str = env!("CARGO_PKG_VERSION");
pub(super) const ROW: f32 = 36.0;
pub(super) const BODY: &str = "whats-new-body";
const SECTION: &str = "whats_new";
const SEEN: &str = "seen";

const RELEASES: &[&str] = &[include_str!("../../../../../docs/release/whats-new/0.2.1.toml"), include_str!("../../../../../docs/release/whats-new/0.2.2.toml"), include_str!("../../../../../docs/release/whats-new/0.2.3.toml"), include_str!("../../../../../docs/release/whats-new/0.2.4.toml"), include_str!("../../../../../docs/release/whats-new/0.2.5.toml"), include_str!("../../../../../docs/release/whats-new/0.2.6.toml"), include_str!("../../../../../docs/release/whats-new/0.2.7.toml"), include_str!("../../../../../docs/release/whats-new/0.2.8.toml"), include_str!("../../../../../docs/release/whats-new/0.2.9.toml"), include_str!("../../../../../docs/release/whats-new/0.3.0.toml"), include_str!("../../../../../docs/release/whats-new/0.3.1.toml"), include_str!("../../../../../docs/release/whats-new/0.3.2.toml"), include_str!("../../../../../docs/release/whats-new/0.3.3.toml"), include_str!("../../../../../docs/release/whats-new/0.3.4.toml"), include_str!("../../../../../docs/release/whats-new/0.3.5.toml"), include_str!("../../../../../docs/release/whats-new/0.3.6.toml"), include_str!("../../../../../docs/release/whats-new/0.3.7.toml")];

#[derive(Debug, Deserialize)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub sentence: String,
    pub action: String,
    pub button: String,
    pub focus: Option<String>,
    pub view: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Release {
    pub version: String,
    #[serde(rename = "item")]
    pub items: Vec<Item>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Resolved {
    Keymap(Action),
    Engine(&'static str),
    Plugin(String),
}

pub(super) fn resolve(action: &str) -> Resolved {
    if let Some(found) = action_named(action) {
        return Resolved::Keymap(found);
    }
    match find_command(action) {
        Some(command) => Resolved::Engine(command.name),
        None => Resolved::Plugin(action.to_owned()),
    }
}

fn releases() -> &'static [Release] {
    static PARSED: OnceLock<Vec<Release>> = OnceLock::new();
    PARSED.get_or_init(|| RELEASES.iter().map(|text| toml::from_str(text).expect("an embedded What's new file parses; the whats_new tests parse each one")).collect())
}

fn release_for(version: &str) -> Option<&'static Release> {
    releases().iter().find(|release| release.version == version)
}

#[derive(PartialEq, Eq, Debug)]
enum Verdict {
    Show,
    Record,
    Nothing,
}

fn decide(seen: Option<&str>, running: &str, sessions: u64, listed: bool) -> Verdict {
    let updated = seen.is_none_or(|seen| is_later(running, seen));
    let fresh_install = seen.is_none() && sessions <= 1;
    match (updated, listed && !fresh_install) {
        (false, _) => Verdict::Nothing,
        (true, true) => Verdict::Show,
        (true, false) => Verdict::Record,
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Origin {
    view: View,
    tab: usize,
    revision: u64,
    nonce: u64,
}

#[derive(Default)]
pub(crate) enum Notice {
    #[default]
    Idle,
    Pending {
        release: &'static Release,
        dir: PathBuf,
    },
    Armed {
        release: &'static Release,
        dir: PathBuf,
        origin: Origin,
    },
    Shown {
        release: &'static Release,
        origin: Origin,
    },
    Listed {
        version: &'static str,
        release: Option<&'static Release>,
    },
}

pub(crate) struct Held {
    rotation: bool,
    optimized: bool,
    angle: i16,
    snap: bool,
    restore: u8,
    offset: Live<f32>,
    thumb: Live<[f32; 2]>,
    shown: Live<f32>,
}

impl Default for Held {
    fn default() -> Self {
        Held { rotation: false, optimized: false, angle: 30, snap: false, restore: 0, offset: Live::new(0.0), thumb: Live::new([0.0; 2]), shown: Live::new(0.0) }
    }
}

fn claim(dir: &Path, version: &str) -> bool {
    let mut won = false;
    let written = crate::kelvin_json::update(dir, |settings| {
        let seen = settings.pointer(&format!("/{SECTION}/{SEEN}")).and_then(Value::as_str);
        if seen.is_none_or(|seen| is_later(version, seen)) {
            let mut held = settings.get(SECTION).and_then(Value::as_object).cloned().unwrap_or_default();
            held.insert(SEEN.to_owned(), json!(version));
            settings[SECTION] = Value::Object(held);
            won = true;
        }
    });
    if let Err(error) = &written {
        eprintln!("kelvin: What's new could not be recorded: {error}");
    }
    won && written.is_ok()
}

fn begin(dir: &Path, running: &str, sessions: u64) -> Notice {
    let settings = crate::kelvin_json::read(dir);
    let seen = settings.pointer(&format!("/{SECTION}/{SEEN}")).and_then(Value::as_str);
    let release = release_for(running);
    match decide(seen, running, sessions, release.is_some()) {
        Verdict::Show => release.map_or(Notice::Idle, |release| Notice::Pending { release, dir: dir.to_path_buf() }),
        Verdict::Record => {
            claim(dir, running);
            Notice::Idle
        }
        Verdict::Nothing => Notice::Idle,
    }
}

impl Notice {
    fn takes_a_row(&self) -> bool {
        matches!(self, Notice::Shown { .. })
    }
}

impl State {
    pub(crate) fn whats_new_card(&self, free: [f32; 4]) -> Option<rune::El> {
        view::list(self, free)
    }

    pub(crate) fn start_whats_new(&mut self) {
        if crate::dialogs::session_only() {
            return;
        }
        let Some(dir) = kelvin_engine::project::user_settings_dir() else { return };
        self.whats_new = begin(&dir, RUNNING, crate::ledger::read_in(&dir).sessions);
    }

    fn whats_new_origin(&self) -> Origin {
        Origin { view: self.ui.view, tab: self.workspace.active(), revision: self.engine.as_ref().map_or(0, |engine| engine.revision()), nonce: self.engine_nonce }
    }

    fn whats_new_editor_ready(&self) -> bool {
        self.engine.is_some()
            && matches!(self.opening, open::Opening::Ready)
            && !self.manager.shown
            && matches!(self.ui.view, View::Board | View::Schematic)
            && self.first_run.is_none()
            && self.intro.is_none()
            && self.ds.is_none()
    }

    fn whats_new_busy(&self) -> bool {
        let select = &self.tools.select;
        self.tools.active.is_some() || super::tools::gesture_active(self) || !select.at_rest() || select.panning || self.ui.marquee.is_some()
    }

    fn whats_new_quiet(&self) -> bool {
        self.ui.toasts.is_empty() && !self.ui.palette_open && !super::modal_open(self) && !self.confirm.is_open()
    }

    fn whats_new_work_began(&self, origin: &Origin) -> bool {
        self.whats_new_origin() != *origin || self.whats_new_busy() || self.checks.running.is_some() || (*self.checks.ran_at).is_some()
    }

    pub(super) fn whats_new_row(&self) -> f32 {
        if self.whats_new.takes_a_row() && !self.manager.shown && self.tutorial_row() == 0.0 { ROW } else { 0.0 }
    }
}

fn settle(s: &mut State, next: Notice, tx: Option<&mut Tx>) {
    let row_changes = s.whats_new.takes_a_row() != next.takes_a_row();
    if row_changes {
        match tx {
            Some(tx) => tx.instant(),
            None => s.whats_new_held.snap = true,
        }
        let manager = std::mem::replace(&mut s.manager.shown, false);
        keeping_still(s, |s| s.whats_new = next);
        s.manager.shown = manager;
    } else {
        s.whats_new = next;
    }
}

pub(super) fn withdraw(s: &mut State) {
    if s.whats_new.takes_a_row() {
        settle(s, Notice::Idle, None);
    }
}

pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    if s.whats_new_held.restore > 0 && matches!(s.whats_new, Notice::Listed { .. }) {
        s.whats_new_held.restore -= 1;
        tx.scroll_to_instant(BODY, 0.0, s.whats_new_held.offset.get());
    }
    let ready = s.whats_new_editor_ready();
    let next = match &s.whats_new {
        Notice::Pending { release, dir } if ready => {
            let origin = s.whats_new_origin();
            if s.whats_new_work_began(&origin) { Notice::Idle } else { Notice::Armed { release, dir: dir.clone(), origin } }
        }
        Notice::Armed { origin, .. } | Notice::Shown { origin, .. } if s.whats_new_work_began(origin) => Notice::Idle,
        Notice::Armed { release, dir, origin } if ready && s.whats_new_quiet() => {
            if claim(dir, &release.version) { Notice::Shown { release, origin: origin.clone() } } else { Notice::Idle }
        }
        _ => return false,
    };
    settle(s, next, None);
    true
}

pub(super) fn finish(s: &mut State, tx: &mut Tx) {
    if std::mem::take(&mut s.whats_new_held.snap) {
        tx.instant();
    }
}

pub(super) fn open_list(s: &mut State) {
    let version = match &s.whats_new {
        Notice::Pending { release, .. } | Notice::Armed { release, .. } | Notice::Shown { release, .. } => release.version.as_str(),
        _ => RUNNING,
    };
    open_list_of(s, version);
}

pub(super) fn open_list_of(s: &mut State, version: &'static str) {
    super::agentbar::probe(s);
    s.whats_new_held.restore = 4;
    if let Notice::Pending { release, dir } | Notice::Armed { release, dir, .. } = &s.whats_new {
        claim(dir, &release.version);
    }
    let release = release_for(version);
    let version = release.map_or(version, |release| release.version.as_str());
    settle(s, Notice::Listed { version, release }, None);
}

pub(super) fn close(s: &mut State) {
    s.whats_new_held.restore = 0;
    settle(s, Notice::Idle, None);
}

pub fn scene(s: &mut State) {
    let release = release_for("0.2.1").expect("the 0.2.1 list is embedded");
    let origin = s.whats_new_origin();
    settle(s, Notice::Shown { release, origin }, None);
}

pub fn scene_list(s: &mut State) {
    open_list_of(s, RUNNING);
}

pub fn scene_unavailable(s: &mut State) {
    settle(s, Notice::Listed { version: RUNNING, release: None }, None);
}

pub fn scene_help(s: &mut State) {
    s.set_view(View::Board);
    super::palette::menu::toggle_bar(s, None);
    if let Some(menu) = s.palette.menu.as_mut() {
        menu.open = menu.rows.iter().position(|row| matches!(row, super::palette::menu::Row::Submenu { title, .. } if *title == "Help"));
    }
}

pub fn scene_search(s: &mut State) {
    s.ui.palette_open = true;
    s.ui.query = rune::TextEdit::new("whats new");
}
