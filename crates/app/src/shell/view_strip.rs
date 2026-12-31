use rune::{Color, El, Icon, col, el, row};

use super::chrome::{action_button, disabled_with, labeled_tool_button, menu_chevron, pill, tool_button, toolbar_button, underlined};
use super::keymap::Action;
use super::palette::{menu, menubar, reason_for_action};
use super::toolbar_config::{self, Slot, ToolbarEditor};
use super::{State, View, frame, hud, icons};
use crate::theme::{radius, space, step};

pub type Group = &'static [Action];

fn fit_slots(s: &State, mut slots: Vec<Slot>, room: f32) -> (Vec<Slot>, Vec<Action>) {
    let button = toolbar_button(s).max(space::ICON_BUTTON) + space::STRIP_GAP;
    let width = |slot: &Slot| match slot {
        Slot::Action(_) => button,
        Slot::Gap => 9.0,
        Slot::Spacer(w) => (*w).max(0) as f32 + 2.0,
    };
    if slots.iter().map(width).sum::<f32>() <= room {
        return (slots, Vec::new());
    }
    let mut remaining = room - button;
    let cut = slots.iter().position(|slot| {
        remaining -= width(slot);
        remaining < 0.0
    }).unwrap_or(slots.len());
    let hidden = slots.drain(cut..).filter_map(|slot| match slot { Slot::Action(action) => Some(action), _ => None }).collect();
    while matches!(slots.last(), Some(Slot::Gap | Slot::Spacer(_))) {
        slots.pop();
    }
    (slots, hidden)
}

pub fn buttons(s: &State, key: &'static str, editor: ToolbarEditor, room: f32, glyph: &dyn Fn(Action) -> Option<&'static Icon>, running: &dyn Fn(Action) -> bool, mark: &dyn Fn(Action) -> Option<Color>) -> (Vec<El>, Vec<Action>) {
    let c = &s.theme.c;
    let size = toolbar_button(s);
    let mut items = Vec::new();
    let (slots, hidden) = fit_slots(s, toolbar_config::slots(s, editor), room);
    for (i, slot) in slots.into_iter().enumerate() {
        match slot {
            Slot::Gap => items.push(el().key(format!("{key}-gap-{i}")).w(1.0).h(16.0).mx(3.0).fill(c.edge)),
            Slot::Spacer(width) => items.push(el().key(format!("{key}-space-{i}")).w(width.max(0) as f32).h(1.0)),
            Slot::Action(action) => {
                let binding = s.keymap.binding(action);
                let name = &binding.name;
                let off = reason_for_action(s, action);
                let mut button = underlined(action_button(c, format!("{key}-{}", binding.id), glyph(action), &name, size, running(action)), mark(action).unwrap_or(Color::TRANSPARENT), running(action) && mark(action).is_some()).label(name.clone());
                button = match off {
                    Some(reason) => disabled_with(button, Some(reason)),
                    None => button.help(name).help_keys(s.keymap.caps(action)).on_press(move |s: &mut State| s.run(action)),
                };
                items.push(button);
            }
        }
    }
    (items, hidden)
}

fn strip(s: &State, width: f32, key: &'static str, editor: ToolbarEditor, glyph: fn(Action) -> Option<&'static Icon>) -> El {
    let size = toolbar_button(s);
    let running = |action| menubar::checked(s, action) == Some(true);
    let (mut items, hidden) = buttons(s, key, editor, width - 16.0, &glyph, &running, &|_| None);
    if !hidden.is_empty() {
        const MORE: &str = "viewer-tools-more";
        let open = s.palette.menu.as_ref().is_some_and(|menu| menu.anchor == Some(MORE));
        items.push(super::chrome::tool_button(&s.theme.c, MORE.into(), &super::icons::MORE, size, open)
            .label("More tools").help("More tools")
            .on_press(move |s: &mut State| super::palette::menu::toggle_flyout_after(s, MORE, &hidden, &[])));
    }
    pill(&s.theme.c).key(key).px(4.0).gap(2.0).children(items)
}

pub fn row_of(s: &State, frame: &frame::Frame, key: &'static str, editor: ToolbarEditor, glyph: fn(Action) -> Option<&'static Icon>) -> El {
    let width = frame.focus_rect(s)[2];
    frame.pin_in_focus(s, row().key(format!("{key}-row")).justify_center().child(strip(s, width, key, editor, glyph)), None, Some(0.0), Some(frame::PALETTE_BOTTOM), Some(0.0))
}

const CHEVRON_W: f32 = space::ICON_BUTTON;
const SEPARATOR: f32 = 9.0;
const SLOT: f32 = space::STRIP_GAP;
const PADDING: f32 = 2.0 * step::S1;
const CORNER_W: f32 = 120.0;
const COMPACT_W: f32 = 80.0;
const CORNER_GAP: f32 = 8.0;
const MIN_PALETTE_W: f32 = 340.0;
const WIDE_PALETTE_W: f32 = 480.0;
const MONO_W: f32 = 7.2;
const BREADCRUMB_W: f32 = 420.0;

#[derive(Clone, Copy)]
pub(super) struct Tool {
    pub key: &'static str,
    pub anchor: &'static str,
    pub name: &'static str,
    pub glyph: &'static Icon,
    pub label: Option<&'static str>,
    pub main: Option<Action>,
    pub menu: &'static [Action],
}

impl Tool {
    fn split(&self) -> bool {
        self.menu.len() > 1
    }

    fn face_width(&self, size: f32) -> f32 {
        match self.label {
            Some(_) if self.split() => 70.0,
            Some(_) => 88.0,
            None => size,
        }
    }

    fn holds(&self, action: Action) -> bool {
        self.main == Some(action) || self.menu.contains(&action)
    }
}

pub(super) enum Entry {
    Tool(Tool),
    Action(Action),
    Gap,
    Spacer(i32),
}

impl Entry {
    fn width(&self, size: f32) -> f32 {
        match self {
            Entry::Tool(tool) => SLOT + tool.face_width(size) + if tool.split() { CHEVRON_W } else { 0.0 },
            Entry::Action(_) => SLOT + size,
            Entry::Gap => SEPARATOR,
            Entry::Spacer(width) => SLOT + (*width).max(0) as f32,
        }
    }

    fn actions(&self) -> Vec<Action> {
        match self {
            Entry::Tool(tool) => tool.main.into_iter().chain(tool.menu.iter().copied()).collect(),
            Entry::Action(action) => vec![*action],
            Entry::Gap | Entry::Spacer(_) => Vec::new(),
        }
    }
}

pub(super) fn flat_entries(s: &State, editor: ToolbarEditor) -> Vec<Entry> {
    toolbar_config::slots(s, editor)
        .into_iter()
        .map(|slot| match slot {
            Slot::Gap => Entry::Gap,
            Slot::Spacer(width) => Entry::Spacer(width),
            Slot::Action(action) => Entry::Action(action),
        })
        .collect()
}

fn fit_entries(entries: Vec<Entry>, size: f32, mut room: f32) -> (Vec<Entry>, Vec<Entry>) {
    let cut = entries.iter().position(|entry| {
        room -= entry.width(size);
        room < 0.0
    });
    let mut shown = entries;
    let Some(cut) = cut else { return (shown, Vec::new()) };
    let hidden = shown.split_off(cut);
    while matches!(shown.last(), Some(Entry::Gap | Entry::Spacer(_))) {
        shown.pop();
    }
    (shown, hidden)
}

pub(super) struct Palette<'a> {
    pub key: &'static str,
    pub prefix: &'static str,
    pub more: &'static str,
    pub flyout: &'static [(&'static str, &'static [&'static str])],
    pub running: Option<Action>,
    pub underline: Color,
    pub creating: fn(Action) -> bool,
    pub glyph: &'a dyn Fn(Action) -> Option<&'static Icon>,
}

pub(super) struct Extras {
    pub select: El,
    pub plugins: Vec<(usize, String, El)>,
    pub agent: Option<El>,
}

fn separator(s: &State, key: String) -> El {
    el().key(key).w(1.0).h(space::DIVIDER_H).mx(space::DIVIDER_MARGIN).fill(s.theme.c.edge)
}

fn tool_group(s: &State, spec: &Palette, tool: Tool, size: f32) -> El {
    let c = &s.theme.c;
    let running = spec.running;
    let on = running.is_some_and(|action| tool.holds(action));
    let open = s.palette.menu.as_ref().is_some_and(|menu| menu.anchor == Some(tool.anchor));
    let name = tool.main.map_or_else(|| s.tr(tool.name).to_owned(), |action| s.action_name(action));
    let main = match tool.label {
        Some(label) => labeled_tool_button(c, tool.key.to_owned(), tool.glyph, s.tr(label), tool.face_width(size), on && !open),
        None => tool_button(c, tool.key.to_owned(), tool.glyph, size, on && !open),
    };
    let underline = on && running.is_some_and(spec.creating);
    let main = underlined(main, spec.underline, underline).label(&name).help(&name);
    let main = match tool.main {
        Some(action) => main.help_keys(s.keymap.caps(action)).on_press(move |s: &mut State| s.run(action)),
        None => main.on_press(move |s: &mut State| menu::toggle_tools(s, tool.anchor, tool.menu, running)),
    };
    let main = if tool.split() { main.on_secondary_press(move |s: &mut State, _, _| menu::toggle_tools(s, tool.anchor, tool.menu, running)) } else { main };
    let chevron = tool.split().then(|| {
        menu_chevron(c, format!("{}-menu", tool.key), CHEVRON_W, open)
            .label(format!("{name} options"))
            .help(format!("{name} options"))
            .on_press(move |s: &mut State| menu::toggle_tools(s, tool.anchor, tool.menu, running))
    });
    let face = row().items_center().radius(radius::BUTTON).child(main).children(chevron);
    let face = if open { face.fill(c.selected_wash) } else { face };
    row().key(tool.anchor).h(space::CONTROL).items_center().child(face)
}

fn action_tool(s: &State, spec: &Palette, action: Action, size: f32) -> El {
    let c = &s.theme.c;
    let name = &s.keymap.binding(action).name;
    let shown = s.action_name(action);
    let on = spec.running == Some(action);
    underlined(action_button(c, format!("{}-{name}", spec.prefix), (spec.glyph)(action), &shown, size, on), spec.underline, on && (spec.creating)(action))
        .label(&shown)
        .help(shown)
        .help_keys(s.keymap.caps(action))
        .on_press(move |s: &mut State| s.run(action))
}

fn inspection(s: &State, spec: &Palette, extras: Extras, room: f32) -> El {
    let c = &s.theme.c;
    let size = toolbar_button(s).max(space::ICON_BUTTON);
    let board = matches!(s.ui.view, View::Board | View::Footprint);
    let find = s.ui.view != View::Footprint;
    let fixed = PADDING + 2.0 * SEPARATOR + (2.0 + if extras.agent.is_some() { 1.0 } else { 0.0 }) * (size + SLOT);
    let label = fixed + if board && find { 172.0 } else { 96.0 } <= room;
    let button = |action, key: &str, name: &'static str, glyph, width| {
        let active = spec.running == Some(action);
        let key = format!("{}-{key}", spec.prefix);
        let button = if label && width > 0.0 {
            labeled_tool_button(c, key, glyph, name, width, active)
        } else {
            tool_button(c, key, glyph, size, active)
        };
        button.label(name).help(name).help_keys(s.keymap.caps(action)).on_press(move |s: &mut State| s.run(action))
    };
    let mut items = vec![extras.select, separator(s, format!("{}-gap-select", spec.key))];
    if find {
        items.push(button(Action::Find, "find", "Find", &rune_kit::glyphs::SEARCH, 68.0));
    }
    if board {
        items.push(button(Action::Measure, "measure", "Measure", &icons::RULER, 96.0));
    }
    items.push(button(Action::ZoomFit, "fit", "Zoom to fit", &icons::ZOOM_FIT, 0.0));
    if let Some(agent) = extras.agent {
        items.push(separator(s, format!("{}-gap-agent", spec.key)));
        items.push(agent);
    }
    pill(c).key(spec.key).px(step::S1).gap(SLOT).children(items)
}

pub(super) fn palette(s: &State, spec: &Palette, extras: Extras, entries: Vec<Entry>, room: f32) -> El {
    if s.view_only() {
        return inspection(s, spec, extras, room);
    }
    let c = &s.theme.c;
    let size = toolbar_button(s).max(space::ICON_BUTTON);
    let agent_w = if extras.agent.is_some() { SEPARATOR + size + SLOT } else { 0.0 };
    let fixed = PADDING + (size + SLOT) + SEPARATOR + SEPARATOR + (size + SLOT) + agent_w;
    let room = room - fixed;
    let (shown, hidden) = fit_entries(entries, size, room);
    let used: f32 = shown.iter().map(|entry| entry.width(size)).sum();
    let plugin_room = if hidden.is_empty() && !extras.plugins.is_empty() { ((room - used - SEPARATOR) / (size + SLOT)).floor().max(0.0) as usize } else { 0 };
    let mut items: Vec<El> = vec![extras.select];
    if !matches!(shown.first(), Some(Entry::Gap)) {
        items.push(separator(s, format!("{}-gap-select", spec.key)));
    }
    for (i, entry) in shown.into_iter().enumerate() {
        items.push(match entry {
            Entry::Gap => separator(s, format!("{}-gap-{i}", spec.key)),
            Entry::Spacer(width) => el().key(format!("{}-space-{i}", spec.key)).w(width.max(0) as f32).h(1.0),
            Entry::Action(action) => action_tool(s, spec, action, size),
            Entry::Tool(tool) => tool_group(s, spec, tool, size),
        });
    }
    let mut overflow: Vec<(usize, String)> = Vec::new();
    if !extras.plugins.is_empty() {
        if plugin_room > 0 {
            items.push(separator(s, format!("{}-gap-plugins", spec.key)));
        }
        for (position, (index, name, button)) in extras.plugins.into_iter().enumerate() {
            if position < plugin_room {
                items.push(button);
            } else {
                overflow.push((index, name));
            }
        }
    }
    let mut hidden_actions: Vec<Action> = Vec::new();
    for action in hidden.iter().flat_map(Entry::actions) {
        if !hidden_actions.contains(&action) {
            hidden_actions.push(action);
        }
    }
    let running = spec.running;
    let hidden_running = running.is_some_and(|action| hidden_actions.contains(&action));
    let open = s.palette.menu.as_ref().is_some_and(|menu| menu.anchor == Some(spec.more));
    let (anchor, flyout) = (spec.more, spec.flyout);
    let toggle = move |s: &mut State| menu::toggle_more(s, anchor, &hidden_actions, running, flyout, &overflow);
    items.push(separator(s, format!("{}-gap-more", spec.key)));
    items.push(tool_button(c, spec.more.to_owned(), &icons::MORE, size, open || hidden_running).label("More tools").help("More tools").on_press(toggle.clone()).on_secondary_press(move |s: &mut State, _, _| toggle(s)));
    if let Some(agent) = extras.agent {
        items.push(separator(s, format!("{}-gap-agent", spec.key)));
        items.push(agent);
    }
    pill(c).key(spec.key).px(step::S1).gap(SLOT).children(items)
}

pub(super) fn bottom_row(s: &State, frame: &frame::Frame, key: &'static str, strip: El, breadcrumb: Option<El>) -> El {
    let c = &s.theme.c;
    let stack = col()
        .key(format!("{key}-stack"))
        .items_center()
        .gap(space::BUTTON_GAP)
        .children(breadcrumb.map(|bar| bar.max_w(BREADCRUMB_W).radius(radius::PANEL).border(0.5, c.edge)))
        .child(row().key(key).justify_center().child(strip));
    frame.pin_in_focus(s, stack, None, Some(0.0), Some(frame::PALETTE_BOTTOM), Some(0.0))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Corners {
    Menu,
    Stacked,
    Compact,
    Full,
    Cursor,
}

fn cursor_w(s: &State) -> f32 {
    hud::cursor_sizing(s).chars().count() as f32 * MONO_W
}

pub(super) fn corners_for(s: &State, focus_w: f32) -> Corners {
    let beside = |reserve: f32| focus_w - 2.0 * (space::EDGE + reserve + CORNER_GAP);
    if super::agentbar::occupies_palette(s) && beside(CORNER_W) < super::agentbar::WIDTH {
        Corners::Menu
    } else if beside(CORNER_W + CORNER_GAP + cursor_w(s)) >= WIDE_PALETTE_W {
        Corners::Cursor
    } else if beside(CORNER_W) >= MIN_PALETTE_W {
        Corners::Full
    } else if beside(COMPACT_W) >= 240.0 {
        Corners::Compact
    } else {
        Corners::Stacked
    }
}

pub(super) fn corners_shown(s: &State, frame: &frame::Frame) -> bool {
    frame.rail <= 0.0 && matches!(s.ui.view, View::Board | View::Schematic) && !s.manager.shown && !s.bom_shown()
}

pub(super) fn palette_room(s: &State, frame: &frame::Frame) -> f32 {
    let focus_w = frame.focus_rect(s)[2];
    let reserve = if corners_shown(s, frame) {
        match corners_for(s, focus_w) {
            Corners::Menu => 32.0 + CORNER_GAP,
            Corners::Stacked => 0.0,
            Corners::Compact => COMPACT_W + CORNER_GAP,
            Corners::Full => CORNER_W + CORNER_GAP,
            Corners::Cursor => CORNER_W + cursor_w(s) + 2.0 * CORNER_GAP,
        }
    } else {
        0.0
    };
    (focus_w - 2.0 * (space::EDGE + reserve)).max(0.0)
}
