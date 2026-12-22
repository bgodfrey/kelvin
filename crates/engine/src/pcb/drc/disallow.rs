// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_disallow.cpp. The rule-area-to-copper-zone cache that KiCad
// builds first is keyed on UNDEFINED_LAYER, which no lookup uses, so it is left out.

use std::sync::OnceLock;

use rayon::prelude::*;

use crate::geom::box2::Box2I;
use crate::geom::vector2d::V2;
use crate::libeval::drc_rule::{DrcConstraintType, Severity};
use crate::properties::ItemRef;

use super::super::expr::item::ItemId;
use super::super::item::{PCB_ARC_T, PCB_BARCODE_T, PCB_FIELD_T, PCB_TABLE_T, PCB_TEXTBOX_T, PCB_TEXT_T, PCB_TRACE_T, PCB_ZONE_T};
use super::super::layer::{Lset, EDGE_CUTS, UNDEFINED_LAYER};
use super::code::DrcCode;
use super::describe::item_position;
use super::super::expr::ExprBoard;
use super::engine::{Constraint, DrcEngine};
use super::item_props::is_keepout_zone;
use super::phase::phase;
use super::provider::{extract_layer, DrcRun};
use super::rtree::DrcRtree;

fn has_hole(run: &DrcRun, item: ItemId) -> bool {
    match item.view(run.board.board) {
        ItemRef::Pad(pad) => pad.padstack.drill.size.x > 0 && pad.padstack.drill.size.y > 0,
        ItemRef::Via(_) => true,
        _ => false,
    }
}

fn check_text_on_edge_cuts(run: &mut DrcRun, item: ItemId) {
    let board = run.board.board;
    let ty = item.kicad_type(board);
    let is_text = matches!(ty, PCB_FIELD_T | PCB_TEXT_T | PCB_TEXTBOX_T | PCB_TABLE_T | PCB_BARCODE_T)
        || matches!(item.view(board), ItemRef::Dimension(_));
    if is_text && item.layer(board) == EDGE_CUTS {
        let violation = run.item(DrcCode::TextOnEdgecuts, &[item], item_position(run.board, item), EDGE_CUTS);
        run.report_violation(violation);
    }
}

fn check_anti_track_keepout(run: &mut DrcRun, track: ItemId, keepout: ItemId) {
    let shape = run.board.effective_shape(track, UNDEFINED_LAYER);
    let outline = run.board.zone_outline(keepout);
    let mut actual = 0;
    let mut pos = V2::ZERO;
    if outline.collide_shape(shape.as_ref(), 0, Some(&mut actual), Some(&mut pos)) {
        let layer = extract_layer(track.layer_set(run.board.board));
        let violation = run.item(DrcCode::AllowedItems, &[track], pos, layer);
        run.report_violation(violation);
    }
}

fn report_disallow(run: &mut DrcRun, item: ItemId, constraint: &Constraint, is_track_or_arc: bool) {
    let Some(rule) = constraint.parent_rule else { return };
    let implicit = run.engine.rules[rule].is_implicit();
    if is_track_or_arc && implicit {
        return;
    }
    let layer = extract_layer(item.layer_set(run.board.board));
    let mut pos = item_position(run.board, item);
    if implicit {
        if let Some(keepout) = run.engine.implicit_keepout(rule) {
            let shape = run.board.effective_shape(item, layer);
            let mut actual = 0;
            run.board.zone_outline(keepout).collide_shape(shape.as_ref(), 0, Some(&mut actual), Some(&mut pos));
        }
    }
    let mut violation = run.item(DrcCode::AllowedItems, &[item], pos, layer);
    violation.set_error_detail(&format!("({})", constraint.name(run.engine)));
    violation.rule = Some(run.rule_of(rule));
    run.report_violation(violation);
}

struct RuleAreas {
    areas: Vec<(Lset, Box2I)>,
    footprints: Vec<OnceLock<bool>>,
}

impl RuleAreas {
    fn of(engine: &DrcEngine, board: &ExprBoard) -> Option<RuleAreas> {
        let areas = engine
            .constraints(DrcConstraintType::Disallow)
            .iter()
            .map(|constraint| {
                let zone = constraint.implicit_keepout_zone?;
                (board.item_by_uuid(&zone.uuid(board.board)) == Some(zone)).then(|| (zone.layer_set(board.board), board.bounding_box(zone)))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(RuleAreas { areas, footprints: board.board.footprints.iter().map(|_| OnceLock::new()).collect() })
    }

    fn reaches(&self, board: &ExprBoard, item: ItemId) -> bool {
        let layers = item.layer_set(board.board);
        let mut bbox = None;
        self.areas.iter().any(|(area_layers, area)| area_layers.and(layers).any() && area.intersects(bbox.get_or_insert_with(|| board.bounding_box(item))))
    }

    fn may_disallow(&self, board: &ExprBoard, item: ItemId) -> bool {
        self.reaches(board, item) || matches!(item, ItemId::Pad { footprint, .. } if *self.footprints[footprint as usize].get_or_init(|| self.reaches(board, ItemId::Footprint(footprint))))
    }
}

fn check_item(run: &mut DrcRun, anti_track_keepouts: &DrcRtree, areas: Option<&RuleAreas>, item: ItemId) {
    if !run.engine.examines_local_item(item.uuid(run.board.board)) || !run.engine.examines_near(|| run.board.bounding_box(item)) {
        return;
    }
    if !run.is_error_limit_exceeded(DrcCode::TextOnEdgecuts) {
        check_text_on_edge_cuts(run, item);
    }
    if run.is_error_limit_exceeded(DrcCode::AllowedItems) || is_keepout_zone(run.board.board, item) {
        return;
    }
    let ty = item.kicad_type(run.board.board);
    let is_track_or_arc = ty == PCB_TRACE_T || ty == PCB_ARC_T;
    if is_track_or_arc {
        let layer = item.layer(run.board.board);
        let mut keepouts = Vec::new();
        let mut visitor = |other: ItemId| {
            keepouts.push(other);
            true
        };
        let max_physical_clearance = run.caches.max_physical_clearance;
        anti_track_keepouts.query_colliding(run.board, item, layer, layer, None, Some(&mut visitor), max_physical_clearance);
        for keepout in keepouts {
            check_anti_track_keepout(run, item, keepout);
        }
    }
    if areas.is_some_and(|areas| !areas.may_disallow(run.board, item)) {
        return;
    }
    let rules = super::phase::accrue("disallow eval");
    let constraint = run.engine.eval_rules(run.board, DrcConstraintType::Disallow, Some(item), None, UNDEFINED_LAYER);
    drop(rules);
    if constraint.disallow_flags != 0 && constraint.severity(run.engine) != Severity::Ignore {
        report_disallow(run, item, &constraint, is_track_or_arc);
    }
    let _hole = super::phase::accrue("disallow hole");
    if has_hole(run, item) {
        let constraint = run.engine.eval_hole_proxy_rules(run.board, DrcConstraintType::Disallow, item, UNDEFINED_LAYER);
        if constraint.disallow_flags != 0 && constraint.severity(run.engine) != Severity::Ignore {
            report_disallow(run, item, &constraint, is_track_or_arc);
        }
    }
}

pub fn run(run: &mut DrcRun) -> bool {
    let setup = phase("disallow: setup");
    let mut anti_track_keepouts = DrcRtree::new();
    let mut zones = Vec::new();
    run.for_each_geometry_item(&[PCB_ZONE_T], Lset(u128::MAX), |item| {
        zones.push(item);
        true
    });
    let (mut anti_copper_keepouts, mut copper_zones) = (0, 0);
    for &item in &zones {
        let ItemRef::Zone(zone) = item.view(run.board.board) else { continue };
        if zone.is_rule_area {
            anti_copper_keepouts += usize::from(zone.do_not_allow_zone_fills);
            if zone.do_not_allow_tracks {
                for layer in zone.layers.seq() {
                    anti_track_keepouts.insert(run.board, item, layer, 0, false);
                }
            }
        } else if zone.is_on_copper_layer() {
            copper_zones += 1;
        }
    }
    let cached = anti_copper_keepouts * copper_zones;
    let total = zones.len() + cached;
    let mut items = Vec::new();
    run.for_each_geometry_item(&[], Lset(u128::MAX), |item| {
        items.push(item);
        true
    });
    let (engine, board) = (run.engine, run.board.board);
    let units: Vec<(usize, ItemId)> = items.into_par_iter().enumerate().filter(|&(_, item)| engine.examines_local_item(item.uuid(board))).collect();
    let areas = RuleAreas::of(run.engine, run.board);
    drop(setup);
    let _items = phase("disallow: items");
    run.for_each_unit(&units, |run, &(index, item)| {
        check_item(run, &anti_track_keepouts, areas.as_ref(), item);
        run.report_progress_every(cached + index, total, 250);
    });
    !run.cancelled
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcb::drc::job::DrcBoard;
    use crate::pcb::expr::item::all_items;

    #[test]
    fn an_item_that_reaches_no_rule_area_is_disallowed_by_no_rule() {
        let area = "  (zone (net 0) (net_name \"\") (layers \"F.Cu\") (uuid \"cccccccc-0000-4000-8000-000000000001\") (hatch edge 0.5) (keepout (tracks not_allowed) (vias not_allowed) (pads not_allowed) (copperpour not_allowed) (footprints not_allowed)) (polygon (pts (xy 100 100) (xy 110 100) (xy 110 110) (xy 100 110))))\n";
        let footprint = |n: u32, x: f64| format!("  (footprint \"X\" (layer \"F.Cu\") (uuid \"cccccccc-0000-4000-8000-0000000001{n}0\") (at {x} 105)\n    (pad \"1\" thru_hole circle (at 0 0) (size 1 1) (drill 0.5) (layers \"*.Cu\") (uuid \"cccccccc-0000-4000-8000-0000000001{n}1\"))\n    (pad \"2\" smd rect (at 8 0) (size 1 1) (layers \"F.Cu\") (uuid \"cccccccc-0000-4000-8000-0000000001{n}2\"))\n  )\n");
        let track = |n: u32, x: f64| format!("  (segment (start {x} 103) (end {} 103) (width 0.25) (layer \"F.Cu\") (net 0) (uuid \"cccccccc-0000-4000-8000-00000000020{n}\"))\n", x + 2.0);
        let text = format!(
            "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))\n  (setup (pad_to_mask_clearance 0))\n  (net 0 \"\")\n{}{}{}{}{area})\n",
            footprint(1, 95.0),
            footprint(2, 200.0),
            track(1, 104.0),
            track(2, 150.0),
        );
        let drc = DrcBoard::from_board(crate::pcb::parse_board(&text).expect("the board parses"));
        let expr = drc.expr_board();
        let (engine, error) = DrcEngine::with_rules_text(&expr, None, "");
        assert!(error.is_none(), "{error:?}");
        let areas = RuleAreas::of(&engine, &expr).expect("every disallow rule of the board is a rule area");
        assert!(!areas.areas.is_empty());
        let (mut skipped, mut disallowed) = (0, 0);
        for item in all_items(expr.board) {
            if is_keepout_zone(expr.board, item) {
                continue;
            }
            let mut flags = engine.eval_rules(&expr, DrcConstraintType::Disallow, Some(item), None, UNDEFINED_LAYER).disallow_flags;
            if matches!(item, ItemId::Pad { pad: 0, .. }) {
                flags |= engine.eval_hole_proxy_rules(&expr, DrcConstraintType::Disallow, item, UNDEFINED_LAYER).disallow_flags;
            }
            disallowed += usize::from(flags != 0);
            if !areas.may_disallow(&expr, item) {
                skipped += 1;
                assert_eq!(flags, 0, "{item:?} is skipped and disallowed");
            }
        }
        assert!(skipped > 0 && disallowed > 0, "skipped {skipped}, disallowed {disallowed}");
    }
}
