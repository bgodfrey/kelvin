use crate::shell::chrome::Cut;
use std::collections::HashSet;
use std::thread::JoinHandle;

use kelvin_engine::core::Engine;
use rune::{Cursor, El, col, el, row, text};
use rune_kit::Switch;
use serde_json::{Map, Value};

use super::super::keymap::Action;
use super::super::open::Opening;
use super::super::{State, View, chrome};
use crate::theme::{Colors, motion, radius, size, space, text as ty};

const SETTLE: f64 = 0.35;
const PROGRESS_AFTER: f64 = 0.1;
const LISTED: usize = 8;
pub const COMMAND: &str = "board.update_from_schematic";
const AUTO: &str = "Check the board after each edit";
const AUTO_OFF: &str = "When off, Kelvin compares the board with the schematic only when you ask.";

pub(super) struct Running {
    revision: u64,
    since: f64,
    job: JoinHandle<Result<Value, String>>,
}

#[derive(Default)]
pub struct Sync {
    seen: Option<(u64, f64)>,
    checked: Option<u64>,
    pub(super) running: Option<Running>,
    pub changes: Vec<Change>,
    pub problem: Option<String>,
    pub open: bool,
    pub off: bool,
    asked: Option<u64>,
    options: Map<String, Value>,
    replaces: bool,
    adds: bool,
    unlinks: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Danger,
    Notice,
    Action,
    Refused,
    Warning,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub kind: Kind,
    pub message: String,
    pub references: Vec<String>,
}

impl Change {
    pub fn count(&self) -> usize {
        self.references.len().max(1)
    }

    pub fn shown(&self) -> String {
        match self.references.as_slice() {
            [] | [_] => self.message.clone(),
            [a, b] => self.message.replacen(a, &format!("{a} and {b}"), 1),
            [a, b, c] => self.message.replacen(a, &format!("{a}, {b} and {c}"), 1),
            [a, b, rest @ ..] => self.message.replacen(a, &format!("{a}, {b} and {} more", rest.len()), 1),
        }
    }
}

#[derive(Default)]
pub struct Checked {
    pub changes: Vec<Change>,
    pub problem: Option<String>,
    pub replaces: bool,
    pub adds: bool,
    pub unlinks: usize,
}

fn group(groups: &mut Vec<(Kind, String, Change)>, kind: Kind, message: String, reference: Option<&str>) {
    let reference = reference.filter(|reference| !reference.is_empty() && message.contains(*reference));
    let template = reference.map_or_else(|| message.clone(), |reference| message.replacen(reference, "\u{0}", 1));
    match groups.iter_mut().find(|(known, pattern, _)| *known == kind && *pattern == template) {
        Some((_, _, change)) => change.references.extend(reference.map(str::to_owned)),
        None => groups.push((kind, template, Change { kind, message, references: reference.map(str::to_owned).into_iter().collect() })),
    }
}

pub fn changes_of(answer: &Value) -> Checked {
    let rows: Vec<&Value> = answer["report"].as_array().into_iter().flatten().collect();
    let references_of = |kind: &str| -> HashSet<&str> { rows.iter().filter(|row| row["kind"] == kind).filter_map(|row| row["reference"].as_str()).collect() };
    let (locked, replaced) = (references_of("footprint_locked"), references_of("change_footprint"));
    let kept: HashSet<&str> = answer["kept_footprints"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let failed: Vec<&str> = rows.iter().filter(|row| row["severity"] == "error").filter_map(|row| row["message"].as_str()).collect();
    let moved: Vec<(&str, &str, &str)> = answer["moved"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|moved| (moved["reference"].as_str().unwrap_or_default(), moved["sheet"].as_str().unwrap_or_default(), moved["placed"].as_str().unwrap_or_default()))
        .collect();
    let mut checked = Checked::default();
    let mut groups: Vec<(Kind, String, Change)> = Vec::new();
    for row in rows.iter() {
        let (severity, kind) = (row["severity"].as_str().unwrap_or_default(), row["kind"].as_str().unwrap_or_default());
        let message = row["message"].as_str().unwrap_or_default();
        let reference = row["reference"].as_str().unwrap_or_default();
        if severity == "info" || message.is_empty() {
            continue;
        }
        if severity == "error" {
            group(&mut groups, Kind::Refused, message.to_owned(), Some(reference));
            continue;
        }
        match kind {
            "dnp" if message.starts_with("Add ") && locked.contains(reference) => {
                group(&mut groups, Kind::Danger, format!("{reference} is locked: it keeps its footprint and becomes Do not place, which takes it off the BOM and the position files. Unlock it or turn on Override locks in Options…"), Some(reference));
            }
            "dnp" if message.starts_with("Add ") && failed.iter().any(|failure| failure.contains(&format!(" {reference} "))) => {
                group(&mut groups, Kind::Danger, format!("{reference} keeps its footprint and becomes Do not place, which takes it off the BOM and the position files."), Some(reference));
            }
            "dnp" if message.starts_with("Add ") && replaced.contains(reference) => {}
            "dnp" if message.starts_with("Remove ") && kept.contains(reference) => {}
            "dnp" if message.starts_with("Add ") => group(&mut groups, Kind::Notice, format!("{reference} becomes Do not place."), Some(reference)),
            "add_footprint" if moved.iter().any(|(moved, _, _)| message.starts_with(&format!("Add {moved} ("))) => {}
            "add_footprint" => {
                checked.adds = true;
                group(&mut groups, Kind::Action, message.to_owned(), None);
            }
            "update_symbol_association" => group(&mut groups, Kind::Action, format!("{reference}: the link to its schematic symbol updates."), Some(reference)),
            "change_footprint" => {
                checked.replaces = true;
                group(&mut groups, Kind::Action, message.to_owned(), Some(reference));
            }
            _ if severity == "action" => group(&mut groups, Kind::Action, message.to_owned(), Some(reference)),
            _ => group(&mut groups, Kind::Warning, message.to_owned(), Some(reference)),
        }
    }
    for (reference, sheet, placed) in moved {
        let message = format!("{placed} moved to sheet {sheet}: the board gets a second {reference}, unplaced and unrouted, and the placed {placed} loses its link. Re-link footprints by reference in Options… keeps the placed part.");
        group(&mut groups, Kind::Danger, message, None);
    }
    for orphan in answer["orphans"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        checked.unlinks += 1;
        group(&mut groups, Kind::Notice, format!("{orphan} has no symbol now: it stays on the board with its tracks, unlinked."), Some(orphan));
    }
    groups.sort_by_key(|(kind, _, _)| *kind);
    checked.changes = groups.into_iter().map(|(_, _, change)| change).collect();
    checked
}

fn watched(s: &State) -> bool {
    matches!(s.opening, Opening::Ready) && s.pcb.is_some() && s.sheets.is_some() && super::split::shows(s, View::Board) && s.tools.active.is_none() && s.engine.is_some()
}

pub(super) fn options(s: &mut State) -> Map<String, Value> {
    crate::dialogs::remembered_values(s, &crate::dialogs::pcb::UPDATE_PCB).unwrap_or_default()
}

fn take_result(s: &mut State, result: Result<Value, String>) {
    match result {
        Ok(answer) => {
            let checked = changes_of(&answer);
            (s.sync.changes, s.sync.problem, s.sync.replaces, s.sync.adds, s.sync.unlinks) = (checked.changes, checked.problem, checked.replaces, checked.adds, checked.unlinks);
        }
        Err(error) => {
            s.sync.changes.clear();
            s.sync.unlinks = 0;
            s.sync.problem = Some(error);
        }
    }
    if pending(s) == 0 && !s.sync.off {
        s.sync.open = false;
    }
}

fn start(s: &mut State, revision: u64, now: f64) {
    let options = options(s);
    let Some(engine) = s.engine.as_ref() else { return };
    let check = engine.update_check();
    let args = Value::Object(options.clone());
    s.sync.options = options;
    let Some(waker) = s.waker.clone() else {
        let result = check.run(&args).map_err(|error| error.to_string());
        s.sync.checked = Some(revision);
        return take_result(s, result);
    };
    let job = std::thread::Builder::new().name("kelvin-update-check".into()).spawn(move || {
        let result = check.run(&args).map_err(|error| error.to_string());
        waker();
        result
    });
    match job {
        Ok(job) => s.sync.running = Some(Running { revision, since: now, job }),
        Err(error) => take_result(s, Err(error.to_string())),
    }
}

fn finish(s: &mut State) -> bool {
    let Some(running) = s.sync.running.take_if(|running| running.job.is_finished()) else { return false };
    let result = running.job.join().unwrap_or_else(|_| Err("The check stopped before it finished.".into()));
    if s.engine.as_ref().map(Engine::revision) == Some(running.revision) {
        s.sync.checked = Some(running.revision);
        take_result(s, result);
    }
    true
}

pub(crate) fn baseline(s: &mut State) {
    let revision = s.engine.as_ref().map(Engine::revision);
    *s.sync = Sync { seen: revision.map(|revision| (revision, 0.0)), checked: revision, off: s.sync.off, ..Sync::default() };
}

pub fn toggle(s: &mut State) {
    s.sync.off = !s.sync.off;
    if s.sync.off {
        s.say(crate::shell::feedback::Kind::Mode, "Board check is off", AUTO_OFF);
    } else {
        s.say(crate::shell::feedback::Kind::Mode, "Board check is on", "Kelvin compares the board with the schematic after each edit.");
    }
}

pub fn check_now(s: &mut State) {
    let Some(revision) = s.engine.as_ref().map(Engine::revision) else { return };
    if s.sync.running.is_none() {
        s.sync.asked = Some(revision);
        start(s, revision, s.ui.now);
    }
}

pub fn poll(s: &mut State, now: f64) -> bool {
    let finished = finish(s);
    let Some(revision) = s.engine.as_ref().map(Engine::revision) else { return finished };
    if !watched(s) {
        return finished;
    }
    if s.sync.off {
        return finished || s.sync.running.is_some();
    }
    let Some((seen, at)) = s.sync.seen else { return finished };
    if seen != revision {
        s.sync.seen = Some((revision, now));
        return true;
    }
    if s.sync.running.is_some() {
        return true;
    }
    if s.sync.checked == Some(revision) {
        return finished;
    }
    if now - at >= SETTLE {
        start(s, revision, now);
    }
    true
}

pub fn checking(s: &State) -> bool {
    s.sync.running.is_some() || s.engine.as_ref().map(Engine::revision) != s.sync.checked
}

pub fn apply(s: &mut State) {
    let options = options(s);
    if options != s.sync.options {
        s.sync.checked = None;
    }
    if checking(s) {
        return;
    }
    let unlinks = s.sync.unlinks;
    let count = pending(s).saturating_sub(unlinks);
    let before = s.engine.as_ref().map(Engine::revision);
    s.run_command(COMMAND, Value::Object(options));
    if s.engine.as_ref().map(Engine::revision) != before {
        s.sync.open = false;
        s.say(crate::shell::feedback::Kind::HiddenEdit { undo: false }, "Board updated from the schematic", applied_words(count, unlinks));
    }
}

fn applied_words(count: usize, unlinks: usize) -> String {
    let changes = format!("{count} {}", if count == 1 { "change" } else { "changes" });
    match (count, unlinks) {
        (_, 0) => format!("{changes} applied as one step. Undo reverts all of them."),
        (0, 1) => "1 footprint without a symbol loses its link. Undo reverts it.".to_owned(),
        (0, many) => format!("{many} footprints without a symbol lose their link. Undo reverts all of it."),
        (_, unlinks) => format!("{changes} applied as one step, and {}. Undo reverts all of it.", if unlinks == 1 { "1 footprint without a symbol loses its link".to_owned() } else { format!("{unlinks} footprints without a symbol lose their link") }),
    }
}

pub fn pending(s: &State) -> usize {
    s.sync.changes.iter().filter(|change| !matches!(change.kind, Kind::Refused | Kind::Warning)).map(Change::count).sum()
}

pub(super) fn promise(s: &State) -> String {
    let mut lines = Vec::new();
    let dangers = s.sync.changes.iter().any(|change| change.kind == Kind::Danger);
    if !dangers && !s.sync.replaces {
        lines.push("Placement and routing stay.");
    } else if s.sync.replaces {
        lines.push("A replaced footprint keeps its place; tracks on pads that it no longer has stay unconnected.");
    }
    if s.sync.adds {
        lines.push("New footprints arrive beside the board, unrouted.");
    }
    lines.push(if s.sync.options.get("delete_extra_footprints").and_then(Value::as_bool) == Some(true) { "Footprints without a symbol are deleted." } else { "Footprints without a symbol are kept." });
    let mut text = lines.join(" ");
    let changed = crate::dialogs::pcb::changed_options(&s.sync.options);
    if !changed.is_empty() {
        text.push_str(&format!(" Uses your options: {}.", changed.join(", ")));
    }
    text
}

fn dot_of(c: &Colors, kind: Kind) -> rune::Color {
    match kind {
        Kind::Danger | Kind::Refused => c.error,
        Kind::Notice => c.accent,
        Kind::Action => c.ink_muted,
        Kind::Warning => c.warning,
    }
}

fn change_row(c: &Colors, change: &Change) -> El {
    let ink = if change.kind == Kind::Danger { ty::LABEL_STRONG } else { ty::LABEL };
    row().gap(space::ROW_PAD)
        .items_start()
        .min_h(space::ROW_H - space::ROW_PAD)
        .child(el().mt(space::ROW_PAD - 2.0).size(size::DOT, size::DOT).radius(radius::FULL).fill(dot_of(c, change.kind)).a11y_hidden())
        .child(text(change.shown()).font(ink).color(c.ink).wrap().min_w(0.0).grow(1.0))
}

fn badge(s: &State, c: &Colors, count: usize, busy: bool) -> El {
    let open = s.sync.open;
    let danger = s.sync.changes.iter().any(|change| change.kind == Kind::Danger);
    let words = match (busy, count) {
        (true, _) => "Checking board updates…".to_owned(),
        (false, 1) => "1 board update from the schematic".to_owned(),
        (false, count) => format!("{count} board updates from the schematic"),
    };
    let dot = if busy { c.ink_muted } else if danger { c.error } else { c.accent };
    disclosure_row(c, "sync-badge", words, dot, if busy { c.ink_muted } else { c.ink }, open)
}

fn disclosure_row(c: &Colors, key: &'static str, words: String, dot: rune::Color, ink: rune::Color, open: bool) -> El {
    row().key(key)
        .h(space::ROW_H)
        .px(space::ROW_PAD + 2.0)
        .gap(space::ROW_PAD)
        .items_center()
        .radius(radius::ROW)
        .role("button")
        .label("Board updates from the schematic")
        .focus_selected(open)
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .motion(motion::FAST)
        .on_press_tx(|s: &mut State, tx| {
            tx.instant();
            s.sync.open = !s.sync.open;
        })
        .child(el().size(size::STATUS_DOT, size::STATUS_DOT).radius(radius::FULL).fill(dot).a11y_hidden())
        .child(text(words).font(ty::LABEL_STRONG).color(ink))
        .child(chrome::disclosure(c, open))
}

fn auto_row(s: &State) -> El {
    let c = &s.theme.c;
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .child(text(AUTO).font(ty::LABEL_STRONG).color(c.ink))
        .child(text(AUTO_OFF).font(ty::LABEL).color(c.ink_muted).wrap());
    let switch = Switch::new(!s.sync.off).label(AUTO).hide_label().on_toggle(|s: &mut State| s.sync.off = !s.sync.off).build(&s.theme.kit).key("sync-auto");
    row().px(space::ROW_PAD + 2.0).py(space::ROW_PAD - 2.0).gap(space::EDGE).items_center().child(words).child(switch)
}

fn rule(c: &Colors) -> El {
    el().h(0.5).mx(space::ROW_PAD - 2.0).fill(c.rule)
}

fn surface(c: &Colors) -> El {
    chrome::surface(c).key("sync").padding(space::STRIP_PAD).gap(space::STRIP_GAP).max_w(size::POPOVER_W).transition(motion::fade(motion::MODERATE, motion::FAST_EXIT))
}

fn off_view(s: &State, busy: bool) -> El {
    let c = &s.theme.c;
    let open = s.sync.open;
    let words = if busy { "Checking board updates…" } else { "Board check is off" };
    let head = disclosure_row(c, "sync-badge", words.to_owned(), c.ink_muted, if busy { c.ink_muted } else { c.ink }, open);
    let mut panel = surface(c).child(head);
    if open {
        let revision = s.engine.as_ref().map(Engine::revision);
        let answered = s.sync.running.is_none() && s.sync.checked == revision && s.sync.asked == revision;
        let found = s.sync.problem.clone().or_else(|| s.sync.changes.iter().find(|change| change.kind == Kind::Refused).map(Change::shown)).unwrap_or_else(|| "No board updates to apply.".to_owned());
        let line = if answered { found } else { "The board is not compared with the schematic after edits.".to_owned() };
        let idle = s.sync.running.is_none();
        let check = chrome::button_if(&s.theme.kit, "sync-check", if idle { "Check now" } else { "Checking…" }, chrome::Weight::Secondary, idle).on_press(check_now);
        let body = col().px(space::ROW_PAD + 2.0).py(space::ROW_PAD - 2.0).gap(space::ROW_PAD + 2.0).child(text(line).font(ty::LABEL).color(c.ink_muted).wrap()).child(row().justify_end().child(check));
        panel = panel.child(rule(c)).child(body).child(rule(c)).child(auto_row(s));
    }
    panel.clip_rounded(radius::PANEL)
}

fn quiet_pill(c: &Colors, words: String, dot: rune::Color) -> El {
    chrome::pill(c)
        .key("sync")
        .px(space::EDGE)
        .gap(space::ROW_PAD)
        .help(words.clone())
        .transition(motion::fade(motion::MODERATE, motion::FAST_EXIT))
        .child(el().size(size::STATUS_DOT, size::STATUS_DOT).radius(radius::FULL).fill(dot).a11y_hidden())
        .child(Cut::Tail.text(words).font(ty::LABEL).color(c.ink_muted).max_w(size::POPOVER_W - space::DIALOG_PAD * 2.0))
}

pub fn view(s: &State) -> Option<El> {
    if !watched(s) {
        return None;
    }
    let count = pending(s);
    let c = &s.theme.c;
    let k = &s.theme.kit;
    let busy = s.sync.running.as_ref().is_some_and(|running| s.ui.now - running.since >= PROGRESS_AFTER);
    let refused = s.sync.changes.iter().find(|change| change.kind == Kind::Refused).map(Change::shown);
    if s.sync.off && (checking(s) || count == 0) {
        return Some(off_view(s, busy));
    }
    if count == 0 {
        return match (s.sync.problem.clone().or(refused), busy) {
            (_, true) => Some(quiet_pill(c, "Checking the board against the schematic…".to_owned(), c.ink_muted)),
            (Some(problem), false) => Some(quiet_pill(c, problem, c.warning)),
            (None, false) => None,
        };
    }
    let stale = checking(s);
    let mut panel = surface(c).child(badge(s, c, count, busy));
    if s.sync.open {
        let more = s.sync.changes.len().saturating_sub(LISTED);
        let list = col().key("sync-list")
            .px(space::ROW_PAD + 2.0)
            .py(space::ROW_PAD - 2.0)
            .gap(space::STRIP_PAD)
            .children(s.sync.changes.iter().take(LISTED).map(|change| change_row(c, change)))
            .children((more > 0).then(|| text(format!("and {more} more")).font(ty::LABEL).color(c.ink_muted)));
        let keeps = text(promise(s)).font(ty::LABEL).color(c.ink_muted).wrap();
        let label = if stale { "Checking…".to_owned() } else { format!("Update board ({count})") };
        let update = chrome::button_if(k, "sync-apply", &label, chrome::Weight::Primary, !stale).on_press(apply);
        let buttons = row().gap(space::BUTTON_GAP)
            .justify_end()
            .child(chrome::button(k, "sync-options", "Options…", chrome::Weight::Secondary).on_press(|s: &mut State| s.run(Action::UpdatePcbFromSchematic)))
            .child(update);
        panel = panel.child(rule(c)).child(list).child(col().px(space::ROW_PAD + 2.0).pb(space::ROW_PAD - 2.0).gap(space::ROW_PAD + 2.0).child(keeps).child(buttons)).child(rule(c)).child(auto_row(s));
    }
    Some(panel.clip_rounded(radius::PANEL))
}
