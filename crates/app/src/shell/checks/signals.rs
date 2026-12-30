use std::collections::HashSet;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use kelvin_engine::geom::V2;
use kelvin_engine::pcb::signal_marks::{Mark, Marks, signal_marks};
use rune::{Color, Cursor, El, col, el, row, text};

use super::{panel_kit, severity_mark};
use super::super::chrome::{Weight, button_if, scrolled};
use super::super::model::{Severity, Units, length_text};
use super::super::{State, View};
use crate::theme::{Colors, step, text as ty};

mod fast;

const REACH_NM: i32 = 3_000_000;

#[derive(Default)]
pub struct Signals {
    pub open: bool,
    fast: Option<fast::Check>,
    pub found: Marks,
    selected: Option<usize>,
    seen: Option<(u64, Units)>,
    job: Option<Receiver<Marks>>,
}

impl Signals {
    pub(in crate::shell) fn board_marks(&self) -> Option<Vec<(V2, Severity)>> {
        self.open.then(|| if let Some(check) = &self.fast { check.markers() } else { self.found.marks.iter().map(|mark| (mark.at, Severity::Warning)).collect() })
    }
}

pub(in crate::shell) fn open(s: &mut State) {
    super::datasheets::close(s);
    s.set_view(View::Board);
    s.ui.checks_open = true;
    s.checks.signals.open = true;
    s.checks.signals.seen = None;
    refresh(s);
    s.show_markers();
}

pub(in crate::shell) fn close(s: &mut State) {
    s.checks.signals.fast = None;
    if std::mem::take(&mut s.checks.signals.open) {
        s.show_markers();
    }
}

pub(in crate::shell) fn refresh(s: &mut State) {
    let Some(engine) = s.engine.as_ref() else { return };
    let units = s.doc.cursor.units;
    let seen = Some((engine.revision(), units));
    if s.checks.signals.seen == seen || s.checks.signals.job.is_some() {
        return;
    }
    let Some((_, board)) = engine.design().board.as_ref() else { return };
    let board = board.clone();
    let project = engine.project.as_ref().map(|project| project.file.clone());
    let waker = s.waker.clone();
    let (send, receive) = channel();
    kelvin_engine::threads::run_on_thread_or_here("kelvin-signals", move || {
        let _ = send.send(signal_marks(&board, project.as_ref(), |nm| length_text(nm as i64, units)));
        if let Some(waker) = waker {
            waker();
        }
    });
    s.checks.signals.seen = seen;
    s.checks.signals.job = Some(receive);
}

pub(in crate::shell) fn settle(s: &mut State) {
    let Some(engine) = s.engine.as_ref() else { return };
    let Some(board) = s.board() else { return };
    let found = signal_marks(board, engine.project.as_ref().map(|project| &project.file), |nm| length_text(nm as i64, s.doc.cursor.units));
    s.checks.signals.job = None;
    take(s, found);
}

fn take(s: &mut State, found: Marks) {
    let page = &mut s.checks.signals;
    if page.found != found {
        page.found = found;
        page.selected = None;
    }
    if page.open {
        s.show_markers();
    }
}

pub(in crate::shell) fn poll(s: &mut State) -> bool {
    let answer = match s.checks.signals.job.as_ref().map(Receiver::try_recv) {
        Some(Ok(found)) => Some(found),
        Some(Err(TryRecvError::Disconnected)) => Some(Marks::default()),
        _ => None,
    };
    let answered = fast::poll(s) | super::super::signals::poll(s) | answer.is_some();
    if let Some(found) = answer {
        s.checks.signals.job = None;
        take(s, found);
    }
    if s.checks.signals.open || super::super::signals::shown(s) {
        refresh(s);
    }
    answered
}

pub(in crate::shell) fn select(s: &mut State, index: usize) {
    let Some(&Mark { at, item, .. }) = s.checks.signals.found.marks.get(index) else { return };
    s.checks.signals.selected = Some(index);
    s.set_view(View::Board);
    s.set_selection(HashSet::from([item]));
    let reach = V2::new(REACH_NM, REACH_NM);
    s.probe_to(at - reach, at + reach, false);
}

fn line(c: &Colors, key: &str, words: impl Into<String>) -> El {
    text(words.into()).key(key).font(ty::LABEL).color(c.ink_muted).wrap()
}

fn mark_row(s: &State, c: &Colors, index: usize, mark: &Mark) -> El {
    let selected = s.checks.signals.selected == Some(index);
    row().key(format!("signal-mark-{index}"))
        .px(step::S4)
        .py(step::S2)
        .gap(step::S2)
        .fill(if selected { c.active } else { Color::TRANSPARENT })
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(format!("{}. {}", mark.title, mark.detail))
        .focusable(true)
        .on_press(move |s: &mut State| select(s, index))
        .child(el().size(step::S2H, step::S4).center().child(severity_mark(Severity::Warning, c)))
        .child(
            col().gap(step::HALF).min_w(0.0).grow(1.0).shrink()
                .child(text(&mark.title).font(ty::LABEL).color(c.ink).wrap())
                .child(text(&mark.detail).font(ty::MICRO).color(c.ink_muted).wrap()),
        )
}

pub(super) fn page(s: &State, c: &Colors, segments: Option<El>) -> El {
    if let Some(check) = &s.checks.signals.fast {
        return check.page(c, s.doc.cursor.units, segments);
    }
    let found = &s.checks.signals.found;
    let waiting = s.checks.signals.job.is_some();
    let summary = if found.nets.is_empty() {
        if waiting { "Looking\u{2026}".to_owned() } else { "No net has a signal type yet. Select a net or a pair on the board and choose Signal Type in the side panel.".to_owned() }
    } else {
        let nets = found.nets.len();
        let nets = format!("{nets} {}", if nets == 1 { "net" } else { "nets" });
        match found.marks.len() {
            0 => format!("{nets} with a signal type. Every track has the right width and gap, over a solid plane."),
            1 => format!("1 place differs on {nets} with a signal type."),
            places => format!("{places} places differ on {nets} with a signal type."),
        }
    };
    let list = col().key("signal-list").pb(step::S2).children(found.marks.iter().enumerate().map(|(index, mark)| mark_row(s, c, index, mark)));
    let unfilled = found.unfilled.then(|| line(c, "signal-unfilled", "Some zones are not filled, so their outline counts as copper. Fill all zones (B) for an exact check.").px(step::S4).py(step::S1));
    col().key("signal-page")
        .grow(1.0)
        .min_h(0.0)
        .child(col().px(step::S3).pt(step::S3).pb(step::S2).children(segments))
        .child(row().px(step::S4).py(step::S1).child(button_if(&panel_kit(c), "fast-check", "Check fast signals", Weight::Primary, s.board().is_some()).on_press(fast::start)))
        .child(line(c, "signal-summary", summary).px(step::S4).py(step::S1).role("status"))
        .children(unfilled)
        .child(scrolled(list.shrink().min_h(0.0).grow(1.0)))
        .child(line(c, "signal-own", "Kelvin's own checks. The design rules check and its reports do not include them.").px(step::S4).py(step::S3).border_sides([0.5, 0.0, 0.0, 0.0], c.rule))
}
