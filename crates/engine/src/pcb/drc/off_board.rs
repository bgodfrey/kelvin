// Port of KiCad 11.0.0-rc1 pcbnew/drc/drc_test_provider_silk_clearance.cpp.

use crate::geom::box2::Box2I;
use crate::geom::shape::ShapeRef;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_rect::ShapeRect;

use super::super::board_outline::update_board_outline;
use super::super::expr::item::ItemId;
use super::super::expr::ExprBoard;
use super::super::layer::UNDEFINED_LAYER;

pub(super) struct Outline {
    shape: ShapePolySet,
    bbox: Box2I,
}

impl Outline {
    pub fn of_kicad11(board: &ExprBoard) -> Option<Outline> {
        board.board.kicad11.as_ref()?;
        let shape = update_board_outline(board.board);
        if shape.is_empty() {
            return None;
        }
        let bbox = shape.bbox(0);
        Some(Outline { shape, bbox })
    }

    pub fn excludes(&self, board: &ExprBoard, item: ItemId) -> bool {
        let bbox = board.bounding_box(item);
        if !bbox.intersects(&self.bbox) {
            return true;
        }
        let outline = ShapeRef::PolySet(&self.shape);
        !outline.collide(&ShapeRef::Rect(&ShapeRect::from_box(&bbox)), 0, None, None)
            || !outline.collide(&board.effective_shape(item, UNDEFINED_LAYER).as_ref(), 0, None, None)
    }
}
