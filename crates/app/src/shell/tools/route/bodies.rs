use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_render::Handle;

use super::super::super::{BOARD, State};
use super::super::{Active, board, editor};

#[derive(Clone)]
pub struct Carried {
    part: Kiid,
    handles: Vec<Handle>,
    by: V2,
}

pub(super) fn follow(s: &mut State) {
    let dragging = matches!(&s.tools.active, Some(Active::Route(r)) if r.dragging);
    if dragging && super::lent(s) {
        return;
    }
    let origin = editor(s).mirror(s, V2::ZERO);
    let moved: Vec<(Kiid, V2)> = s.engine.as_ref().filter(|_| dragging).map(|engine| engine.route_moved_parts()).unwrap_or_default();
    let moved: Vec<(Kiid, V2)> = moved.into_iter().map(|(part, by)| (part, editor(s).mirror(s, by) - origin)).collect();
    let Some(pcb) = s.pcb.as_mut() else { return };
    let mut carried = std::mem::take(&mut pcb.carried);
    let new: Vec<Kiid> = moved.iter().map(|&(part, _)| part).filter(|part| carried.iter().all(|c| c.part != *part)).collect();
    carried.extend(new.into_iter().map(|part| Carried { part, handles: board::part_handles(pcb, part), by: V2::ZERO }));
    let scene = &mut s.canvases[BOARD].scene;
    for body in &mut carried {
        let by = moved.iter().find(|(part, _)| *part == body.part).map_or(V2::ZERO, |&(_, by)| by);
        scene.translate_all(&body.handles, by - body.by);
        body.by = by;
    }
    carried.retain(|body| body.by != V2::ZERO);
    pcb.carried = carried;
}

pub fn put_back(s: &mut State) {
    let Some(pcb) = s.pcb.as_mut() else { return };
    for body in std::mem::take(&mut pcb.carried) {
        s.canvases[BOARD].scene.translate_all(&body.handles, -body.by);
    }
}

pub(super) fn refresh_shades(s: &mut State, cursor: V2) {
    let Some(Active::Route(r)) = &s.tools.active else { return };
    if !r.dragging || r.drag_footprints.is_empty() {
        return;
    }
    let (from, to) = (editor(s).mirror(s, r.drag_origin), editor(s).mirror(s, cursor));
    let offset = s.engine.as_ref().and_then(|engine| engine.route_part_offset()).unwrap_or(to - from);
    let shades = super::super::courtyard::shades(s, &r.drag_footprints, (i64::from(offset.x), i64::from(offset.y)), false);
    let ratsnest = super::super::inline_drag::lines(s);
    let Some(Active::Route(r)) = &mut s.tools.active else { return };
    r.shades = shades;
    r.shaded_at = cursor;
    r.dynamic_ratsnest = ratsnest;
}

pub fn reshade(s: &mut State) {
    let Some(Active::Route(r)) = &s.tools.active else { return };
    let cursor = r.shaded_at;
    refresh_shades(s, cursor);
}
