// Port of KiCad 10.0.8 common/tool/picker_tool.cpp (PICKER_TOOL::Main: one click returns a point, snapped to the grid, or the item under the pointer) as the Select Point and Select Item buttons of pcbnew/dialogs/dialog_create_array.cpp and pcbnew/dialogs/dialog_position_relative.cpp: the dialog waits while the tool runs and takes the point or the position of the item; and of pcbnew/tools/multichannel_tool.cpp (RepeatLayout: the picker of the reference rule area when the selection has not exactly one).

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use rune::{Drag, El, LineCap, Mods, Phase, Shape, canvas};
use serde_json::json;

use super::grid::{self, Anchor, Snapper};
use super::select::{self, ACCURACY_PIXELS, Modifiers};
use super::{Active, editor, per_point, world};
use crate::shell::State;
use crate::shell::palette::form::{self, Form};

pub struct Pick {
    form: Option<Box<Form>>,
    item: bool,
    x: &'static str,
    y: &'static str,
    then: Option<(&'static str, &'static str)>,
    mark: Option<Anchor>,
    member: bool,
    area: bool,
    stretch: Option<Vec<V2>>,
}

pub fn start(s: &mut State, item: bool, x: &'static str, y: &'static str, then: Option<(&'static str, &'static str)>) {
    begin(s, item, x, y, then, false);
}

pub fn start_member(s: &mut State) {
    begin(s, true, "", "", None, true);
}

pub fn start_stretch(s: &mut State) {
    super::cancel(s);
    s.ui.palette_open = false;
    s.tools.select.cancel();
    s.tools.active = Some(Active::Pick(Box::new(Pick {
        form: None, item: false, x: "", y: "", then: None, mark: None, member: false, area: false, stretch: Some(Vec::new()),
    })));
}

pub fn start_area(s: &mut State) {
    if !super::editing(s) || s.tools.active.is_some() {
        return;
    }
    s.tools.select.cancel();
    s.tools.active = Some(Active::Pick(Box::new(Pick { form: None, item: true, x: "", y: "", then: None, mark: None, member: false, area: true, stretch: None })));
}

fn begin(s: &mut State, item: bool, x: &'static str, y: &'static str, then: Option<(&'static str, &'static str)>, member: bool) {
    if !super::editing(s) || s.tools.active.is_some() {
        return;
    }
    let Some(form) = s.palette.form.take() else { return };
    s.tools.select.cancel();
    s.ui.palette_open = false;
    s.tools.active = Some(Active::Pick(Box::new(Pick { form: Some(Box::new(form)), item, x, y, then, mark: None, member, area: false, stretch: None })));
}

pub fn primary(s: &mut State, d: &Drag, mods: Mods) {
    if matches!(d.phase, Phase::Up) && !d.cancelled() && d.dx.hypot(d.dy) <= select::DRAG_SLOP {
        click(s, [d.x, d.y], mods);
    }
}

pub fn click(s: &mut State, point: [f32; 2], mods: Mods) {
    let Some(Active::Pick(pick)) = &s.tools.active else { return };
    let at = world(s, point);
    if pick.stretch.is_some() {
        let at = snapped(s, at, mods);
        let Some(Active::Pick(pick)) = &mut s.tools.active else { return };
        let Some(points) = &mut pick.stretch else { return };
        if let [a, b, side] = points.as_slice() {
            let mm = |p: V2| [p.x as f64 / 1e6, p.y as f64 / 1e6];
            let by = [(at.x as f64 - side.x as f64) / 1e6, (at.y as f64 - side.y as f64) / 1e6];
            let args = json!({"start_mm": mm(*a), "end_mm": mm(*b), "side_mm": mm(*side), "by_mm": by});
            s.tools.active = None;
            s.run_command("board.stretch", args);
        } else if points.last() != Some(&at) {
            points.push(at);
        }
        return;
    }
    if pick.area {
        if let Some(id) = item_at(s, at).filter(|id| crate::dialogs::pcb::is_reference_area(s, *id)) {
            finish_area(s, Some(id));
        }
        return;
    }
    if pick.member {
        if let Some(id) = item_at(s, at) {
            finish_member(s, Some(id));
        }
        return;
    }
    let found = if pick.item { item_position(s, at) } else { Some(editor(s).mirror(s, snapped(s, at, mods))) };
    if found.is_some() {
        finish(s, found);
    }
}

pub fn cancel(s: &mut State) {
    if matches!(&s.tools.active, Some(Active::Pick(pick)) if pick.area) {
        return finish_area(s, None);
    }
    if matches!(&s.tools.active, Some(Active::Pick(pick)) if pick.member) {
        return finish_member(s, None);
    }
    finish(s, None);
}

pub fn hint(pick: &Pick) -> &'static str {
    if let Some(points) = &pick.stretch {
        return match points.len() {
            0 => "Stretch · Click line start",
            1 => "Stretch · Click line end",
            2 => "Stretch · Pick moving side",
            _ => "Stretch",
        };
    }
    if pick.area {
        "Select a reference Rule Area to copy from\u{2026} · click a rule area · Esc cancels"
    } else if pick.member {
        "Select Item · click an item to add it to the group · Esc returns to the dialog"
    } else if pick.item { "Select Item · click an item to use its position · Esc returns to the dialog" } else { "Select Point · click a point · Esc returns to the dialog" }
}

pub fn pointer_snapped(s: &State) -> Option<V2> {
    let point = s.ui.pointer?;
    let at = world(s, point);
    if s.ui.view == crate::shell::View::Gerber {
        return Some(gerber_snapped(s, at));
    }
    Some(snapped(s, at, Mods::default()))
}

pub fn moved(s: &mut State, point: [f32; 2], mods: Mods) -> bool {
    hover(s, world(s, point), mods)
}

pub fn hover(s: &mut State, at: V2, mods: Mods) -> bool {
    let (pos, anchor) = grid::best_snap(s, at, mods, &mut Snapper::default(), &|_| true);
    let Some(Active::Pick(pick)) = &mut s.tools.active else { return false };
    let mark = Anchor { pos, types: anchor.map_or(0, |anchor| anchor.types) };
    let changed = pick.mark != Some(mark);
    pick.mark = Some(mark);
    changed
}

pub fn overlay(s: &State, pick: &Pick) -> Vec<El> {
    let mut layers = mark_overlay(s, pick.mark);
    let Some(points) = &pick.stretch else { return layers };
    let Some(&start) = points.first() else { return layers };
    let cursor = pick.mark.map_or(start, |m| m.pos);
    let end = points.get(1).copied().unwrap_or(cursor);
    let c = &s.theme.c;
    let line = |mut shape: Shape, a, b| {
        for (width, color) in [(4.0, c.ground.alpha(0.85)), (2.0, c.accent)] {
            shape = shape.line(super::screen(s, a), super::screen(s, b), width, LineCap::Butt, color);
        }
        shape
    };
    let mut shape = line(Shape::new(), start, end);
    if let Some(&side) = points.get(2) {
        shape = line(shape, side, cursor);
        if cursor.x.checked_sub(side.x).is_some() && cursor.y.checked_sub(side.y).is_some() {
            let labels = super::measure::dimension_strings(side, cursor, super::measure::units(s));
            layers.push(super::measure::readout(s, vec!["Click destination".to_owned(), labels[0].clone(), labels[1].clone()], side, cursor, super::screen(s, cursor)));
        }
    }
    layers.insert(0, canvas(shape).key("stretch-line").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
    layers
}

pub(super) fn mark_overlay(s: &State, mark: Option<Anchor>) -> Vec<El> {
    let Some(mark) = mark else { return Vec::new() };
    let [at_x, at_y] = super::screen(s, mark.pos);
    let (halo, ink) = (s.theme.c.ground.alpha(0.8), s.theme.c.ink);
    let ring: Vec<[f32; 2]> = (0..=40).map(|k| {
        let a = k as f32 / 40.0 * std::f32::consts::TAU;
        [at_x + RING * a.cos(), at_y + RING * a.sin()]
    }).collect();
    let arms = [([GAP, 0.0], [ARM, 0.0]), ([-GAP, 0.0], [-ARM, 0.0]), ([0.0, GAP], [0.0, ARM]), ([0.0, -GAP], [0.0, -ARM])];
    let mut shape = Shape::new();
    for (width, color) in [(4.0, halo), (2.0, ink)] {
        shape = shape.stroke_with(ring.clone(), false, width, LineCap::Butt, color);
        for (from, to) in arms {
            shape = shape.line([at_x + from[0], at_y + from[1]], [at_x + to[0], at_y + to[1]], width, LineCap::Butt, color);
        }
    }
    vec![canvas(shape).key("pick-mark").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))]
}

const RING: f32 = 14.0;
const GAP: f32 = 5.0;
const ARM: f32 = 26.0;

fn gerber_snapped(s: &State, at: V2) -> V2 {
    let step = (s.grid() / 10).max(1) as f64;
    if !super::grid_snapping(s) {
        return at;
    }
    let to_grid = |v: i32| ((f64::from(v) / step).round() * step) as i32;
    V2::new(to_grid(at.x), to_grid(at.y))
}

pub(super) fn snapped(s: &State, at: V2, mods: Mods) -> V2 {
    grid::snap_point(s, at, mods)
}

fn item_at(s: &State, at: V2) -> Option<Kiid> {
    let picked = editor(s).point(s, at, ACCURACY_PIXELS * per_point(s), Modifiers::default());
    Some(picked.kept.first()?.id)
}

fn item_position(s: &State, at: V2) -> Option<V2> {
    position_of(s, item_at(s, at)?)
}

fn finish_area(s: &mut State, id: Option<Kiid>) {
    s.tools.active = None;
    if let Some(id) = id {
        s.set_selection(std::iter::once(id).collect());
        s.run_kicad_action("pcbnew.Multichannel.repeatLayout");
    }
}

fn finish_member(s: &mut State, id: Option<Kiid>) {
    let Some(Active::Pick(pick)) = s.tools.active.take() else { return };
    let Some(form) = pick.form else { return };
    s.palette.form = Some(*form);
    s.ui.palette_open = true;
    if let Some(id) = id {
        crate::dialogs::pcb::group_properties::add_member(s, id);
    }
    form::check(s);
}

pub(super) fn position_of(s: &State, id: Kiid) -> Option<V2> {
    let reply = s.engine.as_ref()?.query("item.properties", &json!({ "id": id.to_string() })).ok()?;
    let value = |name: &str| reply["properties"].as_array()?.iter().find(|p| p["name"] == name)?["value"].as_f64();
    Some(V2::new(value("Position X")?.round() as i32, value("Position Y")?.round() as i32))
}

fn finish(s: &mut State, at: Option<V2>) {
    let Some(Active::Pick(pick)) = s.tools.active.take() else { return };
    let Pick { form, x, y, then, .. } = *pick;
    let Some(mut form) = form else { return };
    if let Some(at) = at {
        form.fill_length(x, i64::from(at.x));
        form.fill_length(y, i64::from(at.y));
        if let Some((field, value)) = then {
            form.choose(field, value);
        }
    }
    s.palette.form = Some(*form);
    s.ui.palette_open = true;
    form::check(s);
}
