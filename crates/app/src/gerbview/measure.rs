// Port of KiCad 10.0.8 gerbview/tools/gerbview_inspection_tool.cpp (MeasureTool) and common/preview_items/ruler_item.cpp (the distance, delta and angle that the ruler shows).

use kelvin_engine::geom::V2;
use kelvin_engine::gerber::NM_PER_IU;
use rune::{El, LineCap, Shape, canvas, el, row, text};

use super::super::model::{Units, length, length_text};
use super::super::{GERBER, State, View, tools};
use crate::theme::{radius, space, step, stroke, text as ty};

#[derive(Default)]
pub struct Measure {
    pub origin: Option<V2>,
    pub end: V2,
    pub fixed: bool,
    camera: Option<([f64; 2], f64, [f64; 2])>,
}

impl Measure {
    fn delta(&self) -> Option<(i64, i64)> {
        let origin = self.origin?;
        Some(((i64::from(self.end.x) - i64::from(origin.x)) * NM_PER_IU,
              (i64::from(origin.y) - i64::from(self.end.y)) * NM_PER_IU))
    }

    pub fn readout(&self, units: Units) -> String {
        let Some((dx, dy)) = self.delta() else { return "Click to start measuring".into() };
        let (x, unit) = length(dx, units);
        let angle = (dy as f64).atan2(dx as f64).to_degrees();
        format!("ΔX {x}   ΔY {} {unit}   {}", length(dy, units).0, crate::shell::model::angle_text(angle))
    }
}

impl State {
    pub fn toggle_measure(&mut self) {
        self.gerbview.measure = self.gerbview.measure.is_none().then(Measure::default);
    }

    pub fn measure_click(&mut self, at: V2) {
        let Some(m) = self.gerbview.measure.as_mut() else { return };
        if m.origin.is_none() || m.fixed {
            m.origin = Some(at);
            m.fixed = false;
        } else {
            m.fixed = true;
        }
        m.end = at;
    }

    pub fn cancel_measure(&mut self) -> bool {
        let Some(m) = self.gerbview.measure.as_mut() else { return false };
        if m.origin.take().is_some() {
            m.fixed = false;
        } else {
            self.gerbview.measure = None;
        }
        true
    }

    pub fn track_measure(&mut self) -> bool {
        let Some(m) = self.gerbview.measure.as_mut() else { return false };
        if self.ui.view != View::Gerber || m.origin.is_none() {
            return false;
        }
        let canvas = &self.canvases[GERBER];
        let camera = (canvas.center, canvas.points_per_nm, canvas.viewport());
        let moved = m.camera.replace(camera) != Some(camera);
        if !m.fixed && let Some(p) = self.ui.pointer {
            let [wx, wy] = canvas.world_at(p.map(f64::from));
            let end = V2::new(wx.round() as i32, wy.round() as i32);
            return std::mem::replace(&mut m.end, end) != end || moved;
        }
        moved
    }
}

pub(super) fn overlay(s: &State) -> Option<El> {
    let m = s.gerbview.measure.as_ref()?;
    let (dx, dy) = m.delta()?;
    let label = length_text((dx as f64).hypot(dy as f64).round() as i64, s.doc.cursor.units);
    let [w, h] = s.canvases[GERBER].viewport().map(|v| v as f32);
    let project = |at| {
        let [x, y] = tools::screen(s, at);
        [if s.gerbview.flip { w - x } else { x }, y]
    };
    let (a, b) = (project(m.origin?), project(m.end));
    let c = &s.theme.c;
    let line = Shape::new()
        .line(a, b, stroke::HAIRLINE + step::HALF, LineCap::Butt, c.overlay)
        .line(a, b, stroke::HAIRLINE, LineCap::Butt, c.ink);
    let width = space::FIELD_H * 5.0;
    let x = ((a[0] + b[0] - width) / 2.0).clamp(0.0, (w - width).max(0.0));
    let y = ((a[1] + b[1] - space::FIELD_H) / 2.0).clamp(0.0, (h - crate::shell::frame::ABOVE_PALETTE - space::FIELD_H).max(0.0));
    let badge = row().pin(Some(x), Some(y), None, None).w(width).justify_center()
        .child(row().h(space::FIELD_H).px(step::S2).items_center().radius(radius::ROW)
            .fill(c.overlay).border(0.5, c.edge).child(text(label).font(ty::FIGURE).color(c.ink)));
    Some(el().key("gerber-measure").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).inert()
        .child(canvas(line).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))).child(badge))
}
