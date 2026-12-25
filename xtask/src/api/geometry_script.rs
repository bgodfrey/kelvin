use std::collections::BTreeSet;

use kelvin_api::enums::layer_to_proto;
use kelvin_api::kiapi::board::commands as bc;
use kelvin_api::kiapi::common::commands as cmd;
use kelvin_api::kiapi::common::types as ct;
use kelvin_api::kiapi::common::{ApiResponse, ApiStatusCode};
use kelvin_api::nng::RequestClient;
use kelvin_api::utils::{pack_box2, pack_poly_line};
use kelvin_engine::core::Engine;
use kelvin_engine::geom::shape::ErrorLoc;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::design_settings::BoardDesignSettings;
use kelvin_engine::pcb::drc::geometry::flash_layer;
use kelvin_engine::pcb::expr::item::ItemId;
use kelvin_engine::pcb::expr::ExprBoard;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::{B_CU, F_CU, F_MASK, IN1_CU};
use kelvin_engine::pcb::net_settings::NetSettings;
use kelvin_engine::pcb::polyline::file_poly;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::properties::ItemRef;

use super::common_script::other_board;
use super::{error, ok, request, Snapshot, Tally};

const TRACKS_CHECKED: usize = 200;
const FOOTPRINTS_CHECKED: usize = 20;

fn uuid_of(uuid: Kiid) -> ct::Kiid {
    ct::Kiid { value: uuid.to_string() }
}

pub fn expectations(engine: &Engine, snapshot: &Snapshot, token: &str) -> Vec<(String, Vec<u8>, ApiResponse)> {
    let board = &snapshot.board;
    let file = engine.project.as_ref().map(|project| &project.file);
    let settings = BoardDesignSettings::load(file, board);
    let net_settings = NetSettings::load(file, &board.legacy);
    let Some(connectivity) = engine.design().connectivity() else { return Vec::new() };
    let expr = ExprBoard::new(board, &settings, &net_settings, connectivity);
    let document = ct::DocumentSpecifier {
        r#type: ct::DocumentType::DoctypePcb as i32,
        project: None,
        identifier: Some(ct::document_specifier::Identifier::BoardFilename(snapshot.path.file_name().expect("a board file").to_string_lossy().into_owned())),
    };
    let header = Some(ct::ItemHeader { document: Some(document.clone()), container: None, field_mask: None });
    let shared: BTreeSet<Kiid> = {
        let mut seen = BTreeSet::new();
        let mut shared = BTreeSet::new();
        let all = board
            .tracks
            .iter()
            .map(BoardTrack::uuid)
            .chain(board.footprints.iter().flat_map(|footprint| std::iter::once(footprint.uuid).chain(footprint.pads.iter().map(|pad| pad.uuid))));
        for uuid in all {
            if !seen.insert(uuid) {
                shared.insert(uuid);
            }
        }
        shared
    };
    let mut out = Vec::new();

    let tracks: Vec<&BoardTrack> = board.tracks.iter().filter(|track| !shared.contains(&track.uuid())).take(TRACKS_CHECKED).collect();
    let track_boxes = tracks.iter().map(|track| match track {
        BoardTrack::Track(track) => track.bounding_box(board),
        BoardTrack::Via(via) => via.bounding_box(),
    });
    let mut items: Vec<ct::Kiid> = tracks.iter().map(|track| uuid_of(track.uuid())).collect();
    let mut boxes: Vec<ct::Box2> = track_boxes.map(|bbox| pack_box2(bbox.position(), V2::new(bbox.size().x as i32, bbox.size().y as i32))).collect();
    let mut with_missing = items.clone();
    with_missing.push(uuid_of(Kiid::random()));
    let get = cmd::GetBoundingBox { header: header.clone(), items: with_missing, mode: cmd::BoundingBoxMode::BbmItemOnly as i32 };
    let expected = cmd::GetBoundingBoxResponse { items: items.clone(), boxes: boxes.clone() };
    out.push(("GetBoundingBox (tracks and vias)".to_string(), request(token, &get), ok(token, &expected)));

    let mut pad_ids = Vec::new();
    let mut footprint_ids = Vec::new();
    for (index, footprint) in board.footprints.iter().enumerate().take(FOOTPRINTS_CHECKED) {
        if shared.contains(&footprint.uuid) {
            continue;
        }
        footprint_ids.push((index, footprint.uuid));
        pad_ids.extend(footprint.pads.iter().filter(|pad| !shared.contains(&pad.uuid)).map(|pad| pad.uuid));
    }
    for (label, mode, include_text) in [("item only", cmd::BoundingBoxMode::BbmItemOnly, false), ("item and child text", cmd::BoundingBoxMode::BbmItemAndChildText, true)] {
        items.clear();
        boxes.clear();
        for &(index, uuid) in &footprint_ids {
            let bbox = expr.footprint_bbox(index, include_text);
            items.push(uuid_of(uuid));
            boxes.push(pack_box2(bbox.position(), V2::new(bbox.size().x as i32, bbox.size().y as i32)));
        }
        let get = cmd::GetBoundingBox { header: header.clone(), items: items.clone(), mode: mode as i32 };
        let expected = cmd::GetBoundingBoxResponse { items: items.clone(), boxes: boxes.clone() };
        out.push((format!("GetBoundingBox (footprints, {label})"), request(token, &get), ok(token, &expected)));
    }
    let other = other_board(&document);
    let get_other = cmd::GetBoundingBox { header: Some(ct::ItemHeader { document: Some(other.clone()), container: None, field_mask: None }), items: items.clone(), mode: 0 };
    out.push(("GetBoundingBox (other board)".to_string(), request(token, &get_other), error(token, ApiStatusCode::AsUnhandled, "no handler available for request of type kiapi.common.commands.GetBoundingBox")));

    let layer_proto = layer_to_proto(F_CU);
    let pads: Vec<Kiid> = pad_ids.clone();
    let pad_request = bc::GetPadShapeAsPolygon { board: Some(document.clone()), pads: pads.iter().map(|uuid| uuid_of(*uuid)).chain(std::iter::once(uuid_of(Kiid::random()))).collect(), layer: layer_proto };
    let mut response = bc::PadShapeAsPolygonResponse::default();
    for uuid in &pads {
        let Some(ItemId::Pad { footprint, pad }) = expr.item_by_uuid(uuid) else { continue };
        let pad = &board.footprints[footprint as usize].pads[pad as usize];
        let mut poly = ShapePolySet::default();
        let effective = pad.padstack.effective_layer_for(F_CU);
        pad.transform_shape_to_polygon(&mut poly, effective, 0, settings.max_error, ErrorLoc::Inside, settings.max_error);
        let outline = file_poly(&poly).into_iter().next().and_then(|polygon| polygon.into_iter().next()).unwrap_or_default();
        response.pads.push(uuid_of(*uuid));
        response.polygons.push(ct::PolygonWithHoles { outline: Some(pack_poly_line(&outline)), holes: Vec::new() });
    }
    out.push(("GetPadShapeAsPolygon".to_string(), request(token, &pad_request), ok(token, &response)));
    let pad_other = bc::GetPadShapeAsPolygon { board: Some(other.clone()), pads: Vec::new(), layer: layer_proto };
    out.push(("GetPadShapeAsPolygon (other board)".to_string(), request(token, &pad_other), error(token, ApiStatusCode::AsBadRequest, "the requested document other.kicad_pcb is not open")));

    let hit = |item: Kiid, position: V2, tolerance: i32| cmd::HitTest {
        header: header.clone(),
        id: Some(uuid_of(item)),
        position: Some(ct::Vector2 { x_nm: i64::from(position.x), y_nm: i64::from(position.y) }),
        tolerance,
    };
    let verdict = |hit: bool| cmd::HitTestResponse { result: if hit { cmd::HitTestResult::HtrHit } else { cmd::HitTestResult::HtrNoHit } as i32 };
    let far = V2::new(1_900_000_000, 1_900_000_000);
    for track in &tracks {
        let on_track = match track {
            BoardTrack::Track(segment) => segment.mid.unwrap_or_else(|| V2::new((segment.start.x + segment.end.x) / 2, (segment.start.y + segment.end.y) / 2)),
            BoardTrack::Via(via) => via.pos,
        };
        out.push(("HitTest (on a track or via)".to_string(), request(token, &hit(track.uuid(), on_track, 0)), ok(token, &verdict(true))));
        out.push(("HitTest (far from a track or via)".to_string(), request(token, &hit(track.uuid(), far, 0)), ok(token, &verdict(false))));
    }
    for uuid in pad_ids.iter().take(40) {
        let Some(ItemId::Pad { footprint, pad }) = expr.item_by_uuid(uuid) else { continue };
        let pad = &board.footprints[footprint as usize].pads[pad as usize];
        let reach = pad.bounding_radius(settings.max_error);
        out.push(("HitTest (a pad within its radius)".to_string(), request(token, &hit(*uuid, pad.pos, reach)), ok(token, &verdict(true))));
        out.push(("HitTest (far from a pad)".to_string(), request(token, &hit(*uuid, far, 0)), ok(token, &verdict(false))));
    }
    for &(index, uuid) in footprint_ids.iter().take(10) {
        let centre = expr.footprint_bbox(index, false).centre();
        out.push(("HitTest (centre of a footprint)".to_string(), request(token, &hit(uuid, centre, 0)), ok(token, &verdict(true))));
        out.push(("HitTest (far from a footprint)".to_string(), request(token, &hit(uuid, far, 0)), ok(token, &verdict(false))));
    }
    for zone in board.zones.iter().filter(|zone| !shared.contains(&zone.uuid)).take(5) {
        out.push(("HitTest (far from a zone)".to_string(), request(token, &hit(zone.uuid, far, 0)), ok(token, &verdict(false))));
    }
    for drawing in board.drawings.iter().filter(|drawing| !shared.contains(&drawing.uuid())).take(20) {
        let Drawing::Dimension(dimension) = drawing else { continue };
        out.push(("HitTest (the text of a dimension)".to_string(), request(token, &hit(drawing.uuid(), dimension.text.base.pos, 0)), ok(token, &verdict(true))));
        out.push(("HitTest (far from a dimension)".to_string(), request(token, &hit(drawing.uuid(), far, 0)), ok(token, &verdict(false))));
    }
    for group in board.groups.iter().filter(|group| !shared.contains(&group.uuid)).take(5) {
        out.push(("HitTest (a group is never hit)".to_string(), request(token, &hit(group.uuid, V2::new(0, 0), 1_000_000_000)), ok(token, &verdict(false))));
    }
    for generator in board.generators.iter().filter(|generator| !shared.contains(&generator.uuid)).take(5) {
        let Some(BoardTrack::Track(member)) = generator.members.first().and_then(|first| board.tracks.iter().find(|track| track.uuid() == *first)) else { continue };
        let middle = member.mid.unwrap_or_else(|| V2::new((member.start.x + member.end.x) / 2, (member.start.y + member.end.y) / 2));
        out.push(("HitTest (the middle of a member of a tuning pattern)".to_string(), request(token, &hit(generator.uuid, middle, 0)), ok(token, &verdict(true))));
        out.push(("HitTest (far from a tuning pattern)".to_string(), request(token, &hit(generator.uuid, far, 0)), ok(token, &verdict(false))));
    }
    out.push((
        "HitTest (unknown id)".to_string(),
        request(token, &hit(Kiid::random(), V2::new(0, 0), 0)),
        error(token, ApiStatusCode::AsBadRequest, "the requested item ID is not present in the given document"),
    ));
    let elsewhere = cmd::HitTest { header: Some(ct::ItemHeader { document: Some(other.clone()), container: None, field_mask: None }), ..hit(Kiid::random(), V2::new(0, 0), 0) };
    out.push(("HitTest (other board)".to_string(), request(token, &elsewhere), error(token, ApiStatusCode::AsUnhandled, "no handler available for request of type kiapi.common.commands.HitTest")));

    let layers = [F_CU, IN1_CU, B_CU, F_MASK];
    let mut entry_items: Vec<Kiid> = pad_ids.iter().copied().take(100).collect();
    entry_items.extend(board.tracks.iter().filter(|track| matches!(track, BoardTrack::Via(_)) && !shared.contains(&track.uuid())).map(BoardTrack::uuid).take(100));
    let presence_request = bc::CheckPadstackPresenceOnLayers {
        board: Some(document.clone()),
        items: entry_items.iter().map(|uuid| uuid_of(*uuid)).collect(),
        layers: layers.iter().map(|layer| layer_to_proto(*layer)).collect(),
    };
    let mut sorted_layers: Vec<_> = layers.to_vec();
    sorted_layers.sort_by_key(|layer| layer.0);
    let mut entries = Vec::new();
    for uuid in &entry_items {
        let Some(item) = expr.item_by_uuid(uuid) else { continue };
        if !matches!(item.view(board), ItemRef::Pad(_) | ItemRef::Via(_)) {
            continue;
        }
        for layer in &sorted_layers {
            let presence = if flash_layer(&expr, item, *layer) { bc::PadstackPresence::PspPresent } else { bc::PadstackPresence::PspNotPresent };
            entries.push(bc::PadstackPresenceEntry { item: Some(uuid_of(*uuid)), layer: layer_to_proto(*layer), presence: presence as i32 });
        }
    }
    out.push(("CheckPadstackPresenceOnLayers".to_string(), request(token, &presence_request), ok(token, &bc::PadstackPresenceResponse { entries })));
    out
}

pub fn send(tally: &mut Tally, client: &mut RequestClient, name: &str, expectations: Vec<(String, Vec<u8>, ApiResponse)>) {
    for (label, bytes, expected) in expectations {
        let got = client.request(&bytes).unwrap_or_else(|e| panic!("{name}: {label}: {e}"));
        tally.response(name, &label, &got, &expected);
    }
}
