use kelvin_ax::bots::Bot;
use rune::{Align, Color, Cursor, El, LineCap, Shape, Side, canvas, col, el, icon, row, text};

use super::super::super::chrome::{pressable, surface};
use super::super::{Here, State, act};
use crate::theme::{marks, motion, radius, space, step, stroke, text as ty};

const MENU_W: f32 = 328.0;
const STATION_W: f32 = 76.0;
const PAD: f32 = 10.0;
const COPPER: f32 = 2.0;
const SMALL_STEP: f32 = 8.0;
const SMALL_PAD: f32 = 5.0;
const SMALL_COPPER: f32 = 1.5;
const STATIONS: [(&str, bool); 3] = [("Plan", true), ("Build", false), ("Your project", true)];

pub(in super::super) const ACCESS: [(bool, &str, &str); 2] = [
    (false, "Asks you", "Waits for your word on the plan, on choices that matter, and before your project changes."),
    (true, "Full access", "Goes straight through without asking, and can search the web. It saves a version of your project first."),
];

#[derive(Default)]
pub(in super::super) struct Access {
    pub(in super::super) open: bool,
    draft: Option<(String, bool)>,
}

pub(in super::super) fn full_for(s: &State, bot: &Bot) -> bool {
    s.bots.thread.access.draft.as_ref().filter(|(id, _)| *id == bot.id).map_or(bot.full, |(_, on)| *on)
}

fn full_now(s: &State) -> bool {
    match &s.bots.here {
        Here::New { bot, .. } => s.bots.bot(bot).is_some_and(|bot| full_for(s, bot)),
        _ => s.bots.chat().is_some_and(|chat| chat.crew.full()),
    }
}

fn give(s: &mut State, on: bool) {
    s.bots.thread.access.open = false;
    match &s.bots.here {
        Here::New { bot, .. } => s.bots.thread.access.draft = Some((bot.clone(), on)),
        _ if full_now(s) != on => act::full(s, on),
        _ => {}
    }
}

fn trace(full: bool, apart: f32, pad: f32, copper: f32, ink: Color) -> El {
    let middle = pad / 2.0;
    let last = apart * (STATIONS.len() - 1) as f32;
    let shape = (1..STATIONS.len()).fold(Shape::new(), |shape, index| {
        let edge = |index: usize| if !full && STATIONS[index].1 { middle } else { 0.0 };
        let from = apart * (index - 1) as f32 + middle + edge(index - 1);
        let to = apart * index as f32 + middle - edge(index);
        shape.line([from, middle], [to, middle], copper, LineCap::Butt, ink)
    });
    el().size(last + pad, pad).a11y_hidden().inert()
        .child(canvas(shape).size(last + pad, pad).absolute(0.0, 0.0))
        .children(STATIONS.iter().enumerate().map(|(index, (_, asks))| {
            let dot = el().absolute(apart * index as f32, 0.0).size(pad, pad).radius(radius::FULL);
            if *asks && !full { dot.border(copper, ink) } else { dot.fill(ink) }
        }))
}

pub(in super::super) fn run(s: &State, full: bool) -> El {
    let c = &s.theme.c;
    col().gap(step::S1).py(step::S1).a11y_hidden()
        .child(trace(full, STATION_W, PAD, COPPER, marks::copper()))
        .child(row().children(STATIONS.iter().map(|&(name, asks)| {
            text(name).font(ty::LABEL).color(if asks && !full { c.ink } else { c.ink_muted }).max_lines(1).w(STATION_W)
        })))
}

pub(super) fn button(s: &State) -> El {
    let c = &s.theme.c;
    let full = full_now(s);
    let open = s.bots.thread.access.open;
    let (_, name, _) = ACCESS[usize::from(full)];
    let ink = if full { c.ink } else { c.ink_muted };
    let face = pressable(row().key("bots-access").h(space::ICON_BUTTON).items_center().px(step::S2).gap(step::S1H).radius(radius::BUTTON), c)
        .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, 1.0, c.focus_ring)
        .role("button").label(format!("Access, {name}")).expanded(open)
        .child(trace(full, SMALL_STEP, SMALL_PAD, SMALL_COPPER, ink))
        .child(text(name).font(ty::LABEL).color(ink).max_lines(1))
        .on_press_tx(|s: &mut State, tx| {
            tx.instant();
            s.bots.picking = None;
            s.bots.thread.access.open = !s.bots.thread.access.open;
        });
    if open { face.fill(c.selected_wash) } else { face }
}

pub(super) fn menu(s: &State) -> El {
    let c = &s.theme.c;
    let full = full_now(s);
    surface(c).key("bots-access-menu").w(MENU_W).padding(step::S1).gap(step::HALF)
        .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
        .anchored_fit("bots-access", Side::Top, Align::Start, step::S1)
        .modal(true, |s: &mut State| s.bots.thread.access.open = false)
        .role("menu").label("What it may do without you").focus_group()
        .children(ACCESS.iter().map(|&(on, name, words)| {
            let item = pressable(col().key(format!("bots-access-{on}")).px(step::S3).py(step::S3).gap(step::S1H).radius(radius::CONTROL), c)
                .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, -stroke::RING, c.focus_ring)
                .role("menuitemradio").label(format!("{name}. {words}")).checked(on == full)
                .child(row().gap(step::S2).items_center()
                    .child(text(name).font(ty::BODY_MEDIUM).color(c.ink).grow(1.0).min_w(0.0))
                    .children((on == full).then(|| icon(&rune_kit::glyphs::CHECK_SMALL, 14.0).color(c.ink).a11y_hidden())))
                .child(run(s, on))
                .child(text(words).font(ty::LABEL).color(c.ink_muted).wrap().w(MENU_W - 2.0 * step::S1 - 2.0 * step::S3))
                .on_press(move |s: &mut State| give(s, on));
            if on == full { item.fill(c.selected_wash).autofocus() } else { item }
        }))
}
