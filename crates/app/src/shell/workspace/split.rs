use kelvin_engine::kiid::Kiid;
use rune::{Cursor, Drag, El, Key, KeyEvent, Phase, PointerEvent, Tx, el, row};

mod chrome;

pub use chrome::pane_top;
use super::split_memory::save;
use super::super::dock;
use super::super::feedback::Kind;
use super::super::frame::Frame;
use super::super::open::Opening;
use super::super::{SHEET, State, View, stage, tools, viewer3d};
use crate::theme::{motion, radius, size, space, stroke};

pub const DIVIDER: f32 = 9.0;
pub const MIN_HALF: f32 = 320.0;
pub const SPLITTABLE: [View; 3] = [View::Schematic, View::Board, View::Board3d];
const NARROWEST: f32 = 0.18;
const NUDGE: f32 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Split {
    pub on: bool,
    pub left: View,
    pub right: View,
    pub share: f32,
    pub full: Option<View>,
    pub linked: bool,
    pub missing: Option<(View, Kiid)>,
}

impl Default for Split {
    fn default() -> Split {
        Split { on: false, left: View::Schematic, right: View::Board, share: 0.5, full: None, linked: true, missing: None }
    }
}

impl Split {
    pub fn open(focused: View, partner: View) -> Split {
        let rank = |view| SPLITTABLE.iter().position(|v| *v == view);
        let (left, right) = if rank(focused) <= rank(partner) { (focused, partner) } else { (partner, focused) };
        Split { on: true, left, right, ..Split::default() }
    }

    pub fn holds(&self, view: View) -> bool {
        self.left == view || self.right == view
    }

    fn other(&self, view: View) -> View {
        if self.left == view { self.right } else { self.left }
    }
}

fn split(s: &State) -> Split {
    *s.split
}

pub fn available(s: &State, view: View) -> bool {
    matches!(s.opening, Opening::Ready)
        && match view {
            View::Board | View::Board3d => s.board_drawn(),
            View::Schematic => s.sheets.is_some(),
            View::Gerber | View::Footprint | View::Symbol => false,
        }
}

pub fn possible(s: &State) -> bool {
    SPLITTABLE.iter().filter(|view| available(s, **view)).count() >= 2
}

pub fn active(s: &State) -> bool {
    let split = split(s);
    split.on && split.holds(s.ui.view) && available(s, split.left) && available(s, split.right) && wide_enough(s)
}

fn wide_enough(s: &State) -> bool {
    Frame::of(s, s.ui.window_size).free()[2] >= 2.0 * MIN_HALF + DIVIDER
}

pub fn stored_both(s: &State) -> bool {
    let split = split(s);
    split.on && split.full.is_none() && split.holds(s.ui.view) && available(s, split.left) && available(s, split.right)
}

pub fn showing_both(s: &State) -> bool {
    active(s) && split(s).full.is_none()
}

pub fn shows(s: &State, view: View) -> bool {
    s.ui.view == view || (showing_both(s) && split(s).holds(view))
}

pub fn halves([x, y, width, height]: [f32; 4], share: f32) -> [[f32; 4]; 2] {
    let room = (width - DIVIDER).max(0.0);
    let least = MIN_HALF.min(room / 2.0);
    let left = (room * share).round().clamp(least.ceil(), (room - least).floor().max(least.ceil()));
    [[x, y, left, height], [x + left + DIVIDER, y, room - left, height]]
}

pub fn rects(s: &State, free: [f32; 4]) -> Vec<(View, [f32; 4])> {
    if !showing_both(s) {
        return vec![(s.ui.view, free)];
    }
    let split = split(s);
    let [left, right] = halves(free, split.share);
    vec![(split.left, left), (split.right, right)]
}

pub fn settle(s: &mut State) {
    sized(s, true);
}

pub fn pane_viewports(s: &mut State) {
    sized(s, false);
}

fn sized(s: &mut State, refit: bool) {
    let free = Frame::of(s, s.ui.window_size).free();
    for (view, [_, _, width, height]) in rects(s, free) {
        if view != View::Board3d && width > 0.0 && height > 0.0 {
            s.canvases[view.canvas()].set_viewport([f64::from(width), f64::from(height)]);
            if refit && s.canvases[view.canvas()].fitted {
                s.fit(view, false);
            }
        }
    }
}

fn open_pair(s: &mut State, focused: View, partner: View) {
    let was_on = split(s).on;
    let mut pair = Split::open(focused, partner);
    if s.split.left == pair.right && s.split.right == pair.left {
        std::mem::swap(&mut pair.left, &mut pair.right);
    }
    *s.split = Split { share: split(s).share, linked: split(s).linked, ..pair };
    s.set_view(focused);
    if !was_on {
        dock::seed_split_layout(s);
    }
    if s.split.holds(View::Board3d) {
        s.start_3d_build(false);
    }
    save(s);
    settle(s);
    s.catch_up_sheet_emphasis();
}

fn close(s: &mut State) {
    s.split.on = false;
    s.split.missing = None;
    save(s);
    view_changed(s);
}

fn partner_of(s: &State, focused: View) -> View {
    let remembered = split(s);
    if remembered.holds(focused) && available(s, remembered.other(focused)) {
        return remembered.other(focused);
    }
    match focused {
        View::Board if available(s, View::Schematic) => View::Schematic,
        View::Board => View::Board3d,
        _ => View::Board,
    }
}

fn refuse(s: &mut State, title: &str) {
    let why = if s.engine.is_none() {
        "Open a project with a board."
    } else if !s.board_drawn() {
        "This project has no board."
    } else {
        "This project has no schematic."
    };
    s.say(Kind::Refusal { near: None }, title, why);
}

pub fn toggle(s: &mut State) {
    if split(s).on && split(s).holds(s.ui.view) {
        return close(s);
    }
    if !possible(s) {
        return refuse(s, "Split view needs two editors");
    }
    let focused = if available(s, s.ui.view) { s.ui.view } else { View::Board };
    let partner = partner_of(s, focused);
    open_pair(s, focused, partner);
    if !wide_enough(s) {
        s.say(Kind::Info, "The window is too narrow for two editors", "Make the window wider.");
    }
}

fn toggle_pair(s: &mut State, focused: View, partner: View, title: &str) {
    let split = split(s);
    if active(s) && split.holds(focused) && split.holds(partner) {
        return close(s);
    }
    if !(available(s, focused) && available(s, partner)) {
        return refuse(s, title);
    }
    open_pair(s, focused, partner);
}

pub fn toggle_model(s: &mut State) {
    toggle_pair(s, View::Board, View::Board3d, "Split view with 3D needs a board");
}

pub fn toggle_schematic_model(s: &mut State) {
    toggle_pair(s, View::Schematic, View::Board3d, "This split needs a schematic and a board");
}

pub fn close_split(s: &mut State) {
    if split(s).on {
        close(s);
    }
}

pub fn split_with(s: &mut State, partner: View) {
    if !available(s, partner) {
        return refuse(s, "Split view needs two editors");
    }
    let focused = if available(s, s.ui.view) {
        s.ui.view
    } else if partner == View::Board && available(s, View::Schematic) {
        View::Schematic
    } else if partner == View::Board {
        View::Board3d
    } else {
        View::Board
    };
    if focused == partner {
        return;
    }
    let current = split(s);
    if current.on && current.holds(focused) && current.holds(partner) {
        return close(s);
    }
    if current.on && current.holds(focused) {
        let replaced = current.other(focused);
        if current.left == focused {
            s.split.right = partner;
        } else {
            s.split.left = partner;
        }
        if s.split.full == Some(replaced) {
            s.split.full = Some(partner);
        }
        if partner == View::Board3d {
            s.start_3d_build(false);
        }
        save(s);
        settle(s);
        s.catch_up_sheet_emphasis();
        return;
    }
    open_pair(s, focused, partner);
}

pub fn swap(s: &mut State) {
    if !active(s) {
        return;
    }
    let split = &mut *s.split;
    std::mem::swap(&mut split.left, &mut split.right);
    split.share = 1.0 - split.share;
    save(s);
    settle(s);
}

pub fn build_model(s: &mut State) -> bool {
    if !(showing_both(s) && split(s).holds(View::Board3d)) || s.viewer3d.built.is_some() || s.viewer3d.failed.is_some() || s.viewer3d.building() {
        return false;
    }
    s.start_3d_build(false);
    s.viewer3d.building()
}

pub fn full_width(s: &mut State) {
    if !active(s) {
        return toggle(s);
    }
    let view = s.ui.view;
    s.split.full = if s.split.full == Some(view) { None } else { Some(view) };
    view_changed(s);
    s.catch_up_sheet_emphasis();
}

pub fn view_changed(s: &mut State) {
    dock::reflect(s);
    settle(s);
}

pub fn refocused(s: &mut State) {
    dock::reflect(s);
    if showing_both(s) {
        pane_viewports(s);
    } else {
        settle(s);
    }
}

pub fn on_view_chosen(s: &mut State, view: View) {
    let split = split(s);
    if !split.on || !SPLITTABLE.contains(&view) {
        return;
    }
    if split.holds(view) {
        follow(s);
    } else {
        if !active(s) {
            s.split.on = false;
            save(s);
            return;
        }
        if !available(s, view) {
            return;
        }
        let focused = s.ui.view;
        if split.left == focused {
            s.split.left = view;
        } else {
            s.split.right = view;
        }
        save(s);
    }
    if split.full.is_some() {
        s.split.full = Some(view);
    }
}

pub fn focus(s: &mut State, view: View) {
    if s.ui.view != view && active(s) && split(s).holds(view) {
        s.set_view(view);
    }
}

fn index_view(index: usize) -> View {
    if index == SHEET { View::Schematic } else { View::Board }
}

pub fn primary_at<const INDEX: usize>(s: &mut State, d: &Drag, tx: &mut Tx) {
    if d.phase == Phase::Down {
        focus(s, index_view(INDEX));
    }
    if s.ui.view == index_view(INDEX) {
        if d.phase == Phase::Up && !d.cancelled() && d.dx.hypot(d.dy) <= tools::select::DRAG_SLOP {
            crate::embed::clicked(s, [d.x, d.y]);
        }
        tools::primary(s, d, tx);
    }
}

pub fn secondary_at(s: &mut State, index: usize, e: PointerEvent, tx: &mut Tx) {
    focus(s, index_view(index));
    tools::secondary(s, e, tx);
}

pub fn takes_pointer(s: &State, index: usize) -> bool {
    !active(s) || s.ui.view == index_view(index)
}

fn pane(s: &State, view: View, width: Option<f32>) -> El {
    let focused = s.ui.view == view;
    let both = showing_both(s);
    let content = match view {
        View::Board3d if focused => viewer3d::stage(s),
        View::Board3d => viewer3d::pane(s),
        _ => stage::slot(s, view.canvas()).secondary_on_down(stage::menu_on_press(s)),
    };
    let body = el().key(format!("pane-{}", view.name())).h_full().clip_rounded(0.0).role("group").label(format!("{} view", chrome::pane_name(view))).child(content);
    let body = match width {
        Some(width) => body.w(width),
        None => body.grow(1.0).min_w(0.0),
    };
    let body = if focused && view != View::Board3d { body.children(stage::canvas_overlays(s, true)) } else { body };
    let body = if view == View::Board3d { body.on_press(|s: &mut State| focus(s, View::Board3d)) } else { body };
    let body = body.children((focused && both).then(|| active_mark(s)));
    let body = body.children(both.then(|| chrome::head(s, view)));
    let body = body.children((both && view == split(s).left).then(|| chrome::link_toggle(s)));
    let body = body.children(chrome::notice(s, view));
    let sync = (view == View::Board).then(|| super::sync::view(s)).flatten().map(|badge| {
        let room = rune::memo::layout_size(&format!("pane-{}", View::Board.name())).map_or(size::POPOVER_W, |[width, _]| (width - space::EDGE * 2.0).min(size::POPOVER_W));
        badge.max_w(room)
    });
    body.children(sync.map(|badge| row().key("sync-row").pin(Some(space::EDGE), Some(pane_top(s)), Some(space::EDGE), None).justify_center().child(badge)))
}

fn active_mark(s: &State) -> El {
    el().key("pane-active")
        .pin(Some(0.0), Some(0.0), Some(0.0), None)
        .h(size::PANE_MARK)
        .fill(s.theme.c.accent)
        .transition(motion::at_once())
        .a11y_hidden()
}

fn resize(s: &mut State, share: f32) {
    let total = Frame::of(s, s.ui.window_size).free()[2] - DIVIDER;
    let least = NARROWEST.max(MIN_HALF / total.max(1.0)).min(0.5);
    s.split.share = share.clamp(least, 1.0 - least);
    settle(s);
}

fn divider_key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.mods.cmd || event.mods.ctrl || event.mods.alt {
        return false;
    }
    let share = s.split.share;
    let next = match &event.key {
        Key::Left => share - NUDGE,
        Key::Right => share + NUDGE,
        Key::Enter => 0.5,
        Key::Text(text) if text == " " => 0.5,
        _ => return false,
    };
    resize(s, next);
    save(s);
    tx.instant();
    true
}

fn divider(s: &State) -> El {
    let c = &s.theme.c;
    let line = || el().w(stroke::HAIRLINE).grow(1.0).fill(c.rule);
    let grip = el().key("split-grip").size(size::GRIP_W, size::GRIP_H).radius(radius::FULL).fill(c.ink_muted);
    let lit = el().key("split-lit").pin(Some((DIVIDER - size::PANE_MARK) / 2.0), Some(0.0), None, Some(0.0)).w(size::PANE_MARK).fill(c.accent).group_opacity(0.0, 1.0).a11y_hidden();
    let total = Frame::of(s, s.ui.window_size).free()[2] - DIVIDER;
    rune::col().key("split-divider")
        .w(DIVIDER)
        .h_full()
        .items_center()
        .gap(space::STRIP_GAP)
        .role("separator")
        .label("Split divider")
        .help("Drag or use the arrow keys to resize; double-click or press Enter to share evenly")
        .cursor(Cursor::ResizeColumn)
        .focusable(true)
        .tab_index(5)
        .focus_ring(2.0, 0.0, c.accent)
        .preserve_focus_on_press(true)
        .on_key(divider_key)
        .hover_group()
        .hover(c.hover)
        .press(c.pressed)
        .motion(motion::FAST)
        .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| {
            tx.instant();
            if total <= 0.0 {
                return;
            }
            if d.phase == Phase::Down {
                d.data = s.split.share * total;
                if d.clicks == 2 {
                    resize(s, 0.5);
                    d.data = 0.5 * total;
                    return;
                }
            }
            resize(s, (d.data + d.dx) / total);
            if d.phase == Phase::Up {
                save(s);
            }
        })
        .child(lit)
        .child(line())
        .child(grip)
        .child(line())
}

pub fn view(s: &State, frame: &Frame) -> El {
    let split = split(s);
    let both = row().key("split").w_full().h_full();
    if let Some(view) = split.full {
        return both.child(pane(s, view, None));
    }
    let free = frame.free();
    let [[_, _, left, _], _] = halves(free, split.share);
    both.child(pane(s, split.left, Some(left))).child(divider(s)).child(pane(s, split.right, None))
}

pub fn toggle_link(s: &mut State) {
    let selection = s.shown_selection().into_iter().collect();
    s.split.linked = !s.split.linked;
    s.set_selection(selection);
    s.split.missing = None;
    save(s);
    if s.split.linked {
        s.probe_other = true;
        follow(s);
    }
}

pub fn follow(s: &mut State) -> bool {
    let split = split(s);
    if !s.probe_other || !showing_both(s) {
        return false;
    }
    s.probe_other = false;
    s.split.missing = None;
    if !split.linked || !s.cross_probing().cross_probing_on_selection {
        return false;
    }
    let other = split.other(s.ui.view);
    if other == View::Board3d {
        return true;
    }
    let receiver = if other == View::Board { &s.ui.pcbnew.base.params } else { &s.ui.eeschema.base.params };
    let (center, zoom) = (receiver.cross_probing_center_on_items, receiver.cross_probing_zoom_to_fit);
    let flash = receiver.cross_probing_flash_selection;
    if other == View::Schematic {
        s.go_to_selected_sheet();
    }
    match s.selection_bounds_in(other) {
        Some((lo, hi)) => {
            if flash {
                s.flash_selection(Some(other));
            }
            if center {
                s.probe_in(other, lo, hi, false, zoom);
            }
        }
        None => s.split.missing = s.missing_counterpart(other),
    }
    true
}
