// Port of KiCad 10.0.8 common/tool/edit_constraints.cpp (EC_CONVERGING) as the point editor of pcbnew/tools/pcb_point_editor.cpp uses it for the sides of a polygon or a zone.

use kelvin_engine::core::Call;
use kelvin_engine::geom::V2;
use kelvin_engine::geom::vector2d::V2D;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::edit_constraints::{Converging, PolygonLineMode};
use rune::Mods;
use serde_json::json;

use super::super::{Active, grid, grid_snapping, per_point, world};
use super::{Source, arc_edit_mode, arc_mode_name, nm_per_iu, position};
use crate::shell::State;
use crate::shell::feedback::Kind;

#[derive(Clone, Debug)]
pub(super) struct PolygonLine {
    constraint: Converging,
    origin: usize,
    end: usize,
    current: (V2, V2),
}

pub(super) fn start(s: &State, id: Kiid, line: usize) -> Option<Box<PolygonLine>> {
    let found = s.engine.as_ref()?.query(Source::Board.edit_points(), &Source::Board.args(id)).ok()?;
    if !found["outline"].as_bool().unwrap_or(false) {
        return None;
    }
    let nm = nm_per_iu(s);
    let points: Vec<V2> = found["points"].as_array()?.iter().map(|point| position(point, nm)).collect::<Option<_>>()?;
    let lines = found["lines"].as_array()?;
    let ends: Vec<(usize, usize)> = lines.iter().map(|line| Some((line["origin"].as_u64()? as usize, line["end"].as_u64()? as usize))).collect::<Option<_>>()?;
    let (origin, end) = *ends.get(line)?;
    let prev_origin = ends.iter().find(|(_, to)| *to == origin)?.0;
    let next_end = ends.iter().find(|(from, _)| *from == end)?.1;
    let center = position(&lines[line]["center"], nm)?;
    let constraint = Converging::new(*points.get(origin)?, *points.get(end)?, *points.get(prev_origin)?, *points.get(next_end)?, center, prev_origin == next_end, PolygonLineMode::Converging);
    Some(Box::new(PolygonLine { constraint, origin, end, current: (points[origin], points[end]) }))
}

pub(super) fn moved(s: &mut State, point: [f32; 2], mods: Mods) -> bool {
    let Some(Active::PointEdit(edit)) = &s.tools.active else { return false };
    let Some(mut line) = edit.polygon.clone() else { return false };
    let (id, mut held, grab) = (edit.id, edit.held, edit.grab);
    line.constraint.mode = if mods.cmd { PolygonLineMode::FixedLength } else { PolygonLineMode::Converging };
    let kind = grid::selection_grid(s, &[id]);
    let nm = nm_per_iu(s);
    let seen = |s: &State, at: V2| super::super::editor(s).mirror(s, at);
    let mut at = seen(s, world(s, point) - grab);
    if !mods.cmd && grid_snapping(s) {
        let step = grid::grid_size(s, kind) as f64 / nm;
        if let Some(snapped) = line.constraint.snap_along_perpendicular(at, V2D::new(step, step)) {
            at = snapped;
        }
    }
    let (mut origin, mut end) = line.constraint.apply(at, line.current.0, line.current.1);
    let center = origin / 2.0 + end / 2.0;
    let mut probe = grid::Snapper::default();
    let (anchor, found) = grid::best_snap_on(s, seen(s, center), mods, &mut probe, &|_| true, kind);
    let anchor = seen(s, anchor);
    let mut cursor = None;
    if anchor != center {
        let (anchored_origin, anchored_end) = line.constraint.apply(anchor, line.current.0, line.current.1);
        let projected = anchored_origin / 2.0 + anchored_end / 2.0;
        let tolerance = 5.0 * per_point(s);
        if f64::from(projected.x - anchor.x).hypot(f64::from(projected.y - anchor.y)) <= tolerance {
            (origin, end) = (anchored_origin, anchored_end);
            cursor = found;
        }
    }
    let mut applied = Ok(());
    for (_k, (index, to)) in [(line.origin, origin), (line.end, end)].into_iter().enumerate() {
        let mut args = Source::Board.args(id);
        args["point"] = json!(index);
        args["to"] = json!([(f64::from(to.x) * nm).round() as i64, (f64::from(to.y) * nm).round() as i64]);
        args["arc_mode"] = json!(arc_mode_name(arc_edit_mode(s)));
        let call = Call { command: Source::Board.move_point().into(), args };
        let append = super::super::on_top(s, held);
        applied = s.engine_apply_with(call, append).map(|changed| {
            if changed.is_some() {
                held = super::super::revision(s);
            }
        });
        if applied.is_err() {
            break;
        }
    }
    match applied {
        Ok(()) => {
            line.current = (origin, end);
            if let Some(Active::PointEdit(edit)) = &mut s.tools.active {
                edit.polygon = Some(line);
                edit.cursor = cursor;
                edit.held = held;
            }
            true
        }
        Err(message) => {
            s.tools.active = None;
            s.say(Kind::Refusal { near: None }, "Point editor", message);
            false
        }
    }
}
