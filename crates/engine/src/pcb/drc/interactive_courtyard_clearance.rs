// Port of KiCad 10.0.8 pcbnew/drc/drc_interactive_courtyard_clearance.cpp.

use crate::pcb::board::indices;
use std::collections::BTreeSet;

use crate::geom::box2::Box2I;
use crate::geom::shape::ShapeRef;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::libeval::drc_rule::DrcConstraintType;

use super::super::expr::item::ItemId;
use super::super::expr::ExprBoard;
use super::super::layer::{Lset, B_CRTYD, F_CRTYD};
use super::engine::DrcEngine;
use super::item_props::has_hole;

pub fn interactive_courtyard_conflicts(engine: &DrcEngine, board: &ExprBoard, moving: &[usize]) -> BTreeSet<ItemId> {
    let all_bboxes: Vec<Box2I> = indices(&board.board.footprints).map(|index| board.bounding_box(ItemId::Footprint(index))).collect();
    courtyard_conflicts_of(board, moving, worst_courtyard_clearance(engine), &all_bboxes)
}

pub fn worst_courtyard_clearance(engine: &DrcEngine) -> i32 {
    engine.query_worst_constraint(DrcConstraintType::CourtyardClearance, false).map_or(0, |worst| worst.value.min())
}

pub fn courtyard_conflicts_of(board: &ExprBoard, moving: &[usize], largest: i32, all_bboxes: &[Box2I]) -> BTreeSet<ItemId> {
    let pcb = board.board;
    let mut conflicts = BTreeSet::new();
    let footprint_bboxes: Vec<Box2I> = moving.iter().map(|&index| all_bboxes[index]).collect();
    let mut moving_bbox = Box2I::default();
    for bbox in &footprint_bboxes {
        moving_bbox.merge(bbox);
    }
    moving_bbox.inflate_by(largest);
    let hole_in_courtyard = |pad_footprint: usize, pad: usize, courtyard_of: usize| {
        let pad_item = ItemId::Pad { footprint: pad_footprint as u32, pad: pad as u32 };
        if !has_hole(pcb, pad_item) {
            return false;
        }
        let hole = board.effective_hole_shape(pad_item).expect("a pad hole");
        let collides = |courtyard: &ShapePolySet| courtyard.outline_count() > 0 && courtyard.collide_shape(ShapeRef::Segment(&hole), 0, None, None);
        collides(board.courtyard(courtyard_of, F_CRTYD)) || collides(board.courtyard(courtyard_of, B_CRTYD))
    };
    for a in 0..pcb.footprints.len() {
        if moving.contains(&a) {
            continue;
        }
        let fp_a_bbox = all_bboxes[a];
        if !moving_bbox.intersects(&fp_a_bbox) {
            continue;
        }
        let front_a = board.courtyard(a, F_CRTYD);
        let back_a = board.courtyard(a, B_CRTYD);
        if front_a.outline_count() == 0 && back_a.outline_count() == 0 {
            continue;
        }
        let mut front_a_bbox = front_a.bbox(0);
        let mut back_a_bbox = back_a.bbox(0);
        front_a_bbox.inflate_by(largest);
        back_a_bbox.inflate_by(largest);
        for (&b, fp_b_bbox) in moving.iter().zip(&footprint_bboxes) {
            let front_b = board.courtyard(b, F_CRTYD);
            let back_b = board.courtyard(b, B_CRTYD);
            let front_b_bbox = front_b.bbox(0);
            let back_b_bbox = back_b.bbox(0);
            let (item_a, item_b) = (ItemId::Footprint(a as u32), ItemId::Footprint(b as u32));
            for (side_a, side_a_bbox, side_b, side_b_bbox) in [(front_a, front_a_bbox, front_b, front_b_bbox), (back_a, back_a_bbox, back_b, back_b_bbox)] {
                if side_a.outline_count() > 0
                    && side_b.outline_count() > 0
                    && side_a_bbox.intersects(&side_b_bbox)
                    && side_a.collide_shape(ShapeRef::PolySet(side_b), 0, None, None)
                {
                    conflicts.insert(item_a);
                    conflicts.insert(item_b);
                }
            }
            if (front_a.outline_count() > 0 && front_a_bbox.intersects(fp_b_bbox)) || (back_a.outline_count() > 0 && back_a_bbox.intersects(fp_b_bbox)) {
                if (0..pcb.footprints[b].pads.len()).any(|pad| hole_in_courtyard(b, pad, a)) {
                    conflicts.insert(item_a);
                    conflicts.insert(item_b);
                    continue;
                }
            }
            if (front_b.outline_count() > 0 && front_b_bbox.intersects(&fp_a_bbox)) || (back_b.outline_count() > 0 && back_b_bbox.intersects(&fp_a_bbox)) {
                if (0..pcb.footprints[a].pads.len()).any(|pad| hole_in_courtyard(a, pad, b)) {
                    conflicts.insert(item_a);
                    conflicts.insert(item_b);
                }
            }
        }
    }
    for (index, zone) in (0..).zip(pcb.zones.iter()) {
        if !zone.is_rule_area || !zone.has_keepout_parameters_set() || !zone.do_not_allow_footprints {
            continue;
        }
        let outline = board.zone_outline(ItemId::Zone(index));
        let disallow_front = zone.layers.and(Lset::front_mask()).any();
        let disallow_back = zone.layers.and(Lset::back_mask()).any();
        for &footprint in moving {
            let in_conflict = [(disallow_front, F_CRTYD), (disallow_back, B_CRTYD)].into_iter().any(|(disallowed, layer)| {
                let courtyard = board.courtyard(footprint, layer);
                disallowed && !courtyard.is_empty() && outline.collide_shape(ShapeRef::LineChain(courtyard.coutline(0)), 0, None, None)
            });
            if in_conflict {
                conflicts.insert(ItemId::Footprint(footprint as u32));
                conflicts.insert(ItemId::Zone(index));
                break;
            }
        }
    }
    conflicts
}
