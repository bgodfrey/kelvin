use crate::shell::explain::{ErrorKind, Explained, explain};
use kelvin_engine::core::{CommandError, Engine};
use rune::{LiveRegion, Tx};

use super::State;
use super::history;
use super::keymap::Action;
use super::status_flash::Field;
use super::toasts::{self, Toast};
use super::words;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    CanvasEdit,
    HiddenEdit { undo: bool },
    Undo,
    Redo,
    Refusal { near: Option<String> },
    DialogResult,
    CheckResult,
    Progress,
    Saved,
    SaveFailed,
    LoadFailed,
    Mode,
    ToolInstruction,
    Info,
    Agent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Nowhere,
    ToastOnce,
    ToastSticky,
    StatusCaption,
    Inline,
    DialogReport,
    StatusChip,
    StatusJob,
    StatusWord,
    StatusFlash,
    Hint,
}

#[cfg(test)]
pub(crate) const ROUTES: &[(&str, Surface)] = &[
    ("CanvasEdit", Surface::Nowhere),
    ("HiddenEdit", Surface::ToastOnce),
    ("Undo", Surface::StatusCaption),
    ("Redo", Surface::StatusCaption),
    ("Refusal", Surface::ToastSticky),
    ("DialogResult", Surface::DialogReport),
    ("CheckResult", Surface::StatusChip),
    ("Progress", Surface::StatusJob),
    ("Saved", Surface::StatusWord),
    ("SaveFailed", Surface::ToastSticky),
    ("LoadFailed", Surface::ToastSticky),
    ("Mode", Surface::StatusFlash),
    ("ToolInstruction", Surface::Hint),
    ("Info", Surface::ToastOnce),
    ("Agent", Surface::StatusChip),
];

pub(crate) fn surface(kind: &Kind) -> Surface {
    match kind {
        Kind::CanvasEdit => Surface::Nowhere,
        Kind::HiddenEdit { .. } => Surface::ToastOnce,
        Kind::Undo | Kind::Redo => Surface::StatusCaption,
        Kind::Refusal { near: Some(_) } => Surface::Inline,
        Kind::Refusal { near: None } => Surface::ToastSticky,
        Kind::DialogResult => Surface::DialogReport,
        Kind::CheckResult => Surface::StatusChip,
        Kind::Progress => Surface::StatusJob,
        Kind::Saved => Surface::StatusWord,
        Kind::SaveFailed | Kind::LoadFailed => Surface::ToastSticky,
        Kind::Mode => Surface::StatusFlash,
        Kind::ToolInstruction => Surface::Hint,
        Kind::Info => Surface::ToastOnce,
        Kind::Agent => Surface::StatusChip,
    }
}

pub(crate) const CAPTION_HOLD: f64 = 1.2;
pub(crate) const UNDO_HOLD: f64 = 2.0;
pub(crate) const SAVED_HOLD: f64 = 1.2;

#[derive(Default)]
pub struct Feedback {
    pub history_open: bool,
    pub history_expanded: Option<usize>,
    pub caption_flash: Option<(String, f64)>,
    pub caption_seen: Option<(String, String)>,
    pub caption_at: Option<f64>,
    pub saved_at: Option<f64>,
    pub inline: Option<(String, String)>,
    pub footprint_offer: Option<(String, String)>,
    pub footprint_project: Option<std::path::PathBuf>,
    pub footprint_offers: Vec<(String, String)>,
    pub footprint_offered: std::collections::HashSet<String>,
    pub problems: std::collections::VecDeque<Problem>,
    pub command: Option<&'static str>,
    pub graphics: Option<String>,
    pub next_problem: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DocId {
    File(std::path::PathBuf),
    Unsaved(u64),
}

pub(crate) fn identify(board: Option<&std::path::Path>, dir: &std::path::Path, project: &str, nonce: u64) -> DocId {
    let file = match board {
        Some(path) => path.to_path_buf(),
        None => dir.join(format!("{project}.kicad_pro")),
    };
    if file.is_file() { DocId::File(file) } else { DocId::Unsaved(nonce) }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub id: u64,
    pub kind: &'static str,
    pub command: Option<&'static str>,
    pub class: &'static str,
    pub count: u32,
    pub document: Option<DocId>,
    pub note: String,
}

fn class_of(detail: &str) -> &'static str {
    let lower = detail.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    if has(&["read-only", "permission denied", "access is denied"]) {
        "permission denied"
    } else if has(&["not found", "no such file", "missing", "cannot find"]) {
        "not found"
    } else if has(&["network", "offline", "timed out", "connection"]) {
        "network"
    } else if has(&["parse", "invalid", "syntax", "unexpected", "malformed"]) {
        "invalid content"
    } else {
        "other"
    }
}

impl Feedback {
    fn record_problem(&mut self, kind: &'static str, class: &'static str, document: Option<DocId>, note: String) {
        let command = self.command;
        let same = |held: &Problem| held.kind == kind && held.command == command && held.class == class && held.document == document;
        let count = self.problems.iter().position(same).and_then(|at| self.problems.remove(at)).map_or(1, |held| held.count + 1);
        self.next_problem += 1;
        self.problems.push_back(Problem { id: self.next_problem, kind, command, class, count, document, note });
        while self.problems.len() > PROBLEMS_KEPT {
            self.problems.pop_front();
        }
    }
}

pub(crate) const PROBLEMS_KEPT: usize = 50;

fn joined(title: &str, detail: &str) -> String {
    if detail.is_empty() {
        title.to_owned()
    } else if title.is_empty() {
        detail.to_owned()
    } else {
        format!("{title}: {detail}")
    }
}

fn mode_field(title: &str, detail: &str) -> Option<Field> {
    let words = format!("{title} {detail}").to_lowercase();
    if words.contains("contrast") || words.contains("other layers") {
        Some(Field::Contrast)
    } else if words.contains("grid") {
        Some(Field::Grid)
    } else if words.contains("snap") {
        Some(Field::Snap)
    } else if words.contains("line") {
        Some(Field::Lines)
    } else if words.contains("layer") {
        Some(Field::Layer)
    } else {
        None
    }
}

impl State {
    pub(crate) fn document_id(&self) -> Option<DocId> {
        let design = self.engine.as_ref()?.design();
        let project = design.schematic.as_ref().map_or("", |schematic| schematic.project_name.as_str());
        Some(identify(design.board.as_ref().map(|(path, _)| path.as_path()), &design.dir, project, self.engine_nonce))
    }

    pub(crate) fn say_partly_loaded(&mut self, engine: &Engine) {
        let not_shown = engine.unread_notices();
        if !not_shown.is_empty() {
            self.say(Kind::LoadFailed, "Not everything in this file is shown", not_shown.join("\n"));
        }
        let incomplete: Vec<&str> = engine.design().schematic.iter().flat_map(|schematic| &schematic.screens).filter_map(|loaded| Some(loaded.screen.load_error.as_ref()?.error.as_str())).collect();
        if !incomplete.is_empty() {
            self.say(Kind::LoadFailed, "Sheet not loaded completely", incomplete.join("\n"));
        }
    }

    pub(crate) fn say(&mut self, kind: Kind, title: impl Into<String>, detail: impl Into<String>) {
        let title = title.into();
        let detail = detail.into();
        let now = self.ui.now;
        let failed = match kind {
            Kind::Refusal { .. } => Some("refused"),
            Kind::SaveFailed => Some("save failed"),
            Kind::LoadFailed => Some("load failed"),
            _ => None,
        };
        if let Some(failed) = failed {
            let document = self.document_id();
            let note = joined(&title, &detail);
            self.ui.feedback.record_problem(failed, class_of(&detail), document, note);
        }
        match surface(&kind) {
            Surface::Nowhere | Surface::DialogReport | Surface::StatusChip | Surface::StatusJob | Surface::Hint => {}
            Surface::ToastOnce => {
                let undo = matches!(kind, Kind::HiddenEdit { undo: true });
                self.push_toast_kind(title, detail, undo, None, false, None, None);
            }
            Surface::ToastSticky => {
                self.push_toast_kind(title, detail, false, None, true, None, None);
            }
            Surface::StatusCaption => {
                let text = if detail.is_empty() { title } else { format!("{title} {detail}") };
                self.ui.feedback.caption_flash = Some((text, now));
            }
            Surface::Inline => {
                let near = match &kind {
                    Kind::Refusal { near } => near.clone().unwrap_or_default(),
                    _ => String::new(),
                };
                self.ui.feedback.inline = Some((near, joined(&title, &detail)));
            }
            Surface::StatusWord => {
                self.ui.feedback.saved_at = Some(now);
            }
            Surface::StatusFlash => match mode_field(&title, &detail) {
                Some(field) => self.ui.status_flash = Some((field, now)),
                None => self.push_toast_kind(title, detail, false, None, false, None, None),
            },
        }
    }

    pub(crate) fn say_history(&mut self, redo: bool, applied: Result<String, &'static str>) {
        match applied {
            Ok(description) => self.say(if redo { Kind::Redo } else { Kind::Undo }, format!("{}: {description}", if redo { "Redid" } else { "Undid" }), ""),
            Err(reason) => self.say(Kind::Info, if redo { "Nothing to redo" } else { "Nothing to undo" }, reason),
        }
    }

    pub(crate) fn say_refusal(&mut self, title: &str, command: &str, error: &CommandError) {
        let issue = explain(ErrorKind::Engine(&self.names(), error), &format!("{title} ({command}): {error}"), None);
        self.say_error(issue);
    }

    pub(crate) fn say_error(&mut self, issue: Explained) {
        self.push_toast_kind(issue.title, issue.cause, false, issue.next, true, Some(issue.details), None);
    }

    pub(crate) fn say_applied(&mut self, commands: &[&str], applied: Result<Option<(String, usize)>, String>) {
        match applied {
            Ok(Some((description, _))) if matches!(commands, ["board.place_tuning_pattern"] | ["board.move_tuning_pattern"]) => {
                let detail = super::tools::meander::tuning_detail(self, commands[0] == "board.move_tuning_pattern").unwrap_or_default();
                self.say(Kind::HiddenEdit { undo: true }, description, detail);
            }
            Ok(Some(_)) if commands.iter().all(|command| words::answers_in_place(command)) => {
                self.say(Kind::CanvasEdit, "", "");
            }
            Ok(Some((description, count))) => {
                let detail = format!("{count} {} changed.", if count == 1 { "item" } else { "items" });
                if self.palette.form.is_some() || super::modal_open(self) {
                    self.say(Kind::DialogResult, description, detail);
                } else {
                    self.say(Kind::HiddenEdit { undo: true }, description, detail);
                }
            }
            Ok(None) => {}
            Err(error) => {
                self.say(Kind::Refusal { near: None }, "Not done", error);
            }
        }
    }

    pub(crate) fn say_with_action(&mut self, title: impl Into<String>, detail: impl Into<String>, action: (&'static str, Action)) {
        self.push_toast_kind(title.into(), detail.into(), false, Some(action), false, None, None);
    }

    pub(crate) fn say_kept(&mut self, title: impl Into<String>, detail: impl Into<String>, action: (&'static str, Action)) {
        self.push_toast_kind(title.into(), detail.into(), false, Some(action), true, None, None);
    }

    pub(crate) fn toast_for(&mut self, title: impl Into<String>, detail: impl Into<String>, action: Option<(&'static str, Action)>, lifetime: f64) {
        self.push_toast_kind(title.into(), detail.into(), false, action, false, None, Some(lifetime));
    }

    fn push_toast_kind(&mut self, title: String, detail: String, undo: bool, action: Option<(&'static str, Action)>, sticky: bool, details: Option<String>, lifetime: Option<f64>) {
        let id = self.ui.next_toast;
        self.ui.next_toast += 1;
        let now = self.ui.now;
        toasts::push(
            &mut self.ui.toasts,
            Toast {
                id,
                title,
                detail,
                details,
                undo,
                action,
                born: now,
                leaving: false,
                sticky,
                hover_since: None,
                held: 0.0,
                started: false,
                announced: false,
                lifetime,
            },
            now,
        );
    }
}

#[cfg(test)]
pub(crate) fn inline_note<'a>(s: &'a State, near: &str) -> Option<&'a str> {
    s.ui.feedback.inline.as_ref().filter(|(key, _)| key == near).map(|(_, note)| note.as_str())
}

pub(crate) fn caption_override(s: &State) -> Option<&str> {
    s.ui.feedback.caption_flash.as_ref().filter(|(_, at)| s.ui.now - *at < UNDO_HOLD).map(|(text, _)| text.as_str())
}

pub(crate) fn caption_lit(s: &State) -> bool {
    caption_override(s).is_some() || s.ui.feedback.caption_at.is_some_and(|at| s.ui.now - at < CAPTION_HOLD)
}

pub(crate) fn saved_lit(s: &State) -> bool {
    s.ui.feedback.saved_at.is_some_and(|at| s.ui.now - at < SAVED_HOLD)
}

pub(crate) fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let mut changed = toasts::expire(&mut s.ui.toasts, now);
    if super::footprint_offer::show_next(s) {
        changed = true;
    }
    if let Some(due) = toasts::shown(&s.ui.toasts).and_then(|at| toasts::ends_at(&s.ui.toasts[at])) {
        tx.wake_at(due);
    }
    if let Some(head) = toasts::shown(&s.ui.toasts).and_then(|at| s.ui.toasts.get_mut(at)) {
        if !head.announced {
            head.announced = true;
            let how = if head.sticky { LiveRegion::Assertive } else { LiveRegion::Polite };
            tx.announce(toasts::announce_words(head), how);
            changed = true;
        }
    }
    let current = history::last_action(s);
    if current != s.ui.feedback.caption_seen {
        if s.ui.feedback.caption_seen.is_some() {
            s.ui.feedback.caption_at = Some(now);
            changed = true;
        }
        s.ui.feedback.caption_seen = current;
    }
    match s.ui.feedback.caption_at {
        Some(at) if now - at >= CAPTION_HOLD => {
            s.ui.feedback.caption_at = None;
            changed = true;
        }
        Some(at) => tx.wake_at(at + CAPTION_HOLD),
        None => {}
    }
    match s.ui.feedback.caption_flash {
        Some((_, at)) if now - at >= UNDO_HOLD => {
            s.ui.feedback.caption_flash = None;
            changed = true;
        }
        Some((_, at)) => tx.wake_at(at + UNDO_HOLD),
        None => {}
    }
    match s.ui.feedback.saved_at {
        Some(at) if now - at >= SAVED_HOLD => {
            s.ui.feedback.saved_at = None;
            changed = true;
        }
        Some(at) => tx.wake_at(at + SAVED_HOLD),
        None => {}
    }
    changed
}

#[cfg(test)]
mod tests {
    use kelvin_engine::core::{Call, COMMANDS};
    use serde_json::json;

    use super::*;
    use crate::shell::layout_tests::open_pic;
    use crate::shell::{BOARD, View};

    fn reset(s: &mut State) {
        s.ui.toasts.clear();
        s.ui.feedback.caption_flash = None;
        s.ui.feedback.saved_at = None;
        s.ui.feedback.inline = None;
    }

    fn has(rt: &rune::Runtime<State>, key: &str) -> bool {
        rt.elements().iter().any(|e| e.key.as_deref() == Some(key))
    }

    fn toast_shown(rt: &rune::Runtime<State>) -> bool {
        rt.elements().iter().any(|e| e.key.as_deref().is_some_and(|key| key.starts_with("toast") && key != "toasts"))
    }

    fn text_of(rt: &rune::Runtime<State>, key: &str) -> Option<String> {
        rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).and_then(|e| e.text.clone())
    }

    fn any_text_contains(rt: &rune::Runtime<State>, needle: &str) -> bool {
        rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|text| text.contains(needle)))
    }

    fn frames(rt: &mut rune::Runtime<State>, n: usize) {
        for _ in 0..n {
            rt.frame(1.0 / 60.0);
        }
    }

    #[test]
    fn an_event_is_announced_by_one_surface() {
        let label = "an_event_is_announced_by_one_surface";
        let mut rt = open_pic(1440.0, 900.0);
        let mut footprints: Vec<String> = Vec::new();
        rt.update(|s: &mut State, _| {
            s.set_view(View::Board);
            footprints = s
                .engine
                .as_ref()
                .and_then(|engine| engine.design().board.as_ref())
                .map(|(_, board)| board.footprints.iter().take(4).map(|footprint| footprint.uuid.to_string()).collect())
                .unwrap_or_default();
        });
        assert!(footprints.len() >= 4, "{label}: pic_programmer footprints");
        let count = |pill: bool, sentence: bool, s: &State| -> usize {
            (!s.ui.toasts.is_empty()) as usize + caption_override(s).is_some() as usize + pill as usize + sentence as usize
        };
        let case = |rt: &mut rune::Runtime<State>, name: &str| {
            frames(rt, 3);
            let mut seen = 0usize;
            let mut toast_undo = false;
            let mut toast_detail = String::new();
            let mut flag = false;
            let pill = has(rt, "tool-hint");
            let sentence = text_of(rt, "rail-tool").is_some_and(|text| text.contains("click"));
            rt.update(|s: &mut State, _| {
                seen = count(pill, sentence, s);
                toast_undo = s.ui.toasts.first().map_or(false, |toast| toast.undo);
                toast_detail = s.ui.toasts.first().map_or_default(|toast| toast.detail.clone());
                flag = saved_lit(s);
            });
            assert!(seen <= 1, "{label}: {name} announced by {seen} surfaces");
            (seen, toast_undo, toast_detail, flag)
        };
        rt.update(|s: &mut State, _| {
            reset(s);
            s.engine_call(Call { command: "item.move".into(), args: json!({ "ids": [footprints[0]], "dx": 40_000, "dy": 0 }) });
        });
        let (seen, ..) = case(&mut rt, "move");
        assert_eq!(seen, 0, "{label}: a canvas move announces nowhere");
        assert!(!toast_shown(&rt), "{label}: a canvas move shows no toast element");
        rt.update(|s: &mut State, _| {
            reset(s);
            s.engine_call(Call { command: "item.move".into(), args: json!({ "ids": [footprints[0]], "dx": 1_000_000, "dy": 0 }) });
        });
        let (seen, undo, detail, _) = case(&mut rt, "move of a routed part");
        assert_eq!(seen, 1, "{label}: a move of a routed part offers repair once");
        assert!(!undo);
        assert_eq!(detail, "Repair around it");
        rt.update(|s: &mut State, _| {
            assert_eq!(s.ui.toasts.len(), 1);
            assert!(matches!(s.ui.toasts[0].action, Some(("Repair", Action::RepairMoved))));
        });
        rt.update(|s: &mut State, _| {
            reset(s);
            s.engine_call(Call { command: "board_item.duplicate".into(), args: json!({ "ids": [footprints[1]], "dx": 2_000_000, "dy": 0 }) });
        });
        let (seen, ..) = case(&mut rt, "duplicate");
        assert_eq!(seen, 0, "{label}: a duplicate on the canvas announces nowhere");
        rt.update(|s: &mut State, _| {
            reset(s);
            s.engine_call(Call { command: "item.delete".into(), args: json!({ "ids": [footprints[2]] }) });
        });
        let (seen, undo, detail, _) = case(&mut rt, "delete");
        assert_eq!(seen, 1, "{label}: a delete announces once");
        assert!(toast_shown(&rt), "{label}: a delete shows the toast");
        assert!(undo, "{label}: a delete toast carries Undo: {detail}");
        assert!(detail.ends_with("changed."), "{label}: a delete toast counts the change: {detail}");
        rt.update(|s: &mut State, _| {
            reset(s);
            s.say_applied(&["board.autoplace_selected"], Ok(Some(("Place Selected Footprints".to_owned(), 2))));
        });
        let (seen, undo, detail, _) = case(&mut rt, "autoplace");
        assert_eq!((seen, undo), (1, true), "{label}: autoplace is one toast with Undo");
        assert_eq!(detail, "2 items changed.", "{label}");
        rt.update(|s: &mut State, _| {
            reset(s);
            s.engine_call(Call { command: "schematic.annotate".into(), args: json!({}) });
        });
        let (seen, ..) = case(&mut rt, "annotate");
        assert_eq!(seen, 1, "{label}: annotate is one toast");
        rt.update(|s: &mut State, _| {
            reset(s);
            s.engine_call(Call { command: "zone.fill".into(), args: json!({}) });
        });
        let (seen, ..) = case(&mut rt, "fill zones");
        assert_eq!(seen, 1, "{label}: filling zones is one toast");
        rt.update(|s: &mut State, _| {
            reset(s);
            s.engine_call(Call { command: "item.move".into(), args: json!({ "ids": [footprints[3]], "dx": 1_000_000, "dy": 0 }) });
        });
        frames(&mut rt, 3);
        rt.update(|s: &mut State, _| {
            reset(s);
            s.run(Action::Undo);
        });
        frames(&mut rt, 3);
        let mut override_text = String::new();
        let mut toasts = 1usize;
        rt.update(|s: &mut State, _| {
            override_text = caption_override(s).unwrap_or_default().to_owned();
            toasts = s.ui.toasts.len();
        });
        assert!(override_text.starts_with("Undid:"), "{label}: undo flashes in the caption: {override_text}");
        assert_eq!(toasts, 0, "{label}: undo shows no toast");
        rt.update(|s: &mut State, _| {
            reset(s);
            s.say(Kind::Saved, "Saved", "pic_programmer.kicad_pcb");
        });
        let (seen, .., saved) = case(&mut rt, "save");
        assert_eq!(seen, 0, "{label}: a save shows no toast");
        assert!(saved, "{label}: a save lights the Edited/Saved word");
    }

    fn kind_named(name: &str) -> Kind {
        match name {
            "CanvasEdit" => Kind::CanvasEdit,
            "HiddenEdit" => Kind::HiddenEdit { undo: true },
            "Undo" => Kind::Undo,
            "Redo" => Kind::Redo,
            "Refusal" => Kind::Refusal { near: None },
            "DialogResult" => Kind::DialogResult,
            "CheckResult" => Kind::CheckResult,
            "Progress" => Kind::Progress,
            "Saved" => Kind::Saved,
            "SaveFailed" => Kind::SaveFailed,
            "LoadFailed" => Kind::LoadFailed,
            "Mode" => Kind::Mode,
            "ToolInstruction" => Kind::ToolInstruction,
            "Info" => Kind::Info,
            "Agent" => Kind::Agent,
            other => panic!("unknown kind {other}"),
        }
    }

    fn docs_surface(speaks: &str) -> Surface {
        if speaks.contains("nowhere new") {
            Surface::Nowhere
        } else if speaks.contains("one toast with Undo") {
            Surface::ToastOnce
        } else if speaks.contains("last-action slot for 2 s") {
            Surface::StatusCaption
        } else if speaks.contains("inline at") {
            Surface::Inline
        } else if speaks.contains("dialog's own report") {
            Surface::DialogReport
        } else if speaks.contains("Checks button") || speaks.contains("presence chip") {
            Surface::StatusChip
        } else if speaks.contains("job item") {
            Surface::StatusJob
        } else if speaks.contains("pointer hint") {
            Surface::Hint
        } else if speaks.contains("flashes") {
            Surface::StatusFlash
        } else if speaks.contains("Edited") {
            Surface::StatusWord
        } else if speaks.contains("error toast") {
            Surface::ToastSticky
        } else if speaks.contains("one toast") {
            Surface::ToastOnce
        } else {
            panic!("unmapped speaks cell: {speaks}")
        }
    }

    #[test]
    fn every_kind_has_a_surface_and_the_table_in_the_docs_matches() {
        let label = "every_kind_has_a_surface_and_the_table_in_the_docs_matches";
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/polish/principles.md");
        let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let names = [
            "CanvasEdit", "HiddenEdit", "Undo", "Redo", "Refusal", "DialogResult", "CheckResult", "Progress", "Saved", "SaveFailed", "LoadFailed", "Mode",
            "ToolInstruction", "Info", "Agent",
        ];
        let mut doc_kinds: Vec<&str> = Vec::new();
        for line in text.lines() {
            if !line.starts_with("| `") {
                continue;
            }
            let cells: Vec<&str> = line.split('|').collect();
            if cells.len() < 5 {
                continue;
            }
            let speaks = cells[3];
            let expected = docs_surface(speaks);
            for token in cells[1].split('`').skip(1).step_by(2) {
                let name = token.trim().trim_end_matches(',');
                if names.contains(&name) {
                    doc_kinds.push(name);
                    let kind = if name == "Refusal" { Kind::Refusal { near: Some("field".to_owned()) } } else { kind_named(name) };
                    assert_eq!(surface(&kind), expected, "{label}: {name} in the docs table");
                }
            }
        }
        let mut routed: Vec<&str> = ROUTES.iter().map(|(name, _)| *name).collect();
        routed.sort_unstable();
        doc_kinds.sort_unstable();
        doc_kinds.dedup();
        assert_eq!(doc_kinds, routed, "{label}: the docs name every routed kind and no other");
        for (name, routed_surface) in ROUTES {
            assert_eq!(surface(&kind_named(name)), *routed_surface, "{label}: ROUTES agrees with surface() for {name}");
        }
        assert_eq!(surface(&Kind::Refusal { near: Some("field".to_owned()) }), Surface::Inline, "{label}: a refusal with a field speaks inline");
        let mut blank = State::blank();
        blank.say(Kind::Refusal { near: Some("field".to_owned()) }, "Not done", "Locked.");
        assert_eq!(inline_note(&blank, "field"), Some("Not done: Locked."), "{label}: the inline refusal waits at its field");
        assert!(blank.ui.toasts.is_empty(), "{label}: an inline refusal shows no toast");
        assert_eq!(surface(&Kind::HiddenEdit { undo: false }), Surface::ToastOnce, "{label}");
    }

    #[test]
    fn a_toast_is_shown_alone_and_errors_stay() {
        let label = "a_toast_is_shown_alone_and_errors_stay";
        let make = |id: u64, title: &str, sticky: bool| Toast {
            id,
            title: title.to_owned(),
            detail: String::new(),
            details: None,
            undo: false,
            action: None,
            born: 0.0,
            leaving: false,
            sticky,
            hover_since: None,
            held: 0.0,
            started: false,
            announced: false,
            lifetime: None,
        };
        let mut toasts: Vec<Toast> = Vec::new();
        toasts::push(&mut toasts, make(1, "First", false), 0.0);
        toasts::push(&mut toasts, make(2, "Second", false), 0.0);
        assert_eq!(toasts.iter().filter(|toast| toast.started).count(), 1, "{label}: one toast runs at a time");
        assert_eq!(toasts[0].title, "First", "{label}");
        assert!(!toasts::expire(&mut toasts, 3.9), "{label}: nothing ends before 4 s");
        assert!(toasts::expire(&mut toasts, 4.0), "{label}: the first toast leaves at 4 s");
        assert!(toasts[0].leaving, "{label}");
        assert!(toasts::expire(&mut toasts, 4.2), "{label}: the first toast is gone after the leave");
        assert_eq!(toasts.len(), 1, "{label}");
        assert_eq!(toasts[0].title, "Second", "{label}: the queued toast follows");
        assert!((toasts[0].born - 4.2).abs() < 1e-9, "{label}: the queued toast starts when it is shown, born {}", toasts[0].born);
        toasts::hover(&mut toasts[0], true, 5.0);
        assert!(!toasts::expire(&mut toasts, 99.0), "{label}: a hovered toast stays");
        toasts::hover(&mut toasts[0], false, 100.0);
        assert!(!toasts::expire(&mut toasts, 100.0), "{label}: hover time does not run the timer");
        assert_eq!(toasts[0].title, "Second", "{label}");
        toasts::push(&mut toasts, make(3, "Broken", true), 100.0);
        let front = |toasts: &[Toast]| toasts::shown(toasts).map(|at| toasts[at].title.clone());
        assert_eq!(front(&toasts).as_deref(), Some("Broken"), "{label}: an error takes the front");
        assert_eq!(toasts.last().map(|toast| toast.title.as_str()), Some("Broken"), "{label}: the list stays in arrival order");
        assert!(!toasts::expire(&mut toasts, 10_000.0), "{label}: an error stays");
        assert_eq!(front(&toasts).as_deref(), Some("Broken"), "{label}");
        assert!(toasts::dismiss(&mut toasts, 3, 10_000.0), "{label}: dismissing the error");
        assert_eq!(toasts[0].title, "Second", "{label}: the queued toast returns");
        toasts::push(&mut toasts, make(4, "Second", false), 10_000.0);
        assert_eq!(toasts.len(), 1, "{label}: the same title replaces");
        assert_eq!(toasts[0].id, 4, "{label}");
    }

    #[test]
    fn the_hint_never_repeats_the_status_sentence() {
        let label = "the_hint_never_repeats_the_status_sentence";
        let mut rt = open_pic(1920.0, 900.0);
        rt.update(|s: &mut State, _| {
            s.set_view(View::Board);
            s.canvases[BOARD].set_viewport([1200.0, 700.0]);
        });
        frames(&mut rt, 3);
        for use_i in 1..=4 {
            let mut full = String::new();
            rt.update(|s: &mut State, _| {
                super::super::tools::draw_scene(s, "line", "idle");
                full = super::super::tools::status(s).unwrap_or_default();
            });
            frames(&mut rt, 5);
            let pill = has(&rt, "tool-hint");
            assert!(!has(&rt, "rail-tool"), "the palette leaves the lower corners for view controls");
            assert!(!full.is_empty(), "{label}: the draw tool names itself on use {use_i}");
            if use_i < 4 {
                assert!(pill, "{label}: the hint pill shows on use {use_i}");
                assert!(any_text_contains(&rt, "click the first point"), "{label}: the pill holds the sentence on use {use_i}");
            } else {
                assert!(!pill, "{label}: the hint pill is gone on the fourth use");
                assert!(!any_text_contains(&rt, "click the first point"), "the instruction retires with the pill");
            }
            rt.update(|s: &mut State, _| super::super::tools::selection_tool(s));
            frames(&mut rt, 3);
        }
    }

    #[test]
    fn paste_and_duplicate_commands_answer_in_place_except_mask_paste() {
        let label = "paste_and_duplicate_commands_answer_in_place_except_mask_paste";
        let mut unclassified: Vec<&str> = COMMANDS
            .iter()
            .map(|def| def.name)
            .filter(|name| (name.contains("paste") || name.contains("duplicate") || name.contains("carry")) && !words::answers_in_place(name))
            .collect();
        unclassified.sort_unstable();
        assert_eq!(unclassified, ["mask_paste.set"], "{label}: every canvas paste, duplicate and carry command answers in place");
        for name in ["clipboard.paste", "item.duplicate", "board_item.duplicate", "lib_item.paste", "zone.duplicate", "circuit.paste"] {
            assert!(words::answers_in_place(name), "{label}: {name}");
        }
        assert!(words::answers_in_place("item.move"), "{label}");
        assert!(!words::answers_in_place("item.delete"), "{label}: a delete is not answered in place");
        assert!(!words::answers_in_place("board.autoplace_selected"), "{label}: autoplace is not answered in place");
    }
}
