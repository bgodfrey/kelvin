// Port of KiCad 10.0.8 pcbnew/tools/board_editor_control.cpp (DrillOrigin, DoSetDrillOrigin): one click sets the drill and place file origin and the tool ends; the reset action sets it to 0, 0. pcbnew/tools/pcb_control.cpp (GridResetOrigin): the grid origin goes back to 0, 0. common/tool/common_tools.cpp (GridSetOrigin): one click sets the grid origin and the tool ends.

use kelvin_engine::geom::V2;
use rune::{Drag, Mods, Phase};
use serde_json::json;

use super::{Active, select, world};
use crate::shell::{State, View};

pub fn start(s: &mut State, kind: &'static str) {
    let places = s.ui.view == View::Board || (s.ui.view == View::Footprint && kind == "grid" && s.footprint_editor.board.is_some());
    if places && s.engine.is_some() {
        super::end_active(s);
        s.tools.select.cancel();
        s.tools.active = Some(Active::Origin(kind));
    }
}

pub fn primary(s: &mut State, d: &Drag, mods: Mods, kind: &str) {
    if matches!(d.phase, Phase::Up) && !d.cancelled() && d.dx.hypot(d.dy) <= select::DRAG_SLOP {
        click(s, [d.x, d.y], mods, kind);
    }
}

pub fn click(s: &mut State, point: [f32; 2], mods: Mods, kind: &str) {
    let at = super::pick::snapped(s, world(s, point), mods);
    set(s, super::editor(s).mirror(s, at), kind);
    s.tools.active = None;
}

pub fn set(s: &mut State, at: V2, kind: &str) {
    if s.ui.view == View::Footprint && kind == "grid" {
        set_footprint_grid(s, at);
        return;
    }
    s.run_command("board.set_origin", json!({ "type": kind, "point": [at.x, at.y] }));
}

fn set_footprint_grid(s: &mut State, at: V2) {
    let editor = &mut s.footprint_editor;
    editor.grid_origin = at;
    if let Some(board) = editor.board.as_mut() {
        board.design.grid_origin = at;
    }
}

pub fn reset_grid(s: &mut State) {
    if s.ui.view == View::Footprint {
        set_footprint_grid(s, V2::ZERO);
    } else if s.ui.view == View::Board {
        s.run_command("board.set_origin", json!({ "type": "grid", "point": [0, 0] }));
    }
}
