// Port of KiCad 10.0.8 common/project/net_settings.cpp (GetEffectiveNetClass) and common/netclass.cpp: the net class queries that the Python package pcbnew sends as KelvinQuery.

use kelvin_engine::core::Engine;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::net_settings::NetSettings;
use kelvin_engine::sch::connectivity::netclass::for_each_bus_member;
use kelvin_engine::pcb::netclass::{NetClass, Param};
use kelvin_engine::settings::color4d::Color4d;
use serde_json::{json, Map, Value};

use super::query::Arguments;
use crate::kiapi::common::ApiResponseStatus;
use crate::net_classes::settings;
use crate::server::bad_request;

const PARAMS: [&str; 12] =
    ["clearance", "track_width", "via_diameter", "via_drill", "uvia_diameter", "uvia_drill", "diff_pair_width", "diff_pair_gap", "diff_pair_via_gap", "wire_width", "bus_width", "line_style"];

fn param_of<'a>(nc: &'a mut NetClass, name: &str) -> &'a mut Param {
    match name {
        "clearance" => &mut nc.clearance,
        "track_width" => &mut nc.track_width,
        "via_diameter" => &mut nc.via_diameter,
        "via_drill" => &mut nc.via_drill,
        "uvia_diameter" => &mut nc.uvia_diameter,
        "uvia_drill" => &mut nc.uvia_drill,
        "diff_pair_width" => &mut nc.diff_pair_width,
        "diff_pair_gap" => &mut nc.diff_pair_gap,
        "diff_pair_via_gap" => &mut nc.diff_pair_via_gap,
        "wire_width" => &mut nc.wire_width,
        "bus_width" => &mut nc.bus_width,
        _ => &mut nc.line_style,
    }
}

fn color_json(color: &Color4d) -> Value {
    json!([color.r, color.g, color.b, color.a])
}

fn color_from(value: Option<&Value>) -> Color4d {
    let parts: Vec<f64> = value.and_then(Value::as_array).map_or_else(Vec::new, |list| list.iter().filter_map(Value::as_f64).collect());
    if parts.len() == 4 { Color4d::new(parts[0], parts[1], parts[2], parts[3]) } else { Color4d::UNSPECIFIED }
}

pub(super) fn net_class_json(nc: &NetClass) -> Value {
    let mut scratch = nc.clone();
    let params: Map<String, Value> = PARAMS
        .iter()
        .map(|name| {
            let param = param_of(&mut scratch, name);
            ((*name).to_owned(), json!({ "value": param.value, "parent": param.parent }))
        })
        .collect();
    json!({
        "name": nc.raw_name(),
        "priority": nc.priority,
        "constituents": nc.constituent_names(),
        "params": params,
        "pcb_color": color_json(&nc.pcb_color),
        "schematic_color": color_json(&nc.schematic_color),
        "tuning_profile": nc.tuning_profile,
        "tuning_profile_parent": nc.tuning_profile_parent,
    })
}

fn net_class_from(value: &Value) -> NetClass {
    let name = value.get("name").and_then(Value::as_str).unwrap_or_default();
    let mut nc = NetClass::new(name, false);
    nc.priority = value.get("priority").and_then(Value::as_i64).unwrap_or(-1) as i32;
    nc.pcb_color = color_from(value.get("pcb_color"));
    nc.schematic_color = color_from(value.get("schematic_color"));
    nc.tuning_profile = value.get("tuning_profile").and_then(Value::as_str).unwrap_or_default().to_owned();
    if let Some(parent) = value.get("tuning_profile_parent").and_then(Value::as_str) {
        nc.tuning_profile_parent = parent.to_owned();
    }
    for name in PARAMS {
        if let Some(entry) = value.get("params").and_then(|params| params.get(name)) {
            let param = param_of(&mut nc, name);
            param.value = entry.get("value").and_then(Value::as_i64).map(|v| v as i32);
            param.parent = entry.get("parent").and_then(Value::as_str).unwrap_or_default().to_owned();
        }
    }
    if let Some(names) = value.get("constituents").and_then(Value::as_array) {
        nc.set_constituents(names.iter().filter_map(Value::as_str).map(str::to_owned).collect());
    }
    nc
}

fn dump(settings: &NetSettings) -> Value {
    let loaded = settings.loaded();
    json!({
        "default": net_class_json(&settings.default_net_class),
        "classes": settings.net_classes.values().map(net_class_json).collect::<Vec<_>>(),
        "patterns": loaded.pattern_assignments.iter().map(|(pattern, name)| json!([pattern, name])).collect::<Vec<_>>(),
        "labels": settings.label_assignments.iter().map(|(net, names)| (net.clone(), json!(names))).collect::<Map<_, _>>(),
    })
}

fn from_state(state: &Value) -> NetSettings {
    let mut settings = NetSettings::default();
    if let Some(default) = state.get("default") {
        settings.default_net_class = net_class_from(default);
    }
    for class in state.get("classes").and_then(Value::as_array).into_iter().flatten() {
        let nc = net_class_from(class);
        settings.net_classes.insert(nc.name(), nc);
    }
    for pair in state.get("patterns").and_then(Value::as_array).into_iter().flatten() {
        if let (Some(pattern), Some(name)) = (pair.get(0).and_then(Value::as_str), pair.get(1).and_then(Value::as_str)) {
            settings.set_netclass_pattern_assignment(pattern, name);
        }
    }
    for (net, names) in state.get("labels").and_then(Value::as_object).into_iter().flatten() {
        settings.label_assignments.insert(net.clone(), names.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect());
    }
    settings
}

pub(super) fn answer(engine: &Engine, _board: &Board, name: &str, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    Ok(match name {
        "net_settings.dump" => dump(&settings(engine)),
        "net_settings.effective_all" => {
            let settings = settings(engine);
            let classes: Map<String, Value> = arguments.strings("nets").into_iter().map(|net| (net.clone(), net_class_json(&settings.effective_net_class(&net)))).collect();
            json!({ "classes": classes })
        }
        "net_settings.bus_members" => {
            let mut members = Vec::new();
            for_each_bus_member(arguments.text("pattern"), &mut |member| members.push(member.to_owned()));
            json!({ "members": members })
        }
        "net_settings.effective" => net_class_json(&from_state(arguments.json("state")).effective_net_class(arguments.text("net"))),
        _ => return Err(bad_request(format!("unknown query {name}"))),
    })
}
