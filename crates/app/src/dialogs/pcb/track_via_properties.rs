// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_track_via_properties.cpp (TransferDataToWindow and the choices of TransferDataFromWindow, with the normal padstack).

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::properties::CoordType;
use kelvin_engine::geom::V2;
use kelvin_engine::libeval::layers::layer_name;
use kelvin_engine::pcb::layer::{B_CU, F_CU, PcbLayerId, copper_stack};
use kelvin_engine::pcb::padstack_backdrill::BackdrillMode;
use kelvin_engine::pcb::via_protection;
use kelvin_engine::pcb::padstack::{INNER_LAYERS, Padstack, PadstackMode, PostMachining, PostMachiningMode, UnconnectedLayerMode, is_front_layer};
use kelvin_engine::pcb::track::{BoardTrack, Track, Via, ViaType};
use serde_json::{Value, json};

use super::{ANGLE, LENGTH};
use crate::dialogs::{Control, Dialog, Picker, Values, text};
use crate::shell::State;
use crate::shell::palette::form::{Form, Input};
use rune::TextEdit;

const BLANK: &str = "Empty: leave unchanged.";
const CLEARS: &str = "Empty: clears the value, unless the selected items differ in it.";

const fn length(name: &'static str, label: &'static str, section: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Integer, LENGTH), label, section).help(BLANK)
}

const fn percent(name: &'static str, label: &'static str, section: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Number, "A percentage."), label, section).help(BLANK)
}

const fn toggle(name: &'static str, label: &'static str, section: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Bool, ""), label, section)
}

const fn choice(name: &'static str, values: &'static [&'static str], labels: &'static [&'static str], label: &'static str, section: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Text, "").values(values), label, section).choices(labels)
}

const fn layer(name: &'static str, label: &'static str, section: &'static str, empty: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Text, ""), label, section).picker(Picker::Copper(empty))
}

const VIA_TYPES: [&str; 4] = ["through", "micro", "blind", "buried"];
const BACKDRILL: [&str; 4] = ["none", "bottom", "top", "both"];
const MACHINING: [&str; 3] = ["none", "countersink", "counterbore"];
const MACHINING_LABELS: [&str; 3] = ["None", "Countersink", "Counterbore"];
const RINGS: [&str; 4] = ["keep_all", "remove_unused_except_start_and_end", "remove_all_unused", "start_and_end_only"];

const TRACK: [&str; 8] = ["start_x", "start_y", "end_x", "end_y", "width", "layer", "solder_mask", "solder_mask_margin"];

pub(super) const PADSTACK_MODES: [&str; 3] = ["normal", "front_inner_back", "custom"];

const INNER_LABEL: &str = "Inner Layers";

const LAYER_ROWS: [&str; 5] = ["layer", "start_layer", "end_layer", "top_backdrill_layer", "bottom_backdrill_layer"];

static CONTROLS: [Control; 51] = [
    Control::new(ArgDef::new("kinds", ArgKind::Text, "").values(&["tracks", "vias", "both"]), "Selected kinds", "Common"),
    Control::new(ArgDef::new("mixed", ArgKind::Text, ""), "Fields that the items do not share", "Common"),
    Control::new(ArgDef::new("stack", ArgKind::Text, ""), "Diameters of the padstack", "Vias"),
    Control::new(ArgDef::new("editing", ArgKind::Text, ""), "Layer that the diameter shows", "Vias"),
    Control::new(ArgDef::new("copper", ArgKind::Text, ""), "Copper layers of the board", "Vias"),
    Control::new(ArgDef::new("dirty", ArgKind::Text, ""), "The padstack changed", "Vias"),
    Control::new(ArgDef::new("net", ArgKind::Text, ""), "Net", "Common").help(CLEARS).picker(Picker::Net("No net")),
    choice("shorting_nets", &["ask", "apply"], &["Ask", "Apply anyway"], "If the net shorts other nets", "Common").help("Empty: the dialog refuses a net change that shorts the touching tracks with another net and names the net."),
    choice("connected_pads", &["ask", "change", "leave"], &["Ask", "Change nets", "Leave nets"], "Pads on the old net", "Common").help("Empty: the dialog refuses a net change that also changes the net of a pad and names the pad. Leave: every net stays as it is."),
    toggle("locked", "Locked", "Common"),
    length("start_x", "Start X", "Tracks").coord(CoordType::AbsX).hidden_hint("Track values appear when a track is selected."),
    length("start_y", "Start Y", "Tracks").coord(CoordType::AbsY),
    length("end_x", "End X", "Tracks").coord(CoordType::AbsX),
    length("end_y", "End Y", "Tracks").coord(CoordType::AbsY),
    length("width", "Track width", "Tracks"),
    layer("layer", "Layer", "Tracks", "Keep layer"),
    toggle("solder_mask", "Solder mask opening", "Tracks"),
    length("solder_mask_margin", "Solder mask expansion", "Tracks").help(CLEARS),
    length("x", "Position X", "Vias").coord(CoordType::AbsX).hidden_hint("Via values appear when a via is selected."),
    length("y", "Position Y", "Vias").coord(CoordType::AbsY),
    toggle("not_free", "Automatically update via nets", "Vias"),
    choice("padstack_mode", &PADSTACK_MODES, &["Normal", "Front/Inner/Back", "Custom"], "Padstack mode", "Vias"),
    Control::new(ArgDef::new("edit_layer", ArgKind::Text, ""), "Edit layer", "Vias").help("The copper layer that the via diameter shows and edits."),
    length("diameter", "Via diameter", "Vias"),
    length("drill", "Via hole", "Vias"),
    choice("via_type", &VIA_TYPES, &["Through", "Micro", "Blind", "Buried"], "Via type", "Vias"),
    layer("start_layer", "Start layer", "Vias", "Keep layer"),
    layer("end_layer", "End layer", "Vias", "Keep layer"),
    choice("annular_rings", &RINGS, &["All copper layers", "Start, end, and connected layers", "Connected layers only", "Start and end layers only"], "Annular rings", "Vias"),
    choice("protection", &via_protection::KEYS, &via_protection::LABELS, "Protection features", "Vias"),
    choice("backdrill", &BACKDRILL, &["None", "Bottom", "Top", "Both"], "Backdrill", "Backdrill"),
    length("top_backdrill_size", "Top backdrill size", "Backdrill"),
    layer("top_backdrill_layer", "Top backdrill must-cut", "Backdrill", "Keep layer"),
    length("bottom_backdrill_size", "Bottom backdrill size", "Backdrill"),
    layer("bottom_backdrill_layer", "Bottom backdrill must-cut", "Backdrill", "Keep layer"),
    choice("top_post_machining", &MACHINING, &MACHINING_LABELS, "Top post-machining", "Hole Post-machining"),
    length("top_post_machining_size", "Top size", "Hole Post-machining"),
    length("top_post_machining_depth", "Top depth", "Hole Post-machining"),
    Control::new(ArgDef::new("top_post_machining_angle", ArgKind::Number, ANGLE), "Top angle", "Hole Post-machining").help(BLANK),
    choice("bottom_post_machining", &MACHINING, &MACHINING_LABELS, "Bottom post-machining", "Hole Post-machining"),
    length("bottom_post_machining_size", "Bottom size", "Hole Post-machining"),
    length("bottom_post_machining_depth", "Bottom depth", "Hole Post-machining"),
    Control::new(ArgDef::new("bottom_post_machining_angle", ArgKind::Number, ANGLE), "Bottom angle", "Hole Post-machining").help(BLANK),
    toggle("teardrops", "Add teardrops on via's track connections", "Teardrops"),
    toggle("teardrop_allow_two_tracks", "Allow teardrops to span two track segments", "Teardrops").hidden_hint("Turn on teardrops to edit these values."),
    length("teardrop_max_width", "Maximum width (W)", "Teardrops"),
    percent("teardrop_width_percent", "Best width (W)", "Teardrops"),
    length("teardrop_max_length", "Maximum length (L)", "Teardrops"),
    percent("teardrop_length_percent", "Best length (L)", "Teardrops"),
    percent("teardrop_width_to_size_filter_percent", "Maximum track width", "Teardrops"),
    toggle("teardrop_curved_edges", "Curved edges", "Teardrops"),
];

pub static TRACK_VIA_PROPERTIES: Dialog = Dialog {
    title: "Track & Via Properties",
    command: "board_item.set_track_via_properties",
    controls: &CONTROLS,
    args,
    shown,
    changed,
    apply: "Save track and via changes",
    selection: true,
    load,
    beside: true,
    ..Dialog::PLAIN
};

fn shown(values: &Values, name: &str) -> bool {
    let kinds = text(values, "kinds");
    let backdrill = text(values, "backdrill");
    let machined = |side: &str| text(values, &format!("{side}_post_machining"));
    let side_of = |name: &str| if name.starts_with("top_") { "top" } else { "bottom" };
    match name {
        "kinds" | "mixed" | "stack" | "editing" | "copper" | "dirty" => false,
        "edit_layer" => kinds != "tracks" && text(values, "padstack_mode") != "normal",
        _ if TRACK.contains(&name) => kinds != "vias",
        "net" | "shorting_nets" | "connected_pads" | "locked" => true,
        "top_backdrill_size" | "top_backdrill_layer" => kinds != "tracks" && !matches!(backdrill, "none" | "bottom"),
        "bottom_backdrill_size" | "bottom_backdrill_layer" => kinds != "tracks" && !matches!(backdrill, "none" | "top"),
        "top_post_machining_size" | "bottom_post_machining_size" => kinds != "tracks" && machined(side_of(name)) != "none",
        "top_post_machining_depth" | "bottom_post_machining_depth" => kinds != "tracks" && !matches!(machined(side_of(name)), "none" | "countersink"),
        "top_post_machining_angle" | "bottom_post_machining_angle" => kinds != "tracks" && !matches!(machined(side_of(name)), "none" | "counterbore"),
        "teardrop_allow_two_tracks" | "teardrop_max_width" | "teardrop_width_percent" | "teardrop_max_length" | "teardrop_length_percent" | "teardrop_width_to_size_filter_percent" | "teardrop_curved_edges" => {
            kinds != "tracks" && values.get("teardrops") != Some(&Value::Bool(false))
        }
        _ => kinds != "tracks",
    }
}

fn common<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|next| next == first).then_some(first)
}

fn fill_length(form: &mut Form, name: &str, value: Option<i32>) {
    if let Some(nm) = value {
        form.fill_length(name, i64::from(nm));
    }
}

fn fill_layer(form: &mut Form, name: &str, layer: Option<i32>) {
    if let Some(id) = layer {
        form.fill(name, &layer_name(id));
    }
}

fn fill_toggle(form: &mut Form, name: &str, value: Option<bool>) {
    if let Some(on) = value {
        form.toggle(name, on);
    }
}

fn fill_choice(form: &mut Form, name: &str, value: Option<&str>) {
    if let Some(key) = value {
        form.choose(name, key);
    }
}

fn selected<'a>(s: &'a State, ids: &[String]) -> Vec<&'a BoardTrack> {
    let Some(board) = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).map(|(_, board)| &**board) else { return Vec::new() };
    board.tracks.iter().filter(|track| ids.iter().any(|id| *id == track.uuid().to_string())).collect()
}

fn load_tracks(form: &mut Form, tracks: &[&Track]) {
    fill_length(form, "start_x", common(tracks.iter().map(|t| t.start.x)));
    fill_length(form, "start_y", common(tracks.iter().map(|t| t.start.y)));
    fill_length(form, "end_x", common(tracks.iter().map(|t| t.end.x)));
    fill_length(form, "end_y", common(tracks.iter().map(|t| t.end.y)));
    fill_length(form, "width", common(tracks.iter().map(|t| t.width)));
    fill_layer(form, "layer", common(tracks.iter().map(|t| t.layer.0)));
    fill_toggle(form, "solder_mask", common(tracks.iter().map(|t| t.has_solder_mask)));
    if let Some(Some(margin)) = common(tracks.iter().map(|t| t.local_solder_mask_margin)) {
        form.fill_length("solder_mask_margin", i64::from(margin));
    }
}

fn machining_key(props: &PostMachining) -> &'static str {
    match props.mode {
        None => "none",
        Some(PostMachiningMode::Countersink) => "countersink",
        Some(PostMachiningMode::Counterbore) => "counterbore",
    }
}

fn load_vias(form: &mut Form, vias: &[&Via]) {
    fill_length(form, "x", common(vias.iter().map(|v| v.pos.x)));
    fill_length(form, "y", common(vias.iter().map(|v| v.pos.y)));
    fill_toggle(form, "not_free", common(vias.iter().map(|v| !v.is_free)));
    fill_length(form, "diameter", common(vias.iter().map(|v| v.padstack.copper_layer(F_CU).shape.size.x)));
    fill_length(form, "drill", common(vias.iter().map(|v| v.padstack.drill.size.x)));
    fill_choice(form, "via_type", common(vias.iter().map(|v| v.via_type)).map(|kind| match kind {
        ViaType::Through => "through",
        ViaType::Micro => "micro",
        ViaType::Blind => "blind",
        ViaType::Buried => "buried",
    }));
    fill_layer(form, "start_layer", common(vias.iter().map(|v| v.padstack.drill.start.0)));
    fill_layer(form, "end_layer", common(vias.iter().map(|v| v.padstack.drill.end.0)));
    fill_choice(form, "annular_rings", common(vias.iter().map(|v| v.padstack.unconnected_layer_mode)).map(|mode| match mode {
        UnconnectedLayerMode::KeepAll => "keep_all",
        UnconnectedLayerMode::RemoveExceptStartAndEnd => "remove_unused_except_start_and_end",
        UnconnectedLayerMode::RemoveAll => "remove_all_unused",
        UnconnectedLayerMode::StartEndOnly => "start_and_end_only",
    }));
    fill_choice(form, "protection", common(vias.iter().map(|v| via_protection::preset_of(v))).filter(|key| *key != via_protection::CUSTOM));
    fill_choice(form, "backdrill", common(vias.iter().map(|v| v.padstack.backdrill_mode())).map(|mode| match mode {
        BackdrillMode::NoBackdrill => "none",
        BackdrillMode::BackdrillBottom => "bottom",
        BackdrillMode::BackdrillTop => "top",
        BackdrillMode::BackdrillBoth => "both",
    }));
    for (side, top) in [("top", true), ("bottom", false)] {
        fill_length(form, &format!("{side}_backdrill_size"), common(vias.iter().map(|v| v.padstack.backdrill_size(top))).flatten());
        fill_layer(form, &format!("{side}_backdrill_layer"), common(vias.iter().map(|v| v.padstack.backdrill_end_layer(top).0)));
    }
    for (side, front) in [("top", true), ("bottom", false)] {
        let props = |via: &&Via| if front { via.padstack.front_post_machining } else { via.padstack.back_post_machining };
        fill_choice(form, &format!("{side}_post_machining"), common(vias.iter().map(|v| machining_key(&props(v)))));
        fill_length(form, &format!("{side}_post_machining_size"), common(vias.iter().map(|v| props(v).size)));
        fill_length(form, &format!("{side}_post_machining_depth"), common(vias.iter().map(|v| props(v).depth)));
        if let Some(angle) = common(vias.iter().map(|v| props(v).angle)) {
            form.fill_angle(&format!("{side}_post_machining_angle"), f64::from(angle) / 10.0);
        }
    }
    fill_toggle(form, "teardrops", common(vias.iter().map(|v| v.teardrop.enabled)));
    fill_toggle(form, "teardrop_allow_two_tracks", common(vias.iter().map(|v| v.teardrop.allow_two_tracks)));
    fill_length(form, "teardrop_max_width", common(vias.iter().map(|v| v.teardrop.max_width)));
    fill_length(form, "teardrop_max_length", common(vias.iter().map(|v| v.teardrop.max_len)));
    for (name, ratio) in [
        ("teardrop_width_percent", common(vias.iter().map(|v| v.teardrop.best_width_ratio.to_bits()))),
        ("teardrop_length_percent", common(vias.iter().map(|v| v.teardrop.best_length_ratio.to_bits()))),
        ("teardrop_width_to_size_filter_percent", common(vias.iter().map(|v| v.teardrop.filter_ratio.to_bits()))),
    ] {
        if let Some(bits) = ratio {
            form.fill_number(name, f64::from_bits(bits) * 100.0);
        }
    }
    fill_toggle(form, "teardrop_curved_edges", common(vias.iter().map(|v| v.teardrop.curved_edges)));
}

fn load(s: &State, form: &mut Form) {
    for field in &mut form.fields {
        match &mut field.input {
            Input::Text(edit) => *edit = TextEdit::new(""),
            Input::Toggle(state) => *state = None,
            Input::Choice(index) => *index = None,
            _ => {}
        }
    }
    let items = selected(s, &form.ids);
    let tracks: Vec<&Track> = items.iter().filter_map(|item| if let BoardTrack::Track(track) = item { Some(track) } else { None }).collect();
    let vias: Vec<&Via> = items.iter().filter_map(|item| if let BoardTrack::Via(via) = item { Some(via) } else { None }).collect();
    form.choose("kinds", match (tracks.is_empty(), vias.is_empty()) {
        (false, true) => "tracks",
        (true, false) => "vias",
        _ => "both",
    });
    let board = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).map(|(_, board)| &**board);
    let name_of = |code: i32| board.and_then(|board| usize::try_from(code).ok().and_then(|at| board.nets.get(at))).cloned().unwrap_or_default();
    let nets = common(items.iter().map(|item| match item {
        BoardTrack::Track(track) => track.net,
        BoardTrack::Via(via) => via.net,
    }));
    let mut mixed = Vec::new();
    match nets {
        Some(code) => {
            form.fill("net", &name_of(code));
        }
        None => mixed.push("net"),
    }
    fill_toggle(form, "locked", common(items.iter().map(|item| match item {
        BoardTrack::Track(track) => track.locked,
        BoardTrack::Via(via) => via.locked,
    })));
    if tracks.len() > 1 && common(tracks.iter().map(|t| t.local_solder_mask_margin)).is_none() {
        mixed.push("solder_mask_margin");
    }
    form.fill("mixed", &mixed.join(","));
    load_tracks(form, &tracks);
    load_vias(form, &vias);
    let first = form.ids.iter().find_map(|id| vias.iter().find(|via| via.uuid.to_string() == *id));
    if let Some(board) = board {
        let copper: Vec<String> = copper_stack(board.copper_layer_count).into_iter().map(|layer| crate::shell::names::layer_name(board, layer)).collect();
        form.fill("copper", &copper.join(","));
        if let Some(first) = first {
            load_padstack(form, &first.padstack);
        }
        for name in LAYER_ROWS {
            if let Some(layer) = PcbLayerId::name_to_layer(text(&form.values(), name)) {
                form.fill(name, &crate::shell::names::layer_name(board, layer));
            }
        }
    }
}

fn args(values: &Values, form: &Form) -> Values {
    let mixed = text(values, "mixed");
    let mut args = Values::new();
    args.insert("selection".into(), json!(form.ids));
    if shown(values, "padstack_mode") {
        if text(values, "dirty") == "1" {
            args.insert("padstack_mode".into(), json!(text(values, "padstack_mode")));
            let diameters = layer_sizes(text(values, "stack")).into_iter().map(|(layer, size)| format!("{}={size}", layer_name(layer.0)));
            args.insert("layer_diameters".into(), json!(diameters.collect::<Vec<_>>().join(",")));
        }
        args.insert("edit_layer".into(), json!(text(values, "editing")));
    }
    for name in CONTROLS.iter().map(|control| control.def.name).filter(|name| shown(values, name) && !matches!(*name, "padstack_mode" | "edit_layer")) {
        let value = values.get(name).filter(|value| !value.is_null() && value.as_str() != Some(""));
        let standard = value.and_then(Value::as_str).filter(|_| LAYER_ROWS.contains(&name)).and_then(|label| standard_layer_name(text(values, "copper"), label)).map(Value::from);
        let value = standard.as_ref().or(value);
        match (value, name) {
            (Some(value), _) => {
                args.insert(name.to_owned(), value.clone());
            }
            (None, "net") if !mixed.split(',').any(|field| field == "net") => {
                args.insert("net".into(), json!(""));
            }
            (None, "solder_mask_margin") if !mixed.split(',').any(|field| field == "solder_mask_margin") => {
                args.insert(name.to_owned(), Value::Null);
            }
            _ => {}
        }
    }
    args
}

pub fn refusal_words(message: &str) -> String {
    for (cut, advice) in [
        (" Pass shorting_nets", "Choose Apply anyway at If the net shorts other nets."),
        (" Pass connected_pads", "Choose Change nets or Leave nets at Pads on the old net."),
    ] {
        if let Some((reason, _)) = message.split_once(cut) {
            return format!("{reason} {advice}");
        }
    }
    message.to_owned()
}

fn standard_layer_name(copper: &str, label: &str) -> Option<String> {
    let names: Vec<&str> = copper.split(',').collect();
    let at = names.iter().position(|name| *name == label)?;
    copper_stack(names.len() as i32).get(at).map(|layer| layer_name(layer.0))
}

fn layer_sizes(text: &str) -> Vec<(PcbLayerId, i32)> {
    let pair = |pair: &str| {
        let (layer, size) = pair.split_once('=')?;
        Some((PcbLayerId(layer.parse().ok()?), size.parse().ok()?))
    };
    text.split(',').filter_map(pair).collect()
}

fn stack_of(mode: PadstackMode, sizes: &str) -> Padstack {
    let mut stack = Padstack::new();
    stack.mode = mode;
    for (layer, size) in layer_sizes(sizes) {
        stack.copper_props.entry(layer).or_default().shape.size = V2 { x: size, y: size };
    }
    stack
}

fn sizes_of(stack: &Padstack) -> String {
    stack.copper_props.iter().map(|(layer, props)| format!("{}={}", layer.0, props.shape.size.x)).collect::<Vec<_>>().join(",")
}

pub(super) fn mode_of(key: &str) -> PadstackMode {
    match key {
        "front_inner_back" => PadstackMode::FrontInnerBack,
        "custom" => PadstackMode::Custom,
        _ => PadstackMode::Normal,
    }
}

fn mode_key(mode: PadstackMode) -> &'static str {
    PADSTACK_MODES[mode as usize]
}

fn edit_labels(mode: PadstackMode, copper: &[&str]) -> Vec<String> {
    let first_and_last = || (copper.first().copied().unwrap_or_default().to_owned(), copper.last().copied().unwrap_or_default().to_owned());
    match mode {
        PadstackMode::Normal => vec!["All layers".to_owned()],
        PadstackMode::FrontInnerBack => {
            let (front, back) = first_and_last();
            vec![front, INNER_LABEL.to_owned(), back]
        }
        PadstackMode::Custom => copper.iter().map(|name| (*name).to_owned()).collect(),
    }
}

pub(super) fn layer_of_label(mode: PadstackMode, label: &str, copper: &[&str]) -> PcbLayerId {
    match mode {
        PadstackMode::Normal => F_CU,
        PadstackMode::FrontInnerBack => match label {
            INNER_LABEL => INNER_LAYERS,
            _ if copper.last().is_some_and(|back| *back == label) => B_CU,
            _ => F_CU,
        },
        PadstackMode::Custom => {
            let at = copper.iter().position(|name| *name == label).unwrap_or(0);
            copper_stack(copper.len() as i32).get(at).copied().unwrap_or(F_CU)
        }
    }
}

pub(super) fn set_edit_layers(form: &mut Form, mode: PadstackMode, editing: PcbLayerId) {
    let values = form.values();
    let copper: Vec<&str> = text(&values, "copper").split(',').collect();
    let labels = edit_labels(mode, &copper);
    let chosen = labels.iter().position(|label| layer_of_label(mode, label, &copper) == editing);
    if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == "edit_layer") {
        field.set_choices(&labels, chosen);
    }
}

fn load_padstack(form: &mut Form, first: &Padstack) {
    form.fill("stack", &sizes_of(first));
    form.fill("editing", &layer_name(F_CU.0));
    form.fill("dirty", "0");
    form.choose("padstack_mode", mode_key(first.mode));
    set_edit_layers(form, first.mode, F_CU);
}

fn changed(form: &mut Form, name: &str) {
    if !matches!(name, "padstack_mode" | "edit_layer") {
        return;
    }
    let values = form.values();
    let mode = mode_of(text(&values, "padstack_mode"));
    let mut stack = stack_of(mode, text(&values, "stack"));
    let mut editing = PcbLayerId::name_to_layer(text(&values, "editing")).unwrap_or(F_CU);
    if name == "padstack_mode" {
        editing = match mode {
            PadstackMode::Normal => F_CU,
            PadstackMode::FrontInnerBack if is_front_layer(editing) || editing == B_CU => editing,
            PadstackMode::FrontInnerBack => INNER_LAYERS,
            PadstackMode::Custom => editing,
        };
        form.fill("dirty", "1");
        form.fill("editing", &layer_name(editing.0));
        set_edit_layers(form, mode, editing);
        return;
    }
    if let Some(diameter) = values.get("diameter").and_then(Value::as_i64).map(|nm| nm as i32)
        && stack.copper_layer(editing).shape.size.x != diameter
    {
        stack.set_size(V2 { x: diameter, y: diameter }, editing);
        form.fill("stack", &sizes_of(&stack));
        form.fill("dirty", "1");
    }
    let copper: Vec<&str> = text(&values, "copper").split(',').collect();
    editing = layer_of_label(mode, text(&values, "edit_layer"), &copper);
    form.fill("editing", &layer_name(editing.0));
    form.fill_length("diameter", i64::from(stack.copper_layer(editing).shape.size.x));
}

pub fn scene(s: &mut State, tracks: usize, vias: usize) {
    s.set_view(crate::shell::View::Board);
    let ids: Vec<_> = {
        let Some(board) = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).map(|(_, board)| &**board) else { return };
        let picked = |want_via: bool, count: usize| board.tracks.iter().filter(move |track| matches!(track, BoardTrack::Via(_)) == want_via).take(count).map(BoardTrack::uuid).collect::<Vec<_>>();
        picked(false, tracks).into_iter().chain(picked(true, vias)).collect()
    };
    s.set_selection(ids.into_iter().collect());
    s.zoom_to_selection(false);
    crate::dialogs::open(s, &TRACK_VIA_PROPERTIES);
}

pub fn scene_padstack(s: &mut State) {
    scene(s, 0, 1);
    if let Some(form) = s.palette.form.as_mut() {
        form.choose("padstack_mode", "front_inner_back");
        changed(form, "padstack_mode");
        form.choose("edit_layer", "Inner Layers");
        changed(form, "edit_layer");
    }
}

pub fn scene_net_change(s: &mut State) {
    scene(s, 1, 0);
    let current = s.palette.form.as_ref().map(|form| text(&form.values(), "net").to_owned()).unwrap_or_default();
    let other = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).and_then(|(_, board)| board.nets.iter().find(|net| !net.is_empty() && **net != current).cloned());
    if let (Some(other), Some(form)) = (other, s.palette.form.as_mut()) {
        form.fill("net", &other);
        crate::shell::palette::form::check(s);
    }
}
