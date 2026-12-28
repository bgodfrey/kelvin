use kelvin_ax::ax::MarkDraw;
use kelvin_ax::crew::window::Shown;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::geom::V2;
use rune::{El, col, el, row, text};
use serde::Deserialize;
use serde_json::{Value, json};

use super::composer::{asks, plate, quiet};
use super::{Chat, Side, State, preview, running::showing, thread};
use crate::shell::attach::show;
use crate::shell::chrome::{Weight, button};
use crate::shell::feedback::Kind;
use crate::shell::frame::Frame;
use crate::shell::keymap::Action;
use crate::shell::palette::{self, Target};
use crate::shell::{View, modal_open};
use crate::theme::{Appearance, motion, space, step, text as ty};

const FOUND: usize = 6;

struct Pointed {
    chat: String,
    document: String,
    sheet: Option<usize>,
    frame: Box2I,
    marks: Vec<MarkDraw>,
    framed: bool,
}

pub(super) struct Offer {
    chat: String,
    label: String,
    action: Action,
    why: String,
}

#[derive(Default)]
pub(super) struct Own {
    offer: Option<Offer>,
    told: Option<(String, String)>,
    pointed: Option<Pointed>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Args {
    show: Option<Shown>,
    run: Option<String>,
    why: String,
    find: Option<String>,
}

fn at_once(action: Action) -> bool {
    matches!(action, Action::AppearanceLight | Action::AppearanceDark | Action::ToggleUnits | Action::InchUnits | Action::MilUnits | Action::MetricUnits | Action::OpenPreferences | Action::Hotkeys)
}

pub(in crate::shell) fn named(s: &State) -> Vec<(String, Action)> {
    palette::runnables(s, |_| true).into_iter().filter_map(|r| match r.target {
        Target::Command(action) => Some((r.label, action)),
        _ => None,
    }).collect()
}

fn plain(label: &str) -> String {
    label.trim().trim_end_matches(['…', '.']).to_lowercase()
}

fn found(s: &State, words: &str) -> Vec<(String, Action)> {
    let mut scored: Vec<(i32, String, Action)> = named(s).into_iter().filter_map(|(label, action)| Some((palette::fuzzy(words, &label)?.0, label, action))).collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.len().cmp(&b.1.len())));
    scored.into_iter().take(FOUND).map(|(_, label, action)| (label, action)).collect()
}

fn here(s: &State) -> Value {
    let project = s.engine.as_ref().map(|engine| engine.design().dir.file_name().unwrap_or_default().to_string_lossy().into_owned());
    json!({ "project": project, "looks_at": s.engine.is_some().then(|| s.here_line()), "appearance": if s.theme.c.appearance == Appearance::Cold { "dark" } else { "light" }, "units": s.doc.cursor.units.short_name() })
}

pub(in crate::shell) fn run(s: &mut State, chat: &str, name: &str, why: String) -> Result<Value, String> {
    let Some((label, action)) = named(s).into_iter().find(|(label, _)| plain(label) == plain(name)) else {
        let near: Vec<String> = found(s, name).into_iter().map(|(label, _)| label).collect();
        return Err(if near.is_empty() { format!("no command is called {name}") } else { format!("no command is called {name}; near it: {}", near.join(", ")) });
    };
    if at_once(action) {
        s.run(action);
        return Ok(json!({ "ran": label }));
    }
    s.bots.window.offer = Some(Offer { chat: chat.to_owned(), label: label.clone(), action, why });
    Ok(json!({ "offered": label }))
}

fn point(s: &mut State, chat: &str, shown: &Shown) {
    s.bots.side = Some(Side::Design);
    s.set_view(if shown.sheet.is_some() { View::Schematic } else { View::Board });
    s.bots.window.pointed = Some(Pointed { chat: chat.to_owned(), document: shown.document.clone(), sheet: shown.sheet, frame: shown.frame(), marks: shown.marks(), framed: false });
}

pub(in crate::shell) fn answer(s: &mut State, chat: &str, args: Value) -> Result<Value, String> {
    let args: Args = serde_json::from_value(args).map_err(|error| error.to_string())?;
    if args.show.is_some() || args.run.is_some() {
        if !showing(s, chat) {
            return Err("the person is not looking at this chat, so nothing changed. Put it in your reply.".to_owned());
        }
        if modal_open(s) || s.ui.palette_open {
            return Err("the person is busy in a dialog, so nothing changed. Put it in your reply.".to_owned());
        }
    }
    let mut out = match &args.run {
        Some(name) => run(s, chat, name, args.why)?,
        None => json!({}),
    };
    if let Some(shown) = &args.show {
        point(s, chat, shown);
        out["shown"] = json!(shown.document);
    }
    if let Some(words) = &args.find {
        out["found"] = found(s, words).into_iter().map(|(label, action)| json!({ "run": label, "at_once": at_once(action) })).collect();
    }
    if let Some((_, words)) = s.bots.window.told.take_if(|(told, _)| told == chat) {
        out["person"] = json!(words);
    }
    out["here"] = here(s);
    s.wake_next_frame();
    Ok(out)
}

pub(super) fn poll(s: &mut State) -> bool {
    let Some(pointed) = &s.bots.window.pointed else { return false };
    if !showing(s, &pointed.chat) || s.bots.side != Some(Side::Design) {
        s.bots.window.pointed = None;
        return true;
    }
    if let Some((index, document)) = preview::slot(s) {
        if pointed.framed || document != pointed.document || s.canvases[index].viewport()[0] <= 0.0 { return false; }
        let (lo, hi) = (V2::new(pointed.frame.left(), pointed.frame.top()), V2::new(pointed.frame.right(), pointed.frame.bottom()));
        let target = s.canvases[index].framing(lo, hi, [step::S6.into(); 4]);
        if motion::reduced() { s.canvases[index].jump_to(target) } else { s.canvases[index].fly_to(target, motion::SLOW.into()) }
        if let Some(pointed) = &mut s.bots.window.pointed { pointed.framed = true; }
        return true;
    }
    if preview::selected(s).is_some() { return false; }
    let Some(Pointed { sheet, frame, marks, .. }) = s.bots.window.pointed.take() else { return false };
    if s.engine.is_some() && s.bots.chat().is_some_and(|chat| super::accept::card(s, chat).is_none()) {
        s.point(sheet, frame, marks);
    }
    true
}

pub(super) fn marks(s: &State, frame: &Frame) -> Option<El> {
    let pointed = s.bots.window.pointed.as_ref()?;
    let (index, document) = preview::slot(s)?;
    if document != pointed.document { return None; }
    let canvas = &s.canvases[index];
    let to = |at: V2| canvas.screen_at([at.x.into(), at.y.into()]).map(|part| part as f32);
    let [left, top, width, height] = frame.focus_rect(s);
    Some(el().key("bot-marks").absolute(left, top).size(width, height).clip_rounded(0.0).inert().children(show::drawn(s, &pointed.marks, to, [width, height])))
}

fn settle(s: &mut State, words: &str) -> Option<Offer> {
    let offer = s.bots.window.offer.take()?;
    s.bots.window.told = Some((offer.chat.clone(), format!("{words} {}", offer.label)));
    Some(offer)
}

fn accept(s: &mut State) {
    let Some(offer) = settle(s, "pressed") else { return };
    super::leave_for(s, &Target::Command(offer.action));
    let scope = s.keymap.binding(offer.action).scope;
    if !scope.applies(s.area()) {
        let before = s.ui.view;
        let fits = [View::Board, View::Schematic, View::Board3d].into_iter().any(|view| {
            s.set_view(view);
            scope.applies(s.area())
        });
        if !fits { s.set_view(before); }
    }
    match palette::reason_for_action(s, offer.action) {
        Some(reason) => s.say(Kind::Info, offer.label, reason),
        None => s.run(offer.action),
    }
}

pub(super) fn offer(s: &State, chat: &Chat) -> Option<El> {
    let c = &s.theme.c;
    let offer = s.bots.window.offer.as_ref().filter(|offer| offer.chat == chat.id)?;
    let lead = chat.crew.lead()?;
    Some(plate(s, "bots-offer", "A bot suggests a command").transition(if motion::reduced() { motion::at_once() } else { motion::fade(motion::MODERATE, motion::FAST_EXIT) })
        .child(asks(s, &lead.seat.bot, thread::who(s, lead), "suggests a command"))
        .children((!offer.why.is_empty()).then(|| col().child(text(&offer.why).font(ty::MESSAGE).color(c.ink).wrap_anywhere())))
        .child(row().gap(space::BUTTON_GAP).items_center().flex_wrap()
            .child(text("It runs in your project, not in the bot's copy.").font(ty::LABEL).color(c.ink_muted).wrap().grow(1.0).min_w(0.0))
            .child(quiet(s, "bots-offer-no", "Not now", true).on_press(|s: &mut State| { settle(s, "declined"); }))
            .child(button(&s.theme.kit, "bots-offer-run", &offer.label, Weight::Primary).on_press(accept))))
}

pub(super) fn stage_offer(s: &mut State, label: &str, why: &str) {
    let Some(chat) = s.bots.chat().map(|chat| chat.id.clone()) else { return };
    s.bots.problem = answer(s, &chat, json!({ "run": label, "why": why })).err();
}

pub(super) fn stage_shown(s: &mut State, parts: &[&str]) {
    let Some(chat) = s.bots.chat().map(|chat| chat.id.clone()) else { return };
    let shown = s.engine.as_ref().map(|engine| kelvin_ax::crew::window::shown(engine, &mut Default::default(), json!({ "parts": parts })));
    s.bots.problem = match shown {
        Some(Ok(shown)) => answer(s, &chat, json!({ "show": shown })).err(),
        Some(Err(why)) => Some(why),
        None => None,
    };
}
