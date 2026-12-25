// Port of KiCad 10.0.8 pcbnew/tools/drawing_tool.cpp (DrawVia: the VIA_PLACER constructor's worst clearance,
// hasDRCViolation and checkDRCViolation).

use crate::geom::shape::ShapeRef;
use crate::libeval::drc_rule::{DrcConstraintType, Severity};
use crate::pcb::board::Board;
use crate::pcb::component_class::{ComponentClassSettings, combined_component_classes};
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::engine::DrcEngine;
use crate::pcb::drc::item_props::is_connected;
use crate::pcb::expr::item::{ItemId, all_items};
use crate::pcb::expr::ExprBoard;
use crate::pcb::item::{PCB_FOOTPRINT_T, PCB_GROUP_T, PCB_REFERENCE_IMAGE_T};
use crate::pcb::layer::{F_CU, UNDEFINED_LAYER};
use crate::pcb::net_settings::NetSettings;
use crate::pcb::track::{BoardTrack, Via};
use crate::project::Project;
use crate::properties::ItemRef;
use crate::router::pns_kicad_iface::needs_connectivity;

use super::design::RulesSource;
use super::pcb_route_why::item_name;

fn has_hole(board: &Board, item: ItemId) -> bool {
    match item.view(board) {
        ItemRef::Pad(pad) => pad.padstack.drill.size.x > 0 && pad.padstack.drill.size.y > 0,
        ItemRef::Via(_) => true,
        _ => false,
    }
}

fn skipped(board: &Board, item: ItemId) -> bool {
    match item.view(board) {
        ItemRef::Zone(zone) => !zone.is_rule_area,
        ItemRef::PcbField(field) => !field.text.base.visible,
        ItemRef::PcbText(text) => !text.base.visible,
        _ => matches!(item.kicad_type(board), PCB_FOOTPRINT_T | PCB_GROUP_T),
    }
}

struct Placer<'a, 'b> {
    expr: &'a ExprBoard<'b>,
    engine: &'a DrcEngine,
    epsilon: i32,
    via: ItemId,
    net: i32,
    position: crate::geom::V2,
}

impl Placer<'_, '_> {
    fn sub_e(&self, clearance: i32) -> i32 {
        (clearance - self.epsilon).max(0)
    }

    fn short(&self, what: &str, actual: i32, clearance: i32) -> String {
        let mm = |nm: i32| f64::from(nm) / 1e6;
        format!("{what} is {} mm away and the {} is {} mm, {} mm short", mm(actual), if what.starts_with("the hole") { "hole clearance" } else { "clearance" }, mm(clearance), mm(clearance - actual))
    }

    fn drc_violation(&self, other: ItemId) -> Option<String> {
        let board = self.expr.board;
        if let ItemRef::Zone(zone) = other.view(board) {
            if zone.is_rule_area {
                if !zone.do_not_allow_vias {
                    return None;
                }
                let ItemRef::Via(via) = self.via.view(board) else { unreachable!("the item under test is the via") };
                let inside = self.expr.zone_outline(other).collide_point(self.position, via.width(F_CU) / 2, None, None);
                return inside.then(|| format!("{} keeps vias out here", item_name(board, other.uuid(board))));
            }
        }
        let mut skip_copper = false;
        if is_connected(board, other) {
            let net = other.net(board).unwrap_or(0);
            if net != 0 && net == self.net {
                return None;
            }
            skip_copper = net == 0;
        }
        if !skip_copper {
            for layer in other.layer_set(board).seq() {
                if !layer.is_copper() || other.kicad_type(board) == PCB_REFERENCE_IMAGE_T {
                    continue;
                }
                let clearance = self.engine.eval_rules(self.expr, DrcConstraintType::Clearance, Some(self.via), Some(other), layer).value.min();
                if clearance >= 0 {
                    let via_shape = self.expr.effective_shape(self.via, layer);
                    let other_shape = self.expr.effective_shape(other, layer);
                    let mut actual = 0;
                    if via_shape.as_ref().collide(&other_shape.as_ref(), self.sub_e(clearance), Some(&mut actual), None) {
                        let what = format!("{} on {}", item_name(board, other.uuid(board)).trim_end_matches(&format!(" on {}", board.layer_name(layer))), board.layer_name(layer));
                        return Some(self.short(&what, actual, clearance));
                    }
                }
            }
        }
        if has_hole(board, other) {
            let clearance =
                self.engine.eval_rules(self.expr, DrcConstraintType::HoleClearance, Some(self.via), Some(other), UNDEFINED_LAYER).value.min();
            if clearance >= 0 {
                let via_shape = self.expr.effective_shape(self.via, UNDEFINED_LAYER);
                if let Some(hole) = self.expr.effective_hole_shape(other) {
                    let mut actual = 0;
                    if via_shape.as_ref().collide(&ShapeRef::Segment(&hole), self.sub_e(clearance), Some(&mut actual), None) {
                        return Some(self.short(&format!("the hole of {}", item_name(board, other.uuid(board))), actual, clearance));
                    }
                }
            }
        }
        None
    }
}

pub(super) fn with_drc_engine<R>(mut board: Board, project: Option<&Project>, rules: &RulesSource, run: impl FnOnce(&ExprBoard, &DrcEngine) -> R) -> R {
    let file = project.map(|project| &project.file);
    let design = BoardDesignSettings::load(file, &board);
    let net_settings = NetSettings::load(file, &board.legacy);
    let connectivity = if needs_connectivity(&board) { ConnectivityData::build(&mut board) } else { ConnectivityData::default() };
    let mut expr = ExprBoard::new(&board, &design, &net_settings, &connectivity);
    let classes = combined_component_classes(&expr, &ComponentClassSettings::load(file));
    expr.set_component_classes(classes);
    let (engine, _) = DrcEngine::with_rules_text(&expr, rules.text, &rules.name);
    run(&expr, &engine)
}

pub(super) fn violates_drc(board: &Board, project: Option<&Project>, rules: &RulesSource, via: Via) -> Option<String> {
    let (net, position) = (via.net, via.pos);
    let mut board = board.clone();
    board.tracks.push(BoardTrack::Via(via));
    let via_item = ItemId::Track(board.tracks.len() as u32 - 1);
    with_drc_engine(board, project, rules, |expr, engine| {
        let board = expr.board;
        let placer = Placer { expr, engine, epsilon: expr.drc_epsilon(), via: via_item, net, position };
        for item in all_items(board) {
            if item == via_item || skipped(board, item) {
                continue;
            }
            if let Some(cause) = placer.drc_violation(item) {
                return Some(cause);
            }
        }
        let constraint = engine.eval_rules(expr, DrcConstraintType::Disallow, Some(via_item), None, UNDEFINED_LAYER);
        (constraint.disallow_flags != 0 && constraint.severity(engine) != Severity::Ignore).then(|| "a disallow rule forbids a via here".to_string())
    })
}
