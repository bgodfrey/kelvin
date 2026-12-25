// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_footprint_properties_fp_editor.cpp (the footprint editor's Footprint Properties: name, metadata, fabrication attributes, custom and private layers, overrides, zone connection, net ties and jumpers).

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::pcb::footprint::{FP_BOARD_ONLY, FP_DNP, FP_EXCLUDE_FROM_BOM, FP_EXCLUDE_FROM_POS_FILES, FP_SMD, FP_THROUGH_HOLE, Footprint, StackupMode};
use kelvin_engine::pcb::layer::{CMTS_USER, DWGS_USER, ECO1_USER, ECO2_USER, Lset};
use serde_json::{Value, json};

use super::LENGTH;
use crate::dialogs::{Button, Control, Dialog, Values, given, on};
use crate::shell::State;
use crate::shell::LayerId;
use crate::shell::palette::form::{Form, Pick};

const GROUPS: &str = "Groups of pad numbers, a group in each part between semicolons: 1, 2; 3, 4.";
const COPPER_COUNTS: [&str; 16] = ["2", "4", "6", "8", "10", "12", "14", "16", "18", "20", "22", "24", "26", "28", "30", "32"];
const OVERRIDE: &str = "Empty: the value of the netclass or the board.";

static CONTROLS: [Control; 23] = [
    Control::new(ArgDef::new("name", ArgKind::Text, ""), "Footprint name", "Metadata").help("A save writes the footprint under this name."),
    Control::new(ArgDef::new("overwrite", ArgKind::Bool, "").default("false"), "Replace a footprint of that name", "Metadata").help("Needed when the library holds the name."),
    Control::new(ArgDef::new("description", ArgKind::Text, ""), "Description", "Metadata"),
    Control::new(ArgDef::new("keywords", ArgKind::Text, ""), "Keywords", "Metadata"),
    Control::new(ArgDef::new("type", ArgKind::Text, "").values(&["through_hole", "smd", "unspecified"]).default("\"unspecified\""), "Component type", "Fabrication Attributes").choices(&["Through hole", "SMD", "Unspecified"]),
    Control::new(ArgDef::new("board_only", ArgKind::Bool, "").default("false"), "Not in schematic", "Fabrication Attributes"),
    Control::new(ArgDef::new("exclude_from_position_files", ArgKind::Bool, "").default("false"), "Exclude from position files", "Fabrication Attributes"),
    Control::new(ArgDef::new("exclude_from_bom", ArgKind::Bool, "").default("false"), "Exclude from bill of materials", "Fabrication Attributes"),
    Control::new(ArgDef::new("dnp", ArgKind::Bool, "").default("false"), "Do not populate", "Fabrication Attributes"),
    Control::new(ArgDef::new("custom_stackup", ArgKind::Bool, "").default("false"), "Use custom stackup", "Custom Layers"),
    Control::new(ArgDef::new("copper_layers", ArgKind::Text, "").values(&COPPER_COUNTS).default("\"2\""), "Copper layers", "Custom Layers").choices(&COPPER_COUNTS),
    Control::new(ArgDef::new("user_layers", ArgKind::Text, ""), "User layers", "Custom Layers"),
    Control::new(ArgDef::new("private_layers", ArgKind::Text, ""), "Private layers", "Private Layers"),
    Control::new(ArgDef::new("clearance", ArgKind::Integer, LENGTH), "Pad clearance", "Clearances").help(OVERRIDE),
    Control::new(ArgDef::new("solder_mask_margin", ArgKind::Integer, LENGTH), "Solder mask expansion", "Clearances").help(OVERRIDE),
    Control::new(ArgDef::new("solder_paste_margin", ArgKind::Integer, LENGTH), "Solder paste clearance", "Clearances").help(OVERRIDE),
    Control::new(ArgDef::new("solder_paste_margin_ratio", ArgKind::Number, "A percentage."), "Solder paste relative clearance", "Clearances").help(OVERRIDE),
    Control::new(ArgDef::new("allow_solder_mask_bridges", ArgKind::Bool, "").default("false"), "Allow bridged solder mask apertures between pads", "Clearances"),
    Control::new(ArgDef::new("allow_missing_courtyard", ArgKind::Bool, "").default("false"), "Exempt from courtyard requirement", "Courtyards"),
    Control::new(ArgDef::new("zone_connection", ArgKind::Text, "").values(&["inherited", "none", "thermal", "full"]).default("\"inherited\""), "Pad connection to zones", "Connection to Copper Zones").choices(&["Inherited", "None", "Thermal reliefs", "Solid"]),
    Control::new(ArgDef::new("net_tie_pad_groups", ArgKind::Text, ""), "Pad groups allowed to short different nets", "Net Ties").help(GROUPS),
    Control::new(ArgDef::new("duplicate_pad_numbers_are_jumpers", ArgKind::Bool, "").default("false"), "All pads with duplicate numbers are jumpers", "Jumpers"),
    Control::new(ArgDef::new("jumper_pad_groups", ArgKind::Text, ""), "Explicit jumper pad groups", "Jumpers").help(GROUPS),
];

static BUTTONS: [Button; 3] = [Button { label: "Fields", press: edit_fields }, Button { label: "3D Models", press: edit_3d_models }, Button { label: "Embedded Files", press: edit_embedded_files }];

fn edit_fields(s: &mut State) {
    s.open_fp_fields();
}

fn edit_3d_models(s: &mut State) {
    s.open_document_models();
}

fn edit_embedded_files(s: &mut State) {
    s.open_document_embedded_files();
}

pub static FOOTPRINT_PROPERTIES: Dialog = Dialog {
    title: "Footprint Properties",
    command: "footprint.set_properties",
    controls: &CONTROLS,
    args,
    shown: |values, name| !matches!(name, "copper_layers" | "user_layers") || on(values, "custom_stackup"),
    apply: "Save footprint changes",
    buttons: &BUTTONS,
    load,
    ..Dialog::PLAIN
};

fn groups_of(text: &Value) -> Value {
    let text = text.as_str().unwrap_or_default();
    json!(text.split(';').map(str::trim).filter(|group| !group.is_empty()).collect::<Vec<_>>())
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    args.insert("document".into(), json!(form.document));
    let text = |name: &str| values.get(name).cloned().unwrap_or_else(|| json!(""));
    let optional = |name: &str| values.get(name).cloned().unwrap_or(Value::Null);
    for name in ["description", "keywords"] {
        args.insert(name.into(), text(name));
    }
    args.extend(given(values, ["name", "overwrite"]));
    let ticked = |name: &str| values.get(name).cloned().unwrap_or_else(|| json!([]));
    args.insert("private_layers".into(), ticked("private_layers"));
    let custom = if on(values, "custom_stackup") {
        let copper = text("copper_layers").as_str().and_then(|count| count.parse::<i64>().ok()).unwrap_or(2);
        json!({ "copper_layers": copper, "user_layers": ticked("user_layers") })
    } else {
        Value::Null
    };
    args.insert("custom_layers".into(), custom);
    for name in ["clearance", "solder_mask_margin", "solder_paste_margin", "solder_paste_margin_ratio"] {
        args.insert(name.into(), optional(name));
    }
    args.extend(given(values, ["type", "zone_connection", "board_only", "exclude_from_position_files", "exclude_from_bom", "dnp", "allow_solder_mask_bridges", "allow_missing_courtyard", "duplicate_pad_numbers_are_jumpers"]));
    args.insert("net_tie_pad_groups".into(), groups_of(&text("net_tie_pad_groups")));
    args.insert("jumper_pad_groups".into(), groups_of(&text("jumper_pad_groups")));
    args
}

fn load(s: &State, form: &mut Form) {
    let Some(footprint) = s.footprint_editor.board.as_ref().and_then(|board| board.footprints.first()) else { return };
    form.document = s.footprint_editor.open.clone();
    form.subject = footprint.fpid.item.clone();
    fill(s, form, footprint);
}

fn layer_checks(s: &State, form: &mut Form, name: &str, allowed: Lset, chosen: Lset) {
    let layers = allowed.ui_order();
    let picks = layers.iter().map(|layer| Pick { value: layer.name(), label: layer.name(), color: Some(s.layer_color(LayerId(layer.0 as u8))) }).collect();
    form.set_ticks(name, picks, layers.iter().map(|layer| chosen.contains(*layer)).collect());
}

fn private_layer_choices() -> Lset {
    Lset::of(&[DWGS_USER, CMTS_USER, ECO1_USER, ECO2_USER]).or(Lset::user_defined_layers())
}

fn fill(s: &State, form: &mut Form, footprint: &Footprint) {
    form.fill("name", &footprint.fpid.item);
    form.fill("description", &footprint.lib_description);
    form.fill("keywords", &footprint.keywords);
    let kind = if footprint.attributes & FP_THROUGH_HOLE != 0 {
        "through_hole"
    } else if footprint.attributes & FP_SMD != 0 {
        "smd"
    } else {
        "unspecified"
    };
    form.choose("type", kind);
    for (name, flag) in [("board_only", FP_BOARD_ONLY), ("exclude_from_position_files", FP_EXCLUDE_FROM_POS_FILES), ("exclude_from_bom", FP_EXCLUDE_FROM_BOM), ("dnp", FP_DNP)] {
        form.toggle(name, footprint.attributes & flag != 0);
    }
    for (name, value) in [("clearance", footprint.clearance), ("solder_mask_margin", footprint.solder_mask_margin), ("solder_paste_margin", footprint.solder_paste_margin)] {
        if let Some(nm) = value {
            form.fill_length(name, i64::from(nm));
        }
    }
    if let Some(ratio) = footprint.solder_paste_margin_ratio {
        form.fill_number("solder_paste_margin_ratio", ratio * 100.0);
    }
    let custom = footprint.stackup_mode == StackupMode::CustomLayers;
    form.toggle("custom_stackup", custom);
    if custom {
        form.choose("copper_layers", &footprint.stackup_layers.and(Lset::all_cu()).count().to_string());
    }
    layer_checks(s, form, "user_layers", Lset::user_defined_layers(), footprint.stackup_layers);
    layer_checks(s, form, "private_layers", private_layer_choices(), footprint.private_layers);
    form.toggle("allow_solder_mask_bridges", footprint.allow_solder_mask_bridges);
    form.toggle("allow_missing_courtyard", footprint.allow_missing_courtyard);
    form.choose("zone_connection", ["inherited", "none", "thermal", "full"][usize::try_from(footprint.zone_connection + 1).unwrap_or(0).min(3)]);
    form.fill("net_tie_pad_groups", &footprint.net_tie_pad_groups.join("; "));
    form.toggle("duplicate_pad_numbers_are_jumpers", footprint.duplicate_pad_numbers_are_jumpers);
    let jumpers: Vec<String> = footprint.jumper_pad_groups.iter().map(|group| group.iter().cloned().collect::<Vec<_>>().join(", ")).collect();
    form.fill("jumper_pad_groups", &jumpers.join("; "));
}
