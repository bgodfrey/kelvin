// Port of KiCad 10.0.8 pcbnew/api/api_handler_pcb.cpp (handleFlipItems) and FromProtoEnum of
// common/api/api_enums.cpp (BoardFlipDirection).

use kelvin_engine::core::pcb_item::{self, BoardItem};
use kelvin_engine::core::pcb_transform::{flip_footprint_child, flip_item, normalize_item, refusal, FlipContext};
use kelvin_engine::core::{DocId, Engine, Item};
use kelvin_engine::geom::shape::FlipDirection;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::footprint::Footprint;
use serde_json::json;
use std::collections::BTreeMap;

use super::commit::{call, item_status};
use super::geometry::with_expr_board;
use super::items::ItemResolver;
use super::move_items::stage_replacement;
use super::{board, ItemRef, PcbHandler};
use crate::board::BoardCtx;
use crate::kiapi::board::commands as bc;
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::{ApiResponseStatus, ApiStatusCode};
use crate::server::{status, unhandled};

pub(super) fn item_ref(item: &BoardItem) -> ItemRef<'_> {
    match item {
        BoardItem::Footprint(footprint) => ItemRef::Footprint(footprint),
        BoardItem::Drawing(drawing) => ItemRef::Drawing(drawing, None),
        BoardItem::Track(track) => ItemRef::Track(track),
        BoardItem::Zone(zone) => ItemRef::Zone(zone, None),
        BoardItem::Point(point) => ItemRef::Point(point, None),
        BoardItem::Group(group) => ItemRef::Group(group, None),
        BoardItem::Generator(generator) => ItemRef::Generator(generator),
    }
}

fn child_ref(footprint: &Footprint, id: Kiid) -> Option<ItemRef<'_>> {
    footprint
        .pads
        .iter()
        .find(|pad| pad.uuid == id)
        .map(|pad| ItemRef::Pad(pad, footprint))
        .or_else(|| footprint.fields.iter().find(|field| field.text.uuid == id).map(|field| ItemRef::Field(field, footprint)))
        .or_else(|| footprint.drawings.iter().find(|drawing| drawing.uuid() == id).map(|drawing| ItemRef::Drawing(drawing, Some(footprint))))
        .or_else(|| footprint.zones.iter().find(|zone| zone.uuid == id).map(|zone| ItemRef::Zone(zone, Some(footprint))))
        .or_else(|| footprint.points.iter().find(|point| point.uuid == id).map(|point| ItemRef::Point(point, Some(footprint))))
}

pub(super) fn unported(what: &str) -> ApiResponseStatus {
    status(ApiStatusCode::AsUnimplemented, format!("Kelvin cannot flip {what} yet"))
}

impl PcbHandler {
    pub(super) fn handle_flip_items(&mut self, engine: &mut Engine, connection: u64, client: &str, request: &bc::FlipItems) -> Result<bc::FlipItemsResponse, ApiResponseStatus> {
        if Self::validate_item_header_document(engine, request.header.as_ref()).is_err() {
            return Err(unhandled());
        }
        let direction = match request.direction() {
            bc::BoardFlipDirection::BfdLeftRight => FlipDirection::LeftRight,
            bc::BoardFlipDirection::BfdUnknown | bc::BoardFlipDirection::BfdTopBottom => FlipDirection::TopBottom,
        };
        let mut response = bc::FlipItemsResponse { header: request.header.clone(), status: ct::ItemRequestStatus::IrsOk as i32, flipped_items: Vec::new() };
        let mut flips: Vec<BoardItem> = Vec::new();
        let mut group_calls: Vec<kelvin_engine::core::Call> = Vec::new();
        let mut parents: BTreeMap<Kiid, Footprint> = BTreeMap::new();
        let direction_name = if direction == FlipDirection::LeftRight { "left_right" } else { "top_bottom" };
        {
            let (_, board) = board(engine)?;
            let resolver = ItemResolver::new(board, self.board_uuid, request.items.len());
            let context = FlipContext::new(board);
            let ctx = BoardCtx::new(board, self.board_uuid);
            for id in &request.items {
                let uuid = Kiid::parse(&id.value);
                let Some(found) = uuid.and_then(|uuid| resolver.resolve(uuid)) else {
                    let message = format!("an item with UUID {} does not exist", id.value);
                    response.flipped_items.push(bc::ItemFlipResult { status: Some(item_status(cmd::ItemStatusCode::IscNonexistent, message)), item: None });
                    continue;
                };
                let uuid = uuid.expect("a resolved item has a parsed id");
                let parent = match found {
                    ItemRef::Footprint(_) | ItemRef::Track(_) | ItemRef::Drawing(_, None) | ItemRef::Zone(_, None) | ItemRef::Point(_, None) => None,
                    ItemRef::Board => return Err(unported("the board")),
                    ItemRef::Group(_, Some(_)) => return Err(unported("a group inside a footprint")),
                    ItemRef::Generator(_) | ItemRef::Group(_, None) => {
                        let centre = with_expr_board(engine, |expr, _| expr.item_by_uuid(&uuid).map(|item| expr.bounding_box(item).centre()))?
                            .ok_or_else(|| unported("a group without a position"))?;
                        group_calls.push(call("board_item.flip", json!({ "ids": [uuid.to_string()], "direction": direction_name, "center": [centre.x, centre.y] })));
                        response.flipped_items.push(bc::ItemFlipResult { status: Some(item_status(cmd::ItemStatusCode::IscOk, "")), item: Some(found.pack(&ctx)) });
                        continue;
                    }
                    ItemRef::Pad(_, parent) | ItemRef::Field(_, parent) | ItemRef::Drawing(_, Some(parent)) | ItemRef::Zone(_, Some(parent)) | ItemRef::Point(_, Some(parent)) => {
                        if let ItemRef::Drawing(drawing, Some(_)) = found {
                            if let Some(reason) = refusal(&BoardItem::Drawing(drawing.clone()), None) {
                                return Err(unported(&reason));
                            }
                        }
                        Some(parent.uuid)
                    }
                };
                if let Some(parent) = parent {
                    let mut footprint = match parents.remove(&parent).or_else(|| self.commits.current(connection, client).footprints.get(&parent).cloned()) {
                        Some(footprint) => footprint,
                        None => board.footprints.iter().find(|footprint| footprint.uuid == parent).map(|footprint| kelvin_engine::pcb::footprint::Footprint::clone(footprint)).expect("the parent of a resolved child exists"),
                    };
                    flip_footprint_child(&mut footprint, uuid, direction, &context);
                    let packed = child_ref(&footprint, uuid).map(|item| item.pack(&ctx));
                    response.flipped_items.push(bc::ItemFlipResult { status: Some(item_status(cmd::ItemStatusCode::IscOk, "")), item: packed });
                    parents.insert(parent, footprint);
                    continue;
                }
                let design = engine.design();
                let slot = design.locate(DocId::Board, uuid).expect("a resolved top-level item has a slot");
                let Item::Board(mut flipped) = design.get(DocId::Board, slot) else { unreachable!("a board slot holds a board item") };
                if let Some(reason) = refusal(&flipped, None) {
                    return Err(unported(&reason));
                }
                let centre = pcb_item::position(flipped.as_ref()).expect("a top-level item has a position");
                flip_item(&mut flipped, centre, direction, &context);
                normalize_item(&mut flipped);
                response.flipped_items.push(bc::ItemFlipResult {
                    status: Some(item_status(cmd::ItemStatusCode::IscOk, "")),
                    item: Some(item_ref(&flipped).pack(&ctx)),
                });
                flips.push(flipped);
            }
        }
        flips.extend(parents.into_values().map(BoardItem::Footprint));
        if !flips.is_empty() || !group_calls.is_empty() {
            let (_, board) = board(engine)?;
            let pending = self.commits.current(connection, client);
            for item in flips {
                stage_replacement(pending, board, item);
            }
            pending.calls.extend(group_calls);
            if !self.commits.is_active(connection, client) {
                self.commits.push(engine, connection, client, "Flipped items via API")?;
            }
        }
        Ok(response)
    }
}
