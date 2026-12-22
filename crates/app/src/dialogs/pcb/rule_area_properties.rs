// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_rule_area_properties.cpp (the Rule Area Properties of the board editor: layers, keepouts, placement, outline and name).

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::pcb::zone::{HatchStyle, PlacementSource, Zone};
use serde_json::{Value, json};

use super::LENGTH;
use crate::dialogs::{Control, Dialog, Picker, Values, no_check, no_close, title_key, unchanged, text, layers_word, subject_line};
use crate::shell::State;
use crate::shell::palette::form::Form;

const ROWS: usize = 60;
const LAYER_NAMES: [&str; ROWS] = ["area_layer_0", "area_layer_1", "area_layer_2", "area_layer_3", "area_layer_4", "area_layer_5", "area_layer_6", "area_layer_7", "area_layer_8", "area_layer_9", "area_layer_10", "area_layer_11", "area_layer_12", "area_layer_13", "area_layer_14", "area_layer_15", "area_layer_16", "area_layer_17", "area_layer_18", "area_layer_19", "area_layer_20", "area_layer_21", "area_layer_22", "area_layer_23", "area_layer_24", "area_layer_25", "area_layer_26", "area_layer_27", "area_layer_28", "area_layer_29", "area_layer_30", "area_layer_31", "area_layer_32", "area_layer_33", "area_layer_34", "area_layer_35", "area_layer_36", "area_layer_37", "area_layer_38", "area_layer_39", "area_layer_40", "area_layer_41", "area_layer_42", "area_layer_43", "area_layer_44", "area_layer_45", "area_layer_46", "area_layer_47", "area_layer_48", "area_layer_49", "area_layer_50", "area_layer_51", "area_layer_52", "area_layer_53", "area_layer_54", "area_layer_55", "area_layer_56", "area_layer_57", "area_layer_58", "area_layer_59"];

const KEEPOUT: &str = "Keepout";
const PLACEMENT: &str = "Placement";

const fn toggle(name: &'static str, label: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Bool, "").default("false"), label, KEEPOUT)
}

const FIXED: usize = 14;
const COUNT: usize = FIXED + ROWS;

const fn controls() -> [Control; COUNT] {
    let mut controls = [const { Control::new(ArgDef::new("layer_count", ArgKind::Integer, ""), "", "") }; COUNT];
    controls[0] = Control::new(ArgDef::new("name", ArgKind::Text, ""), "Name", "Rule Area");
    controls[1] = Control::new(ArgDef::new("locked", ArgKind::Bool, "").default("false"), "Locked", "Rule Area");
    controls[2] = toggle("keepout_tracks", "Keep out tracks");
    controls[3] = toggle("keepout_vias", "Keep out vias");
    controls[4] = toggle("keepout_pads", "Keep out pads");
    controls[5] = toggle("keepout_footprints", "Keep out footprints");
    controls[6] = toggle("keepout_zone_fills", "Keep out copper pour");
    controls[7] = Control::new(ArgDef::new("placement", ArgKind::Text, "").values(&["none", "sheet", "component_class", "group"]), "Placement area", PLACEMENT)
        .choices(&["Disabled", "Schematic sheet", "Component class", "Group"]);
    controls[8] = Control::new(ArgDef::new("sheet", ArgKind::Text, ""), "Sheet name", PLACEMENT).picker(Picker::Sheets("None"));
    controls[9] = Control::new(ArgDef::new("component_class", ArgKind::Text, ""), "Component class", PLACEMENT).picker(Picker::ComponentClasses("None"));
    controls[10] = Control::new(ArgDef::new("group", ArgKind::Text, ""), "Group name", PLACEMENT).picker(Picker::Groups("None"));
    controls[11] = Control::new(ArgDef::new("outline_style", ArgKind::Text, "").values(&["none", "edge", "full"]), "Outline display", "Outline").choices(&["None", "Hatched edge", "Fully hatched"]);
    controls[12] = Control::new(ArgDef::new("outline_hatch_pitch", ArgKind::Integer, LENGTH), "Outline hatch pitch", "Outline");
    controls[13] = Control::new(ArgDef::new("layer_count", ArgKind::Integer, ""), "", "Layers");
    let mut at = 0;
    while at < ROWS {
        controls[FIXED + at] = Control::new(ArgDef::new(LAYER_NAMES[at], ArgKind::Bool, "").default("false"), "", "Layers").row(at);
        at += 1;
    }
    controls
}

static CONTROLS: [Control; COUNT] = controls();

pub static RULE_AREA_PROPERTIES: Dialog = Dialog {
    report: "",
    idle: "",
    title: "Rule Area Properties",
    command: "board.edit_zone",
    controls: &CONTROLS,
    args,
    renamed: &[],
    shown,
    changed: unchanged,
    key: title_key,
    check: no_check,
    apply: "Save rule area changes",
    buttons: &[],
    default: None,
    modeless: false,
    selection: true,
    load,
    closed: no_close,
};

fn shown(values: &Values, name: &str) -> bool {
    if let Some(at) = LAYER_NAMES.iter().position(|row| *row == name) {
        return at < values.get("layer_count").and_then(Value::as_u64).unwrap_or(0) as usize;
    }
    match name {
        "layer_count" => false,
        "sheet" => text(values, "placement") == "sheet",
        "component_class" => text(values, "placement") == "component_class",
        "group" => text(values, "placement") == "group",
        "outline_hatch_pitch" => text(values, "outline_style") != "none",
        _ => true,
    }
}

fn selected_area<'a>(s: &'a State, ids: &[String]) -> Option<&'a Zone> {
    let board = s.engine.as_ref()?.design().board.as_ref().map(|(_, board)| &**board)?;
    board.zones.iter().map(|zone| &**zone).find(|zone| zone.is_rule_area && ids.iter().any(|id| *id == zone.uuid.to_string()))
}

fn load(s: &State, form: &mut Form) {
    let found = if form.creating.is_some() { super::zone_properties::subject(s, form) } else { selected_area(s, &form.ids).cloned() };
    let Some(zone) = found else { return };
    let zone = &zone;
    form.fill("layer_count", &s.doc.layers.len().min(ROWS).to_string());
    for (at, layer) in s.doc.layers.iter().take(ROWS).enumerate() {
        form.toggle(LAYER_NAMES[at], zone.layers.contains(kelvin_engine::pcb::layer::PcbLayerId(i32::from(layer.id.0))));
    }
    form.subject = subject_line([&zone.name, &layers_word(s, |layer| zone.layers.contains(kelvin_engine::pcb::layer::PcbLayerId(layer)))]);
    form.fill("name", &zone.name);
    form.toggle("locked", zone.locked);
    form.toggle("keepout_tracks", zone.do_not_allow_tracks);
    form.toggle("keepout_vias", zone.do_not_allow_vias);
    form.toggle("keepout_pads", zone.do_not_allow_pads);
    form.toggle("keepout_footprints", zone.do_not_allow_footprints);
    form.toggle("keepout_zone_fills", zone.do_not_allow_zone_fills);
    let (placement, field) = match zone.placement_source_type {
        PlacementSource::Sheetname => ("sheet", "sheet"),
        PlacementSource::ComponentClass => ("component_class", "component_class"),
        PlacementSource::GroupPlacement => ("group", "group"),
    };
    form.choose("placement", if zone.placement_enabled { placement } else { "none" });
    for name in ["sheet", "component_class", "group"] {
        form.fill(name, "");
    }
    form.fill(field, &zone.placement_source);
    form.choose("outline_style", match zone.hatch_style {
        HatchStyle::NoHatch => "none",
        HatchStyle::DiagonalEdge => "edge",
        HatchStyle::DiagonalFull => "full",
    });
    form.fill_length("outline_hatch_pitch", i64::from(zone.hatch_pitch));
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    args.insert("selection".into(), json!(form.ids));
    let layers: Vec<String> = LAYER_NAMES
        .iter()
        .filter(|row| shown(values, row) && values.get(**row) == Some(&Value::Bool(true)))
        .filter_map(|row| form.fields.iter().find(|field| field.def.name == *row).and_then(|field| field.source.as_ref()).map(|source| source.value.clone()))
        .collect();
    args.insert("layers".into(), json!(layers));
    for name in ["name", "locked", "keepout_tracks", "keepout_vias", "keepout_pads", "keepout_footprints", "keepout_zone_fills", "placement", "outline_style", "outline_hatch_pitch"] {
        if shown(values, name) {
            if let Some(value) = values.get(name).filter(|value| !value.is_null()) {
                args.insert(name.to_owned(), value.clone());
            }
        }
    }
    let source = match text(values, "placement") {
        "sheet" => text(values, "sheet"),
        "component_class" => text(values, "component_class"),
        "group" => text(values, "group"),
        _ => "",
    };
    args.insert("placement_source".into(), json!(source));
    args
}
