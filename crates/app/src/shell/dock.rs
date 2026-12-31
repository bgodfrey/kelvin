pub(crate) mod files;
mod narrow;
pub(crate) mod properties;
mod tabs;
mod viewport;
pub(super) use viewport::Offset; pub(crate) use viewport::keeping_still;
pub(crate) use narrow::{narrow, toggle_pin, tucked};
use narrow::sync_mirrors;
use tabs::tabs_of;

use std::path::Path;

use rune::{Cursor, Drag, El, Key, Phase, Tx, col, el, icon, row, spacer, text};
use serde_json::{Value, json};

use super::agentbar::chat;
use super::chrome::{Cut, disclosure, icon_button};
use super::frame::{BAR_H, Frame};
use super::keymap::Action;
use super::open::Opening;
use super::workspace::split;
use super::{State, View, checks, design_blocks, footprint_editor, gerbview, hierarchy, icons, inspector, layers_panel, net_inspector, net_navigator, search_pane, symbol_editor, viewer3d};
use crate::theme::{motion, space, text as ty};
use crate::shell::feedback::Kind;
use super::tools::snap_grid;

pub(crate) const MIN_CANVAS_W: f32 = 480.0;
const MIN_CANVAS_H: f32 = 240.0;
const SIDEBAR_MIN: f32 = 240.0;
const SIDEBAR_MAX: f32 = 360.0;
use checks::{PANEL_MIN_W as CHECKS_MIN, PANEL_W as CHECKS_DEFAULT};
const INSPECTOR_MIN: f32 = 240.0;
const INSPECTOR_MAX: f32 = 400.0;
const BOTTOM_MIN: f32 = 120.0;
const BOTTOM_DEFAULT: f32 = 248.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    Pointer,
    Key,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BottomTab {
    Autoroute,
    Parts,
    Search,
    NetInspector,
    Console,
    Plan,
    Agents,
}

impl BottomTab {
    pub fn label(self) -> &'static str {
        match self {
            BottomTab::Autoroute => "Autoroute",
            BottomTab::Parts => "Parts",
            BottomTab::Search => "Search",
            BottomTab::NetInspector => "Net inspector",
            BottomTab::Console => "Console",
            BottomTab::Plan => "Routing plan",
            BottomTab::Agents => "Agents",
        }
    }

    fn id(self) -> &'static str {
        match self {
            BottomTab::Autoroute => "autoroute",
            BottomTab::Parts => "parts",
            BottomTab::Search => "search",
            BottomTab::NetInspector => "net-inspector",
            BottomTab::Console => "console",
            BottomTab::Plan => "routing-plan",
            BottomTab::Agents => "agents",
        }
    }

    fn from_id(id: &str) -> Option<BottomTab> {
        match id {
            "autoroute" => Some(BottomTab::Autoroute),
            "parts" => Some(BottomTab::Parts),
            "search" => Some(BottomTab::Search),
            "net-inspector" => Some(BottomTab::NetInspector),
            "console" => Some(BottomTab::Console),
            "routing-plan" => Some(BottomTab::Plan),
            "agents" => Some(BottomTab::Agents),
            _ => None,
        }
    }

    fn on_demand(self) -> bool {
        matches!(self, BottomTab::Parts | BottomTab::Search | BottomTab::NetInspector | BottomTab::Console)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub sidebar_w: f32,
    pub inspector_w: f32,
    pub checks_w: f32,
    pub checks: bool,
    pub bottom_h: f32,
    pub sidebar: bool,
    pub inspector: bool,
    pub bottom: bool,
    pub tab: BottomTab,
    pub filter_open: bool,
    pub pinned: bool,
    pub raised: bool,
}

impl Layout {
    pub fn defaults(kind: usize) -> Layout {
        Layout {
            sidebar_w: if kind >= 4 { 300.0 } else { 244.0 },
            inspector_w: 272.0,
            checks_w: CHECKS_DEFAULT,
            checks: false,
            bottom_h: BOTTOM_DEFAULT,
            sidebar: true,
            inspector: true,
            bottom: false,
            tab: BottomTab::Search,
            filter_open: false,
            pinned: kind >= 2,
            raised: false,
        }
    }

    pub fn all_defaults() -> [Layout; 6] {
        [Layout::defaults(0), Layout::defaults(1), Layout::defaults(2), Layout::defaults(3), Layout::defaults(4), Layout::defaults(5)]
    }

    pub(crate) fn to_value(self) -> Value {
        json!({
            "sidebar_w": self.sidebar_w,
            "inspector_w": self.inspector_w,
            "checks_w": self.checks_w,
            "checks": self.checks,
            "bottom_h": self.bottom_h,
            "sidebar": self.sidebar,
            "inspector": self.inspector,
            "bottom": self.bottom,
            "tab": self.tab.id(),
            "filter_open": self.filter_open,
            "pinned": self.pinned,
            "raised": self.raised,
        })
    }

    pub(crate) fn from_value(value: &Value, kind: usize) -> Layout {
        let mut layout = Layout::defaults(kind);
        let Some(object) = value.as_object() else { return layout };
        if let Some(w) = object.get("sidebar_w").and_then(Value::as_f64) { layout.sidebar_w = w as f32 }
        if let Some(w) = object.get("inspector_w").and_then(Value::as_f64) { layout.inspector_w = w as f32 }
        if let Some(h) = object.get("bottom_h").and_then(Value::as_f64) { layout.bottom_h = h as f32 }
        if let Some(open) = object.get("sidebar").and_then(Value::as_bool) { layout.sidebar = open }
        if let Some(open) = object.get("inspector").and_then(Value::as_bool) { layout.inspector = open }
        if let Some(open) = object.get("bottom").and_then(Value::as_bool) { layout.bottom = open }
        let tab = object.get("tab").and_then(Value::as_str);
        if let Some(w) = object.get("checks_w").and_then(Value::as_f64) {
            layout.checks_w = (w as f32).clamp(CHECKS_MIN, INSPECTOR_MAX);
        }
        layout.checks = object.get("checks").and_then(Value::as_bool).unwrap_or(tab == Some("checks") && layout.bottom && kind < 2);
        if let Some(tab) = tab.and_then(BottomTab::from_id) {
            layout.tab = tab;
            if tab == BottomTab::Parts {
                layout.bottom = false;
            }
        } else {
            layout.bottom = false;
        }
        if let Some(open) = object.get("filter_open").and_then(Value::as_bool) { layout.filter_open = open }
        if let Some(pinned) = object.get("pinned").and_then(Value::as_bool) { layout.pinned = pinned }
        if let Some(raised) = object.get("raised").and_then(Value::as_bool) { layout.raised = raised }
        layout
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Resolved {
    pub sidebar: f32,
    pub inspector: f32,
    pub dock: f32,
}

pub fn kind_of(view: View) -> usize {
    match view {
        View::Board => 0,
        View::Schematic => 1,
        View::Gerber => 2,
        View::Board3d => 3,
        View::Footprint => 4,
        View::Symbol => 5,
    }
}

fn kind_name(kind: usize) -> &'static str {
    match kind {
        0 => "board",
        1 => "schematic",
        2 => "gerber",
        3 => "viewer3d",
        4 => "footprint",
        _ => "symbol",
    }
}

pub(crate) const SPLIT_MIN_CANVAS_W: f32 = 2.0 * split::MIN_HALF + split::DIVIDER;
const NARROW_WINDOW: f32 = 1100.0;

fn bottom_limit(height: f32, rail: f32) -> f32 {
    let room = height - BAR_H - rail;
    let expanded = (room - MIN_CANVAS_H).max(BOTTOM_DEFAULT);
    (room * 0.6).clamp(BOTTOM_MIN, expanded)
}

pub fn resolve(layout: &Layout, window: [f32; 2], rail: f32, want: (Option<f32>, Option<f32>), content: [bool; 3], focus: bool, min_canvas_w: f32) -> Resolved {
    let [width, height] = window;
    let pin_checks = layout.pinned && layout.checks && width < NARROW_WINDOW && min_canvas_w == MIN_CANVAS_W && want == (None, None);
    let min_canvas_w = if pin_checks { (width - SIDEBAR_MIN - CHECKS_MIN).clamp(440.0, min_canvas_w) } else { min_canvas_w };
    let side_open = layout.sidebar && content[0] && !focus;
    let mut sidebar = if side_open { layout.sidebar_w.clamp(SIDEBAR_MIN, SIDEBAR_MAX) } else { 0.0 };
    if let Some(want) = want.0.filter(|_| side_open) {
        sidebar = want.min((width * 0.4).max(SIDEBAR_MIN));
    }
    let right_open = (layout.inspector || layout.checks) && content[1] && !focus;
    let mut inspector = if right_open { layout.inspector_w.clamp(INSPECTOR_MIN, INSPECTOR_MAX) } else { 0.0 };
    if layout.checks && right_open {
        let room = width - min_canvas_w;
        if pin_checks && sidebar > 0.0 {
            sidebar = sidebar.min((room - CHECKS_MIN).max(SIDEBAR_MIN));
        }
        let limit = if pin_checks { room - sidebar } else { room };
        inspector = layout.checks_w.clamp(CHECKS_MIN, INSPECTOR_MAX).min(limit.max(CHECKS_MIN));
    } else if let Some(want) = want.1.filter(|_| right_open) {
        inspector = want.min((width * 0.4).max(INSPECTOR_MIN));
    } else if width < NARROW_WINDOW {
        inspector = inspector.min((width / 4.0).max(INSPECTOR_MIN));
    }
    [sidebar, inspector] = narrow::one_of(layout, width, want, [sidebar, inspector]);
    let bottom_max = bottom_limit(height, rail);
    let mut dock = if layout.bottom && content[2] && !focus { layout.bottom_h.clamp(BOTTOM_MIN, bottom_max) } else { 0.0 };
    if width - sidebar - inspector < min_canvas_w {
        if !layout.checks && want.0.is_some() && want.1.is_none() && width - sidebar >= min_canvas_w {
            inspector = 0.0;
        } else {
            sidebar = 0.0;
        }
    }
    if width - sidebar - inspector < (if layout.checks { MIN_CANVAS_W.min(min_canvas_w) } else { min_canvas_w }) {
        inspector = 0.0;
    }
    if height - BAR_H - rail - dock < MIN_CANVAS_H {
        dock = 0.0;
    }
    Resolved { sidebar, inspector, dock }
}

pub(super) fn rail_of(s: &State) -> f32 {
    if crate::project_manager::welcome_shown(s) || matches!(s.ui.view, View::Board | View::Schematic) { 0.0 } else { space::RAIL_H }
}

fn content_of(s: &State, view: View) -> [bool; 3] {
    let ready = matches!(s.opening, Opening::Ready);
    let sidebar = match view {
        View::Board => ready && !s.doc.layers.is_empty(),
        View::Schematic => s.sheets.is_some(),
        View::Gerber => s.gerbview.loaded() > 0,
        View::Board3d => split::stored_both(s) || s.viewer3d.built.is_some(),
        View::Footprint | View::Symbol => s.engine.is_some(),
    };
    let inspector = match view {
        View::Board | View::Schematic => ready && (layout_of(s).checks || properties::docked(s) || s.native.panel.is_some() || s.native.assembly.is_some() ||
            (view == View::Schematic && s.simulator.as_ref().is_some_and(|simulator| simulator.docked()))),
        View::Footprint => ready,
        View::Gerber => s.gerbview.loaded() > 0 && (s.gerbview.selected.is_some() || s.gerbview.dcodes_open || s.gerbview.export.is_some() || s.gerbview.draw_params.is_some() || s.gerbview.print.is_some()),
        View::Board3d => (split::stored_both(s) || s.xray_open()) && layout_of(s).checks || properties::docked(s),
        View::Symbol => s.symbol_editor.open.is_some(),
    };
    let bottom = !tabs_of(view).is_empty() && match view {
        View::Board => ready && s.engine.is_some(),
        View::Schematic => ready,
        View::Footprint | View::Symbol => s.engine.is_some(),
        _ => false,
    };
    [sidebar, inspector, bottom]
}

fn want_of(s: &State) -> (Option<f32>, Option<f32>) {
    let left = (s.vcs.open && s.engine.is_some() && !files::offered(s)).then_some(360.0);
    let right = (!split::stored_both(s) && s.ui.view == View::Schematic && s.simulator.as_ref().is_some_and(|simulator| simulator.docked())).then_some(crate::simulator::DOCK_W);
    (left, right)
}

pub(crate) fn layout_of(s: &State) -> &Layout {
    if split::stored_both(s) {
        s.ui.split_dock.as_ref().unwrap_or(&s.ui.docks[kind_of(s.ui.view)])
    } else {
        &s.ui.docks[kind_of(s.ui.view)]
    }
}

pub(crate) fn seed_split_layout(s: &mut State) {
    let focused = s.ui.docks[kind_of(s.ui.view)];
    s.ui.split_dock.get_or_insert(focused);
    reflect(s);
}

fn min_canvas_w(s: &State) -> f32 {
    if split::stored_both(s) { SPLIT_MIN_CANVAS_W } else { MIN_CANVAS_W }
}

pub fn resolved(s: &State, window: [f32; 2], rail: f32) -> Resolved {
    let mut layout = *layout_of(s);
    layout.pinned |= !matches!(s.ui.view, View::Board | View::Schematic) || s.tour.is_some() || s.native.panel.is_some() || s.native.assembly.is_some();
    properties::fit(&mut layout, window[0], min_canvas_w(s), properties::docked(s), s.ui.view == View::Footprint);
    let mut resolved = resolve(&layout, window, rail, want_of(s), content_of(s, s.ui.view), !s.ui.panels, min_canvas_w(s));
    let chooser = super::chooser::panel_width(s);
    if snap_grid::showing(s) || chooser.is_some() {
        resolved.inspector = chooser.unwrap_or_else(|| layout.checks_w.clamp(CHECKS_MIN, INSPECTOR_MAX).min((window[0] - MIN_CANVAS_W).max(CHECKS_MIN))).min(window[0]);
        if window[0] < NARROW_WINDOW || window[0] - resolved.sidebar - resolved.inspector < min_canvas_w(s) {
            resolved.sidebar = 0.0;
        }
        return resolved;
    }
    if resolved.inspector == 0.0 && resolved.sidebar == 0.0 && super::agentbar::review_in_dock(s) {
        resolved.inspector = layout.checks_w.clamp(CHECKS_MIN, INSPECTOR_MAX).min(window[0]);
    }
    chat::reserve(s, window[0], resolved)
}

pub(crate) fn free_with_checks(s: &State, window: [f32; 2], checks: bool) -> [f32; 2] {
    let rail = rail_of(s);
    let mut layout = *layout_of(s);
    layout.checks = checks;
    let mut content = content_of(s, s.ui.view);
    if matches!(s.ui.view, View::Board | View::Schematic) {
        content[1] = matches!(s.opening, Opening::Ready) && (checks || properties::docked(s));
    }
    properties::fit(&mut layout, window[0], min_canvas_w(s), properties::docked(s), s.ui.view == View::Footprint);
    let r = resolve(&layout, window, rail, want_of(s), content, !s.ui.panels, min_canvas_w(s));
    [(window[0] - r.sidebar - r.inspector).max(0.0), (window[1] - super::frame::BAR_H - r.dock - rail).max(0.0)]
}

pub(super) fn board_resolved(s: &State, window: [f32; 2], rail: f32) -> Resolved {
    let mut layout = s.ui.docks[kind_of(View::Board)];
    let panel = s.native.panel.is_some() || s.native.assembly.is_some();
    let tabbed = properties::takes_them(s) && !panel;
    let right = layout.checks || panel || tabbed && layout.inspector;
    layout.pinned |= s.tour.is_some() || panel;
    properties::fit(&mut layout, window[0], MIN_CANVAS_W, tabbed, false);
    chat::reserve(s, window[0], resolve(&layout, window, rail, (None, None), [true, right, true], !s.ui.panels, MIN_CANVAS_W))
}

pub(crate) fn checks_open(s: &State) -> bool {
    !snap_grid::showing(s) && !chat::shown(s) && s.ui.panels && layout_of(s).checks
}

pub(super) fn open_checks(s: &mut State, _via: Via) {
    s.close_xray();
    s.close_versions();
    if !checks_open(s) {
        toggle_checks(s);
    }
}

pub(super) fn set_viewer_column(s: &mut State, open: bool) {
    let previous = Frame::of(s, s.ui.window_size);
    s.ui.docks[kind_of(View::Board3d)].checks = open;
    finish(s, previous);
}

pub(super) fn toggle_checks(s: &mut State) -> bool {
    if snap_grid::showing(s) {
        snap_grid::cancel(s);
        if checks_open(s) { return true; }
    }
    let open = !checks_open(s);
    if chat::shown(s) { chat::set(s, false); }
    if open && !matches!(s.ui.view, View::Board | View::Schematic) {
        if split::shows(s, View::Board) {
            split::focus(s, View::Board);
        } else if split::shows(s, View::Schematic) {
            split::focus(s, View::Schematic);
        } else {
            return false;
        }
    }
    let previous = Frame::of(s, s.ui.window_size);
    s.ui.panels = true;
    layout_mut(s).checks = open;
    finish(s, previous);
    open
}

pub fn run_by_key(s: &mut State, by_key: bool, action: Action) {
    s.ui.action_by_key = by_key;
    s.run_soon(action);
    s.ui.action_by_key = false;
}

pub fn via_of(s: &State) -> Via {
    if s.ui.action_by_key { Via::Key } else { Via::Pointer }
}

pub fn side_visible(s: &State, side: Side) -> bool {
    let frame = Frame::of(s, s.ui.window_size);
    match side {
        Side::Left => frame.sidebar > 0.0,
        Side::Right => frame.inspector > 0.0 && !properties::behind_checks(s),
        Side::Bottom => frame.dock > 0.0,
    }
}

pub(super) fn bom_sidebar(s: &State, width: f32) -> f32 {
    let layout = layout_of(s);
    let sidebar = layout.sidebar_w.clamp(SIDEBAR_MIN, SIDEBAR_MAX);
    if !layout.sidebar || !s.ui.panels || width - sidebar < MIN_CANVAS_W { 0.0 } else { sidebar }
}

pub fn has_content(s: &State, side: Side) -> bool {
    if s.bom_shown() {
        return side == Side::Left;
    }
    if side == Side::Right && matches!(s.ui.view, View::Board | View::Schematic) {
        return matches!(s.opening, Opening::Ready);
    }
    let content = content_of(s, s.ui.view);
    match side {
        Side::Left => content[0],
        Side::Right => content[1],
        Side::Bottom => content[2],
    }
}

pub fn bottom_tab(s: &State) -> BottomTab {
    layout_of(s).tab
}

pub fn bottom_visible(s: &State) -> bool {
    s.ui.panels && layout_of(s).bottom && resolved(s, s.ui.window_size, rail_of(s)).dock > 0.0
}

pub(crate) fn layout_mut(s: &mut State) -> &mut Layout {
    if split::stored_both(s) {
        let focused = s.ui.docks[kind_of(s.ui.view)];
        s.ui.split_dock.get_or_insert(focused)
    } else {
        let kind = kind_of(s.ui.view);
        &mut s.ui.docks[kind]
    }
}

fn finish(s: &mut State, previous: Frame) {
    reflect(s);
    viewport::preserve(s, previous);
    save(s);
}

pub(crate) fn reflect(s: &mut State) {
    let layout = *layout_of(s);
    match s.ui.view {
        View::Board | View::Gerber => {
            s.ui.layers_open = layout.sidebar;
            s.ui.seen_layers = layout.sidebar;
        }
        View::Schematic => {
            s.ui.hierarchy_open = layout.sidebar;
            s.ui.seen_hierarchy = layout.sidebar;
        }
        View::Footprint | View::Symbol => {
            s.ui.library_tree_open = layout.sidebar;
            s.ui.seen_library = layout.sidebar;
        }
        View::Board3d => {}
    }
    s.ui.inspector_open = layout.inspector;
    s.ui.seen_inspector = layout.inspector;
    s.ui.checks_open = layout.checks;
    s.ui.seen_checks = s.ui.checks_open;
}

pub fn poll(s: &mut State, now: f64) -> bool {
    let mut active = false;
    if let Some((_, started)) = s.ui.ring {
        if (now - started) / f64::from(motion::RING_SECS) >= 1.0 {
            s.ui.ring = None;
        } else {
            active = true;
        }
    }
    sync_mirrors(s);
    if let Some(size) = rune::memo::layout_size("shell") {
        if size != s.ui.window_size {
            let previous = Frame::of(s, s.ui.window_size);
            s.ui.window_size = size;
            viewport::preserve(s, previous);
        }
    }
    viewport::follow_the_host(s);
    active
}

pub fn toggle(s: &mut State, side: Side, via: Via) {
    set_open(s, side, !side_visible(s, side), via);
}

pub fn set_open(s: &mut State, side: Side, open: bool, _via: Via) {
    let previous = Frame::of(s, s.ui.window_size);
    s.ui.panels = true;
    let navigation = matches!(s.ui.view, View::Board | View::Schematic);
    let tabbed = properties::docked(s);
    let layout = layout_mut(s);
    match side {
        Side::Left => {
            layout.sidebar = open;
            layout.raised &= !open;
        }
        Side::Right => {
            layout.inspector = open;
            layout.raised = open;
            if tabbed && open {
                layout.checks = false;
            } else if navigation && open {
                layout.sidebar = true;
            }
        }
        Side::Bottom => layout.bottom = open,
    }
    if open && side != Side::Bottom && navigation && checks_open(s) && Frame::of(s, s.ui.window_size).sidebar == 0.0 {
        layout_mut(s).checks = false;
    }
    if open && side == Side::Left && properties::docked(s) && Frame::of(s, s.ui.window_size).sidebar == 0.0 {
        layout_mut(s).inspector = false;
    }
    finish(s, previous);
}

pub fn open_tab(s: &mut State, tab: BottomTab, _via: Via) {
    if tab == BottomTab::Autoroute && split::shows(s, View::Board) {
        split::focus(s, View::Board);
    }
    if !tabs_of(s.ui.view).contains(&tab) {
        let detail = if tab == BottomTab::Autoroute { "Autoroute works on the board.".to_owned() } else { format!("{} is not available in this editor.", tab.label()) };
        s.say(Kind::Refusal { near: None }, tab.label(), detail);
        return;
    }
    let previous = Frame::of(s, s.ui.window_size);
    s.ui.panels = true;
    let layout = layout_mut(s);
    layout.tab = tab;
    layout.bottom = true;
    finish(s, previous);
}


pub fn toggle_focus(s: &mut State, _via: Via) {
    let previous = Frame::of(s, s.ui.window_size);
    s.ui.panels = !s.ui.panels;
    viewport::preserve(s, previous);
}

pub fn load(s: &mut State, dir: &Path) {
    let section = crate::update_notice::section(dir, "docks");
    for kind in 0..6 {
        if let Some(value) = section.get(kind_name(kind)) {
            s.ui.docks[kind] = Layout::from_value(value, kind);
        }
    }
    if let Some(value) = section.get("chat") {
        chat::restore(s, value);
    }
    files::restore(s, &section);
    crate::fields_table::supply::restore(s, &crate::update_notice::section(dir, crate::fields_table::supply::SECTION));
    s.ui.split_dock = section.get("split").filter(|v| v.is_object()).map(|v| Layout::from_value(v, 0));
    reflect(s);
}

pub(super) fn save_chat(s: &State) {
    let Some(dir) = kelvin_engine::project::user_settings_dir().filter(|_| !crate::dialogs::session_only()) else { return };
    crate::update_notice::remember_in(&dir, "docks", "chat", chat::to_value(s));
}

pub fn save(s: &State) {
    if chat::shown(s) {
        return save_chat(s);
    }
    let Some(dir) = kelvin_engine::project::user_settings_dir().filter(|_| !crate::dialogs::session_only()) else { return };
    let key = if split::stored_both(s) { "split" } else { kind_name(kind_of(s.ui.view)) };
    crate::update_notice::remember_in(&dir, "docks", key, layout_of(s).to_value());
}

fn set_width(s: &mut State, side: Side, value: f32, max_bottom: f32) {
    let previous = Frame::of(s, s.ui.window_size);
    if side == Side::Right && chat::shown(s) && !snap_grid::showing(s) {
        chat::resize(s, value);
        viewport::preserve(s, previous);
        return;
    }
    let tabbed = properties::docked(s) || snap_grid::showing(s);
    let layout = layout_mut(s);
    match side {
        Side::Left => layout.sidebar_w = value.clamp(SIDEBAR_MIN, SIDEBAR_MAX),
        Side::Right if layout.checks || tabbed => layout.checks_w = value.clamp(CHECKS_MIN, INSPECTOR_MAX),
        Side::Right => layout.inspector_w = value.clamp(INSPECTOR_MIN, INSPECTOR_MAX),
        Side::Bottom => layout.bottom_h = value.clamp(BOTTOM_MIN, max_bottom),
    }
    viewport::preserve(s, previous);
}

pub fn splitter(s: &State, side: Side, frame: &Frame) -> El {
    let c = &s.theme.c;
    let kind = kind_of(s.ui.view);
    let defaults = Layout::defaults(kind);
    let bottom_max = bottom_limit(s.ui.window_size[1], rail_of(s));
    let (current, reset, label) = match side {
        Side::Left => (frame.sidebar, defaults.sidebar_w, "Resize sidebar"),
        Side::Right if chat::shown(s) && !snap_grid::showing(s) => (frame.inspector, chat::DEFAULT_WIDTH, "Resize chat"),
        Side::Right if checks_open(s) => (frame.inspector, CHECKS_DEFAULT, "Resize Checks"),
        Side::Right if properties::docked(s) => (frame.inspector, CHECKS_DEFAULT, "Resize inspector"),
        Side::Right => (frame.inspector, defaults.inspector_w, "Resize inspector"),
        Side::Bottom => (frame.dock, defaults.bottom_h, "Resize bottom panel"),
    };
    let vertical = side != Side::Bottom;
    let line = if vertical { el().w(1.0).grow(1.0).fill(c.rule) } else { el().h(1.0).grow(1.0).fill(c.rule) };
    let body = if vertical { col().items_center().child(line) } else { row().items_center().child(line) };
    let key = match side {
        Side::Left => "sidebar-splitter",
        Side::Right => "inspector-splitter",
        Side::Bottom => "bottom-splitter",
    };
    let mut e = body
        .key(key)
        .role("separator")
        .label(label)
        .help("Drag or use the arrow keys to resize; double-click or press Enter to reset")
        .cursor(if vertical { Cursor::ResizeColumn } else { Cursor::ResizeRow })
        .focusable(true)
        .tab_index(9)
        .focus_ring(crate::theme::step::HALF, 0.0, c.accent)
        .preserve_focus_on_press(true)
        .hover(c.hover)
        .press(c.pressed)
        .motion(motion::FAST)
        .on_key(move |s: &mut State, ev: &rune::KeyEvent, tx: &mut Tx| {
            let step = 16.0;
            let value = match ev.key {
                Key::Enter => reset,
                Key::Text(ref t) if t == " " => reset,
                Key::Left => match side {
                    Side::Left => current - step,
                    Side::Right => current + step,
                    Side::Bottom => return false,
                },
                Key::Right => match side {
                    Side::Left => current + step,
                    Side::Right => current - step,
                    Side::Bottom => return false,
                },
                Key::Up => match side {
                    Side::Bottom => current + step,
                    _ => return false,
                },
                Key::Down => match side {
                    Side::Bottom => current - step,
                    _ => return false,
                },
                _ => return false,
            };
            set_width(s, side, value, bottom_max);
            tx.instant();
            save(s);
            true
        })
        .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| {
            tx.instant();
            if d.phase == Phase::Down {
                d.data = current;
                if d.clicks == 2 {
                    d.data = reset;
                    set_width(s, side, reset, bottom_max);
                    save(s);
                    return;
                }
            }
            let delta = match side {
                Side::Left => d.dx,
                Side::Right => -d.dx,
                Side::Bottom => -d.dy,
            };
            set_width(s, side, d.data + delta, bottom_max);
            if d.phase == Phase::Up {
                save(s);
            }
        });
    e = match side {
        Side::Left => e.pin(Some(frame.sidebar - 4.0), Some(0.0), None, Some(0.0)).w(8.0),
        Side::Right => e.pin(None, Some(BAR_H), Some(frame.inspector - 4.0), Some(0.0)).w(8.0),
        Side::Bottom => e.pin(Some(frame.sidebar), None, Some(frame.inspector), Some(frame.dock + frame.rail - 4.0)).h(8.0),
    };
    e
}

pub fn splitters(s: &State, frame: &Frame) -> Vec<El> {
    let mut out = Vec::new();
    if frame.sidebar > 0.0 {
        out.push(splitter(s, Side::Left, frame));
    }
    if frame.inspector > 0.0 && super::chooser::panel_width(s).is_none() {
        out.push(splitter(s, Side::Right, frame));
    }
    if frame.dock > 0.0 {
        out.push(splitter(s, Side::Bottom, frame));
    }
    out
}

fn header_row(s: &State, title: &str, action: Action) -> El {
    let c = &s.theme.c;
    super::chrome::pressable(row()
        .key(format!("sidebar-head-{title}"))
        .h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(8.0)
        .items_center()
        .radius(crate::theme::radius::ROW), c)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(title)
        .on_press(move |s: &mut State| s.run(action))
        .child(disclosure(c, false))
        .child(Cut::Tail.text(title).font(ty::LABEL_STRONG).color(c.ink).min_w(0.0))
}

fn schematic_stack(s: &State, width: f32, room: f32) -> El {
    let sheets = s.sheets.as_ref().expect("the schematic sidebar shows only with sheets");
    let remote = s.remote_panel.as_ref().and_then(|p| crate::remote_panel::view(s, p, width));
    let mut panels: Vec<(String, Option<El>, Option<Action>)> = Vec::new();
    panels.push(("Sheets".to_owned(), Some(hierarchy::view_in(s, sheets, room)), None));
    panels.push(("Net navigator".to_owned(), net_navigator::view(s), Some(Action::ToggleNetNavigator)));
    panels.push(("Design Blocks".to_owned(), design_blocks::view(s), Some(Action::ToggleDesignBlocks)));
    panels.push(("Remote symbols".to_owned(), remote, Some(Action::ToggleRemoteSymbols)));
    let expanded = panels.iter().filter(|(_, body, _)| body.is_some()).count();
    let mut stack = col().key("sidebar-stack").gap(8.0).pb(8.0);
    let mut seen = 0usize;
    for (title, body, action) in panels {
        let Some(body) = body else { continue };
        seen += 1;
        if expanded > 2 && seen > 2 {
            if let Some(act) = action {
                stack = stack.child(header_row(s, &title, act));
            }
        } else {
            stack = stack.child(col().shrink().min_h(96.0).child(body));
        }
    }
    stack
}

fn review_on_left(s: &State, frame: &Frame) -> bool {
    frame.sidebar > 0.0 && (frame.inspector == 0.0 || !properties::can_give_way(s)) && super::agentbar::review_in_dock(s)
}

pub fn left(s: &State, frame: &Frame) -> Option<El> {
    if frame.sidebar <= 0.0 {
        return None;
    }
    let c = &s.theme.c;
    let body = if review_on_left(s, frame) { super::agentbar::review_panel(s)? } else { sidebar_contents(s, frame) };
    Some(
        el()
            .key("sidebar")
            .pin(Some(0.0), Some(0.0), None, Some(0.0))
            .w(frame.sidebar)
            .fill(c.panel)
            .border_sides([0.0, 0.5, 0.0, 0.0], c.rule)
            .clip_rounded(0.0)
            .child(col().key("sidebar-body").pin(None, Some(0.0), Some(0.0), Some(0.0)).w(frame.sidebar).pt(BAR_H).min_w(0.0).child(body)),
    )
}

fn sidebar_contents(s: &State, frame: &Frame) -> El {
    let content_h = frame.free()[3] + frame.dock;
    if s.bom_shown() {
        return if files::chosen(s) { files::pane(s, content_h) } else { crate::fields_table::panel::sidebar(s, content_h) };
    }
    let width = frame.sidebar;
    let route = super::tools::route::inspector(s);
    let route_h = route.as_ref().map_or(0.0, |(_, height)| *height);
    let body = if files::chosen(s) {
        files::pane(s, inspector::navigator_room(s, content_h) - route_h)
    } else if let Some(vcs) = crate::vcs::view(s) {
        col().key("sidebar-vcs").grow(1.0).min_h(96.0).min_w(0.0).child(vcs)
    } else {
        match s.ui.view {
            View::Board => {
                if let Some(blocks) = design_blocks::view(s) {
                    col().grow(1.0).min_h(0.0).min_w(0.0)
                        .child(header_row(s, "Layers", Action::ToggleDesignBlocks))
                        .child(col().grow(1.0).min_h(96.0).min_w(0.0).child(blocks))
                } else {
                    let (room, foot) = layers_panel::split(s, inspector::navigator_room(s, content_h) - route_h);
                    col().grow(1.0).min_h(0.0).min_w(0.0)
                        .child(col().grow(1.0).min_h(96.0).min_w(0.0).child(layers_panel::view(s, room)))
                        .child(layers_panel::foot(s, foot))
                }
            }
            View::Schematic => crate::shell::chrome::scrolled(col().key("sidebar-scroll").grow(1.0).min_h(0.0).min_w(0.0)).child(schematic_stack(s, width, inspector::navigator_room(s, content_h))),
            View::Gerber => col().grow(1.0).min_h(96.0).min_w(0.0).child(gerbview::panel(s, content_h)),
            View::Board3d => {
                if s.viewer3d.panel_shown() {
                    viewer3d::appearance::view(s, content_h).map_or_else(col, |appearance| col().grow(1.0).min_h(96.0).min_w(0.0).child(appearance))
                } else {
                    col().child(header_row(s, "Appearance", Action::V3dShowLayersManager))
                }
            }
            View::Footprint => col().grow(1.0).min_h(96.0).min_w(0.0).child(footprint_editor::layers::sidebar(s, content_h)),
            View::Symbol => col().grow(1.0).min_h(96.0).min_w(0.0).child(symbol_editor::panel(s, content_h)),
        }
    };
    if matches!(s.ui.view, View::Board | View::Schematic) && (!s.vcs.open || files::chosen(s)) {
        let upper = if let Some((route, _)) = route {
            col().grow(1.0).min_h(0.0).child(body).child(route)
        } else {
            body
        };
        inspector::navigator(s, width, content_h, upper)
    } else {
        body
    }
}

pub fn right(s: &State, frame: &Frame) -> Option<El> {
    if frame.inspector <= 0.0 || super::chooser::panel_width(s).is_some() {
        return None;
    }
    let c = &s.theme.c;
    let content_h = frame.free()[3] + frame.dock + frame.rail;
    if chat::shown(s) && !snap_grid::showing(s) { return Some(chat::panel(s, frame.inspector, content_h)); }
    let tabbed = properties::docked(s);
    let body = snap_grid::panel(s).unwrap_or_else(|| match s.ui.view {
        _ if super::agentbar::review_in_dock(s) && !review_on_left(s, frame) => super::agentbar::review_panel(s).expect("a pending edit has a review"),
        _ if tabbed => properties::column(s, frame.inspector, content_h),
        _ if checks_open(s) && s.xray_open() => super::xray::panel(s, frame.inspector, content_h),
        View::Board | View::Schematic if checks_open(s) && s.versions_open() => super::versions::panel(s, frame.inspector, content_h),
        _ if checks_open(s) => checks::right_panel(s, frame.inspector, content_h),
        View::Gerber => gerbview::right(s, content_h),
        View::Symbol => symbol_editor::side(s, content_h),
        View::Footprint => footprint_editor::properties::tabbed(s, inspector_body(s)),
        View::Schematic if s.simulator.as_ref().is_some_and(|simulator| simulator.docked()) => crate::simulator::dock(s, frame.inspector, content_h - space::ROW_H).unwrap_or_else(|| inspector_body(s)),
        _ => {
            if let Some(plugin) = super::plugins::panel(s).filter(|_| matches!(s.opening, Opening::Ready) && matches!(s.ui.view, View::Board | View::Schematic)) {
                plugin
            } else {
                inspector_body(s)
            }
        }
    });
    let filter = (!tabbed && !checks_open(s) && !matches!(s.ui.view, View::Board | View::Schematic)).then(|| super::tools::filter::panel(s, s.ui.now)).flatten();
    let width = frame.inspector;
    let mut column = col().key("inspector-body").pin(Some(0.0), Some(0.0), None, Some(0.0)).w(width).min_w(0.0).child(col().w_full().grow(1.0).min_h(0.0).min_w(0.0).child(body));
    if let Some(filter) = filter {
        column = column.child(filter);
    }
    Some(
        el()
            .key("inspector-dock")
            .pin(None, Some(BAR_H), Some(0.0), Some(0.0))
            .w(frame.inspector)
            .fill(c.panel)
            .border_sides([0.0, 0.0, 0.0, 0.5], c.rule)
            .clip_rounded(0.0)
            .child(column),
    )
}

fn inspector_body(s: &State) -> El {
    match s.doc.selection.as_ref() {
        Some(selection) if !s.footprint_text_refused() => inspector::view(s, selection),
        _ => footprint_editor::properties::view(s).unwrap_or_else(|| inspector::empty(s)),
    }
}

fn note(message: &str, c: &crate::theme::Colors) -> El {
    row().px(16.0).py(12.0).child(text(message).font(ty::LABEL).color(c.ink_muted))
}

fn header_of(s: &State, tab: BottomTab) -> Option<El> {
    if matches!(tab, BottomTab::Autoroute) {
        return super::tools::autoroute_dock_header(s);
    }
    let count = match tab {
        BottomTab::Parts => s.parts_panel.as_ref().map(|panel| format!("{} parts", panel.total)),
        BottomTab::Search => s.search_pane.as_ref().map(|pane| format!("{} results", pane.rows.len())),
        BottomTab::NetInspector => s.net_inspector.as_ref().map(|inspector| format!("{} nets", inspector.rows.len())),
        BottomTab::Autoroute | BottomTab::Console | BottomTab::Plan | BottomTab::Agents => None,
    };
    count.map(|count| text(count).font(ty::FIGURE).color(s.theme.c.ink_muted).ml(crate::theme::step::S4))
}

fn body_of(s: &State, tab: BottomTab) -> El {
    let c = &s.theme.c;
    let body = match tab {
        BottomTab::Autoroute => super::tools::autoroute_dock_body(s).unwrap_or_else(|| note("No autoroute run yet. Choose Autoroute to route the board.", c)),
        BottomTab::Parts => super::parts_panel::view(s).unwrap_or_else(|| note("Open the parts panel to search LCEDA devices.", c)),
        BottomTab::Search => search_pane::view(s).unwrap_or_else(|| note("Nothing is being searched.", c)),
        BottomTab::NetInspector => net_inspector::view(s).unwrap_or_else(|| note("No net inspector is open.", c)),
        BottomTab::Console => console_body(s, c),
        BottomTab::Agents => crate::embed::agents_panel(s).unwrap_or_else(|| note("No agent has worked on this project yet.", c)),
        BottomTab::Plan => super::plan::panel::body(s).unwrap_or_else(|| note("This board has no routing plan.", c)),
    };
    col().key("bottom-dock-body").grow(1.0).min_h(0.0).w_full().min_w(0.0).child(body)
}

fn console_body(s: &State, c: &crate::theme::Colors) -> El {
    super::console::view(s).unwrap_or_else(|| note("No console is open.", c))
}

pub fn bottom(s: &State, frame: &Frame) -> Option<El> {
    if frame.dock <= 0.0 {
        return None;
    }
    let tabs = tabs_of(s.ui.view);
    if tabs.is_empty() {
        return None;
    }
    let tabs: Vec<BottomTab> = tabs.iter().copied().filter(|tab| *tab != BottomTab::Parts || s.parts_panel.is_some()).collect();
    let c = &s.theme.c;
    let layout = layout_of(s);
    let active = if tabs.contains(&layout.tab) { layout.tab } else { tabs[0] };
    let mut header = row().key("bottom-dock-header").h(space::HEADER_H).pl(16.0).pr(8.0).gap(crate::theme::step::S4 + crate::theme::step::HALF).items_center().border_sides([0.0, 0.0, 0.5, 0.0], c.rule);
    for tab in tabs.iter().copied() {
        let selected = tab == active;
        let mut item = super::chrome::pressable(row()
            .key(format!("bottom-tab-{}", tab.id()))
            .h(space::ROW_H)
            .gap(4.0)
            .items_center()
            .radius(crate::theme::radius::ROW), c)
            .cursor(Cursor::Pointer)
            .role("button")
            .label(tab.label())
            .on_press_tx(move |s: &mut State, tx| {
                let via = if tx.by_keys() { Via::Key } else { Via::Pointer };
                if selected && tab.on_demand() {
                    toggle(s, Side::Bottom, via);
                } else {
                    let layout = layout_mut(s);
                    layout.tab = tab;
                    layout.bottom = true;
                    reflect(s);
                    save(s);
                    tx.instant();
                }
            })
            .child(text(tab.label()).font(if selected { ty::BODY_STRONG } else { ty::BODY }).color(if selected { c.ink } else { c.ink_muted }));
        if selected && tab.on_demand() {
            item = item.child(icon(&rune_kit::glyphs::CLOSE, crate::theme::step::S2H).color(c.ink_muted).a11y_hidden());
        }
        header = header.child(item);
    }
    header = header.children(header_of(s, active)).child(spacer()).child(
        icon_button(c, "bottom-dock-hide".into(), &icons::PANEL_HIDE, space::ICON_BUTTON, false)
            .label("Hide bottom panel")
            .help("Hide bottom panel")
            .help_keys(s.keymap.caps(Action::ToggleBottomDock))
            .on_press_tx(|s: &mut State, tx| {
                let via = if tx.by_keys() { Via::Key } else { Via::Pointer };
                toggle(s, Side::Bottom, via);
            }),
    );
    Some(
        el()
            .key("bottom-dock")
            .pin(Some(frame.sidebar), None, Some(frame.inspector), Some(frame.rail))
            .h(frame.dock)
            .fill(c.panel)
            .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
            .on_key(|s: &mut State, ev: &rune::KeyEvent, tx: &mut Tx| {
                if ev.key == Key::Escape && let Some(canvas) = super::canvas_key(s) {
                    tx.focus(canvas, tx.focus_visible());
                    true
                } else {
                    false
                }
            })
            .child(col().key("bottom-dock-column").h_full().w_full().min_w(0.0).child(header).child(body_of(s, active))),
    )
}
