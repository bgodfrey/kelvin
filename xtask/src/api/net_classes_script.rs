use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use kelvin_api::kiapi::board::commands as cmd_board;
use kelvin_api::kiapi::board::types as bt;
use kelvin_api::kiapi::common::commands as cmd;
use kelvin_api::kiapi::common::project as cp;
use kelvin_api::kiapi::common::types as ct;
use kelvin_api::kiapi::common::{ApiResponse, ApiStatusCode};
use kelvin_api::nng::RequestClient;
use kelvin_api::server::ApiServer;
use kelvin_engine::pcb::net_settings::NetSettings;
use kelvin_engine::pcb::netclass::NetClass;
use kelvin_engine::settings::color4d::Color4d;
use serde_json::Value;

use super::{error, ok, request, with_server, Snapshot, Tally};

#[derive(Clone, Default)]
struct Fields {
    priority: i32,
    clearance: Option<i64>,
    track_width: Option<i64>,
    diff_pair_width: Option<i64>,
    diff_pair_gap: Option<i64>,
    diff_pair_via_gap: Option<i64>,
    via_diameter: Option<i64>,
    via_drill: Option<i64>,
    pcb_color: Option<(f64, f64, f64, f64)>,
    tuning_profile: String,
    wire_width: Option<i64>,
    bus_width: Option<i64>,
    schematic_color: Option<(f64, f64, f64, f64)>,
}

fn built_in_default() -> Fields {
    Fields {
        priority: i32::MAX,
        clearance: Some(200_000),
        track_width: Some(200_000),
        diff_pair_width: Some(200_000),
        diff_pair_gap: Some(250_000),
        diff_pair_via_gap: Some(250_000),
        via_diameter: Some(600_000),
        via_drill: Some(300_000),
        wire_width: Some(6 * 254),
        bus_width: Some(12 * 254),
        ..Fields::default()
    }
}

fn from_entry(entry: &Value) -> Fields {
    let mm = |key: &str| entry.get(key).and_then(Value::as_f64).map(|mm| (mm * 1e6).round() as i64);
    let mils = |key: &str| entry.get(key).and_then(Value::as_f64).map(|mils| i64::from(mils as i32) * 254);
    let colour = |key: &str| {
        let color = entry.get(key).and_then(Color4d::from_json)?;
        (color != Color4d::UNSPECIFIED).then_some((color.r, color.g, color.b, color.a))
    };
    Fields {
        priority: entry.get("priority").filter(|value| value.is_number()).map_or(-1, |value| value.as_f64().unwrap_or_default() as i32),
        clearance: mm("clearance"),
        track_width: mm("track_width"),
        diff_pair_width: mm("diff_pair_width"),
        diff_pair_gap: mm("diff_pair_gap"),
        diff_pair_via_gap: mm("diff_pair_via_gap"),
        via_diameter: mm("via_diameter"),
        via_drill: mm("via_drill"),
        pcb_color: colour("pcb_color"),
        tuning_profile: entry.get("tuning_profile").and_then(Value::as_str).unwrap_or_default().to_string(),
        wire_width: mils("wire_width"),
        bus_width: mils("bus_width"),
        schematic_color: colour("schematic_color"),
    }
}

fn distance(value: Option<i64>) -> Option<ct::Distance> {
    value.map(|value_nm| ct::Distance { value_nm })
}

fn proto_color(color: Option<(f64, f64, f64, f64)>) -> Option<ct::Color> {
    color.map(|(r, g, b, a)| ct::Color { r, g, b, a })
}

fn proto(name: &str, fields: &Fields) -> cp::NetClass {
    let via_stack = (fields.via_diameter.is_some() || fields.via_drill.is_some()).then(|| bt::PadStack {
        copper_layers: fields
            .via_diameter
            .map(|diameter| {
                vec![bt::PadStackLayer {
                    shape: bt::PadStackShape::PssCircle as i32,
                    layer: bt::BoardLayer::BlFCu as i32,
                    size: Some(ct::Vector2 { x_nm: diameter, y_nm: diameter }),
                    ..bt::PadStackLayer::default()
                }]
            })
            .unwrap_or_default(),
        drill: fields.via_drill.map(|drill| bt::DrillProperties { diameter: Some(ct::Vector2 { x_nm: drill, y_nm: drill }), ..bt::DrillProperties::default() }),
        ..bt::PadStack::default()
    });
    cp::NetClass {
        name: name.to_string(),
        priority: Some(fields.priority),
        board: Some(cp::NetClassBoardSettings {
            clearance: distance(fields.clearance),
            track_width: distance(fields.track_width),
            diff_pair_track_width: distance(fields.diff_pair_width),
            diff_pair_gap: distance(fields.diff_pair_gap),
            diff_pair_via_gap: distance(fields.diff_pair_via_gap),
            via_stack,
            color: proto_color(fields.pcb_color),
            tuning_profile: (!fields.tuning_profile.is_empty()).then(|| fields.tuning_profile.clone()),
            ..cp::NetClassBoardSettings::default()
        }),
        schematic: Some(cp::NetClassSchematicSettings {
            wire_width: distance(fields.wire_width),
            bus_width: distance(fields.bus_width),
            color: proto_color(fields.schematic_color),
            ..cp::NetClassSchematicSettings::default()
        }),
        r#type: cp::NetClassType::NctExplicit as i32,
        constituents: vec![name.to_string()],
    }
}

fn utf16(a: &String, b: &String) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

struct Model {
    default: Fields,
    others: BTreeMap<String, Fields>,
}

impl Model {
    fn list(&self) -> cmd::NetClassesResponse {
        let mut names: Vec<&String> = self.others.keys().collect();
        names.sort_by(|a, b| utf16(a, b));
        let net_classes = std::iter::once(proto("Default", &self.default)).chain(names.into_iter().map(|name| proto(name, &self.others[name]))).collect();
        cmd::NetClassesResponse { net_classes }
    }

    fn apply(&mut self, class: &cp::NetClass, existing_only: bool) {
        let target = if class.name == "Default" {
            &mut self.default
        } else if self.others.contains_key(&class.name) || !existing_only {
            self.others.entry(class.name.clone()).or_default()
        } else {
            return;
        };
        target.priority = class.priority.unwrap_or(0);
        if let Some(board) = &class.board {
            let nm = |value: &Option<ct::Distance>| value.as_ref().map(|distance| distance.value_nm);
            for (field, value) in [
                (&mut target.clearance, nm(&board.clearance)),
                (&mut target.track_width, nm(&board.track_width)),
                (&mut target.diff_pair_width, nm(&board.diff_pair_track_width)),
                (&mut target.diff_pair_gap, nm(&board.diff_pair_gap)),
                (&mut target.diff_pair_via_gap, nm(&board.diff_pair_via_gap)),
            ] {
                if value.is_some() {
                    *field = value;
                }
            }
            if let Some(stack) = &board.via_stack {
                if let Some(layer) = stack.copper_layers.first() {
                    target.via_diameter = layer.size.as_ref().map(|size| size.x_nm);
                }
                if let Some(drill) = &stack.drill {
                    target.via_drill = drill.diameter.as_ref().map(|size| size.x_nm);
                }
            }
            if let Some(color) = &board.color {
                target.pcb_color = Some((color.r, color.g, color.b, color.a));
            }
            if let Some(profile) = &board.tuning_profile {
                target.tuning_profile = profile.clone();
            }
        }
        if let Some(schematic) = &class.schematic {
            if let Some(width) = &schematic.wire_width {
                target.wire_width = Some(width.value_nm);
            }
            if let Some(width) = &schematic.bus_width {
                target.bus_width = Some(width.value_nm);
            }
            if let Some(color) = &schematic.color {
                target.schematic_color = Some((color.r, color.g, color.b, color.a));
            }
        }
    }
}

pub fn run(tally: &mut Tally, client: &mut RequestClient, shared: &Arc<Mutex<Option<ApiServer>>>, name: &str, _snapshot: &Snapshot, token: &str) {
    let mut send = |label: &str, bytes: Vec<u8>, expected: ApiResponse| {
        let got = client.request(&bytes).unwrap_or_else(|e| panic!("{name}: {label}: {e}"));
        tally.response(name, label, &got, &expected);
    };
    let settings: Option<Value> = with_server(shared, |api| api.engine.project.as_ref().and_then(|project| project.file.get("net_settings").cloned()));
    let version = settings.as_ref().and_then(|settings| settings.get("meta")).and_then(|meta| meta.get("version")).and_then(Value::as_i64).unwrap_or(5);
    if version < 5 {
        return;
    }
    for_nets(&mut send, shared, token);
    let mut model = Model { default: built_in_default(), others: BTreeMap::new() };
    if let Some(Value::Array(classes)) = settings.as_ref().and_then(|settings| settings.get("classes")) {
        for entry in classes {
            let Some(class_name) = entry.get("name").and_then(Value::as_str) else { continue };
            if class_name == "Default" {
                model.default = from_entry(entry);
            } else {
                model.others.insert(class_name.to_string(), from_entry(entry));
            }
        }
    }
    let get = || request(token, &cmd::GetNetClasses::default());
    send("GetNetClasses", get(), ok(token, &model.list()));
    let original = model.list().net_classes;
    let set = |classes: Vec<cp::NetClass>, mode: ct::MapMergeMode| request(token, &cmd::SetNetClasses { net_classes: classes, merge_mode: mode as i32, project: None });
    let merge = ct::MapMergeMode::MmmMerge;
    let replace = ct::MapMergeMode::MmmReplace;
    let colour = |r: u32, g: u32, b: u32| ct::Color { r: f64::from(r) / 255.0, g: f64::from(g) / 255.0, b: f64::from(b) / 255.0, a: 1.0 };

    let has_project = with_server(shared, |api| api.engine.project.is_some());
    let added = cp::NetClass {
        name: "ApiClassA".to_string(),
        priority: Some(5),
        board: Some(cp::NetClassBoardSettings {
            clearance: distance(Some(300_000)),
            track_width: distance(Some(250_000)),
            via_stack: Some(bt::PadStack {
                copper_layers: vec![bt::PadStackLayer {
                    shape: bt::PadStackShape::PssCircle as i32,
                    layer: bt::BoardLayer::BlFCu as i32,
                    size: Some(ct::Vector2 { x_nm: 800_000, y_nm: 800_000 }),
                    ..bt::PadStackLayer::default()
                }],
                drill: Some(bt::DrillProperties { diameter: Some(ct::Vector2 { x_nm: 400_000, y_nm: 400_000 }), ..bt::DrillProperties::default() }),
                ..bt::PadStack::default()
            }),
            color: Some(colour(51, 102, 153)),
            tuning_profile: Some("profile".to_string()),
            ..cp::NetClassBoardSettings::default()
        }),
        schematic: Some(cp::NetClassSchematicSettings {
            wire_width: distance(Some(6 * 254 * 2)),
            bus_width: distance(Some(254 * 8)),
            color: Some(colour(255, 0, 128)),
            ..cp::NetClassSchematicSettings::default()
        }),
        r#type: cp::NetClassType::NctExplicit as i32,
        constituents: Vec::new(),
    };
    if !has_project {
        send(
            "SetNetClasses (no project)",
            set(vec![added], merge),
            error(token, ApiStatusCode::AsNotReady, "no valid project is loaded, cannot set net classes"),
        );
        send("GetNetClasses (no project, unchanged)", get(), ok(token, &model.list()));
        return;
    }
    model.apply(&added, false);
    send("SetNetClasses (merge, a new class)", set(vec![added.clone()], merge), ok(token, &()));
    send("GetNetClasses (added)", get(), ok(token, &model.list()));

    let changed = cp::NetClass {
        name: "ApiClassA".to_string(),
        priority: Some(7),
        board: Some(cp::NetClassBoardSettings { clearance: distance(Some(123_000)), ..cp::NetClassBoardSettings::default() }),
        ..cp::NetClass::default()
    };
    model.apply(&changed, false);
    send("SetNetClasses (merge, one value)", set(vec![changed], merge), ok(token, &()));
    send("GetNetClasses (merged)", get(), ok(token, &model.list()));

    let default_change = cp::NetClass {
        name: "Default".to_string(),
        priority: model.default.priority.into(),
        board: Some(cp::NetClassBoardSettings { clearance: distance(Some(111_000)), ..cp::NetClassBoardSettings::default() }),
        ..cp::NetClass::default()
    };
    model.apply(&default_change, false);
    send("SetNetClasses (merge, Default)", set(vec![default_change], merge), ok(token, &()));
    send("GetNetClasses (Default changed)", get(), ok(token, &model.list()));

    let implicit = cp::NetClass { name: "ApiImplicit".to_string(), r#type: cp::NetClassType::NctImplicit as i32, ..cp::NetClass::default() };
    let before = cp::NetClass {
        name: "ApiClassA".to_string(),
        priority: Some(9),
        board: Some(cp::NetClassBoardSettings { track_width: distance(Some(260_000)), ..cp::NetClassBoardSettings::default() }),
        ..cp::NetClass::default()
    };
    let unseen = cp::NetClass { name: "ApiClassB".to_string(), priority: Some(1), ..cp::NetClass::default() };
    model.apply(&before, true);
    send(
        "SetNetClasses (an implicit class)",
        set(vec![before, implicit, unseen], merge),
        error(token, ApiStatusCode::AsBadRequest, "could not unpack netclass 'ApiImplicit'"),
    );
    send("GetNetClasses (after the error)", get(), ok(token, &model.list()));

    let only = model.others["ApiClassA"].clone();
    let only_proto = proto("ApiClassA", &only);
    model.others.clear();
    model.others.insert("ApiClassA".to_string(), only);
    send("SetNetClasses (replace)", set(vec![only_proto], replace), ok(token, &()));
    send("GetNetClasses (replaced)", get(), ok(token, &model.list()));

    send("SetNetClasses (replace, the original list)", set(original.clone(), replace), ok(token, &()));
    send("GetNetClasses (restored)", get(), ok(token, &cmd::NetClassesResponse { net_classes: original }));
}

fn fields_of(class: &NetClass) -> Fields {
    let value = |param: &kelvin_engine::pcb::netclass::Param| param.value.map(i64::from);
    let colour = |color: &Color4d| (*color != Color4d::UNSPECIFIED).then_some((color.r, color.g, color.b, color.a));
    Fields {
        priority: class.priority,
        clearance: value(&class.clearance),
        track_width: value(&class.track_width),
        diff_pair_width: value(&class.diff_pair_width),
        diff_pair_gap: value(&class.diff_pair_gap),
        diff_pair_via_gap: value(&class.diff_pair_via_gap),
        via_diameter: value(&class.via_diameter),
        via_drill: value(&class.via_drill),
        pcb_color: colour(&class.pcb_color),
        tuning_profile: class.tuning_profile.clone(),
        wire_width: value(&class.wire_width),
        bus_width: value(&class.bus_width),
        schematic_color: colour(&class.schematic_color),
    }
}

fn for_nets(send: &mut impl FnMut(&str, Vec<u8>, ApiResponse), shared: &Arc<Mutex<Option<ApiServer>>>, token: &str) {
    let (board, settings) = with_server(shared, |api| {
        let board = api.engine.design().board.clone().expect("a board").1;
        let settings = NetSettings::load(api.engine.project.as_ref().map(|project| &project.file), &board.legacy);
        (board, settings)
    });
    let mut names: Vec<String> = board.nets.iter().take(6).cloned().collect();
    names.push("ApiNoSuchNet".to_string());
    names.push(board.nets.first().cloned().unwrap_or_default());
    let mut expected = cmd_board::NetClassForNetsResponse::default();
    for name in names.iter().filter(|name| board.nets.contains(name)) {
        let class = settings.effective_net_class(name);
        let mut message = proto(class.raw_name(), &fields_of(&class));
        let constituents = class.constituent_names();
        message.r#type = if constituents.len() <= 1 { cp::NetClassType::NctExplicit } else { cp::NetClassType::NctImplicit } as i32;
        message.constituents = constituents.to_vec();
        expected.classes.entry(name.clone()).or_insert(message);
    }
    let request_nets = names.into_iter().map(|name| bt::Net { code: None, name }).collect();
    send("GetNetClassForNets", request(token, &cmd_board::GetNetClassForNets { net: request_nets }), ok(token, &expected));
}
