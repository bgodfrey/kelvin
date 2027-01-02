// Port of KiCad 10.0.8 pcbnew/tools/pcb_point_editor.cpp (OnSelectionChange: the held item follows the pointer in the view, and the commit is pushed when the button is released).

use kelvin_engine::backplane::compatible;
use kelvin_engine::core::Call;
use kelvin_engine::core::pcb_point_drag::Dragged;
use kelvin_engine::geom::V2;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::pcb::shape_geom::geom_chain;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::layer::{B_CU, F_CU};
use kelvin_engine::pcb::point_editor::Edited;
use kelvin_engine::pcb::shape::ShapeType;
use rune::{El, Shape, canvas};
use serde_json::Value;

use super::super::draw::halo_stroke;
use super::super::{Active, draw_marks, editor, pad_tool, screen};
use super::Target;
use crate::shell::model::{LayerId, compact_length};
use crate::theme::{marks::preview_halo, step};
use crate::shell::{BOARD, FOOTPRINT, State};

pub(super) type Move = (Target, V2, Call);

pub(super) struct Preview {
    revision: u64,
    grabbed: Dragged,
    dragged: Dragged,
    points: Value,
    moves: Vec<Move>,
}

impl Preview {
    pub(super) fn points(&self) -> &Value {
        &self.points
    }
}

pub(super) fn grab(s: &State, id: Kiid) -> Option<Box<Preview>> {
    if s.board_lock().is_some() {
        return None;
    }
    let engine = s.engine.as_ref()?;
    let dragged = Dragged::grab(engine.design(), id)?;
    let points = dragged.edit_points();
    Some(Box::new(Preview { revision: engine.revision(), grabbed: dragged.clone(), dragged, points, moves: Vec::new() }))
}

fn active(s: &State) -> Option<(Kiid, &Preview)> {
    match &s.tools.active {
        Some(Active::PointEdit(edit)) => Some((edit.id, edit.preview.as_deref()?)),
        _ => None,
    }
}

pub(super) fn of(s: &State, id: Kiid) -> Option<&Preview> {
    active(s).filter(|(held, _)| *held == id).map(|(_, preview)| preview)
}

pub(super) fn show(s: &mut State, moves: &[Move]) -> bool {
    let Some(Active::PointEdit(edit)) = &mut s.tools.active else { return false };
    let id = edit.id;
    let Some(preview) = edit.preview.as_deref_mut() else { return false };
    let starts = preview.moves.is_empty();
    if preview.moves.iter().map(|(_, to, _)| to).eq(moves.iter().map(|(_, to, _)| to)) {
        return true;
    }
    preview.dragged = preview.grabbed.clone();
    for &(target, to, ref call) in moves {
        let edited = match target {
            Target::Point(index) => Edited::Point(index),
            Target::Line(index) => Edited::Line(index),
        };
        preview.dragged.drag(edited, to, call.args["arc_mode"].as_str().unwrap_or_default());
    }
    preview.points = preview.dragged.edit_points();
    preview.moves = moves.to_vec();
    if starts && !matches!(preview.dragged, Dragged::Zone(_)) {
        hide(s, editor(s).canvas(), &[id]);
    }
    true
}

pub(super) fn end(s: &mut State) -> Vec<Move> {
    let Some(Active::PointEdit(edit)) = &mut s.tools.active else { return Vec::new() };
    let id = edit.id;
    let Some(preview) = edit.preview.take() else { return Vec::new() };
    if !preview.moves.is_empty() {
        hide(s, editor(s).canvas(), &[]);
    }
    if stands(s, id, &preview) { preview.moves } else { Vec::new() }
}

// Forced by Backplane: agents edit the board while a person holds a handle, so only a change of the held item drops the drag.
fn stands(s: &State, id: Kiid, preview: &Preview) -> bool {
    super::super::revision(s) == Some(preview.revision)
        || compatible() && s.engine.as_ref().and_then(|engine| Dragged::grab(engine.design(), id)).is_some_and(|now| now.edit_points() == preview.grabbed.edit_points())
}

pub(in crate::shell) fn hide(s: &mut State, canvas: usize, ids: &[Kiid]) {
    if canvas == FOOTPRINT {
        if let Some(pcb) = s.footprint_editor.pcb.as_mut() {
            pcb.hide(&mut s.canvases[FOOTPRINT].scene, ids);
        }
    } else if let Some(pcb) = s.pcb.as_mut() {
        pcb.hide(&mut s.canvases[BOARD].scene, ids);
    }
}

pub(super) fn overlay(s: &State) -> Vec<El> {
    let Some((_, preview)) = active(s).filter(|(_, preview)| !preview.moves.is_empty()) else { return Vec::new() };
    marks(s, &preview.dragged, "point-preview".to_owned())
}

pub(in crate::shell) fn marks(s: &State, dragged: &Dragged, key: String) -> Vec<El> {
    let project = |at| screen(s, editor(s).mirror(s, at));
    let path = |points: &[V2]| points.iter().copied().map(project).collect::<Vec<_>>();
    let (outlines, layer, filled, closed) = match dragged {
        Dragged::Zone(zone) => (zone.outline.iter().map(|chain| path(&chain.points)).collect(), None, false, true),
        Dragged::Shape(shape, error) => {
            let base = &shape.base;
            let (paths, closed) = match base.shape {
                ShapeType::Segment => (vec![path(&[base.start, base.end])], false),
                ShapeType::Rectangle => (vec![path(&base.rect_corners())], true),
                ShapeType::Circle => {
                    let [x, y] = project(base.start);
                    let [a, b] = project(base.end);
                    (vec![super::super::draw::circle([x, y], (a - x).hypot(b - y))], true)
                }
                ShapeType::Arc => (vec![super::arc_screen_points(project(base.start), project(base.arc_mid()), project(base.end))], false),
                ShapeType::Bezier => (vec![path(&base.bezier_points(*error))], false),
                ShapeType::Ellipse | ShapeType::EllipseArc => (vec![path(&base.ellipse_points(*error))], base.shape == ShapeType::Ellipse),
                ShapeType::Poly => (base.poly.iter().flatten().map(|chain| path(&chain.points)).collect(), true),
            };
            (paths, Some(shape.layer), base.is_any_fill(), closed)
        }
        Dragged::Pad(pad) => (pad_tool::outlines(pad).iter().map(|outline| path(outline)).collect(), Some(if pad.padstack.layer_set.contains(F_CU) { F_CU } else { B_CU }), true, true),
    };
    let c = &s.theme.c;
    let ink = layer.map_or(c.accent, |layer| s.layer_color(LayerId(layer.0 as u8)));
    let halo = preview_halo(c.ground);
    let mut shape = Shape::new();
    if filled {
        let fill = ink.alpha(draw_marks::PREVIEW_FILL);
        if let Dragged::Shape(item, _) = dragged
            && item.base.poly.iter().any(|polygon| polygon.len() > 1)
        {
            let mut set = ShapePolySet::new();
            for polygon in &item.base.poly {
                set.add_polygon(&polygon.iter().map(geom_chain).collect::<Vec<_>>());
            }
            set.cache_triangulation(false, false);
            for index in 0..set.triangulated_poly_count() {
                let polygon = set.triangulated_polygon(index as i32);
                for i in 0..polygon.get_triangle_count() {
                    let (a, b, c) = polygon.get_triangle(i);
                    shape = shape.fill(path(&[a, b, c]), fill);
                }
            }
        } else {
            for shown in &outlines {
                shape = shape.fill(shown.clone(), fill);
            }
        }
    }
    for shown in outlines {
        shape = halo_stroke(shape, shown, closed, draw_marks::PREVIEW_OUTLINE, ink, halo);
    }
    let mut out = vec![canvas(shape).key(key).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))];
    if let Dragged::Pad(pad) = dragged {
        let size = pad.size(F_CU);
        let [at_x, at_y] = screen(s, editor(s).mirror(s, pad.pos));
        let words = format!("{} × {}", compact_length(i64::from(size.x), s.doc.cursor.units), compact_length(i64::from(size.y), s.doc.cursor.units));
        out.push(draw_marks::value_pill(s, words, [at_x + step::S3, at_y + step::S3]));
    }
    out
}
