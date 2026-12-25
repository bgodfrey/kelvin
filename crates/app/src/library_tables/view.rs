// Port of KiCad 10.0.8 eeschema/dialogs/panel_sym_lib_table_base.cpp and common/libraries/lib_table_grid_data_model.cpp (GetColLabelValue): the two tabs, the grid, the buttons and the path substitutions in Kelvin's look.

use std::borrow::Cow;

use rune::{Color, Cursor, El, FileDialogOptions, GrowthSpec, TextEdit, Tx, col, edit_access, el, row, spacer, text, text_input};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, TextInput};

use super::{DESCRIPTION, FORMAT, LibraryTables, NICKNAME, OPTIONS, TableKind, URI, edit_of, filter_of};
use crate::shell::State;
use crate::shell::chrome::{self, Cut, cut, group_label};
use crate::shell::home::shown;
use crate::shell::dialog_shell;
use crate::theme::{Colors, motion, radius, space, text as ty};

const WIDTH: f32 = 1240.0;
const HEIGHT: f32 = 760.0;
const TABS_H: f32 = 52.0;
const GRID_HEAD_H: f32 = 30.0;
const ROW_H: f32 = 36.0;
const SUBS_H: f32 = 104.0;
const SELECT_W: f32 = 36.0;
const FLAG_W: f32 = 56.0;
const PATH_MIN_W: f32 = 180.0;
const GRID_MIN_W: f32 = 1120.0;
const WIDTH_SPEC: dialog_shell::Width = dialog_shell::Width::Wide { ideal: WIDTH, max: WIDTH * 1.4 };
const COLUMNS: [(usize, &str, f32); 4] = [(NICKNAME, "Nickname", 190.0), (FORMAT, "Library Format", 130.0), (OPTIONS, "Options", 150.0), (DESCRIPTION, "Description", 230.0)];

fn tab(p: &LibraryTables, c: &Colors, index: usize, title: &str) -> El {
    let on = index == p.tab;
    row().key(format!("library-tab-{index}"))
        .h(32.0)
        .px(14.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if on { c.accent_wash } else { Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("tab")
        .checked(on)
        .label(title)
        .motion(motion::FAST)
        .child(text(title).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(if on { c.ink } else { c.ink_muted }))
        .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            s.library_tables_tab(index);
        })
}

fn tool(p: &LibraryTables, key: &'static str, title: &'static str, enabled: bool, press: fn(&mut State)) -> El {
    Button::new(title).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).disabled(!enabled).on_press(press).build(&p.kit).key(key)
}

fn toolbar(p: &LibraryTables, c: &Colors) -> El {
    let rows = p.side().map_or(0, |side| side.entries.len());
    let has_table = p.side().is_some();
    let row_ok = p.selected.is_some_and(|row| row < rows);
    let movable = row_ok && p.filter.text.trim().is_empty();
    let is_table = row_ok && p.selected.and_then(|row| p.side()?.entries.get(row)).is_some_and(|entry| entry.cells[FORMAT].text.trim() == kelvin_engine::library::TABLE_ROW_TYPE);
    row().min_h(TABS_H).flex_wrap().py(8.0)
        .px(16.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(tab(p, c, 0, "Global Libraries"))
        .child(tab(p, c, 1, "Project Specific Libraries"))
        .children(p.nested.iter().enumerate().map(|(at, title)| tab(p, c, at + 2, title)))
        .child(spacer())
        .child(TextInput::new(&p.filter).width(Some(220.0)).label("Filter libraries").placeholder("Filter libraries").text_style(ty::LABEL).height(28.0).on_edit(filter_of).build(&p.kit).key("library-filter"))
        .child(Button::new("Add Existing").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).disabled(!has_table).on_press_tx(add_existing).build(&p.kit).key("library-add-existing"))
        .child(tool(p, "library-add", "Add Row", has_table, |s| s.library_tables_add()))
        .child(tool(p, "library-up", "Move Up", movable && p.selected != Some(0), |s| s.library_tables_move(true)))
        .child(tool(p, "library-down", "Move Down", movable && p.selected.is_some_and(|row| row + 1 < rows), |s| s.library_tables_move(false)))
        .child(tool(p, "library-open-table", "Open Table", is_table, |s| s.library_tables_open_table()))
        .child(tool(p, "library-options", "Edit Options", row_ok && !is_table, |s| s.library_tables_edit_options()))
        .child(tool(p, "library-remove", "Remove", row_ok, |s| s.library_tables_remove()))
}

fn add_existing(s: &mut State, tx: &mut Tx) {
    let Some(p) = s.library_tables.as_ref() else { return };
    let title = if p.kind == TableKind::DesignBlock { "Select KiCad Library" } else { "Add Existing Library" };
    let options = FileDialogOptions { title: title.into(), directory: None, ..Default::default() };
    if p.kind == TableKind::Symbol {
        tx.open_file(options.filter("KiCad symbol libraries", &["kicad_sym"]).filter("Legacy symbol libraries", &["lib"]), answer);
    } else {
        tx.open_folder(options, answer);
    }
}

fn answer(s: &mut State, result: rune::FileDialogResult, _: &mut Tx) {
    if let Ok(Some(path)) = result {
        s.library_tables_add_existing(&path);
    }
}

fn head_cell(c: &Colors, title: &'static str, width: Option<f32>) -> El {
    let cell = row().items_center().px(8.0).child(text(title).font(ty::MICRO).color(c.ink_muted));
    match width {
        Some(width) => cell.w(width).shrink(),
        None => cell.grow(1.0).min_w(PATH_MIN_W),
    }
}

fn grid_head(c: &Colors) -> El {
    let mut head = row().h(GRID_HEAD_H).px(12.0).items_center().border_sides([0.0, 0.0, 0.5, 0.0], c.rule).child(el().w(SELECT_W).shrink());
    head = head.child(head_cell(c, "Enable", Some(FLAG_W))).child(head_cell(c, "Show", Some(FLAG_W))).child(head_cell(c, "Nickname", Some(COLUMNS[0].2))).child(head_cell(c, "Library Path", None));
    for (_, title, width) in &COLUMNS[1..] {
        head = head.child(head_cell(c, title, Some(*width)));
    }
    head
}

fn cell(p: &LibraryTables, c: &Colors, tab: usize, row_index: usize, column: usize, width: Option<f32>) -> El {
    let Some(entry) = p.sides[tab].as_ref().and_then(|side| side.entries.get(row_index)) else { return el() };
    let invalid = column == NICKNAME && p.invalid == Some((tab, row_index));
    let input = TextInput::new(&entry.cells[column])
        .invalid(invalid)
        .placeholder(if invalid { "Nickname required" } else { "" })
        .width(None)
        .label("Value")
        .text_style(ty::LABEL)
        .height(28.0)
        .on_edit(move |s: &mut State| edit_of(s, row_index, column))
        .on_change(move |s: &mut State, _| s.library_tables_select(row_index))
        .build(&p.kit)
        .key(format!("library-cell-{tab}-{row_index}-{column}"));
    let stored = &entry.cells[column];
    let shown_over = column == URI && !stored.text.is_empty() && !stored.focused && !stored.text.contains('$');
    let body = if column == URI {
        let full = stored.text.clone();
        let uri_input = text_input(stored, ty::LABEL).color(if shown_over { Color::TRANSPARENT } else { c.ink })
            .key(format!("library-cell-{tab}-{row_index}-{column}"))
            .label("Value")
            .single_line()
            .grow(1.0)
            .min_w(0.0)
            .caret(c.accent, c.accent_wash)
            .on_edit(edit_access(move |s: &mut State| edit_of(s, row_index, column)))
            .on_input_change(move |s: &mut State, _| s.library_tables_select(row_index));
        row()
            .items_center()
            .grow(1.0)
            .min_w(0.0)
            .child(uri_input)
            .children(shown_over.then(|| {
                row()
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .items_center()
                    .cursor(Cursor::Text)
                    .on_press(move |s: &mut State| edit_of(s, row_index, column).focused = true)
                    .child(cut(text(shown(std::path::Path::new(&full))).font(ty::LABEL).color(c.ink), &full, Cut::Middle).grow(1.0).min_w(0.0))
            }))
    } else {
        input
    };
    match width {
        Some(width) => row().w(width).shrink().px(4.0).child(body.grow(1.0).min_w(0.0)),
        None => row().grow(1.0).min_w(PATH_MIN_W).px(4.0).child(body.grow(1.0).min_w(0.0)),
    }
}

fn flag(p: &LibraryTables, row_index: usize, visible: bool, on: bool) -> El {
    let name = if visible { "library-show" } else { "library-enable" };
    let check = Checkbox::new(on).on_toggle(move |s: &mut State| s.library_tables_toggle(row_index, visible)).build(&p.kit).key(format!("{name}-{row_index}")).label(if visible { "Show" } else { "Enable" });
    row().w(FLAG_W).shrink().px(8.0).items_center().child(check)
}

fn entry_at(p: &LibraryTables, position: usize) -> usize {
    if p.filter.text.trim().is_empty() { position } else { p.shown().get(position).copied().unwrap_or(usize::MAX) }
}

fn line_key(s: &State, position: usize) -> Cow<'_, str> {
    let Some(p) = s.library_tables.as_ref() else { return Cow::Borrowed("") };
    Cow::Owned(format!("library-row-{}-{}", p.tab, entry_at(p, position)))
}

fn line(s: &State, position: usize) -> El {
    let Some(p) = s.library_tables.as_ref() else { return el() };
    let index = entry_at(p, position);
    let c = &s.theme.c;
    let Some(entry) = p.side().and_then(|side| side.entries.get(index)) else { return el() };
    let on = p.selected == Some(index);
    let marker = row().key(format!("library-select-{index}")).w(SELECT_W).shrink().h(ROW_H).items_center().justify_center().cursor(Cursor::Pointer).focusable(true).role("row").checked(on).label("Select row").on_press(move |s: &mut State| s.library_tables_select(index)).child(text((index + 1).to_string()).font(ty::MONO).color(c.ink));
    let mut line = row().h(ROW_H).px(12.0).items_center().fill(crate::shell::chrome::stripe(s, position, if on { c.accent_wash } else { Color::TRANSPARENT })).child(marker).child(flag(p, index, false, entry.enabled)).child(flag(p, index, true, entry.visible)).child(cell(p, c, p.tab, index, NICKNAME, Some(COLUMNS[0].2))).child(cell(p, c, p.tab, index, URI, None));
    for (column, _, width) in &COLUMNS[1..] {
        line = line.child(cell(p, c, p.tab, index, *column, Some(*width)));
    }
    line
}

fn nothing(p: &LibraryTables, c: &Colors, filtered: bool) -> El {
    let filter = p.filter.text.trim();
    let (title, detail) = if filtered {
        (format!("No library matches \u{201c}{filter}\u{201d}"), "The filter reads the nickname, the path and the description.")
    } else {
        ("This table lists no library".to_owned(), "Add Existing picks a library from disk. Add Row starts an empty entry.")
    };
    let recover = filtered.then(|| tool(p, "library-clear-filter", "Clear filter", true, |s| *filter_of(s) = TextEdit::new("")));
    col().key("library-nothing").grow(1.0).min_h(0.0).center().gap(4.0).child(text(title).font(ty::BODY_STRONG).color(c.ink)).child(text(detail).font(ty::LABEL).color(c.ink_muted).wrap()).children(recover.map(|button| el().pt(8.0).child(button)))
}

fn grid(p: &LibraryTables, c: &Colors, room: f32) -> El {
    let Some(side) = p.side() else {
        let note = if p.tab == 1 { "Open a project to edit the libraries of the project." } else { "The global library table is not available." };
        return col().grow(1.0).min_h(0.0).items_center().justify_center().child(text(note).font(ty::LABEL).color(c.ink_muted));
    };
    let filtered = !p.filter.text.trim().is_empty();
    let count = if filtered { p.shown().len() } else { side.entries.len() };
    if count == 0 {
        return nothing(p, c, filtered);
    }
    let rows = col().key(format!("library-rows-{}", p.tab)).growth(GrowthSpec::default()).virtual_rows(count, ROW_H, line_key, line);
    let content = col().grow(1.0).min_h(0.0).child(grid_head(c)).child(crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0)).child(rows));
    if room < GRID_MIN_W {
        return col().scroll_x().scroll_edge_fade(24.0).w_full().grow(1.0).min_h(0.0).child(content.w(GRID_MIN_W));
    }
    content
}

fn substitutions(p: &LibraryTables, c: &Colors) -> El {
    let rows = p.substitutions.iter().enumerate().map(|(index, (name, value))| {
        row().key(format!("library-sub-{index}")).h(24.0).px(16.0).gap(16.0).items_center().child(text(name.clone()).font(ty::MONO).color(c.ink).w(260.0).shrink()).child(cut(text(shown(std::path::Path::new(value))).font(ty::MONO).color(c.ink_muted), value, Cut::Middle).grow(1.0).min_w(0.0))
    });
    col().h(SUBS_H).border_sides([0.5, 0.0, 0.0, 0.0], c.rule).child(group_label(c, "Available path substitutions")).child(crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0)).children(rows))
}

fn ok(s: &mut State, tx: &mut Tx) {
    s.library_tables_ok();
    if let Some((row, cell)) = s.library_tables_error_key() {
        tx.scroll_into_view(row);
        tx.focus_when_shown(cell, true);
    }
}

pub fn view(s: &State, p: &LibraryTables, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let key = match p.kind {
        TableKind::Symbol => "symbol-libraries",
        TableKind::Footprint => "footprint-libraries",
        TableKind::DesignBlock => "design-block-libraries",
    };
    let content = col().w_full().h_full().min_h(0.0).child(toolbar(p, c)).child(grid(p, c, dialog_shell::fit(window, &WIDTH_SPEC, space::HEADER_H, space::DIALOG_FOOTER_H).0)).children(p.options.as_ref().map(|_| super::options::section(p, c))).children(p.options.is_none().then(|| substitutions(p, c)));
    let spec = dialog_shell::Spec {
        key,
        scrim: "library-tables-scrim",
        content: "library-tables-content",
        width: WIDTH_SPEC,
        height_hint: Some(HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H),
        ..crate::dialogs::sheet_spec(p.title(), if p.options.is_some() { State::options_cancel } else { State::close_library_tables })
    };
    let reset = dialog_shell::Action::new("library-reset", "Reset Libraries", |s: &mut State, _tx| s.library_tables_reset());
    let reset = if p.tab != 0 { reset.disabled("Switch to the first tab to reset the libraries.") } else { reset };
    let (summary, error, extra) = match &p.migration {
        Some(migration) => {
            let accept = |label| dialog_shell::Action::new("library-answer-yes", label, |s: &mut State, _tx| s.library_tables_answer(true));
            let yes = match migration.asking {
                super::Asking::Replace => accept("Replace entry"),
                super::Asking::Overwrite => accept("Overwrite").danger(),
            };
            let no = dialog_shell::Action::new("library-answer-no", "Cancel", |s: &mut State, _tx| s.library_tables_answer(false));
            (Some(migration.question.clone()), false, vec![no, yes])
        }
        None => {
            let migrate = dialog_shell::Action::new("library-migrate", "Migrate Libraries", |s: &mut State, _tx| s.library_tables_migrate());
            (p.status.clone().filter(|status| !status.is_empty()), true, vec![reset, migrate])
        }
    };
    let footer = dialog_shell::Footer::Actions {
        summary,
        error,
        extra,
        cancel: p.migration.is_none().then_some(("Cancel", State::close_library_tables)),
        primary: if p.migration.is_some() {
            dialog_shell::Primary::None
        } else {
            dialog_shell::Primary::Built(chrome::button(&s.theme.kit, "library-ok", "Save library tables", chrome::Weight::Primary).default_button().on_press_tx(ok))
        },
    };
    dialog_shell::dialog(s, window, spec, dialog_shell::Body::Fill(content), footer)
}
