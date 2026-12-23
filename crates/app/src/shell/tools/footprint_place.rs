// Port of KiCad 10.0.8 pcbnew/tools/board_editor_control.cpp BOARD_EDITOR_CONTROL::PlaceFootprint (a click opens the footprint chooser, the chosen footprint follows the cursor on the front side at orientation 0 with no nets, a click places it as one "Place Footprint" step and the tool waits for the next click, Esc puts a footprint back and a second Esc ends the tool).

use kelvin_engine::geom::V2;
use rune::{Drag, Mods, Phase, Shape, TextEdit, canvas};
use serde_json::Value;

use super::super::keymap::Action;
use super::super::{State, View};
use super::grid::{self, Snapper};
use super::select::DRAG_SLOP;
use super::{Active, editor, screen, world};

pub struct PlaceFootprint;

pub fn action(s: &mut State, a: Action) -> bool {
    if a != Action::PlaceFootprint {
        return false;
    }
    start(s);
    true
}

pub fn start(s: &mut State) {
    if s.ui.view != View::Board || s.engine.is_none() {
        return;
    }
    if s.refused_while_autorouting() {
        return;
    }
    super::selection_tool(s);
    s.set_selection(Default::default());
    wait(s);
    super::super::chooser::open_footprints(s);
}

pub fn wait(s: &mut State) {
    s.tools.active = Some(Active::PlaceFootprint(PlaceFootprint));
}

pub fn primary(s: &mut State, d: &Drag) {
    if matches!(d.phase, Phase::Up) && !d.cancelled() && d.dx.hypot(d.dy) <= DRAG_SLOP {
        s.ui.pointer = Some([d.x, d.y]);
        super::super::chooser::open_footprints(s);
    }
}

pub fn chosen(s: &mut State, lib_id: String) {
    let at = match s.ui.pointer.or(s.ui.pointer_held) {
        Some(point) => world(s, point),
        None => {
            let [x, y] = s.canvases[super::super::BOARD].center;
            V2::new(x as i32, y as i32)
        }
    };
    let (at, _) = grid::best_snap(s, at, Mods::default(), &mut Snapper::default(), &|_| true);
    if !super::edit::start_placing(s, lib_id, at) {
        wait(s);
    }
}

pub fn placing_status(s: &State) -> String {
    let name = s.keymap.binding(Action::PlaceFootprint).name.trim_end_matches("...").to_owned();
    format!("{name} · click to place · Esc puts it back")
}

pub fn status(s: &State) -> String {
    let name = s.keymap.binding(Action::PlaceFootprint).name.trim_end_matches("...").to_owned();
    format!("{name} · click to choose a footprint · Esc ends")
}

pub fn scene(s: &mut State, state: &str) {
    s.ui.view = View::Board;
    if state == "recent" {
        s.tools.footprint_history = ["Resistor_SMD:R_0603_1608Metric", "Capacitor_SMD:C_0805_2012Metric"].map(str::to_owned).to_vec();
    }
    start(s);
    if state == "recent" || state == "unselected" {
        return;
    }
    if state == "browse" {
        super::super::chooser::browse_scene(s, "Resistor_SMD");
        return;
    }
    if let Some(chooser) = s.chooser.as_mut() {
        chooser.filter = TextEdit::new(if state == "chooser3d" { "TO-92_Inline" } else { "r_0603" });
    }
    super::super::chooser::search_again(s);
    if state == "chooser3d" {
        super::super::chooser::show_3d(s, true);
    }
    if state == "follow" {
        let [x, y] = s.canvases[super::super::BOARD].center;
        s.ui.pointer = Some(screen(s, V2::new(x as i32, y as i32)));
        super::super::chooser::pick(s, None);
    }
}

pub fn array_overlay(s: &State) -> Vec<rune::El> {
    if s.ui.view != View::Board {
        return Vec::new();
    }
    let Some(form) = s.palette.form.as_ref() else { return Vec::new() };
    if !form.dialog.is_some_and(|dialog| std::ptr::eq(dialog, &crate::dialogs::pcb::CREATE_ARRAY)) {
        return Vec::new();
    }
    let Some((lo, hi)) = s.selection_bounds() else { return Vec::new() };
    let Some(engine) = s.engine.as_ref() else { return Vec::new() };
    let args = Value::Object(crate::dialogs::pcb::create_array_args(&form.values(), form));
    let centre = V2::new(((i64::from(lo.x) + i64::from(hi.x)) / 2) as i32, ((i64::from(lo.y) + i64::from(hi.y)) / 2) as i32);
    let Ok(offsets) = engine.create_array_preview(&args, centre) else { return Vec::new() };
    let offsets: Vec<V2> = offsets.into_iter().filter(|off| *off != V2::ZERO).collect();
    if offsets.is_empty() {
        return Vec::new();
    }
    let c = &s.theme.c;
    let to_screen = |p: V2| screen(s, editor(s).mirror(s, p));
    let ink = rune::Color { a: 0.9, ..c.accent };
    let mut shape = Shape::new();
    for off in offsets {
        let corners = [lo + off, V2::new(hi.x + off.x, lo.y + off.y), hi + off, V2::new(lo.x + off.x, hi.y + off.y)].map(to_screen).to_vec();
        shape = shape.fill(corners.clone(), rune::Color { a: 0.1, ..c.accent });
        shape = super::draw_marks::dashed(shape, &corners, true, 1.5, ink);
    }
    vec![canvas(shape).key("array-ghost").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))]
}
