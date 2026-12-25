use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Instant;

use kelvin_engine::pcb::board::SEXPR_BOARD_FILE_VERSION;
use kelvin_engine::plot::fmt::fixed;
use kelvin_engine::project::backup::{AutoBackup, BackupFormat, BackupLocation};
use kelvin_engine::project::first_save::existing_copy;
use rune::Tx;

use crate::ledger::{self, Event};
use crate::shell::agentbar::{self, Offer};
use crate::shell::keymap::Action;
use crate::shell::open::Opening;
use crate::shell::{BOARD, State, View, toasts};

#[derive(Default)]
pub(crate) struct Pending {
    open_timer: Option<FirstOpen>,
    check: Option<u64>,
    pub(crate) offer: Option<Offer>,
    old_format: Option<OldFormat>,
}

struct OldFormat {
    project: PathBuf,
    major: &'static str,
    copy: Option<Receiver<Option<PathBuf>>>,
}

struct FirstOpen {
    pressed: Instant,
    imported: Option<(String, usize, bool)>,
    animate: bool,
}

pub(crate) fn format_ms(ms: u64) -> String {
    if ms < 60_000 {
        let digits = if ms < 1000 { 2 } else { 1 };
        format!("{} s", fixed(ms as f64 / 1000.0, digits))
    } else {
        format!("{} min {} s", ms / 60_000, ms / 1000 % 60)
    }
}

fn words(count: usize, noun: &str) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    format!("{out} {noun}{}", if count == 1 { "" } else { "s" })
}

pub(crate) fn first_open(s: &mut State, project: &Path, pressed: Instant, imported: Option<(String, usize, bool)>, animate: bool) {
    crate::project_manager::demo::prepare(s, project.to_owned(), move |s, file| {
        crate::project_manager::open_prepared(s, file.clone(), false);
        if s.manager.project() == Some(file.as_path()) && !matches!(s.opening, Opening::Ready) {
            s.receipt.open_timer = Some(FirstOpen { pressed, imported, animate });
        }
    });
}

pub(crate) fn installed(s: &mut State, elapsed: f64) {
    let first = std::mem::take(&mut *s.receipt).open_timer;
    let press_to_live_board_ms = first.as_ref().map_or_else(|| (elapsed * 1000.0) as u64, |open| open.pressed.elapsed().as_millis() as u64);
    let Some(engine) = &s.engine else { return };
    let Some((file, board)) = &engine.design().board else { return };
    let project = engine.project.as_ref().map_or(file.as_path(), |project| project.path.as_path());
    let own = !crate::project_manager::demo::is_copy(project);
    let (footprints, layers) = (board.footprints.len(), board.copper_layer_count);
    crate::usage::took(s, kelvin_engine::usage::Timed::Open, press_to_live_board_ms);
    ledger::record(Event::FirstBoard { own, open_ms: press_to_live_board_ms, footprints, layers });
    if own && s.ui.ai && !crate::dialogs::session_only() {
        let ledger = ledger::read();
        if ledger.first_board.is_some_and(|board| board.own) && !ledger.agents.contains_key("offered") && !ledger.agents.contains_key("first_message") {
            s.receipt.offer = Some(Offer::Waiting(s.ui.now + 90.0));
        }
    }
    if !crate::dialogs::session_only() && let Some(major) = major_of(board.file_format_version_at_load) {
        s.receipt.old_format = Some(OldFormat { project: project.to_owned(), major, copy: None });
    }
    if let Some(open) = first {
        let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let [_, _, width, height] = crate::shell::frame::Frame::of(s, s.ui.window_size).free();
        s.canvases[BOARD].set_viewport([f64::from(width), f64::from(height)]);
        s.fit(View::Board, open.animate);
        opened(s, &name, press_to_live_board_ms, footprints, layers, open.imported);
    }
    crate::shell::tour::arm_invitation(s);
}

pub(crate) fn settled(s: &State) -> bool {
    s.receipt.old_format.is_none()
}

pub(crate) fn opened(s: &mut State, name: &str, ms: u64, footprints: usize, layers: i32, imported: Option<(String, usize, bool)>) {
    let mut detail = format!("{}, {}.", words(footprints, "footprint"), words(layers as usize, "layer"));
    let mut action = ("Run checks", Action::RunDrc);
    if let Some((source, parts, keys)) = imported {
        detail.push_str(&format!(" Brought over from {source}: {}.", words(parts, "part")));
        if keys {
            detail.push_str(" Keys, scroll and motion now follow KiCad.");
            action = ("See what differs", Action::ComingFromKicad);
        }
    }
    s.receipt.check = Some(s.ui.next_toast);
    s.toast_for(format!("{name} opened in {}", format_ms(ms)), detail, Some(action), 8.0);
}

pub(crate) fn check_finished(s: &mut State, ms: u64, violations: usize) {
    crate::usage::took(s, kelvin_engine::usage::Timed::Check, ms);
    crate::usage::counted(s, crate::usage::Counter::Checks);
    if let Some(Offer::Waiting(due)) = &mut s.receipt.offer {
        *due = s.ui.now;
    }
    let Some(id) = s.receipt.check.take() else { return };
    ledger::record(Event::FirstCheck { ms, violations });
    let detail = match violations {
        0 => "No violations.".to_owned(),
        1 => "1 violation. Click it to go to it.".to_owned(),
        count => format!("{}. Click one to go to it.", words(count, "violation")),
    };
    toasts::dismiss(&mut s.ui.toasts, id, s.ui.now);
    s.toast_for(format!("Design rules checked in {}", format_ms(ms)), detail, None, 8.0);
}

pub(crate) fn cancel_open(s: &mut State) {
    if !matches!(s.opening, Opening::Loading { .. }) {
        return;
    }
    if s.engine.is_some() {
        s.opening = Opening::Ready;
        return;
    }
    s.opening = Opening::Empty;
    crate::project_manager::release(s, true);
    s.manager.files = None;
    s.switch_project(None);
    crate::project_manager::welcome::open(s);
}

pub(crate) fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    if let Opening::Loading { clock, .. } = &mut s.opening {
        return clock.tick(now, tx);
    }
    let Some(notice) = &mut s.receipt.old_format else { return agentbar::agent_offer(s, now, tx) };
    if s.engine.as_ref().is_none_or(|engine| engine.first_save_backup_running()) || !s.ui.toasts.is_empty() || s.checks.running.is_some() {
        return false;
    }
    let Some(copy) = &notice.copy else {
        let Some(wake) = s.waker.clone() else { return false };
        let project = notice.project.clone();
        let location = if s.ui.common.auto_backup_location == 1 { BackupLocation::UserDir } else { BackupLocation::ProjectDir };
        let enabled = s.ui.common.auto_backup_enabled;
        let (send, receive) = channel();
        notice.copy = Some(receive);
        kelvin_engine::threads::run_on_thread_or_here("kelvin-first-copy", move || {
            let copy = if enabled { existing_copy(&project, location) } else { None };
            let _ = send.send(copy);
            wake();
        });
        return false;
    };
    let copy = match copy.try_recv() {
        Err(TryRecvError::Empty) => return false,
        Err(TryRecvError::Disconnected) => None,
        Ok(copy) => copy,
    };
    let Some(notice) = s.receipt.old_format.take() else { return false };
    let Some(dir) = kelvin_engine::project::user_settings_dir() else { return false };
    if !ledger::remember_old_format(&dir, &notice.project) {
        return false;
    }
    old_format_toast(s, &notice.project, notice.major, copy.as_deref());
    true
}

fn major_of(version: i32) -> Option<&'static str> {
    match version {
        SEXPR_BOARD_FILE_VERSION.. => None,
        20250210.. => None,
        20240201.. => Some("KiCad 9"),
        20230410.. => Some("KiCad 8"),
        20211226.. => Some("KiCad 7"),
        _ => Some("an older KiCad"),
    }
}

fn old_format_toast(s: &mut State, project: &Path, major: &str, copy: Option<&Path>) {
    let name = project.file_stem().unwrap_or_default().to_string_lossy();
    let mut detail = format!("Kelvin saves it in KiCad 10's format, which {major} cannot open.");
    if let Some(copy) = copy {
        let folder = if copy.extension().is_some_and(|ext| ext == "zip") { copy.parent() } else { Some(copy) };
        if let Some(folder) = folder {
            let location = project.parent().and_then(|root| folder.strip_prefix(root).ok()).unwrap_or(folder);
            detail.push_str(&format!(" A copy from before the first save is in {}.", location.display()));
        }
    }
    s.say(crate::shell::feedback::Kind::Info, format!("{name} was made with {major}."), detail);
}

pub(crate) fn old_format_scene(s: &mut State) {
    use kelvin_engine::project::first_save::backup_before_first_save;
    use kelvin_engine::project::platform::LocalTime;

    let project = Path::new(crate::test_ref::demo_for("old-format", "ecc83/ecc83-pp.kicad_pro"));
    let opened = crate::shell::open::open(project, s.look(), None).expect("the old board opens");
    let (_, board) = opened.engine.design().board.as_ref().expect("the demo has a board");
    let major = major_of(board.file_format_version_at_load).expect("the scene uses a KiCad 9 board");
    let settings = AutoBackup { enabled: true, format: BackupFormat::Zip, location: BackupLocation::ProjectDir, limit_total_files: 0, limit_daily_files: 0, min_interval: 0, limit_total_size: 0 };
    backup_before_first_save(project, &settings, LocalTime::now()).expect("the scene backs up the private demo");
    s.install(opened);
    s.manager.shown = false;
    let copy = existing_copy(project, settings.location).expect("the backup exists");
    old_format_toast(s, project, major, Some(&copy));
}
