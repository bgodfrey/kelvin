use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use kelvin_engine::geom::V2;
use kelvin_engine::core::{Call, SIGNAL_TYPES, signal_widths};
use kelvin_engine::pcb::drc::dp_suffix::match_dp_suffix;
use kelvin_engine::pcb::net_settings::NetSettings;
use kelvin_engine::pcb::track::BoardTrack;
use rune::{Color, Cursor, El, TextEdit, col, el, row, text};
use rune_kit::TextInput;
use serde_json::{Value, json};

use super::chrome::{self, Weight};
use super::checks::signals;
use super::model::{Units, length_text};
use super::net_name::display_net;
use super::tools;
use super::{State, View, parts};
use crate::theme::{Colors, kit, radius, space, step, text as ty};

const MOST_SELECTED: usize = 400;
const OPEN_H: f32 = 300.0;
const CLOSED_H: f32 = 44.0;
const SCENE_REACH_NM: i32 = 4_000_000;

#[derive(Default)]
pub struct SignalPick {
    nets: Vec<i32>,
    rule: Option<String>,
    open: bool,
    signal: Option<&'static str>,
    ohms: TextEdit,
    stackup: Option<String>,
    preview: Option<Result<Value, String>>,
    seen: Option<u64>,
    job: Option<Receiver<Result<Value, String>>>,
}

fn selected_nets(s: &State) -> Vec<i32> {
    if s.ui.view != View::Board || s.selected.is_empty() || s.selected.len() > MOST_SELECTED {
        return Vec::new();
    }
    let Some(board) = s.board() else { return Vec::new() };
    let tracks = board.tracks.iter().filter_map(|track| match track {
        BoardTrack::Track(track) => s.selected.contains(&track.uuid).then_some(track.net),
        BoardTrack::Via(via) => s.selected.contains(&via.uuid).then_some(via.net),
    });
    let pads = board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| s.selected.contains(&pad.uuid)).map(|pad| pad.net);
    let mut nets: BTreeSet<i32> = tracks.chain(pads).filter(|&net| net > 0).collect();
    if let [only] = nets.iter().copied().collect::<Vec<_>>()[..] {
        let (polarity, complement, _) = match_dp_suffix(board.net_name(only));
        if polarity != 0 {
            nets.extend(board.find_net_by_name(&complement));
        }
    }
    if nets.len() > 2 { Vec::new() } else { nets.into_iter().collect() }
}

fn names(s: &State, nets: &[i32]) -> Vec<String> {
    s.board().map(|board| nets.iter().map(|&net| board.net_name(net).to_owned()).collect()).unwrap_or_default()
}

fn current(s: &State, nets: &[i32]) -> Option<String> {
    let (board, engine) = (s.board()?, s.engine.as_ref()?);
    let classes = NetSettings::load(engine.project.as_ref().map(|project| &project.file), &board.legacy);
    let class = classes.effective_net_class(board.net_name(*nets.first()?));
    class.has_tuning_profile().then_some(class.tuning_profile)
}

fn args(s: &State) -> Option<Value> {
    let pick = &s.signal;
    let signal = pick.signal?;
    let mut args = json!({ "nets": names(s, &pick.nets), "signal": signal });
    if signal == "ohms" {
        args["ohms"] = json!(pick.ohms.text.trim().replace(',', ".").parse::<f64>().ok()?);
    }
    if let Some(stackup) = &pick.stackup {
        args["stackup"] = json!(stackup);
    }
    Some(args)
}

type Solve = Box<dyn FnOnce() -> Result<Value, String> + Send>;

fn solve(s: &State) -> Option<Solve> {
    let args = args(s)?;
    let engine = s.engine.as_ref()?;
    let (_, board) = engine.design().board.as_ref()?;
    let (board, file) = (board.clone(), engine.project.as_ref().map(|project| project.file.clone()));
    Some(Box::new(move || signal_widths(&board, file.as_ref(), &args).map_err(|error| error.to_string())))
}

fn preview(s: &mut State) {
    (s.signal.preview, s.signal.job) = (None, None);
    let Some(solve) = solve(s) else { return };
    let waker = s.waker.clone();
    let (send, receive) = channel();
    kelvin_engine::threads::run_on_thread_or_here("kelvin-signal-widths", move || {
        let _ = send.send(solve());
        if let Some(waker) = waker {
            waker();
        }
    });
    s.signal.job = Some(receive);
}

pub(super) fn poll(s: &mut State) -> bool {
    let answer = match s.signal.job.as_ref().map(Receiver::try_recv) {
        Some(Ok(found)) => found,
        Some(Err(TryRecvError::Disconnected)) => Err("Kelvin could not work out the widths.".to_owned()),
        _ => return false,
    };
    (s.signal.preview, s.signal.job) = (Some(answer), None);
    true
}

fn settle(s: &mut State) {
    (s.signal.preview, s.signal.job) = (solve(s).map(|solve| solve()), None);
}

pub(super) fn shown(s: &State) -> bool {
    !s.signal.nets.is_empty()
}

pub(super) fn follow(s: &mut State) {
    let nets = selected_nets(s);
    let seen = s.engine.as_ref().map(|engine| engine.revision());
    if nets != s.signal.nets {
        s.signal = Default::default();
        s.signal.rule = current(s, &nets);
        s.signal.nets = nets;
        s.signal.seen = seen;
    } else if seen != s.signal.seen && !tools::gesture_active(s) {
        s.signal.seen = seen;
        s.signal.rule = current(s, &nets);
        preview(s);
    }
}

fn choose(s: &mut State, signal: &'static str) {
    s.signal.signal = Some(signal);
    preview(s);
}

fn apply(s: &mut State) {
    let Some(args) = args(s) else { return };
    s.engine_call(Call { command: "board.set_signal_type".into(), args });
    (s.signal.open, s.signal.signal, s.signal.stackup, s.signal.preview) = (false, None, None, None);
    signals::refresh(s);
}

fn chip(key: String, words: &str, on: bool, c: &Colors, pick: impl Fn(&mut State) + 'static) -> El {
    row().key(key)
        .h(space::FIELD_H)
        .px(step::S2)
        .items_center()
        .radius(radius::TIP)
        .fill(if on { c.active } else { Color::TRANSPARENT })
        .border(0.5, c.rule)
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .role("radio")
        .checked(on)
        .label(words.to_owned())
        .focusable(true)
        .on_press(pick)
        .child(text(words.to_owned()).font(ty::LABEL).color(if on { c.ink } else { c.ink_muted }))
}

fn muted(c: &Colors, words: impl Into<String>) -> El {
    text(words.into()).font(ty::LABEL).color(c.ink_muted).wrap()
}

fn length(value: &Value, units: Units) -> String {
    length_text(value.as_i64().unwrap_or_default(), units)
}

fn shown_widths(s: &State, c: &Colors, found: &Value) -> Vec<El> {
    let pair = found["pair"] == true;
    let mut out = Vec::new();
    for layer in found["layers"].as_array().into_iter().flatten() {
        let name = layer["signal_layer"].as_str().unwrap_or_default().to_owned();
        let size = if pair { format!("{}, gap {}", length(&layer["width"], s.doc.cursor.units), length(&layer["diff_pair_gap"], s.doc.cursor.units)) } else { length(&layer["width"], s.doc.cursor.units) };
        out.push(parts::field_row(text(name).font(ty::LABEL).color(c.ink_muted), text(size).font(ty::FIGURE).color(c.ink), false).justify_between().min_h(space::FIELD_H));
    }
    for layer in found["skipped"].as_array().into_iter().flatten() {
        let name = layer["layer"].as_str().unwrap_or_default();
        let words = if layer["width"].is_number() {
            format!("No width on {name}: it needs {}, under the board's smallest track. Lower that in Board Setup.", length(&layer["width"], s.doc.cursor.units))
        } else {
            format!("No width on {name}: it has no plane next to it.")
        };
        out.push(muted(c, words).help(layer["reason"].as_str().unwrap_or_default().to_owned()));
    }
    if found["stackup_from_board"] == false {
        out.push(muted(c, format!("This board has no layer stack, so Kelvin assumes FR4, {} mm thick. Pick your board maker's stack if you know it:", found["thickness_mm"])));
        out.push(row().flex_wrap().gap(step::HALF).children(found["presets"].as_array().into_iter().flatten().map(|preset| {
            let id = preset["id"].as_str().unwrap_or_default().to_owned();
            let on = s.signal.stackup.as_deref() == Some(id.as_str());
            chip(format!("signal-stackup-{id}"), &id.clone(), on, c, move |s: &mut State| {
                s.signal.stackup = (!on).then(|| id.clone());
                preview(s);
            })
            .help(preset["name"].as_str().unwrap_or_default().to_owned())
        })));
    }
    out.extend(found["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|warning| muted(c, warning)));
    let class = found["netclass"].as_str().unwrap_or_default();
    let rule = if found["new_class"] == true { format!("Makes the net class {class}.") } else { format!("Sets the rule of the net class {class}.") };
    out.push(muted(c, rule));
    out.push(row().pt(step::S1).child(chrome::button(&s.theme.kit, "signal-apply", "Set Rule", Weight::Primary).on_press(apply)));
    out
}

fn body(s: &State, c: &Colors) -> Vec<El> {
    let pick = &s.signal;
    let chips = SIGNAL_TYPES.iter().map(|kind| {
        chip(format!("signal-type-{}", kind.id), kind.name, pick.signal == Some(kind.id), c, move |s: &mut State| choose(s, kind.id))
            .help(format!("{} ohm{}", kind.ohms, if kind.pair { " between the two nets of a pair" } else { "" }))
    });
    let other = chip("signal-type-ohms".into(), "Other", pick.signal == Some("ohms"), c, |s: &mut State| choose(s, "ohms"));
    let mut out = vec![row().flex_wrap().gap(step::HALF).role("radiogroup").label("Signal type").children(chips).child(other)];
    if pick.signal == Some("ohms") {
        let input = TextInput::new(&pick.ohms)
            .height(space::FIELD_H)
            .label("Impedance in ohms")
            .placeholder("50")
            .text_style(ty::FIGURE)
            .trailing(text("\u{3a9}").font(ty::LABEL).color(c.ink_muted))
            .on_edit(|s: &mut State| &mut s.signal.ohms)
            .on_change(|s: &mut State, _| preview(s))
            .build(&kit(c))
            .key("signal-ohms")
            .autofocus();
        out.push(input);
    }
    match &pick.preview {
        Some(Ok(found)) => out.extend(shown_widths(s, c, found)),
        Some(Err(why)) => out.push(text(why.clone()).font(ty::LABEL).color(c.error).wrap().role("alert")),
        None if pick.job.is_some() => out.push(muted(c, "Looking\u{2026}")),
        None => out.push(muted(c, "Pick what these nets carry to see the track width for this board.")),
    }
    out
}

fn differing(s: &State, c: &Colors) -> Option<El> {
    let count = s.checks.signals.found.marks.iter().filter(|mark| s.signal.nets.contains(&mark.net)).count();
    (count > 0).then(|| {
        let words = if count == 1 { "1 place differs".to_owned() } else { format!("{count} places differ") };
        let show = chrome::button(&s.theme.kit, "signal-show", "Show", Weight::Secondary).help("List them in Checks").on_press(signals::open);
        row().items_center().justify_between().gap(step::S2).child(muted(c, words)).child(show)
    })
}

pub(super) fn height(s: &State) -> f32 {
    match (s.signal.nets.is_empty(), s.signal.open) {
        (true, _) => 0.0,
        (false, false) => CLOSED_H,
        (false, true) => OPEN_H,
    }
}

pub(super) fn section(s: &State) -> Option<El> {
    if s.signal.nets.is_empty() {
        return None;
    }
    let c = &s.theme.c;
    let shown: Vec<String> = names(s, &s.signal.nets).iter().map(|name| display_net(name.trim_start_matches('/'))).collect();
    let now = s.signal.rule.as_ref();
    let head = row().items_center().gap(step::S1)
        .child(parts::section_heading(c, "Signal type"))
        .child(el().grow(1.0))
        .child(chrome::button(&s.theme.kit, "signal-open", if s.signal.open { "Close" } else if now.is_some() { "Change" } else { "Set" }, Weight::Secondary)
            .help(format!("Say what {} carries", shown.join(" and ")))
            .on_press(|s: &mut State| s.signal.open = !s.signal.open));
    let mut frame = col().key("signal-type").w_full().px(space::ROW_PAD).pb(step::S3).gap(step::S1).child(head);
    frame = frame.child(muted(c, now.map_or_else(|| "Not set".to_owned(), |rule| format!("{}: {rule}", shown.join(", ")))));
    if s.signal.open {
        frame = frame.children(body(s, c));
    }
    Some(frame.children(differing(s, c)))
}

fn pick_routed(s: &mut State) {
    let codes = tools::route::routed_nets(s);
    let Some(board) = s.board() else { return };
    let pads = board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| codes.contains(&pad.net)).map(|pad| pad.uuid).collect();
    tools::cancel(s);
    s.set_selection(pads);
    follow(s);
    s.signal.open = true;
}

pub(super) const WHILE_ROUTING_H: f32 = space::BUTTON_H + 2.0 * step::S1;

pub(super) fn while_routing(s: &State) -> El {
    let button = chrome::button(&s.theme.kit, "signal-route", "Signal Type\u{2026}", Weight::Secondary).help("Stops routing, selects the net and sets what it carries");
    row().py(step::S1).child(button.on_press(pick_routed))
}

pub fn scene(s: &mut State, open: Option<&'static str>) {
    s.set_view(View::Board);
    let pad = s.board().and_then(|board| {
        board.footprints.iter().flat_map(|footprint| &footprint.pads).find(|pad| match_dp_suffix(board.net_name(pad.net)).0 > 0 && (board.net_name(pad.net).to_uppercase().contains("USB") || board.net_name(pad.net).ends_with("D+"))).map(|pad| (pad.uuid, pad.pos))
    });
    let Some((pad, at)) = pad else { return };
    s.set_selection([pad].into());
    follow(s);
    s.ui.inspector_open = true;
    if let Some(signal) = open {
        s.signal.open = true;
        choose(s, signal);
        settle(s);
    }
    let reach = V2::new(SCENE_REACH_NM, SCENE_REACH_NM);
    s.probe_to(at - reach, at + reach, false);
}

pub fn marks_scene(s: &mut State) {
    scene(s, Some("usb2"));
    apply(s);
    signals::open(s);
    signals::settle(s);
    signals::select(s, 0);
}

pub fn routing_scene(s: &mut State) {
    scene(s, None);
    let Some(&pad) = s.selected.iter().next() else { return };
    tools::route_from_pad(s, pad);
}
