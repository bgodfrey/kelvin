use std::cell::RefCell;
use std::rc::Rc;

use rune::{Cursor, Drag, El, Tx, col, el, row, text};
use serde_json::json;

use kelvin_engine::core::{Applied, Author, Call, Engine, Stamp};

use super::engine_away::{Preview, Returned};
use super::frame::Frame;
use super::State;
use super::View;
use super::chrome::{Cut, caps, surface};
use super::keymap::Action;
use crate::theme::{motion, radius, space, text as ty};

const STEP: f32 = 14.0;
const MAX_TRACK: f32 = 320.0;
const LIST_MAX_H: f32 = 280.0;

struct Entry {
    label: String,
    author: String,
    run: Option<u64>,
}

type Kept = Rc<(Vec<Entry>, usize)>;

thread_local! {
    static KEPT: RefCell<Option<((Stamp, usize), Kept)>> = const { RefCell::new(None) };
    static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn built() -> usize {
    BUILT.with(std::cell::Cell::get)
}

fn entries(s: &State) -> Option<Kept> {
    let engine = s.engine.as_ref()?;
    let key = (engine.stamp(), engine.undo_depth());
    let kept = KEPT.with(|kept| kept.borrow().as_ref().filter(|(at, _)| *at == key).map(|(_, entries)| entries.clone()));
    let kept = match kept {
        Some(kept) => kept,
        None => {
            BUILT.with(|built| built.set(built.get() + 1));
            let entries: Vec<Entry> = engine
                .history_entries()
                .map(|(label, author, run)| Entry { label: label.to_owned(), author: match author { Author::Agent { name } => name.clone(), Author::Human => "You".to_owned() }, run })
                .collect();
            let applied = engine.undo_depth();
            let kept: Kept = Rc::new((entries, applied));
            KEPT.with(|slot| *slot.borrow_mut() = Some((key, kept.clone())));
            kept
        }
    };
    (!kept.0.is_empty()).then_some(kept)
}

pub(super) fn available(s: &State) -> bool {
    entries(s).is_some()
}

pub(super) fn last_action(s: &State) -> Option<(String, String)> {
    let kept = entries(s)?;
    let entry = kept.0.get(kept.1.checked_sub(1)?)?;
    Some((entry.label.clone(), entry.author.clone()))
}

#[cfg(test)]
pub(super) fn labels(s: &State) -> Vec<String> {
    entries(s).map(|kept| kept.0.iter().map(|entry| entry.label.clone()).collect()).unwrap_or_default()
}

impl State {
    fn history_block(&self) -> Option<&'static str> {
        if self.plugin_locks_board() {
            Some("A plugin is changing the board. Wait for it to finish.")
        } else if self.autoroute_locks_board() {
            Some("An autoroute is running. Stop it or keep its routes first.")
        } else if super::tools::moving(self) {
            Some("Finish or cancel the move first.")
        } else {
            None
        }
    }

    pub(super) fn scrub_to(&mut self, applied: usize) {
        if self.history_block().is_some() {
            return;
        }
        let Some(depth) = self.engine.as_ref().map(Engine::undo_depth) else { return };
        if depth == applied {
            return;
        }
        if self.may_go_away() && self.history_ready().is_ok() {
            self.send_away(Preview::None, None, move |engine| Returned::Scrubbed(walk_to(engine, applied)));
            return;
        }
        let Some(engine) = self.engine.as_mut() else { return };
        if let Some(step) = walk_to(engine, applied) {
            let board = self.board_change(&step.diff);
            self.refresh(board);
        }
    }
}

fn walk_to(engine: &mut Engine, applied: usize) -> Option<Applied> {
    let redo = engine.undo_depth() < applied;
    let mut all: Option<Applied> = None;
    while if redo { engine.undo_depth() < applied } else { engine.undo_depth() > applied } {
        let Some(step) = engine.step_in_order(redo) else { break };
        match all.as_mut() {
            Some(all) => all.join(step),
            None => all = Some(step),
        }
    }
    all
}

fn scrub(n: usize, step: f32) -> impl Fn(&mut State, &mut Drag, &mut Tx) {
    move |s: &mut State, d: &mut Drag, _tx: &mut Tx| {
        let k = ((d.x / step).round().max(0.0) as usize).min(n);
        s.scrub_to(k);
    }
}

fn track(s: &State, kept: &Kept) -> El {
    let (entries, applied) = (&kept.0, kept.1);
    let c = &s.theme.c;
    let n = entries.len();
    let step = (MAX_TRACK / n as f32).min(STEP);
    let track_w = step * n as f32;
    let dots = entries.iter().enumerate().map(|(i, _)| {
        let on = i < applied;
        let dot = el().size(6.0, 6.0).radius(radius::FULL).pin(Some(step * i as f32 + step / 2.0 - 3.0), Some(7.0), None, None);
        if on { dot.fill(c.ink_muted) } else { dot.border(1.0, c.ink_muted.alpha(0.6)) }
    });
    let knob = el().key("history-knob").pin(Some(step * applied as f32 - 1.0), Some(2.0), None, None).size(2.0, 16.0).radius(radius::FULL).fill(c.accent).motion(motion::FAST);
    el()
        .key("history-track")
        .size(track_w, 20.0)
        .cursor(Cursor::Pointer)
        .help("Drag through the history")
        .on_drag(scrub(n, step))
        .child(el().pin(Some(0.0), Some(9.5), Some(0.0), None).h(1.0).fill(c.rule))
        .children(dots)
        .child(knob)
}

pub fn popover(s: &State, frame: &Frame) -> Option<El> {
    if !s.ui.feedback.history_open {
        return None;
    }
    let kept = entries(s)?;
    let (entries, applied) = (&kept.0, kept.1);
    let c = &s.theme.c;
    let current = applied.checked_sub(1);
    let step_row = |i: usize, indent: bool| {
        let entry = &entries[i];
        let on = current == Some(i);
        let future = i >= applied;
        let ink = if on { c.ink } else if future { c.ink_muted.alpha(0.6) } else { c.ink_muted };
        row()
            .key(format!("history-step{i}"))
            .h(space::ROW_H)
            .px(space::ROW_PAD)
            .gap(8.0)
            .items_center()
            .radius(radius::ROW)
            .fill(if on { c.active } else { rune::Color::TRANSPARENT })
            .hover(c.hover)
            .press(c.pressed)
            .cursor(Cursor::Pointer)
            .role("button")
            .label(if on { format!("{}, current step", entry.label) } else if future { format!("{}, undone", entry.label) } else { entry.label.clone() })
            .on_press(move |s: &mut State| s.scrub_to(i + 1))
            .children(indent.then(|| el().w(16.0)))
            .child(Cut::Tail.text(entry.label.clone()).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(ink).min_w(0.0).shrink())
            .child(el().grow(1.0))
            .child(text(entry.author.clone()).font(ty::LABEL).color(ink))
    };
    let mut rows: Vec<El> = Vec::new();
    let mut i = 0;
    while i < entries.len() {
        let run = entries[i].run;
        let mut end = i + 1;
        if run.is_some() {
            while end < entries.len() && entries[end].run == run {
                end += 1;
            }
        }
        if run.is_none() || (end - i == 1 && !entries[i].label.starts_with("Agent run (")) {
            rows.push(step_row(i, false));
            i += 1;
            continue;
        }
        let first = &entries[i];
        let many = end - i > 1;
        let label = if many { format!("{}, {} steps", first.author, end - i) } else { first.label.clone() };
        let right = if many { String::new() } else { first.author.clone() };
        let on = current.is_some_and(|at| (i..end).contains(&at));
        let ink = if on { c.ink } else { c.ink_muted };
        let help = entries[i..end].iter().map(|entry| entry.label.clone()).collect::<Vec<_>>().join(", ");
        let expanded = s.ui.feedback.history_expanded == Some(i);
        let row_el = row()
            .key(format!("history-run{i}"))
            .h(space::ROW_H)
            .px(space::ROW_PAD)
            .gap(8.0)
            .items_center()
            .radius(radius::ROW)
            .fill(if on { c.active } else { rune::Color::TRANSPARENT })
            .hover(c.hover)
            .press(c.pressed)
            .cursor(Cursor::Pointer)
            .role("button")
            .label(label.clone())
            .help(help)
            .on_press(move |s: &mut State| {
                if many {
                    s.ui.feedback.history_expanded = if s.ui.feedback.history_expanded == Some(i) { None } else { Some(i) };
                } else {
                    s.scrub_to(i + 1);
                }
            })
            .children(many.then(|| super::chrome::disclosure(c, expanded)))
            .child(Cut::Tail.text(label).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(ink).min_w(0.0).shrink())
            .child(el().grow(1.0))
            .child(text(right).font(ty::LABEL).color(ink));
        rows.push(row_el);
        if many && expanded {
            for step in i..end {
                rows.push(step_row(step, true));
            }
        }
        i = end;
    }
    let list_h = (rows.len() as f32 * space::ROW_H).min(LIST_MAX_H).max(space::ROW_H);
    let list = col().key("history-list").h(list_h).scroll(rune::ScrollSpec { stick_bottom: false }).child(col().children(rows));
    let card = surface(c)
            .on_press(|_: &mut State| {})
            .key("history-popover")
            .w(352.0)
            .px(8.0)
            .py(8.0)
            .gap(8.0)
            .role("dialog")
            .label("History")
            .transition(motion::rise(motion::MODERATE, motion::MODERATE_EXIT, 8.0))
            .child(
                row()
                    .h(space::ROW_H)
                    .px(space::ROW_PAD)
                    .gap(12.0)
                    .items_center()
                    .child(text("History").font(ty::LABEL_STRONG).color(c.ink))
                    .children((applied < entries.len()).then(|| text(format!("{} undone", entries.len() - applied)).font(ty::FIGURE).color(c.ink_muted).key("history-undone")))
                    .child(el().grow(1.0))
                    .child(row().gap(4.0).child(caps(c, &s.keymap.caps(Action::Undo))).child(caps(c, &s.keymap.caps(Action::Redo)))),
            )
            .children(s.history_block().map(|why| text(why).key("history-blocked").font(ty::LABEL).color(c.warning).px(space::ROW_PAD).wrap().role("status")))
            .children((entries.len() > 1).then(|| row().key("history-track-row").justify_center().child(track(s, &kept))))
            .child(list);
    let bottom = if frame.rail == 0.0 { super::frame::ABOVE_PALETTE } else { 8.0 };
    let placed = frame.pin_in_free(row().key("history-popover-row").justify_end().child(card), None, Some(space::EDGE), Some(bottom), None);
    Some(el().key("history-scrim").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).on_press(close).child(placed))
}

pub fn close(s: &mut State) {
    s.ui.feedback.history_open = false;
    s.ui.feedback.history_expanded = None;
}

pub(crate) fn scene_open(s: &mut State) {
    s.set_view(View::Board);
    if last_action(s).is_none() {
        let id = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).and_then(|(_, board)| board.footprints.first()).map(|footprint| footprint.uuid.to_string());
        if let Some(id) = id {
            s.engine_call(Call { command: "item.delete".into(), args: json!({ "ids": [id] }) });
        }
    }
    s.ui.feedback.history_open = true;
}
