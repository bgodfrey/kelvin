// Port of KiCad 10.0.8 eeschema/tools/symbol_editor_drawing_tools.cpp (DrawShape: a rectangle and a circle take two
// points, an arc three, lines as many as the user clicks, a double click or Enter ends them; PlacePin and PlaceText
// place one item at the snapped cursor), with the preview items that those tools show. The tool stays after each item,
// as KiCad's does; Escape drops the points, and a second Escape leaves it.

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::action::grid_helper::GridHelperGrids;
use rune::{Drag, El, Key, LineCap, Phase, Shape, Tx, canvas};
use serde_json::json;

use super::super::keymap::Action;
use super::super::{State, View};
use super::grid::{self, Anchor, Snapper};
use super::{Active, screen, world};

const DRAG_SLOP: f32 = 4.0;
const PIN_LENGTH: i32 = 25_400;
const ARC_STEPS: usize = 48;
const LINE_WIDTH: f64 = 2_540.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pin,
    Rectangle,
    Circle,
    Arc,
    Bezier,
    Polyline,
    Polygon,
    Text,
    TextBox,
    Anchor,
}

impl Kind {
    pub fn action(self) -> Action {
        match self {
            Kind::Pin => Action::PlacePin,
            Kind::Rectangle => Action::SymbolRectangle,
            Kind::Circle => Action::SymbolCircle,
            Kind::Arc => Action::SymbolArc,
            Kind::Bezier => Action::DrawBezier,
            Kind::Polyline => Action::SymbolLines,
            Kind::Polygon => Action::SymbolPolygon,
            Kind::Text => Action::PlaceText,
            Kind::TextBox => Action::SymbolTextBox,
            Kind::Anchor => Action::SymbolAnchor,
        }
    }

    fn points(self) -> Option<usize> {
        match self {
            Kind::Pin | Kind::Text | Kind::Anchor => Some(1),
            Kind::Rectangle | Kind::Circle | Kind::TextBox => Some(2),
            Kind::Arc => Some(3),
            Kind::Bezier => Some(4),
            Kind::Polyline | Kind::Polygon => None,
        }
    }

    fn open_ended(self) -> bool {
        matches!(self, Kind::Polyline | Kind::Polygon)
    }
}

pub struct Draw {
    kind: Kind,
    points: Vec<V2>,
    cursor: Option<(V2, Option<Anchor>)>,
    snapper: Snapper,
}

impl Draw {
    pub fn new(kind: Kind) -> Draw {
        Draw { kind, points: Vec::new(), cursor: None, snapper: Snapper::default() }
    }

    pub fn rigged(kind: Kind, points: Vec<V2>, cursor: V2) -> Draw {
        Draw { kind, points, cursor: Some((cursor, None)), snapper: Snapper::default() }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn drawing(&self) -> bool {
        !self.points.is_empty()
    }

    pub fn finishable(&self) -> bool {
        self.kind.open_ended()
    }

    pub fn hint(&self) -> &'static str {
        match (self.kind, self.points.len()) {
            (Kind::Pin, _) => "click to place a pin; it faces the body",
            (Kind::Text, _) => "click where the text goes",
            (Kind::Anchor, _) => "click where the symbol anchor goes",
            (Kind::TextBox, 0) => "click the first corner of the text box",
            (Kind::TextBox, _) => "click the opposite corner",
            (Kind::Rectangle, 0) => "click the first corner",
            (Kind::Rectangle, _) => "click the opposite corner",
            (Kind::Circle, 0) => "click the center",
            (Kind::Circle, _) => "click a point on the circle",
            (Kind::Arc, 0) => "click the start",
            (Kind::Arc, 1) => "click a point on the arc",
            (Kind::Arc, _) => "click the end",
            (Kind::Bezier, 0) => "click the start",
            (Kind::Bezier, 1) => "click the first control point",
            (Kind::Bezier, 2) => "click the second control point",
            (Kind::Bezier, _) => "click the end",
            (Kind::Polyline | Kind::Polygon, 0) => "click the first point",
            (Kind::Polyline | Kind::Polygon, _) => "click the next point; double-click or press Enter to end",
        }
    }
}

pub fn start(s: &mut State, kind: Kind) {
    if s.ui.view != View::Symbol || s.symbol_editor.open.is_none() {
        return;
    }
    if let Some(reason) = s.symbol_drawing_locked() {
        s.say(crate::shell::feedback::Kind::Refusal { near: None }, "The drawing is not editable", reason);
        return;
    }
    super::end_active(s);
    s.tools.select.cancel();
    s.tools.active = Some(Active::SymbolDraw(Draw::new(kind)));
}

fn snap(s: &mut State, point: [f32; 2], mods: rune::Mods) -> V2 {
    let at = world(s, point);
    let Some(Active::SymbolDraw(d)) = s.tools.active.as_mut() else { return at };
    let mut snapper = d.snapper.clone();
    let grid_kind = match d.kind {
        Kind::Pin => GridHelperGrids::Connectable,
        Kind::Text => GridHelperGrids::Text,
        _ => GridHelperGrids::Graphics,
    };
    let (pos, anchor) = grid::best_snap_on(s, at, mods, &mut snapper, &|_| true, grid_kind);
    if let Some(Active::SymbolDraw(d)) = s.tools.active.as_mut() {
        d.snapper = snapper;
        d.cursor = Some((pos, anchor));
    }
    pos
}

pub fn moved(s: &mut State, point: [f32; 2], mods: rune::Mods) -> bool {
    snap(s, point, mods);
    true
}

pub fn primary(s: &mut State, d: &Drag, tx: &mut Tx) {
    let at = snap(s, [d.x, d.y], tx.mods());
    let Some(Active::SymbolDraw(draw)) = s.tools.active.as_mut() else { return };
    let dragged = d.dx.hypot(d.dy) > DRAG_SLOP;
    let two_point = draw.kind.points() == Some(2);
    let open_ended = draw.kind.open_ended();
    match d.phase {
        Phase::Down => {
            if draw.points.last() != Some(&at) {
                draw.points.push(at);
            }
        }
        Phase::Move => {}
        Phase::Up if d.cancelled() => {
            if draw.drawing() {
                cancel(s);
            }
            return;
        }
        Phase::Up if two_point && dragged && draw.points.len() == 1 => draw.points.push(at),
        Phase::Up if open_ended && d.clicks >= 2 => {
            finish(s, tx);
            return;
        }
        Phase::Up => return,
    }
    if draw.kind.points() == Some(draw.points.len()) {
        finish(s, tx);
    }
}

pub fn on_key(s: &mut State, key: &Key, tx: &mut Tx) -> bool {
    let Some(Active::SymbolDraw(draw)) = &s.tools.active else { return false };
    if !matches!(key, Key::Enter | Key::End) || !draw.kind.open_ended() {
        return false;
    }
    finish(s, tx);
    true
}

pub fn cancel(s: &mut State) {
    match s.tools.active.as_mut() {
        Some(Active::SymbolDraw(draw)) if draw.drawing() => draw.points.clear(),
        _ => s.tools.active = None,
    }
}

fn library(p: V2) -> [i64; 2] {
    [i64::from(p.x) * 100, i64::from(p.y) * 100]
}

fn facing(s: &State, at: V2) -> &'static str {
    let Some((lo, hi)) = s.symbol_editor.extent else { return "right" };
    let (dx, dy) = (at.x - (lo.x + hi.x) / 2, at.y - (lo.y + hi.y) / 2);
    match (dx.abs() >= dy.abs(), dx < 0, dy < 0) {
        (true, true, _) => "right",
        (true, false, _) => "left",
        (false, _, true) => "down",
        (false, _, false) => "up",
    }
}

pub(super) fn finish(s: &mut State, tx: &mut Tx) {
    let Some(Active::SymbolDraw(draw)) = s.tools.active.as_mut() else { return };
    let (kind, points) = (draw.kind, std::mem::take(&mut draw.points));
    match (kind, points.as_slice()) {
        (Kind::Text, [at, ..]) => {
            s.open_symbol_form("lib_text.add", tx);
            let size = i64::from(s.ui.symbol_editor.defaults_text_size) * 25_400;
            if let Some(form) = s.palette.form.as_mut() {
                form.preset_point("at", library(*at));
                form.fill_length("size", size);
            }
        }
        (Kind::TextBox, [start, end]) => {
            s.open_symbol_form("lib_text_box.add", tx);
            let size = i64::from(s.ui.symbol_editor.defaults_text_size) * 25_400;
            if let Some(form) = s.palette.form.as_mut() {
                form.preset_point("start", library(*start));
                form.preset_point("end", library(*end));
                form.fill_length("size", size);
            }
        }
        (Kind::Text | Kind::TextBox, _) => {}
        _ => commit(s, kind, points),
    }
}

pub(super) fn commit(s: &mut State, kind: Kind, mut points: Vec<V2>) {
    if kind.open_ended() {
        points.dedup();
    }
    if points.len() < 2 && !matches!(kind, Kind::Pin | Kind::Text | Kind::Anchor) {
        return;
    }
    let id = Kiid::random();
    let nm: Vec<[i64; 2]> = points.iter().map(|&p| library(p)).collect();
    let done = match kind {
        Kind::Pin => {
            let (unit, body_style) = (s.symbol_editor.unit, s.symbol_editor.body_style);
            let number = s.symbol_editor.next_pin.clone();
            let orientation = facing(s, points[0]);
            let defaults = &s.ui.symbol_editor;
            let mils = |value: i32| i64::from(value) * 25_400;
            let (length, name_size, number_size) = (mils(defaults.defaults_pin_length), mils(defaults.defaults_pin_name_size), mils(defaults.defaults_pin_num_size));
            s.symbol_call("lib_pin.add", json!({ "id": id.to_string(), "at": nm[0], "number": number, "orientation": orientation, "unit": unit, "body_style": body_style, "length": length, "name_size": name_size, "number_size": number_size }))
        }
        Kind::Text | Kind::TextBox => false,
        Kind::Anchor => {
            s.symbol_call("lib_symbol.move_anchor", json!({ "at": nm[0] }));
            false
        }
        shape => {
            let name = match shape {
                Kind::Rectangle => "rectangle",
                Kind::Circle => "circle",
                Kind::Arc => "arc",
                Kind::Bezier => "bezier",
                _ => "polyline",
            };
            let stroke_width = i64::from(s.ui.symbol_editor.defaults_line_width) * 25_400;
            s.symbol_call("lib_shape.add", json!({ "id": id.to_string(), "kind": name, "points": nm, "stroke_width": stroke_width }))
        }
    };
    if done {
        if kind == Kind::Pin {
            s.symbol_editor.last_pin = Some(id);
        }
        s.select_symbol_part(id);
    }
}

pub(super) fn arc(a: V2, m: V2, b: V2) -> Vec<[f64; 2]> {
    let (ax, ay, mx, my, bx, by) = (f64::from(a.x), f64::from(a.y), f64::from(m.x), f64::from(m.y), f64::from(b.x), f64::from(b.y));
    let d = 2.0 * (ax * (my - by) + mx * (by - ay) + bx * (ay - my));
    if d.abs() < 1e-6 {
        return vec![[ax, ay], [mx, my], [bx, by]];
    }
    let (a2, m2, b2) = (ax * ax + ay * ay, mx * mx + my * my, bx * bx + by * by);
    let cx = (a2 * (my - by) + m2 * (by - ay) + b2 * (ay - my)) / d;
    let cy = (a2 * (bx - mx) + m2 * (ax - bx) + b2 * (mx - ax)) / d;
    let radius = (ax - cx).hypot(ay - cy);
    let angle = |x: f64, y: f64| (y - cy).atan2(x - cx);
    let norm = |t: f64| t.rem_euclid(std::f64::consts::TAU);
    let start = angle(ax, ay);
    let to_end = norm(angle(bx, by) - start);
    let sweep = if norm(angle(mx, my) - start) <= to_end { to_end } else { to_end - std::f64::consts::TAU };
    (0..=ARC_STEPS).map(|k| {
        let t = start + sweep * k as f64 / ARC_STEPS as f64;
        [cx + radius * t.cos(), cy + radius * t.sin()]
    }).collect()
}

fn preview(s: &State, draw: &Draw, cursor: V2) -> Shape {
    let c = &s.theme.c;
    let width = (LINE_WIDTH * super::canvas(s).points_per_nm).max(2.0) as f32;
    let color = c.accent.alpha(0.8);
    let line = |shape: Shape, a: V2, b: V2| shape.line(screen(s, a), screen(s, b), width, LineCap::Round, color);
    let world = |p: [f64; 2]| screen(s, V2::new(p[0].round() as i32, p[1].round() as i32));
    let mut shape = Shape::new();
    let mut points = draw.points.clone();
    points.push(cursor);
    match (draw.kind, draw.points.as_slice()) {
        (Kind::Rectangle | Kind::TextBox, [first]) => {
            let corners = [*first, V2::new(cursor.x, first.y), cursor, V2::new(first.x, cursor.y)];
            shape = shape.stroke_with(corners.iter().map(|&p| screen(s, p)).collect::<Vec<_>>(), true, width, LineCap::Round, color);
        }
        (Kind::Circle, [centre]) => {
            let radius = f64::from(centre.x - cursor.x).hypot(f64::from(centre.y - cursor.y));
            let ring: Vec<[f32; 2]> = (0..=ARC_STEPS).map(|k| {
                let t = std::f64::consts::TAU * k as f64 / ARC_STEPS as f64;
                world([f64::from(centre.x) + radius * t.cos(), f64::from(centre.y) + radius * t.sin()])
            }).collect();
            shape = shape.stroke_with(ring, false, width, LineCap::Round, color);
        }
        (Kind::Arc, [start, mid]) => {
            shape = shape.stroke_with(arc(*start, *mid, cursor).into_iter().map(world).collect::<Vec<_>>(), false, width, LineCap::Round, color);
        }
        (Kind::Arc | Kind::Bezier | Kind::Polyline | Kind::Polygon, [_, ..]) => {
            for pair in points.windows(2) {
                shape = line(shape, pair[0], pair[1]);
            }
        }
        (Kind::Pin, _) => {
            let reach = match facing(s, cursor) {
                "right" => V2::new(PIN_LENGTH, 0),
                "left" => V2::new(-PIN_LENGTH, 0),
                "down" => V2::new(0, PIN_LENGTH),
                _ => V2::new(0, -PIN_LENGTH),
            };
            shape = line(shape, cursor, cursor + reach);
        }
        _ => {}
    }
    shape
}

pub fn scene_text_follows(s: &mut State) {
    s.show_symbol_editor();
    s.open_library_symbol("Device:R".into(), true);
    start(s, Kind::Text);
    s.tools.active = Some(Active::SymbolDraw(Draw::rigged(Kind::Text, vec![V2::new(5_080, 5_080)], V2::new(5_080, 5_080))));
    finish(s, &mut Tx::default());
    if let Some(form) = s.palette.form.as_mut() {
        form.fill("text", "Rsense");
    }
    super::super::palette::form::apply(s);
    super::edit::moved(s, screen(s, V2::new(7_620, -2_540)), rune::Mods::default());
}

pub fn overlay(s: &State, draw: &Draw) -> Vec<El> {
    let Some((cursor, anchor)) = draw.cursor else { return Vec::new() };
    let c = &s.theme.c;
    let p = screen(s, cursor);
    let arm = 9.0;
    let cross = Shape::new().line([p[0] - arm, p[1]], [p[0] + arm, p[1]], 1.0, LineCap::Butt, c.accent).line([p[0], p[1] - arm], [p[0], p[1] + arm], 1.0, LineCap::Butt, c.accent);
    let mut out = vec![canvas(preview(s, draw, cursor)).key("draw-preview").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)), canvas(cross).key("draw-cursor").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))];
    out.extend(anchor.map(|a| grid::marker(s, a)));
    out
}
