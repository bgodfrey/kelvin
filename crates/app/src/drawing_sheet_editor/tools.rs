// Port of KiCad 10.0.8 pagelayout_editor/tools/pl_drawing_tools.cpp (DrawShape, PlaceItem), pagelayout_editor/tools/pl_edit_tool.cpp (Main, moveItem), pagelayout_editor/tools/pl_selection_tool.cpp (selectionContains) and pagelayout_editor/tools/pl_point_editor.cpp (EDIT_POINTS_FACTORY, pinEditedCorner, updateItem).

use kelvin_engine::core::CommandError;
use kelvin_engine::core::drawing_sheet::{Corners, end_pos, move_end_point_to, move_start_point_to, move_to_iu, new_item, start_pos_iu};
use kelvin_engine::drawing_sheet::build_draw_items;
use kelvin_engine::font::geometry::ki_round;
use kelvin_engine::geom::V2;
use kelvin_engine::project::drawing_sheet::{DrawingSheet, DsItem, DsItemKind, Xy};
use kelvin_render::sch::{DsLayers, insert_drawing_sheet_items};
use kelvin_render::{Emphasis, Handle, LayerId, LayerStyle, Shape};
use rune::{Color, Cursor, Drag, El, Phase, TextEdit, Tx};
use serde_json::{Value, json};

use super::{Action, DRAG_SLOP, SHEET, State, apply, call, editor, engine, rebuild, scene, select};
use crate::theme::LayerPalette;
use crate::theme::schematic::to_color4d;

const IU_PER_MM: f64 = 1e4;
const IU_PER_UM: i32 = 10;
const DEFAULT_GRID: usize = 4;
const HANDLE: f64 = 7.0;
const HOT_HANDLE: f64 = 9.0;
const CROSS: f64 = 6.0;
const GRIP_MARGIN: f64 = 20.0;
const MIN_SIDE_UM: i32 = 25;
const POINT_STEP: &str = "Move drawing sheet item point";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Line,
    Rectangle,
    Text,
    Bitmap,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Line, Kind::Rectangle, Kind::Text, Kind::Bitmap];

    fn name(self) -> &'static str {
        match self {
            Kind::Line => "line",
            Kind::Rectangle => "rectangle",
            Kind::Text => "text",
            Kind::Bitmap => "bitmap",
        }
    }

    pub fn action(self) -> Action {
        match self {
            Kind::Line => Action::DsDrawLine,
            Kind::Rectangle => Action::DsDrawRectangle,
            Kind::Text => Action::DsPlaceText,
            Kind::Bitmap => Action::DsPlaceImage,
        }
    }

    pub fn of(action: Action) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.action() == action)
    }
}

pub enum Tool {
    Draw { kind: Kind, start: Option<V2> },
    Place { kind: Kind, pending: Option<DsItem> },
    Move { grab: Option<V2>, unselect: bool },
}

pub struct Tools {
    pub tool: Option<Tool>,
    pub drag: Option<usize>,
    pub hot: Option<usize>,
    pub free: bool,
    pub grid: usize,
    pub image_path: TextEdit,
    pub image_error: Option<String>,
    pub layers: DsLayers,
    pub dirty: bool,
    preview: Vec<Handle>,
    hidden: bool,
    marks: Vec<Handle>,
    marks_layer: Option<LayerId>,
    shown: Option<(Option<V2>, u64)>,
}

impl Tools {
    pub fn new() -> Tools {
        Tools {
            tool: None,
            drag: None,
            hot: None,
            free: false,
            grid: DEFAULT_GRID,
            image_path: TextEdit::new(""),
            image_error: None,
            layers: DsLayers::default(),
            dirty: true,
            preview: Vec::new(),
            hidden: false,
            marks: Vec::new(),
            marks_layer: None,
            shown: None,
        }
    }

    pub fn reset_scene(&mut self, layers: DsLayers) {
        self.layers = layers;
        self.preview.clear();
        self.marks.clear();
        self.marks_layer = None;
        self.hidden = false;
        self.dirty = true;
    }
}

fn grids() -> Vec<i64> {
    super::super::grids("pl_editor")
}

fn grid(s: &State) -> i32 {
    let index = s.ds.as_ref().map_or(DEFAULT_GRID, |ed| ed.tools.grid);
    (grids().get(index).copied().unwrap_or(500_000) / 100) as i32
}

pub fn cursor_overlay(s: &State) -> Option<El> {
    let cursor = &s.ui.pl_editor.base.window.inner.cursor;
    let tool_runs = s.ds.as_ref().is_some_and(|ed| ed.tools.tool.is_some());
    let viewport = s.canvases[SHEET].viewport();
    if !(cursor.always_show_cursor || tool_runs) || viewport[0] <= 0.0 {
        return None;
    }
    let [at_x, at_y] = screen(s, snap(s, s.ui.pointer?));
    let color = if s.ui.layer_colors == LayerPalette::Kelvin {
        s.theme.c.ink
    } else if super::scene::look(s).background.get_brightness() < 0.5 {
        Color::WHITE
    } else {
        Color::BLACK
    };
    Some(crate::shell::tools::cursor_view::paint(cursor.cross_hair_mode, viewport, [at_x as f32, at_y as f32], color, tool_runs))
}

pub fn grid_overlay(s: &State) -> Option<El> {
    let settings = &s.ui.pl_editor.base.window.inner.grid;
    let canvas = &s.canvases[SHEET];
    let viewport = canvas.viewport();
    if !settings.show || viewport[0] <= 0.0 {
        return None;
    }
    let [ox, oy] = screen(s, V2::ZERO);
    let lattice = crate::shell::tools::grid_view::Lattice {
        viewport,
        o: [ox as f32, oy as f32],
        per: (canvas.points_per_nm, canvas.points_per_nm),
        size: f64::from(grid(s)),
        origin: (0.0, 0.0),
    };
    crate::shell::tools::grid_view::paint(settings, &lattice, s.theme.c.ink.alpha(0.28))
}

pub fn grid_label(s: &State) -> String {
    crate::shell::model::length_text((f64::from(grid(s)) / IU_PER_MM * 1e6).round() as i64, crate::shell::model::Units::Mm)
}

pub fn step_grid(s: &mut State, finer: bool) {
    let n = grids().len();
    let ed = editor(s);
    ed.tools.grid = (ed.tools.grid + if finer { 1 } else { n - 1 }) % n;
    ed.tools.dirty = true;
}

fn world(s: &State, point: [f32; 2]) -> [f64; 2] {
    s.canvases[SHEET].world_at(point.map(f64::from))
}

fn screen(s: &State, at: V2) -> [f64; 2] {
    let canvas = &s.canvases[SHEET];
    let [w, h] = canvas.viewport();
    [(f64::from(at.x) - canvas.center[0]) * canvas.points_per_nm + w / 2.0, (f64::from(at.y) - canvas.center[1]) * canvas.points_per_nm + h / 2.0]
}

pub fn snap(s: &State, point: [f32; 2]) -> V2 {
    let [wx, wy] = world(s, point);
    let window = &s.ui.pl_editor.base.window.inner.grid;
    let snapping = match window.snap {
        0 => true,
        1 => window.show,
        _ => false,
    };
    let step = if !snapping || s.ds.as_ref().is_some_and(|ed| ed.tools.free) { IU_PER_UM } else { grid(s) };
    let on = |v: f64| ((v / f64::from(step)).round() * f64::from(step)) as i32;
    V2::new(on(wx), on(wy))
}

fn um(v: V2) -> (i32, i32) {
    (ki_round(f64::from(v.x) / f64::from(IU_PER_UM)), ki_round(f64::from(v.y) / f64::from(IU_PER_UM)))
}

fn corners(s: &State) -> Corners {
    let state = &engine(s).design().drawing_sheet_doc().state;
    Corners::new(&state.sheet, &state.page)
}

fn item(s: &State, index: usize) -> &DsItem {
    &engine(s).design().drawing_sheet_doc().state.sheet.items[index]
}

fn edited(s: &State) -> Option<usize> {
    let ed = s.ds.as_ref()?;
    match ed.selected.as_slice() {
        [index] if matches!(item(s, *index).kind, DsItemKind::Segment | DsItemKind::Rect) => Some(*index),
        _ => None,
    }
}

fn start_end_um(item: &DsItem, corners: Corners) -> ((i32, i32), (i32, i32)) {
    let end = end_pos(item, 0, corners);
    (start_pos_iu(item, 0, corners), (ki_round(end.x * 1000.0), ki_round(end.y * 1000.0)))
}

fn edit_points(item: &DsItem, corners: Corners) -> Vec<V2> {
    let (start, end) = start_end_um(item, corners);
    let at = |(x, y): (i32, i32)| V2::new(x * IU_PER_UM, y * IU_PER_UM);
    match item.kind {
        DsItemKind::Segment => vec![at(start), at(end)],
        DsItemKind::Rect => {
            let (tl, br) = ((start.0.min(end.0), start.1.min(end.1)), (start.0.max(end.0), start.1.max(end.1)));
            vec![at(tl), at((br.0, tl.1)), at((tl.0, br.1)), at(br)]
        }
        _ => Vec::new(),
    }
}

fn pin_edited_corner(edited: usize, min: i32, points: &mut [(i32, i32); 4]) {
    let [tl, tr, bl, br] = points;
    match edited {
        0 => {
            tl.0 = tl.0.min(br.0 - min);
            tl.1 = tl.1.min(br.1 - min);
            tr.1 = tl.1;
            bl.0 = tl.0;
        }
        1 => {
            tr.0 = tr.0.max(bl.0 + min);
            tr.1 = tr.1.min(bl.1 - min);
            tl.1 = tr.1;
            br.0 = tr.0;
        }
        2 => {
            bl.0 = bl.0.min(tr.0 - min);
            bl.1 = bl.1.max(tr.1 + min);
            br.1 = bl.1;
            tl.0 = bl.0;
        }
        _ => {
            br.0 = br.0.max(tl.0 + min);
            br.1 = br.1.max(tl.1 + min);
            bl.1 = br.1;
            tr.0 = br.0;
        }
    }
}

fn dragged_ends(item: &DsItem, corners: Corners, edited: usize, at: (i32, i32)) -> ((i32, i32), (i32, i32)) {
    let (start, end) = start_end_um(item, corners);
    if matches!(item.kind, DsItemKind::Segment) {
        return if edited == 0 { (at, end) } else { (start, at) };
    }
    let (tl, br) = ((start.0.min(end.0), start.1.min(end.1)), (start.0.max(end.0), start.1.max(end.1)));
    let mut points = [tl, (br.0, tl.1), (tl.0, br.1), br];
    points[edited] = at;
    pin_edited_corner(edited, MIN_SIDE_UM, &mut points);
    let (tl, br) = (points[0], points[3]);
    let along = |start: i32, end: i32, low: i32, high: i32| if start > end { (high - start, low - end) } else { (low - start, high - end) };
    let (sx, ex) = along(start.0, end.0, tl.0, br.0);
    let (sy, ey) = along(start.1, end.1, tl.1, br.1);
    ((start.0 + sx, start.1 + sy), (end.0 + ex, end.1 + ey))
}

fn xy((x, y): (i32, i32)) -> Xy {
    Xy { x: f64::from(x) / 1000.0, y: f64::from(y) / 1000.0 }
}

fn with_ends(item: &DsItem, corners: Corners, start: (i32, i32), end: (i32, i32)) -> DsItem {
    let mut item = item.clone();
    move_start_point_to(&mut item, xy(start), corners);
    move_end_point_to(&mut item, xy(end), corners);
    item
}

fn added(template: &DsItem, corners: Corners, start: V2, end: Option<V2>) -> DsItem {
    let mut item = template.clone();
    move_to_iu(&mut item, um(start), corners);
    if let Some(end) = end {
        move_end_point_to(&mut item, xy(um(end)), corners);
    }
    item
}

fn moved(item: &DsItem, corners: Corners, delta: (i32, i32)) -> DsItem {
    let mut item = item.clone();
    let (x, y) = start_pos_iu(&item, 0, corners);
    move_to_iu(&mut item, (x + delta.0, y + delta.1), corners);
    item
}

fn with_items(sheet: &DrawingSheet, items: Vec<DsItem>) -> DrawingSheet {
    DrawingSheet {
        file_format_version_at_load: sheet.file_format_version_at_load,
        default_line_width: sheet.default_line_width,
        default_text_size: sheet.default_text_size,
        default_text_thickness: sheet.default_text_thickness,
        left_margin: sheet.left_margin,
        right_margin: sheet.right_margin,
        top_margin: sheet.top_margin,
        bottom_margin: sheet.bottom_margin,
        items,
    }
}

fn clear_preview(s: &mut State) {
    let handles = std::mem::take(&mut editor(s).tools.preview);
    for handle in handles {
        s.canvases[SHEET].scene.remove(handle);
    }
}

fn show(s: &mut State, items: Vec<DsItem>, hide: &[usize]) {
    clear_preview(s);
    if !hide.is_empty() && !editor(s).tools.hidden {
        let doomed: Vec<Handle> = editor(s).handles.iter().filter(|h| hide.contains(&h.item)).map(|h| h.handle).collect();
        for handle in doomed {
            s.canvases[SHEET].scene.remove(handle);
        }
        editor(s).tools.hidden = true;
    }
    let state = &engine(s).design().drawing_sheet_doc().state;
    let sheet = with_items(&state.sheet, items);
    let draw = build_draw_items(&sheet, &state.page, &state.title_block, &scene::context(s));
    let look = scene::look(s);
    let mut layers = std::mem::take(&mut editor(s).tools.layers);
    let scene = &mut s.canvases[SHEET].scene;
    let handles: Vec<Handle> = insert_drawing_sheet_items(scene, &mut layers, &draw, &sheet, &look).into_iter().map(|h| h.handle).collect();
    for &handle in &handles {
        scene.set_emphasis(handle, Emphasis::Highlight);
    }
    let tools = &mut editor(s).tools;
    tools.layers = layers;
    tools.preview = handles;
}

fn preview(s: &mut State, at: Option<V2>) {
    let corners = corners(s);
    if let Some(Tool::Move { grab: grab @ None, .. }) = &mut editor(s).tools.tool {
        *grab = at;
    }
    let ed = s.ds.as_ref().expect("the editor is open");
    let shown = match (&ed.tools.tool, ed.tools.drag) {
        (Some(Tool::Draw { kind, start: Some(start) }), _) => {
            let template = new_item(kind.name(), None, None).expect("a line or a rectangle needs no file");
            Some((vec![added(&template, corners, *start, Some(at.unwrap_or(*start)))], Vec::new()))
        }
        (Some(Tool::Place { pending: Some(template), .. }), _) => at.map(|at| (vec![added(template, corners, at, None)], Vec::new())),
        (Some(Tool::Move { grab, .. }), _) => {
            let delta = match (*grab, at) {
                (Some(g), Some(a)) => um(V2::new(a.x - g.x, a.y - g.y)),
                _ => (0, 0),
            };
            Some((ed.selected.iter().map(|&i| moved(item(s, i), corners, delta)).collect(), ed.selected.clone()))
        }
        (None, Some(point)) => edited(s).zip(at).map(|(index, at)| {
            let (start, end) = dragged_ends(item(s, index), corners, point, um(at));
            (vec![with_ends(item(s, index), corners, start, end)], vec![index])
        }),
        _ => None,
    };
    match shown {
        Some((items, hide)) => show(s, items, &hide),
        None => clear_preview(s),
    }
}

fn shown_points(s: &State, at: Option<V2>) -> Vec<V2> {
    let ed = s.ds.as_ref().expect("the editor is open");
    if ed.tools.tool.is_some() {
        return Vec::new();
    }
    let Some(index) = edited(s) else { return Vec::new() };
    let corners = corners(s);
    let item = item(s, index);
    match (ed.tools.drag, at) {
        (Some(point), Some(at)) => {
            let (start, end) = dragged_ends(item, corners, point, um(at));
            edit_points(&with_ends(item, corners, start, end), corners)
        }
        _ => edit_points(item, corners),
    }
}

fn hot_point(s: &State, pointer: Option<[f32; 2]>) -> Option<usize> {
    let [px, py] = pointer?;
    let ed = s.ds.as_ref()?;
    if ed.tools.tool.is_some() || ed.tools.drag.is_some() {
        return ed.tools.drag;
    }
    let reach = HOT_HANDLE / 2.0 + 2.0;
    shown_points(s, None).iter().position(|&at| {
        let [x, y] = screen(s, at);
        (x - f64::from(px)).abs() <= reach && (y - f64::from(py)).abs() <= reach
    })
}

fn draw_marks(s: &mut State, at: Option<V2>) {
    let handles = std::mem::take(&mut editor(s).tools.marks);
    for handle in handles {
        s.canvases[SHEET].scene.remove(handle);
    }
    let points = shown_points(s, at);
    let ed = s.ds.as_ref().expect("the editor is open");
    let cross = (ed.tools.tool.is_some() || ed.tools.drag.is_some()).then_some(at).flatten();
    let hot = ed.tools.hot;
    let accent = to_color4d(s.theme.c.accent);
    let unit = 1.0 / s.canvases[SHEET].points_per_nm;
    let mut shapes: Vec<Shape> = points
        .iter()
        .enumerate()
        .map(|(i, &center)| {
            let side = (if hot == Some(i) { HOT_HANDLE } else { HANDLE } * unit).round() as i32;
            Shape::Rect { center, size: V2::new(side, side), rotation: 0.0 }
        })
        .collect();
    if let Some(c) = cross {
        let r = (CROSS * unit).round() as i32;
        shapes.push(Shape::Hairline { a: V2::new(c.x - r, c.y), b: V2::new(c.x + r, c.y) });
        shapes.push(Shape::Hairline { a: V2::new(c.x, c.y - r), b: V2::new(c.x, c.y + r) });
    }
    if shapes.is_empty() {
        return;
    }
    let layer = match s.ds.as_ref().and_then(|ed| ed.tools.marks_layer) {
        Some(layer) => layer,
        None => {
            let layer = s.canvases[SHEET].scene.add_layer(LayerStyle { color: [accent.r as f32, accent.g as f32, accent.b as f32], opacity: 1.0, visible: true });
            editor(s).tools.marks_layer = Some(layer);
            layer
        }
    };
    let scene = &mut s.canvases[SHEET].scene;
    let marks: Vec<Handle> = shapes
        .iter()
        .map(|shape| {
            let handle = scene.insert(layer, shape);
            scene.set_emphasis(handle, Emphasis::Keep);
            handle
        })
        .collect();
    editor(s).tools.marks = marks;
}

pub fn track(s: &mut State) -> bool {
    if s.ds.is_none() {
        return false;
    }
    let follows = s.ds.as_ref().is_some_and(|ed| ed.tools.tool.is_some() || ed.tools.drag.is_some());
    let at = if follows { s.ui.pointer.map(|p| snap(s, p)) } else { None };
    let hot = hot_point(s, s.ui.pointer);
    let marked = follows || !shown_points(s, None).is_empty();
    let zoom = if marked { s.canvases[SHEET].points_per_nm.to_bits() } else { 0 };
    let ed = editor(s);
    let cursor_changed = ed.tools.hot != hot;
    ed.tools.hot = hot;
    let state = (at, zoom);
    if !ed.tools.dirty && !cursor_changed && ed.tools.shown == Some(state) {
        return false;
    }
    let moved = ed.tools.dirty || ed.tools.shown.map(|(a, _)| a) != Some(at);
    ed.tools.dirty = false;
    ed.tools.shown = Some(state);
    if moved {
        preview(s, at);
    }
    draw_marks(s, at);
    true
}

pub fn cursor(s: &State) -> Cursor {
    let Some(ed) = s.ds.as_ref() else { return Cursor::Default };
    match (&ed.tools.tool, ed.tools.drag, ed.tools.hot) {
        (Some(Tool::Move { .. }), _, _) => Cursor::Move,
        (Some(_), _, _) => Cursor::Crosshair,
        (None, Some(_), _) => Cursor::Grabbing,
        (None, None, Some(_)) => Cursor::Grab,
        _ => Cursor::Default,
    }
}

fn restore(s: &mut State) {
    if editor(s).tools.hidden {
        rebuild(s);
    } else {
        clear_preview(s);
        editor(s).tools.dirty = true;
    }
}

fn finish(s: &mut State, calls: Vec<super::Call>) -> bool {
    let done = apply(s, calls, None);
    if !done {
        restore(s);
    }
    done
}

pub fn start(s: &mut State, kind: Kind) {
    let running = matches!(&editor(s).tools.tool, Some(Tool::Draw { kind: k, .. } | Tool::Place { kind: k, .. }) if *k == kind);
    stop(s);
    if running {
        return;
    }
    select(s, Vec::new());
    let tool = match kind {
        Kind::Line | Kind::Rectangle => Tool::Draw { kind, start: None },
        Kind::Text => Tool::Place { kind, pending: new_item("text", None, None).ok() },
        Kind::Bitmap => Tool::Place { kind, pending: None },
    };
    let tools = &mut editor(s).tools;
    tools.tool = Some(tool);
    tools.dirty = true;
    if kind == Kind::Bitmap {
        tools.image_path.focused = tools.image_path.text.trim().is_empty();
        load_image(s);
    }
}

pub fn stop(s: &mut State) {
    let tools = &mut editor(s).tools;
    tools.drag = None;
    if tools.tool.take().is_some() || tools.hidden {
        restore(s);
    }
}

pub fn load_image(s: &mut State) {
    let path = editor(s).tools.image_path.text.trim().to_owned();
    let template = if path.is_empty() { Ok(None) } else { new_item("bitmap", None, Some(&path)).map(Some) };
    let tools = &mut editor(s).tools;
    let (pending, error) = match template {
        Ok(pending) => (pending, None),
        Err(CommandError::Argument { reason, .. }) => (None, Some(reason.into_owned())),
        Err(error) => (None, Some(error.to_string())),
    };
    tools.image_error = error;
    if let Some(Tool::Place { kind: Kind::Bitmap, pending: slot }) = &mut tools.tool {
        *slot = pending;
    }
    tools.dirty = true;
}

pub fn start_move(s: &mut State) {
    stop(s);
    let mut unselect = false;
    if editor(s).selected.is_empty() {
        let Some(index) = s.ui.pointer.and_then(|p| super::item_at(s, p)) else { return };
        select(s, vec![index]);
        unselect = true;
    }
    let grab = s.ui.pointer.map(|p| snap(s, p));
    let tools = &mut editor(s).tools;
    tools.tool = Some(Tool::Move { grab, unselect });
    tools.dirty = true;
}

pub fn cancel(s: &mut State) -> bool {
    let tools = &mut editor(s).tools;
    if tools.drag.take().is_some() {
        restore(s);
        return true;
    }
    match &mut tools.tool {
        Some(Tool::Draw { start: start @ Some(_), .. }) => {
            *start = None;
            tools.dirty = true;
        }
        Some(_) => stop(s),
        None => return false,
    }
    true
}

pub fn undo_ends_gesture(s: &State) -> bool {
    s.ds.as_ref().is_some_and(|ed| ed.tools.drag.is_some() || matches!(ed.tools.tool, Some(Tool::Draw { start: Some(_), .. } | Tool::Move { .. })))
}

pub fn undo_pending(s: &mut State) -> bool {
    undo_ends_gesture(s) && cancel(s)
}

fn selection_contains(s: &State, point: [f32; 2]) -> bool {
    let Some(ed) = s.ds.as_ref() else { return false };
    let [at_x, at_y] = world(s, point);
    let margin = GRIP_MARGIN / s.canvases[SHEET].points_per_nm;
    let scene = &s.canvases[SHEET].scene;
    ed.handles.iter().filter(|h| ed.selected.contains(&h.item)).filter_map(|h| scene.bounds(h.handle)).any(|(lo, hi)| {
        at_x >= f64::from(lo.x) - margin && at_x <= f64::from(hi.x) + margin && at_y >= f64::from(lo.y) - margin && at_y <= f64::from(hi.y) + margin
    })
}

pub fn primary(s: &mut State, d: &Drag, tx: &mut Tx) -> bool {
    editor(s).tools.free = tx.mods().ctrl;
    if d.phase == Phase::Move {
        s.ui.pointer = Some([d.x, d.y]);
    }
    if editor(s).tools.tool.is_some() {
        tool_gesture(s, d);
        return true;
    }
    match d.phase {
        Phase::Down => match hot_point(s, Some([d.x, d.y])) {
            Some(point) => {
                editor(s).tools.drag = Some(point);
                editor(s).tools.dirty = true;
                true
            }
            None => false,
        },
        Phase::Move if editor(s).tools.drag.is_some() => true,
        Phase::Move => {
            let starts_move = s.ui.marquee.is_none() && d.dx.hypot(d.dy) > DRAG_SLOP && !tx.mods().shift && !editor(s).selected.is_empty() && selection_contains(s, [d.start_x, d.start_y]);
            if starts_move {
                let grab = snap(s, [d.start_x, d.start_y]);
                let tools = &mut editor(s).tools;
                tools.tool = Some(Tool::Move { grab: Some(grab), unselect: false });
                tools.dirty = true;
            }
            starts_move
        }
        Phase::Up => {
            let Some(point) = editor(s).tools.drag.take() else { return false };
            if d.cancelled() {
                restore(s);
            } else {
                commit_point(s, point, snap(s, [d.x, d.y]));
            }
            true
        }
    }
}

fn tool_gesture(s: &mut State, d: &Drag) {
    if d.phase == Phase::Down || d.phase == Phase::Up && d.cancelled() {
        return;
    }
    let at = snap(s, [d.x, d.y]);
    let from = snap(s, [d.start_x, d.start_y]);
    let far = d.dx.hypot(d.dy) > DRAG_SLOP;
    let tools = &mut editor(s).tools;
    match (tools.tool.as_mut(), d.phase) {
        (Some(Tool::Draw { start: start @ None, .. }), Phase::Move) if far => {
            *start = Some(from);
            tools.dirty = true;
        }
        (_, Phase::Move) => {}
        (Some(Tool::Draw { start: start @ None, .. }), _) => {
            *start = Some(at);
            tools.dirty = true;
        }
        (Some(Tool::Draw { kind, start: Some(begun) }), _) => {
            let (kind, begun) = (*kind, *begun);
            tools.tool = Some(Tool::Draw { kind, start: None });
            place(s, kind, begun, Some(at), None);
        }
        (Some(Tool::Place { kind, pending: Some(_) }), _) => {
            let kind = *kind;
            let file = (kind == Kind::Bitmap).then(|| tools.image_path.text.trim().to_owned());
            place(s, kind, at, None, file);
        }
        (Some(Tool::Move { grab, unselect }), _) => {
            let (grab, unselect) = (grab.unwrap_or(at), *unselect);
            tools.tool = None;
            let (dx, dy) = um(V2::new(at.x - grab.x, at.y - grab.y));
            let indexes = editor(s).selected.clone();
            finish(s, vec![call("ds_item.move", json!({ "indexes": indexes, "dx": f64::from(dx) / 1000.0, "dy": f64::from(dy) / 1000.0 }))]);
            if unselect {
                select(s, Vec::new());
            }
        }
        _ => {}
    }
}

fn place(s: &mut State, kind: Kind, at: V2, end: Option<V2>, file: Option<String>) {
    let (x, y) = um(at);
    let mut args = json!({ "kind": kind.name(), "x": f64::from(x) / 1000.0, "y": f64::from(y) / 1000.0 });
    if let Some(end) = end {
        let (ex, ey) = um(end);
        args["end_x"] = Value::from(f64::from(ex) / 1000.0);
        args["end_y"] = Value::from(f64::from(ey) / 1000.0);
    }
    if let Some(file) = file {
        args["file"] = Value::from(file);
    }
    if finish(s, vec![call("ds_item.add", args)]) {
        let count = engine(s).design().drawing_sheet_doc().state.sheet.items.len();
        select(s, vec![count - 1]);
    }
}

fn commit_point(s: &mut State, point: usize, at: V2) {
    let Some(index) = edited(s) else { return restore(s) };
    let corners = corners(s);
    let (start, end) = dragged_ends(item(s, index), corners, point, um(at));
    let set = |name: &str, (x, y): (i32, i32)| call("ds_item.set_point", json!({ "index": index, "point": name, "x": f64::from(x) / 1000.0, "y": f64::from(y) / 1000.0 }));
    if !super::apply_as(s, Some(POINT_STEP), vec![set("start", start), set("end", end)], None) {
        restore(s);
    }
}

pub fn hint(s: &State) -> Option<String> {
    let ed = s.ds.as_ref()?;
    Some(
        match ed.tools.tool.as_ref()? {
            Tool::Draw { kind: Kind::Line, start: None, .. } => "Click the start of the line",
            Tool::Draw { kind: Kind::Line, .. } => "Click the end of the line, or press Esc to drop it",
            Tool::Draw { start: None, .. } => "Click a corner of the rectangle",
            Tool::Draw { .. } => "Click the opposite corner, or press Esc to drop the rectangle",
            Tool::Place { kind: Kind::Text, .. } => "Click to place the text",
            Tool::Place { pending: None, .. } => "Type the path of a PNG file, then press Enter",
            Tool::Place { .. } => "Click to place the bitmap",
            Tool::Move { .. } if ed.selected.len() == 1 => "Click to put the item down, or press Esc to put it back",
            Tool::Move { .. } => "Click to put the items down, or press Esc to put them back",
        }
        .to_owned(),
    )
}

pub fn active(s: &State) -> Option<Kind> {
    match s.ds.as_ref()?.tools.tool.as_ref()? {
        Tool::Draw { kind, .. } | Tool::Place { kind, .. } => Some(*kind),
        Tool::Move { .. } => None,
    }
}

pub fn wants_image(s: &State) -> bool {
    matches!(s.ds.as_ref().and_then(|ed| ed.tools.tool.as_ref()), Some(Tool::Place { kind: Kind::Bitmap, .. }))
}
