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
    
    

    use super::*;
    
    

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

}
