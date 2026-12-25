use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use kelvin_api::board::{pack_layer_set, BoardCtx};
use kelvin_api::enums::layer_to_proto;
use kelvin_api::kiapi::board::commands as bc;
use kelvin_api::kiapi::common::commands as cmd;
use kelvin_api::kiapi::common::types as ct;
use kelvin_api::kiapi::common::{ApiResponse, ApiStatusCode};
use kelvin_api::nng::RequestClient;
use kelvin_api::pcb::ItemRef;
use kelvin_api::server::ApiServer;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::layer::{Lset, PcbLayerId, B_CU, F_CU, IN1_CU, USER_1};
use kelvin_engine::pcb::track::BoardTrack;

use super::common_script::{other_board, pcb_document};
use super::{error, ok, request, with_server, Snapshot, Tally};

pub fn run(tally: &mut Tally, client: &mut RequestClient, shared: &Arc<Mutex<Option<ApiServer>>>, name: &str, snapshot: &Snapshot, token: &str) {
    let mut send = |label: &str, bytes: Vec<u8>, expected: ApiResponse| {
        let got = client.request(&bytes).unwrap_or_else(|e| panic!("{name}: {label}: {e}"));
        tally.response(name, label, &got, &expected);
    };
    let document = pcb_document(snapshot);
    let other = other_board(&document);
    selection(&mut send, shared, &document, &other, token);
    layers(&mut send, shared, &document, &other, token);
    appearance(&mut send, token);
}

fn selection(send: &mut impl FnMut(&str, Vec<u8>, ApiResponse), shared: &Arc<Mutex<Option<ApiServer>>>, document: &ct::DocumentSpecifier, other: &ct::DocumentSpecifier, token: &str) {
    let header = |document: &ct::DocumentSpecifier| Some(ct::ItemHeader { document: Some(document.clone()), container: None, field_mask: None });
    let (board, board_uuid) = with_server(shared, |api| (api.engine.design().board.clone().expect("a board").1, api.board_uuid().expect("a board has a handler")));
    let mut seen = BTreeSet::new();
    let mut shared_ids = BTreeSet::new();
    for track in &board.tracks {
        if !seen.insert(track.uuid()) {
            shared_ids.insert(track.uuid());
        }
    }
    let segments: Vec<&BoardTrack> = board.tracks.iter().filter(|track| matches!(track, BoardTrack::Track(segment) if segment.mid.is_none()) && !shared_ids.contains(&track.uuid())).take(3).collect();
    let footprint = board.footprints.iter().find(|footprint| seen.insert(footprint.uuid));
    let ctx = BoardCtx::new(&board, board_uuid);
    let ids = |uuids: Vec<Kiid>| uuids.into_iter().map(|uuid| ct::Kiid { value: uuid.to_string() }).collect::<Vec<_>>();
    let response = |items: Vec<ItemRef>| cmd::SelectionResponse { items: items.into_iter().map(|item| item.pack(&ctx)).collect() };
    let get = |types: Vec<i32>| request(token, &cmd::GetSelection { header: header(document), types });
    let unhandled = |kind: &str| error(token, ApiStatusCode::AsUnhandled, &format!("no handler available for request of type kiapi.common.commands.{kind}"));

    send("GetSelection (empty)", get(Vec::new()), ok(token, &response(Vec::new())));
    send("GetSelection (other board)", request(token, &cmd::GetSelection { header: header(other), types: Vec::new() }), unhandled("GetSelection"));
    send("ClearSelection (other board)", request(token, &cmd::ClearSelection { header: header(other) }), unhandled("ClearSelection"));
    let add = |uuids: Vec<Kiid>| request(token, &cmd::AddToSelection { header: header(document), items: ids(uuids) });
    send("AddToSelection (other board)", request(token, &cmd::AddToSelection { header: header(other), items: Vec::new() }), unhandled("AddToSelection"));
    send(
        "RemoveFromSelection (other board)",
        request(token, &cmd::RemoveFromSelection { header: header(other), items: Vec::new() }),
        unhandled("RemoveFromSelection"),
    );
    send("AddToSelection (unknown id)", add(vec![Kiid::random()]), ok(token, &response(Vec::new())));

    let mut expected: Vec<ItemRef> = segments.iter().map(|track| ItemRef::Track(track)).collect();
    if !expected.is_empty() {
        let uuids: Vec<Kiid> = segments.iter().map(|track| track.uuid()).collect();
        send("AddToSelection (tracks)", add(uuids.clone()), ok(token, &response(expected.clone())));
        send("AddToSelection (again)", add(uuids.clone()), ok(token, &response(expected.clone())));
        send("GetSelection (all)", get(Vec::new()), ok(token, &response(expected.clone())));
        send("GetSelection (tracks)", get(vec![ct::KiCadObjectType::KotPcbTrace as i32]), ok(token, &response(expected.clone())));
        send("GetSelection (no footprints)", get(vec![ct::KiCadObjectType::KotPcbFootprint as i32]), ok(token, &response(Vec::new())));
        send("RemoveFromSelection", request(token, &cmd::RemoveFromSelection { header: header(document), items: ids(vec![uuids[0]]) }), {
            expected.remove(0);
            ok(token, &response(expected.clone()))
        });
        send("RemoveFromSelection (not selected)", request(token, &cmd::RemoveFromSelection { header: header(document), items: ids(vec![uuids[0]]) }), ok(token, &response(expected.clone())));
    }
    if let Some(footprint) = footprint {
        expected.push(ItemRef::Footprint(footprint));
        send("AddToSelection (footprint)", add(vec![footprint.uuid]), ok(token, &response(expected.clone())));
        send("GetSelection (footprints)", get(vec![ct::KiCadObjectType::KotPcbFootprint as i32]), ok(token, &response(vec![ItemRef::Footprint(footprint)])));
        if let Some(pad) = footprint.pads.iter().find(|pad| seen.insert(pad.uuid)) {
            send("AddToSelection (pad of a selected footprint)", add(vec![pad.uuid]), ok(token, &response(expected.clone())));
        }
    }
    send("ClearSelection", request(token, &cmd::ClearSelection { header: header(document) }), ok(token, &()));
    send("GetSelection (cleared)", get(Vec::new()), ok(token, &response(Vec::new())));
}

fn layers(send: &mut impl FnMut(&str, Vec<u8>, ApiResponse), shared: &Arc<Mutex<Option<ApiServer>>>, document: &ct::DocumentSpecifier, other: &ct::DocumentSpecifier, token: &str) {
    let enabled = with_server(shared, |api| api.engine.design().board.as_ref().expect("a board").1.enabled_layers);
    let outside: Option<(PcbLayerId, &str)> = [(IN1_CU, "In1_Cu"), (USER_1, "User_1")].into_iter().find(|(layer, _)| !enabled.contains(*layer));
    let elsewhere = "the requested document other.kicad_pcb is not open";

    send("GetVisibleLayers (other board)", request(token, &bc::GetVisibleLayers { board: Some(other.clone()) }), error(token, ApiStatusCode::AsBadRequest, elsewhere));
    send("SetVisibleLayers (other board)", request(token, &bc::SetVisibleLayers { board: Some(other.clone()), layers: Vec::new() }), error(token, ApiStatusCode::AsBadRequest, elsewhere));
    send("GetActiveLayer (other board)", request(token, &bc::GetActiveLayer { board: Some(other.clone()) }), error(token, ApiStatusCode::AsBadRequest, elsewhere));
    send("SetActiveLayer (other board)", request(token, &bc::SetActiveLayer { board: Some(other.clone()), layer: layer_to_proto(F_CU) }), error(token, ApiStatusCode::AsBadRequest, elsewhere));

    let mut requested: Vec<i32> = vec![layer_to_proto(F_CU)];
    let mut kept = Lset::of(&[F_CU]);
    if let Some((layer, _)) = outside {
        requested.push(layer_to_proto(layer));
    }
    if enabled.contains(B_CU) {
        requested.push(layer_to_proto(B_CU));
        kept.set(B_CU);
    }
    let kept = Lset(kept.0 & enabled.0);
    send("SetVisibleLayers", request(token, &bc::SetVisibleLayers { board: Some(document.clone()), layers: requested }), ok(token, &()));
    send("GetVisibleLayers", request(token, &bc::GetVisibleLayers { board: Some(document.clone()) }), ok(token, &bc::BoardLayers { layers: pack_layer_set(kept) }));
    send("SetVisibleLayers (none)", request(token, &bc::SetVisibleLayers { board: Some(document.clone()), layers: Vec::new() }), ok(token, &()));
    send("GetVisibleLayers (none)", request(token, &bc::GetVisibleLayers { board: Some(document.clone()) }), ok(token, &bc::BoardLayers { layers: Vec::new() }));

    send("SetActiveLayer", request(token, &bc::SetActiveLayer { board: Some(document.clone()), layer: layer_to_proto(F_CU) }), ok(token, &()));
    send("GetActiveLayer", request(token, &bc::GetActiveLayer { board: Some(document.clone()) }), ok(token, &bc::BoardLayerResponse { layer: layer_to_proto(F_CU) }));
    if let Some((layer, enumerator)) = outside {
        let message = format!("Layer {enumerator} is not a valid layer for the given board");
        send("SetActiveLayer (not enabled)", request(token, &bc::SetActiveLayer { board: Some(document.clone()), layer: layer_to_proto(layer) }), error(token, ApiStatusCode::AsBadRequest, &message));
        send("GetActiveLayer (unchanged)", request(token, &bc::GetActiveLayer { board: Some(document.clone()) }), ok(token, &bc::BoardLayerResponse { layer: layer_to_proto(F_CU) }));
    }
}

fn appearance(send: &mut impl FnMut(&str, Vec<u8>, ApiResponse), token: &str) {
    for (label, settings) in [
        (
            "dimmed, all nets, flipped, visible layers",
            bc::BoardEditorAppearanceSettings {
                inactive_layer_display: bc::InactiveLayerDisplayMode::IldmDimmed as i32,
                net_color_display: bc::NetColorDisplayMode::NcdmAll as i32,
                board_flip: bc::BoardFlipMode::BfmFlippedX as i32,
                ratsnest_display: bc::RatsnestDisplayMode::RdmVisibleLayers as i32,
            },
        ),
        (
            "hidden, off, normal, all layers",
            bc::BoardEditorAppearanceSettings {
                inactive_layer_display: bc::InactiveLayerDisplayMode::IldmHidden as i32,
                net_color_display: bc::NetColorDisplayMode::NcdmOff as i32,
                board_flip: bc::BoardFlipMode::BfmNormal as i32,
                ratsnest_display: bc::RatsnestDisplayMode::RdmAllLayers as i32,
            },
        ),
    ] {
        send(&format!("SetBoardEditorAppearanceSettings ({label})"), request(token, &bc::SetBoardEditorAppearanceSettings { settings: Some(settings.clone()) }), ok(token, &()));
        send(&format!("GetBoardEditorAppearanceSettings ({label})"), request(token, &bc::GetBoardEditorAppearanceSettings::default()), ok(token, &settings));
    }
}
