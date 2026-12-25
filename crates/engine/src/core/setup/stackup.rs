// Port of KiCad 10.0.8 pcbnew/board_stackup_manager/panel_board_stackup.cpp (buildLayerStackPanel,
// synchronizeWithBoard, showOnlyActiveLayers, transferDataFromUIToStackup, TransferDataFromWindow),
// pcbnew/board_stackup_manager/panel_board_finish.cpp, the finish list of
// pcbnew/board_stackup_manager/stackup_predefined_prms.cpp, and the copper layer count part of
// pcbnew/dialogs/panel_setup_layers.cpp (transferDataFromWindow).

use crate::core::ReadScope;
use serde_json::{Value, json};

use crate::pcb::board::Board;
use crate::libeval::units::EdaUnits;
use crate::pcb::board_stackup::{board_stackup, panel_stackup_items, stackup_allowed_brd_layers};
use crate::pcb::board_stackup_reporter::build_stackup_report;
use crate::pcb::layer::*;
use crate::pcb::setup::{DielectricPrms, NOT_SPECIFIED_PRM, StackupItem, StackupItemType, is_prm_specified};

use super::super::args::{ArgDef, ArgKind, Args, set_if_given};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::queries::QueryDef;
use super::super::Engine;
use super::super::CommandError;
use super::layers::{items_on_removed, removed_layers_with_items, through_hole_pads_on_inner_layers, with_mandatory};
use super::{fold_millimetres, refuse_unknown};

pub const FINISHES: [&str; 14] = [
    NOT_SPECIFIED_PRM,
    "ENIG",
    "ENEPIG",
    "HAL SnPb",
    "HAL lead-free",
    "Hard gold",
    "Immersion tin",
    "Immersion nickel",
    "Immersion silver",
    "Immersion gold",
    "HT_OSP",
    "OSP",
    "None",
    "User defined",
];

pub const EDGE_CONNECTORS: [&str; 3] = ["none", "yes", "bevelled"];

const ITEM_FIELDS: [&str; 8] = ["type", "layer", "name", "copper_index", "dielectric_id", "type_name", "enabled", "sublayers"];
const SUBLAYER_FIELDS: [&str; 6] = ["material", "thickness", "locked", "color", "epsilon_r", "loss_tangent"];

fn type_key(item_type: StackupItemType) -> &'static str {
    match item_type {
        StackupItemType::Copper => "copper",
        StackupItemType::Dielectric => "dielectric",
        StackupItemType::SolderPaste => "solderpaste",
        StackupItemType::SolderMask => "soldermask",
        StackupItemType::Silkscreen => "silkscreen",
    }
}

fn with_copper(enabled: Lset, copper_count: i32) -> Lset {
    enabled.without(Lset::all_cu()).or(Lset::all_cu_mask(copper_count))
}

fn item_enabled(item: &StackupItem, enabled: Lset, copper_count: i32) -> bool {
    if item.item_type == StackupItemType::Dielectric { item.dielectric_layer_id < copper_count } else { enabled.contains(item.layer) }
}

fn panel_items(board: &Board) -> Vec<StackupItem> {
    let current = board_stackup(board);
    let mut items = panel_stackup_items(board.copper_layer_count);
    for item in &mut items {
        let found = current.items.iter().find(|board_item| {
            if item.layer != UNDEFINED_LAYER {
                board_item.layer == item.layer
            } else {
                board_item.layer == UNDEFINED_LAYER && board_item.dielectric_layer_id == item.dielectric_layer_id
            }
        });
        if let Some(board_item) = found {
            *item = board_item.clone();
        }
    }
    items
}

fn sublayer_json(prms: &DielectricPrms) -> Value {
    json!({
        "material": prms.material,
        "thickness": prms.thickness,
        "locked": prms.thickness_locked,
        "color": prms.color,
        "epsilon_r": prms.epsilon_r,
        "loss_tangent": prms.loss_tangent,
    })
}

pub(in crate::core) fn stackup_facts(stack: &crate::pcb::setup::Stackup, facts: &mut std::collections::BTreeMap<String, Value>) {
    let crate::pcb::setup::Stackup { items, finish_type, has_dielectric_constrains, edge_connector_constraints, edge_plating } = stack;
    let prefix = "board_setup.stackup";
    facts.insert(format!("{prefix}.finish_type"), json!(finish_type));
    facts.insert(format!("{prefix}.impedance_controlled"), json!(has_dielectric_constrains));
    facts.insert(format!("{prefix}.edge_connector"), json!(edge_connector_constraints));
    facts.insert(format!("{prefix}.edge_plating"), json!(edge_plating));
    let mut order = Vec::new();
    for item in items {
        let StackupItem { item_type, layer, dielectric_layer_id, type_name, sublayers } = item;
        let key = if *layer == UNDEFINED_LAYER { format!("dielectric[{dielectric_layer_id}]") } else { layer.name() };
        let mut path = format!("{prefix}.items[{key}]");
        if facts.contains_key(&path) {
            path.push_str(&format!("[{}]", order.len()));
        }
        order.push(key);
        facts.insert(path, json!({
            "type": type_key(*item_type),
            "type_name": type_name,
            "layer": layer.0,
            "dielectric_id": dielectric_layer_id,
            "sublayers": sublayers.iter().map(sublayer_json).collect::<Vec<_>>(),
        }));
    }
    facts.insert(format!("{prefix}.order"), json!(order));
}

pub fn read_stackup(board: Option<&Board>) -> Value {
    let Some(board) = board else { return json!({ "items": [] }) };
    let enabled = board.enabled_layers.and(stackup_allowed_brd_layers());
    let items: Vec<Value> = panel_items(board)
        .iter()
        .map(|item| {
            let dielectric = item.layer == UNDEFINED_LAYER;
            json!({
                "type": type_key(item.item_type),
                "layer": (!dielectric).then(|| item.layer.name()),
                "name": if dielectric { format!("Dielectric {}", item.dielectric_layer_id) } else { board.layer_name(item.layer) },
                "copper_index": item.layer.is_copper().then(|| board_copper_index(item.layer)),
                "dielectric_id": dielectric.then_some(item.dielectric_layer_id),
                "type_name": item.type_name,
                "enabled": item_enabled(item, enabled, board.copper_layer_count),
                "sublayers": item.sublayers.iter().map(sublayer_json).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({
        "copper_layers": board.copper_layer_count,
        "impedance_controlled": board_stackup(board).has_dielectric_constrains,
        "items": items,
    })
}

fn board_copper_index(layer: PcbLayerId) -> usize {
    Lset::all_cu().cu_stack().iter().position(|&l| l == layer).unwrap_or(0)
}

pub fn read_finish(board: Option<&Board>) -> Value {
    let Some(board) = board else { return json!({}) };
    let stackup = board_stackup(board);
    json!({
        "finish": shown_finish(&stackup.finish_type),
        "edge_connector": EDGE_CONNECTORS[stackup.edge_connector_constraints.clamp(0, 2) as usize],
        "edge_plating": stackup.edge_plating,
    })
}

fn shown_finish(stored: &str) -> &'static str {
    FINISHES[FINISHES.iter().position(|name| *name == stored).unwrap_or(FINISHES.len() - 1)]
}

pub const STACKUP: CommandDef = CommandDef {
    name: "board_stackup.set",
    effects: &[],
    title: "Set the physical stackup",
    description: "Sets the board's physical stackup, as the Physical Stackup page of Board Setup does: the number \
                  of copper layers (an even number from 2 to 32), impedance control, and the stackup items. An \
                  item entry names a layer by its standard name (F.Cu, In1.Cu, F.Mask, F.SilkS, ...) or a \
                  dielectric by dielectric_id, and gives type_name (core or prepreg, for a dielectric) and \
                  sublayers: a list of objects with material, thickness (nanometres), locked, color, epsilon_r and \
                  loss_tangent; a dielectric may have several sublayers. An absent field keeps its value. The \
                  board thickness becomes the sum of the item thicknesses. A copper layer that still holds board \
                  items is not removed. The setup query with page board_stackup returns the items of a 32-layer \
                  stackup with enabled flags; written back unchanged they change nothing. A sublayer takes \
                  thickness_mm, in millimetres, too; a thickness in two units that disagree is refused, as is a \
                  field that the command does not know. A given sublayers list replaces the item's list.",
    args: &[
        ArgDef::new("copper_layers", ArgKind::Integer, "Copper layer count, even, 2 to 32. Omit to keep."),
        ArgDef::new("impedance_controlled", ArgKind::Bool, "true adds epsilon R and loss tangent to the fabrication constraints. Omit to keep."),
        ArgDef::new("items", ArgKind::Json, "List of stackup items to change, each naming layer (e.g. \"F.Cu\", \"F.Mask\") or dielectric_id (1-based integer), with optional type_name (\"core\" or \"prepreg\", dielectrics only) and sublayers. A given sublayers list replaces the item's list (one entry, or more for a dielectric); each entry may set material, thickness (integer nm) or thickness_mm, locked (dielectric), color, epsilon_r, loss_tangent, and keeps omitted fields of the sublayer at the same position. Omit to keep all items. Example: [{\"dielectric_id\":1,\"sublayers\":[{\"thickness_mm\":0.2,\"epsilon_r\":4.4}]}]."),
    ],
    kicad_actions: &[],
    run: stackup_set,
};

fn number(value: &Value, field: &str, arg: &str) -> Result<Option<f64>, CommandError> {
    match value.get(field) {
        None => Ok(None),
        Some(v) => v.as_f64().map(Some).ok_or_else(|| CommandError::argument(arg, format!("{field} is a number"))),
    }
}

fn apply_entry(item: &mut StackupItem, entry: &Value, arg: &str) -> Result<(), CommandError> {
    refuse_unknown(entry, &ITEM_FIELDS, arg)?;
    if let Some(name) = entry.get("type_name").and_then(Value::as_str)
        && name != item.type_name
    {
        if item.item_type != StackupItemType::Dielectric {
            return Err(CommandError::argument(arg, "only a dielectric layer has a type to choose".to_string()));
        }
        if name != "core" && name != "prepreg" {
            return Err(CommandError::argument(arg, format!("a dielectric type is core or prepreg, not {name:?}")));
        }
        item.type_name = name.to_string();
    }
    let Some(sublayers) = entry.get("sublayers") else { return Ok(()) };
    let Value::Array(sublayers) = sublayers else {
        return Err(CommandError::argument(arg, "sublayers is a list".to_string()));
    };
    if sublayers.is_empty() || (item.item_type != StackupItemType::Dielectric && sublayers.len() > 1) {
        return Err(CommandError::argument(arg, "a dielectric has one or more sublayers, another item has one".to_string()));
    }
    let previous = std::mem::take(&mut item.sublayers);
    for (index, given) in sublayers.iter().enumerate() {
        let at = format!("{arg}.sublayers[{index}]");
        let mut given = given.clone();
        fold_millimetres(&mut given, &[("thickness", "thickness_mm")], &at)?;
        refuse_unknown(&given, &SUBLAYER_FIELDS, &at)?;
        let mut prms = previous.get(index).cloned().unwrap_or_default();
        if item.is_material_editable()
            && let Some(material) = given.get("material").and_then(Value::as_str)
            && (is_prm_specified(material) || is_prm_specified(&prms.material))
        {
            prms.material = if is_prm_specified(material) { material.to_string() } else { NOT_SPECIFIED_PRM.to_string() };
        }
        if item.is_thickness_editable()
            && let Some(thickness) = number(&given, "thickness", &at)?
        {
            if thickness.fract() != 0.0 || thickness.abs() > f64::from(i32::MAX) {
                return Err(CommandError::argument(&format!("{at}.thickness"), "a thickness is a whole number of nanometres; thickness_mm takes millimetres".to_string()));
            }
            prms.thickness = thickness as i32;
        }
        if item.item_type == StackupItemType::Dielectric
            && let Some(locked) = given.get("locked").and_then(Value::as_bool)
        {
            prms.thickness_locked = locked;
        }
        if item.is_material_editable()
            && let Some(color) = given.get("color").and_then(Value::as_str)
        {
            prms.color = color.to_string();
        }
        if item.has_epsilon_r_value()
            && let Some(epsilon) = number(&given, "epsilon_r", &at)?
        {
            prms.epsilon_r = epsilon;
        }
        if item.has_epsilon_r_value()
            && let Some(loss) = number(&given, "loss_tangent", &at)?
        {
            prms.loss_tangent = loss;
        }
        item.sublayers.push(prms);
    }
    Ok(())
}

fn check_items(items: &[StackupItem]) -> Result<(), CommandError> {
    let mut error_msg = String::new();
    for item in items {
        for prms in &item.sublayers {
            if item.has_epsilon_r_value() && prms.epsilon_r < 0.0 {
                error_msg.push_str("Incorrect value for Epsilon R (Epsilon R must be positive or null if not used)");
            }
            if item.has_epsilon_r_value() && prms.loss_tangent < 0.0 {
                if !error_msg.is_empty() {
                    error_msg.push('\n');
                }
                error_msg.push_str("Incorrect value for Loss tg (Loss tg must be positive or null if not used)");
            }
            if item.is_thickness_editable() && prms.thickness < 0 {
                if !error_msg.is_empty() {
                    error_msg.push('\n');
                }
                error_msg.push_str("A layer thickness is < 0. Fix it");
            }
        }
    }
    if error_msg.is_empty() { Ok(()) } else { Err(CommandError::Refused(error_msg)) }
}

fn copper_count(board: &Board, args: &Args) -> Result<i32, CommandError> {
    match args.opt_int("copper_layers") {
        Some(n) if (2..=32).contains(&n) && n % 2 == 0 => Ok(n as i32),
        Some(_) => Err(CommandError::argument("copper_layers", "the value is an even number from 2 to 32".to_string())),
        None => Ok(board.copper_layer_count),
    }
}

fn shown_items(items: Vec<StackupItem>, enabled: Lset, count: i32) -> Vec<StackupItem> {
    let shown = enabled.and(stackup_allowed_brd_layers());
    items.into_iter().filter(|item| item_enabled(item, shown, count)).collect()
}

fn chosen_items(board: &Board, args: &Args, count: i32) -> Result<(Lset, Vec<StackupItem>), CommandError> {
    let mut items = panel_items(board);
    if let Some(given) = args.opt_json("items") {
        let Value::Array(given) = given else {
            return Err(CommandError::argument("items", "the value is a list".to_string()));
        };
        for (index, entry) in given.iter().enumerate() {
            let arg = format!("items[{index}]");
            let target = match (entry.get("layer").and_then(Value::as_str), entry.get("dielectric_id").and_then(Value::as_i64)) {
                (Some(name), _) => {
                    let layer = PcbLayerId::name_to_layer(name).ok_or_else(|| CommandError::argument(&arg, format!("no layer is named {name:?}")))?;
                    items.iter_mut().find(|item| item.layer == layer)
                }
                (None, Some(id)) => items.iter_mut().find(|item| item.layer == UNDEFINED_LAYER && i64::from(item.dielectric_layer_id) == id),
                (None, None) => None,
            };
            let target = target.ok_or_else(|| CommandError::argument(&arg, "the entry names no stackup item".to_string()))?;
            apply_entry(target, entry, &arg)?;
        }
    }
    let enabled = with_copper(board.enabled_layers, count);
    let chosen = shown_items(items, enabled, count);
    check_items(&chosen)?;
    Ok((enabled, chosen))
}

fn stackup_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let count = copper_count(board, args)?;
    let (enabled, chosen) = chosen_items(board, args, count)?;
    let impedance = args.opt_bool("impedance_controlled").unwrap_or_else(|| board_stackup(board).has_dielectric_constrains);
    if count == board.copper_layer_count
        && impedance == board_stackup(board).has_dielectric_constrains
        && chosen == shown_items(panel_items(board), board.enabled_layers, count)
    {
        return Ok(());
    }
    let removed = removed_layers_with_items(board, enabled);
    if !removed.is_empty() {
        return Err(items_on_removed(&removed));
    }
    let thickness = chosen.iter().filter(|item| item.is_thickness_editable()).flat_map(|item| &item.sublayers).try_fold(0i32, |total, prms| total.checked_add(prms.thickness))
        .ok_or_else(|| CommandError::argument("items", "total board thickness exceeds 2147.483647 mm".to_string()))?;
    let layers_changed = enabled != board.enabled_layers;
    let source = board_stackup(board);
    commit.edit_board_settings(|settings| {
        if layers_changed {
            settings.enabled_layers = with_mandatory(enabled);
            settings.copper_layer_count = count;
        }
        if !settings.design.has_stackup {
            settings.design.stackup = source;
        }
        settings.design.stackup.items = chosen;
        settings.design.stackup.has_dielectric_constrains = impedance;
        settings.design.board_thickness = thickness;
        settings.design.has_stackup = true;
        Ok(())
    })?;
    if layers_changed {
        through_hole_pads_on_inner_layers(commit)?;
    }
    Ok(())
}

pub const REPORT: QueryDef = QueryDef {
    name: "board_stackup.report",
    effects: &[],
    scope: ReadScope::Any,
    title: "Stackup report",
    description: "Returns the text that Export to Clipboard of the Physical Stackup page copies: one line per enabled stackup item with                   its type, color, thickness, material, epsilon R and loss tangent, then the finish and its options. The arguments                   are those of board_stackup.set; the stackup is built from them and nothing changes. The finish comes from the board.",
    args: &[
        ArgDef::new("copper_layers", ArgKind::Integer, "Copper layer count, even, 2 to 32. Omit to use the board's count."),
        ArgDef::new("impedance_controlled", ArgKind::Bool, "Preview with impedance control on or off. Omit to use the board's value."),
        ArgDef::new("items", ArgKind::Json, "List of item overrides to preview, shaped as in board_stackup.set, e.g. [{\"dielectric_id\":1,\"type_name\":\"prepreg\"}]. Omit to report the board's items."),
        ArgDef::new("units", ArgKind::Text, "Thickness unit in the report: mm (default), mils or in.").default("\"mm\"").values(&["mm", "mils", "in"]),
    ],
    run: stackup_report,
};

fn stackup_report(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let board = engine.design().board.as_ref().map(|(_, board)| board).ok_or_else(|| CommandError::Refused("the project has no board".to_string()))?;
    let count = copper_count(board, args)?;
    let (_, chosen) = chosen_items(board, args, count)?;
    let mut stackup = board_stackup(board);
    stackup.has_dielectric_constrains = args.opt_bool("impedance_controlled").unwrap_or(stackup.has_dielectric_constrains);
    let units = match args.opt_text("units") {
        Some("mils") => EdaUnits::Mils,
        Some("in") => EdaUnits::Inch,
        _ => EdaUnits::Mm,
    };
    Ok(json!({ "report": build_stackup_report(board, &chosen, &stackup, units) }))
}

pub const FINISH: CommandDef = CommandDef {
    name: "board_finish.set",
    effects: &[],
    title: "Set the board finish",
    description: "Sets the copper finish, the edge card connector option and the plated board edge, as the Board \
                  Finish page of Board Setup does. The finish is one of: Not specified, ENIG, ENEPIG, HAL SnPb, HAL \
                  lead-free, Hard gold, Immersion tin, Immersion nickel, Immersion silver, Immersion gold, HT_OSP, OSP, \
                  None, User defined. The edge connector is none, yes, or bevelled. An absent argument keeps its value. \
                  The setup query with page board_finish returns them.",
    args: &[
        ArgDef::new("finish", ArgKind::Text, "Copper finish name, exactly as listed. Omit to keep.").values(&FINISHES),
        ArgDef::new("edge_connector", ArgKind::Text, "Edge card connector: none, yes or bevelled. Omit to keep.").values(&EDGE_CONNECTORS),
        ArgDef::new("edge_plating", ArgKind::Bool, "Plated board edge. Omit to keep."),
    ],
    kicad_actions: &[],
    run: finish_set,
};

fn finish_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let mut stackup = board_stackup(board);
    if let Some(name) = args.opt_text("finish") {
        if !FINISHES.contains(&name) {
            return Err(CommandError::argument("finish", format!("no copper finish is named {name:?}")));
        }
        if name != shown_finish(&stackup.finish_type) {
            stackup.finish_type = name.to_string();
        }
    }
    if let Some(name) = args.opt_text("edge_connector") {
        let index = EDGE_CONNECTORS.iter().position(|e| *e == name).ok_or_else(|| CommandError::argument("edge_connector", "the value is none, yes, or bevelled".to_string()))?;
        stackup.edge_connector_constraints = index as i32;
    }
    set_if_given(&mut stackup.edge_plating, args.opt_bool("edge_plating"));
    if stackup == board_stackup(board) {
        return Ok(());
    }
    commit.edit_board_settings(|settings| {
        settings.design.stackup = stackup;
        settings.design.has_stackup = true;
        Ok(())
    })
}
