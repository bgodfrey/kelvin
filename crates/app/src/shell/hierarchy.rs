use rune::{Color, Cursor, El, col, el, icon, row, spacer, text};

use std::collections::HashSet;

use super::dock::files;
use super::layers_panel::tab_button;
use super::palette::menu::{Menu, Pick, Row};
use super::palette::Target;
use super::chrome::{face, glide, hovered, icon_button, panel, weighted};
use super::keymap::Action;
use super::sheets::{SheetEntry, Sheets};
use super::{List, State, icons};
use crate::theme::{Colors, motion, radius, space, text as ty};

pub const WIDTH: f32 = 240.0;
const INDENT: f32 = 12.0;
const VISIBLE_ROWS: f32 = 14.0;

fn is_inside(child: &str, parent: &str) -> bool {
    child != parent && child.starts_with(&format!("{}/", parent.trim_end_matches('/')))
}

fn has_children(entries: &[SheetEntry], index: usize) -> bool {
    entries.get(index + 1).is_some_and(|next| next.depth > entries[index].depth)
}

fn visible(entries: &[SheetEntry], collapsed: &HashSet<String>) -> Vec<usize> {
    let mut hidden_below: Option<usize> = None;
    let mut shown = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        if hidden_below.is_some_and(|depth| entry.depth > depth) {
            continue;
        }
        hidden_below = collapsed.contains(&entry.path).then_some(entry.depth);
        shown.push(index);
    }
    shown
}

pub(super) fn expand_all(s: &mut State, expand: bool) {
    let Some(sheets) = s.sheets.as_ref() else { return };
    s.ui.hierarchy_collapsed = if expand { HashSet::new() } else { (0..sheets.entries.len()).filter(|&index| has_children(&sheets.entries, index)).map(|index| sheets.entries[index].path.clone()).collect() };
}

pub(super) fn reveal_current(s: &mut State) {
    let Some(sheets) = s.sheets.as_ref() else { return };
    let current = &sheets.entries[sheets.current].path;
    s.ui.hierarchy_collapsed.retain(|path| !is_inside(current, path));
}

pub(super) fn row_menu(s: &mut State, path: &str, at: [f32; 2]) {
    let has_board = s.engine.as_ref().is_some_and(|engine| engine.design().board.is_some());
    let select = Row::Item {
        label: "Select on Board".to_owned(),
        keys: Vec::new(),
        pick: Pick::SelectSheetOnBoard(path.to_owned()),
        disabled: (!has_board).then_some("The project has no board"),
        checked: None,
    };
    let all = |action: Action| Row::Item { label: s.action_name(action), keys: s.keymap.caps(action), pick: Pick::Run(Target::Command(action)), disabled: None, checked: None };
    let rows = vec![select, Row::Separator, all(Action::ExpandAll), all(Action::CollapseAll)];
    s.palette.menu = Some(Menu { at, rows, open: None, open_sub: None, clear: None, anchor: None });
}

fn disclosure(index: usize, path: &str, has_children: bool, collapsed: bool, c: &Colors) -> El {
    if !has_children {
        return el().size(24.0, 24.0);
    }
    let path = path.to_owned();
    el().key(format!("sheet-disclose{index}"))
        .size(24.0, 24.0)
        .role("button")
        .label(if collapsed { "Expand" } else { "Collapse" })
        .center()
        .radius(radius::TIP)
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .help(if collapsed { "Expand" } else { "Collapse" })
        .on_press(move |s: &mut State| {
            if !s.ui.hierarchy_collapsed.remove(&path) {
                s.ui.hierarchy_collapsed.insert(path.clone());
            }
        })
        .child(icon(if collapsed { &icons::FORWARD } else { &icons::CHEVRON_DOWN }, 14.0).color(c.ink_muted))
}

fn sheet_row(entries: &[SheetEntry], index: usize, current: bool, collapsed: &HashSet<String>, c: &Colors) -> El {
    let entry = &entries[index];
    row().key(format!("sheet{index}"))
        .h(space::ROW_H)
        .pl(4.0 + INDENT * entry.depth.min(6) as f32)
        .pr(space::ROW_PAD)
        .gap(10.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if current { c.accent_wash } else { Color::TRANSPARENT })
        .motion(motion::FAST)
        .cursor(Cursor::Pointer)
        .press(c.pressed)
        .role("button")
        .label(format!("Open sheet {}", entry.name))
        .help(entry.path.clone())
        .on_press(move |s: &mut State| s.go_to_sheet(index))
        .on_secondary_press({
            let path = entry.path.clone();
            move |s: &mut State, at, _| row_menu(s, &path, [at.x, at.y])
        })
        .child(disclosure(index, &entry.path, has_children(entries, index), collapsed.contains(&entry.path), c))
        .child(weighted(&entry.name, ty::LABEL, ty::LABEL_STRONG, current, if current { c.ink } else { c.ink_muted }).grow(1.0).min_w(0.0))
        .child(text(&entry.page).font(ty::FIGURE).color(if current { c.ink } else { c.ink_muted }))
}

pub(super) fn header(s: &State, sheets: &Sheets, c: &Colors) -> El {
    let nav = |key: &str, glyph, enabled: bool, action: Action| {
        icon_button(c, key.into(), glyph, space::ROW_H, false)
            .opacity(if enabled { 1.0 } else { 0.4 })
            .role("button")
            .label(s.action_name(action))
            .help(s.action_name(action))
            .help_keys(s.keymap.caps(action))
            .on_press(move |s: &mut State| s.run(action))
    };
    let files_shown = files::chosen(s);
    let title = if files::offered(s) {
        tab_button(s, "Sheets", !files_shown, |s| files::choose(s, false))
    } else {
        text("Sheets").font(ty::LABEL_STRONG).color(c.ink).pl(8.0)
    };
    let hide = if files_shown {
        files::hide(s)
    } else {
        icon_button(c, "hierarchy-hide".into(), &icons::PANEL_HIDE, space::ROW_H, false)
            .label("Hide Sheets")
            .help("Hide Sheets")
            .help_keys(s.keymap.caps(Action::ToggleHierarchy))
            .on_press(|s: &mut State| s.run(Action::ToggleHierarchy))
    };
    row().h(space::CONTROL)
        .pl(4.0)
        .pr(4.0)
        .gap(2.0)
        .items_center()
        .children(files::tab(s))
        .child(title)
        .child(text(sheets.entries.len().to_string()).font(ty::FIGURE).color(c.ink).ml(if files::offered(s) { 0.0 } else { 6.0 }))
        .child(spacer())
        .child(nav("sheet-back", &icons::BACK, !sheets.back.is_empty(), Action::SheetBack))
        .child(nav("sheet-forward", &icons::FORWARD, !sheets.forward.is_empty(), Action::SheetForward))
        .child(hide)
}

pub fn view_in(s: &State, sheets: &Sheets, room: f32) -> El {
    let c = &s.theme.c;
    let hover = hovered(s, List::Sheets);
    let shown = visible(&sheets.entries, &s.ui.hierarchy_collapsed);
    let rows: Vec<El> = shown.iter().map(|&i| sheet_row(&sheets.entries, i, i == sheets.current, &s.ui.hierarchy_collapsed, c)).collect();
    let rows_len = rows.len();
    let fits = (((room - space::CONTROL - 4.0) / space::ROW_H).floor().max(1.0)).min(VISIBLE_ROWS);
    let list = col().px(4.0).pb(4.0).child(glide(List::Sheets, hover, space::ROW_H, rows_len, rows, c));
    let list = if rows_len as f32 > fits { crate::shell::chrome::scrolled(list.max_h(space::ROW_H * fits)) } else { list };
    panel(c)
        .key("hierarchy")
        .w_full()
        .child(face(col(), "hierarchy-face").child(header(s, sheets, c)).child(list))
}
