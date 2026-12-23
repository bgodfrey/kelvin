// Port of KiCad 10.0.8 eeschema/tools/sch_line_wire_bus_tool.cpp (doDrawSegments, startSegments and computeBreakPoint
// in the 90-degree line mode that KiCad starts in) and eeschema/tools/sch_drawing_tools.cpp (SingleClickPlace for
// junctions and no-connect flags; TwoClickPlace for labels, whose first click opens the label's form). A wire, a bus and
// a graphic line are two segments from the last click to the cursor; a click that lands on a terminal point ends the
// chain, as a double click, Enter and End do. The tool stays after each item; Escape drops the chain, a second Escape
// leaves the tool.

use std::collections::HashSet;

use kelvin_engine::core::Call;
use kelvin_engine::core::footprint_defaults;
use kelvin_engine::sch::field::FieldId;
use kelvin_engine::geom::V2;
use kelvin_engine::geom::point_types::PT_END;
use kelvin_engine::kiid::Kiid;
use kelvin_render::Emphasis;
use rune::{Drag, El, Key, LineCap, Mods, Phase, Shape, Tx, canvas, text};
use serde_json::json;

use super::super::keymap::Action;
use super::super::palette::form::sheet_of;
use super::super::{SHEET, State, View};
use crate::theme::schematic::sheet_colors;
use crate::theme::text as ty;
use super::draw_marks;
use super::grid::{self, Anchor};
use super::{Active, screen, world};

mod cues;
mod edge;
mod preview;
mod scenes;
mod unfold;
use cues::cues;
use edge::sheet_edge;
use preview::preview;
pub use scenes::{scene_unfold, scene_next_unit, scene_drag, scene_drag_collision, scene_sheet_import_staged, scene_image_staged, scene_label_staged, scene_class_label_form, scene_sheet_pin_template, scene_sheet_from_file, scene_sheet_form, scene_sheet_pin, wire_zoom};
pub use unfold::start_unfold;
use unfold::unfold_start;

fn staged(s: &mut State, command: &str, args: serde_json::Value) {
    s.engine_call(Call { command: command.into(), args });
}

const WIRE_WIDTH: f64 = 1_524.0;
const BUS_WIDTH: f64 = 3_048.0;
const JUNCTION_DIAMETER: f64 = 9_144.0;
const NO_CONNECT_SIZE: f64 = 12_192.0;
const BUS_ENTRY: i32 = 25_400;
const PILL_H: f32 = 18.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Wire,
    Bus,
    Line,
    Junction,
    NoConnect,
    Label,
    GlobalLabel,
    HierLabel,
    Symbol,
    Power,
    Text,
    Rectangle,
    Circle,
    Arc,
    Sheet,
    SheetPin,
    BusEntry,
    Bezier,
    TextBox,
    Table,
    RuleArea,
    Image,
    ClassLabel,
    Import,
}

pub struct Placing {
    pub lib_id: String,
    pub unit_of: Option<Kiid>,
    pub unit: Option<i32>,
    pub body_style: Option<i32>,
    pub block: bool,
    pub linked: bool,
    pub angle: i32,
    pub mirror: &'static str,
    pub keep: bool,
    pub chain: bool,
}

impl Placing {
    fn plain(lib_id: String) -> Placing {
        Placing { lib_id, unit_of: None, unit: None, body_style: None, block: false, linked: false, angle: 0, mirror: "none", keep: true, chain: false }
    }
}

impl Kind {
    pub fn action(self) -> Action {
        match self {
            Kind::Wire => Action::DrawWires,
            Kind::Bus => Action::DrawBuses,
            Kind::Line => Action::DrawGraphicLines,
            Kind::Junction => Action::PlaceJunction,
            Kind::NoConnect => Action::PlaceNoConnect,
            Kind::Label => Action::PlaceLabel,
            Kind::GlobalLabel => Action::PlaceGlobalLabel,
            Kind::HierLabel => Action::PlaceHierLabel,
            Kind::Symbol => Action::PlaceSymbol,
            Kind::Power => Action::PlacePower,
            Kind::Text => Action::PlaceSchText,
            Kind::Rectangle => Action::SymbolRectangle,
            Kind::Circle => Action::SymbolCircle,
            Kind::Arc => Action::SymbolArc,
            Kind::Sheet => Action::DrawSheet,
            Kind::SheetPin => Action::PlaceSheetPin,
            Kind::BusEntry => Action::PlaceBusEntry,
            Kind::Bezier => Action::DrawBezier,
            Kind::TextBox => Action::DrawTextBox,
            Kind::Table => Action::DrawTable,
            Kind::RuleArea => Action::DrawRuleArea,
            Kind::Image => Action::PlaceImage,
            Kind::ClassLabel => Action::PlaceClassLabel,
            Kind::Import => Action::ImportSheetGraphics,
        }
    }

    fn chain(self) -> Option<(&'static str, &'static str)> {
        match self {
            Kind::Wire => Some(("wire", "wire.add")),
            Kind::Bus => Some(("bus", "bus.add")),
            Kind::Line => Some(("notes", "line.add")),
            _ => None,
        }
    }

    fn grid(self) -> &'static str {
        match self {
            Kind::Wire | Kind::Bus | Kind::Junction => "wires",
            Kind::Line | Kind::Rectangle | Kind::Circle | Kind::Arc | Kind::Bezier | Kind::TextBox | Kind::Table | Kind::RuleArea | Kind::Image | Kind::Import => "graphics",
            Kind::Text => "text",
            Kind::BusEntry => "wires",
            _ => "connectable",
        }
    }

    fn corners(self) -> Option<usize> {
        match self {
            Kind::Rectangle | Kind::Circle | Kind::Sheet | Kind::TextBox | Kind::Table => Some(2),
            Kind::Arc => Some(3),
            Kind::Bezier => Some(4),
            _ => None,
        }
    }

    fn label(self) -> Option<&'static str> {
        match self {
            Kind::Label => Some("label"),
            Kind::GlobalLabel => Some("global_label"),
            Kind::HierLabel => Some("hierarchical_label"),
            Kind::ClassLabel => Some("netclass_flag"),
            _ => None,
        }
    }
}

struct Unfold {
    bus: Kiid,
    member: String,
    at: V2,
    origin: V2,
}

pub struct Draw {
    kind: Kind,
    segments: Vec<(V2, V2)>,
    cursor: Option<(V2, bool)>,
    pub placing: Option<Placing>,
    corners: Vec<V2>,
    entry: usize,
    unfold: Option<Unfold>,
    block: Option<String>,
    source: Option<std::path::PathBuf>,
    mode: i32,
    posture: bool,
    pins: Vec<(V2, bool)>,
    grid: i32,
    staged: Option<Call>,
    staged_bounds: Option<(V2, V2)>,
    quit_on_draw: bool,
    source_segment: Option<Kiid>,
}

const LINE_MODE_FREE: i32 = 0;
const LINE_MODE_45: i32 = 2;

impl Draw {
    pub fn new(kind: Kind) -> Draw {
        Draw { kind, segments: Vec::new(), cursor: None, placing: None, corners: Vec::new(), entry: 0, unfold: None, block: None, source: None, mode: 1, posture: false, pins: Vec::new(), grid: 0, staged: None, staged_bounds: None, quit_on_draw: false, source_segment: None }
    }

    pub fn rigged(kind: Kind, points: &[V2], cursor: V2, anchored: bool, mode: i32) -> Draw {
        let mut draw = Draw { kind, segments: Vec::new(), cursor: Some((cursor, anchored)), placing: None, corners: Vec::new(), entry: 0, unfold: None, block: None, source: None, mode, posture: false, pins: Vec::new(), grid: 0, staged: None, staged_bounds: None, quit_on_draw: false, source_segment: None };
        if kind.corners().is_some() {
            draw.corners = points.to_vec();
        } else if let Some(&first) = points.first() {
            draw.click(first);
            for &point in &points[1..] {
                draw.follow(point);
                draw.click(point);
            }
            draw.follow(cursor);
        }
        draw
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn has_ghost(&self) -> bool {
        self.placing.is_some() || self.staged.is_some() || self.unfold.is_some() || self.block.is_some()
    }

    pub fn first_point(&self) -> Option<V2> {
        self.segments.first().map(|segment| segment.0).or_else(|| self.corners.first().copied())
    }

    pub fn drawing(&self) -> bool {
        !self.segments.is_empty() || !self.corners.is_empty() || self.staged.is_some()
    }

    pub fn hint(&self) -> String {
        if self.placing.is_none() && matches!(self.kind, Kind::Symbol | Kind::Power) && self.staged.is_none() {
            return "click to choose the next symbol".to_owned();
        }
        if let Some(placing) = &self.placing {
            if placing.unit_of.is_some() {
                return format!("click to place the next unit of {}", placing.lib_id);
            }
            if placing.linked {
                return "click to place another copy of the design block that the group links to".to_owned();
            }
            if placing.block {
                return format!("click to place the design block {}", placing.lib_id);
            }
            return format!("click to place {}; R turns it, X and Y mirror it", placing.lib_id);
        }
        if self.staged.is_some() {
            return "click where it goes; Esc drops it".to_owned();
        }
        if self.unfold.is_some() {
            return "click where the label goes; more clicks bend the wire; a pin, double-click or Enter ends it".to_owned();
        }
        let hint = match (self.kind, self.drawing()) {
            (Kind::Wire | Kind::Bus | Kind::Line, false) => "click where it starts",
            (Kind::Wire | Kind::Bus | Kind::Line, true) => "click to bend; double-click, Enter or a pin ends it; / turns the corner; Shift+Space changes the line mode",
            (Kind::Junction, _) => "click to place a junction",
            (Kind::Text, _) => "click where the text goes",
            (Kind::SheetPin, _) => "click on the edge of a sheet",
            (Kind::BusEntry, _) => "click to place the entry; R turns it, X and Y mirror it",
            (Kind::Rectangle | Kind::Sheet, false) => "click the first corner",
            (Kind::Rectangle | Kind::Sheet, true) => "click the opposite corner",
            (Kind::Circle, false) => "click the center",
            (Kind::Circle, true) => "click a point on the circle",
            (Kind::Arc, false) => "click the start",
            (Kind::Arc, true) => "click the next point of the arc",
            (Kind::Bezier, false) => "click the start of the curve",
            (Kind::Bezier, true) => "click the two control points, then the end",
            (Kind::TextBox | Kind::Table, false) => "click the first corner",
            (Kind::TextBox | Kind::Table, true) => "click the opposite corner",
            (Kind::RuleArea, false) => "click the first corner",
            (Kind::RuleArea, true) => "click the next corner; double-click or Enter closes the area",
            (Kind::Image, _) => "click where the center of the image goes",
            (Kind::NoConnect, _) => "click a pin to place a no-connect flag",
            _ => "click where the label goes",
        };
        hint.to_owned()
    }

    fn follow(&mut self, at: V2) {
        let n = self.segments.len();
        if n < 2 {
            return;
        }
        let (start, end) = self.segments[n - 2];
        if self.mode == LINE_MODE_FREE {
            self.segments[n - 2].1 = at;
            self.segments[n - 1] = (at, at);
            return;
        }
        let forced_side = self.pins.iter().find(|(position, _)| *position == start).map(|&(_, left)| left);
        let mut at = at;
        let forty_five = self.mode == LINE_MODE_45;
        let posture = self.posture;
        let delta = at - start;
        let (x_dir, y_dir) = (if delta.x > 0 { 1 } else { -1 }, if delta.y > 0 { 1 } else { -1 });
        let (next_start, next_end) = self.segments[n - 1];
        let (mut prefer_horizontal, mut prefer_vertical) = if forty_five && posture {
            (next_end.x != next_start.x, next_end.y != next_start.y)
        } else {
            (end.x != start.x, end.y != start.y)
        };
        if let Some(left) = forced_side {
            if at.x == start.x {
                at.x += if left { -self.grid } else { self.grid };
            }
            (prefer_horizontal, prefer_vertical) = (true, false);
        }
        let break_vertical = || match (forty_five, posture) {
            (true, false) => V2::new(start.x, at.y - y_dir * delta.x.abs()),
            (true, true) => V2::new(at.x, start.y + y_dir * delta.x.abs()),
            _ => V2::new(start.x, at.y),
        };
        let break_horizontal = || match (forty_five, posture) {
            (true, false) => V2::new(at.x - x_dir * delta.y.abs(), start.y),
            (true, true) => V2::new(start.x + x_dir * delta.y.abs(), at.y),
            _ => V2::new(at.x, start.y),
        };
        let mut mid = V2::ZERO;
        if prefer_vertical {
            mid = break_vertical();
        } else if prefer_horizontal {
            mid = break_horizontal();
        }
        let from_mid = mid - start;
        if forty_five && !posture && ((from_mid.x < 0) != (delta.x < 0) || (from_mid.y < 0) != (delta.y < 0)) {
            (prefer_vertical, prefer_horizontal) = (false, false);
        } else if forty_five && posture && (from_mid.x.abs() > delta.x.abs() || from_mid.y.abs() > delta.y.abs()) {
            (prefer_vertical, prefer_horizontal) = (false, false);
        }
        if !prefer_horizontal && !prefer_vertical {
            mid = if delta.x.abs() < delta.y.abs() { break_vertical() } else { break_horizontal() };
        }
        self.segments[n - 2].1 = mid;
        self.segments[n - 1] = (mid, at);
    }

    fn track(&mut self, at: V2) {
        if self.segments.len() <= 2
            && let Some(unfold) = &self.unfold
        {
            let start = unfold_start(unfold.origin, at);
            self.segments = vec![(start, start), (start, start)];
        }
        self.follow(at);
    }

    fn click(&mut self, at: V2) {
        let n = self.segments.len();
        if n == 0 {
            self.segments = vec![(at, at), (at, at)];
            return;
        }
        let null = |segment: (V2, V2)| segment.0 == segment.1;
        if !null(self.segments[n - 1]) || !null(self.segments[n - 2]) {
            self.segments[n - 1].1 = at;
            self.segments.push((at, at));
            if self.mode == LINE_MODE_45 {
                self.segments.push((at, at));
            }
        }
    }

    fn points(&self) -> Vec<V2> {
        let mut points: Vec<V2> = Vec::new();
        for &(a, b) in self.segments.iter().filter(|(a, b)| a != b) {
            if points.last() != Some(&a) {
                points.push(a);
            }
            points.push(b);
        }
        points
    }

    fn undo_last_segment(&mut self) -> bool {
        if self.segments.len() <= 2 {
            return false;
        }
        self.segments.pop();
        if self.mode == LINE_MODE_FREE {
            self.segments.pop();
            let end = self.segments[self.segments.len() - 1].1;
            self.segments.push((end, end));
        }
        let at = self.segments[self.segments.len() - 1].1;
        self.follow(at);
        true
    }

    fn switch_posture(&mut self) {
        let n = self.segments.len();
        if n < 2 {
            return;
        }
        if self.mode == LINE_MODE_45 {
            self.posture = !self.posture;
            let at = self.segments[n - 1].1;
            self.follow(at);
            return;
        }
        let (second, first) = (self.segments[n - 1], self.segments[n - 2]);
        let (delta_first, delta_second) = (first.1 - first.0, second.1 - second.0);
        self.segments[n - 1].0 = second.1 - delta_first;
        self.segments[n - 2].1 = first.0 + delta_second;
    }
}

fn nm(p: V2) -> [i64; 2] {
    [i64::from(p.x) * 100, i64::from(p.y) * 100]
}

fn draw(s: &mut State) -> Option<&mut Draw> {
    match s.tools.active.as_mut() {
        Some(Active::SheetDraw(d)) => Some(d),
        _ => None,
    }
}

pub fn start_at(s: &mut State, kind: Kind, at: V2, quit_on_draw: bool) {
    start(s, kind);
    if let Some(d) = draw(s) {
        d.quit_on_draw = quit_on_draw;
    }
    press(s, kind, at, &mut Tx::default());
}

pub fn start_at_line(s: &mut State, kind: Kind, at: V2, source: Kiid) {
    start_at(s, kind, at, true);
    if let Some(d) = draw(s) {
        d.source_segment = Some(source);
    }
}

pub fn start(s: &mut State, kind: Kind) {
    if s.ui.view != View::Schematic || s.sheets.is_none() || s.engine.is_none() {
        return;
    }
    super::take_over(s);
    if let Some(dialog) = s.sheet_sync.as_mut() {
        dialog.placing = None;
    }
    s.tools.active = Some(Active::SheetDraw(Draw::new(kind)));
}

pub(super) fn snap(s: &State, kind: Kind, point: [f32; 2], mods: Mods) -> (V2, bool) {
    let at = world(s, point);
    let (Some(engine), (Some(document), _)) = (s.engine.as_ref(), sheet_of(s)) else { return (at, false) };
    let reply = engine.query("grid.snap", &grid::with_sheet_grids(s, json!({ "document": document, "at": nm(at), "grid": kind.grid(), "snap_to_grid": !mods.cmd && super::grid_snapping(s) })));
    let Ok(reply) = reply else { return (at, false) };
    let [x, y] = [0, 1].map(|k| reply["at"][k].as_i64().unwrap_or(0) as i32 / 100);
    let anchored = reply["snapped_to"] == "anchor";
    if mods.shift && anchored {
        let size = reply["grid"].as_f64().unwrap_or(0.0) / 100.0;
        return (grid::align(at, size, V2::ZERO), false);
    }
    (V2::new(x, y), anchored)
}

fn terminal(s: &State, layer: &str, at: V2) -> bool {
    let (Some(engine), (Some(document), _)) = (s.engine.as_ref(), sheet_of(s)) else { return false };
    engine.query("terminal.point", &json!({ "document": document, "at": nm(at), "layer": layer })).is_ok_and(|reply| reply["terminal"] == true)
}

pub fn refresh(s: &mut State) {
    sync_line_mode(s);
    if let Some(d) = draw(s)
        && let Some((at, _)) = d.cursor
    {
        d.track(at);
    }
}

fn sheet_pins(s: &State) -> Vec<(V2, bool)> {
    use kelvin_engine::sch::screen::SchItem;
    use kelvin_engine::sch::sheet::SheetSide;
    let Some(design) = s.engine.as_ref().map(|engine| engine.design()) else { return Vec::new() };
    let Some(doc) = sheet_of(s).0.and_then(|document| design.document(&document).ok()) else { return Vec::new() };
    design
        .screen(doc)
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
        .flat_map(|sheet| sheet.pins.iter())
        .filter(|pin| matches!(pin.side, SheetSide::Left | SheetSide::Right))
        .map(|pin| (pin.text.pos, pin.side == SheetSide::Left))
        .collect()
}

fn sync_line_mode(s: &mut State) {
    let mode = s.ui.eeschema.drawing_line_mode;
    let grid = (s.grid() / 100) as i32;
    let kind = draw(s).map(|d| d.kind);
    let pins = if kind.is_some_and(|kind| kind.chain().is_some()) && draw(s).is_some_and(|d| d.pins.is_empty() && d.segments.len() <= 2) { sheet_pins(s) } else { Vec::new() };
    if let Some(d) = draw(s) {
        d.mode = mode;
        d.grid = grid;
        if !pins.is_empty() {
            d.pins = pins;
        }
    }
}

pub fn moved(s: &mut State, point: [f32; 2], mods: Mods) -> bool {
    sync_line_mode(s);
    let Some(kind) = draw(s).map(|d| d.kind) else { return false };
    let (at, anchored) = snap(s, kind, point, mods);
    let mut moved_to = false;
    if let Some(d) = draw(s) {
        moved_to = d.cursor.map(|(p, _)| p) != Some(at);
        d.cursor = Some((at, anchored));
        d.track(at);
    }
    if moved_to {
        ghost(s);
    }
    true
}

pub fn prime(s: &mut State, point: [f32; 2], tx: &mut Tx) {
    moved(s, point, tx.mods());
    let Some((kind, Some((at, _)))) = draw(s).map(|d| (d.kind, d.cursor)) else { return };
    if !matches!(kind, Kind::SheetPin | Kind::Import) {
        press(s, kind, at, tx);
    }
}

pub fn primary(s: &mut State, d: &Drag, tx: &mut Tx) {
    sync_line_mode(s);
    let Some(kind) = draw(s).map(|d| d.kind) else { return };
    let (at, anchored) = snap(s, kind, [d.x, d.y], tx.mods());
    if let Some(draw) = draw(s) {
        draw.cursor = Some((at, anchored));
    }
    match d.phase {
        Phase::Down => press(s, kind, at, tx),
        Phase::Up if !d.cancelled() && kind.corners() == Some(2) && d.dx.hypot(d.dy) > 4.0 && draw(s).is_some_and(|t| t.corners.len() == 1) => press(s, kind, at, tx),
        Phase::Up if !d.cancelled() && d.clicks >= 2 && kind == Kind::RuleArea => finish_polygon(s),
        Phase::Up if !d.cancelled() && d.clicks >= 2 && kind.chain().is_some() => {
            if let Some(draw) = draw(s) {
                draw.follow(at);
            }
            finish(s);
        }
        _ => {}
    }
}

fn press(s: &mut State, kind: Kind, at: V2, tx: &mut Tx) {
    if kind == Kind::RuleArea {
        if let Some(d) = draw(s)
            && d.corners.last() != Some(&at)
        {
            d.corners.push(at);
        }
        return;
    }
    if let Some(count) = kind.corners() {
        let Some(d) = draw(s) else { return };
        if d.corners.last() != Some(&at) {
            d.corners.push(at);
        }
        if d.corners.len() == count {
            finish_corners(s, tx);
        }
        return;
    }
    let Some((layer, _)) = kind.chain() else { return place(s, kind, at, tx) };
    let ends_here = draw(s).is_some_and(|d| d.drawing()) && terminal(s, layer, at);
    let Some(d) = draw(s) else { return };
    if d.drawing() && ends_here {
        if let Some(last) = d.segments.last_mut() {
            last.1 = at;
        }
        finish(s);
        return;
    }
    d.click(at);
    d.follow(at);
}

impl Draw {
    pub fn action(&self) -> Action {
        match &self.staged {
            Some(call) if call.command == "sheet.import" => Action::ImportSheet,
            _ if self.source.is_some() => Action::DrawSheetFromFile,
            _ => self.kind.action(),
        }
    }

    pub fn stages(&self) -> bool {
        matches!(self.kind, Kind::Text | Kind::Label | Kind::GlobalLabel | Kind::HierLabel | Kind::ClassLabel | Kind::Import | Kind::Image)
    }
}

pub fn stage(s: &mut State, call: Call) {
    remember(s, &call);
    if let Some(d) = draw(s) {
        d.staged = Some(call);
    }
    ghost(s);
}

pub(super) fn ask_sheet_file(s: &mut State, as_sheet: bool, tx: &mut Tx) {
    let directory = s.engine.as_ref().map(|engine| engine.design().dir.clone());
    let title = if as_sheet { "Draw Sheet from File" } else { "Import Sheet" };
    let options = rune::FileDialogOptions { title: title.into(), directory, ..Default::default() }.filter("KiCad schematic files", &["kicad_sch"]);
    tx.open_file(options, move |s: &mut State, result, _| match result {
        Ok(Some(path)) if as_sheet => sheet_source_chosen(s, path),
        Ok(Some(path)) => sheet_file_chosen(s, &path),
        Ok(None) => {}
        Err(error) => s.say(crate::shell::feedback::Kind::Refusal { near: None }, "No file dialog", error.to_string()),
    });
}

pub(super) fn sheet_source_chosen(s: &mut State, source: std::path::PathBuf) {
    start(s, Kind::Sheet);
    if let Some(d) = draw(s) {
        d.source = Some(source);
    }
}

pub(super) fn sheet_file_chosen(s: &mut State, file: &std::path::Path) {
    let Some(document) = sheet_of(s).0 else { return };
    let at = super::pointer_snapped(s).unwrap_or(V2::ZERO);
    stage_import(s, Call { command: "sheet.import".into(), args: json!({ "document": document, "file": file.to_string_lossy(), "at": nm(at) }) }, at);
}

pub(super) fn image_chosen(s: &mut State, file: &std::path::Path, at: V2) {
    let Some(document) = sheet_of(s).0 else { return };
    if let Some(d) = draw(s) {
        d.cursor = Some((at, false));
    }
    stage(s, Call { command: "image.add".into(), args: json!({ "document": document, "file": file.to_string_lossy(), "at": nm(at) }) });
}

pub fn stage_import(s: &mut State, call: Call, at: V2) {
    start(s, Kind::Import);
    if let Some(d) = draw(s) {
        d.cursor = Some((at, false));
        d.staged = Some(call);
    }
    ghost(s);
}

pub fn remember(s: &mut State, call: &Call) {
    let names: &[&str] = match call.command.as_str() {
        "text.add" => &["bold", "italic", "h_justify", "v_justify", "vertical"],
        "text_box.add" => &["bold", "italic", "box_h_justify", "box_v_justify", "box_vertical", "box_border", "box_border_width", "box_line_style", "box_filled"],
        _ => &["bold", "italic", "orientation", "auto_rotate"],
    };
    let last = &mut s.tools.last_text;
    let directive = call.args["kind"] == "netclass_flag";
    for &name in names {
        let argument = name.strip_prefix("box_").unwrap_or(name);
        match call.args.get(argument) {
            Some(value) if !(directive && matches!(name, "bold" | "italic")) => last.insert(name.to_owned(), value.clone()),
            None if !directive || !matches!(name, "bold" | "italic") => last.remove(name),
            _ => None,
        };
    }
    if call.command == "label.add" {
        let key = if directive { "shape_class" } else { "shape_global" };
        if matches!(call.args["kind"].as_str(), Some("global_label" | "hierarchical_label" | "netclass_flag")) {
            match call.args.get("shape") {
                Some(value) => last.insert(key.to_owned(), value.clone()),
                None => last.remove(key),
            };
        }
    }
}

fn recalled(s: &State, kind: Kind) -> serde_json::Map<String, serde_json::Value> {
    let skip: &[&str] = if kind == Kind::ClassLabel { &["bold", "italic", "shape_global"] } else { &["shape_class"] };
    let mut values = s.tools.last_text.clone();
    values.retain(|name, _| !skip.contains(&name.as_str()));
    if let Some(shape) = values.remove(if kind == Kind::ClassLabel { "shape_class" } else { "shape_global" }) {
        if matches!(kind, Kind::GlobalLabel | Kind::HierLabel | Kind::ClassLabel) {
            values.insert("shape".to_owned(), shape);
        }
    }
    if !matches!(kind, Kind::GlobalLabel | Kind::HierLabel) {
        values.remove("auto_rotate");
    }
    values.retain(|name, _| matches!(name.as_str(), "bold" | "italic" | "auto_rotate") || name.starts_with("box_") == (kind == Kind::TextBox));
    if kind == Kind::Text {
        values.remove("orientation");
    } else if kind != Kind::TextBox {
        for name in ["h_justify", "v_justify", "vertical"] {
            values.remove(name);
        }
    }
    values.into_iter().map(|(name, value)| (name.strip_prefix("box_").map_or(name.clone(), str::to_owned), value)).collect()
}

fn preset_recalled(form: &mut crate::shell::palette::form::Form, values: &serde_json::Map<String, serde_json::Value>) {
    for (name, value) in values {
        match value {
            serde_json::Value::Bool(on) => form.toggle(name, *on),
            serde_json::Value::String(text) => form.preset_choice(name, text),
            _ => {}
        }
    }
}

fn wire_name(s: &State, document: &str, at: V2) -> Option<String> {
    let reply = s.engine.as_ref()?.query("schematic.wire_label_name", &json!({ "document": document, "at": nm(at) })).ok()?;
    reply["name"].as_str().filter(|name| !name.is_empty()).map(str::to_owned)
}

fn staged_at(call: &Call, at: V2) -> Call {
    let mut call = call.clone();
    call.args["at"] = json!(nm(at));
    call
}

fn place(s: &mut State, kind: Kind, at: V2, tx: &mut Tx) {
    let Some(document) = sheet_of(s).0 else { return };
    if let Some(call) = draw(s).and_then(|d| d.staged.take()) {
        if kind == Kind::Import {
            s.tools.active = None;
            s.finish_sheet_import(staged_at(&call, at));
            return;
        }
        s.engine_call(staged_at(&call, at));
        super::super::sheet_sync::placed(s);
        return;
    }
    if matches!(kind, Kind::Symbol | Kind::Power) && draw(s).is_some_and(|d| d.placing.is_none() && d.staged.is_none()) {
        super::super::chooser::open(s, kind == Kind::Power);
        return;
    }
    if let Some(mut call) = place_call(s, at) {
        let placed = matches!(call.command.as_str(), "symbol.place" | "symbol.place_unit").then(Kiid::random);
        if let Some(id) = placed {
            call.args[if call.command == "symbol.place" { "id" } else { "new_id" }] = json!(id.to_string());
        }
        s.engine_call(call);
        after_placement(s, placed);
        return;
    }
    if kind == Kind::Text {
        let last = recalled(s, kind);
        s.open_symbol_form("text.add", tx);
        if let Some(form) = s.palette.form.as_mut() {
            preset_recalled(form, &last);
            form.preset_point("at", nm(at));
        }
        return;
    }
    if kind == Kind::SheetPin {
        sheet_pin(s, at);
        return;
    }
    if kind == Kind::Image {
        let directory = s.engine.as_ref().map(|engine| engine.design().dir.clone());
        let options = rune::FileDialogOptions { title: "Choose Image".into(), directory, ..Default::default() }.filter("PNG files", &["png"]);
        tx.open_file(options, move |s: &mut State, result, _| match result {
            Ok(Some(path)) => image_chosen(s, &path, at),
            Ok(None) => {}
            Err(error) => s.say(crate::shell::feedback::Kind::Refusal { near: None }, "No file dialog", error.to_string()),
        });
        return;
    }
    if kind == Kind::BusEntry {
        let direction = draw(s).map_or(ENTRIES[0], |d| ENTRIES[d.entry]);
        s.engine_call(Call { command: "bus_entry.add".into(), args: json!({ "document": document, "at": nm(at), "direction": direction }) });
        return;
    }
    if let Some(label) = kind.label() {
        let mut last = recalled(s, kind);
        if kind == Kind::HierLabel
            && let Some((_, name, shape)) = super::super::sheet_sync::template(s, false)
        {
            last.extend([("document".to_owned(), json!(document)), ("kind".to_owned(), json!(label)), ("text".to_owned(), json!(name)), ("shape".to_owned(), json!(shape)), ("at".to_owned(), json!(nm(at)))]);
            stage(s, Call { command: "label.add".into(), args: serde_json::Value::Object(last) });
            return;
        }
        if matches!(kind, Kind::Label | Kind::GlobalLabel)
            && let Some(name) = wire_name(s, &document, at)
        {
            last.extend([("document".to_owned(), json!(document)), ("kind".to_owned(), json!(label)), ("text".to_owned(), json!(name)), ("at".to_owned(), json!(nm(at)))]);
            stage(s, Call { command: "label.add".into(), args: serde_json::Value::Object(last) });
            return;
        }
        s.open_symbol_form("label.add", tx);
        if let Some(form) = s.palette.form.as_mut() {
            preset_recalled(form, &last);
            form.preset_choice("kind", label);
            form.preset_point("at", nm(at));
        }
        return;
    }
    let command = if kind == Kind::Junction { "junction.add" } else { "no_connect.add" };
    s.engine_call(Call { command: command.into(), args: json!({ "document": document, "at": nm(at) }) });
}

fn finish_corners(s: &mut State, tx: &mut Tx) {
    let Some(d) = draw(s) else { return };
    let (kind, corners) = (d.kind, std::mem::take(&mut d.corners));
    let Some(document) = sheet_of(s).0 else { return };
    if kind == Kind::Sheet {
        let [a, b] = [corners[0], corners[1]];
        let (lo, size) = (V2::new(a.x.min(b.x), a.y.min(b.y)), V2::new((a.x - b.x).abs(), (a.y - b.y).abs()));
        if size.x == 0 || size.y == 0 {
            return;
        }
        let color_text = |color: &kelvin_engine::settings::color4d::Color4d| crate::dialogs::sch::field_properties::color_text(kelvin_engine::sch::common::Color { r: color.r, g: color.g, b: color.b, a: color.a });
        let (border, background) = (color_text(&s.ui.eeschema.drawing_default_sheet_border_color), color_text(&s.ui.eeschema.drawing_default_sheet_background_color));
        let source = draw(s).and_then(|d| d.source.take());
        if let Some(source) = source {
            s.tools.active = None;
            s.engine_call(Call {
                command: "sheet.add_from_file".into(),
                args: json!({ "document": document, "source": source.to_string_lossy(), "at": nm(lo), "size": nm(size), "border_color": border, "background_color": background }),
            });
            return;
        }
        let block = draw(s).and_then(|d| d.block.take());
        if let Some(block) = block {
            s.tools.active = None;
            s.engine_call(Call {
                command: "design_block.place_as_sheet".into(),
                args: json!({ "block": block, "document": document, "at": nm(lo), "size": nm(size), "border_color": border, "background_color": background }),
            });
            return;
        }
        s.open_symbol_form("sheet.add", tx);
        let colors = [("border_color", s.ui.eeschema.drawing_default_sheet_border_color.clone()), ("background_color", s.ui.eeschema.drawing_default_sheet_background_color.clone())];
        let dir = s.engine.as_ref().map(|engine| engine.design().dir.clone()).unwrap_or_default();
        if let Some(form) = s.palette.form.as_mut() {
            form.preset_point("at", nm(lo));
            form.preset_point("size", nm(size));
            for (name, color) in colors {
                form.fill(name, &crate::dialogs::sch::field_properties::color_text(kelvin_engine::sch::common::Color { r: color.r, g: color.g, b: color.b, a: color.a }));
            }
            form.import = Some(Box::new(crate::shell::palette::form_import::ImportDraft::for_sheet_files(dir)));
        }
        return;
    }
    if kind == Kind::TextBox {
        let last = recalled(s, kind);
        s.open_symbol_form("text_box.add", tx);
        if let Some(form) = s.palette.form.as_mut() {
            preset_recalled(form, &last);
            form.preset_point("start", nm(corners[0]));
            form.preset_point("end", nm(corners[1]));
        }
        return;
    }
    if kind == Kind::Table {
        s.engine_call(Call { command: "table.add".into(), args: json!({ "document": document, "start": nm(corners[0]), "end": nm(corners[1]) }) });
        return;
    }
    commit_shape(s, kind, corners, &document);
}

fn commit_shape(s: &mut State, kind: Kind, corners: Vec<V2>, document: &str) {
    let name = match kind {
        Kind::Rectangle => "rectangle",
        Kind::Circle => "circle",
        Kind::Bezier => "bezier",
        _ => "arc",
    };
    let points: Vec<[i64; 2]> = corners.into_iter().map(nm).collect();
    s.engine_call(Call { command: "shape.add".into(), args: json!({ "document": document, "kind": name, "points": points }) });
}

fn sheet_pin(s: &mut State, at: V2) {
    if let Some((sheet, name, shape)) = super::super::sheet_sync::template(s, true) {
        let Some(hit) = sheet_edge(s, at).filter(|hit| hit.id == sheet) else {
            s.say(crate::shell::feedback::Kind::Refusal { near: None }, "No sheet here", "Click over the sheet.");
            return;
        };
        s.engine_call(Call { command: "sheet_pin.add".into(), args: json!({ "sheet": sheet.to_string(), "name": name, "side": hit.side, "shape": shape, "offset": hit.offset }) });
        super::super::sheet_sync::placed(s);
        return;
    }
    let Some(hit) = sheet_edge(s, at) else {
        s.say(crate::shell::feedback::Kind::Refusal { near: None }, "No sheet here", "Click over a sheet.");
        return;
    };
    super::super::sheet_pin::open(s, hit.id, hit.name, hit.side, hit.offset);
}

const ENTRIES: [&str; 4] = ["down_right", "up_right", "up_left", "down_left"];

fn place_call(s: &mut State, at: V2) -> Option<Call> {
    let document = sheet_of(s).0?;
    let annotate = s.ui.eeschema.annotation_automatic;
    let power_symbols = s.ui.eeschema.drawing_new_power_symbols;
    let autoplace = s.ui.eeschema.autoplace_fields_enable;
    let Some(Active::SheetDraw(tool)) = &s.tools.active else { return None };
    let placing = tool.placing.as_ref()?;
    if placing.linked {
        return Some(Call { command: "design_block.place_linked".into(), args: json!({ "group": placing.lib_id, "at": nm(at) }) });
    }
    if placing.block {
        return Some(Call { command: "design_block.place".into(), args: json!({ "block": placing.lib_id, "document": document, "at": nm(at) }) });
    }
    if let Some(id) = placing.unit_of {
        return Some(Call { command: "symbol.place_unit".into(), args: json!({ "id": id.to_string(), "at": nm(at), "unit": placing.unit }) });
    }
    let mut args = json!({ "document": document, "lib_id": placing.lib_id, "at": nm(at), "unit": placing.unit.unwrap_or(1), "body_style": placing.body_style.unwrap_or(1), "angle": placing.angle, "mirror": placing.mirror, "annotate": annotate, "autoplace": autoplace, "power_symbols": power_symbols });
    if let Some(footprint) = placement_footprint(s, &placing.lib_id) {
        args["footprint"] = json!(footprint);
    }
    Some(Call { command: "symbol.place".into(), args })
}

fn placement_footprint(s: &State, lib_id: &str) -> Option<String> {
    let engine = s.engine.as_ref()?;
    let file = &engine.project.as_ref()?.file;
    footprint_defaults::lookup(file, lib_id)?;
    let lib = engine.design().library_manager.symbol(lib_id).ok()?;
    let own = lib.field(FieldId::Footprint).map_or("", |field| field.text.text.as_str());
    footprint_defaults::placement_default(file, lib_id, own)
}

pub fn selected_symbol(s: &State) -> Option<(Kiid, String)> {
    use kelvin_engine::sch::screen::SchItem;
    let design = s.engine.as_ref()?.design();
    let doc = design.document(&sheet_of(s).0?).ok()?;
    let selected = s.shown_selection();
    let mut symbols = design.screen(doc).items.iter().filter_map(|item| match item {
        SchItem::Symbol(symbol) if selected.contains(&symbol.uuid) => Some((symbol.uuid, symbol.lib_id.format())),
        _ => None,
    });
    let first = symbols.next()?;
    (selected.len() == 1).then_some(first)
}

pub fn find_bus(s: &State) -> Option<(Kiid, V2)> {
    use kelvin_engine::sch::items::{Line, LineLayer};
    use kelvin_engine::sch::screen::SchItem;
    let design = s.engine.as_ref()?.design();
    let doc = design.document(&sheet_of(s).0?).ok()?;
    let buses: Vec<&Line> = design.screen(doc).items.iter().filter_map(|item| match item {
        SchItem::Line(line) if line.layer == LineLayer::Bus => Some(line),
        _ => None,
    }).collect();
    let selected = s.shown_selection();
    let pointer = s.ui.pointer.map(|point| world(s, point));
    let margin = (8.0 * super::per_point(s)).round() as i32;
    let chosen = match (selected.as_slice(), pointer) {
        ([only], _) if buses.iter().any(|line| line.uuid == *only) => buses.iter().find(|line| line.uuid == *only),
        (_, Some(at)) => buses.iter().find(|line| kelvin_engine::sch::wires::line_hit_test(line, at, margin)),
        _ => None,
    }?;
    Some((chosen.uuid, pointer.unwrap_or(chosen.start)))
}

pub fn start_block(s: &mut State, block: String, sheet: bool) {
    if sheet {
        start(s, Kind::Sheet);
        if let Some(d) = draw(s) {
            d.block = Some(block);
        }
        return;
    }
    if s.ui.view != View::Schematic || s.sheets.is_none() || s.engine.is_none() {
        return;
    }
    start_with(s, Kind::Symbol, Placing { block: true, ..Placing::plain(block) });
}

pub fn start_linked_block(s: &mut State, group: String) {
    if s.ui.view != View::Schematic || s.sheets.is_none() || s.engine.is_none() {
        return;
    }
    start_with(s, Kind::Symbol, Placing { block: true, linked: true, ..Placing::plain(group) });
}

pub fn start_next_unit(s: &mut State) {
    let Some((id, lib_id)) = selected_symbol(s) else { return };
    start_with(s, Kind::Symbol, Placing { unit_of: Some(id), ..Placing::plain(lib_id) });
}

pub fn start_unit_of(s: &mut State, id: Kiid, unit: i32) {
    let Some((_, lib_id)) = selected_symbol(s).filter(|(selected, _)| *selected == id) else { return };
    start_with(s, Kind::Symbol, Placing { unit_of: Some(id), unit: Some(unit), ..Placing::plain(lib_id) });
}

pub fn start_placing(s: &mut State, lib_id: String, power: bool) {
    start_placing_shape(s, lib_id, power, None, None);
}

pub fn start_placing_shape(s: &mut State, lib_id: String, power: bool, unit: Option<i32>, body_style: Option<i32>) {
    if s.ui.view != View::Schematic || s.sheets.is_none() || s.engine.is_none() {
        return;
    }
    start_with(s, if power { Kind::Power } else { Kind::Symbol }, Placing { unit, body_style, ..Placing::plain(lib_id) });
}

pub fn start_placing_chosen(s: &mut State, lib_id: String, power: bool, keep: bool, all_units: bool, unit: Option<i32>) {
    if s.ui.view != View::Schematic || s.sheets.is_none() || s.engine.is_none() {
        return;
    }
    start_with(s, if power { Kind::Power } else { Kind::Symbol }, Placing { keep, chain: all_units, unit, ..Placing::plain(lib_id) });
}

fn units_remain(s: &State, id: Kiid) -> bool {
    s.engine.as_ref().and_then(|engine| kelvin_engine::core::sch_symbol::unplaced_units_of_symbol(engine.design(), id)).is_some_and(|missing| !missing.is_empty())
}

fn after_placement(s: &mut State, placed: Option<Kiid>) {
    let Some(p) = draw(s).and_then(|d| d.placing.as_ref()) else { return };
    if p.block || (p.unit_of.is_some() && !p.chain) {
        cancel(s);
        return;
    }
    let (keep, chain) = (p.keep, p.chain);
    let next_unit = placed.filter(|&id| chain && units_remain(s, id));
    let Some(p) = draw(s).and_then(|d| d.placing.as_mut()) else { return };
    if next_unit.is_some() || keep {
        p.unit_of = next_unit;
        if chain {
            p.unit = None;
        }
        ghost(s);
        return;
    }
    if let Some(d) = draw(s) {
        d.placing = None;
    }
    s.rebuild_sheet();
}

fn start_with(s: &mut State, kind: Kind, placing: Placing) {
    super::take_over(s);
    let mut tool = Draw::new(kind);
    tool.placing = Some(placing);
    if let Some(point) = s.ui.pointer.or(s.ui.pointer_held) {
        let at = world(s, point);
        tool.cursor = Some((at, false));
    }
    s.tools.active = Some(Active::SheetDraw(tool));
    ghost(s);
}

pub fn put_cursor(s: &mut State, at: V2) {
    if let Some(d) = draw(s) {
        d.cursor = Some((at, false));
    }
    ghost(s);
}

fn ghost(s: &mut State) {
    let Some(cursor) = draw(s).and_then(|d| d.cursor).map(|(at, _)| at) else { return };
    if let Some(call) = draw(s).and_then(|d| d.staged.as_ref()).map(|call| staged_at(call, cursor)) {
        show_preview(s, call);
        return;
    }
    let Some(call) = place_call(s, cursor) else { return };
    show_preview(s, call);
}

pub(super) fn show_preview(s: &mut State, call: Call) {
    let colors = sheet_colors(s.ui.layer_colors, &s.theme.c, s.ui.user_theme.as_deref());
    let (Some(engine), Some(sheets)) = (s.engine.as_mut(), s.sheets.as_ref()) else { return };
    let built = engine.preview_batch_with(&[call], |design, diff| {
        let changed: HashSet<Kiid> = diff.added.iter().chain(&diff.modified).filter_map(|c| Kiid::parse(&c.id)).collect();
        design.schematic.as_ref().map(|schematic| (sheets.scene_of(schematic, colors, &s.ui.eeschema), changed))
    });
    let Ok((_, Some((mut built, changed)))) = built else { return };
    let marked: Vec<_> = built.items.iter().filter(|item| changed.contains(&item.uuid)).flat_map(|item| item.handles.iter().copied()).collect();
    for &handle in marked.iter().filter(|h| !built.backgrounds.contains(h)) {
        built.scene.set_emphasis(handle, Emphasis::Highlight);
    }
    let importing = draw(s).is_some_and(|d| d.kind == Kind::Import);
    if importing {
        let marked_set: HashSet<_> = marked.iter().copied().collect();
        for item in &built.items {
            for &handle in item.handles.iter().filter(|h| !marked_set.contains(h) && !built.backgrounds.contains(h)) {
                built.scene.set_emphasis(handle, Emphasis::Dim);
            }
        }
    }
    let bounds = importing.then(|| {
        marked.iter().filter_map(|&handle| built.scene.bounds(handle)).fold(None::<(V2, V2)>, |all, (lo, hi)| {
            Some(match all {
                None => (lo, hi),
                Some((old_lo, old_hi)) => (V2::new(old_lo.x.min(lo.x), old_lo.y.min(lo.y)), V2::new(old_hi.x.max(hi.x), old_hi.y.max(hi.y))),
            })
        })
    }).flatten();
    s.canvases[SHEET].scene = built.scene;
    if let Some(d) = draw(s) {
        d.staged_bounds = bounds;
    }
}

fn finish(s: &mut State) {
    let Some(d) = draw(s) else { return };
    let (kind, mut points, quit, source_segment) = (d.kind, d.points(), d.quit_on_draw, d.source_segment.take());
    let start = d.segments.first().map(|segment| segment.0);
    d.segments.clear();
    if let Some(unfold) = d.unfold.take() {
        if points.first() == start.as_ref() {
            points.remove(0);
        }
        s.tools.active = None;
        if !points.is_empty() {
            let points: Vec<[i64; 2]> = points.into_iter().map(nm).collect();
            s.engine_call(Call { command: "bus.unfold".into(), args: json!({ "bus": unfold.bus.to_string(), "member": unfold.member, "at": nm(unfold.at), "points": points }) });
        }
        return;
    }
    let (Some((_, command)), Some(document)) = (kind.chain(), sheet_of(s).0) else { return };
    if points.len() < 2 {
        return;
    }
    let points: Vec<[i64; 2]> = points.into_iter().map(nm).collect();
    let mut args = json!({ "document": document, "points": points });
    if let Some(source) = source_segment {
        args["source"] = json!(source.to_string());
    }
    s.engine_call(Call { command: command.into(), args });
    if quit {
        s.tools.active = None;
    }
}

fn finish_polygon(s: &mut State) {
    let Some(d) = draw(s) else { return };
    let corners = std::mem::take(&mut d.corners);
    let Some(document) = sheet_of(s).0 else { return };
    if corners.len() < 3 {
        return;
    }
    let points: Vec<[i64; 2]> = corners.into_iter().map(nm).collect();
    s.engine_call(Call { command: "rule_area.add".into(), args: json!({ "document": document, "points": points }) });
}

pub fn on_key(s: &mut State, key: &Key) -> bool {
    let Some(d) = draw(s) else { return false };
    if d.kind == Kind::RuleArea && matches!(key, Key::Enter | Key::End) && d.drawing() {
        finish_polygon(s);
        return true;
    }
    if !matches!(key, Key::Enter | Key::End) || !d.drawing() {
        return false;
    }
    finish(s);
    true
}

pub fn cancel(s: &mut State) {
    match draw(s) {
        Some(d) if d.drawing() => {
            let staged = d.staged.take().is_some();
            let import = d.kind == Kind::Import;
            d.segments.clear();
            d.corners.clear();
            if import {
                s.tools.active = None;
            }
            if staged {
                s.rebuild_sheet();
            }
        }
        _ => {
            let placing = draw(s).is_some_and(|d| d.placing.is_some());
            s.tools.active = None;
            super::super::sheet_sync::end_placement(s);
            if placing {
                s.rebuild_sheet();
            }
        }
    }
}

pub fn action(s: &mut State, a: Action) -> bool {
    sync_line_mode(s);
    let Some(d) = draw(s) else { return false };
    if d.kind == Kind::BusEntry {
        match a {
            Action::Rotate => d.entry = (d.entry + 1) % 4,
            Action::RotateCw => d.entry = (d.entry + 3) % 4,
            Action::MirrorH => d.entry = [3, 2, 1, 0][d.entry],
            Action::MirrorV => d.entry = [1, 0, 3, 2][d.entry],
            _ => return false,
        }
        return true;
    }
    if let Some(placing) = d.placing.as_mut() {
        match a {
            Action::Rotate => placing.angle = (placing.angle + 90) % 360,
            Action::RotateCw => placing.angle = (placing.angle + 270) % 360,
            Action::MirrorH => placing.mirror = if placing.mirror == "y" { "none" } else { "y" },
            Action::MirrorV => placing.mirror = if placing.mirror == "x" { "none" } else { "x" },
            _ => return false,
        }
        ghost(s);
        return true;
    }
    if d.kind == Kind::RuleArea && d.drawing() {
        match a {
            Action::SheetUndoSegment | Action::SheetDeleteLastPoint | Action::Delete | Action::Undo => {
                d.corners.pop();
                return true;
            }
            Action::SheetCloseOutline => {
                finish_polygon(s);
                return true;
            }
            _ => {}
        }
    }
    match a {
        Action::SheetUndoSegment | Action::Delete if d.drawing() => {
            if !d.undo_last_segment() {
                d.segments.clear();
            }
        }
        Action::Undo if d.segments.len() > 2 => {
            d.undo_last_segment();
        }
        Action::SheetPosture if d.drawing() => d.switch_posture(),
        _ => return false,
    }
    true
}

pub fn overlay(s: &State, draw: &Draw) -> Vec<El> {
    let Some((cursor, anchored)) = draw.cursor else { return Vec::new() };
    let c = &s.theme.c;
    let p = screen(s, cursor);
    let arm = 9.0;
    let cross = Shape::new().line([p[0] - arm, p[1]], [p[0] + arm, p[1]], 1.0, LineCap::Butt, c.accent).line([p[0], p[1] - arm], [p[0], p[1] + arm], 1.0, LineCap::Butt, c.accent);
    let mut out = vec![canvas(preview(s, draw, cursor)).key("draw-preview").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)), canvas(cross).key("draw-cursor").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))];
    out.extend(cues(s, draw, cursor));
    if draw.kind == Kind::TextBox
        && let [first] = draw.corners.as_slice()
    {
        let centre = screen(s, V2::new((first.x + cursor.x) / 2, (first.y + cursor.y) / 2));
        out.push(draw_marks::value_pill(s, "Text".to_owned(), [centre[0] - 14.0, centre[1] - 9.0]));
    }
    cues::placement(s, draw, p, &mut out);
    if anchored {
        out.push(grid::marker(s, Anchor { pos: cursor, types: PT_END }));
    }
    if let Some(first) = draw.first_point() {
        out.push(super::draw_marks::start_mark(s, screen(s, first)));
    }
    if let Some(unfold) = &draw.unfold {
        let at = if draw.segments.len() > 2 { draw.segments[0].1 } else { cursor };
        let q = screen(s, at);
        out.push(text(unfold.member.clone()).key("unfold-label").font(ty::LABEL).color(c.accent).pin(Some(q[0] + 2.0), Some(q[1] - 18.0), None, None));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: i32, y: i32) -> V2 {
        V2::new(x, y)
    }

    

#[test]
    fn wire_segment_cases() {
        let label = "the_first_corner_follows_the_longer_leg_then_keeps_its_posture";
        let mut d = Draw::new(Kind::Wire);
        d.click(v(0, 0));
        d.follow(v(100, 40));
        assert_eq!(d.segments, vec![(v(0, 0), v(100, 0)), (v(100, 0), v(100, 40))], "{label}");
        d.follow(v(60, 90));
        assert_eq!(d.segments, vec![(v(0, 0), v(60, 0)), (v(60, 0), v(60, 90))], "{label}");
        d.follow(v(30, 0));
        assert_eq!(d.points(), vec![v(0, 0), v(30, 0)], "{label}");
        let label = "a_wire_from_a_sheet_pin_leaves_horizontally_and_steps_off_the_edge";
        let mut d = Draw::new(Kind::Wire);
        d.pins = vec![(v(0, 0), false)];
        d.grid = 10;
        d.click(v(0, 0));
        d.follow(v(0, 50));
        assert_eq!(d.points(), vec![v(0, 0), v(10, 0), v(10, 50)], "{label}");
        let mut left = Draw::new(Kind::Wire);
        left.pins = vec![(v(0, 0), true)];
        left.grid = 10;
        left.click(v(0, 0));
        left.follow(v(0, 50));
        assert_eq!(left.points(), vec![v(0, 0), v(-10, 0), v(-10, 50)], "{label}");
        let label = "free_mode_draws_one_diagonal_segment_per_click";
        let mut d = Draw::new(Kind::Wire);
        d.mode = LINE_MODE_FREE;
        d.click(v(0, 0));
        d.follow(v(100, 40));
        assert_eq!(d.points(), vec![v(0, 0), v(100, 40)], "{label}");
        d.click(v(100, 40));
        d.follow(v(150, 90));
        assert_eq!(d.points(), vec![v(0, 0), v(100, 40), v(150, 90)], "{label}");
        assert!(d.undo_last_segment(), "{label}");
        assert_eq!(d.points(), vec![v(0, 0), v(100, 40)], "{label}");
        let label = "forty_five_mode_bends_at_forty_five_degrees_and_places_both_segments_at_a_click";
        let mut d = Draw::new(Kind::Wire);
        d.mode = LINE_MODE_45;
        d.click(v(0, 0));
        d.follow(v(100, 40));
        assert_eq!(d.points(), vec![v(0, 0), v(60, 0), v(100, 40)], "{label}");
        d.posture = true;
        d.follow(v(100, 40));
        assert_eq!(d.points(), vec![v(0, 0), v(40, 40), v(100, 40)], "{label}");
        d.click(v(100, 40));
        assert_eq!(d.segments.len(), 4, "{label}");
        d.follow(v(100, 90));
        assert_eq!(d.points().first(), Some(&v(0, 0)), "{label}");
        assert_eq!(d.points().last(), Some(&v(100, 90)), "{label}");
        let label = "a_click_keeps_the_corner_and_the_posture_key_turns_it";
        let mut d = Draw::new(Kind::Wire);
        d.click(v(0, 0));
        d.follow(v(100, 40));
        d.click(v(100, 40));
        d.follow(v(100, 90));
        assert_eq!(d.points(), vec![v(0, 0), v(100, 0), v(100, 90)], "{label}");
        let mut d = Draw::new(Kind::Wire);
        d.click(v(0, 0));
        d.follow(v(100, 40));
        d.switch_posture();
        assert_eq!(d.segments, vec![(v(0, 0), v(0, 40)), (v(0, 40), v(100, 40))], "{label}");
        let label = "undo_last_segment_drops_the_pending_segment_and_keeps_the_stretched_one_and_stops_at_two";
        let mut d = Draw::new(Kind::Wire);
        d.click(v(0, 0));
        d.follow(v(100, 40));
        d.click(v(100, 40));
        d.follow(v(100, 90));
        assert!(d.undo_last_segment(), "{label}");
        assert_eq!(d.points(), vec![v(0, 0), v(100, 0), v(100, 90)], "{label}");
        assert!(!d.undo_last_segment(), "{label}");
    }

}
