use std::sync::mpsc::{Receiver, TryRecvError, channel};

use kelvin_engine::project::carry_over::{self, Found};
use kelvin_engine::project::env_vars::Environment;
use kelvin_engine::settings::settings_manager::Platform;
use rune::{El, row, text};

use super::FirstRun;
use crate::connect_agents::Agents;
use crate::ledger::{self, Event};
use crate::shell::State;
use crate::shell::chrome::{Weight, button};
use crate::theme::text as ty;

#[derive(Default)]
pub struct Newer {
    scan: Option<Receiver<Option<Found>>>,
    found: Option<Box<Found>>,
}

fn version(source: &Found) -> String {
    format!("{}.{}", source.version.0, source.version.1)
}

fn choose(found: Vec<Found>, held: &ledger::Ledger) -> Option<Found> {
    let (major, minor) = held.imported.as_ref()?.source_version.split_once('.')?;
    let from = (major.parse::<i32>().ok()?, minor.parse::<i32>().ok()?);
    found.into_iter()
        .filter(|f| f.version > from && f.version <= (10, 0) && !held.newer_told.contains(&version(f)))
        .max_by_key(|f| f.version)
}

pub fn start(s: &mut State) {
    if s.first_run.is_some() || crate::dialogs::session_only() {
        return;
    }
    let held = ledger::read();
    if held.imported.is_none() {
        return;
    }
    let (send, receive) = channel();
    let waker = s.waker.clone();
    let scan = move || {
        let scan = carry_over::scan(Platform::current(), &|key| std::env::var(key).ok());
        let _ = send.send(choose(scan.found, &held));
        if let Some(wake) = waker {
            wake();
        }
    };
    if rune::task::spawn("kelvin-newer-kicad", scan).is_ok() {
        s.manager.welcome.newer.scan = Some(receive);
    }
}

impl Newer {
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.scan else { return false };
        let found = match rx.try_recv() {
            Ok(found) => found,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => None,
        };
        self.scan = None;
        self.found = found.map(Box::new);
        self.found.is_some()
    }
}

fn answer(s: &mut State, bring: bool) {
    let Some(found) = s.manager.welcome.newer.found.take() else { return };
    ledger::record(Event::NewerTold(version(&found)));
    if bring && let Some(dir) = kelvin_engine::project::user_settings_dir() {
        let mut open = FirstRun::new_forced(dir, Environment::from_process(), Agents::of_this_computer(), true);
        open.take_found(vec![*found]);
        s.open_first_run(open);
    }
}

pub fn view(s: &State) -> Option<El> {
    let found = s.manager.welcome.newer.found.as_ref()?;
    let kit = &s.theme.kit;
    Some(row().key("newer-kicad").mt(12.0).gap(8.0).items_center()
        .child(text(format!("KiCad {} settings were found. Bring them over?", version(found))).font(ty::LABEL).color(s.theme.c.ink))
        .child(button(kit, "newer-bring", "Bring them over", Weight::Secondary).on_press(|s: &mut State| answer(s, true)))
        .child(button(kit, "newer-later", "Not now", Weight::Secondary).on_press(|s: &mut State| answer(s, false))))
}

pub fn scene(s: &mut State) {
    crate::project_manager::welcome::scene(s);
    let (held, found) = fixture("welcome-newer");
    s.manager.welcome.newer.found = choose(found, &held).map(Box::new);
}

fn fixture(name: &str) -> (ledger::Ledger, Vec<Found>) {
    let (_, home, _) = super::scenes::fixtures(name, &["10.0"]);
    let scan = carry_over::scan(Platform::Mac, &|key| (key == "HOME").then(|| home.to_string_lossy().into_owned()));
    let imported = ledger::ImportedRec { source_version: "9.0".into(), parts: 1, failed: 0, names: vec!["Keys".into()], at: 0 };
    let mut held = ledger::Ledger::default();
    held.imported = Some(imported);
    (held, scan.found)
}
