// Port of KiCad 10.0.8 pcbnew/tools/position_relative_tool.cpp POSITION_RELATIVE_TOOL::InteractiveOffset (the same ruler, with the fixed end at the first click) and of KiCad 10.0.8 pcbnew/tools/pcb_viewer_tools.cpp PCB_VIEWER_TOOLS::MeasureTool, with the ruler of
// common/preview_items/ruler_item.cpp (RULER_ITEM::ViewDraw, GetDimensionStrings, drawTicksAlongLine,
// drawBacksideTicks), DimensionLabel and DrawTextNextToCursor of common/preview_items/preview_utils.cpp, and
// TWO_POINT_GEOMETRY_MANAGER's 45-degree end.

mod dimension;
mod hold;

use kelvin_engine::geom::V2;
use kelvin_engine::geom::geometry_utils::get_vector_snapped45;
use kelvin_engine::libeval::units::{EdaDataType, EdaUnits, PCB_IU_SCALE};
use kelvin_engine::properties::units::{message_text_from_value, to_user_unit};
use rune::{Drag, El, LineCap, Mods, Phase, Shape, canvas, col, text};

use super::super::State;
use super::super::chrome::surface;
use super::grid::{self, Anchor, Snapper};
use super::{screen, world};
use crate::theme::text as ty;

pub(super) const ANGLE: &str = "angle";
const MAX_TICK_DENSITY: f64 = 10.0;
const MID_TICK_LENGTH_FACTOR: f64 = 1.5;
const MAJOR_TICK_LENGTH_FACTOR: f64 = 2.5;
const MINOR_TICK: f64 = 5.0;
const TEXT_OFFSET: f32 = 15.0;
const LINE_PITCH: f32 = 16.0;
const DRAG_SLOP: f32 = 4.0;

#[derive(Default)]
pub struct Measure {
    origin_set: bool,
    pressed: Option<V2>,
    origin: V2,
    end: V2,
    visible: bool,
    pair: Option<hold::Pair>,
    snapper: Snapper,
    offset: Option<Offset>,
    pub cursor: Option<(V2, Option<Anchor>)>,
}

#[derive(Default)]
struct Offset {
    fixed: V2,
    pending: Option<(V2, V2)>,
}

impl Measure {
    pub fn offsetting() -> Measure {
        Measure { offset: Some(Offset::default()), ..Measure::default() }
    }

    pub fn started(&self) -> bool {
        self.origin_set
    }

    pub fn is_offset(&self) -> bool {
        self.offset.is_some()
    }

    pub fn awaiting_second_point(&self) -> bool {
        self.origin_set
    }

    pub fn pending(&self) -> Option<(V2, V2)> {
        self.offset.as_ref().and_then(|offset| offset.pending)
    }

    pub fn finish_offset(&mut self) {
        if let Some(offset) = &mut self.offset {
            offset.pending = None;
        }
    }

    pub fn measuring(&self) -> bool {
        self.origin_set
    }

    pub(crate) fn flip_view(&mut self) {
        let flip = |p: V2| V2::new(p.x.saturating_neg(), p.y);
        self.origin = flip(self.origin);
        self.end = flip(self.end);
        self.pressed = self.pressed.map(flip);
        if let Some(offset) = &mut self.offset {
            offset.fixed = flip(offset.fixed);
        }
        self.snapper = Snapper::default();
        self.cursor = None;
    }

    pub fn cancel(&mut self) {
        self.pressed = None;
        self.pair = None;
        self.visible = false;
        self.origin_set = false;
    }

    fn start(&mut self, at: V2) {
        self.pair = None;
        self.origin = at;
        self.end = at;
        self.origin_set = true;
        self.visible = false;
        if let Some(offset) = &mut self.offset {
            offset.fixed = at;
        }
    }

    fn pose(&mut self) {
        if let Some(offset) = &mut self.offset {
            offset.pending = Some((self.origin - self.end, self.end - self.origin));
        }
    }
}

fn snap(s: &mut State, point: [f32; 2], mods: Mods) -> V2 {
    let at = world(s, point);
    let Some(super::Active::Measure(m)) = s.tools.active.as_mut() else { return at };
    let mut snapper = m.snapper.clone();
    let (pos, anchor) = grid::best_snap(s, at, mods, &mut snapper, &|_| true);
    if let Some(super::Active::Measure(m)) = s.tools.active.as_mut() {
        m.snapper = snapper;
        m.cursor = Some((pos, anchor));
    }
    pos
}

fn set_end(m: &mut Measure, at: V2, mods: Mods) {
    if !m.origin_set {
        return;
    }
    if let Some(offset) = &m.offset {
        m.end = offset.fixed;
        m.origin = if mods.shift { m.end + get_vector_snapped45(at - m.end, false) } else { at };
    } else {
        m.end = if mods.shift { m.origin + get_vector_snapped45(at - m.origin, false) } else { at };
    }
    m.visible = true;
}

pub fn primary(s: &mut State, d: &Drag, mods: Mods) {
    let at = snap(s, [d.x, d.y], mods);
    match d.phase {
        Phase::Down => {
            if let Some(super::Active::Measure(m)) = s.tools.active.as_mut() {
                m.pressed = (!m.origin_set).then_some(at);
            }
        }
        Phase::Move if d.dx.hypot(d.dy) <= DRAG_SLOP => {}
        Phase::Move => {
            let Some(super::Active::Measure(m)) = s.tools.active.as_mut() else { return };
            if let Some(origin) = m.pressed.take() {
                m.start(origin);
            }
            set_end(m, at, mods);
        }
        Phase::Up if d.cancelled() => {
            if let Some(super::Active::Measure(m)) = s.tools.active.as_mut() { m.cancel(); }
        }
        Phase::Up => finish_click(s, at, mods),
    }
}

pub fn click(s: &mut State, point: [f32; 2], mods: Mods) {
    let at = snap(s, point, mods);
    finish_click(s, at, mods);
}

fn finish_click(s: &mut State, at: V2, mods: Mods) {
    let Some(super::Active::Measure(m)) = s.tools.active.as_mut() else { return };
    m.pressed = None;
    if !m.origin_set {
        m.start(at);
        return;
    }
    set_end(m, at, mods);
    m.origin_set = false;
    m.pose();
    if m.pending().is_some() {
        crate::dialogs::open(s, &crate::dialogs::pcb::OFFSET_ITEM);
    } else {
        let (a, b) = (m.origin, m.end);
        let pair = hold::Pair::capture(s, a, b);
        if let Some(super::Active::Measure(m)) = s.tools.active.as_mut() { m.pair = pair; }
    }
}

pub fn moved(s: &mut State, point: [f32; 2], mods: Mods) -> bool {
    let at = snap(s, point, mods);
    if let Some(super::Active::Measure(m)) = s.tools.active.as_mut() {
        set_end(m, at, mods);
    }
    true
}

pub(super) fn units(s: &State) -> EdaUnits {
    s.doc.cursor.units.eda()
}

pub fn dimension_label(prefix: &str, value: f64, units: EdaUnits, include_units: bool) -> String {
    let number = if include_units && units == EdaUnits::Mils {
        format!("{} mil", message_text_from_value(&PCB_IU_SCALE, units, value, false, EdaDataType::Distance))
    } else {
        message_text_from_value(&PCB_IU_SCALE, units, value, include_units, EdaDataType::Distance)
    };
    let prefix = if prefix.is_empty() { String::new() } else { format!("{prefix}: ") };
    format!("{prefix}{number}")
}

pub fn short_range(low: f64, high: f64, units: EdaUnits) -> String {
    let (units, unit, places) = match units {
        EdaUnits::Mils => (EdaUnits::Mils, "mil", 0),
        EdaUnits::Inch => (EdaUnits::Inch, "in", 2),
        _ => (EdaUnits::Mm, "mm", 1),
    };
    let [low, high] = [low, high].map(|value| format!("{:.places$}", to_user_unit(&PCB_IU_SCALE, units, value)));
    if low == high { format!("{high} {unit}") } else { format!("{low} to {high} {unit}") }
}

pub fn dimension_strings(origin: V2, end: V2, units: EdaUnits) -> [String; 4] {
    let (dx, dy) = (f64::from(end.x) - f64::from(origin.x), f64::from(end.y) - f64::from(origin.y));
    let angle = if dy == 0.0 && dx >= 0.0 { 0.0 } else { -dy.atan2(dx).to_degrees() };
    [
        dimension_label("x", dx, units, true),
        dimension_label("y", dy, units, true),
        dimension_label("r", dx.hypot(dy), units, true),
        dimension_label(ANGLE, angle, EdaUnits::Degrees, true),
    ]
}

pub fn tick_format(pixels_per_iu: f64, units: EdaUnits) -> (f64, i32, i32) {
    const FORMATS: [(f64, i32, i32); 3] = [(2.0, 10, 5), (2.0, 5, 0), (2.5, 2, 0)];
    let mut space = if matches!(units, EdaUnits::Mils | EdaUnits::Inch) { 2.54 } else { 1.0 };
    let mut format = 0;
    while space * pixels_per_iu < MAX_TICK_DENSITY {
        format = (format + 1) % FORMATS.len();
        space *= FORMATS[format].0;
    }
    (space, FORMATS[format].1, FORMATS[format].2)
}

pub fn overlay(s: &State, m: &Measure) -> Vec<El> {
    let c = &s.theme.c;
    let mut out = Vec::new();
    if dimension::shown(s, m) {
        out.push(dimension::line(s, m));
        return out;
    }
    if !m.visible || m.cursor.is_none_or(|(_, anchor)| anchor.is_none()) {
        out.extend(grid::guides(s, &m.snapper));
    }
    if let Some((_, Some(anchor))) = m.cursor {
        out.push(grid::marker(s, anchor));
    }
    if !m.visible || m.origin == m.end {
        return out;
    }
    let (origin, end, units) = (m.origin, m.end, units(s));
    let color = c.accent;
    let (o, e) = (screen(s, origin), screen(s, end));
    let mut shape = Shape::new().line(o, e, 1.0, LineCap::Butt, color);
    let pixels_per_iu = super::canvas(s).points_per_nm;
    let (dx, dy) = (f64::from(end.x) - f64::from(origin.x), f64::from(end.y) - f64::from(origin.y));
    let length = dx.hypot(dy);
    let mut labels = Vec::new();
    if length > 0.0 {
        let [along_x, along_y] = super::canvas(s).turn().apply([dx / length, dy / length]).map(|part| part as f32);
        let [tick_dir_x, tick_dir_y] = [-along_y, along_x];
        let (space, major, mid) = tick_format(pixels_per_iu, units);
        let ticks = (length / space).ceil() as i64;
        let minor = MINOR_TICK as f32;
        let [width, height] = super::canvas(s).viewport();
        for i in 0..ticks {
            let distance = (space * i as f64 * pixels_per_iu) as f32;
            let p = [o[0] + along_x * distance, o[1] + along_y * distance];
            if p[0] < -40.0 || p[1] < -40.0 || p[0] > width as f32 + 40.0 || p[1] > height as f32 + 40.0 {
                continue;
            }
            let (factor, label) = if i % i64::from(major) == 0 {
                (MAJOR_TICK_LENGTH_FACTOR as f32, true)
            } else if mid != 0 && i % i64::from(mid) == 0 {
                (MID_TICK_LENGTH_FACTOR as f32, true)
            } else {
                (1.0, false)
            };
            shape = shape.line(p, [p[0] + tick_dir_x * minor * factor, p[1] + tick_dir_y * minor * factor], 1.0, LineCap::Butt, color);
            if label {
                let raw = dimension_label("", space * i as f64, units, false);
                let label = if raw.contains('.') { raw.trim_end_matches('0').trim_end_matches('.') } else { &raw };
                let half = label.chars().count() as f32 * 3.4;
                let offset = minor * MAJOR_TICK_LENGTH_FACTOR as f32 + 4.0 + tick_dir_x.abs() * half + tick_dir_y.abs() * 7.0;
                labels.push((label.to_owned(), [p[0] + tick_dir_x * offset - half, p[1] + tick_dir_y * offset - 7.0]));
            }
        }
        let back = (MINOR_TICK * MAJOR_TICK_LENGTH_FACTOR) as f32;
        for k in 0..=2 {
            let distance = (length * pixels_per_iu) as f32 * k as f32 / 2.0;
            let p = [o[0] + along_x * distance, o[1] + along_y * distance];
            shape = shape.line(p, [p[0] - tick_dir_x * back, p[1] - tick_dir_y * back], 1.0, LineCap::Butt, color);
        }
        let lead = minor * MID_TICK_LENGTH_FACTOR as f32;
        shape = shape.line(o, [o[0] - along_x * lead, o[1] - along_y * lead], 1.0, LineCap::Butt, color);
    }
    out.push(canvas(shape).key("ruler").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
    if m.pair.as_ref().is_some_and(|pair| pair.current(s)) { return out; }
    for (k, (label, at)) in labels.into_iter().enumerate() {
        out.push(text(label).key(format!("tick{k}")).font(ty::MICRO).color(color).pin(Some(at[0]), Some(at[1]), None, None));
    }
    let real = |at: V2| super::editor(s).mirror(s, at);
    out.push(readout(s, dimension_strings(real(origin), real(end), units).to_vec(), origin, end, e));
    out
}

pub(super) fn layer(s: &State) -> Option<El> {
    let Some(super::Active::Measure(m)) = &s.tools.active else { return None };
    if dimension::shown(s, m) { dimension::label(s, m) } else { hold::view(s, m) }
}

pub(super) fn readout(s: &State, strings: Vec<String>, origin: V2, end: V2, [at_x, at_y]: [f32; 2]) -> El {
    let c = &s.theme.c;
    let width = strings.iter().map(|line| line.chars().count() as f32 * 7.2 + 18.0).fold(132.0, f32::max);
    let height = LINE_PITCH * strings.len() as f32 + 8.0;
    let [x0, y0] = screen(s, origin);
    let [x1, y1] = screen(s, end);
    let pref = if super::tuning_tool(s) { [1, 1] } else { [if x1 >= x0 { -1 } else { 1 }, if y1 < y0 { 1 } else { -1 }] };
    let viewport = super::canvas(s).viewport();
    let floor = viewport[1] as f32 - crate::shell::frame::ABOVE_PALETTE;
    let place = |[qx, qy]: [i32; 2]| {
        let x = if qx < 0 { at_x + TEXT_OFFSET } else { at_x - TEXT_OFFSET - width };
        let y = if qy > 0 { at_y - LINE_PITCH - height } else { at_y + LINE_PITCH };
        [x, y]
    };
    let fits = |[px, py]: [f32; 2]| px >= 0.0 && py >= 0.0 && px + width <= viewport[0] as f32 && py + height <= floor;
    let candidates = [pref, [-pref[0], pref[1]], [pref[0], -pref[1]], [-pref[0], -pref[1]]];
    let mut p = candidates.into_iter().map(place).find(|&p| fits(p)).unwrap_or_else(|| place(pref));
    p[0] = p[0].clamp(0.0, (viewport[0] as f32 - width).max(0.0));
    p[1] = p[1].clamp(0.0, (floor - height).max(0.0));
    surface(c)
        .key("measure-readout")
        .pin(Some(p[0]), Some(p[1]), None, None)
        .w(width)
        .px(8.0)
        .py(4.0)
        .child(col().children(strings.into_iter().map(|line| text(line).font(ty::MONO).color(c.ink))))
}
pub(crate) fn scene(s: &mut State) {
    s.set_view(crate::shell::View::Board);
    let Some((_, board)) = s.engine.as_ref().and_then(|e| e.design().board.as_ref()) else { return };
    let mut items = board.footprints.iter().filter(|fp| !fp.reference().is_empty());
    let (Some(a), Some(b)) = (items.next(), items.next()) else { return };
    let (a, b, ids) = (a.pos, b.pos, [a.uuid, b.uuid]);
    s.set_selection(ids.into_iter().collect());
    s.zoom_to_selection(false);
    s.set_selection(Default::default());
    super::start_measure(s);
    for at in [a, b] { finish_click(s, at, Mods::default()); }
}
