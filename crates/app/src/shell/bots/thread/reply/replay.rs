use rune::{Cursor, Drag, El, Key, LineCap, Sequence, Shape, Tx, canvas, el, row, text};
use rune_kit::glyphs;

use super::super::super::State;
use super::super::super::preview::Shot;
use super::View;
use crate::shell::{chrome::icon_button, icons};
use crate::theme::{marks, motion, radius, space, step, stroke, text as ty};

const MOST: usize = 24;
const EACH: f64 = 0.45;
const ENDS: f32 = 8.0;
const PAD: f32 = 3.0;
const HEAD: f32 = 5.0;
const COPPER: f32 = 2.0;
const COUNT_W: f32 = 56.0;

pub(super) struct Frame {
    pub view: View,
    pub shot: Shot,
}

#[derive(Default)]
pub(super) struct Replay {
    frames: Vec<(Frame, Vec<[f32; 4]>)>,
    kept: usize,
    at: Option<usize>,
    due: Option<f64>,
}

impl Replay {
    pub(super) fn begun(&self) -> bool {
        !self.frames.is_empty()
    }

    pub(super) fn moved(&self) -> bool {
        self.frames.len() > 1
    }

    pub(super) fn keep(&mut self, frame: Frame) {
        let last = self.frames.last().map(|(last, _)| last).filter(|last| last.view == frame.view);
        if last.is_some_and(|last| frame.shot.same(&last.shot)) { return; }
        let fresh = last.map(|last| frame.shot.changed(&last.shot)).unwrap_or_default();
        self.frames.push((frame, fresh));
        self.kept += 1;
        if self.frames.len() > MOST {
            let mut index = 0;
            self.frames.retain(|_| {
                index += 1;
                index % 2 == 1
            });
            self.at = None;
            self.due = None;
        }
    }

    pub(super) fn stop(&mut self) {
        self.at = None;
        self.due = None;
    }

    pub(super) fn shown(&self) -> Option<&Frame> {
        self.at.and_then(|at| self.frames.get(at)).map(|(frame, _)| frame)
    }

    pub(super) fn fresh(&self, s: &State, [x, y, w, h]: [f32; 4]) -> Vec<El> {
        let c = &s.theme.c;
        let index = self.at.unwrap_or(self.frames.len().saturating_sub(1));
        let Some((_, fresh)) = self.frames.get(index) else { return Vec::new() };
        let round = if self.at.is_some() { index } else { self.kept };
        fresh.iter().enumerate().map(|(part, spot)| {
            let mark = el().key(format!("bots-fresh-{round}-{part}"))
                .absolute(x + spot[0] * w - step::HALF, y + spot[1] * h - step::HALF).size(spot[2] * w + step::S1, spot[3] * h + step::S1)
                .radius(radius::MARK).border(stroke::RING, c.accent).a11y_hidden().inert();
            if self.at.is_some() { mark } else { mark.sequence(Sequence::new(motion::GLINT_ONCE)) }
        }).collect()
    }

    fn seek(&mut self, at: usize) {
        self.due = None;
        self.at = (at + 1 < self.frames.len()).then_some(at);
    }

    pub(super) fn strip(&self, s: &State, width: f32) -> Option<El> {
        if !self.moved() { return None; }
        let c = &s.theme.c;
        let count = self.frames.len();
        let at = self.at.unwrap_or(count - 1);
        let track = width - 2.0 * step::S2 - space::ICON_BUTTON - COUNT_W - 2.0 * step::S2;
        let middle = space::ICON_BUTTON / 2.0;
        let place = move |index: usize| ENDS + (track - 2.0 * ENDS) * index as f32 / (count - 1) as f32;
        let faint = c.panel.mix(marks::copper(), 0.35);
        let shape = Shape::new().line([place(0), middle], [place(count - 1), middle], COPPER, LineCap::Round, faint)
            .line([place(0), middle], [place(at), middle], COPPER, LineCap::Round, marks::copper());
        let pads = (0..count).map(|index| {
            let size = if index == at { HEAD } else { PAD };
            el().absolute(place(index) - size, middle - size).size(2.0 * size, 2.0 * size).radius(radius::FULL)
                .fill(if index <= at { marks::copper() } else { faint }).a11y_hidden().inert()
        });
        let playing = self.due.is_some();
        let label = if playing { "Stop the replay" } else { "Replay the build" };
        let words = format!("{} of {count}", at + 1);
        Some(row().key("bots-replay").px(step::S2).py(step::S1).gap(step::S2).items_center().border_sides([1.0, 0.0, 0.0, 0.0], c.rule)
            .child(icon_button(c, "bots-replay-play".into(), if playing { &icons::STOP } else { &glyphs::TRIANGLE_RIGHT }, space::ICON_BUTTON, false)
                .role("button").label(label).help(label).on_press_tx(|s: &mut State, tx| {
                    let now = s.ui.now;
                    let own = &mut s.bots.thread.reply.replay;
                    if own.due.is_some() { return own.stop(); }
                    own.at = Some(0);
                    own.due = Some(now + EACH);
                    tx.wake_after(std::time::Duration::from_secs_f64(EACH));
                }))
            .child(el().key("bots-replay-track").size(track, space::ICON_BUTTON).radius(radius::ROW).cursor(Cursor::Pointer)
                .focusable(true).focus_ring(stroke::RING, 0.0, c.focus_ring).role("slider").label(format!("Steps of the build, {words}"))
                .child(canvas(shape).size(track, space::ICON_BUTTON).a11y_hidden().inert())
                .children(pads)
                .on_drag(move |s: &mut State, drag: &mut Drag, tx| {
                    tx.instant();
                    let along = ((drag.x - ENDS) / (track - 2.0 * ENDS)).clamp(0.0, 1.0);
                    s.bots.thread.reply.replay.seek((along * (count - 1) as f32).round() as usize);
                })
                .on_key(move |s: &mut State, ev, tx| {
                    let to = match ev.key {
                        Key::Left => at.saturating_sub(1),
                        Key::Right => (at + 1).min(count - 1),
                        Key::Home => 0,
                        Key::End => count - 1,
                        _ => return false,
                    };
                    tx.instant();
                    s.bots.thread.reply.replay.seek(to);
                    true
                }))
            .child(text(words).font(ty::FIGURE).color(c.ink_muted).max_lines(1).w(COUNT_W).align(rune::Align::End)))
    }
}

pub(in crate::shell) fn tick(s: &mut State, tx: &mut Tx) -> bool {
    let landed = super::super::order::land(s, tx);
    let now = s.ui.now;
    let own = &mut s.bots.thread.reply.replay;
    let Some(due) = own.due else { return landed };
    if now < due {
        tx.wake_after(std::time::Duration::from_secs_f64(due - now));
        return landed;
    }
    let next = own.at.map_or(0, |at| at + 1);
    own.seek(next);
    if own.at.is_some() {
        own.due = Some(now + EACH);
        tx.wake_after(std::time::Duration::from_secs_f64(EACH));
    }
    true
}
