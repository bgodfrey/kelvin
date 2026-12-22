// Port of Backplane KiCad bp.17.3 pcbnew/router/pns_sketch_router.cpp (SKETCH_ROUTER::PadExits).

use crate::geom::trigo::rotate_point_d;
use crate::geom::vector2d::{V2, V2D};
use crate::pcb::footprint::Footprint;
use crate::pcb::layer::{Lset, B_CU, F_CU};
use crate::pcb::pad::Pad;
use crate::pcb::shape_geom::geom_angle;
use crate::pcb::padstack::PadShape;
use crate::router::pns_item::{ItemId, SOLID_T};
use crate::router::pns_node::World;

use super::geometry::{diagonal, step};
use super::{SketchExit, SketchRouter};

struct PadBox {
    half: V2D,
    round: bool,
    ux: V2D,
    uy: V2D,
    local: V2D,
    outward: Option<V2D>,
}

impl PadBox {
    fn new(footprint: &Footprint, pad: &Pad, anchor: V2) -> Option<PadBox> {
        let copper = pad.padstack.layer_set.and(Lset::all_cu());
        let layer = if pad.is_on_layer(F_CU) {
            F_CU
        } else if pad.is_on_layer(B_CU) {
            B_CU
        } else {
            *copper.seq().first()?
        };
        let size = pad.size(layer);
        let half = V2D::new(f64::from(size.x) / 2.0, f64::from(size.y) / 2.0);
        if half.x <= 0.0 || half.y <= 0.0 {
            return None;
        }

        let shape = pad.shape(layer);
        let angle = geom_angle(pad.padstack.orientation);
        let turned = |x: f64, y: f64| {
            let mut axis = V2D::new(x, y);
            rotate_point_d(&mut axis, angle);
            axis
        };
        let mut outward = None;
        if footprint.pads.len() >= 2 {
            let sum = footprint.pads.iter().fold(V2D::new(0.0, 0.0), |sum, other| sum + other.pos.to_v2d());
            let from_center = pad.pos.to_v2d() - sum / footprint.pads.len() as f64;
            outward = Some(from_center).filter(|out| out.euclidean_norm() >= half.x.min(half.y));
        }
        Some(PadBox {
            half,
            round: shape == PadShape::Circle || (shape == PadShape::Oval && size.x == size.y),
            ux: turned(1.0, 0.0),
            uy: turned(0.0, 1.0),
            local: (anchor - pad.shape_pos(layer)).to_v2d(),
            outward,
        })
    }

    fn penalty(&self, dir: V2D) -> Option<i32> {
        if self.outward.is_some_and(|out| dir.dot(out.resize(1.0)) < -0.5) {
            return None;
        }
        if self.round {
            return Some(0);
        }
        if dir.dot(self.ux).abs() <= 0.92 && dir.dot(self.uy).abs() <= 0.92 {
            return None;
        }
        let aspect = self.half.x.max(self.half.y) / self.half.x.min(self.half.y);
        let long_axis = if self.half.x >= self.half.y { self.ux } else { self.uy };
        Some(if aspect > 1.25 && dir.dot(long_axis).abs() <= 0.92 { 2000000 } else { 0 })
    }

    fn edge(&self, dir: V2D) -> f64 {
        if self.round {
            return self.half.x + self.local.euclidean_norm();
        }
        let mut edge = f64::MAX;
        for (axis, half) in [(self.ux, self.half.x), (self.uy, self.half.y)] {
            let along = dir.dot(axis);
            if along.abs() > 1e-9 {
                edge = edge.min((if along > 0.0 { half } else { -half } - self.local.dot(axis)) / along);
            }
        }
        edge.max(0.0)
    }
}

impl SketchRouter<'_> {
    pub(super) fn pad_exits(&self, world: &World<'_>, item: ItemId, anchor: V2, width: i32, strict: bool) -> Vec<SketchExit> {
        let item = world.item(item);
        let known = item.parent().filter(|_| item.of_kind(SOLID_T)).and_then(|parent| self.pads.get(&parent.uuid));
        let Some(pad) = known.and_then(|(footprint, pad)| PadBox::new(footprint, pad, anchor)) else { return Vec::new() };

        let exits = |strict: bool| -> Vec<SketchExit> {
            (0..8)
                .filter(|dir| !(self.orthogonal && diagonal(*dir)))
                .filter_map(|dir| {
                    let along = step(dir).to_v2d().resize(1.0);
                    let penalty = if strict { pad.penalty(along)? } else { 0 };
                    let edge = pad.edge(along).ceil() as i32;
                    Some(SketchExit { dir, length: edge + width, penalty, min_length: edge + width / 2 })
                })
                .collect()
        };
        let found = exits(strict);
        if found.is_empty() && strict { exits(false) } else { found }
    }
}
