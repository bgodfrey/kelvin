// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_copper_zones.cpp, pcbnew/dialogs/dialog_non_copper_zones_properties.cpp and pcbnew/dialogs/panel_zone_properties.cpp (the Copper Zone Properties and Non Copper Zone Properties of the board editor).

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::pcb::layer::{Lset, PcbLayerId};
use kelvin_engine::pcb::zone::{CornerSmoothing, HatchStyle, IslandRemovalMode, TeardropType, ThievingPattern, Zone, ZoneFillMode};
use serde_json::{Value, json};

use super::LENGTH;
use crate::dialogs::{Control, Dialog, Picker, Values, layers_word, source_value, subject_line, text};
use crate::shell::State;
use crate::shell::palette::form::{Creating, Form};
use crate::shell::feedback::Kind;

const COPPER: usize = 32;
const TECHNICAL: &str = "Layer";

const fn length(name: &'static str, label: &'static str, section: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Integer, LENGTH), label, section)
}

const fn choice(name: &'static str, values: &'static [&'static str], labels: &'static [&'static str], label: &'static str, section: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Text, "").values(values), label, section).choices(labels)
}

const LAYER_NAMES: [&str; COPPER] = [
    "layer_0", "layer_1", "layer_2", "layer_3", "layer_4", "layer_5", "layer_6", "layer_7", "layer_8", "layer_9", "layer_10", "layer_11", "layer_12", "layer_13", "layer_14", "layer_15", "layer_16", "layer_17", "layer_18", "layer_19",
    "layer_20", "layer_21", "layer_22", "layer_23", "layer_24", "layer_25", "layer_26", "layer_27", "layer_28", "layer_29", "layer_30", "layer_31",
];

const fn layer_row(at: usize) -> Control {
    Control::new(ArgDef::new(LAYER_NAMES[at], ArgKind::Bool, "").default("false"), "", "Layers").source(at)
}

const SHARED: usize = OUTLINE + FILL;
const HEAD: usize = 2;
const COPPER_ONLY: usize = 7;
const LOCKED: Control = Control::new(ArgDef::new("locked", ArgKind::Bool, "").default("false"), "Locked", "Zone");

const SMOOTHING: Control = choice("corner_smoothing", &["none", "chamfer", "fillet"], &["None", "Chamfer", "Fillet"], "Corner smoothing", "Outline");

const OUTLINE: usize = 4;
const FILL: usize = 13;

const OUTLINE_CONTROLS: [Control; OUTLINE] = [
    choice("outline_style", &["none", "edge", "full"], &["None", "Hatched edge", "Fully hatched"], "Outline display", "Outline"),
    length("outline_hatch_pitch", "Outline hatch pitch", "Outline"),
    SMOOTHING,
    length("corner_radius", "Chamfer distance or fillet radius", "Outline"),
];

const FILL_CONTROLS: [Control; FILL] = [
    length("min_width", "Minimum width", "Fill"),
    choice("fill_mode", &["solid", "hatched", "thieving"], &["Solid fill", "Hatch pattern", "Copper thieving"], "Fill type", "Fill"),
    choice("thieving_pattern", &["dots", "squares", "hatch"], &["Dots", "Squares", "Hatch"], "Thieving pattern", "Fill"),
    length("thieving_size", "Element size", "Fill"),
    length("thieving_gap", "Gap", "Fill"),
    length("thieving_line_width", "Line width", "Fill"),
    Control::new(ArgDef::new("thieving_stagger", ArgKind::Bool, "").default("false"), "Stagger rows", "Fill"),
    Control::new(ArgDef::new("thieving_orientation", ArgKind::Number, "An angle in degrees."), "Pattern orientation", "Fill"),
    Control::new(ArgDef::new("hatch_orientation", ArgKind::Number, "An angle in degrees."), "Hatch orientation", "Fill"),
    length("hatch_width", "Hatch width", "Fill"),
    length("hatch_gap", "Hatch gap", "Fill"),
    Control::new(ArgDef::new("smoothing_level", ArgKind::Integer, "From 0 to 3."), "Hatch smoothing effort", "Fill"),
    Control::new(ArgDef::new("smoothing_value", ArgKind::Number, "From 0 to 1."), "Hatch smoothing amount", "Fill"),
];

const NAME_AND_NET: [Control; HEAD] = [
    Control::new(ArgDef::new("name", ArgKind::Text, ""), "Zone name", "Zone"),
    Control::new(ArgDef::new("net", ArgKind::Text, ""), "Net", "Zone").help("Type to narrow the list. No net makes an isolated copper island.").picker(Picker::Net("No net")),
];

const COPPER_CONTROLS: [Control; COPPER_ONLY] = [
    length("clearance", "Clearance", "Electrical"),
    choice("pad_connection", &["full", "thermal", "tht_thermal", "none"], &["Solid", "Thermal reliefs", "Thermal reliefs for through-hole pads", "None"], "Pad connections", "Electrical"),
    length("thermal_gap", "Thermal relief gap", "Electrical"),
    length("spoke_width", "Thermal relief spoke width", "Electrical"),
    choice("island_removal", &["always", "never", "area"], &["Always", "Never", "Below area limit"], "Remove islands", "Electrical"),
    Control::new(ArgDef::new("min_island_area", ArgKind::Number, "Square millimetres."), "Minimum island area", "Electrical"),
    Control::new(ArgDef::new("hatch_offsets", ArgKind::Text, "Layer, x and y in the Units setting, one entry per layer, separated by semicolons."), "Hatch offsets", "Fill")
        .help("Enter the layer name, X and Y in the unit shown. For example, F.Cu 0.5 0.25; B.Cu 0 1. Other layers have no offset."),
];

const COPPER_COUNT: usize = HEAD + 1 + COPPER + 1 + COPPER_ONLY + SHARED;
const NON_COPPER_COUNT: usize = 2 + SHARED;
const CONVERSION: usize = 3;
const CONVERT_COPPER_COUNT: usize = CONVERSION + COPPER_COUNT;
const CONVERT_NON_COPPER_COUNT: usize = CONVERSION + NON_COPPER_COUNT;

const CONVERSION_CONTROLS: [Control; CONVERSION] = [
    choice("strategy", &["centerline", "bounding_hull"], &["Use centerlines", "Create bounding hull"], "Conversion", "Conversion settings"),
    length("gap", "Gap", "Conversion settings"),
    Control::new(ArgDef::new("delete_originals", ArgKind::Bool, "").default("true"), "Delete source objects after conversion", "Conversion settings"),
];

const fn copy<const N: usize>(into: &mut [Control], mut next: usize, from: [Control; N]) -> usize {
    let mut at = 0;
    while at < N {
        into[next] = from[at];
        next += 1;
        at += 1;
    }
    next
}

const fn copper_controls() -> [Control; COPPER_COUNT] {
    let mut controls = [const { Control::new(ArgDef::new("copper_layers", ArgKind::Integer, ""), "", "") }; COPPER_COUNT];
    controls[0] = NAME_AND_NET[0];
    controls[1] = NAME_AND_NET[1];
    controls[2] = LOCKED;
    let mut at = 0;
    while at < COPPER {
        controls[HEAD + 1 + at] = layer_row(at);
        at += 1;
    }
    let next = HEAD + 1 + COPPER + 1;
    let next = copy(&mut controls, next, FILL_CONTROLS);
    let next = copy(&mut controls, next, COPPER_CONTROLS);
    copy(&mut controls, next, OUTLINE_CONTROLS);
    controls
}

const fn non_copper_controls() -> [Control; NON_COPPER_COUNT] {
    let mut controls = [Control::new(ArgDef::new("layer", ArgKind::Text, ""), TECHNICAL, "Zone").picker(Picker::NonCopper("No layer")); NON_COPPER_COUNT];
    controls[1] = LOCKED;
    let next = copy(&mut controls, 2, FILL_CONTROLS);
    copy(&mut controls, next, OUTLINE_CONTROLS);
    controls
}

const fn convert_copper_controls() -> [Control; CONVERT_COPPER_COUNT] {
    let mut controls = [const { Control::new(ArgDef::new("copper_layers", ArgKind::Integer, ""), "", "") }; CONVERT_COPPER_COUNT];
    let next = copy(&mut controls, 0, CONVERSION_CONTROLS);
    copy(&mut controls, next, copper_controls());
    controls
}

const fn convert_non_copper_controls() -> [Control; CONVERT_NON_COPPER_COUNT] {
    let mut controls = [const { Control::new(ArgDef::new("layer", ArgKind::Text, ""), "", "") }; CONVERT_NON_COPPER_COUNT];
    let next = copy(&mut controls, 0, CONVERSION_CONTROLS);
    copy(&mut controls, next, non_copper_controls());
    controls
}

static COPPER_FORM: [Control; COPPER_COUNT] = copper_controls();
static NON_COPPER_FORM: [Control; NON_COPPER_COUNT] = non_copper_controls();
static CONVERT_COPPER_FORM: [Control; CONVERT_COPPER_COUNT] = convert_copper_controls();
static CONVERT_NON_COPPER_FORM: [Control; CONVERT_NON_COPPER_COUNT] = convert_non_copper_controls();

pub static COPPER_ZONE_PROPERTIES: Dialog = Dialog {
    title: "Copper Zone Properties",
    command: "board.edit_zone",
    controls: &COPPER_FORM,
    args,
    shown,
    apply: "Save zone changes",
    selection: true,
    load,
    beside: true,
    ..Dialog::PLAIN
};

pub static LEGACY_TEARDROP_PROPERTIES: Dialog = Dialog {
    title: "Legacy Teardrop Properties",
    command: "board.edit_zone",
    controls: &COPPER_FORM,
    args,
    shown,
    apply: "Save teardrop changes",
    selection: true,
    load,
    beside: true,
    ..Dialog::PLAIN
};

pub static CONVERT_TO_COPPER_ZONE: Dialog = Dialog {
    title: "Convert to Copper Zone",
    command: "board_item.convert_to_zone",
    controls: &CONVERT_COPPER_FORM,
    args: convert_args,
    shown,
    apply: "Convert zone",
    load,
    ..Dialog::PLAIN
};

pub static CONVERT_TO_NON_COPPER_ZONE: Dialog = Dialog {
    title: "Convert to Non Copper Zone",
    command: "board_item.convert_to_zone",
    controls: &CONVERT_NON_COPPER_FORM,
    args: convert_args,
    shown,
    apply: "Convert zone",
    load,
    ..Dialog::PLAIN
};

pub static NON_COPPER_ZONE_PROPERTIES: Dialog = Dialog {
    title: "Non Copper Zone Properties",
    command: "board.edit_zone",
    controls: &NON_COPPER_FORM,
    args,
    shown,
    apply: "Save zone changes",
    selection: true,
    load,
    beside: true,
    ..Dialog::PLAIN
};

fn shown(values: &Values, name: &str) -> bool {
    if let Some(at) = LAYER_NAMES.iter().position(|row| *row == name) {
        let count = values.get("copper_layers").and_then(Value::as_u64).unwrap_or(2) as usize;
        return at == COPPER - 1 || at + 1 < count;
    }
    match name {
        "copper_layers" => false,
        "corner_radius" => text(values, "corner_smoothing") != "none",
        "hatch_orientation" | "hatch_width" | "hatch_gap" | "smoothing_level" | "smoothing_value" | "hatch_offsets" => text(values, "fill_mode") == "hatched",
        "net" => text(values, "fill_mode") != "thieving",
        "thieving_pattern" | "thieving_gap" | "thieving_stagger" | "thieving_orientation" => text(values, "fill_mode") == "thieving",
        "thieving_size" | "thieving_line_width" => {
            let hatched = values.get("thieving_pattern").and_then(Value::as_str) == Some("hatch");
            text(values, "fill_mode") == "thieving" && hatched == (name == "thieving_line_width")
        }
        "island_removal" => !text(values, "net").is_empty(),
        "min_island_area" => !text(values, "net").is_empty() && text(values, "island_removal") == "area",
        "gap" => text(values, "strategy") == "bounding_hull",
        "outline_hatch_pitch" => text(values, "outline_style") != "none",
        _ => true,
    }
}

fn selected_zone<'a>(s: &'a State, ids: &[String]) -> Option<&'a Zone> {
    let board = s.engine.as_ref()?.design().board.as_ref().map(|(_, board)| &**board)?;
    board.zones.iter().map(|zone| &**zone).find(|zone| ids.iter().any(|id| *id == zone.uuid.to_string()))
}

pub(super) fn subject(s: &State, form: &Form) -> Option<Zone> {
    let Some(creating) = &form.creating else { return selected_zone(s, &form.ids).cloned() };
    let mut zone = s.engine.as_ref()?.zone_template(creating.layer, creating.command == "board.add_rule_area")?;
    zone.net = creating.net;
    Some(zone)
}

fn load(s: &State, form: &mut Form) {
    let Some(zone) = subject(s, form) else { return };
    let zone = &zone;
    let net = s.doc.nets.iter().find(|net| net.code == zone.net).map_or("", |net| net.name.as_str());
    form.subject = subject_line([&zone.name, &crate::shell::net_name::display_net(net), &layers_word(s, |layer| zone.layers.contains(PcbLayerId(layer)))]);
    let copper: Vec<_> = s.shown_layers().iter().filter(|layer| kelvin_engine::settings::layer_id::is_copper_layer(i32::from(layer.id.0))).collect();
    if form.fields.iter().any(|field| field.def.name == "copper_layers") {
        form.fill("copper_layers", &copper.len().to_string());
        for (at, layer) in copper.iter().enumerate() {
            let slot = if at + 1 == copper.len() { COPPER - 1 } else { at };
            form.toggle(LAYER_NAMES[slot], zone.layers.contains(PcbLayerId(i32::from(layer.id.0))));
        }
        form.fill("name", &zone.name);
        let net = s.doc.nets.iter().find(|net| net.code == zone.net).filter(|net| !net.name.is_empty());
        form.fill("net", net.map_or("", |net| net.name.as_str()));
        form.fill_length("clearance", i64::from(zone.clearance));
        form.choose("pad_connection", ["none", "thermal", "full", "tht_thermal"][usize::try_from(zone.pad_connection as i32).map_or(1, |at| at.min(3))]);
        form.fill_length("thermal_gap", i64::from(zone.thermal_gap));
        form.fill_length("spoke_width", i64::from(zone.thermal_spoke_width));
        form.choose("island_removal", match zone.island_removal_mode {
            IslandRemovalMode::Always => "always",
            IslandRemovalMode::Never => "never",
            IslandRemovalMode::Area => "area",
        });
        use kelvin_engine::libeval::units::{EdaDataType, PCB_IU_SCALE};
        let area = kelvin_engine::properties::units::string_from_value(&PCB_IU_SCALE, form.units.eda(), zone.min_island_area as f64, false, EdaDataType::Area);
        form.fill("min_island_area", &area);
        form.fill("hatch_offsets", &offsets_text(s, zone));
    } else if let Some(layer) = s.shown_layers().iter().find(|layer| zone.layers.contains(PcbLayerId(i32::from(layer.id.0)))) {
        form.fill("layer", &layer.name);
    }
    form.choose("outline_style", match zone.hatch_style {
        HatchStyle::NoHatch => "none",
        HatchStyle::DiagonalEdge => "edge",
        HatchStyle::DiagonalFull => "full",
    });
    form.fill_length("outline_hatch_pitch", i64::from(zone.hatch_pitch));
    form.choose("corner_smoothing", match zone.corner_smoothing {
        CornerSmoothing::None => "none",
        CornerSmoothing::Chamfer => "chamfer",
        CornerSmoothing::Fillet => "fillet",
    });
    form.fill_length("corner_radius", i64::from(zone.corner_radius));
    form.fill_length("min_width", i64::from(zone.min_thickness));
    let kicad11 = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).is_some_and(|(_, board)| board.kicad11.is_some());
    if !kicad11 || !zone.first_layer().is_copper() {
        let field = form.fields.iter_mut().find(|field| field.def.name == "fill_mode").expect("every zone form has a fill type");
        field.set_choices(&["solid", "hatched"].map(str::to_owned), None);
    }
    form.choose("fill_mode", match zone.fill_mode {
        ZoneFillMode::Polygons => "solid",
        ZoneFillMode::HatchPattern => "hatched",
        ZoneFillMode::CopperThieving => "thieving",
    });
    form.choose("thieving_pattern", match zone.thieving.pattern {
        ThievingPattern::Dots => "dots",
        ThievingPattern::Squares => "squares",
        ThievingPattern::Hatch => "hatch",
    });
    form.fill_length("thieving_size", i64::from(zone.thieving.element_size));
    form.fill_length("thieving_gap", i64::from(zone.thieving.gap));
    form.fill_length("thieving_line_width", i64::from(zone.thieving.line_width));
    form.toggle("thieving_stagger", zone.thieving.stagger);
    form.fill_angle("thieving_orientation", zone.thieving.orientation);
    form.fill_angle("hatch_orientation", zone.hatch_orientation);
    form.fill_length("hatch_width", i64::from(zone.hatch_thickness));
    form.fill_length("hatch_gap", i64::from(zone.hatch_gap));
    form.fill("smoothing_level", &zone.hatch_smoothing_level.to_string());
    form.fill_number("smoothing_value", zone.hatch_smoothing_value);
    form.toggle("locked", zone.locked);
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    args.insert("selection".into(), json!(form.ids));
    let copper = values.contains_key("copper_layers");
    let layers: Vec<String> = if copper {
        LAYER_NAMES
            .iter()
            .filter(|row| shown(values, row) && values.get(**row) == Some(&Value::Bool(true)))
            .filter_map(|row| source_value(form, row).map(str::to_owned))
            .collect()
    } else {
        Some(text(values, "layer")).filter(|name| !name.is_empty()).map(str::to_owned).into_iter().collect()
    };
    args.insert("layers".into(), json!(layers));
    for field in &form.fields {
        let name = field.def.name;
        if LAYER_NAMES.contains(&name) || matches!(name, "copper_layers" | "layer" | "hatch_offsets") || !shown(values, name) {
            continue;
        }
        if let Some(value) = values.get(name).filter(|value| !value.is_null() && value.as_str() != Some("")) {
            if name == "min_island_area" && let Some(area) = value.as_f64() {
                let mm = form.units.to_nm(1.0) as f64 / 1e6;
                args.insert(name.to_owned(), json!(area * mm * mm));
            } else {
                args.insert(name.to_owned(), value.clone());
            }
        }
    }
    if copper && shown(values, "hatch_offsets") {
        args.insert("hatch_offsets".into(), parse_offsets(text(values, "hatch_offsets"), form.units));
    }
    if copper && !args.contains_key("net") {
        args.insert("net".into(), json!(""));
        args.insert("island_removal".into(), json!("never"));
    }
    args
}

fn convert_args(values: &Values, form: &Form) -> Values {
    let mut zone = args(values, form);
    zone.remove("selection");
    let mut out = Values::new();
    for name in ["strategy", "gap", "delete_originals"] {
        if let Some(value) = zone.remove(name) {
            out.insert(name.into(), value);
        }
    }
    if let Some(layer) = zone.get("layers").and_then(|layers| layers.get(0)).cloned() {
        out.insert("layer".into(), layer);
    }
    out.insert("settings".into(), Value::Object(zone));
    out
}

fn offsets_text(s: &State, zone: &Zone) -> String {
    let units = s.doc.cursor.units;
    let shown = |nm: i32| crate::shell::model::field_length(i64::from(nm), units);
    zone.layer_properties
        .iter()
        .filter_map(|(layer, at)| Some((s.shown_layers().iter().find(|row| i32::from(row.id.0) == layer.0)?, (*at)?)))
        .map(|(row, at)| format!("{} {} {}", row.name, shown(at.x), shown(at.y)))
        .collect::<Vec<_>>()
        .join("; ")
}

fn parse_offsets(text: &str, units: crate::shell::model::Units) -> Value {
    let mut rows = serde_json::Map::new();
    for entry in text.split(';').map(str::trim).filter(|entry| !entry.is_empty()) {
        let parts: Vec<&str> = entry.rsplitn(3, ' ').collect();
        let [y, x, layer] = parts[..] else { return json!(text) };
        let (Ok(x), Ok(y)) = (x.trim().parse::<f64>(), y.trim().parse::<f64>()) else { return json!(text) };
        rows.insert(layer.trim().to_owned(), json!([units.to_nm(x), units.to_nm(y)]));
    }
    Value::Object(rows)
}

pub fn open_zone_properties(s: &mut State) {
    let ids: Vec<String> = s.shown_selection().iter().map(ToString::to_string).collect();
    let Some(zone) = selected_zone(s, &ids) else {
        s.say(Kind::Refusal { near: None }, "Zone Properties", "Select a zone first.");
        return;
    };
    crate::dialogs::open(s, properties_of(zone));
}

pub fn properties_of(zone: &Zone) -> &'static Dialog {
    if zone.teardrop_type != TeardropType::None {
        &LEGACY_TEARDROP_PROPERTIES
    } else if zone.layers.and(Lset::all_cu()).any() {
        &COPPER_ZONE_PROPERTIES
    } else {
        &NON_COPPER_ZONE_PROPERTIES
    }
}

pub fn open_convert_to_zone(s: &mut State) {
    let ids: Vec<String> = s.shown_selection().iter().map(ToString::to_string).collect();
    if ids.is_empty() {
        s.say(Kind::Refusal { near: None }, "Create Zone from Selection", "Select the items first.");
        return;
    }
    let Some(row) = s.shown_layer(s.active_layer()) else { return };
    let layer = PcbLayerId(i32::from(row.id.0));
    let dialog = if kelvin_engine::settings::layer_id::is_copper_layer(layer.0) { &CONVERT_TO_COPPER_ZONE } else { &CONVERT_TO_NON_COPPER_ZONE };
    let creating = Creating { command: "board_item.convert_to_zone", base: json!({ "ids": ids }), layer, net: 0, flat: true };
    crate::dialogs::open_new(s, dialog, creating);
}
