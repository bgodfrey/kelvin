use std::rc::Rc;

use rune::{Color, El, LiveRegion, ScrollSpec, Tx, col, el, row, spacer, text};
use rune_kit::{Kit, Menu, MenuItem, glyphs};

use super::State;
use super::chrome::{self, Weight};
use super::frame::BAR_H;
use super::parts;
use crate::theme::{Colors, motion, radius, space, text as ty};

pub const MIN_WIDTH: f32 = 480.0;
const SIDE: f32 = 32.0;
const FADE: f32 = 24.0;
const MAX_EXTRA: usize = 2;
const WIDE_SHARE: f32 = 0.72;
const CHAR_W: f32 = 6.5;
const BUTTON_PAD: f32 = 24.0;
const WORDS_MIN: f32 = 140.0;

pub enum Width {
    Fixed(f32),
    Wide { ideal: f32, max: f32 },
}

pub struct Spec {
    pub key: &'static str,
    pub scrim: &'static str,
    pub content: &'static str,
    pub role: &'static str,
    pub title: String,
    pub subject: Option<String>,
    pub width: Width,
    pub height_hint: Option<f32>,
    pub top: Option<f32>,
    pub click_outside: bool,
    pub close: Option<fn(&mut State)>,
}

pub enum Body {
    Scroll(El),
    Fill(El),
    FillWithHeaderActions { content: El, actions: El },
    Pinned(El, El),
}

pub type Press = Rc<dyn Fn(&mut State, &mut Tx)>;

pub struct Action {
    pub key: String,
    pub label: String,
    pub press: Press,
    pub danger: bool,
    pub disabled: Option<String>,
}

impl Action {
    pub fn new(key: impl Into<String>, label: impl Into<String>, press: impl Fn(&mut State, &mut Tx) + 'static) -> Action {
        Action { key: key.into(), label: label.into(), press: Rc::new(press), danger: false, disabled: None }
    }

    pub fn danger(mut self) -> Action {
        self.danger = true;
        self
    }

    pub fn disabled(mut self, reason: impl Into<String>) -> Action {
        self.disabled = Some(reason.into());
        self
    }
}

pub enum Primary {
    Ready { key: String, label: String, press: fn(&mut State) },
    Risky { key: String, label: String, press: fn(&mut State) },
    Blocked { key: String, label: String, reason: String },
    Built(El),
    None,
}

pub enum Footer {
    Actions { summary: Option<String>, error: bool, extra: Vec<Action>, cancel: Option<(&'static str, fn(&mut State))>, primary: Primary },
    Buttons(Vec<El>),
}

pub fn fit([window_w, window_h]: [f32; 2], width: &Width, header_h: f32, footer_h: f32) -> (f32, f32) {
    let widest = (window_w - 2.0 * SIDE).max(0.0);
    let ideal = match *width {
        Width::Fixed(ideal) => ideal,
        Width::Wide { ideal, max } => (window_w * WIDE_SHARE).min(max).max(ideal),
    };
    let body = window_h - BAR_H - space::STATUS_H - header_h - footer_h - 1.0;
    (ideal.clamp(MIN_WIDTH.min(widest), widest), body.max(0.0))
}

fn crowded<'a>(width: f32, labels: impl IntoIterator<Item = &'a str>) -> bool {
    let buttons: f32 = labels.into_iter().map(|label| label.chars().count() as f32 * CHAR_W + BUTTON_PAD + space::BUTTON_GAP).sum();
    width - 2.0 * space::DIALOG_PAD - buttons < WORDS_MIN
}

pub fn dialog(s: &State, window: [f32; 2], spec: Spec, body: Body, footer: Footer) -> El {
    dialog_with(s, window, spec, body, footer, true, None)
}

pub fn dialog_with(s: &State, window: [f32; 2], spec: Spec, body: Body, footer: Footer, modal: bool, at: Option<[f32; 2]>) -> El {
    let c = &s.theme.c;
    let (width, mut body_max) = fit(window, &spec.width, space::HEADER_H, space::DIALOG_FOOTER_H);
    if let Some(top) = spec.top {
        body_max = (body_max - (top - BAR_H)).max(0.0);
    }
    let close = spec.close;
    let mut layer = Vec::new();
    let mut actions = None;
    let fill = |content: El| col().key("dialog-body").w_full().h(spec.height_hint.map_or(body_max, |hint| hint.min(body_max))).child(content);
    let body = match body {
        Body::Scroll(content) => col().key("dialog-body").w_full().max_h(body_max).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(FADE).child(content),
        Body::Fill(content) => fill(content),
        Body::FillWithHeaderActions { content, actions: buttons } => {
            actions = Some(buttons);
            fill(content)
        }
        Body::Pinned(content, below) => col().key("dialog-body").w_full().max_h(body_max).child(col().w_full().min_h(0.0).shrink().scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(FADE).child(content)).child(below),
    };
    let sheet = col()
        .key(spec.key)
        .w(width)
        .fill(c.raised)
        .radius(radius::SHEET)
        .border(0.5, c.edge)
        .shadow(24.0, 64.0, c.shadow)
        .clip_rounded(radius::SHEET)
        .role(spec.role)
        .label(spec.title.clone())
        .transition(motion::at_once())
        .child(
            col().key(spec.content)
                .w_full()
                .child(header(c, spec.title, spec.subject, close, actions))
                .child(body)
                .child(foot(s, footer, width, &mut layer)),
        );
    let scrim = el().key(spec.scrim).transition(motion::at_once()).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    let scrim = if modal {
        scrim.fill(c.scrim).modal_tx(spec.click_outside, move |s: &mut State, tx| {
            if let Some(close) = close {
                tx.instant();
                close(s);
            }
        })
    } else {
        scrim.on_wheel(|s: &mut State, e: rune::WheelEvent, tx: &mut Tx| {
            let settings = super::stage::scroll(s);
            let clock = tx.clock();
            super::stage::beside_dialog(s, e.x, e.y, tx, |canvas, x, y| canvas.scroll_by(&e.at(x, y), &settings, clock))
        }).on_magnify(|s: &mut State, e: rune::MagnifyEvent, tx: &mut Tx| {
            super::stage::beside_dialog(s, e.x, e.y, tx, |canvas, x, y| canvas.pinch_by(&e.at(x, y)))
        })
    };
    scrim.child(match (at, spec.top) {
        (Some([x, y]), _) => el().pin(Some(x), Some(y), None, None).child(sheet),
        (None, Some(top)) => el().w_full().pt(top).justify_center().items_start().child(sheet),
        (None, None) => el().w_full().h_full().pt(BAR_H).pb(space::STATUS_H).center().child(sheet),
    }).children(layer)
}

pub const DOCK_WIDTH: f32 = 400.0;

pub fn docked(s: &State, window: [f32; 2], spec: Spec, body: Body, footer: Footer) -> El {
    let c = &s.theme.c;
    let width = DOCK_WIDTH.min(window[0]);
    let canvas = rune::memo::layout(&format!("canvas{}", s.ui.view.canvas()));
    let top = canvas.map_or(BAR_H, |rect| rect[1]);
    let height = canvas.map_or(window[1] - top, |rect| rect[3]).clamp(0.0, (window[1] - top).max(0.0));
    let close = spec.close;
    let mut layer = Vec::new();
    let mut actions = None;
    let fill = |content: El| col().key("dialog-body").w_full().grow(1.0).min_h(0.0).child(content);
    let body = match body {
        Body::Scroll(content) => col().key("dialog-body").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(FADE).child(content),
        Body::Fill(content) => fill(content),
        Body::FillWithHeaderActions { content, actions: buttons } => {
            actions = Some(buttons);
            fill(content)
        }
        Body::Pinned(content, below) => col().key("dialog-body").w_full().grow(1.0).min_h(0.0)
            .child(col().w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(FADE).child(content))
            .child(below),
    };
    let panel = col()
        .key(spec.key)
        .pin(None, Some(top), Some(0.0), None)
        .size(width, height)
        .hit()
        .fill(c.raised)
        .border_sides([0.0, 0.0, 0.0, 0.5], c.rule)
        .role("region")
        .label(spec.title.clone())
        .transition(motion::at_once())
        .child(
            col().key(spec.content)
                .w_full()
                .h_full()
                .child(header(c, spec.title, spec.subject, close, actions))
                .child(body)
                .child(foot(s, footer, width, &mut layer)),
        );
    el().key("palette-dock").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).child(panel).children(layer)
}

fn header(c: &Colors, title: String, subject: Option<String>, close: Option<fn(&mut State)>, actions: Option<El>) -> El {
    let name = text(title.clone()).font(ty::BODY_STRONG).color(c.ink).truncate().help_when_truncated(title);
    let named = subject.map(|subject| text(subject.clone()).key("dialog-subject").font(ty::LABEL).color(c.ink_muted).truncate().help_when_truncated(subject));
    let button = close.map_or_else(el, |close| {
        chrome::icon_button(c, "dialog-close".to_owned(), &glyphs::CLOSE, space::ICON_BUTTON, false)
            .label("Close")
            .help("Close (Esc)")
            .on_press_tx(move |s: &mut State, tx| {
                tx.instant();
                close(s);
            })
    });
    let button = if let Some(actions) = actions { row().items_center().child(actions).child(button) } else { button };
    parts::header_bar(c, col().min_w(0.0).child(name).children(named), button)
}

pub(crate) fn foot(s: &State, footer: Footer, width: f32, layer: &mut Vec<El>) -> El {
    let c = &s.theme.c;
    let k = &s.theme.kit;
    let bar = row().h(space::DIALOG_FOOTER_H).px(space::DIALOG_PAD).gap(space::BUTTON_GAP).items_center().border_sides([0.5, 0.0, 0.0, 0.0], c.rule);
    let notice = s.ui.toasts.iter().rev().find(|toast| !toast.leaving).map(|toast| format!("{}. {}", toast.title, toast.detail));
    let sentence = |words: String, color: Color| text(words.clone()).key("dialog-summary").font(ty::LABEL).color(color).grow(1.0).min_w(0.0).truncate().help_when_truncated(words);
    let (summary, error, extra, cancel, primary) = match footer {
        Footer::Buttons(buttons) => return bar.child(spacer()).children(buttons),
        Footer::Actions { summary, error, extra, cancel, primary } => (summary, error, extra, cancel, primary),
    };
    let (words, color) = match &primary {
        Primary::Blocked { reason, .. } if !reason.is_empty() => (Some(reason.clone()), if error { c.error } else { c.ink_muted }),
        Primary::Risky { .. } => (summary, c.warning),
        _ => (summary, if error { c.error } else { c.ink }),
    };
    let words = notice.clone().or(words).unwrap_or_default();
    let color = if notice.is_some() { c.ink } else { color };
    let fixed = cancel.map(|(label, _)| label).into_iter().chain(match &primary {
        Primary::Ready { label, .. } | Primary::Risky { label, .. } | Primary::Blocked { label, .. } => Some(label.as_str()),
        Primary::Built(_) | Primary::None => None,
    }).collect::<Vec<_>>();
    let collapse = extra.len() > MAX_EXTRA || extra.len() == MAX_EXTRA && !words.is_empty() && crowded(width, extra.iter().map(|action| action.label.as_str()).chain(fixed.iter().copied()));
    let (dangerous, routine): (Vec<Action>, Vec<Action>) = extra.into_iter().partition(|action| action.danger);
    let no_room = !dangerous.is_empty() && notice.is_none() && crowded(width, dangerous.iter().map(|action| action.label.as_str()).chain(["More"]).chain(fixed.iter().copied()));
    let line = if no_room { spacer() } else { sentence(words, color) };
    let bar = bar.child(if notice.is_some() { line.role("status").live_region(LiveRegion::Off) } else { line });
    let bar = {
        let rendered = |action: Action| {
            let press = action.press;
            let weight = if action.danger { Weight::Danger } else { Weight::Secondary };
            let button = chrome::button_if(k, action.key, &action.label, weight, action.disabled.is_none()).h(space::BUTTON_H);
            let button = match &action.disabled {
                Some(reason) => button.help(reason),
                None => button,
            };
            button.on_press_tx(move |s: &mut State, tx| press(s, tx))
        };
        let bar = if collapse && !routine.is_empty() { bar.child(more(s, routine, layer)) } else { bar.children(routine.into_iter().map(rendered)) };
        dangerous.into_iter().enumerate().fold(bar, |bar, (index, action)| {
            let button = rendered(action);
            bar.child(if index == 0 { button.ml(24.0 - space::BUTTON_GAP) } else { button })
        })
    };
    let cancel = cancel.map(|(label, press)| chrome::button(k, "dialog-cancel", label, Weight::Secondary).h(space::BUTTON_H).help(format!("{label} (Esc)")).on_press(press));
    bar.children(cancel).children(primary_button(k, primary))
}

fn primary_button(k: &Kit, primary: Primary) -> Option<El> {
    let button = match primary {
        Primary::Ready { key, label, press } | Primary::Risky { key, label, press } => chrome::button(k, key, &label, Weight::Primary).default_button().on_press(press),
        Primary::Blocked { key, label, reason } => {
            let button = chrome::button_if(k, key, &label, Weight::Primary, false);
            if reason.is_empty() { button } else { button.help(reason) }
        }
        Primary::Built(button) => button,
        Primary::None => return None,
    };
    Some(button.h(space::PRIMARY_H))
}

fn more(s: &State, extra: Vec<Action>, layer: &mut Vec<El>) -> El {
    let k = &s.theme.kit;
    let trigger = chrome::button(k, "dialog-more", "More", Weight::Secondary).h(space::BUTTON_H).on_press(|s: &mut State| s.palette.more = !s.palette.more);
    let menu = extra.into_iter().fold(Menu::new("dialog-more"), |menu, action| {
        let press = action.press;
        menu.item(MenuItem::new(action.label).on_select_tx(move |s: &mut State, tx| {
            s.palette.more = false;
            press(s, tx);
        }))
    });
    menu.trigger(trigger).open(s.palette.more).on_close(|s: &mut State| s.palette.more = false).build(k, layer)
}
