use std::collections::BTreeMap;
use std::fmt::Debug;
use std::sync::{Arc, Mutex};

use kelvin_api::kiapi::board::commands as bc;
use kelvin_api::kiapi::board::types as bt;
use kelvin_api::kiapi::common::commands as cmd;
use kelvin_api::kiapi::common::project as cp;
use kelvin_api::kiapi::common::types as ct;
use kelvin_api::kiapi::common::{ApiResponse, ApiStatusCode};
use kelvin_api::nng::RequestClient;
use kelvin_api::server::ApiServer;
use kelvin_api::utils::unpack_any;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::shape::ShapeType;
use prost::Message;
use serde_json::{json, Value};

use super::common_script::pcb_document;
use super::{describe, request, with_server, Snapshot, Tally};

pub(super) fn ask<M: prost::Name, R: prost::Name + Default>(client: &mut RequestClient, token: &str, message: &M) -> Result<R, String> {
    let got = client.request(&request(token, message)).map_err(|error| error.to_string())?;
    let response = ApiResponse::decode(got.as_slice()).map_err(|error| error.to_string())?;
    if response.status.as_ref().is_none_or(|status| status.status != ApiStatusCode::AsOk as i32) {
        return Err(describe(&response));
    }
    response.message.as_ref().and_then(unpack_any::<R>).ok_or_else(|| "the reply holds another message".to_string())
}

fn agree<T: PartialEq + Debug>(tally: &mut Tally, board: &str, label: &str, message: Result<T, String>, query: Result<T, String>) {
    let passed = matches!((&message, &query), (Ok(message), Ok(query)) if message == query);
    tally.check(board, label, passed, || format!("message {message:?} | KelvinQuery {query:?}"));
}

struct Pairs<'a> {
    client: &'a mut RequestClient,
    token: &'a str,
    document: ct::DocumentSpecifier,
}

impl Pairs<'_> {
    fn header(&self) -> Option<ct::ItemHeader> {
        Some(ct::ItemHeader { document: Some(self.document.clone()), container: None, field_mask: None })
    }

    fn ask<M: prost::Name, R: prost::Name + Default>(&mut self, message: &M) -> Result<R, String> {
        ask(self.client, self.token, message)
    }

    fn query(&mut self, name: &str, arguments: Value) -> Result<Value, String> {
        let query = bc::KelvinQuery { header: self.header(), name: name.to_string(), arguments: arguments.to_string() };
        let response: bc::KelvinQueryResponse = self.ask(&query)?;
        serde_json::from_str(&response.result).map_err(|error| error.to_string())
    }
}

pub fn run(tally: &mut Tally, client: &mut RequestClient, shared: &Arc<Mutex<Option<ApiServer>>>, name: &str, snapshot: &Snapshot, token: &str) {
    let mut pairs = Pairs { client, token, document: pcb_document(snapshot) };
    variants(tally, &mut pairs, name);
    net_classes(tally, &mut pairs, name);
    bounding_boxes(tally, &mut pairs, shared, name);
}

type Variants = (Vec<(String, String)>, String);

fn variants(tally: &mut Tally, pairs: &mut Pairs, board: &str) {
    let document = Some(pairs.document.clone());
    let added = "ApiPairVariant".to_string();
    let add = cmd::AddVariant { document: document.clone(), name: added.clone(), description: Some("paired".to_string()) };
    let set = cmd::SetCurrentVariant { document: document.clone(), name: Some(added) };
    for (label, outcome) in [("pair setup AddVariant", pairs.ask::<_, ()>(&add)), ("pair setup SetCurrentVariant", pairs.ask::<_, ()>(&set))] {
        tally.check(board, label, outcome.is_ok(), || format!("{outcome:?}"));
    }
    let message = (|| -> Result<Variants, String> {
        let listed: cmd::VariantsResponse = pairs.ask(&cmd::GetVariants { document: document.clone() })?;
        let current: cmd::CurrentVariantResponse = pairs.ask(&cmd::GetCurrentVariant { document: document.clone() })?;
        Ok((listed.variants.into_iter().map(|variant| (variant.name, variant.description)).collect(), current.name.unwrap_or_default()))
    })();
    let query = pairs.query("board.variants", json!({})).map(|answer| {
        let listed: Vec<(String, String)> = answer["variants"].as_array().into_iter().flatten().map(|variant| (text(&variant["name"]), text(&variant["description"]))).collect();
        (listed, text(&answer["current"]))
    });
    agree(tally, board, "pair GetVariants, GetCurrentVariant / board.variants", message, query);
}

#[derive(Clone, Debug, PartialEq)]
struct Class {
    name: String,
    priority: i64,
    constituents: Vec<String>,
    lengths: [Option<i64>; 9],
    colours: [Option<[i64; 4]>; 2],
    tuning_profile: String,
}

const LENGTHS: [&str; 9] = ["clearance", "track_width", "diff_pair_width", "diff_pair_gap", "diff_pair_via_gap", "via_diameter", "via_drill", "wire_width", "bus_width"];

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn channels(colour: [f64; 4]) -> [i64; 4] {
    colour.map(|channel| (channel * 1e9).round() as i64)
}

fn from_message(class: &cp::NetClass) -> Class {
    let board = class.board.clone().unwrap_or_default();
    let schematic = class.schematic.clone().unwrap_or_default();
    let length = |value: &Option<ct::Distance>| value.as_ref().map(|distance| distance.value_nm);
    let stack = board.via_stack.as_ref();
    let diameter = stack.and_then(|stack| stack.copper_layers.first()).and_then(|layer| layer.size.as_ref()).map(|size| size.x_nm);
    let drill = stack.and_then(|stack| stack.drill.as_ref()).and_then(|drill| drill.diameter.as_ref()).map(|size| size.x_nm);
    let colour = |value: &Option<ct::Color>| value.as_ref().map(|c| channels([c.r, c.g, c.b, c.a]));
    Class {
        name: class.name.clone(),
        priority: i64::from(class.priority.unwrap_or_default()),
        constituents: class.constituents.clone(),
        lengths: [
            length(&board.clearance),
            length(&board.track_width),
            length(&board.diff_pair_track_width),
            length(&board.diff_pair_gap),
            length(&board.diff_pair_via_gap),
            diameter,
            drill,
            length(&schematic.wire_width),
            length(&schematic.bus_width),
        ],
        colours: [colour(&board.color), colour(&schematic.color)],
        tuning_profile: board.tuning_profile.unwrap_or_default(),
    }
}

fn from_query(class: &Value) -> Class {
    let colour = |value: &Value| {
        let parts: Vec<f64> = value.as_array().into_iter().flatten().filter_map(Value::as_f64).collect();
        <[f64; 4]>::try_from(parts).ok().filter(|colour| *colour != [0.0; 4]).map(channels)
    };
    Class {
        name: text(&class["name"]),
        priority: class["priority"].as_i64().unwrap_or_default(),
        constituents: class["constituents"].as_array().into_iter().flatten().map(text).collect(),
        lengths: LENGTHS.map(|length| class["params"][length]["value"].as_i64()),
        colours: [colour(&class["pcb_color"]), colour(&class["schematic_color"])],
        tuning_profile: text(&class["tuning_profile"]),
    }
}

fn by_name(classes: impl Iterator<Item = Class>) -> BTreeMap<String, Class> {
    classes.map(|class| (class.name.clone(), class)).collect()
}

fn net_classes(tally: &mut Tally, pairs: &mut Pairs, board: &str) {
    let dump = pairs.query("net_settings.dump", json!({}));
    let listed = pairs.ask::<_, cmd::NetClassesResponse>(&cmd::GetNetClasses::default()).map(|listed| by_name(listed.net_classes.iter().map(from_message)));
    let dumped = dump.clone().map(|dump| by_name(std::iter::once(&dump["default"]).chain(dump["classes"].as_array().into_iter().flatten()).map(from_query)));
    agree(tally, board, "pair GetNetClasses / net_settings.dump", listed, dumped);

    let get_nets = bc::GetNets { board: Some(pairs.document.clone()), netclass_filter: Vec::new() };
    let nets = pairs.ask::<_, bc::NetsResponse>(&get_nets);
    tally.check(board, "pair setup GetNets", nets.is_ok(), || format!("{:?}", nets.as_ref().err()));
    let Ok(nets) = nets else { return };
    let names: Vec<String> = nets.nets.iter().map(|net| net.name.clone()).collect();
    let for_nets = pairs.ask::<_, bc::NetClassForNetsResponse>(&bc::GetNetClassForNets { net: nets.nets });
    let for_nets = for_nets.map(|answer| answer.classes.iter().map(|(net, class)| (net.clone(), from_message(class))).collect::<BTreeMap<_, _>>());
    let all = pairs.query("net_settings.effective_all", json!({ "nets": names }));
    let all = all.map(|answer| answer["classes"].as_object().into_iter().flatten().map(|(net, class)| (net.clone(), from_query(class))).collect::<BTreeMap<_, _>>());
    agree(tally, board, "pair GetNetClassForNets / net_settings.effective_all", for_nets.clone(), all);
    let each = dump.and_then(|state| {
        names.iter().map(|net| pairs.query("net_settings.effective", json!({ "net": net, "state": state })).map(|class| (net.clone(), from_query(&class)))).collect::<Result<BTreeMap<_, _>, _>>()
    });
    agree(tally, board, "pair GetNetClassForNets / net_settings.effective", for_nets, each);
}

type Boxes = BTreeMap<String, [i64; 4]>;

fn bounding_boxes(tally: &mut Tally, pairs: &mut Pairs, shared: &Arc<Mutex<Option<ApiServer>>>, board: &str) {
    let beziers: Vec<String> = with_server(shared, |api| {
        let held = &api.engine.design().board.as_ref().expect("a board").1;
        held.drawings.iter().filter(|drawing| matches!(drawing, Drawing::Shape(shape) if shape.base.shape == ShapeType::Bezier)).map(|drawing| drawing.uuid().to_string()).collect()
    });
    let get = cmd::GetItems { header: pairs.header(), types: vec![ct::KiCadObjectType::KotPcbShape as i32] };
    let shapes = pairs.ask::<_, cmd::GetItemsResponse>(&get);
    let centres = pairs.ask::<_, bc::KelvinArcCentersResponse>(&bc::KelvinGetArcCenters { header: pairs.header() });
    let (Ok(shapes), Ok(centres)) = (shapes, centres) else {
        tally.check(board, "pair setup shapes and arc centres", false, || "a request failed".to_string());
        return;
    };
    let shapes: Vec<(String, bt::BoardGraphicShape)> = shapes
        .items
        .iter()
        .filter_map(unpack_any::<bt::BoardGraphicShape>)
        .filter_map(|shape| Some((shape.id.as_ref()?.value.clone(), shape)))
        .filter(|(id, _)| !beziers.contains(id))
        .collect();
    if shapes.is_empty() {
        return;
    }
    let ids = shapes.iter().map(|(id, _)| ct::Kiid { value: id.clone() }).collect();
    let get = cmd::GetBoundingBox { header: pairs.header(), items: ids, ..Default::default() };
    let message = pairs.ask::<_, cmd::GetBoundingBoxResponse>(&get).map(|answer| {
        let boxes = answer.items.iter().zip(&answer.boxes).map(|(id, found)| {
            let (position, size) = (found.position.clone().unwrap_or_default(), found.size.clone().unwrap_or_default());
            (id.value.clone(), [position.x_nm, position.y_nm, size.x_nm, size.y_nm])
        });
        boxes.collect::<Boxes>()
    });
    let query = shapes
        .iter()
        .map(|(id, shape)| {
            let data: String = shape.encode_to_vec().iter().map(|byte| format!("{byte:02x}")).collect();
            let mut arguments = json!({ "data": data });
            if let Some(centre) = centres.arcs.iter().find(|arc| arc.id.as_ref().is_some_and(|arc_id| arc_id.value == *id)).and_then(|arc| arc.center.as_ref()) {
                arguments["arc_center"] = json!([centre.x_nm, centre.y_nm]);
            }
            let answer = pairs.query("shape.bounding_box", arguments)?;
            Ok((id.clone(), ["x", "y", "width", "height"].map(|side| i64::from(answer[side].as_i64().unwrap_or_default() as i32))))
        })
        .collect::<Result<Boxes, String>>();
    agree(tally, board, "pair GetBoundingBox / shape.bounding_box", message, query);
}
