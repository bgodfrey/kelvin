use kelvin_engine::backplane::compatible;
use kelvin_engine::core::pcb_item::{self, BoardItem};
use kelvin_engine::core::pcb_transform::{normalize_item, refusal, rotate_item, set_footprint_orientation};
use kelvin_engine::core::typed_items::REPLACE_TYPED;
use kelvin_engine::core::{DocId, Engine, Item};
use kelvin_engine::geom::V2;
use kelvin_engine::import::common::render_cache::fill_drawing_render_cache;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::trigo::EdaAngle;
use serde_json::json;

use super::commit::{call, item_status};
use super::flip::{item_ref, unported};
use super::items::ItemResolver;
use super::{board, ItemRef, PcbHandler};
use crate::board::BoardCtx;
use crate::editor::PendingCommit;
use crate::kiapi::board::commands as bc;
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::unhandled;
use crate::utils::{unpack_angle, unpack_vector2};

enum Change {
    Move(V2),
    Rotate { center: V2, degrees: f64 },
    SetOrientation { degrees: f64 },
}

pub(super) fn stage_replacement(pending: &mut PendingCommit, board: &Board, item: BoardItem) {
    match item {
        BoardItem::Footprint(footprint) => {
            pending.footprints.insert(footprint.uuid, footprint);
        }
        mut other => {
            if let BoardItem::Drawing(drawing @ (Drawing::Shape(_) | Drawing::Text(_) | Drawing::TextBox(_))) = &mut other {
                fill_drawing_render_cache(board, drawing);
            }
            pending.calls.push(call(REPLACE_TYPED, json!({ "index": pending.typed.len() })));
            pending.typed.push(other);
        }
    }
}

impl PcbHandler {
    pub(super) fn handle_move_items(&mut self, engine: &mut Engine, connection: u64, client: &str, request: &bc::KelvinMoveItems) -> Result<bc::KelvinMoveItemsResponse, ApiResponseStatus> {
        let change = Change::Move(unpack_vector2(request.delta.as_ref(), "delta")?);
        self.change_items(engine, connection, client, request.header.as_ref(), &request.items, &change)
    }

    pub(super) fn handle_rotate_items(&mut self, engine: &mut Engine, connection: u64, client: &str, request: &bc::KelvinRotateItems) -> Result<bc::KelvinMoveItemsResponse, ApiResponseStatus> {
        let degrees = unpack_angle(request.angle.as_ref()).0;
        let change = if request.set_orientation { Change::SetOrientation { degrees } } else { Change::Rotate { center: unpack_vector2(request.center.as_ref(), "center")?, degrees } };
        self.change_items(engine, connection, client, request.header.as_ref(), &request.items, &change)
    }

    fn change_items(
        &mut self,
        engine: &mut Engine,
        connection: u64,
        client: &str,
        header: Option<&ct::ItemHeader>,
        ids: &[ct::Kiid],
        change: &Change,
    ) -> Result<bc::KelvinMoveItemsResponse, ApiResponseStatus> {
        if Self::validate_item_header_document(engine, header).is_err() {
            return Err(unhandled());
        }
        let mut response = bc::KelvinMoveItemsResponse { header: header.cloned(), status: ct::ItemRequestStatus::IrsOk as i32, moved_items: Vec::new() };
        let mut changed_items = Vec::new();
        {
            let (_, board) = board(engine)?;
            let resolver = ItemResolver::new(board, self.board_uuid, ids.len());
            let ctx = BoardCtx::new(board, self.board_uuid);
            let max_error = board.design.max_error;
            for id in ids {
                let uuid = Kiid::parse(&id.value);
                let Some(found) = uuid.and_then(|uuid| resolver.resolve(uuid).filter(|found| !self.commits.deletes(connection, client, found, uuid))) else {
                    let message = format!("an item with UUID {} does not exist", id.value);
                    response.moved_items.push(bc::KelvinItemMoveResult { status: Some(item_status(cmd::ItemStatusCode::IscNonexistent, message)), item: None });
                    continue;
                };
                let uuid = uuid.expect("a resolved item has a parsed id");
                match found {
                    ItemRef::Footprint(_) | ItemRef::Track(_) | ItemRef::Drawing(_, None) | ItemRef::Zone(_, None) | ItemRef::Point(_, None) => {}
                    _ => return Err(unported("a board, a group, a generator or an item inside a footprint on its own")),
                }
                let pending = self.commits.current(connection, client);
                let staged = if compatible() { pending.staged(uuid) } else { pending.footprints.get(&uuid).cloned().map(BoardItem::Footprint) };
                let mut changed = match staged {
                    Some(item) => item,
                    None => {
                        let design = engine.design();
                        let slot = design.locate(DocId::Board, uuid).expect("a resolved top-level item has a slot");
                        let Item::Board(item) = design.get(DocId::Board, slot) else { unreachable!("a board slot holds a board item") };
                        item
                    }
                };
                apply(&mut changed, change, max_error)?;
                response.moved_items.push(bc::KelvinItemMoveResult { status: Some(item_status(cmd::ItemStatusCode::IscOk, "")), item: Some(item_ref(&changed).pack(&ctx)) });
                changed_items.push(changed);
            }
        }
        if !changed_items.is_empty() {
            let (_, board) = board(engine)?;
            let pending = self.commits.current(connection, client);
            for item in changed_items {
                stage_replacement(pending, board, item);
            }
            if !self.commits.is_active(connection, client) {
                self.commits.push(engine, connection, client, "Changed items via API")?;
            }
        }
        Ok(response)
    }
}

fn apply(item: &mut BoardItem, change: &Change, max_error: i32) -> Result<(), ApiResponseStatus> {
    match change {
        Change::Move(delta) => pcb_item::move_item(item, *delta),
        Change::Rotate { center, degrees } => {
            let angle = EdaAngle(*degrees);
            if let Some(reason) = refusal(item, Some(angle)) {
                return Err(unported(&reason));
            }
            rotate_item(item, *center, angle, max_error);
            normalize_item(item);
        }
        Change::SetOrientation { degrees } => {
            let BoardItem::Footprint(footprint) = item else { return Err(unported("an orientation of an item that is not a footprint")) };
            set_footprint_orientation(footprint, EdaAngle(*degrees), max_error);
        }
    }
    Ok(())
}
