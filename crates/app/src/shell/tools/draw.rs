// Port of KiCad 10.0.8 pcbnew/tools/drawing_tool.cpp (DrawLine, DrawRectangle, DrawCircle, DrawArc, drawShape and
// drawArc: the clicks, the cancel and delete-last-point steps, the width keys, the 45-degree limit of a rectangle and
// a circle), DrawZone with common/preview_items/polygon_geom_manager.cpp and pcbnew/tools/zone_create_helper.cpp (the
// polygon, zone and rule area outlines), common/preview_items/two_point_assistant.cpp (the readout),
// common/preview_items/arc_geom_manager.cpp (the arc posture), DrawBezier and drawOneBezier with
// common/preview_items/bezier_geom_manager.cpp and bezier_assistant.cpp (the four clicks, the chain) and PlaceVia
// (a click places a via of the default size, as the command does), over the `board.add_*` commands of the engine.
// The dimension tools are in draw_dimension.rs.

mod geometry;
mod status;
pub use status::status;
use geometry::{arc_points, bezier_args, bezier_geometry, bezier_polyline, degrees, snapped_direction, subtended};
use kelvin_engine::action::grid_helper::GridHelperGrids;
use kelvin_engine::core::pcb_import_graphics::Imported;
use kelvin_engine::core::Call;
use kelvin_engine::core::pcb_draw::line_thickness;
use kelvin_engine::geom::V2;
use kelvin_engine::geom::geometry_utils::{get_vector_snapped45, get_vector_snapped90};
use kelvin_engine::libeval::units::EdaUnits;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::pcb::zone::TeardropType;
use rune::{Drag, El, LineCap, Mods, Phase, Shape, Tx, canvas};
use serde_json::{Value, json};

use super::super::engine_away::Preview;
use super::super::keymap::Action;
use super::super::model::LayerId;
use super::super::{State, View};
use super::draw_dimension;
use super::draw_import;
use super::draw_marks;
use super::draw_table;
use super::{via_card, via_net_card};
use super::grid::{self, Anchor, Snapper};
use super::measure::{ANGLE, dimension_label, readout, units};
use super::select::DRAG_SLOP;
use super::{Active, editor, screen, world};

const WIDTH_STEP: i32 = 100_000;
const BEZIER_STEPS: u32 = 48;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Line,
    Rectangle,
    Circle,
    Arc,
    Bezier,
    Polygon,
    Zone,
    RuleArea,
    ZoneCutout,
    ZoneSimilar,
    Text,
    Barcode,
    ReferenceImage,
    TextBox,
    DimAligned,
    DimOrthogonal,
    DimCenter,
    DimRadial,
    DimLeader,
    Via,
    Point,
    Table,
    Characteristics,
    StackupTable,
    ImportGraphics,
}

impl Kind {
    fn grid(self) -> GridHelperGrids {
        match self {
            Kind::Text | Kind::Barcode | Kind::Table => GridHelperGrids::Text,
            Kind::Via | Kind::Point | Kind::Characteristics | Kind::StackupTable => GridHelperGrids::Current,
            _ => GridHelperGrids::Graphics,
        }
    }

    pub fn action(self) -> Action {
        match self {
            Kind::Line => Action::DrawLine,
            Kind::Rectangle => Action::DrawRectangle,
            Kind::Circle => Action::DrawCircle,
            Kind::Arc => Action::DrawArc,
            Kind::Bezier => Action::DrawBezier,
            Kind::Polygon => Action::DrawPolygon,
            Kind::Zone => Action::DrawZone,
            Kind::RuleArea => Action::DrawRuleArea,
            Kind::ZoneCutout => Action::DrawZoneCutout,
            Kind::ZoneSimilar => Action::DrawSimilarZone,
            Kind::Text => Action::DrawText,
            Kind::Barcode => Action::DrawBarcode,
            Kind::ReferenceImage => Action::DrawReferenceImage,
            Kind::TextBox => Action::DrawTextBox,
            Kind::DimAligned => Action::DrawAlignedDimension,
            Kind::DimOrthogonal => Action::DrawOrthogonalDimension,
            Kind::DimCenter => Action::DrawCenterDimension,
            Kind::DimRadial => Action::DrawRadialDimension,
            Kind::DimLeader => Action::DrawLeader,
            Kind::Via => Action::DrawVia,
            Kind::Point => Action::DrawPoint,
            Kind::Table => Action::DrawTable,
            Kind::Characteristics => Action::DrawCharacteristics,
            Kind::StackupTable => Action::DrawStackupTable,
            Kind::ImportGraphics => Action::ImportGraphics,
        }
    }

    fn board_table(self) -> bool {
        matches!(self, Kind::Characteristics | Kind::StackupTable)
    }

    fn fixed_width(self) -> bool {
        self.dimension() || matches!(self, Kind::Via | Kind::Point | Kind::Table | Kind::TextBox | Kind::Barcode | Kind::ReferenceImage | Kind::ImportGraphics) || self.board_table()
    }

    fn dimension(self) -> bool {
        matches!(self, Kind::DimAligned | Kind::DimOrthogonal | Kind::DimCenter | Kind::DimRadial | Kind::DimLeader)
    }

    fn outline(self) -> bool {
        matches!(self, Kind::Polygon | Kind::Zone | Kind::RuleArea | Kind::ZoneCutout | Kind::ZoneSimilar)
    }

    pub(super) fn command(self) -> &'static str {
        match self {
            Kind::Line => "board.add_line",
            Kind::Rectangle => "board.add_rectangle",
            Kind::Circle => "board.add_circle",
            Kind::Arc => "board.add_arc",
            Kind::Bezier => "board.add_bezier",
            Kind::Polygon => "board.add_polygon",
            Kind::Zone => "board.add_zone",
            Kind::RuleArea => "board.add_rule_area",
            Kind::ZoneCutout => "board.add_zone_cutout",
            Kind::ZoneSimilar => "board.add_zone_similar",
            Kind::Text => "board.add_text",
            Kind::Barcode => "board.add_barcode",
            Kind::ReferenceImage => "board.add_reference_image",
            Kind::TextBox => "board.add_text_box",
            Kind::DimAligned | Kind::DimOrthogonal | Kind::DimCenter | Kind::DimRadial | Kind::DimLeader => draw_dimension::command(self),
            Kind::Via => "board.add_via",
            Kind::Point => "board.add_point",
            Kind::Table => "board.add_table",
            Kind::Characteristics => "board.add_board_characteristics",
            Kind::StackupTable => "board.add_stackup_table",
            Kind::ImportGraphics => "board.import_graphics",
        }
    }

    fn first(self) -> &'static str {
        match self {
            Kind::Line | Kind::Rectangle | Kind::TextBox => "click the first point",
            Kind::Table => "click the first corner",
            Kind::Characteristics | Kind::StackupTable => "click where the table goes",
            Kind::Bezier => "click the start",
            Kind::DimAligned | Kind::DimOrthogonal => "click the first point to measure",
            Kind::DimCenter => "click the center",
            Kind::DimRadial => "click the center of the circle",
            Kind::DimLeader => "click the tip of the arrow",
            Kind::Via => "click to place a via",
            Kind::Point => "click to place a point",
            Kind::Polygon | Kind::Zone | Kind::RuleArea | Kind::ZoneCutout | Kind::ZoneSimilar => "click the first corner",
            Kind::Text => "click where the text goes",
            Kind::Barcode => "click where the barcode goes",
            Kind::ReferenceImage => "click where the center of the image goes",
            Kind::Circle | Kind::Arc => "click the center",
            Kind::ImportGraphics => "click where the graphics go",
        }
    }
}

pub struct Draw {
    pub(super) kind: Kind,
    pub(super) snapper: Snapper,
    pub(super) cursor: Option<(V2, Option<Anchor>)>,
    pub(super) points: Vec<V2>,
    pub(super) end: V2,
    pub(super) vertical: bool,
    angle_snap: bool,
    ortho: bool,
    pub(super) height: i32,
    pub(super) inward: bool,
    segments: Vec<(V2, V2)>,
    clockwise: bool,
    locked: bool,
    width: Option<(LayerId, i32)>,
    net: Option<i32>,
    settings: Option<Value>,
    source: Option<Kiid>,
    pub(super) table: std::cell::RefCell<Option<(String, kelvin_engine::pcb::table::Table)>>,
    pub(super) import: Option<(Value, Imported)>,
    pub(super) via_size: (i32, i32),
    committed: bool,
}

impl Draw {
    pub fn new(kind: Kind) -> Draw {
        Draw { kind, snapper: Snapper::default(), cursor: None, points: Vec::new(), end: V2::ZERO, vertical: false, angle_snap: false, ortho: false, height: 0, inward: false, segments: Vec::new(), clockwise: false, locked: false, width: None, net: None, settings: None, source: None, table: Default::default(), import: None, via_size: (0, 0), committed: false }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn first_corner(&self) -> Option<V2> {
        self.points.first().copied()
    }

    pub fn set_settings(&mut self, settings: Value, net: Option<i32>) {
        self.settings = Some(settings);
        if self.kind == Kind::Zone {
            self.net = net;
        }
    }

    pub fn abandon_outline(&mut self) {
        self.reset();
    }

    pub fn can_close_outline(&self) -> bool {
        self.kind.outline()
    }

    pub fn can_undo_point(&self) -> bool {
        matches!(self.kind, Kind::Line | Kind::Arc | Kind::Bezier) || self.kind.outline()
    }

    pub fn is_arc(&self) -> bool {
        self.kind == Kind::Arc
    }

    pub fn has_width(&self) -> bool {
        !self.kind.fixed_width()
    }

    pub fn has_arrows(&self) -> bool {
        matches!(self.kind, Kind::DimAligned | Kind::DimOrthogonal | Kind::DimRadial)
    }

    pub fn is_dimension(&self) -> bool {
        self.kind.dimension()
    }

    pub fn started(&self) -> bool {
        !self.points.is_empty()
    }

    fn reset(&mut self) {
        self.points.clear();
        self.height = 0;
        self.inward = false;
        self.segments.clear();
        self.clockwise = false;
        self.locked = false;
        self.settings = None;
    }
}

fn fresh(mode: i32, kind: Kind) -> Draw {
    let mut d = Draw::new(kind);
    d.set_mode(mode);
    d
}

impl Draw {
    fn set_mode(&mut self, mode: i32) {
        self.angle_snap = mode != 0;
        self.ortho = mode == 2;
    }
}

pub fn set_angle_snap_mode(s: &mut State, mode: i32) {
    if let Some(d) = draw(s) {
        d.set_mode(mode);
    }
}

fn draw(s: &mut State) -> Option<&mut Draw> {
    match &mut s.tools.active {
        Some(Active::Draw(d)) => Some(d),
        _ => None,
    }
}

pub fn selected_zone(s: &State) -> Option<Kiid> {
    let board = s.board()?;
    let [id] = s.shown_selection()[..] else { return None };
    board.zones.iter().any(|zone| zone.uuid == id && zone.teardrop_type == TeardropType::None).then_some(id)
}

fn footprint_kind(kind: Kind) -> bool {
    matches!(kind, Kind::Line | Kind::Rectangle | Kind::Circle | Kind::Arc | Kind::Bezier | Kind::Polygon | Kind::RuleArea | Kind::Text | Kind::TextBox | Kind::Table | Kind::ReferenceImage | Kind::Point | Kind::DimAligned | Kind::DimOrthogonal | Kind::DimCenter | Kind::DimRadial | Kind::DimLeader)
}

fn active_layer_name(s: &State) -> Option<String> {
    let row = s.doc.layer(s.doc.active_layer)?;
    Some(if s.ui.view == View::Footprint { PcbLayerId(i32::from(row.id.0)).name() } else { row.name.clone() })
}

pub fn start(s: &mut State, kind: Kind) {
    let footprint = s.ui.view == View::Footprint && s.footprint_editor.open.is_some() && footprint_kind(kind);
    if !(s.ui.view == View::Board || footprint) || s.engine.is_none() || s.refused_while_autorouting() {
        return;
    }
    if kind == Kind::Via {
        via_card::activate_via_copper(s);
    }
    let mode = s.angle_snap_mode();
    if let Some(d) = draw(s) {
        if d.kind != kind {
            *d = fresh(mode, kind);
        }
        return;
    }
    let source = if matches!(kind, Kind::ZoneCutout | Kind::ZoneSimilar) {
        let Some(zone) = selected_zone(s) else {
            s.say(crate::shell::feedback::Kind::Refusal { near: None }, "Zone", "Select one zone first.");
            return;
        };
        Some(zone)
    } else {
        None
    };
    super::selection_tool(s);
    s.tools.select.cancel();
    let mut d = fresh(mode, kind);
    d.source = source;
    if let Some(engine) = s.engine.as_ref() {
        d.via_size = engine.via_size();
    }
    if kind == Kind::Zone {
        d.net = super::zone_settings::start_net(s);
    }
    s.tools.active = Some(Active::Draw(d));
}

fn ink_layer(s: &State, d: &Draw) -> LayerId {
    let source = d.source.and_then(|id| {
        let board = s.board()?;
        board.zones.iter().find(|zone| zone.uuid == id).map(|zone| zone.first_layer())
    });
    source.and_then(|layer| s.doc.layers.iter().find(|row| i32::from(row.id.0) == layer.0)).map_or(s.doc.active_layer, |row| row.id)
}

pub(super) fn layer(s: &State, d: &Draw) -> Option<(String, i32)> {
    let row = s.doc.layer(s.doc.active_layer)?;
    let base = || line_thickness(s.engine.as_ref().and_then(|e| e.project.as_ref()), PcbLayerId(i32::from(row.id.0)));
    let width = d.width.filter(|(id, _)| *id == row.id).map_or_else(base, |(_, width)| width);
    let name = if s.ui.view == View::Footprint { PcbLayerId(i32::from(row.id.0)).name() } else { row.name.clone() };
    Some((name, width))
}

fn constrained(d: &Draw, at: V2, mods: Mods) -> V2 {
    match d.points.first() {
        Some(&origin) if matches!(d.kind, Kind::Rectangle | Kind::Circle | Kind::TextBox) && mods.cmd => origin + get_vector_snapped45(at - origin, d.kind != Kind::Circle),
        Some(&origin) if d.kind == Kind::Line && d.ortho && !mods.cmd => origin + get_vector_snapped90(at - origin),
        Some(&origin) if d.kind == Kind::Line && d.angle_snap && !mods.cmd => origin + get_vector_snapped45(at - origin, false),
        Some(&origin) if d.kind == Kind::Arc && d.angle_snap && !mods.cmd => snapped_direction(origin, at),
        _ => at,
    }
}

fn follow_arc(d: &mut Draw) {
    let [origin, start] = d.points[..] else { return };
    let (start, end) = (degrees(start - origin), degrees(d.end - origin));
    if !d.locked {
        let mut ccw = end - start;
        if end <= start {
            ccw += 360.0;
        }
        let cw = (ccw - 360.0).abs();
        if ccw.min(cw) >= 90.0 {
            d.locked = true;
        } else {
            d.clockwise = cw < ccw;
        }
    } else if subtended(start, end, d.clockwise).abs() < 90.0 {
        d.locked = false;
    }
}

pub fn moved(s: &mut State, point: [f32; 2], mods: Mods) -> bool {
    let mut snapper = draw(s).map(|d| d.snapper.clone()).unwrap_or_default();
    let snap_mods = if draw(s).is_some_and(|d| draw_dimension::free_height(d)) { Mods { cmd: true, ..mods } } else { mods };
    let kind = draw(s).map_or(GridHelperGrids::Current, |d| d.kind.grid());
    let (cursor, anchor) = grid::best_snap_on(s, world(s, point), snap_mods, &mut snapper, &|_| true, kind);
    let at = editor(s).mirror(s, cursor);
    let is_via = draw(s).is_some_and(|d| d.kind == Kind::Via);
    let via = is_via.then(|| grid::via_snap(s, editor(s).mirror(s, world(s, point)), mods)).flatten();
    let via_size = is_via.then(|| s.engine.as_ref().map(|engine| engine.via_size())).flatten();
    let Some(d) = draw(s) else { return false };
    d.snapper = snapper;
    d.cursor = Some((cursor, anchor));
    if let (Kind::Via, Some(size)) = (d.kind, via_size) {
        d.via_size = size;
    }
    d.end = constrained(d, at, mods);
    if let Some(snapped) = via {
        d.end = snapped;
        d.cursor = Some((snapped, anchor));
    }
    if d.kind == Kind::Arc {
        follow_arc(d);
    }
    if d.kind.dimension() {
        let constrain = d.angle_snap && !mods.cmd;
        draw_dimension::follow(d, at, constrain);
    }
    true
}

pub fn primary(s: &mut State, d: &Drag, tx: &mut Tx) {
    let mods = tx.mods();
    match d.phase {
        Phase::Down => {}
        Phase::Move => {
            moved(s, [d.x, d.y], mods);
        }
        Phase::Up if d.cancelled() => {}
        Phase::Up => {
            moved(s, [d.x, d.y], mods);
            if d.dx.hypot(d.dy) <= DRAG_SLOP {
                place(s, d.clicks >= 2, tx);
            }
        }
    }
}

fn place(s: &mut State, double: bool, tx: &mut Tx) {
    if via_net_card::close(s) {
        return;
    }
    if draw(s).is_some_and(|draw| matches!(draw.kind, Kind::Text | Kind::Barcode | Kind::ReferenceImage)) {
        place_text(s, tx);
    } else if draw(s).is_some_and(|draw| draw.kind == Kind::TextBox && draw.started() && draw.end != draw.points[0]) {
        place_between(s, tx, "board.add_text_box", active_layer_name(s));
    } else if draw(s).is_some_and(|draw| draw.kind == Kind::DimLeader && draw.started() && draw.end != draw.points[0]) {
        place_between(s, tx, "board.add_dimension_leader", active_layer_name(s));
    } else {
        click(s, double);
    }
}

pub fn prime(s: &mut State, point: [f32; 2], tx: &mut Tx) {
    moved(s, point, tx.mods());
    if draw(s).is_some_and(|draw| draw.kind != Kind::ImportGraphics) {
        place(s, false, tx);
    }
}

fn place_text(s: &mut State, tx: &mut Tx) {
    let Some(d) = draw(s) else { return };
    let (at, kind, command) = (d.end, d.kind, d.kind.command());
    let Some(layer) = active_layer_name(s) else { return };
    s.open_symbol_form(command, tx);
    s.fill_form(|form| {
        form.preset_point("at", [i64::from(at.x), i64::from(at.y)]);
        form.fill("layer", &layer);
    });
    tx.focus_when_shown(if kind == Kind::ReferenceImage { "arg-file" } else { "arg-text" }.to_owned(), false);
}

fn place_between(s: &mut State, tx: &mut Tx, command: &'static str, layer: Option<String>) {
    let Some(d) = draw(s) else { return };
    let (start, end) = (d.points[0], d.end);
    d.reset();
    let Some(layer) = layer else { return };
    s.open_symbol_form(command, tx);
    s.fill_form(|form| {
        form.preset_point("start", [i64::from(start.x), i64::from(start.y)]);
        form.preset_point("end", [i64::from(end.x), i64::from(end.y)]);
        form.fill("layer", &layer);
    });
    tx.focus_when_shown("arg-text".to_owned(), false);
}

fn on_shape_end(s: &State, at: V2) -> bool {
    let Some(board) = s.board() else { return false };
    board.drawings.iter().any(|item| matches!(item, Drawing::Shape(shape) if shape.base.start == at || shape.base.end == at))
}

fn click(s: &mut State, double: bool) {
    let grid = s.grid();
    let Some(d) = draw(s) else { return };
    let (kind, end) = (d.kind, d.end);
    let snapped = d.cursor.is_some_and(|(_, anchor)| anchor.is_some());
    if kind == Kind::Via {
        if via_net_card::ask(s, end) {
            return;
        }
        let args = via_args(s, end);
        s.engine_send(Call { command: kind.command().into(), args }, Preview::None, |_| {});
        return;
    }
    if kind == Kind::Point {
        commit(s, json!({ "at": at_json(end) }));
        return;
    }
    if kind == Kind::ImportGraphics {
        draw_import::place(s);
        return;
    }
    if kind.board_table() {
        let units = match units(s) {
            EdaUnits::Mils => "mils",
            _ => "mm",
        };
        let at = draw_table::fitted_at(s, kind, end);
        commit(s, json!({ "at": at_json(at), "units": units }));
        s.tools.active = None;
        return;
    }
    let Some(&origin) = d.points.first() else {
        d.points.push(end);
        d.committed = false;
        if matches!(kind, Kind::Zone | Kind::RuleArea) {
            super::zone_settings::ask(s);
        }
        return;
    };
    match kind {
        Kind::Text | Kind::Barcode | Kind::ReferenceImage | Kind::Via | Kind::Point | Kind::TextBox | Kind::DimLeader | Kind::Characteristics | Kind::StackupTable | Kind::ImportGraphics => {}
        Kind::Polygon | Kind::Zone | Kind::RuleArea | Kind::ZoneCutout | Kind::ZoneSimilar => {
            if double || end == origin {
                finish_outline(s);
            } else if d.points.last() != Some(&end) {
                d.points.push(end);
            }
        }
        Kind::Line => {
            if end == origin || double {
                d.reset();
                return;
            }
            let closing = snapped && on_shape_end(s, end);
            commit(s, json!({ "start": at_json(origin), "end": at_json(end) }));
            let Some(d) = draw(s) else { return };
            d.segments.push((origin, end));
            if closing {
                d.reset();
            } else {
                d.points = vec![end];
            }
        }
        Kind::Table => {
            let args = draw_table::args(grid, d);
            d.reset();
            if let (Some(args), true) = (args, end != origin) {
                commit(s, args);
            }
        }
        Kind::Rectangle | Kind::Circle => {
            if end == origin {
                d.reset();
                return;
            }
            let args = if kind == Kind::Rectangle { json!({ "start": at_json(origin), "end": at_json(end) }) } else { json!({ "center": at_json(origin), "point": at_json(end) }) };
            d.reset();
            commit(s, args);
        }
        Kind::Bezier => bezier_click(s, double),
        Kind::DimAligned | Kind::DimOrthogonal | Kind::DimCenter | Kind::DimRadial => {
            if d.points.len() == 1 {
                if d.end == origin {
                    return;
                }
                if draw_dimension::two_steps(kind) {
                    d.points.push(d.end);
                    d.height = 0;
                    return;
                }
            }
            let Some(args) = draw_dimension::args(d) else { return };
            d.reset();
            d.committed = true;
            commit(s, args);
        }
        Kind::Arc if d.points.len() == 1 => {
            if end != origin {
                d.points.push(end);
                d.locked = false;
            }
        }
        Kind::Arc => {
            let start = d.points[1];
            if degrees(end - origin) == degrees(start - origin) {
                return;
            }
            let args = json!({ "center": at_json(origin), "start": at_json(start), "end": at_json(end), "clockwise": !d.clockwise });
            d.reset();
            commit(s, args);
        }
    }
}

fn bezier_click(s: &mut State, double: bool) {
    let Some(d) = draw(s) else { return };
    let cursor = d.end;
    if double {
        let geometry = bezier_geometry(&d.points, cursor).filter(|_| d.points.len() >= 2);
        d.reset();
        if let Some((start, c1, c2, end)) = geometry.filter(|(start, _, _, end)| end != start) {
            commit(s, bezier_args(start, c1, c2, end));
        }
        return;
    }
    if d.points.len() == 2 && cursor == d.points[0] {
        return;
    }
    d.points.push(cursor);
    let [start, c1, end, tangent] = d.points[..] else { return };
    let c2 = end + end - tangent;
    d.points = if end == c2 { vec![end] } else { vec![end, tangent] };
    commit(s, bezier_args(start, c1, c2, end));
}

fn finish_outline(s: &mut State) {
    let Some(d) = draw(s) else { return };
    let corners: Vec<Value> = d.points.iter().map(|&p| at_json(p)).collect();
    let (kind, zone_net, source, settings) = (d.kind, d.net, d.source, d.settings.take());
    d.reset();
    if corners.len() < 3 {
        return;
    }
    let mut args = json!({ "points": corners });
    if let (Some(zone), true) = (source, matches!(kind, Kind::ZoneCutout | Kind::ZoneSimilar)) {
        args["zone"] = json!(zone.to_string());
    }
    if let Some(settings) = settings {
        args["settings"] = settings;
    }
    if kind == Kind::Zone {
        s.tools.zone_net = zone_net;
    }
    let netless_zone = kind == Kind::Zone && zone_net.is_none();
    commit_then(s, args, move |s| {
        if netless_zone {
            s.say(crate::shell::feedback::Kind::HiddenEdit { undo: true }, "Zone drawn without a net", "Assign a net in Zone Properties.");
        }
        if matches!(kind, Kind::ZoneCutout | Kind::ZoneSimilar) {
            s.tools.active = None;
            let added = std::mem::take(&mut s.last_added).into_iter().collect();
            s.set_selection(added);
        }
    });
}

fn at_json(p: V2) -> Value {
    json!([p.x, p.y])
}

pub(super) fn via_args(s: &mut State, at: V2) -> Value {
    let mut args = json!({ "at": at_json(at) });
    if let Some(engine) = s.engine.as_mut() {
        args["allow_drc_violations"] = json!(engine.route_allows_drc_violations());
    }
    if let Some((diameter, drill)) = s.engine.as_ref().and_then(|e| e.chosen_via_size()) {
        args["diameter"] = json!(diameter);
        args["drill"] = json!(drill);
    }
    args
}

fn step_via_size(s: &mut State, forward: bool) {
    super::route::run_pending_move(s);
    let Some(engine) = s.engine.as_mut() else { return };
    let choice = if forward { "via_size_next" } else { "via_size_prev" };
    match engine.route_step("route.set_sizes", &json!({ "choice": choice })) {
        Ok(step) => {
            if let Some(note) = step.note {
                s.say(crate::shell::feedback::Kind::Mode, "Via size".to_owned(), note);
            }
        }
        Err(error) => {
            let words = s.command_error_words("route.set_sizes", &error);
            s.say(crate::shell::feedback::Kind::Refusal { near: None }, "Not done".to_owned(), words);
        }
    }
}

fn commit(s: &mut State, args: Value) {
    commit_then(s, args, |_| {});
}

fn commit_then(s: &mut State, mut args: Value, then: impl FnOnce(&mut State) + 'static) {
    let Some(Active::Draw(d)) = &s.tools.active else { return };
    let Some((name, width)) = layer(s, d) else { return };
    let kind = d.kind;
    let overridden = d.width.is_some_and(|(id, _)| id == s.doc.active_layer) && !matches!(kind, Kind::Zone | Kind::RuleArea | Kind::ZoneCutout | Kind::ZoneSimilar) && !kind.dimension();
    if !matches!(kind, Kind::ZoneCutout | Kind::ZoneSimilar) {
        args["layer"] = json!(name);
    }
    if s.ui.view == View::Footprint {
        args["document"] = json!(s.footprint_editor.open);
    }
    if overridden {
        args["width"] = json!(width);
    }
    s.engine_send(Call { command: kind.command().into(), args }, Preview::None, move |s| {
        if matches!(kind, Kind::Table | Kind::Characteristics | Kind::StackupTable | Kind::Barcode | Kind::ReferenceImage) {
            let added = std::mem::take(&mut s.last_added).into_iter().collect();
            s.set_selection(added);
            if kind == Kind::Table {
                s.zoom_to_selection(false);
            }
        }
        then(s);
    });
}

pub fn cancel(s: &mut State) {
    match draw(s) {
        Some(d) if d.started() => d.reset(),
        _ => s.tools.active = None,
    }
}

fn delete_last_point(s: &mut State) {
    let Some(d) = draw(s) else { return };
    if !d.started() {
        return;
    }
    match d.kind {
        Kind::Line if d.segments.last().is_some() => {
            let (origin, end) = d.segments.pop().expect("a segment was just seen");
            d.points = vec![origin];
            d.end = end;
            s.history(false);
        }
        Kind::Arc if d.points.len() > 1 => {
            d.points.pop();
            d.locked = false;
        }
        Kind::Bezier if d.points.len() > 1 => {
            d.points.pop();
        }
        Kind::Polygon | Kind::Zone | Kind::RuleArea | Kind::ZoneCutout | Kind::ZoneSimilar if d.points.len() > 1 => {
            d.points.pop();
        }
        _ => d.reset(),
    }
}

pub fn action(s: &mut State, a: Action) -> bool {
    let kind = match a {
        Action::DrawLine => Kind::Line,
        Action::DrawRectangle => Kind::Rectangle,
        Action::DrawCircle => Kind::Circle,
        Action::DrawArc => Kind::Arc,
        Action::DrawBezier => Kind::Bezier,
        Action::DrawAlignedDimension => Kind::DimAligned,
        Action::DrawOrthogonalDimension => Kind::DimOrthogonal,
        Action::DrawCenterDimension => Kind::DimCenter,
        Action::DrawRadialDimension => Kind::DimRadial,
        Action::DrawLeader => Kind::DimLeader,
        Action::DrawVia => Kind::Via,
        Action::DrawPoint => Kind::Point,
        Action::DrawTable => Kind::Table,
        Action::DrawCharacteristics => Kind::Characteristics,
        Action::DrawStackupTable => Kind::StackupTable,
        Action::DrawPolygon => Kind::Polygon,
        Action::DrawZone => Kind::Zone,
        Action::DrawRuleArea => Kind::RuleArea,
        Action::DrawZoneCutout => Kind::ZoneCutout,
        Action::DrawSimilarZone => Kind::ZoneSimilar,
        Action::DrawText => Kind::Text,
        Action::DrawBarcode => Kind::Barcode,
        Action::DrawReferenceImage => Kind::ReferenceImage,
        Action::DrawTextBox => Kind::TextBox,
        Action::ImportGraphics => return (s.ui.view == View::Board || s.ui.view == View::Footprint) && draw_import::open_dialog(s),
        _ => return tool_action(s, a),
    };
    if kind == Kind::ReferenceImage && s.ui.view == View::Board && s.engine.is_some() {
        open_image_form(s);
        return true;
    }
    start(s, kind);
    true
}

fn open_image_form(s: &mut State) {
    let Some(layer) = s.doc.layer(s.doc.active_layer).map(|l| l.name.clone()) else { return };
    s.tools.active = None;
    s.ui.palette_open = true;
    crate::shell::palette::open_form(s, "board.add_reference_image");
    s.fill_form(|form| {
        form.fill("layer", &layer);
    });
}

fn tool_action(s: &mut State, a: Action) -> bool {
    let Some(d) = draw(s) else { return false };
    let (started, arc) = (d.started(), d.kind == Kind::Arc);
    match a {
        Action::RouteViaSizeNext | Action::RouteViaSizePrev if d.kind == Kind::Via => step_via_size(s, a == Action::RouteViaSizeNext),
        Action::RouteViaSizeNext | Action::RouteViaSizePrev => return false,
        Action::RouteCustomSize if d.kind == Kind::Via => {
            super::size_card::open(s);
            return true;
        }
        Action::DrawDeleteLastPoint | Action::RouteUndoSegment => delete_last_point(s),
        Action::DrawCloseOutline if d.can_close_outline() => {
            if started {
                finish_outline(s);
            }
        }
        Action::DrawCloseOutline => {}
        Action::DrawDimensionArrows => {
            if d.has_arrows() {
                d.inward = !d.inward;
            }
        }
        Action::Undo if started => d.reset(),
        Action::DrawArcPosture | Action::RouteSwitchPosture if arc => {
            d.clockwise = !d.clockwise;
            d.locked = true;
        }
        Action::DrawArcPosture | Action::RouteSwitchPosture => {}
        Action::DrawWidthUp | Action::DrawWidthDown if !d.has_width() => {}
        Action::DrawWidthUp | Action::DrawWidthDown => {
            let id = s.doc.active_layer;
            if let Some(Active::Draw(d)) = &s.tools.active
                && let Some((_, width)) = layer(s, d)
            {
                let next = if a == Action::DrawWidthUp { width + WIDTH_STEP } else { width - WIDTH_STEP };
                if next > 0 && (a == Action::DrawWidthUp || width > WIDTH_STEP) {
                    if let Some(d) = draw(s) {
                        d.width = Some((id, next));
                    }
                }
            }
        }
        _ => return false,
    }
    true
}

pub(super) fn halo_stroke(shape: Shape, points: Vec<[f32; 2]>, closed: bool, width: f32, ink: rune::Color, halo: rune::Color) -> Shape {
    shape.stroke_with(points.clone(), closed, width + 4.0, LineCap::Round, halo).stroke_with(points, closed, width, LineCap::Round, ink)
}

pub(super) fn circle(center: [f32; 2], radius: f32) -> Vec<[f32; 2]> {
    let n = (radius.sqrt() * 8.0).clamp(32.0, 256.0) as usize;
    (0..n)
        .map(|k| {
            let a = k as f32 / n as f32 * std::f32::consts::TAU;
            [center[0] + radius * a.cos(), center[1] + radius * a.sin()]
        })
        .collect()
}

pub fn overlay(s: &State, d: &Draw) -> Vec<El> {
    let mut out = shapes(s, d);
    if let Some(&origin) = d.points.first().filter(|_| !matches!(d.kind, Kind::Via | Kind::Point | Kind::Table | Kind::ImportGraphics) && !d.kind.board_table()) {
        out.push(super::draw_marks::start_mark(s, screen(s, editor(s).mirror(s, origin))));
    }
    out
}

fn shapes(s: &State, d: &Draw) -> Vec<El> {
    let c = &s.theme.c;
    let mut out = Vec::new();
    out.extend(grid::guides(s, &d.snapper));
    if let Some((_, Some(anchor))) = d.cursor {
        out.push(grid::marker(s, anchor));
    }
    if d.kind == Kind::Via {
        return draw_marks::via(s, d, out);
    }
    if d.kind == Kind::Point {
        return draw_marks::point(s, d, out);
    }
    if d.kind.board_table() {
        return draw_table::board_overlay(s, d, out);
    }
    if d.kind == Kind::ImportGraphics {
        return draw_import::overlay(s, d, out);
    }
    if s.palette.form.as_ref().is_some_and(|form| form.creating.is_some()) {
        return out;
    }
    let Some(&origin) = d.points.first() else { return out };
    let scale = super::canvas(s).points_per_nm as f32;
    let to_screen = |p: V2| screen(s, editor(s).mirror(s, p));
    let view = |p: V2| editor(s).mirror(s, p);
    let halo = rune::Color { a: 0.7, ..c.ground };
    let Some((_, width)) = layer(s, d) else { return out };
    let ink = rune::Color { a: 0.8, ..s.layer_color(ink_layer(s, d)) };
    let stroke = draw_marks::stroke(width as f32, scale);
    let guide = rune::Color { a: 0.6, ..c.accent };
    let end = d.end;
    if d.kind.dimension() {
        return draw_dimension::overlay(s, d, out);
    }
    if d.kind == Kind::Table {
        return draw_table::overlay(s, d, out);
    }
    let mut shape = Shape::new();
    if d.kind.outline() {
        let chain: Vec<[f32; 2]> = d.points.iter().copied().chain([end]).map(to_screen).collect();
        let fill_alpha = match d.kind {
            Kind::Polygon => 0.25,
            Kind::RuleArea => 0.12,
            _ => draw_marks::PREVIEW_FILL,
        };
        if chain.len() >= 3 {
            shape = shape.fill(chain.clone(), rune::Color { a: fill_alpha, ..ink });
        }
        let first = chain[0];
        let last = chain[chain.len() - 1];
        shape = shape.line(last, first, 1.0, LineCap::Butt, guide);
        shape = if d.kind == Kind::RuleArea {
            draw_marks::dashed(shape, &chain, false, stroke, rune::Color { a: 0.9, ..ink })
        } else {
            halo_stroke(shape, chain.clone(), false, stroke, ink, halo)
        };
        shape = draw_marks::markers(shape, &[first, last], ink, halo);
        out.push(canvas(shape).key("draw").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
        if d.kind == Kind::RuleArea {
            out.push(draw_marks::value_pill(s, "Rule area".to_owned(), [last[0] + 10.0, last[1] + 10.0]));
        }
        return out;
    }
    let strings: Vec<String>;
    let vector = end - origin;
    let (dx, dy) = (f64::from(vector.x), f64::from(vector.y));
    match d.kind {
        Kind::Line => {
            shape = halo_stroke(shape, vec![to_screen(origin), to_screen(end)], false, stroke, ink, halo);
            shape = draw_marks::markers(shape, &[to_screen(origin), to_screen(end)], ink, halo);
            let angle = -dy.atan2(dx).to_degrees();
            strings = vec![dimension_label("l", dx.hypot(dy), units(s), true), dimension_label(ANGLE, angle, EdaUnits::Degrees, true)];
        }
        Kind::Rectangle | Kind::TextBox => {
            let corners = [origin, V2::new(end.x, origin.y), end, V2::new(origin.x, end.y)].map(to_screen).to_vec();
            shape = shape.fill(corners.clone(), rune::Color { a: draw_marks::PREVIEW_FILL, ..ink });
            shape = halo_stroke(shape, corners.clone(), true, stroke, ink, halo);
            shape = draw_marks::markers(shape, &corners[..2], ink, halo);
            strings = vec![dimension_label("x", dx.abs(), units(s), true), dimension_label("y", dy.abs(), units(s), true)];
        }
        Kind::Circle => {
            let radius = (dx.hypot(dy) as f32) * scale;
            shape = halo_stroke(shape, circle(to_screen(origin), radius), true, stroke, ink, halo);
            shape = shape.line(to_screen(origin), to_screen(end), 1.0, LineCap::Butt, guide);
            shape = draw_marks::markers(shape, &[to_screen(origin), to_screen(end)], ink, halo);
            strings = vec![dimension_label("r", dx.hypot(dy), units(s), true)];
        }
        Kind::Polygon | Kind::Zone | Kind::RuleArea | Kind::ZoneCutout | Kind::ZoneSimilar | Kind::Text | Kind::Barcode | Kind::ReferenceImage | Kind::Via | Kind::Point | Kind::Table | Kind::Characteristics | Kind::StackupTable | Kind::ImportGraphics | Kind::DimAligned | Kind::DimOrthogonal | Kind::DimCenter | Kind::DimRadial | Kind::DimLeader => return out,
        Kind::Bezier => {
            let Some((start, c1, c2, finish)) = bezier_geometry(&d.points, end) else { return out };
            let handle = rune::Color { a: 0.95, ..c.accent };
            shape = shape.line(to_screen(start), to_screen(c1), 1.5, LineCap::Round, handle);
            if d.points.len() == 3 {
                shape = shape.line(to_screen(end), to_screen(c2), 1.5, LineCap::Round, handle);
            }
            if d.points.len() >= 2 {
                let curve = bezier_polyline(start, c1, c2, finish).into_iter().map(to_screen).collect::<Vec<_>>();
                shape = halo_stroke(shape, curve, false, stroke, ink, halo);
            }
            out.push(canvas(shape).key("draw").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
            return out;
        }
        Kind::Arc => {
            let first = d.points.get(1).copied();
            shape = shape.line(to_screen(origin), to_screen(first.unwrap_or(end)), 1.0, LineCap::Butt, guide);
            let Some(start) = first else {
                let radius = dx.hypot(dy);
                shape = shape.stroke_with(circle(to_screen(origin), radius as f32 * scale), true, 1.0, LineCap::Butt, guide);
                let first_angle = (-degrees(vector)).rem_euclid(360.0);
                let strings = vec![dimension_label("r", radius, units(s), true), dimension_label(ANGLE, first_angle, EdaUnits::Degrees, true)];
                out.push(canvas(shape).key("draw").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
                out.push(readout(s, strings, view(origin), view(end), to_screen(end)));
                return out;
            };
            let radius = f64::from((start - origin).euclidean_norm());
            let reach = if dx == 0.0 && dy == 0.0 { 1.0 } else { radius / dx.hypot(dy) };
            let ray = origin + V2::new((dx * reach) as i32, (dy * reach) as i32);
            shape = shape.line(to_screen(origin), to_screen(ray), 1.0, LineCap::Butt, guide);
            if let Some(points) = arc_points(origin, start, end, d.clockwise) {
                shape = halo_stroke(shape, points.into_iter().map(to_screen).collect::<Vec<_>>(), false, stroke, ink, halo);
                shape = draw_marks::markers(shape, &[to_screen(start), to_screen(end)], ink, halo);
            }
            let (start_angle, end_angle) = (degrees(start - origin), degrees(end - origin));
            let sweep = subtended(start_angle, end_angle, d.clockwise);
            let first_angle = -(start_angle - if d.clockwise { 360.0 } else { 0.0 });
            let last_angle = (first_angle + sweep + 180.0).rem_euclid(360.0) - 180.0;
            strings = vec![dimension_label("sweep", sweep, EdaUnits::Degrees, true), dimension_label(ANGLE, last_angle, EdaUnits::Degrees, true)];
        }
    }
    out.push(canvas(shape).key("draw").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
    if d.kind == Kind::TextBox && vector != V2::ZERO {
        let centre = to_screen(V2::new((origin.x + end.x) / 2, (origin.y + end.y) / 2));
        out.push(draw_marks::value_pill(s, "Text".to_owned(), [centre[0] - 14.0, centre[1] - 9.0]));
    }
    if vector != V2::ZERO {
        out.push(readout(s, strings, view(origin), view(end), to_screen(end)));
    }
    out
}

pub fn via_track_scene(s: &mut State) {
    start(s, Kind::Via);
    let track = s.engine.as_ref().and_then(|engine| {
        engine.design().board.as_ref().and_then(|(_, board)| {
            board.tracks.iter().find_map(|track| match track {
                kelvin_engine::pcb::track::BoardTrack::Track(track) if track.mid.is_none() && (track.end - track.start).euclidean_norm() > 6_000_000 => Some((track.start, track.end, track.width)),
                _ => None,
            })
        })
    });
    let Some((a, b, width)) = track else { return };
    let (middle, along) = (V2::new((a.x + b.x) / 2, (a.y + b.y) / 2), (b - a).euclidean_norm().max(1) as f64);
    let aside = V2::new((-(b.y - a.y) as f64 / along * f64::from(width) / 4.0) as i32, ((b.x - a.x) as f64 / along * f64::from(width) / 4.0) as i32);
    let point = screen(s, editor(s).mirror(s, middle + aside));
    s.ui.pointer = Some(point);
    moved(s, point, Mods::default());
}

mod scenes;
pub use scenes::scene;

#[cfg(test)]
mod tests;
