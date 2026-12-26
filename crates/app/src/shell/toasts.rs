use rune::{Cursor, El, Key, LiveRegion, Tx, col, row, spacer, text};

use super::State;
use super::chrome::{caps, surface};
use super::keymap::Action;
use crate::theme::{motion, radius, space, text as ty};

pub const LIFETIME: f64 = 4.0;
pub const LEAVE: f64 = 0.15;
const PAD_Y: f32 = 12.0;
const GAP: f32 = 2.0;
const MAX_TOTAL: usize = 4;
pub const RESERVE: f32 = 84.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub id: u64,
    pub title: String,
    pub detail: String,
    pub details: Option<String>,
    pub undo: bool,
    pub action: Option<(&'static str, Action)>,
    pub born: f64,
    pub leaving: bool,
    pub sticky: bool,
    pub hover_since: Option<f64>,
    pub held: f64,
    pub started: bool,
    pub announced: bool,
    pub lifetime: Option<f64>,
}

pub fn shown(toasts: &[Toast]) -> Option<usize> {
    toasts.iter().rposition(|toast| toast.sticky).or_else(|| (!toasts.is_empty()).then_some(0))
}

fn promote(toasts: &mut [Toast], now: f64) {
    if let Some(head) = shown(toasts).and_then(|at| toasts.get_mut(at)) {
        if !head.started {
            head.started = true;
            head.born = now;
            head.held = 0.0;
        }
    }
}

pub fn push(toasts: &mut Vec<Toast>, toast: Toast, now: f64) {
    toasts.retain(|held| held.title != toast.title);
    if toast.sticky
        && let Some(head) = shown(toasts).and_then(|at| toasts.get_mut(at))
    {
        head.started = false;
    }
    toasts.push(toast);
    while toasts.len() > MAX_TOTAL {
        let kept = shown(toasts);
        let oldest = (0..toasts.len()).find(|at| Some(*at) != kept).unwrap_or(0);
        toasts.remove(oldest);
    }
    promote(toasts, now);
}

pub fn dismiss(toasts: &mut Vec<Toast>, id: u64, now: f64) -> bool {
    let before = toasts.len();
    toasts.retain(|toast| toast.id != id);
    promote(toasts, now);
    toasts.len() != before
}

pub fn expire(toasts: &mut Vec<Toast>, now: f64) -> bool {
    let Some(at) = shown(toasts) else { return false };
    let head = &mut toasts[at];
    let running = !head.sticky && head.started && head.hover_since.is_none();
    let lifetime = head.lifetime.unwrap_or(LIFETIME);
    let age = now - head.born - head.held;
    let mut changed = false;
    if running && !head.leaving && age >= lifetime {
        head.leaving = true;
        changed = true;
    }
    if running && age >= lifetime + LEAVE {
        toasts.remove(at);
        changed = true;
    }
    promote(toasts, now);
    changed
}

pub fn hover(toast: &mut Toast, inside: bool, now: f64) {
    if inside {
        toast.hover_since.get_or_insert(now);
    } else if let Some(since) = toast.hover_since.take() {
        toast.held += now - since;
    }
}

pub fn ends_at(toast: &Toast) -> Option<f64> {
    let lifetime = toast.lifetime.unwrap_or(LIFETIME);
    (!toast.sticky && toast.started && toast.hover_since.is_none()).then(|| toast.born + toast.held + if toast.leaving { lifetime + LEAVE } else { lifetime })
}

pub fn announce_words(toast: &Toast) -> String {
    if toast.detail.is_empty() {
        toast.title.clone()
    } else {
        format!("{}. {}", toast.title, toast.detail)
    }
}

pub fn view(s: &State) -> El {
    let c = &s.theme.c;
    let Some(t) = shown(&s.ui.toasts).filter(|_| !s.ui.feedback.history_open).map(|at| &s.ui.toasts[at]) else {
        return col().key("toasts");
    };
    let id = t.id;
    let mut card = surface(c)
        .key(format!("toast{id}"))
        .w(320.0)
        .px(14.0)
        .py(PAD_Y)
        .gap(GAP)
        .role(if t.sticky { "alert" } else { "status" })
        .live_region(LiveRegion::Off)
        .motion(motion::MODERATE)
        .opacity(if t.leaving { 0.0 } else { 1.0 })
        .opacity_motion(motion::exit_tween(motion::MODERATE_EXIT))
        .transition(motion::rise(motion::MODERATE, motion::MODERATE_EXIT, 8.0))
        .on_hover_change(move |s: &mut State, inside, _tx: &mut Tx| {
            let now = s.ui.now;
            if let Some(toast) = s.ui.toasts.iter_mut().find(|toast| toast.id == id) {
                hover(toast, inside, now);
            }
        })
        .child(row().gap(8.0).items_start().child(text(&t.title).font(ty::LABEL_STRONG).color(c.ink).max_lines(2).min_w(0.0).shrink()).child(spacer()).children(t.undo.then(|| {
            row().key(format!("toast-undo{id}")).gap(6.0).items_center().child(text("Undo").font(ty::LABEL).color(c.ink_muted)).child(caps(c, &s.keymap.caps(Action::Undo)))
        })));
    if t.sticky {
        card = card.focusable(true).on_key(move |s: &mut State, ev: &rune::KeyEvent, tx: &mut Tx| {
            if ev.key == Key::Escape {
                tx.instant();
                dismiss(&mut s.ui.toasts, id, s.ui.now);
                true
            } else {
                false
            }
        });
    }
    card = card.child(text(&t.detail).font(ty::LABEL).color(c.ink_muted).wrap_anywhere())
        .children(t.details.as_deref().map(|raw| super::explain::details(raw, c)));
    if t.sticky {
        card = card.child(
            row()
                .key(format!("toast-close{id}"))
                .self_start()
                .mt(4.0)
                .px(8.0)
                .min_h(space::ICON_BUTTON)
                .items_center()
                .radius(radius::KEYCAP)
                .hover(c.hover)
                .press(c.pressed)
                .role("button")
                .label("Close")
                .cursor(Cursor::Pointer)
                .focusable(true)
                .focus_ring(2.0, 2.0, c.accent)
                .preserve_focus_on_press(true)
                .on_press(move |s: &mut State| {
                    dismiss(&mut s.ui.toasts, id, s.ui.now);
                })
                .child(text("Close").font(ty::LABEL_STRONG).color(c.ink_muted)),
        );
    }
    if let Some((label, action)) = t.action {
        card = card.child(
            row()
                .key(format!("toast-action{id}"))
                .self_start()
                .mt(4.0)
                .px(8.0)
                .min_h(space::ICON_BUTTON)
                .items_center()
                .radius(radius::KEYCAP)
                .hover(c.hover)
                .press(c.pressed)
                .role("button")
                .label(label)
                .cursor(Cursor::Pointer)
                .focusable(true)
                .focus_ring(2.0, 2.0, c.accent)
                .preserve_focus_on_press(true)
                .on_press(move |s: &mut State| {
                    dismiss(&mut s.ui.toasts, id, s.ui.now);
                    s.run(action);
                })
                .child(text(label).font(ty::LABEL_STRONG).color(c.accent)),
        );
    }
    col().key("toasts").gap(8.0).items_end().child(card)
}
