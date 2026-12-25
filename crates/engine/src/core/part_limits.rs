use serde_json::{Value, json};

use crate::geom::shape::ShapeRef;
use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::footprint::Footprint;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::pad_geom::PadShapes;
use crate::pcb::units::mm_to_iu;

const STEP_NM: i32 = 10_000;

pub(super) struct Limit {
    pub setting: &'static str,
    pub key: &'static str,
    usual_mm: f64,
    least_mm: f64,
    present: fn(&BoardDesignSettings) -> i32,
    need: fn(&Board, &Footprint) -> Option<i32>,
}

pub(super) const LIMITS: [Limit; 2] = [
    Limit { setting: "min_through_drill", key: "min_through_hole_diameter", usual_mm: 0.3, least_mm: 0.2, present: |set| set.min_through_drill, need: smallest_drill },
    Limit { setting: "hole_clearance", key: "min_hole_clearance", usual_mm: 0.25, least_mm: 0.15, present: |set| set.hole_clearance, need: hole_to_copper },
];

impl Limit {
    pub fn lowered(&self, settings: &BoardDesignSettings) -> bool {
        (self.present)(settings) < mm_to_iu(self.usual_mm)
    }

    pub fn is_usual(&self, value: f64) -> bool {
        value == f64::from(mm_to_iu(self.usual_mm))
    }

    pub fn need(&self, board: &Board, footprint: &Footprint) -> Option<i32> {
        let need = (self.need)(board, footprint)?.div_euclid(STEP_NM) * STEP_NM;
        (mm_to_iu(self.least_mm)..mm_to_iu(self.usual_mm)).contains(&need).then_some(need)
    }
}

pub(super) fn fitted(board: &Board, settings: &BoardDesignSettings) -> Vec<(&'static str, i32, Value)> {
    LIMITS
        .iter()
        .filter(|limit| limit.is_usual(f64::from((limit.present)(settings))))
        .filter_map(|limit| {
            let needs: Vec<_> = board.footprints.iter().filter_map(|footprint| Some((limit.need(board, footprint)?, footprint.reference()))).collect();
            let least = needs.iter().map(|need| need.0).min()?;
            let parts: Vec<_> = needs.iter().map(|need| need.1).collect();
            Some((limit.key, least, json!({ "rule": limit.key, "from_mm": limit.usual_mm, "to_mm": f64::from(least) / 1e6, "for_parts": parts })))
        })
        .collect()
}

fn smallest_drill(_: &Board, footprint: &Footprint) -> Option<i32> {
    footprint.pads.iter().map(|pad| pad.padstack.drill.size).filter(|size| size.x > 0).map(|size| size.x.min(size.y)).min()
}

fn hole_to_copper(board: &Board, footprint: &Footprint) -> Option<i32> {
    let reach = mm_to_iu(0.25);
    let holed: Vec<&Pad> = footprint.pads.iter().filter(|pad| pad.padstack.drill.size.x > 0).collect();
    if holed.is_empty() {
        return None;
    }
    let shapes: Vec<PadShapes> = footprint.pads.iter().map(|pad| pad.build_effective_shapes(board.design.max_error)).collect();
    let mut least: Option<i32> = None;
    for pad in holed {
        let hole = pad.effective_hole_shape();
        for (other, shapes) in footprint.pads.iter().zip(&shapes) {
            let joined = pad.net != 0 && pad.net == other.net || !pad.number.is_empty() && pad.number == other.number;
            if std::ptr::eq(pad, other) || joined || other.attribute == PadAttrib::Npth || !shapes.bbox.inflated_by(reach).intersects(&hole.bbox(0)) {
                continue;
            }
            for copper in shapes.layers.values() {
                let mut actual = 0;
                if ShapeRef::Compound(copper).collide(&ShapeRef::Segment(&hole), reach, Some(&mut actual), None) {
                    least = Some(least.map_or(actual, |known| known.min(actual)));
                }
            }
        }
    }
    least
}
