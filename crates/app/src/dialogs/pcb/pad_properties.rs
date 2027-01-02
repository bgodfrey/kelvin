// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_pad_properties.cpp (the Pad Properties of the board editor and of the footprint editor, with the normal padstack).

use kelvin_engine::core::pcb_transform::reverse_pad_of_back_footprint;
use kelvin_engine::properties::CoordType;
use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::libeval::layers::layer_name;
use kelvin_engine::pcb::layer::{B_ADHES, B_CU, B_MASK, B_PASTE, B_SILKS, DWGS_USER, ECO1_USER, ECO2_USER, F_ADHES, F_CU, F_MASK, F_PASTE, F_SILKS, Lset, PcbLayerId, copper_stack};
use kelvin_engine::pcb::pad::{Pad, PadAttrib, PadProp};
use kelvin_engine::pcb::padstack::{CopperLayerProps, DrillShape, INNER_LAYERS, PadShape, PadstackMode, PostMachining, PostMachiningMode, UnconnectedLayerMode, is_front_layer};
use kelvin_engine::pcb::padstack_backdrill::BackdrillMode;
use serde_json::{Map, Value, json};

use super::pad_primitives;
use super::track_via_properties::{PADSTACK_MODES, layer_of_label, mode_of, set_edit_layers};
use super::{ANGLE, LENGTH};
use crate::dialogs::{Control, Dialog, Picker, Values, on, subject_line, text};
use crate::shell::State;
use crate::shell::palette::form::Form;

const OVERRIDE: &str = "Empty: the value of the board setup.";
const KEEP: &str = "A percentage.";

const fn length(name: &'static str, label: &'static str, section: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Integer, LENGTH), label, section)
}

const fn over(name: &'static str, label: &'static str, section: &'static str) -> Control {
    length(name, label, section).help(OVERRIDE)
}

const fn percent(name: &'static str, label: &'static str, section: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Number, KEEP), label, section)
}

const fn toggle(name: &'static str, label: &'static str, section: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Bool, "").default("false"), label, section)
}

const fn choice(name: &'static str, values: &'static [&'static str], labels: &'static [&'static str], label: &'static str, section: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Text, "").values(values), label, section).choices(labels)
}

const TECHNICAL: [(&str, PcbLayerId, &str); 11] = [
    ("layer_f_adhes", F_ADHES, "Front adhesive"),
    ("layer_b_adhes", B_ADHES, "Back adhesive"),
    ("layer_f_paste", F_PASTE, "Front solder paste"),
    ("layer_b_paste", B_PASTE, "Back solder paste"),
    ("layer_f_silks", F_SILKS, "Front silk screen"),
    ("layer_b_silks", B_SILKS, "Back silk screen"),
    ("layer_f_mask", F_MASK, "Front solder mask"),
    ("layer_b_mask", B_MASK, "Back solder mask"),
    ("layer_dwgs", DWGS_USER, "Drafting notes"),
    ("layer_eco1", ECO1_USER, "E.C.O.1"),
    ("layer_eco2", ECO2_USER, "E.C.O.2"),
];

const BACKDRILL: [&str; 4] = ["none", "bottom", "top", "both"];
const MACHINING: [&str; 3] = ["none", "countersink", "counterbore"];
const MACHINING_LABELS: [&str; 3] = ["None", "Countersink", "Counterbore"];

const SHAPES: [&str; 9] = ["circle", "oval", "rectangle", "trapezoid", "roundrect", "chamfered", "chamfered_rounded", "custom_circle", "custom_rectangle"];
const SHAPE_LABELS: [&str; 9] = [
    "Circular",
    "Oval",
    "Rectangular",
    "Trapezoidal",
    "Rounded rectangle",
    "Chamfered rectangle",
    "Chamfered with other corners rounded",
    "Custom (circular base)",
    "Custom (rectangular base)",
];
const FABRICATION: [&str; 9] = ["none", "bga", "fiducial_local", "fiducial_global", "testpoint", "heatsink", "mechanical", "castellated", "pressfit"];

const NAMES: usize = 76;

const SHAPE_FIELDS: [&str; 14] = [
    "primitives",
    "shape",
    "size_x",
    "size_y",
    "trapezoid_delta",
    "trapezoid_axis",
    "corner_ratio",
    "chamfer_ratio",
    "chamfer_top_left",
    "chamfer_top_right",
    "chamfer_bottom_left",
    "chamfer_bottom_right",
    "offset_x",
    "offset_y",
];

static CONTROLS: [Control; NAMES] = [
    Control::new(ArgDef::new("type", ArgKind::Text, "").values(&["through_hole", "smd", "connector", "npth", "aperture"]), "Pad type", "Pad")
        .choices(&["Through-hole", "SMD", "Edge connector", "NPTH, mechanical", "SMD aperture"]),
    Control::new(ArgDef::new("number", ArgKind::Text, ""), "Pad number", "Pad"),
    Control::new(ArgDef::new("net", ArgKind::Text, ""), "Net name", "Pad").help("Type to narrow the list. No net leaves the pad unconnected.").picker(Picker::Net("No net")),
    length("x", "Position X", "Pad").coord(CoordType::AbsX),
    length("y", "Position Y", "Pad").coord(CoordType::AbsY),
    Control::new(ArgDef::new("orientation", ArgKind::Number, ANGLE), "Orientation", "Pad"),
    choice("fabrication_property", &FABRICATION, &["None", "BGA pad", "Fiducial, local to footprint", "Fiducial, global to board", "Test point pad", "Heatsink pad", "Mechanical pad", "Castellated pad", "Press-fit pad"], "Fabrication property", "Pad"),
    choice("padstack_mode", &PADSTACK_MODES, &["Normal", "Front/Inner/Back", "Custom"], "Padstack mode", "Shape"),
    Control::new(ArgDef::new("edit_layer", ArgKind::Text, ""), "Edit layer", "Shape").help("The copper layer that the shape values below show and edit."),
    Control::new(ArgDef::new("copper", ArgKind::Text, ""), "Copper layers of the board", "Shape"),
    Control::new(ArgDef::new("editing", ArgKind::Text, ""), "Layer that the shape values show", "Shape"),
    Control::new(ArgDef::new("layer_values", ArgKind::Text, ""), "Shape values of each copper layer", "Shape"),
    choice("shape", &SHAPES, &SHAPE_LABELS, "Pad shape", "Shape"),
    length("size_x", "Pad size X", "Shape"),
    length("size_y", "Pad size Y", "Shape"),
    length("trapezoid_delta", "Trapezoid delta", "Shape"),
    choice("trapezoid_axis", &["horizontal", "vertical"], &["Horizontal", "Vertical"], "Trapezoid axis", "Shape"),
    percent("corner_ratio", "Corner size", "Shape").help("A percentage of the shorter side, from 0 to 50."),
    percent("chamfer_ratio", "Chamfer size", "Shape").help("A percentage of the shorter side, from 0 to 50."),
    toggle("chamfer_top_left", "Chamfer top left", "Shape"),
    toggle("chamfer_top_right", "Chamfer top right", "Shape"),
    toggle("chamfer_bottom_left", "Chamfer bottom left", "Shape"),
    toggle("chamfer_bottom_right", "Chamfer bottom right", "Shape"),
    length("offset_x", "Offset shape from hole X", "Shape").help("0 keeps the shape centered on the hole."),
    length("offset_y", "Offset shape from hole Y", "Shape"),
    Control::new(ArgDef::new("primitives", ArgKind::Text, ""), "Custom shape primitives", "Shape").help(pad_primitives::HELP),
    choice("hole_shape", &["round", "oblong"], &["Round", "Oblong"], "Hole shape", "Hole").hidden_hint("Drill values appear on through-hole and NPTH pads."),
    length("hole_x", "Hole size X", "Hole"),
    length("hole_y", "Hole size Y", "Hole"),
    length("pad_to_die_length", "Pad to die length", "Hole").help("0 for none."),
    Control::new(ArgDef::new("pad_to_die_delay", ArgKind::Integer, "Picoseconds."), "Pad to die delay", "Hole").help("0 for none."),
    choice("backdrill", &BACKDRILL, &["None", "Bottom", "Top", "Both"], "Backdrill", "Backdrill").hidden_hint("Backdrill appears on a plated pad with a round hole."),
    length("top_backdrill_size", "Top backdrill size", "Backdrill"),
    Control::new(ArgDef::new("top_backdrill_layer", ArgKind::Text, ""), "Top backdrill must-cut", "Backdrill").picker(Picker::Copper("Keep layer")),
    length("bottom_backdrill_size", "Bottom backdrill size", "Backdrill"),
    Control::new(ArgDef::new("bottom_backdrill_layer", ArgKind::Text, ""), "Bottom backdrill must-cut", "Backdrill").picker(Picker::Copper("Keep layer")),
    choice("top_post_machining", &MACHINING, &MACHINING_LABELS, "Top post-machining", "Hole Post-machining").hidden_hint("Post-machining appears on a plated pad with a round hole."),
    length("top_post_machining_size", "Top size", "Hole Post-machining"),
    length("top_post_machining_depth", "Top depth", "Hole Post-machining"),
    Control::new(ArgDef::new("top_post_machining_angle", ArgKind::Number, ANGLE), "Top angle", "Hole Post-machining"),
    choice("bottom_post_machining", &MACHINING, &MACHINING_LABELS, "Bottom post-machining", "Hole Post-machining"),
    length("bottom_post_machining_size", "Bottom size", "Hole Post-machining"),
    length("bottom_post_machining_depth", "Bottom depth", "Hole Post-machining"),
    Control::new(ArgDef::new("bottom_post_machining_angle", ArgKind::Number, ANGLE), "Bottom angle", "Hole Post-machining"),
    choice("copper_through", &["all", "front_back_connected", "connected_only", "none"], &["All copper layers", "Front, back and connected layers", "Connected layers only", "No copper layers"], "Copper layers", "Layers"),
    choice("copper_npth", &["front_back", "front", "back", "none"], &["Front and back", "Front only", "Back only", "No copper layers"], "Copper layers", "Layers"),
    choice("copper_smd", &["front", "back"], &["Front", "Back"], "Copper layers", "Layers"),
    toggle(TECHNICAL[0].0, TECHNICAL[0].2, "Technical Layers"),
    toggle(TECHNICAL[1].0, TECHNICAL[1].2, "Technical Layers"),
    toggle(TECHNICAL[2].0, TECHNICAL[2].2, "Technical Layers"),
    toggle(TECHNICAL[3].0, TECHNICAL[3].2, "Technical Layers"),
    toggle(TECHNICAL[4].0, TECHNICAL[4].2, "Technical Layers"),
    toggle(TECHNICAL[5].0, TECHNICAL[5].2, "Technical Layers"),
    toggle(TECHNICAL[6].0, TECHNICAL[6].2, "Technical Layers"),
    toggle(TECHNICAL[7].0, TECHNICAL[7].2, "Technical Layers"),
    toggle(TECHNICAL[8].0, TECHNICAL[8].2, "Technical Layers"),
    toggle(TECHNICAL[9].0, TECHNICAL[9].2, "Technical Layers"),
    toggle(TECHNICAL[10].0, TECHNICAL[10].2, "Technical Layers"),
    over("clearance", "Pad clearance", "Clearance"),
    over("solder_mask_margin", "Solder mask expansion", "Clearance"),
    over("solder_paste_margin", "Solder paste clearance", "Clearance"),
    percent("solder_paste_margin_ratio", "Solder paste relative clearance", "Clearance").help(OVERRIDE),
    choice("zone_connection", &["inherited", "full", "thermal", "none"], &["Use zone setting", "Solid", "Thermal relief", "None"], "Pad connection", "Connection to Copper Zones"),
    choice("zone_custom_shape", &["outline", "convex_hull"], &["Outline", "Convex hull"], "Zone knockout", "Connection to Copper Zones").help("How a zone clears this custom pad.").hidden_hint("Zone knockout appears for a custom pad shape."),
    over("thermal_gap", "Thermal relief gap", "Connection to Copper Zones"),
    over("spoke_width", "Thermal relief spoke width", "Connection to Copper Zones"),
    Control::new(ArgDef::new("spoke_angle", ArgKind::Number, ANGLE), "Thermal relief spoke angle", "Connection to Copper Zones"),
    toggle("teardrops", "Add teardrops on the track connections of the pad", "Teardrops"),
    choice("teardrop_prefer_zone_connection", &["yes", "no"], &["Yes", "No"], "Prefer zone connection", "Teardrops").hidden_hint("Turn on teardrops to edit these values."),
    choice("teardrop_allow_two_tracks", &["yes", "no"], &["Yes", "No"], "Allow teardrops to span two track segments", "Teardrops"),
    percent("teardrop_width_to_size_filter_percent", "Track width limit", "Teardrops").help("Maximum pad size to track width ratio that creates a teardrop. 100 always creates one."),
    percent("teardrop_length_percent", "Best length (L)", "Teardrops"),
    length("teardrop_max_length", "Maximum length (L)", "Teardrops"),
    percent("teardrop_width_percent", "Best width (W)", "Teardrops"),
    length("teardrop_max_width", "Maximum width (W)", "Teardrops"),
    choice("teardrop_curved_edges", &["yes", "no"], &["Yes", "No"], "Curved edges", "Teardrops"),
];

pub static BOARD_PAD_PROPERTIES: Dialog = Dialog {
    title: "Pad Properties",
    command: "board.set_pad_properties",
    controls: &CONTROLS,
    args,
    shown,
    changed,
    key: key_of,
    check,
    apply: "Save pad changes",
    selection: true,
    load,
    beside: true,
    ..Dialog::PLAIN
};

pub static FOOTPRINT_PAD_PROPERTIES: Dialog = Dialog {
    title: "Pad Properties of a Library Footprint",
    command: "footprint.set_pad_properties",
    controls: &CONTROLS,
    args,
    shown: shown_in_library,
    changed,
    key: key_of,
    check,
    apply: "Save pad changes",
    selection: true,
    load,
    ..Dialog::PLAIN
};

fn check(values: &Values) -> Option<(&'static str, String)> {
    if shown(values, "primitives") {
        if let Err(reason) = pad_primitives::parse(text(values, "primitives"), crate::shell::model::Units::Mm) {
            return Some(("primitives", reason));
        }
    }
    if text(values, "padstack_mode") != "normal" {
        let editing = text(values, "editing");
        let store: Map<String, Value> = serde_json::from_str(text(values, "layer_values")).unwrap_or_default();
        for (layer, shape) in store.iter().filter(|(layer, _)| layer.as_str() != editing) {
            let mut merged = values.clone();
            merged.extend(shape.as_object().into_iter().flatten().map(|(name, value)| (name.clone(), value.clone())));
            if !shown(&merged, "primitives") {
                continue;
            }
            if let Err(reason) = pad_primitives::parse(text(&merged, "primitives"), crate::shell::model::Units::Mm) {
                return Some(("primitives", format!("layer {layer}: {reason}")));
            }
        }
    }
    None
}

fn key_of(form: &Form) -> String {
    form.dialog.map_or_else(String::new, |dialog| dialog.title.to_owned())
}

fn shown_in_library(values: &Values, name: &str) -> bool {
    name != "net" && shown(values, name)
}

fn shown(values: &Values, name: &str) -> bool {
    let kind = text(values, "type");
    let shape = text(values, "shape");
    let plated = matches!(kind, "through_hole" | "npth");
    let chamfered = matches!(shape, "chamfered" | "chamfered_rounded");
    match name {
        "copper" | "editing" | "layer_values" => false,
        "primitives" => shape.starts_with("custom"),
        "edit_layer" => text(values, "padstack_mode") != "normal",
        "number" | "net" => kind != "npth",
        "size_y" => !matches!(shape, "circle" | "custom_circle"),
        "trapezoid_delta" | "trapezoid_axis" => shape == "trapezoid",
        "corner_ratio" => matches!(shape, "roundrect" | "chamfered_rounded"),
        "chamfer_ratio" | "chamfer_top_left" | "chamfer_top_right" | "chamfer_bottom_left" | "chamfer_bottom_right" => chamfered,
        "hole_shape" | "hole_x" => plated,
        "hole_y" => plated && text(values, "hole_shape") == "oblong",
        "backdrill" | "top_post_machining" | "bottom_post_machining" => plated && text(values, "hole_shape") != "oblong",
        "top_backdrill_size" | "top_backdrill_layer" => shown(values, "backdrill") && !matches!(text(values, "backdrill"), "none" | "bottom"),
        "bottom_backdrill_size" | "bottom_backdrill_layer" => shown(values, "backdrill") && !matches!(text(values, "backdrill"), "none" | "top"),
        "top_post_machining_size" | "bottom_post_machining_size" => shown(values, &name.replace("_size", "")) && text(values, &name.replace("_size", "")) != "none",
        "top_post_machining_depth" | "bottom_post_machining_depth" => shown(values, &name.replace("_depth", "")) && !matches!(text(values, &name.replace("_depth", "")), "none" | "countersink"),
        "top_post_machining_angle" | "bottom_post_machining_angle" => shown(values, &name.replace("_angle", "")) && !matches!(text(values, &name.replace("_angle", "")), "none" | "counterbore"),
        "copper_through" => kind == "through_hole",
        "copper_npth" => kind == "npth",
        "copper_smd" => matches!(kind, "smd" | "connector"),
        "zone_custom_shape" => shape.starts_with("custom"),
        "teardrop_prefer_zone_connection" | "teardrop_allow_two_tracks" | "teardrop_width_to_size_filter_percent" | "teardrop_length_percent" | "teardrop_max_length" | "teardrop_width_percent" | "teardrop_max_width" | "teardrop_curved_edges" => {
            on(values, "teardrops")
        }
        _ => true,
    }
}

fn selected<'a>(s: &'a State, ids: &[String]) -> Option<(&'a kelvin_engine::pcb::board::Board, Pad)> {
    let boards = [s.engine.as_ref()?.design().board.as_ref().map(|(_, board)| &**board), s.footprint_editor.board.as_ref()];
    boards.into_iter().flatten().find_map(|board| {
        board.footprints.iter().find_map(|footprint| {
            let mut pad = footprint.pads.iter().find(|pad| ids.iter().any(|id| *id == pad.uuid.to_string()))?.clone();
            reverse_pad_of_back_footprint(board, footprint, &mut pad);
            Some((board, pad))
        })
    })
}

fn machining_key(props: &PostMachining) -> &'static str {
    match props.mode {
        None => "none",
        Some(PostMachiningMode::Countersink) => "countersink",
        Some(PostMachiningMode::Counterbore) => "counterbore",
    }
}

fn yes_no(on: bool) -> &'static str {
    if on { "yes" } else { "no" }
}

fn load_shape(form: &mut Form, layer: &CopperLayerProps) {
    let props = &layer.shape;
    form.fill("primitives", &pad_primitives::format(&layer.custom_shapes, form.units));
    form.choose("shape", match props.shape {
        PadShape::Circle => "circle",
        PadShape::Oval => "oval",
        PadShape::Rectangle => "rectangle",
        PadShape::Trapezoid => "trapezoid",
        PadShape::RoundRect => "roundrect",
        PadShape::ChamferedRect if props.round_rect_radius_ratio > 0.0 => "chamfered_rounded",
        PadShape::ChamferedRect => "chamfered",
        PadShape::Custom if props.anchor_shape == PadShape::Circle => "custom_circle",
        PadShape::Custom => "custom_rectangle",
    });
    form.fill_length("size_x", i64::from(props.size.x));
    form.fill_length("size_y", i64::from(props.size.y));
    let (delta, vertical) = if props.trapezoid_delta_size.y != 0 { (props.trapezoid_delta_size.y, true) } else { (props.trapezoid_delta_size.x, false) };
    form.fill_length("trapezoid_delta", i64::from(delta));
    form.choose("trapezoid_axis", if vertical { "vertical" } else { "horizontal" });
    form.fill_number("corner_ratio", props.round_rect_radius_ratio * 100.0);
    form.fill_number("chamfer_ratio", props.chamfered_rect_ratio * 100.0);
    for (name, bit) in [("chamfer_top_left", 1), ("chamfer_top_right", 2), ("chamfer_bottom_left", 4), ("chamfer_bottom_right", 8)] {
        form.toggle(name, props.chamfered_rect_positions & bit != 0);
    }
    form.fill_length("offset_x", i64::from(props.offset.x));
    form.fill_length("offset_y", i64::from(props.offset.y));
}

fn snapshot(values: &Values) -> Value {
    Value::Object(SHAPE_FIELDS.iter().filter_map(|name| values.get(*name).map(|value| ((*name).to_owned(), value.clone()))).collect())
}

fn restore(form: &mut Form, shape: &Value) {
    for name in SHAPE_FIELDS {
        let value = shape.get(name).filter(|value| !value.is_null());
        match (name, value) {
            ("primitives", Some(Value::String(text))) => {
                form.fill(name, text);
            }
            ("shape" | "trapezoid_axis", Some(Value::String(key))) => {
                form.choose(name, key);
            }
            ("chamfer_top_left" | "chamfer_top_right" | "chamfer_bottom_left" | "chamfer_bottom_right", Some(Value::Bool(on))) => form.toggle(name, *on),
            ("corner_ratio" | "chamfer_ratio", Some(number)) => form.fill_number(name, number.as_f64().unwrap_or_default()),
            (_, Some(number)) if number.is_i64() => form.fill_length(name, number.as_i64().unwrap_or_default()),
            _ => {
                form.fill(name, "");
            }
        }
    }
}

fn changed(form: &mut Form, name: &str) {
    if !matches!(name, "padstack_mode" | "edit_layer") {
        return;
    }
    let values = form.values();
    let mode = mode_of(text(&values, "padstack_mode"));
    let copper: Vec<&str> = text(&values, "copper").split(',').collect();
    let mut store: Map<String, Value> = serde_json::from_str(text(&values, "layer_values")).unwrap_or_default();
    let previous = PcbLayerId::name_to_layer(text(&values, "editing")).unwrap_or(F_CU);
    store.insert(layer_name(previous.0), snapshot(&values));
    let editing = if name == "padstack_mode" {
        match mode {
            PadstackMode::Normal => F_CU,
            PadstackMode::FrontInnerBack if is_front_layer(previous) || previous == B_CU => previous,
            PadstackMode::FrontInnerBack => INNER_LAYERS,
            PadstackMode::Custom => previous,
        }
    } else {
        layer_of_label(mode, text(&values, "edit_layer"), &copper)
    };
    form.fill("editing", &layer_name(editing.0));
    if let Some(shape) = store.get(&layer_name(editing.0)).or_else(|| store.get(&layer_name(F_CU.0))).cloned() {
        restore(form, &shape);
    }
    form.fill("layer_values", &Value::Object(store).to_string());
    if name == "padstack_mode" {
        set_edit_layers(form, mode, editing);
    }
}

fn load(s: &State, form: &mut Form) {
    let Some((board, pad)) = selected(s, &form.ids) else { return };
    let pad = &pad;
    let layers = pad.padstack.layer_set;
    let copper = layers.and(Lset::all_cu());
    let aperture = pad.attribute == PadAttrib::Smd && !copper.any();
    form.choose("type", match (pad.attribute, aperture) {
        (PadAttrib::Pth, _) => "through_hole",
        (PadAttrib::Smd, true) => "aperture",
        (PadAttrib::Smd, false) => "smd",
        (PadAttrib::Conn, _) => "connector",
        (PadAttrib::Npth, _) => "npth",
    });
    form.fill("number", &pad.number);
    let net = usize::try_from(pad.net).ok().and_then(|code| board.nets.get(code));
    let shown = |layer| crate::shell::names::layer_name(board, layer);
    let side = match copper.ui_order().as_slice() {
        [one] => shown(*one),
        _ => String::new(),
    };
    form.subject = subject_line([&format!("Pad {}", pad.number), &net.map_or_else(String::new, |name| crate::shell::net_name::display_net(name)), &side]);
    form.fill("net", net.map_or("", String::as_str));
    form.fill_length("x", i64::from(pad.pos.x));
    form.fill_length("y", i64::from(pad.pos.y));
    form.fill_angle("orientation", { let mut angle = pad.padstack.orientation; angle.normalize180().degrees() });
    form.choose("fabrication_property", match pad.property {
        PadProp::None => "none",
        PadProp::Bga => "bga",
        PadProp::FiducialLocal => "fiducial_local",
        PadProp::FiducialGlbl => "fiducial_global",
        PadProp::Testpoint => "testpoint",
        PadProp::Heatsink => "heatsink",
        PadProp::Mechanical => "mechanical",
        PadProp::Castellated => "castellated",
        PadProp::Pressfit => "pressfit",
    });
    load_shape(form, pad.padstack.copper_layer(F_CU));
    let stack = copper_stack(board.copper_layer_count);
    let mut store = Map::new();
    for (layer, defined) in &pad.padstack.copper_props {
        load_shape(form, defined);
        store.insert(layer_name(layer.0), snapshot(&form.values()));
    }
    load_shape(form, pad.padstack.copper_layer(F_CU));
    form.fill("layer_values", &Value::Object(store).to_string());
    if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == "edit_layer") {
        field.set_layer_names(&stack, board);
    }
    form.fill("copper", &stack.iter().map(|layer| layer_name(layer.0)).collect::<Vec<_>>().join(","));
    form.fill("editing", &layer_name(F_CU.0));
    form.choose("padstack_mode", PADSTACK_MODES[pad.padstack.mode as usize]);
    set_edit_layers(form, pad.padstack.mode, F_CU);
    form.choose("hole_shape", if pad.padstack.drill.shape == DrillShape::Oblong { "oblong" } else { "round" });
    form.fill_length("hole_x", i64::from(pad.padstack.drill.size.x));
    form.fill_length("hole_y", i64::from(pad.padstack.drill.size.y));
    form.choose("backdrill", match pad.padstack.backdrill_mode() {
        BackdrillMode::NoBackdrill => "none",
        BackdrillMode::BackdrillBottom => "bottom",
        BackdrillMode::BackdrillTop => "top",
        BackdrillMode::BackdrillBoth => "both",
    });
    for (side, top) in [("top", true), ("bottom", false)] {
        if let Some(size) = pad.padstack.backdrill_size(top) {
            form.fill_length(&format!("{side}_backdrill_size"), i64::from(size));
        }
        let end = pad.padstack.backdrill_end_layer(top);
        if end.is_copper() {
            form.fill(&format!("{side}_backdrill_layer"), &layer_name(end.0));
        }
    }
    for (side, machining) in [("top", &pad.padstack.front_post_machining), ("bottom", &pad.padstack.back_post_machining)] {
        form.choose(&format!("{side}_post_machining"), machining_key(machining));
        form.fill_length(&format!("{side}_post_machining_size"), i64::from(machining.size));
        form.fill_length(&format!("{side}_post_machining_depth"), i64::from(machining.depth));
        form.fill_angle(&format!("{side}_post_machining_angle"), f64::from(machining.angle) / 10.0);
    }
    form.fill_length("pad_to_die_length", i64::from(pad.pad_to_die_length));
    form.fill("pad_to_die_delay", &pad.pad_to_die_delay.to_string());
    form.choose("copper_through", match (copper.any(), pad.padstack.unconnected_layer_mode) {
        (false, _) => "none",
        (true, UnconnectedLayerMode::RemoveExceptStartAndEnd) => "front_back_connected",
        (true, UnconnectedLayerMode::RemoveAll) => "connected_only",
        _ => "all",
    });
    form.choose("copper_npth", match (copper.contains(F_CU), copper.contains(B_CU)) {
        (true, true) => "front_back",
        (true, false) => "front",
        (false, true) => "back",
        _ => "none",
    });
    form.choose("copper_smd", if copper.contains(B_CU) { "back" } else { "front" });
    for (name, layer, _) in TECHNICAL {
        form.toggle(name, layers.contains(layer));
        if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == name) {
            field.label = shown(layer);
        }
    }
    let overrides = [
        ("clearance", pad.padstack.copper_layer(F_CU).clearance),
        ("solder_mask_margin", pad.padstack.solder_mask_margin),
        ("solder_paste_margin", pad.padstack.solder_paste_margin),
        ("thermal_gap", pad.padstack.copper_layer(F_CU).thermal_gap),
        ("spoke_width", pad.padstack.copper_layer(F_CU).thermal_spoke_width),
    ];
    for (name, value) in overrides {
        match value {
            Some(nm) => form.fill_length(name, i64::from(nm)),
            None => {
                form.fill(name, "");
            }
        }
    }
    match pad.padstack.solder_paste_margin_ratio {
        Some(ratio) => form.fill_number("solder_paste_margin_ratio", ratio * 100.0),
        None => {
            form.fill("solder_paste_margin_ratio", "");
        }
    }
    form.choose("zone_connection", match pad.padstack.copper_layer(F_CU).zone_connection {
        Some(0) => "none",
        Some(1) => "thermal",
        Some(2) => "full",
        _ => "inherited",
    });
    form.choose("zone_custom_shape", if pad.padstack.custom_shape_in_zone_convexhull { "convex_hull" } else { "outline" });
    form.fill_angle("spoke_angle", pad.padstack.thermal_spoke_angle(F_CU).degrees());
    let teardrop = &pad.teardrop;
    form.toggle("teardrops", teardrop.enabled);
    form.choose("teardrop_prefer_zone_connection", yes_no(!teardrop.on_pads_in_zones));
    form.choose("teardrop_allow_two_tracks", yes_no(teardrop.allow_two_tracks));
    form.fill_number("teardrop_width_to_size_filter_percent", teardrop.filter_ratio * 100.0);
    form.fill_number("teardrop_length_percent", teardrop.best_length_ratio * 100.0);
    form.fill_length("teardrop_max_length", i64::from(teardrop.max_len));
    form.fill_number("teardrop_width_percent", teardrop.best_width_ratio * 100.0);
    form.fill_length("teardrop_max_width", i64::from(teardrop.max_width));
    form.choose("teardrop_curved_edges", yes_no(teardrop.curved_edges));
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    args.insert("selection".into(), json!(form.ids));
    let clearable = ["clearance", "solder_mask_margin", "solder_paste_margin", "solder_paste_margin_ratio", "thermal_gap", "spoke_width"];
    for control in CONTROLS.iter().map(|control| control.def.name) {
        let technical = TECHNICAL.iter().any(|(name, ..)| *name == control);
        if technical || control.starts_with("copper_") || matches!(control, "edit_layer" | "copper" | "editing" | "layer_values" | "primitives") || !shown(values, control) {
            continue;
        }
        if matches!(control, "number" | "net") {
            args.insert(control.to_owned(), values.get(control).filter(|value| !value.is_null()).cloned().unwrap_or_else(|| json!("")));
            continue;
        }
        let value = values.get(control).filter(|value| !value.is_null() && value.as_str() != Some(""));
        match (value, clearable.contains(&control)) {
            (Some(value), _) => {
                let converted = match (control, value.as_str()) {
                    ("teardrop_prefer_zone_connection" | "teardrop_allow_two_tracks" | "teardrop_curved_edges", Some(answer)) => json!(answer == "yes"),
                    _ => value.clone(),
                };
                args.insert(control.to_owned(), converted);
            }
            (None, true) => {
                args.insert(control.to_owned(), Value::Null);
            }
            (None, false) => {}
        }
    }
    if shown(values, "primitives") {
        args.insert("primitives".into(), Value::Array(pad_primitives::parse(text(values, "primitives"), form.units).expect("check refused primitives text that does not parse")));
    }
    if text(values, "padstack_mode") != "normal" {
        let editing = text(values, "editing");
        let store: Map<String, Value> = serde_json::from_str(text(values, "layer_values")).unwrap_or_default();
        let mut layers = Map::new();
        for (layer, shape) in store.iter().filter(|(layer, _)| layer.as_str() != editing) {
            let mut merged = values.clone();
            merged.extend(shape.as_object().into_iter().flatten().map(|(name, value)| (name.clone(), value.clone())));
            let mut kept: Map<String, Value> = SHAPE_FIELDS.iter().filter(|name| **name != "primitives" && shown(&merged, name)).filter_map(|name| merged.get(*name).filter(|value| !value.is_null() && value.as_str() != Some("")).map(|value| ((*name).to_owned(), value.clone()))).collect();
            if shown(&merged, "primitives") {
                kept.insert("primitives".into(), Value::Array(pad_primitives::parse(text(&merged, "primitives"), form.units).expect("check refused primitives text that does not parse")));
            }
            layers.insert(layer.clone(), Value::Object(kept));
        }
        args.insert("edit_layer".into(), json!(editing));
        args.insert("layers".into(), Value::Object(layers));
    }
    let variant = match text(values, "type") {
        "through_hole" => Some("copper_through"),
        "npth" => Some("copper_npth"),
        "smd" | "connector" => Some("copper_smd"),
        _ => None,
    };
    if let Some(copper) = variant.and_then(|name| values.get(name)).filter(|value| value.as_str().is_some_and(|text| !text.is_empty())) {
        args.insert("copper_layers".into(), copper.clone());
    } else if variant.is_none() {
        args.insert("copper_layers".into(), json!("none"));
    }
    let layers: Vec<String> = TECHNICAL.iter().filter(|(name, ..)| on(values, name)).map(|(_, layer, _)| layer_name(layer.0)).collect();
    args.insert("technical_layers".into(), json!(layers));
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typo_in_another_layers_primitives_refuses_ok() {
        let mut values = Values::new();
        values.insert("type".into(), json!("through_hole"));
        values.insert("shape".into(), json!("custom_circle"));
        values.insert("primitives".into(), json!("circle 0 0 0.5 0 0.25 filled"));
        values.insert("padstack_mode".into(), json!("custom"));
        values.insert("editing".into(), json!("B.Cu"));
        let store = json!({
            "F.Cu": { "primitives": "segmnt 0 0 1 1 0.5", "shape": "custom_circle" },
            "B.Cu": { "primitives": "circle 0 0 0.5 0 0.25 filled", "shape": "custom_circle" },
        });
        values.insert("layer_values".into(), json!(store.to_string()));
        assert_eq!(check(&values), Some(("primitives", "layer F.Cu: segmnt is not segment, rect, circle, arc or poly".to_owned())));
    }
}
