// Port of KiCad 10.0.8 common/tool/common_tools.cpp (ZoomTool): a drag draws a rectangle and the view zooms to it; Escape ends the tool.

use kelvin_engine::geom::V2;
use rune::{Drag, Phase};

use super::{Active, select, world};
use crate::shell::{State, View};

pub fn start(s: &mut State) {
    if matches!(s.ui.view, View::Board | View::Schematic | View::Footprint | View::Symbol) {
        super::end_active(s);
        s.tools.select.cancel();
        s.tools.active = Some(Active::ZoomArea);
    }
}

pub fn primary(s: &mut State, d: &Drag) {
    match d.phase {
        Phase::Down => s.ui.marquee = None,
        Phase::Move => s.ui.marquee = Some([d.start_x, d.start_y, d.x, d.y]),
        Phase::Up => {
            s.ui.marquee = None;
            if !d.cancelled() && d.dx.hypot(d.dy) > select::DRAG_SLOP {
                finish(s, [d.start_x, d.start_y], [d.x, d.y]);
            }
        }
    }
}

pub fn finish(s: &mut State, from: [f32; 2], to: [f32; 2]) {
    if s.canvases[s.ui.view.canvas()].rotation_deg == 0.0 {
        let (a, b) = (world(s, from), world(s, to));
        s.zoom_to_area(V2::new(a.x.min(b.x), a.y.min(b.y)), V2::new(a.x.max(b.x), a.y.max(b.y)));
    } else {
        s.zoom_to_screen_rect(from, to);
    }
    s.tools.active = None;
}

pub fn cancel(s: &mut State) {
    s.ui.marquee = None;
    s.tools.active = None;
}
