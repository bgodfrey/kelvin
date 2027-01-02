use std::collections::HashSet;

use kelvin_engine::core::pcb_point_drag::Dragged;
use kelvin_engine::core::sch_drag::DragFrame;
use kelvin_engine::core::{Diff, ItemChange, Transaction};
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::properties::{self, ItemMut, ItemRef, Value};
use kelvin_engine::router::pns_kicad_iface::PreviewItem;
use kelvin_render::sch::SheetPatch;
use kelvin_render::Handle;
use rune::El;

use super::super::props::Picked;
use super::super::{BOARD, FOOTPRINT, SHEET, State, View};
use super::super::tools::{board::mirror, point_edit, route};
use super::edit::prepare;
use super::value::{self, Doc};
use crate::theme::schematic::sheet_colors;

const FARTHEST: u32 = i32::MAX.unsigned_abs() / 2;

#[derive(Default)]
pub struct TypedPlace {
    asked: Option<Asked>,
    tracks: Vec<PreviewItem>,
    shapes: Vec<Dragged>,
    redrawn: Vec<Kiid>,
    moved: Vec<(Vec<Handle>, V2)>,
    scene: u64,
    sheet: Option<SheetPatch>,
}

#[derive(Clone, PartialEq)]
struct Asked {
    view: View,
    revision: u64,
    row: String,
    ids: Vec<Kiid>,
    text: String,
    doc: Doc,
}

impl TypedPlace {
    #[cfg(test)]
    pub(super) fn tracks(&self) -> &[PreviewItem] {
        &self.tracks
    }

    #[cfg(test)]
    pub(super) fn shapes(&self) -> &[Dragged] {
        &self.shapes
    }

    fn on_sheet(&self) -> bool {
        self.sheet.is_some()
    }
}

fn is_place(row: &str) -> bool {
    matches!(row.rsplit_once(' '), Some(("Position" | "Start" | "Center" | "End", "X" | "Y")))
}

fn canvas(view: View) -> usize {
    if view == View::Footprint { FOOTPRINT } else { BOARD }
}

fn frame_of(diff: &Diff) -> DragFrame {
    let ids = |changes: &[ItemChange]| changes.iter().filter_map(|change| Kiid::parse(&change.id)).collect::<HashSet<_>>();
    DragFrame { changed: ids(&diff.added).into_iter().chain(ids(&diff.modified)).collect(), removed: ids(&diff.removed), ..DragFrame::default() }
}

pub(in crate::shell) fn overlay(s: &State) -> Option<Vec<El>> {
    let place = &s.ui.inspect_place;
    if place.redrawn.is_empty() && place.moved.is_empty() {
        return None;
    }
    let shapes = place.shapes.iter().enumerate().flat_map(|(k, shape)| point_edit::marks(s, shape, format!("typed-shape{k}")));
    Some(route::marks(s, &place.tracks).into_iter().chain(shapes).collect())
}

impl State {
    fn asked_place(&self) -> Option<Asked> {
        let draft = &self.ui.inspect;
        let row = draft.row.as_ref().filter(|row| is_place(row) && draft.popup.is_none())?;
        if self.tools.active.is_some() || self.sheet_ghost_shown() || self.ghost_board().is_some() {
            return None;
        }
        Some(Asked { view: self.ui.view, revision: self.engine.as_ref()?.revision(), row: row.clone(), ids: draft.ids.clone(), text: draft.field.text.clone(), doc: self.doc_kind() })
    }

    pub(in crate::shell) fn follow_typed_place(&mut self) -> bool {
        let asked = self.asked_place();
        if self.ui.inspect_place.asked == asked {
            return false;
        }
        let was_on_sheet = self.withdraw_typed_place();
        if let Some(asked) = &asked {
            match asked.view {
                View::Schematic => self.show_on_sheet(asked),
                View::Board | View::Footprint => self.show_on_board(asked),
                _ => {}
            }
        }
        self.ui.inspect_place.asked = asked;
        if was_on_sheet && !self.ui.inspect_place.on_sheet() {
            self.emphasize();
        }
        true
    }

    pub(in crate::shell) fn withdraw_typed_place(&mut self) -> bool {
        let place = std::mem::take(&mut *self.ui.inspect_place);
        let Some(asked) = place.asked else { return false };
        if let Some(waker) = &self.waker {
            waker();
        }
        if !place.redrawn.is_empty() {
            point_edit::hide(self, canvas(asked.view), &[]);
        }
        let scene = &mut self.canvases[canvas(asked.view)].scene;
        if scene.serial() == place.scene {
            for (handles, by) in place.moved {
                scene.translate_all(&handles, -by);
            }
        }
        let Some(patch) = place.sheet else { return false };
        patch.undo(&mut self.canvases[SHEET].scene);
        true
    }

    fn placing(&self, asked: &Asked) -> Option<(Vec<Picked<'_>>, Value, Transaction)> {
        let mut picked = self.picked(&asked.ids);
        picked.retain(|p| properties::find_for(&p.cx(), &p.item, &asked.row).is_some());
        let ids: Vec<Kiid> = picked.iter().filter_map(|p| p.item.uuid()).collect();
        let mut typed = None;
        let tx = prepare(&picked, &ids, &asked.row, asked.doc, |prop| value::parse(prop, &asked.text, asked.doc).inspect(|value| typed = Some(value.clone()))).ok()??;
        Some((picked, typed?, tx))
    }

    fn show_on_board(&mut self, asked: &Asked) {
        let library = asked.view == View::Footprint;
        let board = if library { self.footprint_editor.board.as_ref() } else { self.engine.as_ref().map(|engine| engine.design().pcb()) };
        let Some(mut place) = board.and_then(|board| self.placed(asked, board, !library && !self.ui.pcbnew.editing_allow_free_pads)) else { return };
        let Some(pcb) = (if library { self.footprint_editor.pcb.as_ref() } else { self.pcb.as_deref() }) else { return };
        let moves: Vec<(Vec<Handle>, V2)> = place.moves.drain(..).map(|(id, by)| (pcb.painted(&id).iter().flat_map(|&item| pcb.handles(item)).copied().collect(), mirror(self, by))).collect();
        let mut once = HashSet::new();
        if !moves.iter().flat_map(|(handles, _)| handles).all(|handle| once.insert(handle)) {
            return;
        }
        let index = canvas(asked.view);
        for (handles, by) in &moves {
            self.canvases[index].scene.translate_all(handles, *by);
        }
        if !place.redrawn.is_empty() {
            point_edit::hide(self, index, &place.redrawn);
        }
        *self.ui.inspect_place = TypedPlace { tracks: place.tracks, shapes: place.shapes, redrawn: place.redrawn, moved: moves, scene: self.canvases[index].scene.serial(), ..TypedPlace::default() };
    }

    fn placed(&self, asked: &Asked, board: &Board, pads_carry_footprints: bool) -> Option<Placed> {
        let (picked, value, _) = self.placing(asked)?;
        let row = asked.row.as_str();
        let error = board.design.max_error;
        let mut out = Placed::default();
        for p in &picked {
            let id = p.item.uuid()?;
            let (Value::Int(to), Value::Int(from)) = (&value, properties::get(&p.cx(), &p.item, row).ok()?) else { return None };
            if to.unsigned_abs().max(from.unsigned_abs()) > FARTHEST {
                return None;
            }
            match p.item {
                ItemRef::Track(track) => {
                    let mut track = track.clone();
                    properties::set(&p.cx(), &mut ItemMut::Track(&mut track), row, value.clone()).ok()?;
                    out.tracks.push(route::track_item(&track, error));
                    out.redrawn.push(id);
                }
                ItemRef::PcbShape(shape) if !row.starts_with("Position") => {
                    let mut shape = shape.clone();
                    properties::set(&p.cx(), &mut ItemMut::PcbShape(&mut shape), row, value.clone()).ok()?;
                    out.shapes.push(Dragged::Shape(shape, error));
                    out.redrawn.push(id);
                }
                ItemRef::Footprint(_) | ItemRef::Pad(_) | ItemRef::Via(_) | ItemRef::PcbShape(_) | ItemRef::PcbText(_) | ItemRef::PcbField(_) | ItemRef::PcbTextBox(_) | ItemRef::PcbTable(_) | ItemRef::ReferenceImage(_) | ItemRef::Barcode(_) | ItemRef::Target(_) | ItemRef::Point(_) => {
                    let by = if row.ends_with('X') { V2::new(to - from, 0) } else { V2::new(0, to - from) };
                    let holder = board.footprints.iter().find(|footprint| pads_carry_footprints && footprint.pads.iter().any(|pad| pad.uuid == id));
                    out.moves.push((holder.map_or(id, |footprint| footprint.uuid), by));
                }
                _ => return None,
            }
        }
        Some(out)
    }

    fn show_on_sheet(&mut self, asked: &Asked) {
        let Some((_, _, tx)) = self.placing(asked) else { return };
        if !self.sheets.as_ref().is_some_and(|sheets| sheets.owns(&self.canvases[SHEET].scene)) {
            self.rebuild_sheet();
            if self.ui.inspect_place.on_sheet() {
                return;
            }
        }
        let colors = sheet_colors(self.ui.layer_colors, &self.theme.c, self.ui.user_theme.as_deref());
        let (Some(engine), Some(sheets)) = (self.engine.as_mut(), self.sheets.as_mut()) else { return };
        let Some((before, dangling)) = engine.design().schematic.as_ref().map(|schematic| sheets.drag_base(schematic)) else { return };
        let shown = engine.preview_batch_with(&tx.calls, |design, diff| {
            let frame = frame_of(diff);
            sheets.drag_paint(design, colors, &self.ui.eeschema, &before, &dangling, &frame).map(|paint| (frame, paint))
        });
        let Ok((_, Some((frame, paint)))) = shown else { return };
        let scene = &mut self.canvases[SHEET].scene;
        self.ui.inspect_place.sheet = Some(sheets.drag_patch(scene, paint, &frame));
        scene.dim_normal = true;
    }
}

#[derive(Default)]
struct Placed {
    tracks: Vec<PreviewItem>,
    shapes: Vec<Dragged>,
    redrawn: Vec<Kiid>,
    moves: Vec<(Kiid, V2)>,
}
