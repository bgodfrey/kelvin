// Port of KiCad 10.0.8 common/tool/tool_manager.cpp and common/tool/tool_interactive.cpp: the tool stack (one
// interactive tool above the selection tool, which takes the events when the stack is empty), cancel and commit as
// the tool loops of common/tool/selection_tool.cpp and pcbnew/tools/pcb_viewer_tools.cpp do them, and the tool name
// in the status bar (`EDA_DRAW_FRAME::PushTool`).

pub(super) mod autoroute_card;
pub(super) mod autoroute_options;
pub(super) mod autoroute_intent;
pub(super) mod autoroute_keep;
pub(super) mod autoroute_repair;
pub(super) mod autoroute_panel;
pub(super) mod autoroute_review;
mod marker;
pub(crate) use self::marker::marker_at;
pub mod hover;
mod cursors;
pub mod edit_keys;
mod block;
pub(crate) mod board;
mod clarify;
mod courtyard;
pub use courtyard::{scene as courtyard_scene, take_courtyards};
#[cfg(test)]
pub use courtyard::conflicting_pair;
mod draw; mod drill_origin; mod zoom_area; mod point_edit; mod autostart;
pub(super) mod group_frame;
mod angle_item;
mod board_prune;
mod construction;
pub use construction::now_ms;
pub(super) mod bounding_boxes;
mod box_grid;
pub mod cursor_view;
pub mod grid_view;
mod inline_drag;
mod net_collision;
mod draw_dimension;
pub(crate) mod draw_marks;
mod draw_import; mod draw_table; mod pair_card; mod break_card; mod inspect_pick;
mod via_card;
mod via_net_card;
mod rotate_card;
mod size_card;
mod smart_guides;
pub mod zone_settings;
pub(in crate::shell) mod edit;
pub(crate) mod filter;
pub(in crate::shell) mod grid;
mod delete_tool;
mod highlight_net;
pub(super) mod hint;
mod local_ratsnest;
pub(super) mod meander;
mod microwave_line;
mod footprint_place;
#[cfg(test)]
mod board_pick_tests;
#[cfg(test)]
mod microwave_tests;
#[cfg(test)]
mod offset_tests;
#[cfg(test)]
mod paste_tests;
#[cfg(test)]
mod carry_tests;
#[cfg(test)]
mod rotate_card_tests;
#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod auto_pan_tests;
mod lifecycle;
#[cfg(test)]
mod symbol_text_tests;
pub mod pad_tool;
mod pair_fixture;
mod pick;
mod reference;
mod measure;
mod probe;
pub(crate) mod route;
mod route_hud;
#[cfg(test)]
mod rubber_tests;
pub(in crate::shell) mod select;
mod unconnected;
mod sheet;
mod sheet_draw;
mod snap_cache;
#[cfg(test)]
mod pin_select_tests;
#[cfg(test)]
mod sheet_sub_tests;
mod symbol;
mod symbol_draw;
use kelvin_app::canvas::Canvas;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_render::Handle;
use rune::{Drag, El, KeyEvent, Mods, Phase, PointerEvent, Tx};

use lifecycle::{cancel_variant, same_tool};
pub(crate) use lifecycle::{close_cards, end_active, take_over};
use super::{BOARD, FOOTPRINT, State, View, keymap::Action};

pub use board::{BoardEditor, description, engine_item};
pub use draw::set_angle_snap_mode;
pub use sheet_draw::Kind as SheetDrawKind;
pub use symbol_draw::Kind as SymbolDrawKind;
pub use filter::Row;
pub use grid::Anchor;
pub use select::{Area, Lasso, Mode, Modifiers, Picked, lone_field as owner_of_field, select_poly};
pub use sheet::{SheetEditor, label_of as sheet_item_label};
pub use symbol::SymbolEditor;

pub trait Editor {
    fn canvas(&self) -> usize;
    fn nm_per_iu(&self) -> f64;
    fn filter_rows(&self) -> &'static [Row];
    fn point(&self, s: &State, at: V2, accuracy: f64, mods: Modifiers) -> Picked;
    fn area(&self, s: &State, area: &Area) -> Vec<Kiid>;
    fn anchors(&self, s: &State, lo: V2, hi: V2, keep: &dyn Fn(Kiid) -> bool) -> Vec<Anchor>;
    fn grid_origin(&self, s: &State) -> V2;
    fn moving(&self, s: &State) -> Moving;
    fn mirror(&self, s: &State, p: V2) -> V2;
}

#[derive(Debug, Default)]
pub struct Moving {
    pub ids: Vec<Kiid>,
    pub handles: Vec<Handle>,
    pub locked: usize,
}

mod editors;
pub use editors::{editor, editor_of};

fn editing(s: &State) -> bool {
    matches!(s.ui.view, View::Board | View::Schematic | View::Footprint | View::Symbol)
}

pub enum Active {
    SymbolDraw(symbol_draw::Draw),
    SheetDraw(sheet_draw::Draw),
    Measure(measure::Measure),
    MicrowaveLine(microwave_line::Line),
    Move(edit::Move),
    Route(route::Route),
    Meander(meander::Meander),
    Pad(pad_tool::PadTool),
    PlaceFootprint(footprint_place::PlaceFootprint),
    Draw(draw::Draw),
    Pick(Box<pick::Pick>),
    Reference(reference::Reference),
    Block(block::Block),
    Delete,
    Probe,
    Tune,
    HighlightNets,
    LocalRatsnest,
    InspectPick(inspect_pick::InspectPick),
    Origin(&'static str),
    ZoomArea,
    PointEdit(point_edit::PointEdit),
    Plan(Box<super::plan::PlanView>),
}

#[derive(Default)]
pub struct Tools {
    pub active: Option<Active>,
    courtyards: courtyard::Build,
    pub(super) snapped: snap_cache::SnapCache,
    zone_net: Option<i32>,
    sizes: Option<size_card::SizeCard>,
    rotate: Option<Box<rotate_card::RotateCard>>,
    pair_card: bool,
    pair_picker: Option<pair_card::Side>,
    pair_names: Vec<rune::TextEdit>,
    break_ask: Option<break_card::BreakAsk>,
    via_card: Option<&'static str>,
    via_nets: Option<via_net_card::ViaNets>,
    autoroute_card: Option<autoroute_card::AutorouteCard>,
    autoroute_run: Option<route::AutorouteRun>,
    autoroute: autoroute_panel::AutorouteState,
    pub select: select::Select,
    router_mode: route::Mode,
    tuning: Option<Box<serde_json::Value>>,
    camera: Option<(usize, [f64; 2], f64)>,
    flashing: bool,
    pub last_text: serde_json::Map<String, serde_json::Value>,
    pub symbol_history: Vec<String>,
    pub footprint_history: Vec<String>,
    pub design_block_history: Vec<String>,
    pub design_block_search: String,
    sheet_file_requested: Option<bool>,
    pub press: Option<Drag>,
    pub keyed: Option<[f32; 2]>,
    pub hint: hint::Hint,
    pin_card: Option<probe::PinCard>,
    router: Option<route::Worker>,
    pub plan: super::plan::panel::Panel,
}

fn canvas(s: &State) -> &Canvas {
    &s.canvases[grid_view::frame(s).0]
}

pub fn world(s: &State, point: [f32; 2]) -> V2 {
    let w = canvas(s).world_at([f64::from(point[0]), f64::from(point[1])]);
    V2::new(w[0].round() as i32, w[1].round() as i32)
}

pub fn screen(s: &State, at: V2) -> [f32; 2] {
    screen_on(canvas(s), at)
}

pub(super) fn screen_bounds(s: &State, lo: V2, hi: V2) -> [f32; 4] {
    let c = canvas(s);
    let [left, top] = screen_on(c, lo);
    let [right, bottom] = screen_on(c, hi);
    let x = if c.scene.mirror { c.viewport()[0] as f32 - right } else { left };
    [x, top, right - left, bottom - top]
}

fn screen_on(c: &Canvas, at: V2) -> [f32; 2] {
    let viewport = c.viewport();
    [
        ((f64::from(at.x) - c.center[0]) * c.points_per_nm + viewport[0] / 2.0) as f32,
        ((f64::from(at.y) - c.center[1]) * c.points_per_nm + viewport[1] / 2.0) as f32,
    ]
}

pub fn per_point(s: &State) -> f64 {
    1.0 / canvas(s).points_per_nm
}

pub enum ToolEvent {
    Primary(Drag),
    Secondary(PointerEvent),
    Moved([f32; 2]),
    Key(KeyEvent),
    Cancel,
}

pub fn dispatch(s: &mut State, event: ToolEvent, tx: &mut Tx) -> bool {
    let handled = match event {
        ToolEvent::Primary(d) => {
            on_primary(s, &d, tx);
            true
        }
        ToolEvent::Secondary(e) => {
            on_secondary(s, e, tx);
            true
        }
        ToolEvent::Moved(point) => {
            on_moved(s, point, tx);
            true
        }
        ToolEvent::Key(ev) => on_tool_key(s, &ev, tx),
        ToolEvent::Cancel => {
            on_cancel(s);
            true
        }
    };
    inline_drag::sync_block(s);
    handled
}

pub fn primary(s: &mut State, d: &Drag, tx: &mut Tx) {
    if autoroute_keep::drag(s, d) {
        return;
    }
    let panning = matches!(d.phase, Phase::Move);
    s.palette.alt_down = None;
    s.finish_edit();
    if matches!(d.phase, Phase::Down) {
        rotate_card::cancel(s);
        hover::clear(s);
        if s.tools.active.is_some() {
            s.finish_board_rebuild();
        }
        s.tools.press = Some(*d);
        if s.tools.active.is_some() {
            s.tools.hint.engage();
        }
    }
    dispatch(s, ToolEvent::Primary(*d), tx);
    if panning {
        super::stage::auto_pan(s, grid_view::frame(s).0, [d.x, d.y]);
    }
    if s.edit_tail_pending() {
        tx.live_only();
    }
}

pub fn secondary(s: &mut State, e: PointerEvent, tx: &mut Tx) {
    s.finish_edit();
    s.finish_board_rebuild();
    dispatch(s, ToolEvent::Secondary(e), tx);
}

pub fn moved(s: &mut State, point: [f32; 2], tx: &mut Tx) {
    s.finish_edit();
    dispatch(s, ToolEvent::Moved(point), tx);
}

pub fn cancel(s: &mut State) {
    dispatch(s, ToolEvent::Cancel, &mut Tx::default());
}

pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    dispatch(s, ToolEvent::Key(ev.clone()), tx)
}

fn on_primary(s: &mut State, d: &Drag, tx: &mut Tx) {
    if s.agents.pending.is_some() || s.native.running() {
        return;
    }
    if !editing(s) {
        if s.ui.view == View::Gerber && matches!(d.phase, Phase::Up) && !d.cancelled() && d.dx.hypot(d.dy) <= select::DRAG_SLOP {
            s.select_gerber_at([d.x, d.y]);
        }
        return;
    }
    match s.tools.active {
        Some(Active::SymbolDraw(_)) => symbol_draw::primary(s, d, tx),
        Some(Active::SheetDraw(_)) if d.cancelled() && sheet_drawing(s) => sheet_draw::cancel(s),
        Some(Active::SheetDraw(_)) => sheet_draw::primary(s, d, tx),
        Some(Active::Measure(_)) => measure::primary(s, d, tx.mods()),
        Some(Active::MicrowaveLine(_)) => microwave_line::primary(s, d, tx.mods()),
        Some(Active::Block(_)) => block::primary(s, d, tx.mods()),
        Some(Active::Move(_)) => edit::primary(s, d, tx.mods()),
        Some(Active::Route(_)) => route::primary(s, d, tx.mods()),
        Some(Active::Meander(_)) => meander::primary(s, d, tx.mods()),
        Some(Active::Pad(_)) => pad_tool::primary(s, d, tx.mods()),
        Some(Active::PlaceFootprint(_)) => footprint_place::primary(s, d),
        Some(Active::Draw(_)) => draw::primary(s, d, tx),
        Some(Active::Pick(_)) => pick::primary(s, d, tx.mods()),
        Some(Active::Reference(_)) => reference::primary(s, d, tx.mods()),
        Some(Active::Delete) => delete_tool::primary(s, d),
        Some(Active::Probe) => probe::primary(s, d, false),
        Some(Active::Tune) => probe::primary(s, d, true),
        Some(Active::HighlightNets) => highlight_net::primary(s, d),
        Some(Active::Origin(kind)) => drill_origin::primary(s, d, tx.mods(), kind),
        Some(Active::ZoomArea) => zoom_area::primary(s, d),
        Some(Active::PointEdit(_)) => point_edit::primary(s, d, tx.mods()),
        Some(Active::LocalRatsnest) => local_ratsnest::primary(s, d),
        Some(Active::Plan(_)) => super::plan::primary(s, d, tx.mods()),
        Some(Active::InspectPick(_)) => inspect_pick::primary(s, d),
        None => if s.tour.is_none() || d.dx.hypot(d.dy) <= select::DRAG_SLOP { select::primary(s, d, tx) },
    }
}

fn on_secondary(s: &mut State, e: PointerEvent, tx: &mut Tx) {
    let window = e.window();
    secondary_at(s, [e.x, e.y], [window.x, window.y], tx);
}

pub fn show_context_menu(s: &mut State) {
    if let Some((local, window)) = s.ui.pointer.zip(s.ui.pointer_window) {
        secondary_at(s, local, window, &mut Tx::default());
    }
}

fn secondary_at(s: &mut State, local: [f32; 2], window: [f32; 2], tx: &mut Tx) {
    s.palette.alt_down = None;
    if s.agents.pending.is_some() {
        return;
    }
    if s.ui.view == View::Gerber && s.gerbview.measure.is_none() {
        tx.instant();
        s.select_gerber_at(local);
        super::palette::menu::open(s, window);
        return;
    }
    if !editing(s) {
        return;
    }
    tx.instant();
    if s.tour.is_some() {
        s.tour_secondary(local, window);
        return;
    }
    if s.tools.active.is_none() && let Some(id) = marker_at(s, local) {
        super::checks::edit::marker_menu(s, id, [window[0], window[1], window[0], window[1]]);
        return;
    }
    if s.tools.active.is_none() {
        select::secondary(s, local);
        super::palette::menu::open(s, window);
    } else if super::plan::view(s).is_some() {
        super::plan::secondary(s, local, window);
    } else if routing_tool(s) || drawing_tool(s) || super::palette::menu::is_sheet_tool(s) {
        super::palette::menu::open(s, window);
    }
}

fn on_moved(s: &mut State, point: [f32; 2], tx: &mut Tx) {
    s.ui.pointer = Some(point);
    s.ui.pointer_held = Some(point);
    let changed = match s.tools.active {
        Some(Active::SymbolDraw(_)) => symbol_draw::moved(s, point, tx.mods()),
        Some(Active::SheetDraw(_)) => sheet_draw::moved(s, point, tx.mods()),
        Some(Active::Measure(_)) => measure::moved(s, point, tx.mods()),
        Some(Active::MicrowaveLine(_)) => microwave_line::moved(s, point, tx.mods()),
        Some(Active::Move(_)) => edit::moved(s, point, tx.mods()),
        Some(Active::Route(_)) => route::moved(s, point, tx.mods()),
        Some(Active::Meander(_)) => meander::moved(s, point, tx.mods()),
        Some(Active::Pad(_)) => pad_tool::moved(s, point, tx.mods()),
        Some(Active::Draw(_)) => draw::moved(s, point, tx.mods()),
        Some(Active::Pick(_)) => pick::moved(s, point, tx.mods()),
        Some(Active::Block(_)) => block::moved(s, point, tx.mods()),
        Some(Active::InspectPick(_)) => inspect_pick::moved(s, point),
        Some(Active::Reference(_)) => reference::moved(s, point, tx.mods()),
        Some(Active::Probe) => probe::moved(s, point),
        Some(Active::PointEdit(_)) => point_edit::moved(s, point, tx.mods()),
        Some(Active::Plan(_)) => super::plan::moved(s, point),
        Some(Active::Delete | Active::Tune | Active::HighlightNets | Active::LocalRatsnest | Active::Origin(_) | Active::ZoomArea | Active::PlaceFootprint(_)) => false,
        None => select::moved(s, point),
    };
    let shape = cursors::shape(s);
    let cursor_changed = std::mem::replace(&mut s.tools.select.cursor, shape) != shape;
    if !changed && !cursor_changed && !cursor_view::visible(s) && !s.xray_open() {
        tx.live_only();
    }
}

fn on_cancel(s: &mut State) {
    if autoroute_keep::cancel(s) {
        return;
    }
    if s.tools.select.clarify.is_some() || s.tools.select.lasso.is_some() {
        s.tools.select.cancel();
        s.emphasize();
        return;
    }
    let clears_net_highlight = s.esc_clears_net_highlight();
    let in_group = s.entered_group().is_some();
    let lens_on = s.lens_active(); let xray_on = s.xray_open();
    match &mut s.tools.active {
        Some(_) => cancel_variant(s),
        None if s.tools.autoroute_run.is_some() => {
            route::stop_autoroute(s);
        }
        None if s.tools.autoroute.open || s.tools.autoroute.review.is_some() => {
            autoroute_panel::close(s);
        }
        None if s.tools.autoroute_card.is_some() => autoroute_card::close(s),
        None if !s.selected.is_empty() => s.set_selection(Default::default()),
        None if in_group => s.leave_group(false),
        None if lens_on => s.clear_lens(), None if xray_on => s.close_xray(),
        None if clears_net_highlight && s.sheets.as_ref().is_some_and(|x| !x.highlighted.is_empty()) => super::sch_highlight::clear(s),
        None if clears_net_highlight => s.set_net(None),
        None => {}
    }
}

pub fn any_active(s: &State) -> bool {
    s.tools.active.is_some()
}

pub fn gesture_active(s: &State) -> bool {
    match &s.tools.active {
        None => s.tools.select.gesturing(),
        Some(Active::Route(r)) => r.gesturing(),
        Some(Active::Move(_) | Active::PointEdit(_) | Active::Block(_)) => true,
        Some(Active::Meander(m)) => m.picked(),
        Some(Active::Draw(d)) => d.started(),
        Some(Active::SymbolDraw(d)) => d.drawing(),
        Some(Active::SheetDraw(d)) => d.drawing(),
        Some(Active::MicrowaveLine(l)) => l.started(),
        Some(Active::Measure(m)) => m.started(),
        Some(Active::Plan(view)) => view.busy(),
        Some(_) => false,
    }
}

pub fn follow_pan(s: &mut State, point: [f32; 2], tx: &mut Tx) {
    moved(s, point, tx);
    select::follow_pan(s, point);
}

pub fn revision(s: &State) -> Option<u64> {
    s.engine.as_ref().map(|engine| engine.revision())
}

fn on_top(s: &State, held: Option<u64>) -> bool {
    held.is_some() && held == revision(s)
}

pub use edit::turn;

pub use edit::delete as delete_moving;

pub fn moving(s: &State) -> bool {
    matches!(s.tools.active, Some(Active::Move(_)))
}

fn on_tool_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if rotate_card::on_key(s, ev, tx) || size_card::on_key(s, ev, tx) {
        return true;
    }
    if pair_card::on_key(s, ev, tx) {
        return true;
    }
    if break_card::on_key(s, ev, tx) {
        return true;
    }
    if super::layers_panel::presets::on_key(s, ev, tx) {
        return true;
    }
    if via_card::on_key(s, ev, tx) {
        return true;
    }
    if via_net_card::on_key(s, ev, tx) {
        return true;
    }
    if autoroute_panel::on_key(s, ev, tx) {
        return true;
    }
    if s.tools.select.clarify.is_some() {
        tx.instant();
        return clarify::on_key(s, ev);
    }
    if s.tools.select.lasso.is_some() {
        return select::lasso_key(s, ev);
    }
    if matches!(ev.key, rune::Key::Modifier { .. }) && s.ui.view == View::Board && matches!(s.tools.active, Some(Active::Move(_))) {
        if let Some(point) = s.ui.pointer {
            tx.instant();
            edit::moved(s, point, ev.mods);
        }
        return false;
    }
    symbol_draw::on_key(s, &ev.key, tx) || sheet_draw::on_key(s, &ev.key)
}

pub fn finishing_tool(s: &State) -> bool {
    match &s.tools.active {
        Some(Active::SymbolDraw(d)) => d.finishable(),
        Some(Active::SheetDraw(d)) => d.drawing(),
        _ => false,
    }
}

pub fn finish_interactive(s: &mut State) {
    let _ = symbol_draw::on_key(s, &rune::Key::End, &mut Tx::default()) || sheet_draw::on_key(s, &rune::Key::End);
}

pub fn start_measure(s: &mut State) {
    if matches!(s.ui.view, View::Board | View::Footprint) && !matches!(s.tools.active, Some(Active::Measure(_))) {
        end_active(s);
        s.tools.select.cancel();
        s.tools.active = Some(Active::Measure(measure::Measure::default()));
    }
}

pub fn start_offset(s: &mut State) {
    if !matches!(s.ui.view, View::Board | View::Footprint) || matches!(s.tools.active, Some(Active::Measure(_))) {
        return;
    }
    end_active(s);
    if s.shown_selection().is_empty() {
        s.say(crate::shell::feedback::Kind::Refusal { near: None }, "Interactive Offset Tool", "Select the items to offset first.");
        return;
    }
    s.tools.select.cancel();
    s.tools.active = Some(Active::Measure(measure::Measure::offsetting()));
}

pub fn offset_pending(s: &State) -> Option<(kelvin_engine::geom::V2, kelvin_engine::geom::V2)> {
    match &s.tools.active {
        Some(Active::Measure(m)) => m.pending(),
        _ => None,
    }
}

pub fn offset_done(s: &mut State) {
    if let Some(Active::Measure(m)) = s.tools.active.as_mut() {
        m.finish_offset();
        m.cancel();
    }
}

pub use microwave_line::start as start_microwave_line;

pub use stage::{microwave_line_scene, offset_scene};

pub fn probing(s: &State) -> bool {
    matches!(s.tools.active, Some(Active::Probe))
}

pub use hover::touched;

pub use cursors::shape as cursor_shape;

pub fn tuning(s: &State) -> bool {
    matches!(s.tools.active, Some(Active::Tune))
}

pub fn pick_hover(s: &mut State, at: V2) {
    pick::hover(s, at, Mods::default());
}

pub fn pick_click(s: &mut State, at: V2) {
    let point = screen(s, at);
    pick::click(s, point, Mods::default());
}

pub use pick::pointer_snapped;

#[cfg(test)]
pub fn commit_move(s: &mut State) {
    edit::commit(s);
}

#[cfg(test)]
pub fn reference_click(s: &mut State, at: V2) {
    let point = screen(s, at);
    reference::click(s, point, Mods::default());
}

#[cfg(test)]
pub fn picking_reference(s: &State) -> bool {
    matches!(s.tools.active, Some(Active::Reference(_)))
}

#[cfg(test)]
pub fn drill_origin_click(s: &mut State, at: V2) {
    let point = screen(s, at);
    drill_origin::click(s, point, Mods::default(), "drill");
}

pub use pick::start as start_pick;

pub use pick::start_area as start_pick_area;

pub use pick::start_member as start_pick_member;

#[cfg(test)]
pub fn dynamic_ratsnest_lines(s: &State) -> usize {
    match &s.tools.active {
        Some(Active::Route(r)) => r.dynamic_ratsnest_lines(),
        Some(Active::Move(m)) => m.dynamic_ratsnest.len(),
        _ => 0,
    }
}

pub fn pattern_preview_shown(s: &State) -> bool {
    matches!(&s.tools.active, Some(Active::Move(m)) if m.pattern_preview.is_some())
}

#[cfg(test)]
pub fn courtyard_shades(s: &State) -> usize {
    courtyard_outlines(s).len()
}

#[cfg(test)]
pub fn courtyard_outlines(s: &State) -> &[Vec<V2>] {
    match &s.tools.active {
        Some(Active::Move(m)) => &m.shades,
        Some(Active::Route(r)) => &r.shades,
        _ => &[],
    }
}

pub fn move_board_block(s: &mut State, point: [f32; 2]) -> bool {
    block::moved(s, point, Mods::default())
}

pub use block::start as start_board_block;

pub use delete_tool::start as start_delete_tool;

#[cfg(test)]
pub use delete_tool::delete_at as delete_at_for_tests;

pub(super) use probe::show_pin;

pub fn start_probe(s: &mut State) {
    probe::start(s, Active::Probe);
}

pub fn start_tune(s: &mut State) {
    probe::start(s, Active::Tune);
}

pub use local_ratsnest::start as start_local_ratsnest;

#[cfg(test)]
pub fn local_ratsnest_active(s: &State) -> bool {
    matches!(s.tools.active, Some(Active::LocalRatsnest))
}

pub use inspect_pick::scene as inspect_pick_scene;

pub use inspect_pick::start as start_inspect_pick;

pub use inspect_pick::inspect_emphasis;

pub fn start_drill_origin(s: &mut State) {
    drill_origin::start(s, "drill");
}

pub use point_edit::arc_edit_mode;

pub use point_edit::set_arc_edit_mode;

pub use point_edit::handle_under_pointer;

pub use point_edit::corner_under_pointer;

pub use point_edit::cycle_arc_edit_mode;

pub use point_edit::gradient_png;
pub use point_edit::sheet_scene as sheet_point_edit_scene;

pub use point_edit::sheet_image_scene as sheet_image_point_edit_scene;

pub use point_edit::sheet_line_scene as sheet_line_point_edit_scene;

pub use point_edit::hierarchical_sheet_scene as hierarchical_sheet_point_edit_scene;

pub use point_edit::symbol_scene as symbol_point_edit_scene;

pub use point_edit::polygon_scene as polygon_point_edit_scene;

pub use point_edit::fixed_length_scene as fixed_length_point_edit_scene;

pub use point_edit::snap_lines_scene as point_edit_snap_lines_scene;

pub use point_edit::anchors_debug_scene as point_edit_anchors_debug_scene;

pub use point_edit::extension_snap_scene as point_edit_extension_snap_scene;

pub use point_edit::arc_scene as point_edit_arc_scene;

pub use point_edit::move_corner_scene;

pub use point_edit::scene as point_edit_scene;

pub use zoom_area::start as start_zoom_area;

#[cfg(test)]
pub use zoom_area::finish as finish_zoom_area;

pub use edit::carry_placed;
pub(super) use edit::carried_offset;

pub use edit::carry_pasted;

pub use edit::duplicate;

pub use edit::carry_symbol_item;

pub fn start_grid_origin(s: &mut State) {
    drill_origin::start(s, "grid");
}

#[cfg(test)]
pub fn grid_origin_click(s: &mut State, at: V2) {
    let point = screen(s, at);
    drill_origin::click(s, point, Mods::default(), "grid");
}

pub fn set_drill_origin(s: &mut State, at: V2) {
    drill_origin::set(s, at, "drill");
}

pub use drill_origin::reset_grid as reset_grid_origin;

pub use highlight_net::start as start_highlight_nets;

#[cfg(test)]
#[cfg(test)]
pub fn highlighting_nets(s: &State) -> bool {
    matches!(s.tools.active, Some(Active::HighlightNets))
}

fn restart_move(s: &mut State, keep_connections: bool) -> bool {
    let restarts = s.ui.view == View::Schematic && matches!(&s.tools.active, Some(Active::Move(m)) if m.restarts_as(keep_connections));
    if restarts {
        edit::cancel(s);
    }
    restarts
}

pub fn start_move(s: &mut State) {
    let detaching = restart_move(s, false);
    if !s.tools.active.as_ref().is_some_and(|active| same_tool(active, "move"))
        && editing(s)
        && let Some(point) = s.ui.pointer
    {
        end_active(s);
        s.tools.select.cancel();
        edit::start(s, point, false);
        if !detaching && s.ui.view == View::Schematic && s.ui.move_keeps_wires {
            edit::move_with_wires(s);
        }
    }
}

pub fn start_move_individually(s: &mut State) {
    if !s.tools.active.as_ref().is_some_and(|active| same_tool(active, "move"))
        && editing(s)
        && let Some(point) = s.ui.pointer
    {
        end_active(s);
        s.tools.select.cancel();
        edit::start_individually(s, point);
    }
}

pub use edit::skip;

pub fn skippable(s: &State) -> bool {
    matches!(&s.tools.active, Some(Active::Move(m)) if m.individually())
}

pub fn start_reference(s: &mut State, copy: bool) {
    reference::start(s, if copy { reference::Then::Copy } else { reference::Then::Move });
}

pub use edit::free_pad_scene;

pub use edit::individually_scene;

pub fn reference_scene(s: &mut State) {
    s.set_view(View::Board);
    let Some(footprint) = s.engine.as_ref().and_then(|e| e.design().board.as_ref()).and_then(|(_, b)| b.footprints.iter().max_by_key(|f| f.pads.len()).map(|f| (f.uuid, f.pos))) else { return };
    s.set_selection(std::iter::once(footprint.0).collect());
    s.ui.pointer = Some(screen(s, footprint.1));
    reference::start(s, reference::Then::Move);
    let at = screen(s, footprint.1 + V2::new(3_000_000, 2_000_000));
    s.ui.pointer = Some(at);
    reference::moved(s, at, Mods::default());
}

pub fn bench_drag_scene(s: &mut State) {
    s.set_view(View::Board);
    let movable = |b: &kelvin_engine::pcb::board::Board, index: usize| !board::locked(b, kelvin_engine::pcb::expr::item::ItemId::Footprint(index as u32));
    let Some((id, at)) = s.engine.as_ref().and_then(|e| e.design().board.as_ref()).and_then(|(_, b)| b.footprints.iter().enumerate().filter(|&(index, _)| movable(b, index)).max_by_key(|(_, f)| f.pads.len()).map(|(_, f)| (f.uuid, f.pos))) else { return };
    s.set_selection(std::iter::once(id).collect());
    s.ui.pointer = Some(screen(s, at));
    start_move(s);
}

pub fn start_move_at_origin(s: &mut State) {
    start_move(s);
    edit::carry_by_origin(s);
}

pub use symbol_draw::start as start_symbol_draw;

#[cfg(test)]
pub fn finish_symbol_draw(s: &mut State, tx: &mut Tx) {
    symbol_draw::finish(s, tx);
}

pub fn symbol_draw_scene(s: &mut State, kind: SymbolDrawKind, points: &[(i32, i32)], cursor: (i32, i32)) {
    let to = |&(x, y): &(i32, i32)| V2::new(x, y);
    s.tools.active = Some(Active::SymbolDraw(symbol_draw::Draw::rigged(kind, points.iter().map(to).collect(), to(&cursor))));
}

pub use sheet_draw::start as start_sheet_draw;

#[cfg(test)]
pub use edit::start as edit_start;

#[cfg(test)]
pub use edit::keeps_connections as move_keeps_connections;

pub fn wire_end(s: &State, id: Kiid) -> Option<V2> {
    use kelvin_engine::sch::screen::SchItem;
    let sheets = s.sheets.as_ref()?;
    sheets.screen(s.engine.as_ref()?.design().schematic()).items.iter().find_map(|item| match item {
        SchItem::Line(line) if line.uuid == id => Some(line.end),
        _ => None,
    })
}

pub use edit::carry_pin_wires;

pub fn start_drag(s: &mut State) {
    if s.ui.view == View::Schematic {
        restart_move(s, true);
        start_move(s);
        edit::keep_connections(s);
    }
}

pub use sheet_draw::scene_unfold as unfold_scene;

pub use sheet_draw::refresh as refresh_sheet_draw;

pub use sheet_draw::scene_drag as drag_scene;

pub use sheet_draw::scene_drag_collision as drag_collision_scene;

pub use edit::drop_scene;

pub use sheet_draw::scene_next_unit as next_unit_scene;

pub use sheet_draw::scene_sheet_pin as sheet_pin_scene;

pub use sheet_draw::find_bus;

pub use sheet_draw::start_unfold;

pub fn prime(s: &mut State, tx: &mut Tx) {
    if !s.ui.common.input_immediate_actions {
        return;
    }
    let Some(point) = s.ui.pointer else { return };
    match s.tools.active {
        Some(Active::Draw(_)) => draw::prime(s, point, tx),
        Some(Active::Route(_)) => route::prime(s, point, tx.mods()),
        Some(Active::SheetDraw(_)) => sheet_draw::prime(s, point, tx),
        _ => {}
    }
}

pub fn click_at_cursor(s: &mut State, double: bool) {
    let Some(point) = s.ui.pointer else { return };
    if s.tools.active.is_some() {
        return click_running_tool(s, point, double);
    }
    select::click(s, point, double);
}

fn click_running_tool(s: &mut State, point: [f32; 2], double: bool) {
    let template = s.tools.press.unwrap_or_else(|| {
        let viewport = canvas(s).viewport();
        Drag::at_point(Phase::Down, point[0], point[1], viewport[0] as f32, viewport[1] as f32, 1)
    });
    for clicks in 1..=if double { 2 } else { 1 } {
        for phase in [Phase::Down, Phase::Up] {
            let mut d = template;
            (d.phase, d.x, d.y, d.start_x, d.start_y, d.dx, d.dy, d.clicks) = (phase, point[0], point[1], point[0], point[1], 0.0, 0.0, clicks);
            dispatch(s, ToolEvent::Primary(d), &mut Tx::default());
        }
    }
}

pub use edit::arrow as arrow_key;

pub use sheet_draw::start_linked_block as start_linked_sheet_block;

pub use sheet_draw::start_block;

pub use sheet_draw::start_next_unit;

pub use sheet_draw::start_unit_of;

pub use sheet_draw::selected_symbol;

pub fn selected_sheet_symbol(s: &State) -> bool {
    sheet_draw::selected_symbol(s).is_some()
}

pub use sheet_draw::start_placing as start_symbol_place;

pub use sheet_draw::start_placing_chosen as start_symbol_place_chosen;

pub fn start_symbol_place_shape(s: &mut State, lib_id: String, unit: i32, body_style: i32) {
    sheet_draw::start_placing_shape(s, lib_id, false, Some(unit), Some(body_style));
}

pub fn sheet_draw_scene_cursor(s: &mut State, at: (i32, i32)) {
    sheet_draw::put_cursor(s, V2::new(at.0, at.1));
}

pub use sheet_draw::action as sheet_draw_action;

pub fn sheet_drawing(s: &State) -> bool {
    matches!(&s.tools.active, Some(Active::SheetDraw(d)) if d.drawing())
}

pub fn sheet_drawing_kind(s: &State) -> Option<SheetDrawKind> {
    match &s.tools.active {
        Some(Active::SheetDraw(d)) => Some(d.kind()),
        _ => None,
    }
}

pub use sheet_draw::scene_sheet_form as sheet_form_scene;
pub use sheet_draw::wire_zoom;

pub fn sheet_draw_scene(s: &mut State, kind: SheetDrawKind, points: &[(i32, i32)], cursor: (i32, i32), anchored: bool) {
    let to = |&(x, y): &(i32, i32)| V2::new(x, y);
    let points: Vec<V2> = points.iter().map(to).collect();
    s.tools.active = Some(Active::SheetDraw(sheet_draw::Draw::rigged(kind, &points, to(&cursor), anchored, s.ui.eeschema.drawing_line_mode)));
}

pub fn drawing(s: &State) -> Option<SymbolDrawKind> {
    match &s.tools.active {
        Some(Active::SymbolDraw(d)) => Some(d.kind()),
        _ => None,
    }
}

pub fn selection_tool(s: &mut State) {
    if matches!(s.tools.active, Some(Active::Pick(_))) {
        s.tools.active = None;
    }
    end_active(s);
}

pub use meander::place_patterns as place_tuning_patterns;

pub use meander::scene as tune_scene;

pub use autoroute_card::follow_board as autoroute_follow_board;
pub use autoroute_card::running as autoroute_running;
pub use autoroute_panel::{dock_body as autoroute_dock_body, dock_header as autoroute_dock_header};
pub use autoroute_review::open as autoroute_review_open;

#[cfg(test)]
pub use autoroute_card::{again as autoroute_again, necks as autoroute_necks, reach as reach_failed_connection, report as autoroute_card_report, summary as autoroute_summary};

#[cfg(test)]
pub use autoroute_panel::{shove as autoroute_shove, start_now as autoroute_now, toggle_shove as toggle_autoroute_shove};

pub use route::{forget_autoroute, take_autoroute};

#[cfg(test)]
pub use route::finish_by_hand as finish_failed_autoroute;

pub use clarify::highlight_scene as clarify_highlight_scene;

pub use route::scene as route_scene;

pub use sheet_draw::scene_sheet_pin_template as sheet_pin_template_scene;

pub use sheet_draw::scene_class_label_form as class_label_form_scene;

pub fn moved_edit(s: &mut State, point: [f32; 2]) {
    edit::moved(s, point, rune::Mods::default());
}

pub use symbol_draw::scene_text_follows as symbol_text_follows_scene;

pub fn request_sheet_file(s: &mut State, as_sheet: bool) {
    s.tools.sheet_file_requested = Some(as_sheet);
}

pub fn drop_sheet_file(s: &mut State, file: &std::path::Path) {
    sheet_draw::sheet_file_chosen(s, file);
}

pub fn drop_image_file(s: &mut State, file: &std::path::Path) {
    sheet_draw::start(s, sheet_draw::Kind::Image);
    sheet_draw::image_chosen(s, file, pointer_snapped(s).unwrap_or(V2::ZERO));
}

pub fn take_sheet_file(s: &mut State, tx: &mut Tx) -> bool {
    let Some(as_sheet) = s.tools.sheet_file_requested.take() else { return false };
    sheet_draw::ask_sheet_file(s, as_sheet, tx);
    true
}

pub use sheet_draw::scene_sheet_import_staged as sheet_import_staged_scene;

pub use sheet_draw::scene_sheet_from_file as sheet_from_file_scene;

pub use sheet_draw::scene_image_staged as image_staged_scene;

pub use sheet_draw::scene_label_staged as label_staged_scene;

pub use sheet_draw::stage as stage_label;

pub use sheet_draw::remember as remember_placed;

pub use sheet_draw::put_cursor as sheet_cursor;

pub use sheet_draw::stage_import as stage_sheet_import;

pub use draw_import::start as begin_import;

pub fn draw_scene(s: &mut State, kind: &str, state: &str) {
    let kind = match kind {
        "line" => draw::Kind::Line,
        "rectangle" => draw::Kind::Rectangle,
        "circle" => draw::Kind::Circle,
        "polygon" => draw::Kind::Polygon,
        "zone" => draw::Kind::Zone,
        "zone-cutout" => draw::Kind::ZoneCutout,
        "zone-similar" => draw::Kind::ZoneSimilar,
        "rule-area" => draw::Kind::RuleArea,
        "bezier" => draw::Kind::Bezier,
        "aligned" => draw::Kind::DimAligned,
        "via" => draw::Kind::Via,
        "point" => draw::Kind::Point,
        "table" => draw::Kind::Table,
        "barcode" => draw::Kind::Barcode,
        "image" => draw::Kind::ReferenceImage,
        "characteristics" => draw::Kind::Characteristics,
        "stackup" => draw::Kind::StackupTable,
        "textbox" => draw::Kind::TextBox,
        "orthogonal" => draw::Kind::DimOrthogonal,
        "center" => draw::Kind::DimCenter,
        "radial" => draw::Kind::DimRadial,
        "leader" => draw::Kind::DimLeader,
        _ => draw::Kind::Arc,
    };
    draw::scene(s, kind, state);
}

pub use draw::via_track_scene;

pub use draw_import::scene as import_scene;

pub use board::cell_of;

pub use select::table_cells_scene;

pub use select::table_cell_point_editor_scene;

pub use draw::action as draw_action;

pub fn drawing_tool(s: &State) -> bool {
    matches!(s.tools.active, Some(Active::Draw(_)))
}

pub use draw::selected_zone;

pub fn draw_tool(s: &State) -> Option<&draw::Draw> {
    match &s.tools.active {
        Some(Active::Draw(d)) => Some(d),
        _ => None,
    }
}

pub fn routing(s: &State) -> bool {
    matches!(&s.tools.active, Some(Active::Route(r)) if r.routing())
}

pub use route::route_from_pad;
pub use route::routing_now;

pub fn route_has_other_end(s: &State) -> bool {
    routing_now(s) && s.net.zip(s.pcb.as_ref()).is_some_and(|(net, pcb)| pcb.has_unconnected(net))
}

pub use route::corner_mode as route_corner_mode;

pub fn via_tool(s: &State) -> bool {
    matches!(&s.tools.active, Some(Active::Draw(d)) if d.kind() == draw::Kind::Via)
}

pub fn route_looping(s: &State) -> bool {
    matches!(&s.tools.active, Some(Active::Route(r)) if r.looping())
}

pub fn routing_diff_pair(s: &State) -> bool {
    matches!(&s.tools.active, Some(Active::Route(r)) if r.diff_pair())
}

pub fn routing_tool(s: &State) -> bool {
    matches!(s.tools.active, Some(Active::Route(_)))
}

pub fn board_tool(s: &State) -> Option<Action> {
    match &s.tools.active {
        Some(Active::Draw(d)) => Some(d.kind().action()),
        Some(Active::Measure(m)) if m.is_offset() => Some(Action::InteractiveOffset),
        Some(Active::Measure(_)) => Some(Action::Measure),
        Some(Active::Route(r)) if !r.dragging() && r.diff_pair() => Some(Action::RouteDiffPair),
        Some(Active::Route(r)) if !r.dragging() => Some(Action::RouteSingleTrack),
        _ => None,
    }
}

pub use route::breakable as breakable_track;

pub fn steppable_selection(s: &State) -> bool {
    route::steppable(s).is_some()
}

pub use pad_tool::scene as pad_scene;

pub use pad_tool::action as pad_action;

pub use pad_tool::entered_pad;

pub use pad_tool::editable_pad;

pub use route::pair_dimensions_scene;

pub use route::settings_scene as route_settings_scene;

pub use meander::settings_settled as tuning_settings_settled;

pub use meander::settings_scene as tuning_settings_scene;

pub use meander::delay_scene as tuning_settings_delay_scene;

pub fn tuning_tool(s: &State) -> bool {
    matches!(s.tools.active, Some(Active::Meander(_)))
}

pub use route::settings_settled as route_settings_settled;

pub fn route_action(s: &mut State, a: Action) -> bool {
    footprint_place::action(s, a) || meander::action(s, a) || route::action(s, a)
}

pub use footprint_place::scene as footprint_place_scene;

pub use footprint_place::chosen as footprint_chosen;

pub fn set_lasso_mode(s: &mut State, lasso: bool) {
    selection_tool(s);
    s.tools.select.mode = if lasso { select::Mode::Lasso } else { select::Mode::Rect };
}

pub fn filter_rows_of_view(s: &State) -> &'static [filter::Row] {
    editor(s).filter_rows()
}

pub use filter::turn_off as turn_filter_off;

pub use filter::toggle_filter;

pub use select::select_net;

pub use select::select_node;

pub use select::select_connection;

pub use select::select_same_sheet;

pub use select::select_sheet_on_board;

pub use unconnected::select as select_unconnected;

pub use unconnected::grab as grab_unconnected;

pub use unconnected::deselect_net;

fn active_snapper(s: &mut State) -> Option<&mut grid::Snapper> {
    match s.tools.active.as_mut()? {
        Active::Draw(tool) => Some(&mut tool.snapper),
        Active::Move(tool) => Some(&mut tool.snapper),
        Active::PointEdit(tool) => Some(&mut tool.snapper),
        _ => None,
    }
}

fn settle_extension_snaps(s: &mut State, tx: &mut Tx) -> bool {
    let now = construction::now_ms();
    let Some(snapper) = active_snapper(s) else { return false };
    let accepted = snapper.construction.tick(now);
    if let Some(due) = snapper.construction.pending_due_ms() {
        tx.wake_at(tx.clock() + due.saturating_sub(now) as f64 / 1000.0);
    }
    if accepted && let Some(point) = s.ui.pointer {
        moved(s, point, tx);
    }
    accepted
}

pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    size_card::poll(s, tx);
    rotate_card::poll(s, tx);
    let routed = route::take_moved(s);
    route::keep_warm(s);
    let accepted = settle_extension_snaps(s, tx);
    let expired = select::poll(s, now) || accepted;
    if let Some(due) = s.tools.select.press_due() {
        tx.wake_at(due);
    }
    let flash = filter::flashing(s, now);
    if let Some(until) = flash {
        tx.wake_at(until);
    }
    let flash_ended = std::mem::replace(&mut s.tools.flashing, flash.is_some()) && flash.is_none();
    let shown = s.tools.active.is_some() || s.tools.select.lasso.is_some();
    let index = editor(s).canvas();
    let c = &s.canvases[index];
    let camera = shown.then_some((index, c.center, c.points_per_nm));
    let moved = camera.is_some() && camera != s.tools.camera;
    s.tools.camera = camera;
    routed | expired | moved | flash_ended | hint::watch(s)
}

pub use grid_view::view as grid;

pub use grid_view::view_of as grid_of;

pub use cursor_view::view as cursor;

pub use cursor_view::set_mode as set_cursor_mode;

pub use cursor_view::toggle_always as toggle_cursor;

pub use grid_view::window;

pub use grid_view::shown as grid_shown;

pub use grid_view::snapping as grid_snapping;

pub use grid_view::toggle as toggle_grid;

pub use grid_view::overridden as grid_overridden;

pub use grid_view::toggle_overrides as toggle_grid_overrides;

#[cfg(test)]
pub use bounding_boxes::boxes as bounding_boxes;

#[cfg(test)]
pub use bounding_boxes::hulls as bounding_hulls;

pub use bounding_boxes::toggle as toggle_bounding_boxes;

pub fn overlay(s: &State) -> Vec<El> {
    let mut out = tool_overlay(s);
    out.extend(footprint_place::array_overlay(s));
    out.extend(super::ghost_diff::overlay(s).into_iter().chain(super::attach::show::overlay(s)));
    out.extend(bounding_boxes::overlay(s));
    out.extend(group_frame::overlay(s));
    out.extend(autoroute_card::overlay(s));
    out.extend(autoroute_review::overlay(s));
    out.extend(probe::card(s).or_else(|| hint::view(s)));
    out
}

fn tool_overlay(s: &State) -> Vec<El> {
    match &s.tools.active {
        Some(Active::SymbolDraw(d)) => symbol_draw::overlay(s, d),
        Some(Active::SheetDraw(d)) => sheet_draw::overlay(s, d),
        Some(Active::Measure(m)) => measure::overlay(s, m),
        Some(Active::MicrowaveLine(line)) => microwave_line::overlay(s, line),
        Some(Active::Move(m)) => edit::overlay(s, m),
        Some(Active::Route(r)) => route::overlay(s, r),
        Some(Active::Meander(m)) => meander::overlay(s, m),
        Some(Active::Pad(p)) => pad_tool::overlay(s, p),
        Some(Active::Draw(d)) => draw::overlay(s, d),
        Some(Active::Pick(p)) => pick::overlay(s, p),
        Some(Active::Block(b)) => block::overlay(s, b),
        Some(Active::Reference(r)) => reference::overlay(s, r),
        Some(Active::Delete | Active::Probe | Active::Tune | Active::HighlightNets | Active::LocalRatsnest | Active::InspectPick(_) | Active::Origin(_) | Active::ZoomArea | Active::PlaceFootprint(_) | Active::Plan(_)) => Vec::new(),
        Some(Active::PointEdit(_)) => point_edit::overlay(s),
        None => select::overlay(s),
    }
}

pub fn layer(s: &State) -> Vec<El> {
    let mut out = Vec::new();
    if let Some(menu) = &s.tools.select.clarify {
        out.push(clarify::view(s, menu));
    }
    if let Some(card) = &s.tools.sizes {
        out.extend(size_card::view(s, card));
    }
    out.extend(rotate_card::view(s));
    out.extend(pair_card::view(s));
    out.extend(break_card::view(s));
    out.extend(super::layers_panel::presets::view(s));
    out.extend(via_card::view(s));
    out.extend(via_net_card::view(s));
    out
}

pub use smart_guides::{alignment_scene as guides_scene, gap_scene as gap_guides_scene, slant_scene as slant_guides_scene};

mod stage;
pub use stage::{group_properties_scene, sheet_scene_at, table_properties_scene};

pub use {break_card::scene as break_scene, pair_card::scene as pair_scene, rotate_card::scene as rotate_scene, size_card::scene as sizes_scene, via_net_card::scene as via_nets_scene};
pub(crate) use rotate_card::{cancel as cancel_rotate, swallows as rotate_swallows};

pub fn via_scene(s: &mut State) {
    route_scene(s, "head");
    via_card::open(s, "through");
}

mod status;
pub use status::status;

pub fn image_properties_scene(s: &mut State) {
    let directory = std::env::temp_dir().join("kelvin-image-properties-scene");
    let _ = std::fs::create_dir_all(&directory);
    let file = directory.join("picture.png");
    let picture = image::RgbImage::from_fn(240, 140, |x, y| image::Rgb([(x * 255 / 239) as u8, (y * 255 / 139) as u8, 90]));
    if picture.save(&file).is_err() {
        return;
    }
    s.engine_call(kelvin_engine::core::Call { command: "board.add_reference_image".into(), args: serde_json::json!({ "layer": "F.SilkS", "file": file.to_string_lossy(), "at": [150_000_000, 100_000_000] }) });
    let image = std::mem::take(&mut s.last_added);
    s.set_selection(image.into_iter().collect());
    s.run(crate::shell::keymap::Action::Properties);
    if let Some(form) = s.palette.form.as_mut() {
        form.fill("scale", "0.5");
        form.toggle("greyscale", true);
    }
}
