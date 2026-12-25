use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use kelvin_api::board::pack_layer_set;
use kelvin_api::enums::layer_to_proto;
use kelvin_api::kiapi::board::commands as bc;
use kelvin_api::kiapi::common::commands as cmd;
use kelvin_api::kiapi::common::types as ct;
use kelvin_api::kiapi::common::{ApiResponse, ApiStatusCode};
use kelvin_api::nng::RequestClient;
use kelvin_api::server::ApiServer;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::layer::{Lset, PcbLayerId, B_CRTYD, EDGE_CUTS, F_CRTYD, F_CU, MARGIN, RESCUE};
use prost::Message;

use super::common_script::{other_board, pcb_document};
use super::{error, ok, request, with_server, Snapshot, Tally};

const MANDATORY: [PcbLayerId; 4] = [F_CRTYD, B_CRTYD, EDGE_CUTS, MARGIN];

fn sanitized(requested: Lset, copper_layers: i32) -> Lset {
    let mut enabled = requested.or(Lset::of(&MANDATORY));
    enabled = enabled.without(Lset::all_cu());
    enabled.or(Lset::all_cu_mask(copper_layers))
}

fn proto(set: Lset) -> Vec<i32> {
    set.seq().into_iter().map(layer_to_proto).collect()
}

struct Gate<'a> {
    tally: &'a mut Tally,
    client: &'a mut RequestClient,
    name: &'a str,
}

impl Gate<'_> {
    fn raw(&mut self, label: &str, bytes: Vec<u8>) -> Vec<u8> {
        self.client.request(&bytes).unwrap_or_else(|e| panic!("{}: {label}: {e}", self.name))
    }

    fn send(&mut self, label: &str, bytes: Vec<u8>, expected: ApiResponse) {
        let got = self.raw(label, bytes);
        self.tally.response(self.name, label, &got, &expected);
    }
}

pub fn run(tally: &mut Tally, client: &mut RequestClient, shared: &Arc<Mutex<Option<ApiServer>>>, name: &str, snapshot: &Snapshot, token: &str) {
    let mut gate = Gate { tally, client, name };
    let document = pcb_document(snapshot);
    let other = other_board(&document);
    let (enabled0, count0) = with_server(shared, |api| {
        let board = &api.engine.design().board.as_ref().expect("a board").1;
        (board.enabled_layers, board.copper_layer_count)
    });
    let set = |layers: Lset, count: u32| request(token, &bc::SetBoardEnabledLayers { board: Some(document.clone()), copper_layer_count: count, layers: proto(layers) });
    let get = || request(token, &bc::GetBoardEnabledLayers { board: Some(document.clone()) });
    let get_visible = || request(token, &bc::GetVisibleLayers { board: Some(document.clone()) });
    let response = |layers: Lset, count: i32| bc::BoardEnabledLayersResponse { copper_layer_count: count as u32, layers: pack_layer_set(layers) };
    let reported = |layers: Lset, count: i32| {
        let mut shown = layers;
        shown.reset(RESCUE);
        bc::BoardEnabledLayersResponse { copper_layer_count: count as u32, layers: pack_layer_set(shown.or(Lset::all_cu_mask(count))) }
    };
    let elsewhere = error(token, ApiStatusCode::AsBadRequest, "the requested document other.kicad_pcb is not open");

    gate.send("SetBoardEnabledLayers (other board)", request(token, &bc::SetBoardEnabledLayers { board: Some(other), copper_layer_count: 2, layers: Vec::new() }), elsewhere);
    gate.send("SetBoardEnabledLayers (odd count)", set(Lset::EMPTY, 3), error(token, ApiStatusCode::AsBadRequest, "copper_layer_count must be an even number"));
    gate.send("SetBoardEnabledLayers (too many)", set(Lset::EMPTY, 34), error(token, ApiStatusCode::AsBadRequest, "copper_layer_count must be below %d"));
    if count0 < 2 || count0 % 2 != 0 || count0 > 30 {
        return;
    }

    let non_copper = enabled0.without(Lset::all_cu()).without(Lset::of(&[RESCUE]));
    let mut visible = Lset::of(&[F_CU]);
    gate.send("SetVisibleLayers", request(token, &bc::SetVisibleLayers { board: Some(document.clone()), layers: vec![layer_to_proto(F_CU)] }), ok(token, &()));

    let mut state = sanitized(non_copper, count0);
    visible = visible.or(enabled0.without(state).or(state.without(enabled0)));
    gate.send("SetBoardEnabledLayers (the layers of the board)", set(non_copper, count0 as u32), ok(token, &response(state, count0)));
    gate.send("GetBoardEnabledLayers (same layers)", get(), ok(token, &reported(state, count0)));
    gate.send("GetVisibleLayers (same layers)", get_visible(), ok(token, &bc::BoardLayers { layers: pack_layer_set(visible) }));

    let free = (1..=9).filter_map(|n| PcbLayerId::name_to_layer(&format!("User.{n}"))).find(|layer| !state.contains(*layer));
    if let Some(layer) = free {
        let mut wanted = non_copper;
        wanted.set(layer);
        state = sanitized(wanted, count0);
        visible.set(layer);
        gate.send("SetBoardEnabledLayers (one more user layer)", set(wanted, count0 as u32), ok(token, &response(state, count0)));
        gate.send("GetBoardEnabledLayers (one more user layer)", get(), ok(token, &reported(state, count0)));
        gate.send("GetVisibleLayers (one more user layer)", get_visible(), ok(token, &bc::BoardLayers { layers: pack_layer_set(visible) }));
        state = sanitized(non_copper, count0);
        gate.send("SetBoardEnabledLayers (user layer removed)", set(non_copper, count0 as u32), ok(token, &response(state, count0)));
        gate.send("GetVisibleLayers (user layer removed)", get_visible(), ok(token, &bc::BoardLayers { layers: pack_layer_set(visible) }));
    }

    let more = count0 + 2;
    let wider = sanitized(non_copper, more);
    gate.send("SetBoardEnabledLayers (two more copper layers)", set(non_copper, more as u32), ok(token, &response(wider, more)));
    gate.send("GetBoardEnabledLayers (two more copper layers)", get(), ok(token, &reported(wider, more)));
    let back = sanitized(non_copper, count0);
    gate.send("SetBoardEnabledLayers (copper layers back)", set(non_copper, count0 as u32), ok(token, &response(back, count0)));
    gate.send("GetBoardEnabledLayers (copper layers back)", get(), ok(token, &reported(back, count0)));

    removal(&mut gate, shared, &document, token, non_copper, count0);
}

fn removal(gate: &mut Gate, shared: &Arc<Mutex<Option<ApiServer>>>, document: &ct::DocumentSpecifier, token: &str, non_copper: Lset, count: i32) {
    let target = with_server(shared, |api| {
        let board = &api.engine.design().board.as_ref().expect("a board").1;
        let (front, back) = (board.design.tent_vias_front, board.design.tent_vias_back);
        non_copper.seq().into_iter().filter(|layer| !MANDATORY.contains(layer)).find(|&layer| {
            board.drawings.iter().any(|drawing| drawing.layer_set() == Lset::of(&[layer]))
                && !board.zones.iter().any(|zone| zone.layers.contains(layer))
                && !board.tracks.iter().any(|track| track.layer_set(board.copper_layer_count, front, back).contains(layer))
        })
    });
    let Some(layer) = target else { return };
    eprintln!("{}: removing the layer {} with its items", gate.name, layer.name());
    let (kept, doomed): (BTreeSet<Kiid>, Vec<Kiid>) = with_server(shared, |api| {
        let board = &api.engine.design().board.as_ref().expect("a board").1;
        let (mut kept, mut doomed) = (BTreeSet::new(), Vec::new());
        for drawing in &board.drawings {
            if drawing.layer_set() == Lset::of(&[layer]) {
                doomed.push(drawing.uuid());
            } else {
                kept.insert(drawing.uuid());
            }
        }
        (kept, doomed)
    });
    let header = Some(ct::ItemHeader { document: Some(document.clone()), container: None, field_mask: None });
    let Some(first) = doomed.first() else { return };
    let select = request(token, &cmd::AddToSelection { header: header.clone(), items: vec![ct::Kiid { value: first.to_string() }] });
    gate.raw("AddToSelection (before removing a layer)", select);
    let get_selection = request(token, &cmd::GetSelection { header, types: Vec::new() });
    let empty = ok(token, &cmd::SelectionResponse { items: Vec::new() }).encode_to_vec();
    let before = gate.raw("GetSelection (before removing a layer)", get_selection.clone());
    gate.tally.check(gate.name, "GetSelection (an item is selected)", before != empty, || "the selection is empty".to_string());

    let remaining = non_copper.without(Lset::of(&[layer]));
    let expected = bc::BoardEnabledLayersResponse { copper_layer_count: count as u32, layers: pack_layer_set(sanitized(remaining, count)) };
    let removing = request(token, &bc::SetBoardEnabledLayers { board: Some(document.clone()), copper_layer_count: count as u32, layers: proto(remaining) });
    gate.send("SetBoardEnabledLayers (a layer with items removed)", removing, ok(token, &expected));
    gate.send("GetSelection (cleared by the removal)", get_selection, ok(token, &cmd::SelectionResponse { items: Vec::new() }));

    let left: BTreeSet<Kiid> = with_server(shared, |api| api.engine.design().board.as_ref().expect("a board").1.drawings.iter().map(|drawing| drawing.uuid()).collect());
    gate.tally.check(gate.name, "the drawings after removing a layer", left == kept, || format!("{} drawings left, expected {}", left.len(), kept.len()));
}
