use kelvin_engine::pcb::expr::item::ItemId;
use rune::{Cursor, El, Key, KeyEvent, TextEdit, Tx, col, el, icon, row, text, text_input};

use super::{Menu, Pick, Row, SHEETS, action_item, first_item, pick, place_popup, selection_rect, width};
use crate::shell::chrome::{Cut, caps, scrolled};
use crate::shell::palette::{fuzzy_score, prepared};
use crate::shell::{State, View, tools};
use crate::theme::{motion, radius, space, text as ty};

const INPUT: &str = "part-actions-query";
const LIST: &str = "part-actions-list";
const MORE: &str = "More actions…";

#[derive(Default)]
pub(crate) struct Search {
    edit: TextEdit,
    index: usize,
    rows: Vec<Command>,
    results: Vec<usize>,
    width: f32,
}

struct Command {
    label: String,
    aliases: String,
    group: &'static str,
    keys: Vec<String>,
    pick: Pick,
    disabled: Option<&'static str>,
}

pub(super) fn compact(s: &State) -> Option<Vec<Row>> {
    if !matches!(s.ui.view, View::Board | View::Schematic) || s.tour.is_some() || s.tools.active.is_some() || s.tools.select.picking() {
        return None;
    }
    let objects = s.shown_selection();
    let multiple = objects.len() > 1 && tools::inplace::values_available(s);
    let sheet = s.ui.view == View::Schematic;
    let locked = match objects.as_slice() {
        [_, _, ..] if multiple => false,
        [id] if sheet => {
            let screen = s.sheets.as_ref()?.screen(s.schematic()?);
            if !screen.items.iter().any(|item| matches!(item, kelvin_engine::sch::screen::SchItem::Symbol(symbol) if symbol.uuid == *id)) {
                return None;
            }
            false
        }
        [id] => {
            let ItemId::Footprint(f) = s.engine.as_ref()?.board_item(id)? else { return None };
            s.board()?.footprints.get(f as usize)?.locked
        }
        _ => return None,
    };
    let item = |name, title: &'static str| {
        let mut result = action_item(s, name, None)?;
        if let Row::Item { label, .. } = &mut result {
            *label = s.tr(title).to_owned();
        }
        Some(result)
    };
    let properties = item(if sheet { "eeschema.InteractiveEdit.properties" } else { "pcbnew.InteractiveEdit.properties" }, "Properties")?;
    if s.view_only() {
        use crate::shell::keymap::Action;
        let command = |action: Action, title: &'static str| {
            let target = super::Target::Command(action);
            Row::Item { label: s.tr(title).to_owned(), keys: s.keymap.caps(action), disabled: super::disabled(s, &target), pick: Pick::Run(target), checked: None }
        };
        let mut choices = vec![Row::Heading("View only"), properties, command(Action::Copy, "Copy")];
        if let Some((action, title)) = s.counterpart() {
            choices.push(command(action, title));
        }
        if !sheet {
            choices.push(command(Action::Measure, "Measure"));
        }
        choices.push(Row::Separator);
        choices.push(command(Action::ViewOnly, "Edit design"));
        return Some(choices);
    }
    let mut choices = if locked {

        vec![Row::Heading("Footprint locked"), item("pcbnew.EditorControl.unlock", "Unlock footprint")?, properties]
    } else {
        let mut choices = Vec::new();
        let mut align = None;
        if multiple {
            for entry in super::rows(s) {
                match entry {
                    Row::Item { pick: Pick::Run(super::Target::Command(crate::shell::keymap::Action::EditValues)), .. } => choices.push(entry),
                    Row::Submenu { title: "Align" | "Align/Distribute", .. } => align = Some(entry),
                    _ => {}
                }
            }
        }
        if sheet {
            choices.push(item("eeschema.InteractiveMove.drag", "Drag with wires")?);
            choices.push(item("eeschema.InteractiveMove.move", if multiple { "Move symbols only" } else { "Move symbol only" })?);
        } else {
            choices.push(item("pcbnew.InteractiveRouter.Drag45Degree", "Drag with tracks")?);
            choices.push(item("pcbnew.InteractiveMove.move", if multiple { "Move parts only" } else { "Move part only" })?);
        }
        choices.push(Row::Separator);
        choices.push(item(if sheet { "eeschema.InteractiveEdit.rotateCCW" } else { "pcbnew.InteractiveEdit.rotateCcw" }, "Rotate left")?);
        if !multiple {
            choices.push(if sheet { item("eeschema.InteractiveEdit.editValue", "Edit value")? } else { item("pcbnew.InteractiveEdit.flip", "Flip side")? });
            choices.push(properties);
        } else if let Some(align) = align {
            choices.push(align);
        }
        choices.push(item("common.Interactive.duplicate", "Duplicate")?);
        choices.push(item("common.Interactive.delete", "Delete")?);
        choices
    };
    choices.push(Row::Separator);
    choices.push(Row::Item { label: s.tr(MORE).to_owned(), keys: s.keymap.caps(crate::shell::keymap::Action::Palette), pick: Pick::MoreActions, checked: None, disabled: None });
    Some(choices)
}

pub(in crate::shell) fn open_for_selection(s: &mut State) -> bool {
    if !matches!(s.ui.view, View::Board | View::Schematic)
        || s.tools.active.is_some()
        || s.tour.is_some()
        || s.agents.pending.is_some()
        || !s.tools.select.at_rest()
        || s.shown_selection().is_empty()
    {
        return false;
    }
    let [x, y, w, h] = crate::shell::frame::Frame::of(s, s.ui.window_size).focus_rect(s);
    let rect = selection_rect(s).filter(|r| r[2] >= x && r[0] < x + w && r[3] >= y && r[1] < y + h);
    let at = rect.map_or([x + w / 2.0, y + h / 2.0], |r| [r[2].min(x + w), r[1].max(y)]);
    super::open(s, at);
    if let Some(menu) = &mut s.palette.menu {
        menu.clear = rect;
    }
    true
}

fn is_part(menu: &Menu) -> bool {
    matches!(menu.rows.last(), Some(Row::Item { pick: Pick::MoreActions, .. }))
}

pub(super) fn start(s: &mut State, seed: &str, tx: &mut Tx) {
    let mut search = Search { edit: TextEdit::new(seed), ..Search::default() };
    search.collect(super::rows(s), "");
    if let Some(menu) = &s.palette.menu {
        for row in &menu.rows {
            let Row::Item { label, pick: choice @ Pick::Run(_), .. } = row else { continue };
            if let Some(command) = search.rows.iter_mut().find(|c| c.pick == *choice) {
                command.label.clone_from(label);
            } else {
                search.collect([row.clone()], "");
            }
        }
    }
    search.reset();
    s.palette.action_search = Some(search);
    tx.focus_when_shown(INPUT, true);
    tx.instant();
}

pub(in crate::shell) fn type_to_find(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.palette.menu.as_ref().is_some_and(is_part) || s.palette.action_search.is_some() {
        return false;
    }
    if s.keymap.actions(ev, tx, s.area()).first() == Some(&crate::shell::keymap::Action::Palette) {
        start(s, "", tx);
        return true;
    }
    if let Key::Text(t) = &ev.key
        && !ev.mods.ctrl
        && !ev.mods.cmd
        && !ev.mods.alt
        && !ev.mods.logo
        && !t.trim().is_empty()
    {
        start(s, t, tx);
        return true;
    }
    false
}

impl Search {
    fn collect(&mut self, rows: impl IntoIterator<Item = Row>, group: &'static str) {
        for row in rows {
            self.width = self.width.max(width(std::slice::from_ref(&row)));
            match row {
                Row::Item { label, keys, pick, disabled, .. } => {
                    let aliases = if group.is_empty() { label.clone() } else { format!("{group} {label}") };
                    self.rows.push(Command { label, aliases, group, keys, pick, disabled });
                }
                Row::Submenu { title, rows } => self.collect(rows, title),
                _ => {}
            }
        }
    }

    fn result(&self, index: usize) -> Option<&Command> {
        self.results.get(index).map(|&i| &self.rows[i])
    }

    fn reset(&mut self) {
        let query = self.edit.text.trim();
        if query.is_empty() {
            self.results = (0..self.rows.len()).collect();
        } else {
            let q = prepared(query);
            let mut matches: Vec<_> = self.rows.iter().enumerate().filter_map(|(i, row)| {
                let score = fuzzy_score(&q, &row.label).max(fuzzy_score(&q, &row.aliases))?;
                Some((score, i))
            }).collect();
            matches.sort_by(|a, b| b.0.cmp(&a.0));
            self.results = matches.into_iter().map(|(_, i)| i).collect();
        }
        self.index = self.results.iter().position(|&i| self.rows[i].disabled.is_none()).unwrap_or(0);
    }
}

pub(in crate::shell) fn focus_first(s: &State, tx: &mut Tx) {
    if let Some(menu) = &s.palette.menu {
        tx.focus_when_shown(format!("{}-{}", SHEETS[0], first_item(&menu.rows)), true);
    }
}

fn key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(search) = &mut s.palette.action_search else { return false };
    if search.edit.is_composing() { return false; }
    match ev.key {
        Key::Down | Key::Up => {
            let count = search.results.len();
            let step = if ev.key == Key::Down { 1 } else { count.saturating_sub(1) };
            let next = (1..=count).map(|i| (search.index + i * step) % count).find(|&i| search.rows[search.results[i]].disabled.is_none());
            if let Some(index) = next {
                search.index = index;
                tx.scroll_into_view_in(LIST, format!("part-command-{index}"));
            }
        }
        Key::Enter => {
            if let Some(Command { pick: choice, disabled: None, .. }) = search.result(search.index) {
                let choice = choice.clone();
                pick(s, &choice, tx);
            }
        }
        Key::Escape => {
            s.palette.action_search = None;
            focus_first(s, tx);
        }
        _ => return false,
    }
    true
}

pub(super) fn view(s: &State, menu: &Menu, window: [f32; 2]) -> Option<El> {
    let search = s.palette.action_search.as_ref().filter(|_| is_part(menu))?;
    let c = &s.theme.c;
    let w = search.width.min((window[0] - 2.0 * space::EDGE).max(0.0));
    const FIELD: f32 = 34.0;
    const HEADER: f32 = FIELD + 8.5 + 2.0 * radius::SHEET_INSET;
    let avoid = menu.clear.or_else(|| selection_rect(s));
    let room = avoid.map_or(window[1], |rect| super::view_rows::popup_room(rect, w, window));
    let h = (search.rows.len() as f32 * space::ROW_H)
        .min(window[1] * 0.55)
        .min((room - HEADER).max(space::ROW_H * 3.0))
        .min((window[1] - 2.0 * space::EDGE - HEADER).max(space::ROW_H));
    let at = [menu.at[0], menu.at[1], menu.at[0], menu.at[1]];
    let [x, y] = place_popup(at, [w, h + HEADER], avoid, window);
    let mut field = text_input(&search.edit, ty::BODY)
        .key(INPUT)
        .label("Find an action")
        .color(c.ink)
        .single_line()
        .grow(1.0)
        .placeholder("Find an action", c.ink_muted)
        .caret(c.accent, c.text_selection)
        .on_edit(|s: &mut State| &mut s.palette.action_search.as_mut().expect("open action search").edit)
        .on_input_change(|s: &mut State, tx| {
            if let Some(search) = &mut s.palette.action_search {
                search.reset();
                tx.scroll_into_view_in(LIST, format!("part-command-{}", search.index));
            }
        })
        .on_input_key(key);
    if search.result(search.index).is_some_and(|row| row.disabled.is_none()) {
        field = field.active_descendant(format!("part-command-{}", search.index));
    }
    let mut list = scrolled(col().key(LIST).max_h(h)).w_full();
    if search.results.is_empty() {
        list = list.child(row().h(space::ROW_H).items_center().px(space::ROW_PAD).child(text("No matching action").font(ty::LABEL).color(c.ink_muted)));
    }
    let shared_group = search.result(0).is_some_and(|first| search.results.len() > 1 && search.results.iter().all(|&i| search.rows[i].group == first.group));
    for (i, &index) in search.results.iter().enumerate() {
        let Command { label, keys, pick: choice, disabled, group, .. } = &search.rows[index];
        let off = disabled.is_some();
        let mut line = row()
            .key(format!("part-command-{i}"))
            .role("menuitem")
            .label(if group.is_empty() { label.clone() } else { format!("{label}, {group}") })
            .h(space::ROW_H)
            .items_center()
            .px(space::ROW_PAD)
            .gap(8.0)
            .radius(radius::ROW)
            .disabled(off)
            .child(Cut::Tail.text(label).font(ty::LABEL).color(if off { c.disabled_ink } else { c.ink }).grow(1.0).min_w(0.0))
            .children((!group.is_empty() && !shared_group && keys.is_empty()).then(|| text(*group).font(ty::MICRO).color(c.ink_muted)))
            .child(caps(c, keys));
        if let Some(reason) = disabled {
            line = line.help(*reason);
        } else {
            let choice = choice.clone();
            if i == search.index {
                line = line.fill(c.active);
            }
            line = line.hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).on_press_tx(move |s: &mut State, tx| pick(s, &choice, tx));
        }
        list = list.child(line);
    }
    let panel = col()
        .key("part-actions")
        .w(w)
        .pin(Some(x), Some(y), None, None)
        .fill(c.raised)
        .radius(radius::SHEET)
        .padding(radius::SHEET_INSET)
        .border(0.5, c.edge)
        .shadow(12.0, 32.0, c.shadow)
        .role("dialog")
        .label(if s.ui.view == View::Schematic { "Symbol actions" } else { "Footprint actions" })
        .transition(motion::at_once())
        .child(row().h(FIELD).px(space::ROW_PAD).gap(8.0).items_center().child(icon(&rune_kit::glyphs::SEARCH, 14.0).color(c.ink_muted)).child(field))
        .child(el().h(0.5).fill(c.rule).my(4.0))
        .child(list);
    Some(panel)
}
