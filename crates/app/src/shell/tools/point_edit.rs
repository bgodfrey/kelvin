// Port of KiCad 10.0.8 pcbnew/tools/pcb_point_editor.cpp and eeschema/tools/sch_point_editor.cpp: Main (the handles of the one selected shape or zone follow the selection; a press on a handle drags it, snapped to the grid, and the release ends one edit; cancel puts the shape back) and changeArcEditMode (the cycle of the arc editing mode).

use std::borrow::Cow;

use kelvin_engine::action::grid_helper::GridHelperGrids;
use kelvin_engine::core::Call;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::edit_constraints::EditConstraint;
use rune::{Cursor, CursorImage, Drag, El, LineCap, Mods, Phase, Shape, canvas};
use serde_json::{Value, json};

use super::draw::halo_stroke;
use super::draw_marks;
use super::grid::{self, Snapper};
use super::{Active, per_point, screen, world};
use super::board;
use crate::theme::{marks::preview_halo, step};
use crate::shell::{State, View};
use crate::shell::feedback::Kind;

mod polygon;
mod preview;
pub(in crate::shell) use preview::{hide, marks};

#[cfg(test)]
mod drag_tests;

const HANDLE_MARGIN: f64 = 12.0;
const HANDLE_HALF: f32 = 5.0;
const HANDLE_HOVER_HALF: f32 = 7.0;
const NWSE: CursorImage = CursorImage::png(include_bytes!("../../../assets/cursors/resize_nwse.png"), [16.0, 16.0]);
const NESW: CursorImage = CursorImage::png(include_bytes!("../../../assets/cursors/resize_nesw.png"), [16.0, 16.0]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Point(usize),
    Line(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Source {
    Board,
    Sheet,
    Symbol { library: String, symbol: String },
}

impl Source {
    fn edit_points(&self) -> &'static str {
        match self {
            Source::Board => "board_item.edit_points",
            Source::Sheet => "sch_item.edit_points",
            Source::Symbol { .. } => "lib_shape.edit_points",
        }
    }

    fn move_point(&self) -> &'static str {
        match self {
            Source::Board => "board_item.move_point",
            Source::Sheet => "sch_item.move_point",
            Source::Symbol { .. } => "lib_shape.move_point",
        }
    }

    fn args(&self, id: Kiid) -> Value {
        let mut args = json!({ "id": id.to_string() });
        if let Source::Symbol { library, symbol } = self {
            args["library"] = json!(library);
            args["symbol"] = json!(symbol);
        }
        args
    }
}

impl PointEdit {
    pub fn target(&self) -> Target {
        self.target
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Seen {
    point: [f32; 2],
    mods: Mods,
    center: [f64; 2],
    scale: f64,
    rotation: f64,
}

pub struct PointEdit {
    id: Kiid,
    source: Source,
    target: Target,
    held: Option<u64>,
    pub(super) snapper: Snapper,
    cursor: Option<grid::Anchor>,
    constrainer: V2,
    grab: V2,
    last: Option<Seen>,
    pending: Option<([f32; 2], Mods)>,
    polygon: Option<Box<polygon::PolygonLine>>,
    preview: Option<Box<preview::Preview>>,
}

fn source(s: &State) -> Option<Source> {
    match s.ui.view {
        View::Board if board::host(s).is_some_and(|host| !host.footprint_editor) => Some(Source::Board),
        View::Footprint if board::host(s).is_some() => Some(Source::Board),
        View::Schematic => Some(Source::Sheet),
        View::Symbol => {
            let (library, symbol) = s.symbol_editor.open.as_deref()?.split_once(':')?;
            Some(Source::Symbol { library: library.to_owned(), symbol: symbol.to_owned() })
        }
        _ => None,
    }
}

fn editable_item(s: &State) -> Option<(Kiid, Source)> {
    let source = source(s)?;
    let mut ids = s.selected.iter();
    let id = *ids.next()?;
    ids.next().is_none().then_some((id, source))
}

fn nm_per_iu(s: &State) -> f64 {
    super::editor(s).nm_per_iu()
}

fn position(value: &Value, nm_per_iu: f64) -> Option<V2> {
    let pair = value.as_array()?;
    let iu = |value: &Value| i32::try_from((value.as_i64()? as f64 / nm_per_iu).round() as i64).ok();
    Some(V2::new(iu(pair.first()?)?, iu(pair.get(1)?)?))
}

pub fn handles(s: &State) -> Vec<(Target, V2)> {
    let Some((id, source)) = editable_item(s) else { return Vec::new() };
    handles_of(s, id, &source)
}

fn edit_points<'a>(s: &'a State, id: Kiid, source: &Source) -> Option<Cow<'a, Value>> {
    if let Some(shown) = preview::of(s, id) {
        return Some(Cow::Borrowed(shown.points()));
    }
    s.engine.as_ref()?.query(source.edit_points(), &source.args(id)).ok().map(Cow::Owned)
}

fn handles_of(s: &State, id: Kiid, source: &Source) -> Vec<(Target, V2)> {
    let Some(found) = edit_points(s, id, source) else { return Vec::new() };
    let nm = nm_per_iu(s);
    let points = found["points"].as_array().into_iter().flatten().filter_map(|point| position(point, nm)).enumerate().map(|(index, at)| (Target::Point(index), at));
    let lines = found["lines"].as_array().into_iter().flatten().enumerate().filter_map(|(index, line)| Some((Target::Line(index), position(&line["center"], nm)?)));
    points.chain(lines).map(|(target, at)| (target, super::editor(s).mirror(s, at))).collect()
}

fn get_45_degree_constrainer(s: &State, id: Kiid, source: &Source, target: Target) -> Option<V2> {
    let Target::Point(index) = target else { return None };
    let found = edit_points(s, id, source)?;
    position(found["constrainers"].as_array()?.get(index)?, nm_per_iu(s)).map(|at| super::editor(s).mirror(s, at))
}

fn hit(s: &State, [point_x, point_y]: [f32; 2]) -> Option<(Kiid, Source, Target)> {
    let (id, source) = editable_item(s)?;
    let margin = HANDLE_MARGIN;
    handles_of(s, id, &source)
        .into_iter()
        .map(|(target, at)| {
            let shown = screen(s, at);
            (target, f64::from(shown[0] - point_x).hypot(f64::from(shown[1] - point_y)))
        })
        .filter(|(_, distance)| *distance <= margin)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(target, _)| (id, source, target))
}

pub fn on_handle(s: &State, point: [f32; 2]) -> bool {
    hit(s, point).is_some()
}

pub fn corner_under_pointer(s: &State) -> Option<V2> {
    let (id, source, target) = hit(s, s.ui.pointer?)?;
    handles_of(s, id, &source).into_iter().find_map(|(found, at)| (found == target && matches!(target, Target::Point(_))).then_some(at))
}

pub fn handle_under_pointer(s: &State, midpoint: bool) -> Option<(Kiid, usize, V2)> {
    let (id, source, target) = hit(s, s.ui.pointer?)?;
    if source != Source::Board {
        return None;
    }
    let at = handles_of(s, id, &source).into_iter().find_map(|(found, at)| (found == target).then_some(at))?;
    let at = super::editor(s).mirror(s, at);
    let nm = nm_per_iu(s);
    let at = V2::new((f64::from(at.x) * nm).round() as i32, (f64::from(at.y) * nm).round() as i32);
    match (target, midpoint) {
        (Target::Point(index), false) | (Target::Line(index), true) => Some((id, index, at)),
        _ => None,
    }
}

pub fn begin(s: &mut State, press: [f32; 2]) -> bool {
    let Some((id, source, target)) = hit(s, press) else { return false };
    let original = handles_of(s, id, &source).into_iter().find(|(handle, _)| *handle == target).map_or(V2::ZERO, |(_, at)| at);
    let constrainer = get_45_degree_constrainer(s, id, &source, target).unwrap_or(original);
    let grab = world(s, press) - original;
    let mut snapper = Snapper::default();
    if source == Source::Board {
        crate::shell::tools::construction::propose_clone(s, id, &mut snapper);
    }
    let polygon = match target {
        Target::Line(line) if source == Source::Board => polygon::start(s, id, line),
        _ => None,
    };
    let preview = if source == Source::Board { preview::grab(s, id) } else { None };
    s.tools.active = Some(Active::PointEdit(PointEdit { id, source, target, held: None, snapper, cursor: None, constrainer, grab, last: None, pending: None, polygon, preview }));
    true
}

fn seen(s: &State, point: [f32; 2], mods: Mods) -> Seen {
    let canvas = &s.canvases[super::editor(s).canvas()];
    Seen { point, mods, center: canvas.center, scale: canvas.points_per_nm, rotation: canvas.rotation_deg }
}

pub fn moved(s: &mut State, point: [f32; 2], mods: Mods) -> bool {
    let seen = seen(s, point, mods);
    let Some(Active::PointEdit(edit)) = &mut s.tools.active else { return false };
    if edit.last == Some(seen) {
        return false;
    }
    edit.last = Some(seen);
    if edit.polygon.is_some() {
        return polygon::moved(s, point, mods);
    }
    let (id, source, target, constrainer, grab) = (edit.id, edit.source.clone(), edit.target, edit.constrainer, edit.grab);
    let mut snapper = edit.snapper.clone();
    let kind = if source == Source::Board { grid::selection_grid(s, &[id]) } else { GridHelperGrids::Graphics };
    let constraint = angle_constraint(s, &source, constrainer, mods);
    match constraint {
        Some(constraint) => {
            snapper.lines.set_directions(&constraint.directions());
            snapper.lines.set_snap_line_origin(constrainer);
        }
        None => {
            snapper.lines.set_directions(&[]);
            snapper.lines.set_snap_line_end(None);
        }
    }
    let (mut to, cursor) = grid::best_snap_on(s, world(s, point) - grab, mods, &mut snapper, &|other| other != id, kind);
    if let Some(constraint) = constraint {
        to = constrained(s, constraint, to, kind, mods);
        snapper.lines.set_snap_line_end(Some(to));
    }
    let nm = nm_per_iu(s);
    let real = super::editor(s).mirror(s, to);
    let mut args = source.args(id);
    args["to"] = json!([(f64::from(real.x) * nm).round() as i64, (f64::from(real.y) * nm).round() as i64]);
    args["arc_mode"] = json!(arc_mode_name(arc_edit_mode(s)));
    if matches!(source, Source::Symbol { .. }) {
        args["drag_pins"] = json!(s.ui.symbol_editor.drag_pins_along_with_edges);
    }
    match target {
        Target::Point(index) => args["point"] = json!(index),
        Target::Line(index) => args["line"] = json!(index),
    }
    let call = Call { command: source.move_point().into(), args };
    if !put(s, vec![(target, real, call)]) {
        return false;
    }
    if let Some(Active::PointEdit(edit)) = &mut s.tools.active {
        edit.snapper = snapper;
        edit.cursor = cursor;
    }
    true
}

fn put(s: &mut State, moves: Vec<preview::Move>) -> bool {
    if preview::show(s, &moves) {
        return true;
    }
    apply(s, moves)
}

fn apply(s: &mut State, moves: Vec<preview::Move>) -> bool {
    for (_, _, call) in moves {
        let Some(Active::PointEdit(edit)) = &s.tools.active else { return false };
        let append = super::on_top(s, edit.held);
        match s.engine_apply_with(call, append) {
            Ok(Some(_)) => {
                let held = super::revision(s);
                if let Some(Active::PointEdit(edit)) = &mut s.tools.active {
                    edit.held = held;
                }
            }
            Ok(None) => {}
            Err(message) => {
                preview::end(s);
                s.tools.active = None;
                s.say(Kind::Refusal { near: None }, "Point editor", message);
                return false;
            }
        }
    }
    true
}

fn release(s: &mut State) {
    let moves = preview::end(s);
    apply(s, moves);
    s.tools.active = None;
}

fn angle_constraint(s: &State, source: &Source, constrainer: V2, mods: Mods) -> Option<EditConstraint> {
    if *source != Source::Board || mods.cmd {
        return None;
    }
    match s.angle_snap_mode() {
        1 => Some(EditConstraint::Deg45 { constrainer }),
        2 => Some(EditConstraint::Deg90 { constrainer }),
        _ => None,
    }
}

fn constrained(s: &State, constraint: EditConstraint, to: V2, kind: GridHelperGrids, mods: Mods) -> V2 {
    let step = grid::grid_size(s, kind) as f64;
    let origin = super::editor(s).grid_origin(s);
    let align = |at: V2| grid::align(at, step, origin);
    let snap_to_grid = true;
    let constrained = constraint.apply(to, snap_to_grid, &align);
    let mut probe = Snapper::default();
    let (anchor, _) = grid::best_snap_on(s, constrained, mods, &mut probe, &|_| true, kind);
    if anchor == constrained {
        return constrained;
    }
    let projected = constraint.apply(anchor, snap_to_grid, &align);
    let tolerance = 5.0 * super::per_point(s);
    if f64::from(projected.x - anchor.x).hypot(f64::from(projected.y - anchor.y)) > tolerance { constrained } else { projected }
}

pub(super) fn queue(s: &mut State, point: [f32; 2], tx: &mut rune::Tx) -> bool {
    let Some(Active::PointEdit(edit)) = &mut s.tools.active else { return false };
    if edit.pending.replace((point, tx.mods())).is_none() {
        tx.wake_after(std::time::Duration::ZERO);
    }
    true
}

pub(super) fn flush(s: &mut State) -> bool {
    let Some(Active::PointEdit(edit)) = &mut s.tools.active else { return false };
    let Some((point, mods)) = edit.pending.take() else { return false };
    moved(s, point, mods)
}

pub fn primary(s: &mut State, d: &Drag, tx: &mut rune::Tx) {
    match d.phase {
        Phase::Down => {}
        Phase::Move => {
            queue(s, [d.x, d.y], tx);
        }
        Phase::Up if d.cancelled() => cancel(s),
        Phase::Up => {
            moved(s, [d.x, d.y], tx.mods());
            release(s);
        }
    }
}

pub fn arc_edit_mode(s: &State) -> i32 {
    match s.ui.view {
        View::Schematic => s.ui.eeschema.editing_arc_edit_mode,
        View::Symbol => s.ui.symbol_editor.editing_arc_edit_mode,
        View::Footprint => s.footprint_editor.arc_edit_mode,
        _ => s.ui.pcbnew.editing_arc_edit_mode,
    }
}

fn arc_mode_name(mode: i32) -> &'static str {
    match mode {
        1 => "keep_endpoints_or_start_direction",
        2 => "keep_center_ends_adjust_angle",
        _ => "keep_center_adjust_angle_radius",
    }
}

fn arc_mode_label(mode: i32) -> &'static str {
    match mode {
        1 => "Keep endpoints or direction of starting point",
        2 => "Keep center and radius, adjust endpoints",
        _ => "Keep center, adjust radius",
    }
}

pub fn cycle_arc_edit_mode(s: &mut State) {
    let next = match arc_edit_mode(s) {
        0 => 2,
        2 => 1,
        _ => 0,
    };
    set_arc_edit_mode(s, next);
}

pub fn set_arc_edit_mode(s: &mut State, next: i32) {
    match s.ui.view {
        View::Schematic => s.ui.eeschema.editing_arc_edit_mode = next,
        View::Symbol => s.ui.symbol_editor.editing_arc_edit_mode = next,
        View::Board => s.ui.pcbnew.editing_arc_edit_mode = next,
        View::Footprint => s.footprint_editor.arc_edit_mode = next,
        _ => return,
    }
    super::grid_view::save_window(s);
    s.say(Kind::Mode, "Arc editing mode", arc_mode_label(next));
}

pub fn cancel(s: &mut State) {
    preview::end(s);
    let Some(Active::PointEdit(edit)) = s.tools.active.take() else { return };
    if super::on_top(s, edit.held) {
        let _ = s.history_apply(false);
    }
}

fn outline(s: &State, id: Kiid) -> Option<(Vec<V2>, Vec<(usize, usize)>)> {
    let found = edit_points(s, id, &Source::Board)?;
    if found["outline"] != json!(true) {
        return None;
    }
    let nm = nm_per_iu(s);
    let points: Vec<V2> = found["points"].as_array()?.iter().filter_map(|point| position(point, nm)).map(|at| super::editor(s).mirror(s, at)).collect();
    let links = found["lines"].as_array()?.iter().filter_map(|line| Some((usize::try_from(line["origin"].as_u64()?).ok()?, usize::try_from(line["end"].as_u64()?).ok()?))).collect();
    Some((points, links))
}

fn angle_overlay(s: &State) -> Vec<El> {
    let Some((id, Source::Board)) = editable_item(s) else { return Vec::new() };
    let Some((points, links)) = outline(s, id) else { return Vec::new() };
    let active = match &s.tools.active {
        Some(Active::PointEdit(edit)) => Some(edit.target),
        _ => None,
    };
    let hovered = s.ui.pointer.filter(|_| active.is_none()).and_then(|pointer| hit(s, pointer)).map(|(_, _, target)| target);
    let marked: Vec<usize> = [active, hovered].into_iter().flatten().filter_map(|target| if let Target::Point(index) = target { Some(index) } else { None }).collect();
    super::angle_item::overlay(s, &points, &links, &marked)
}

pub fn hovered(s: &State) -> Option<Target> {
    let point = s.ui.pointer.filter(|_| s.selected.len() == 1)?;
    let (lo, hi) = s.selection_bounds()?;
    let reach = (HANDLE_MARGIN * per_point(s)).ceil() as i32;
    let at = world(s, point);
    let near = (lo.x - reach..=hi.x + reach).contains(&at.x) && (lo.y - reach..=hi.y + reach).contains(&at.y);
    near.then(|| hit(s, point)).flatten().map(|(_, _, target)| target)
}

pub fn grip_cursor(s: &State, target: Target) -> Cursor {
    let found = handles(s);
    let corners: Vec<[f32; 2]> = found.iter().filter(|(t, _)| matches!(t, Target::Point(_))).map(|&(_, at)| screen(s, at)).collect();
    let Some(&(_, at)) = found.iter().find(|(t, _)| *t == target) else { return Cursor::Move };
    if corners.len() != 4 || found.len() != 8 {
        return Cursor::Move;
    }
    let centre = corners.iter().fold([0.0, 0.0], |[sum_x, sum_y], [px, py]| [sum_x + px / 4.0, sum_y + py / 4.0]);
    let [at_x, at_y] = screen(s, at);
    let (dx, dy) = (at_x - centre[0], at_y - centre[1]);
    if dx.abs() > 2.0 * dy.abs() {
        Cursor::ResizeColumn
    } else if dy.abs() > 2.0 * dx.abs() {
        Cursor::ResizeRow
    } else if (dx > 0.0) == (dy > 0.0) {
        Cursor::Image(NWSE)
    } else {
        Cursor::Image(NESW)
    }
}

pub fn pressed(s: &State) -> Option<Target> {
    match &s.tools.active {
        Some(Active::PointEdit(edit)) => Some(edit.target),
        _ => None,
    }
}

fn arc_screen_points(start: [f32; 2], mid: [f32; 2], end: [f32; 2]) -> Vec<[f32; 2]> {
    let (ax, ay, bx, by, cx, cy) = (start[0], start[1], mid[0], mid[1], end[0], end[1]);
    let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    if d.abs() < 1.0 {
        return vec![start, mid, end];
    }
    let ux = ((ax * ax + ay * ay) * (by - cy) + (bx * bx + by * by) * (cy - ay) + (cx * cx + cy * cy) * (ay - by)) / d;
    let uy = ((ax * ax + ay * ay) * (cx - bx) + (bx * bx + by * by) * (ax - cx) + (cx * cx + cy * cy) * (bx - ax)) / d;
    let radius = (ax - ux).hypot(ay - uy);
    let angle = |x: f32, y: f32| (y - uy).atan2(x - ux);
    let (a0, am, a1) = (angle(ax, ay), angle(bx, by), angle(cx, cy));
    let tau = std::f32::consts::TAU;
    let norm = |a: f32| a.rem_euclid(tau);
    let sweep = if norm(am - a0) < norm(a1 - a0) { norm(a1 - a0) } else { norm(a1 - a0) - tau };
    (0..=24)
        .map(|k| {
            let t = a0 + sweep * k as f32 / 24.0;
            [ux + radius * t.cos(), uy + radius * t.sin()]
        })
        .collect()
}

fn is_arc(s: &State, id: Kiid, source: &Source) -> bool {
    use kelvin_engine::pcb::item::Drawing;
    use kelvin_engine::pcb::shape::ShapeType;
    use kelvin_engine::sch::lib_symbol::LibItem;
    use kelvin_engine::sch::screen::SchItem;
    use kelvin_engine::sch::shape::ShapeKind;
    match source {
        Source::Board => board::host(s).is_some_and(|host| {
            host.board.drawings.iter().any(|drawing| {
                drawing.uuid() == id && matches!(drawing, Drawing::Shape(shape) if shape.base.shape == ShapeType::Arc)
            })
        }),
        Source::Sheet => {
            let Some(engine) = s.engine.as_ref() else { return false };
            let Some(document) = super::super::palette::form::sheet_of(s).0 else { return false };
            let Ok(doc) = engine.design().document(&document) else { return false };
            engine.design().screen(doc).items.iter().any(|item| {
                matches!(item, SchItem::Shape(shape) if shape.uuid == id && shape.kind == ShapeKind::Arc)
            })
        }
        Source::Symbol { library, symbol } => {
            let Some(engine) = s.engine.as_ref() else { return false };
            let Ok(library) = engine.design().library_view(library) else { return false };
            library.symbol(symbol).is_some_and(|symbol| {
                symbol.items.iter().any(|item| matches!(item, LibItem::Shape(shape) if shape.uuid == id && shape.kind == ShapeKind::Arc))
            })
        }
    }
}

fn reference_image_points(s: &State, id: Kiid) -> bool {
    use kelvin_engine::pcb::item::Drawing;
    s.board().is_some_and(|board| {
        board.drawings.iter().any(|drawing| matches!(drawing, Drawing::ReferenceImage(image) if image.uuid == id))
    })
}

fn group_members(s: &State, id: Kiid) -> Option<usize> {
    s.board().and_then(|board| board.groups.iter().find(|group| group.uuid == id)).map(|group| group.members.len())
}

pub fn overlay(s: &State) -> Vec<El> {
    if let Some(typed) = crate::shell::inspector::typed_overlay(s) {
        return typed;
    }
    let handles = handles(s);
    if handles.is_empty() {
        let Some((id, _)) = editable_item(s) else { return Vec::new() };
        let Some(count) = group_members(s, id) else { return Vec::new() };
        let c = &s.theme.c;
        let mut shape = Shape::new();
        if let Some((lo, hi)) = s.selection_bounds() {
            let corners = [lo, V2::new(hi.x, lo.y), hi, V2::new(lo.x, hi.y)].map(|p| screen(s, p)).to_vec();
            shape = draw_marks::dashed(shape, &corners, true, 1.5, c.ink_muted.alpha(0.7));
        }
        let [at_x, at_y] = s.selection_bounds().map_or([24.0, 24.0], |(lo, hi)| screen(s, V2::new((lo.x + hi.x) / 2, lo.y)));
        return vec![
            canvas(shape).key("group-point-editor").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)),
            draw_marks::value_pill(s, format!("Editing group · {count} members · Esc to exit"), [at_x + step::S3, at_y + step::S3]),
        ];
    }
    let c = &s.theme.c;
    let (hover, pressed) = (hovered(s), pressed(s));
    let points: Vec<V2> = handles.iter().filter(|(target, _)| matches!(target, Target::Point(_))).map(|&(_, at)| at).collect();
    let is_image = editable_item(s).is_some_and(|(id, _)| reference_image_points(s, id));
    let mut shape = Shape::new();
    let halo = preview_halo(c.ground);
    let arc = editable_item(s).is_some_and(|(id, src)| is_arc(s, id, &src));
    if is_image && points.len() >= 4 {
        let corners: Vec<[f32; 2]> = points[..4].iter().map(|&at| screen(s, at)).collect();
        shape = halo_stroke(shape, corners, true, draw_marks::PREVIEW_OUTLINE, c.accent, halo);
    } else if arc && points.len() >= 3 {
        let shown: Vec<[f32; 2]> = points[..3].iter().map(|&at| screen(s, at)).collect();
        shape = halo_stroke(shape, arc_screen_points(shown[0], shown[1], shown[2]), false, draw_marks::PREVIEW_OUTLINE, c.accent, halo);
    }
    for (target, at) in &handles {
        let [x, y] = screen(s, *at);
        let half = if hover == Some(*target) || pressed == Some(*target) { HANDLE_HOVER_HALF } else { HANDLE_HALF };
        let fill = if pressed == Some(*target) { c.accent } else if hover == Some(*target) { c.accent.alpha(0.55) } else { c.overlay };
        let square = vec![[x - half, y - half], [x + half, y - half], [x + half, y + half], [x - half, y + half]];
        shape = shape.fill(square.clone(), fill).stroke_with(square, true, 1.5, LineCap::Butt, c.accent);
    }
    if let Some((_, row_point)) = s.vertex_pane.as_ref().and_then(|pane| pane.active_point()) {
        let wanted = super::editor(s).mirror(s, row_point);
        for (target, at) in &handles {
            if matches!(target, Target::Point(_)) && *at == wanted {
                let [x, y] = screen(s, *at);
                let ring: Vec<[f32; 2]> = (0..24).map(|k| {
                    let t = std::f32::consts::TAU * k as f32 / 24.0;
                    [x + 11.0 * t.cos(), y + 11.0 * t.sin()]
                }).collect();
                shape = shape.stroke_with(ring, true, 2.0, LineCap::Round, c.accent);
            }
        }
    }
    let mut out: Vec<El> = preview::overlay(s);
    out.push(canvas(shape).key("point-handles").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
    if is_image && !points.is_empty() {
        let [at_x, at_y] = screen(s, points[0]);
        out.push(draw_marks::value_pill(s, "Drag a corner".to_owned(), [at_x + step::S3, at_y + step::S3]));
    }
    if let Some(Active::PointEdit(edit)) = &s.tools.active {
        out.extend(grid::guides(s, &edit.snapper));
        out.extend(edit.cursor.map(|anchor| grid::marker(s, anchor)));
    }
    out.extend(angle_overlay(s));
    out
}

pub fn move_corner_scene(s: &mut State) {
    let Some(corner) = rectangle_scene(s) else { return };
    s.ui.pointer = Some(screen(s, corner));
    s.run_kicad_action("pcbnew.InteractiveEdit.moveCorner");
}

pub fn scene(s: &mut State) {
    let Some(corner) = rectangle_scene(s) else { return };
    if begin(s, screen(s, corner)) {
        moved(s, screen(s, V2::new(corner.x + 6_000_000, corner.y + 4_000_000)), Mods::default());
    }
}

fn zoom_to_first_footprint(s: &mut State) -> Option<V2> {
    s.set_view(View::Board);
    let middle = s.board()?.footprints.first()?.pos;
    look_at(s, middle, 60_000_000.0);
    Some(middle)
}

fn look_at(s: &mut State, at: V2, width: f64) {
    let canvas = &mut s.canvases[crate::shell::BOARD];
    let viewport = canvas.viewport();
    let zoom = if viewport[0] > 0.0 { viewport[0] / width } else { 2e-5 };
    canvas.jump_to(([f64::from(at.x), f64::from(at.y)], zoom));
}

fn look_at_sheet(s: &mut State, centre: V2) {
    let canvas = &mut s.canvases[super::super::SHEET];
    canvas.jump_to(([f64::from(centre.x), f64::from(centre.y)], canvas.viewport()[0].max(1.0) / 1_300_000.0));
}

fn rectangle_scene(s: &mut State) -> Option<V2> {
    let middle = zoom_to_first_footprint(s)?;
    let call = Call { command: "board.add_rectangle".into(), args: json!({ "layer": "F.SilkS", "start": [middle.x - 8_000_000, middle.y - 5_000_000], "end": [middle.x + 8_000_000, middle.y + 5_000_000] }) };
    s.engine_apply(call).expect("scene point_edit scene: board.add_rectangle");
    s.set_selection(std::collections::HashSet::from([s.last_added[0]]));
    Some(V2::new(middle.x + 8_000_000, middle.y + 5_000_000))
}

pub fn anchors_debug_scene(s: &mut State) {
    s.set_view(View::Board);
    s.ui.advanced.enable_snap_anchors_debug = true;
    let Some(track) = s.board().and_then(|board| board.tracks.iter().find_map(|item| match item {
        kelvin_engine::pcb::track::BoardTrack::Track(track) => Some(track.start),
        _ => None,
    })) else { return };
    let Some(layer) = s.shown_layer(s.active_layer()).map(|row| row.name.clone()) else { return };
    look_at(s, track, 30_000_000.0);
    let at = |x: i32, y: i32| json!([track.x + x, track.y + y]);
    let rectangle = Call { command: "board.add_rectangle".into(), args: json!({ "layer": layer, "start": [track.x, track.y], "end": [track.x + 6_000_000, track.y + 5_000_000] }) };
    let polygon = Call { command: "board.add_polygon".into(), args: json!({ "layer": "F.SilkS", "points": [at(-8_000_000, -6_000_000), at(-2_000_000, -6_000_000), at(-2_000_000, -1_000_000), at(-8_000_000, -1_000_000)] }) };
    s.engine_apply(rectangle).expect("scene point_edit scene: board.add_rectangle");
    s.engine_apply(polygon).expect("scene point_edit scene: board.add_polygon");
    s.set_selection(std::collections::HashSet::from([s.last_added[0]]));
    let Some((_, corner)) = handles(s).into_iter().find(|(target, _)| *target == Target::Point(2)) else { return };
    if begin(s, screen(s, corner)) {
        moved(s, screen(s, V2::new(track.x - 150_000, track.y - 100_000)), Mods { cmd: true, ..Mods::default() });
    }
}

pub fn snap_lines_scene(s: &mut State) {
    polygon_scene(s);
    s.ui.pcbnew.editing_pcb_angle_snap_mode = 1;
    let Some((_, corner)) = handles(s).into_iter().find(|(target, _)| *target == Target::Point(2)) else { return };
    if begin(s, screen(s, corner)) {
        moved(s, screen(s, V2::new(corner.x - 7_000_000, corner.y + 5_500_000)), Mods::default());
    }
}

pub fn extension_snap_scene(s: &mut State) {
    polygon_scene(s);
    let polygon = std::collections::HashSet::clone(&s.selected);
    let Some(middle) = s.board().and_then(|board| board.footprints.first().map(|footprint| footprint.pos)) else { return };
    let Some(layer) = s.shown_layer(s.active_layer()).map(|row| row.name.clone()) else { return };
    let at = |x: i32, y: i32| V2::new(middle.x + x, middle.y + y);
    for (from, to) in [(at(-20_000_000, 14_000_000), at(-10_000_000, 14_000_000)), (at(-24_000_000, 9_000_000), at(-24_000_000, 16_000_000))] {
        let call = Call { command: "board.add_line".into(), args: json!({ "layer": layer, "start": [from.x, from.y], "end": [to.x, to.y] }) };
        s.engine_apply(call).expect("scene point_edit scene: board.add_line");
    }
    s.set_selection(polygon);
    let Some((_, corner)) = handles(s).into_iter().find(|(target, _)| *target == Target::Point(2)) else { return };
    if begin(s, screen(s, corner)) {
        for to in [at(-18_000_000, 14_000_000), at(-24_000_000, 10_800_000), at(-23_900_000, 13_900_000)] {
            moved(s, screen(s, to), Mods::default());
        }
    }
}

pub fn arc_scene(s: &mut State, mode: i32) {
    let Some(middle) = zoom_to_first_footprint(s) else { return };
    let at = |x: i32, y: i32| json!([middle.x + x, middle.y + y]);
    let call = Call { command: "board.add_arc".into(), args: json!({ "layer": "F.SilkS", "center": at(0, 0), "start": at(12_000_000, 0), "end": at(0, 12_000_000), "clockwise": false }) };
    s.engine_apply(call).expect("scene point_edit scene: board.add_arc");
    s.ui.pcbnew.editing_arc_edit_mode = mode;
    let id = s.last_added[0];
    s.set_selection(std::collections::HashSet::from([id]));
    let Some(source) = source(s) else { return };
    let Some((_, start)) = handles_of(s, id, &source).into_iter().find(|(target, _)| matches!(target, Target::Point(0))) else { return };
    if begin(s, screen(s, start)) {
        let target = screen(s, V2::new(start.x + 4_000_000, start.y - 5_000_000));
        s.ui.pointer = Some(target);
        moved(s, target, Mods::default());
    }
}

pub fn polygon_scene(s: &mut State) {
    let Some(middle) = zoom_to_first_footprint(s) else { return };
    let at = |x: i32, y: i32| json!([middle.x + x, middle.y + y]);
    let call = Call { command: "board.add_polygon".into(), args: json!({ "layer": "F.SilkS", "points": [at(-12_000_000, -8_000_000), at(10_000_000, -8_000_000), at(10_000_000, 6_000_000), at(-2_000_000, 8_000_000), at(-12_000_000, 6_000_000)] }) };
    s.engine_apply(call).expect("scene point_edit scene: board.add_polygon");
    s.set_selection(std::collections::HashSet::from([s.last_added[0]]));
    s.ui.pointer = Some(screen(s, V2::new(middle.x + 10_000_000, middle.y - 8_000_000)));
}

pub fn fixed_length_scene(s: &mut State) {
    let Some(middle) = zoom_to_first_footprint(s) else { return };
    let at = |x: i32, y: i32| json!([middle.x + x, middle.y + y]);
    let call = Call { command: "board.add_polygon".into(), args: json!({ "layer": "F.SilkS", "points": [at(-14_000_000, -8_000_000), at(14_000_000, -8_000_000), at(10_000_000, 8_000_000), at(-10_000_000, 8_000_000)] }) };
    s.engine_apply(call).expect("scene point_edit scene: board.add_polygon");
    let id = s.last_added[0];
    s.set_selection(std::collections::HashSet::from([id]));
    let Some(side) = handles_of(s, id, &Source::Board).into_iter().find_map(|(target, at)| (target == Target::Line(2)).then_some(at)) else { return };
    if begin(s, screen(s, side)) {
        moved(s, screen(s, V2::new(side.x, side.y - 9_000_000)), Mods { cmd: true, ..Mods::default() });
    }
}

pub fn sheet_scene(s: &mut State) {
    s.set_view(View::Schematic);
    let Some(document) = super::super::palette::form::sheet_of(s).0 else { return };
    let (centre, half) = (V2::new(1_905_000, 1_270_000), V2::new(300_000, 180_000));
    let nm = |p: V2| json!([i64::from(p.x) * 100, i64::from(p.y) * 100]);
    let corners = json!([nm(V2::new(centre.x - half.x, centre.y - half.y)), nm(V2::new(centre.x + half.x, centre.y + half.y))]);
    let arc = json!([nm(V2::new(centre.x + half.x, centre.y - half.y)), nm(V2::new(centre.x, centre.y + 2 * half.y)), nm(V2::new(centre.x - half.x, centre.y - half.y))]);
    for (kind, points) in [("arc", arc), ("rectangle", corners)] {
        s.engine_apply(Call { command: "shape.add".into(), args: json!({ "document": document, "kind": kind, "points": points }) }).expect("scene point_edit scene: shape.add");
    }
    look_at_sheet(s, centre);
    s.set_selection(std::collections::HashSet::from([s.last_added[0]]));
    let corner = V2::new(centre.x + half.x, centre.y + half.y);
    let (press, target) = (screen(s, corner), screen(s, V2::new(corner.x + 120_000, corner.y + 90_000)));
    if begin(s, press) {
        moved(s, target, Mods::default());
    }
}

pub fn gradient_png() -> Option<std::path::PathBuf> {
    let (width, height) = (720u32, 450u32);
    let path = std::env::temp_dir().join(format!("kelvin-point-editor-image-{}.png", std::process::id()));
    let mut pixels = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height {
        for x in 0..width {
            pixels.extend([(x * 255 / width) as u8, (y * 255 / height) as u8, 160]);
        }
    }
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(&path).ok()?), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().ok()?.write_image_data(&pixels).ok()?;
    Some(path)
}

fn sheet_item_scene(s: &mut State, image: bool) {
    s.set_view(View::Schematic);
    let name = if image { "sheet-image-point-editor" } else { "sheet-line-point-editor" };
    let Some(document) = super::super::palette::form::sheet_of(s).0 else {
        eprintln!("kelvin: scene set-up {name}: no current sheet document");
        return;
    };
    let centre = V2::new(1_905_000, 1_270_000);
    let nm = |p: V2| json!([i64::from(p.x) * 100, i64::from(p.y) * 100]);
    let call = if image {
        let Some(file) = gradient_png() else {
            eprintln!("kelvin: scene set-up {name}: cannot write the gradient image");
            return;
        };
        Call { command: "image.add".into(), args: json!({ "document": document, "file": file.to_string_lossy(), "at": nm(centre) }) }
    } else {
        let points = json!([nm(V2::new(centre.x - 300_000, centre.y + 100_000)), nm(V2::new(centre.x, centre.y - 100_000)), nm(V2::new(centre.x + 300_000, centre.y + 100_000))]);
        Call { command: "line.add".into(), args: json!({ "document": document, "points": points }) }
    };
    s.engine_apply(call).expect("scene point_edit scene: line.add");
    look_at_sheet(s, centre);
    let picked = s.engine.as_ref().and_then(|engine| {
        let design = engine.design();
        let doc = design.document(&document).ok()?;
        design.screen(doc).items.iter().rev().map(kelvin_engine::sch::screen::SchItem::uuid).find(|id| s.last_added.contains(id))
    });
    let Some(id) = picked else {
        eprintln!("kelvin: scene set-up {name}: the placed item was not added");
        return;
    };
    s.set_selection(std::collections::HashSet::from([id]));
    let handles = handles(s);
    let grabbed = if image {
        handles.get(3).map(|&(_, at)| at)
    } else {
        handles.iter().map(|&(_, at)| at).max_by_key(|at| at.x)
    };
    let Some(grabbed) = grabbed else {
        eprintln!("kelvin: scene set-up {name}: the placed item has no handles");
        return;
    };
    let press = screen(s, grabbed);
    s.ui.pointer = Some(press);
    if !begin(s, press) {
        eprintln!("kelvin: scene set-up {name}: the point editor did not start on the placed item");
    }
}

pub fn sheet_image_scene(s: &mut State) {
    sheet_item_scene(s, true);
}

pub fn sheet_line_scene(s: &mut State) {
    sheet_item_scene(s, false);
}

pub fn hierarchical_sheet_scene(s: &mut State) {
    s.set_view(View::Schematic);
    let Some(document) = super::super::palette::form::sheet_of(s).0 else { return };
    let centre = V2::new(1_905_000, 1_270_000);
    let call = Call { command: "sheet.add".into(), args: json!({ "document": document, "name": "Filter", "file": "filter_stage.kicad_sch", "at": [(centre.x - 200_000) * 100, (centre.y - 120_000) * 100], "size": [40_000_000, 24_000_000] }) };
    s.engine_apply(call).expect("scene point_edit scene: sheet.add");
    let pin = Call { command: "sheet_pin.add".into(), args: json!({ "sheet": s.last_added[0].to_string(), "name": "OUT", "side": "right" }) };
    s.engine_apply(pin).expect("scene hierarchical_sheet_scene: sheet_pin.add");
    look_at_sheet(s, centre);
    let id = s.engine.as_ref().and_then(|engine| {
        let design = engine.design();
        let doc = design.document(&document).ok()?;
        design.screen(doc).items.iter().find_map(|item| match item {
            kelvin_engine::sch::screen::SchItem::Sheet(sheet) if sheet.name() == "Filter" => Some(sheet.uuid),
            _ => None,
        })
    });
    let Some(id) = id else { return };
    s.set_selection(std::collections::HashSet::from([id]));
    let corner = V2::new(centre.x + 200_000, centre.y + 120_000);
    let (press, target) = (screen(s, corner), screen(s, V2::new(corner.x + 100_000, corner.y + 60_000)));
    if begin(s, press) {
        moved(s, target, Mods::default());
    }
}

pub fn symbol_scene(s: &mut State) {
    crate::shell::scene_table::open_symbol(s, "Device:R");
    let Some(id) = s.symbol_editor.parts.iter().find(|part| part.label == "Rectangle").map(|part| part.id) else { return };
    s.set_selection(std::collections::HashSet::from([id]));
}

#[cfg(test)]
mod tests;
