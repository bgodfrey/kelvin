use std::sync::{Arc, Mutex};

use kelvin_api::board::BoardCtx;
use kelvin_api::kiapi::board::commands as bc;
use kelvin_api::kiapi::common::commands as cmd;
use kelvin_api::kiapi::common::types as ct;
use kelvin_api::kiapi::common::ApiResponse;
use kelvin_api::pcb::ItemRef;
use kelvin_api::server::ApiServer;
use kelvin_engine::core::pcb_transform::{flip_footprint_child, FlipContext};
use kelvin_engine::core::Call;
use kelvin_engine::geom::shape::FlipDirection;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::layer::Lset;
use kelvin_engine::pcb::pad::{Pad, RECT_CHAMFER_BOTTOM_LEFT, RECT_CHAMFER_BOTTOM_RIGHT, RECT_CHAMFER_TOP_LEFT, RECT_CHAMFER_TOP_RIGHT};
use kelvin_engine::pcb::padstack::PadstackMode;

use super::{ok, request, with_server};

type Checks = Vec<(&'static str, bool, String)>;

fn flip_message(header: &Option<ct::ItemHeader>, id: Kiid) -> bc::FlipItems {
    bc::FlipItems { header: header.clone(), items: vec![ct::Kiid { value: id.to_string() }], direction: bc::BoardFlipDirection::BfdTopBottom as i32 }
}

fn response(header: &Option<ct::ItemHeader>, item: prost_types::Any) -> bc::FlipItemsResponse {
    bc::FlipItemsResponse {
        header: header.clone(),
        status: ct::ItemRequestStatus::IrsOk as i32,
        flipped_items: vec![bc::ItemFlipResult { status: Some(cmd::ItemStatus { code: cmd::ItemStatusCode::IscOk as i32, error_message: String::new() }), item: Some(item) }],
    }
}

fn symmetric_pad(pad: &Pad) -> bool {
    let stack = &pad.padstack;
    let flat = stack.copper_props.values().all(|props| {
        let shape = &props.shape;
        shape.offset == kelvin_engine::geom::V2::ZERO && shape.trapezoid_delta_size == kelvin_engine::geom::V2::ZERO && props.custom_shapes.is_empty()
    });
    stack.mode == PadstackMode::Normal && flat
}

fn footprint_of(board: &Board, id: Kiid) -> Footprint {
    board.footprints.iter().find(|footprint| footprint.uuid == id).map(|footprint| kelvin_engine::pcb::footprint::Footprint::clone(footprint)).expect("the footprint stays")
}

pub(super) fn run(
    send: &mut impl FnMut(&str, Vec<u8>, ApiResponse),
    shared: &Arc<Mutex<Option<ApiServer>>>,
    header: &Option<ct::ItemHeader>,
    token: &str,
    board_uuid: Kiid,
) -> Checks {
    let live = || with_server(shared, |api| api.engine.design().board.clone().expect("a board").1);
    let mut checks = Checks::new();
    let board = live();
    let context = FlipContext::new(&board);
    let mirrored = |set: Lset| {
        let mut flipped = Lset::EMPTY;
        for layer in set.seq() {
            flipped.set(context.opposites.flip(layer));
        }
        flipped
    };
    if let Some((footprint_id, pad_id)) = board.footprints.iter().find_map(|footprint| footprint.pads.iter().find(|pad| symmetric_pad(pad) && mirrored(mirrored(pad.padstack.layer_set)) == pad.padstack.layer_set).map(|pad| (footprint.uuid, pad.uuid))) {
        let footprint = footprint_of(&board, footprint_id);
        let before = footprint.pads.iter().find(|pad| pad.uuid == pad_id).expect("the pad exists");
        let mut flipped = before.clone();
        flipped.padstack.orientation = (-before.padstack.orientation).normalized();
        for props in flipped.padstack.copper_props.values_mut() {
            let bits = props.shape.chamfered_rect_positions;
            let bit = |mask: i32| bits & mask != 0;
            let mut swapped = 0;
            for (mask, other) in [(RECT_CHAMFER_TOP_LEFT, RECT_CHAMFER_BOTTOM_LEFT), (RECT_CHAMFER_TOP_RIGHT, RECT_CHAMFER_BOTTOM_RIGHT), (RECT_CHAMFER_BOTTOM_LEFT, RECT_CHAMFER_TOP_LEFT), (RECT_CHAMFER_BOTTOM_RIGHT, RECT_CHAMFER_TOP_RIGHT)] {
                if bit(other) {
                    swapped |= mask;
                }
            }
            props.shape.chamfered_rect_positions = swapped;
        }
        std::mem::swap(&mut flipped.padstack.front_mask, &mut flipped.padstack.back_mask);
        std::mem::swap(&mut flipped.padstack.front_covering, &mut flipped.padstack.back_covering);
        std::mem::swap(&mut flipped.padstack.front_plugging, &mut flipped.padstack.back_plugging);
        std::mem::swap(&mut flipped.padstack.solder_mask_margin, &mut flipped.padstack.back_solder_mask_margin);
        std::mem::swap(&mut flipped.padstack.solder_paste_margin, &mut flipped.padstack.back_solder_paste_margin);
        std::mem::swap(&mut flipped.padstack.solder_paste_margin_ratio, &mut flipped.padstack.back_solder_paste_margin_ratio);
        std::mem::swap(&mut flipped.padstack.front_post_machining, &mut flipped.padstack.back_post_machining);
        flipped.padstack.layer_set = mirrored(before.padstack.layer_set);
        for drill in [&mut flipped.padstack.drill, &mut flipped.padstack.secondary_drill, &mut flipped.padstack.tertiary_drill] {
            drill.start = context.opposites.flip(drill.start);
            drill.end = context.opposites.flip(drill.end);
        }
        let mut expected_footprint = footprint.clone();
        for pad in &mut expected_footprint.pads {
            if pad.uuid == pad_id {
                *pad = flipped.clone();
            }
        }
        let ctx = BoardCtx::new(&board, board_uuid);
        let message = flip_message(header, pad_id);
        send("FlipItems (pad of a footprint)", request(token, &message), ok(token, &response(header, ItemRef::Pad(&flipped, &expected_footprint).pack(&ctx))));
        let stored = live().footprints.iter().find(|candidate| candidate.uuid == footprint_id).and_then(|candidate| candidate.pads.iter().find(|pad| pad.uuid == pad_id).cloned());
        checks.push(("FlipItems (stored pad)", stored.as_ref().is_some_and(|stored| stored.pos == before.pos && format!("{stored:?}") == format!("{flipped:?}")), format!("stored {stored:?}, expected {flipped:?}")));
        let board = live();
        let ctx = BoardCtx::new(&board, board_uuid);
        let back_footprint = footprint_of(&board, footprint_id);
        send("FlipItems (pad back)", request(token, &message), ok(token, &response(header, ItemRef::Pad(&before, &footprint_with(&back_footprint, &before)).pack(&ctx))));
        let restored = live().footprints.iter().find(|candidate| candidate.uuid == footprint_id).and_then(|candidate| candidate.pads.iter().find(|pad| pad.uuid == pad_id).cloned());
        checks.push(("FlipItems (restored pad)", restored.as_ref().is_some_and(|restored| format!("{restored:?}") == format!("{before:?}")), format!("stored {restored:?}, expected {before:?}")));
    }
    let board = live();
    if let Some((footprint_id, field_id)) = board.footprints.iter().find_map(|footprint| footprint.fields.first().map(|field| (footprint.uuid, field.text.uuid))) {
        let footprint = footprint_of(&board, footprint_id);
        let before = footprint.fields.iter().find(|field| field.text.uuid == field_id).expect("the field exists");
        let mut after = footprint.clone();
        flip_footprint_child(&mut after, field_id, FlipDirection::TopBottom, &context);
        let flipped = after.fields.iter().find(|field| field.text.uuid == field_id).expect("the field stays");
        let ctx = BoardCtx::new(&board, board_uuid);
        let message = flip_message(header, field_id);
        send("FlipItems (field of a footprint)", request(token, &message), ok(token, &response(header, ItemRef::Field(&flipped, &after).pack(&ctx))));
        let stored = live().footprints.iter().find(|candidate| candidate.uuid == footprint_id).and_then(|candidate| candidate.fields.iter().find(|field| field.text.uuid == field_id).cloned());
        let opposite = context.opposites.flip(before.text.layer);
        let stays = stored.as_ref().is_some_and(|stored| stored.text.base.pos == before.text.base.pos && stored.text.layer == opposite && stored.text.base.mirrored != before.text.base.mirrored);
        checks.push(("FlipItems (stored field)", stays, format!("stored {stored:?}, before {before:?}")));
        let board = live();
        let ctx = BoardCtx::new(&board, board_uuid);
        let back_footprint = footprint_of(&board, footprint_id);
        send("FlipItems (field back)", request(token, &message), ok(token, &response(header, ItemRef::Field(&before, &footprint_with_field(&back_footprint, &before)).pack(&ctx))));
        let restored = live().footprints.iter().find(|candidate| candidate.uuid == footprint_id).and_then(|candidate| candidate.fields.iter().find(|field| field.text.uuid == field_id).cloned());
        checks.push(("FlipItems (restored field)", restored.as_ref().is_some_and(|restored| format!("{restored:?}") == format!("{before:?}")), format!("stored {restored:?}, expected {before:?}")));
    }
    let board = live();
    let mut made = false;
    let group = board.groups.iter().find(|group| group.members.len() >= 2).map(|group| group.uuid).or_else(|| {
        let ids: Vec<String> = board.tracks.iter().map(kelvin_engine::pcb::track::BoardTrack::uuid).filter(|id| board.groups.iter().all(|group| !group.members.contains(id))).take(2).map(|id| id.to_string()).collect();
        if ids.len() < 2 {
            return None;
        }
        let mut guard = shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let api = guard.as_mut().expect("a server is set");
        api.engine.apply_batch(&[Call { command: "board_item.group".into(), args: serde_json::json!({ "ids": ids }) }]).ok()?;
        made = true;
        api.engine.design().board.as_ref().and_then(|(_, board)| board.groups.last().map(|group| group.uuid))
    });
    if let Some(group_id) = group {
        let members = |board: &Board| format!("{:?}{:?}{:?}{:?}", board.footprints, board.tracks, board.drawings, board.zones.iter().filter(|zone| !zone.is_teardrop_area()).collect::<Vec<_>>());
        let board = live();
        let before = members(&board);
        let found = board.groups.iter().find(|group| group.uuid == group_id).expect("the group exists");
        let ctx = BoardCtx::new(&board, board_uuid);
        let message = flip_message(header, group_id);
        send("FlipItems (group)", request(token, &message), ok(token, &response(header, ItemRef::Group(&found, None).pack(&ctx))));
        let flipped = members(&live());
        checks.push(("FlipItems (group members move)", flipped != before, "the members of the group did not change".to_owned()));
        let board = live();
        let ctx = BoardCtx::new(&board, board_uuid);
        send("FlipItems (group back)", request(token, &message), ok(token, &response(header, ItemRef::Group(&found, None).pack(&ctx))));
        let restored = members(&live());
        checks.push(("FlipItems (group restored)", restored == before, "two flips about the same centre did not restore the members".to_owned()));
        if made {
            let mut guard = shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.as_mut().expect("a server is set").engine.undo();
        }
    }
    checks
}

fn footprint_with(footprint: &Footprint, pad: &Pad) -> Footprint {
    let mut footprint = footprint.clone();
    for candidate in &mut footprint.pads {
        if candidate.uuid == pad.uuid {
            *candidate = pad.clone();
        }
    }
    footprint
}

fn footprint_with_field(footprint: &Footprint, field: &kelvin_engine::pcb::text::Field) -> Footprint {
    let mut footprint = footprint.clone();
    for candidate in &mut footprint.fields {
        if candidate.text.uuid == field.text.uuid {
            *candidate = field.clone();
        }
    }
    footprint
}
