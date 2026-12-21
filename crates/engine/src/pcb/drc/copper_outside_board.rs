// Port of BackplaneWorks KiCad 10.99.0-bp.17.3 pcbnew/drc/drc_test_provider_edge_clearance.cpp (testCopperOutsideBoard).

use crate::geom::shape::ShapeRef;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::properties::ItemRef;

use super::super::expr::item::ItemId;
use super::super::layer::{PcbLayerId, UNDEFINED_LAYER};
use super::super::pad::{PadAttrib, PadProp};
use super::code::DrcCode;
use super::describe::item_position;
use super::item_props::{is_on_copper_layer, is_teardrop_area, pad_of, zone_of};
use super::provider::DrcRun;

pub(super) fn test(run: &mut DrcRun, units: &[(usize, ItemId)], mut outline: ShapePolySet) {
    if outline.outline_count() == 0 {
        return;
    }
    outline.build_bbox_caches();
    outline.cache_triangulation(false, false);
    run.for_each_unit(units, |run, &(_, item)| test_item(run, item, &outline));
}

fn test_item(run: &mut DrcRun, item: ItemId, outline: &ShapePolySet) {
    let board = run.board;
    let pcb = board.board;
    if run.is_error_limit_exceeded(DrcCode::CopperOutsideBoard) || run.is_invisible_text(item) || !is_on_copper_layer(pcb, item) {
        return;
    }
    let clipped_fill = zone_of(pcb, item).is_some_and(|zone| zone.is_rule_area) || zone_of(pcb, item).is_some() && !is_teardrop_area(pcb, item);
    let skipped_pad = pad_of(pcb, item).is_some_and(|(_, pad)| pad.property == PadProp::Castellated || pad.attribute == PadAttrib::Conn);
    if clipped_fill || skipped_pad || !run.engine.examines_near(|| board.bounding_box(item)) {
        return;
    }
    let layers: Vec<PcbLayerId> = match item.view(pcb) {
        ItemRef::Pad(pad) => pad.padstack.unique_layers(),
        ItemRef::Via(via) => via.padstack.unique_layers(),
        ItemRef::Zone(zone) => zone.layers.seq(),
        _ => vec![UNDEFINED_LAYER],
    };
    let touches = |layer: PcbLayerId| {
        if zone_of(pcb, item).is_some_and(|zone| zone.fills.contains_key(&layer)) {
            return ShapeRef::PolySet(outline).collide(&ShapeRef::PolySet(&board.zone_fill(item, layer)), 0, None, None);
        }
        ShapeRef::PolySet(outline).collide(&board.effective_shape(item, layer).as_ref(), 0, None, None)
    };
    if layers.iter().any(|&layer| touches(layer)) {
        return;
    }
    let layer = layers.first().copied().filter(|&layer| layer != UNDEFINED_LAYER).unwrap_or_else(|| item.layer(pcb));
    let violation = run.item(DrcCode::CopperOutsideBoard, &[item], item_position(board, item), layer);
    run.report_violation(violation);
}
