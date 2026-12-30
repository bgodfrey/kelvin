use kelvin_engine::core::sch_drag::DragSession;
use kelvin_engine::sch::screen::SchItem;
use kelvin_render::sch::{Dangling, SheetPatch};

use super::super::net_collision::NetCollision;
use super::*;
use crate::theme::schematic::sheet_colors;

pub(super) struct DragPreview {
    session: DragSession,
    before: Vec<SchItem>,
    dangling: Dangling,
    patch: Option<SheetPatch>,
}

impl DragPreview {
    pub(super) fn withdraw(self, s: &mut State) {
        if let Some(patch) = self.patch {
            patch.undo(&mut s.canvases[SHEET].scene);
            s.emphasize();
        }
    }
}

fn open(s: &State, ids: &[Kiid], ends: &[Kiid]) -> Option<Box<DragPreview>> {
    let (engine, sheets) = (s.engine.as_ref()?, s.sheets.as_ref()?);
    let session = engine.drag_session(ids, ends, sheet_of(s).1.as_deref()).ok()?;
    let (before, dangling) = sheets.drag_base(engine.design().schematic.as_ref()?);
    Some(Box::new(DragPreview { session, before, dangling, patch: None }))
}

fn show(s: &mut State, preview: &mut DragPreview, dx: i64, dy: i64) -> Option<NetCollision> {
    if !s.sheets.as_ref()?.owns(&s.canvases[SHEET].scene) {
        s.rebuild_sheet();
    }
    if let Some(patch) = preview.patch.take() {
        patch.undo(&mut s.canvases[SHEET].scene);
    }
    let colors = sheet_colors(s.ui.layer_colors, &s.theme.c, s.ui.user_theme.as_deref());
    let (engine, sheets) = (s.engine.as_mut()?, s.sheets.as_mut()?);
    let (frame, paint) = engine
        .drag_frame(&preview.session, dx, dy, |design, frame| sheets.drag_paint(design, colors, &s.ui.eeschema, &preview.before, &preview.dangling, frame))
        .ok()?;
    let scene = &mut s.canvases[SHEET].scene;
    preview.patch = Some(sheets.drag_patch(scene, paint?, &frame));
    scene.dim_normal = !s.selected.is_empty();
    Some(NetCollision::of(frame.markers))
}

pub(super) fn preview_drag(s: &mut State) {
    let Some(Active::Move(m)) = &mut s.tools.active else { return };
    let kept = m.preview.take();
    let Some(Active::Move(m)) = &s.tools.active else { return };
    let (dx, dy) = offset(s, m);
    let ids = &m.ids;
    let ends = if m.pin_wiring() { ids.clone() } else { Vec::new() };
    let Some(mut preview) = kept.or_else(|| open(s, &ids, &ends)) else { return };
    let shown = show(s, &mut preview, dx, dy);
    let Some(Active::Move(m)) = &mut s.tools.active else { return };
    if let Some(found) = shown {
        m.net_collision = found;
        m.preview = Some(preview);
    }
}
