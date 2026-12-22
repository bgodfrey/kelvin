// Port of KiCad 10.0.8 common/api/api_handler_common.cpp (handleGetNetClasses, handleSetNetClasses) and
// common/netclass.cpp (NETCLASS::Serialize, NETCLASS::Deserialize).

use std::collections::BTreeSet;

use kelvin_engine::core::{Call, Engine};
use kelvin_engine::pcb::legacy_settings::LegacySettings;
use kelvin_engine::pcb::net_settings::NetSettings;
use kelvin_engine::pcb::netclass::{NetClass, DEFAULT};
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::sch::connectivity::graph::wx_cmp;

use crate::editor::apply_as;
use crate::enums::layer_to_proto;
use crate::kiapi::board::types as bt;
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::project as cp;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::{ApiResponseStatus, ApiStatusCode};
use crate::server::{bad_request, status};
use kelvin_engine::pcb::layer::F_CU;

fn schematic_unit() -> i32 {
    if kelvin_engine::backplane::compatible() { 100 } else { 1 }
}

fn distance(value: i32) -> ct::Distance {
    ct::Distance { value_nm: i64::from(value) }
}

fn color(value: &Color4d) -> ct::Color {
    ct::Color { r: value.r, g: value.g, b: value.b, a: value.a }
}

pub fn serialize(class: &NetClass) -> cp::NetClass {
    let mut board = cp::NetClassBoardSettings::default();
    board.clearance = class.clearance.value.map(distance);
    board.track_width = class.track_width.value.map(distance);
    board.diff_pair_track_width = class.diff_pair_width.value.map(distance);
    board.diff_pair_gap = class.diff_pair_gap.value.map(distance);
    board.diff_pair_via_gap = class.diff_pair_via_gap.value.map(distance);
    if class.via_diameter.value.is_some() || class.via_drill.value.is_some() {
        let mut stack = bt::PadStack::default();
        if let Some(diameter) = class.via_diameter.value {
            let size = ct::Vector2 { x_nm: i64::from(diameter), y_nm: i64::from(diameter) };
            stack.copper_layers.push(bt::PadStackLayer {
                shape: bt::PadStackShape::PssCircle as i32,
                layer: layer_to_proto(F_CU),
                size: Some(size),
                ..bt::PadStackLayer::default()
            });
        }
        if let Some(drill) = class.via_drill.value {
            let size = ct::Vector2 { x_nm: i64::from(drill), y_nm: i64::from(drill) };
            stack.drill = Some(bt::DrillProperties { diameter: Some(size), ..bt::DrillProperties::default() });
        }
        board.via_stack = Some(stack);
    }
    if class.pcb_color != Color4d::UNSPECIFIED {
        board.color = Some(color(&class.pcb_color));
    }
    if !class.tuning_profile.is_empty() {
        board.tuning_profile = Some(class.tuning_profile.clone());
    }
    let mut schematic = cp::NetClassSchematicSettings::default();
    schematic.wire_width = class.wire_width.value.map(|width| distance(width * schematic_unit()));
    schematic.bus_width = class.bus_width.value.map(|width| distance(width * schematic_unit()));
    if class.schematic_color != Color4d::UNSPECIFIED {
        schematic.color = Some(color(&class.schematic_color));
    }
    let constituents = class.constituent_names();
    cp::NetClass {
        name: class.raw_name().to_string(),
        priority: Some(class.priority),
        board: Some(board),
        schematic: Some(schematic),
        r#type: if constituents.len() <= 1 { cp::NetClassType::NctExplicit } else { cp::NetClassType::NctImplicit } as i32,
        constituents: constituents.to_vec(),
    }
}

pub(crate) fn settings(engine: &Engine) -> NetSettings {
    let legacy = engine.design().board.as_ref().map(|(_, board)| (*board.legacy).clone()).unwrap_or_else(LegacySettings::default);
    NetSettings::load(engine.project.as_ref().map(|project| &project.file), &legacy)
}

pub fn handle_get_net_classes(engine: &Engine) -> cmd::NetClassesResponse {
    let settings = settings(engine);
    let mut others: Vec<&NetClass> = settings.net_classes.values().collect();
    others.sort_by(|a, b| wx_cmp(a.raw_name(), b.raw_name()));
    let net_classes = std::iter::once(&settings.default_net_class).chain(others).map(serialize).collect();
    cmd::NetClassesResponse { net_classes }
}

fn entry(class: &cp::NetClass) -> serde_json::Value {
    let mut entry = serde_json::json!({ "name": class.name, "priority": class.priority.unwrap_or(0) });
    let mut put = |key: &str, value: serde_json::Value| entry[key] = value;
    if let Some(board) = &class.board {
        let nm = |value: &Option<ct::Distance>| value.as_ref().map(|distance| distance.value_nm);
        for (key, value) in [
            ("clearance", nm(&board.clearance)),
            ("track_width", nm(&board.track_width)),
            ("diff_pair_width", nm(&board.diff_pair_track_width)),
            ("diff_pair_gap", nm(&board.diff_pair_gap)),
            ("diff_pair_via_gap", nm(&board.diff_pair_via_gap)),
        ] {
            if let Some(value) = value {
                put(key, value.into());
            }
        }
        if let Some(stack) = &board.via_stack {
            if let Some(size) = stack.copper_layers.first().and_then(|layer| layer.size.as_ref()) {
                put("via_diameter", size.x_nm.into());
            }
            if let Some(size) = stack.drill.as_ref().and_then(|drill| drill.diameter.as_ref()) {
                put("via_drill", size.x_nm.into());
            }
        }
        if let Some(value) = &board.color {
            put("pcb_color", Color4d::new(value.r, value.g, value.b, value.a).to_css_string().into());
        }
        if let Some(profile) = &board.tuning_profile {
            put("tuning_profile", profile.clone().into());
        }
    }
    if let Some(schematic) = &class.schematic {
        if let Some(width) = &schematic.wire_width {
            put("wire_width", (width.value_nm / i64::from(schematic_unit())).into());
        }
        if let Some(width) = &schematic.bus_width {
            put("bus_width", (width.value_nm / i64::from(schematic_unit())).into());
        }
        if let Some(value) = &schematic.color {
            put("schematic_color", Color4d::new(value.r, value.g, value.b, value.a).to_css_string().into());
        }
    }
    entry
}

pub fn handle_set_net_classes(engine: &mut Engine, client: &str, request: &cmd::SetNetClasses) -> Result<(), ApiResponseStatus> {
    if engine.project.is_none() {
        return Err(status(ApiStatusCode::AsNotReady, "no valid project is loaded, cannot set net classes".to_string()));
    }
    let replace = request.merge_mode() == ct::MapMergeMode::MmmReplace;
    let existing: BTreeSet<String> = if replace { BTreeSet::new() } else { settings(engine).net_classes.keys().cloned().collect() };
    let rejected = request.net_classes.iter().position(|class| class.r#type() == cp::NetClassType::NctImplicit);
    let accepted = &request.net_classes[..rejected.unwrap_or(request.net_classes.len())];
    let kept: Vec<serde_json::Value> = accepted
        .iter()
        .filter(|class| rejected.is_none() || class.name == DEFAULT || existing.contains(&class.name))
        .map(entry)
        .collect();
    let call = Call { command: "net_classes.merge".to_string(), args: serde_json::json!({ "classes": kept, "replace": replace }) };
    apply_as(engine, client, &[call]).map_err(|error| bad_request(error.to_string()))?;
    match rejected {
        Some(at) => Err(bad_request(format!("could not unpack netclass '{}'", request.net_classes[at].name))),
        None => Ok(()),
    }
}

pub fn handle_get_net_class_for_nets(engine: &Engine, request: &crate::kiapi::board::commands::GetNetClassForNets) -> crate::kiapi::board::commands::NetClassForNetsResponse {
    let settings = settings(engine);
    let mut response = crate::kiapi::board::commands::NetClassForNetsResponse::default();
    let Some((_, board)) = engine.design().board.as_ref() else { return response };
    for net in &request.net {
        if !board.nets.iter().any(|known| *known == net.name) {
            continue;
        }
        response.classes.entry(net.name.clone()).or_insert_with(|| serialize(&settings.effective_net_class(&net.name)));
    }
    response
}
