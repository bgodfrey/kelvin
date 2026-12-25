use crate::geom::box2::Box2I;
use crate::geom::{COORD_LIMIT, V2};
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::track::BoardTrack;

use super::super::design::DocId;
use super::super::pcb_item::BoardRef;
use super::super::CommandError;
use super::{Commit, Seen};

impl Commit<'_> {
    pub fn translate(&mut self, doc: DocId, id: Kiid, delta: V2) -> Result<(), CommandError> {
        let extremes = self.item_extremes(doc, id)?;
        check_extremes(&extremes, delta, "dx", "dy")?;
        if doc == DocId::Board && delta == V2::new(0, 0) {
            return Ok(());
        }
        self.modify(doc, id, |item| item.move_by(delta))
    }

    pub(in crate::core) fn item_extremes(&self, doc: DocId, id: Kiid) -> Result<Extremes, CommandError> {
        let slot = self.design.locate(doc, id).ok_or(CommandError::UnknownItem(id))?;
        Ok(match self.design.seen(doc, slot) {
            Seen::Sch(item) => Extremes::of_box(&super::super::sch_edit::Work::new(self.design, doc).bbox(item)),
            Seen::Board(item) => {
                if doc == DocId::Board {
                    self.board_extremes(item).unwrap_or_else(|| Extremes::point(super::super::pcb_item::position(item).unwrap_or_default()))
                } else {
                    Extremes::point(super::super::pcb_item::position(item).unwrap_or_default())
                }
            }
        })
    }

    fn board_extremes(&self, item: BoardRef<'_>) -> Option<Extremes> {
        board_item_extremes(self.design.pcb(), item, &|member| {
            self.design.board_items().find(|(_, candidate)| candidate.uuid() == member).map(|(_, candidate)| candidate)
        })
    }

    pub(in crate::core) fn check_pad_move(&self, footprint_id: Kiid, pad_id: Kiid, delta: V2) -> Result<(), CommandError> {
        let board = self.design.pcb();
        let footprint = board.footprints.iter().find(|footprint| footprint.uuid == footprint_id).ok_or(CommandError::UnknownItem(footprint_id))?;
        let pad = footprint.pads.iter().find(|pad| pad.uuid == pad_id).ok_or(CommandError::UnknownItem(pad_id))?;
        check_extremes(&Extremes::of_box(&crate::pcb::item_bbox::pad_bbox(pad, board.design.max_error)), delta, "dx", "dy")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::core) struct Extremes {
    pub(in crate::core) min_x: i64,
    pub(in crate::core) min_y: i64,
    pub(in crate::core) max_x: i64,
    pub(in crate::core) max_y: i64,
}

impl Extremes {
    pub(in crate::core) fn of_box(bbox: &Box2I) -> Extremes {
        let at = bbox.position();
        let size = bbox.size();
        Extremes { min_x: i64::from(at.x), min_y: i64::from(at.y), max_x: i64::from(at.x) + size.x, max_y: i64::from(at.y) + size.y }
    }

    pub(in crate::core) fn point(at: V2) -> Extremes {
        Extremes { min_x: i64::from(at.x), min_y: i64::from(at.y), max_x: i64::from(at.x), max_y: i64::from(at.y) }
    }

    pub(in crate::core) fn beyond_range_without_stroke(&self, item: BoardRef<'_>) -> bool {
        let limit = i64::from(COORD_LIMIT);
        let stroke = half_stroke(item);
        self.min_x + stroke < -limit || self.min_y + stroke < -limit || self.max_x - stroke > limit || self.max_y - stroke > limit
    }
}

pub(in crate::core) fn check_extremes(extremes: &Extremes, delta: V2, x_name: &str, y_name: &str) -> Result<(), CommandError> {
    let limit = i64::from(COORD_LIMIT);
    let moved_min_x = extremes.min_x + i64::from(delta.x);
    let moved_max_x = extremes.max_x + i64::from(delta.x);
    if moved_min_x < -limit && (extremes.min_x >= -limit || moved_min_x < extremes.min_x) {
        return Err(CommandError::bad_argument(x_name, "the item would leave the board range of about 1 m; move it less"));
    }
    if moved_max_x > limit && (extremes.max_x <= limit || moved_max_x > extremes.max_x) {
        return Err(CommandError::bad_argument(x_name, "the item would leave the board range of about 1 m; move it less"));
    }
    let moved_min_y = extremes.min_y + i64::from(delta.y);
    let moved_max_y = extremes.max_y + i64::from(delta.y);
    if moved_min_y < -limit && (extremes.min_y >= -limit || moved_min_y < extremes.min_y) {
        return Err(CommandError::bad_argument(y_name, "the item would leave the board range of about 1 m; move it less"));
    }
    if moved_max_y > limit && (extremes.max_y <= limit || moved_max_y > extremes.max_y) {
        return Err(CommandError::bad_argument(y_name, "the item would leave the board range of about 1 m; move it less"));
    }
    Ok(())
}

fn half_stroke(item: BoardRef<'_>) -> i64 {
    match item {
        BoardRef::Track(BoardTrack::Track(track)) => (i64::from(track.width) + 1) / 2,
        BoardRef::Drawing(Drawing::Shape(shape)) => i64::from(shape.base.width().max(0) / 2),
        BoardRef::Drawing(Drawing::Table(table)) => table.cells.iter().map(|cell| i64::from(cell.textbox.shape.width().max(0) / 2)).max().unwrap_or(0),
        _ => 0,
    }
}

pub(in crate::core) fn board_item_extremes<'a>(board: &'a Board, item: BoardRef<'a>, lookup: &dyn Fn(Kiid) -> Option<BoardRef<'a>>) -> Option<Extremes> {
    if let Some(bbox) = super::super::pcb_select::item_bbox(board, lookup, item) {
        return Some(Extremes::of_box(&bbox));
    }
    super::super::pcb_item::position(item).map(Extremes::point)
}
