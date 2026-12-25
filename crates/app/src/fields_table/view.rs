// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_fields_table_base.cpp, the Edit tab: the fields and the toolbar and the grid of the dialog in Kelvin's look.

use crate::shell::chrome::Cut;
use std::borrow::Cow;

use rune::{Cursor, El, GrowthSpec, Key, KeyEvent, TextEdit, Tx, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, Select, SelectAppearance, TextInput};

use super::export::Tab;
use super::export_view::{self, tabs};
use super::variants;
use super::panel::{SIDE_W, controls};
use super::{Column, FieldsTable, Scope, Step, TITLE, cell_key, row_key, table};
use crate::cells::{self, ROW_H};
use crate::shell::dialog_shell;
use crate::shell::model::typed_text;
use crate::shell::{State, icons};
use crate::theme::{Colors, space, text as ty};

const WIDTH: f32 = 1120.0;
const HEIGHT: f32 = 700.0;
const TOOLBAR_H: f32 = 52.0;
const GRID_HEAD_H: f32 = 30.0;
const EDIT: &str = "fields-cell-edit";

fn grid_row(s: &State, i: usize) -> El {
    let c = &s.theme.c;
    let Some(t) = s.fields_table.as_ref() else { return el() };
    let (at, header) = t.display_row(i);
    if let Some(label) = header {
        return crate::shell::chrome::group_label(c, label).key(format!("fields-group-header-{at}"));
    }
    let Some(r) = t.rows.get(at) else { return el() };
    let shown = t.shown();
    let count = shown.len();
    let cells = shown.into_iter().map(|(column_at, column)| cell(t, at, column_at, column, r.cells.get(column_at).map_or("", String::as_str), count, c));
    cells::grid_row(crate::shell::chrome::stripe(s, at, rune::Color::TRANSPARENT), c).children(cells)
}

fn width(column: &Column) -> Option<f32> {
    match column.name.as_str() {
        "Reference" => Some(120.0),
        "${QUANTITY}" | "${ITEM_NUMBER}" => Some(56.0),
        _ if column.attribute() => Some(96.0),
        _ => None,
    }
}

const CROWDED: usize = 8;
const FLOOR: f32 = 96.0;
const CROWDED_FLOOR: f32 = 72.0;

fn floor(shown: usize) -> f32 {
    if shown > CROWDED { CROWDED_FLOOR } else { FLOOR }
}

fn min_total(t: &FieldsTable) -> f32 {
    let shown = t.shown();
    let floor = floor(shown.len());
    shown.iter().map(|(_, column)| width(column).unwrap_or(floor)).sum::<f32>() + 16.0
}

fn sized(e: El, column: &Column, shown: usize) -> El {
    let floor = floor(shown);
    match width(column) {
        Some(w) => e.w(w).shrink(),
        None if column.name == "Footprint" => e.grow(2.0).min_w(floor),
        None => e.grow(1.0).min_w(floor),
    }
}

fn cell_keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let top = ev.mods.cmd || ev.mods.ctrl;
    match &ev.key {
        Key::Up => s.fields_table_step(-1, 0, tx),
        Key::Down => s.fields_table_step(1, 0, tx),
        Key::Left => s.fields_table_step(0, -1, tx),
        Key::Right => s.fields_table_step(0, 1, tx),
        Key::Home => s.fields_table_jump(false, !top, tx),
        Key::End => s.fields_table_jump(true, !top, tx),
        Key::PageUp => s.fields_table_page(false, tx),
        Key::PageDown => s.fields_table_page(true, tx),
        Key::Enter | Key::Function(2) => s.fields_table_enter(tx),
        Key::Delete | Key::Backspace => s.fields_table_clear(),
        Key::Command('z') => s.fields_table_history(ev.mods.shift),
        Key::Command('y') => s.fields_table_history(true),
        _ => match typed_text(ev) {
            Some(" ") => s.fields_table_enter(tx),
            Some(typed) => {
                let (row, column) = table(s).active;
                s.fields_table_begin(row, column, Some(typed), tx);
            }
            None => return false,
        },
    }
    true
}

fn cell(t: &FieldsTable, row_at: usize, column_at: usize, column: &Column, shown: &str, columns: usize, c: &Colors) -> El {
    let editing = t.cell == Some((row_at, column_at));
    if editing {
        let invalid = t.invalid == Some((row_at, column_at));
        let input = cells::editor(&t.edit, EDIT, &column.label, invalid, c)
            .on_edit(|s: &mut State| &mut table(s).edit)
            .on_input_key(|s: &mut State, ev, tx| {
                match ev.key {
                    Key::Enter => s.fields_table_commit(Step::Down, tx),
                    Key::Tab => s.fields_table_commit(if ev.mods.shift { Step::Left } else { Step::Right }, tx),
                    Key::Escape => s.fields_table_cancel(tx),
                    _ => return false,
                }
                true
            });
        let input = match t.status.as_ref().filter(|status| invalid && status.error) {
            Some(status) => input.description(status.text.clone()),
            None => input,
        };
        return sized(input, column, columns);
    }
    let active = t.active == (row_at, column_at);
    let mixed = shown == "-- mixed values --";
    let inherited = t.rows.get(row_at).is_some_and(|r| r.inherited.get(column_at) == Some(&true));
    let ink = if mixed || column.derived() || inherited { c.ink_muted } else { c.ink };
    let label = if column.attribute() {
        match shown {
            "1" => "Yes",
            "0" => "No",
            other => other,
        }
    } else {
        shown
    };
    let face = if column.name == "Reference" || column.name.starts_with("${") && !column.attribute() { ty::FIGURE } else { ty::LABEL };
    let body = text(label.to_owned()).font(face).color(ink).truncate().help_when_truncated(label.to_owned());
    let flips = column.attribute();
    let body = if mixed { body.help("The symbols of this row differ here. Type a value to set all of them.") } else { body };
    sized(cells::frame(cell_key(row_at, column_at), active, c).child(body), column, columns)
        .cursor(if column.derived() { Cursor::Default } else { Cursor::Text })
        .focus_ring(1.5, -1.5, c.accent)
        .label(if mixed { format!("{}: mixed values", column.label) } else { format!("{}: {label}", column.label) })
        .on_press_tx(move |s: &mut State, tx| {
            s.fields_table_commit(Step::Stay, tx);
            if flips || table(s).active == (row_at, column_at) {
                s.fields_table_begin(row_at, column_at, None, tx);
            } else {
                s.fields_table_activate(row_at, column_at, tx);
            }
        })
        .on_key(cell_keys)
}

fn grid_key(s: &State, i: usize) -> Cow<'_, str> {
    let Some(t) = s.fields_table.as_ref() else { return Cow::Borrowed("missing") };
    let (at, header) = t.display_row(i);
    Cow::Owned(if header.is_some() { format!("fields-group-header-{at}") } else { row_key(t, at) })
}

fn header(t: &FieldsTable, c: &Colors) -> El {
    let sorted = t.sorted_by();
    let columns = t.shown().len();
    let heads = t.shown().into_iter().map(|(at, column)| {
        let arrow = sorted.filter(|(current, _)| *current == at).map(|(_, ascending)| {
            icon(if ascending { &icons::MOVE_UP } else { &icons::MOVE_DOWN }, 12.0).color(c.ink_muted)
        });
        let label = Cut::Tail.text(column.label.clone()).font(ty::LABEL_STRONG).color(c.ink);
        let head = row().key(format!("fields-head-{at}")).h(GRID_HEAD_H).px(space::ROW_PAD).gap(4.0).items_center().child(label).children(arrow);
        let head = sized(head, column, columns);
        if column.name == "${ITEM_NUMBER}" {
            return head;
        }
        head.hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).focusable(true).role("button").label(format!("Sort by {}", column.label)).on_press(move |s: &mut State| s.fields_table_sort(at))
    });
    row().h(GRID_HEAD_H).px(8.0).items_center().border_sides([0.0, 0.0, 0.5, 0.0], c.edge).children(heads)
}

fn grid(t: &FieldsTable, c: &Colors, room: f32) -> El {
    if t.rows.is_empty() {
        let filtered = !t.filter.text.trim().is_empty();
        let (title, hint) = if !filtered {
            ("No symbols", "The schematic has no symbol in this scope.")
        } else {
            ("No symbol matches the filter", "Clear the filter to see every symbol of the scope.")
        };
        let clear = filtered.then(|| {
            Button::new("Clear filter")
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Regular)
                .on_press(|s: &mut State| {
                    table(s).filter = TextEdit::new("");
                    s.fields_table_filter();
                })
                .build(&t.kit)
                .key("fields-clear-filter")
        });
        return col().grow(1.0).center().gap(8.0).child(text(title).font(ty::BODY_STRONG).color(c.ink)).child(text(hint).font(ty::LABEL).color(c.ink_muted)).children(clear);
    }
    if t.shown().is_empty() {
        return col().grow(1.0).center().gap(4.0).child(text("No column is shown").font(ty::BODY_STRONG).color(c.ink)).child(text("Tick Show next to a field to see its column.").font(ty::LABEL).color(c.ink_muted));
    }
    let rows = col().key("fields-rows").growth(GrowthSpec::default()).virtual_rows(t.grouped_rows.len().max(t.rows.len()), ROW_H, grid_key, grid_row);
    let content = col().grow(1.0).min_h(0.0).child(header(t, c)).child(crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0)).child(rows));
    let total = min_total(t);
    if total > room {
        return col().key("fields-scroll").scroll_x().scroll_edge_fade(24.0).w_full().grow(1.0).min_h(0.0).child(content.w(total));
    }
    content
}

fn toolbar(t: &FieldsTable, c: &Colors, layer: &mut Vec<El>, compact: bool) -> El {
    let filter_w = if compact { 196.0 } else { 260.0 };
    let k = &t.kit;
    let filter = TextInput::new(&t.filter)
        .width(Some(filter_w))
        .label("Filter")
        .placeholder("Filter by reference\u{2026}")
        .on_edit(|s: &mut State| &mut table(s).filter)
        .on_change(|s: &mut State, _| s.fields_table_filter())
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            let enter = matches!(ev.key, Key::Down | Key::Enter);
            let t = table(s);
            if enter && !t.rows.is_empty() {
                let (row, column) = t.active;
                tx.scroll_into_view(row_key(t, row));
                tx.focus_when_shown(cell_key(row, column), true);
            }
            enter
        })
        .build(k)
        .key("fields-filter")
        .autofocus();
    let names: Vec<&str> = Scope::ALL.iter().map(|scope| scope.label()).collect();
    let scope = Select::new("fields-scope", &names)
        .appearance(SelectAppearance::Field)
        .width(if compact { 168.0 } else { 190.0 })
        .current(Some(t.scope.label()))
        .label("Scope")
        .open(t.menu)
        .on_toggle(|s: &mut State| {
            let t = table(s);
            t.menu = !t.menu;
        })
        .on_close(|s: &mut State| table(s).menu = false)
        .on_choose(|s: &mut State, chosen, _| {
            if let Some(scope) = Scope::ALL.into_iter().find(|scope| scope.label() == chosen) {
                s.fields_table_scope(scope);
            }
        })
        .build(k, layer);
    let group = Checkbox::new(t.grouping()).label("Group symbols").on_toggle(|s: &mut State| s.fields_table_group_symbols()).build(k).key("fields-group-symbols");
    let filter = col().w(filter_w).gap(crate::theme::step::HALF).child(filter).child(text("\u{2193} to edit first row").font(ty::MICRO).color(c.ink_muted));
    row().h(TOOLBAR_H).px(16.0).gap(if compact { 8.0 } else { 16.0 }).items_center().border_sides([0.0, 0.0, 0.5, 0.0], c.rule).child(filter).child(scope).child(group)
}

pub fn view(s: &State, t: &FieldsTable, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let mut layer = Vec::new();
    let width = dialog_shell::Width::Wide { ideal: WIDTH, max: WIDTH * 1.4 };
    let (dialog, height) = dialog_shell::fit(window, &width, space::HEADER_H, space::DIALOG_FOOTER_H);
    let room = dialog - SIDE_W;
    let compact = room < 660.0;
    let short = height < 568.0;
    let (side, body) = match t.tab {
        Tab::Edit => {
            let tools = col().child(toolbar(t, c, &mut layer, compact)).child(variants::strip(t, c, &mut layer, compact));
            let tools = if room < 560.0 {
                col().w_full().scroll_x().scroll_edge_fade(24.0).child(tools.w(560.0))
            } else {
                tools
            };
            let body = col().grow(1.0).min_w(0.0).min_h(0.0).h_full().child(tools).child(grid(t, c, room));
            (controls(t, c, short), body)
        }
        Tab::Export => (export_view::side(t, c), export_view::body(t, c).h_full()),
    };
    let side = if short {
        crate::shell::chrome::scrolled(col().key("fields-options-scroll").min_h(0.0)).child(side)
    } else {
        side
    };
    let content = col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(row().h(space::DIALOG_HEADER_H).px(16.0).gap(16.0).items_center().child(tabs(t, c)))
        .child(row().grow(1.0).min_h(0.0).child(side.h_full().w(SIDE_W)).child(body));
    let spec = dialog_shell::Spec {
        key: "fields-table",
        scrim: "fields-table-scrim",
        content: "fields-table-content",
        width,
        height_hint: Some(HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H),
        ..crate::dialogs::sheet_spec(TITLE, State::close_fields_table)
    };
    let count = t.rows.len();
    let (summary, error) = match &t.status {
        Some(status) => (Some(status.text.clone()), status.error),
        None if !t.filter.text.trim().is_empty() && count != t.total => (Some(format!("{count} of {} rows", t.total)), false),
        None => (Some(format!("{count} {}", if count == 1 { "row" } else { "rows" })), false),
    };
    let mut extra = Vec::new();
    if t.status.as_ref().is_some_and(|status| status.undo) {
        extra.push(dialog_shell::Action::new("fields-undo", "Undo", |s: &mut State, _tx| s.fields_table_history(false)));
    }
    let footer = dialog_shell::Footer::Actions {
        summary,
        error,
        extra,
        cancel: None,
        primary: dialog_shell::Primary::Ready { key: "fields-close".to_owned(), label: "Close".to_owned(), press: State::close_fields_table },
    };
    dialog_shell::dialog(s, window, spec, dialog_shell::Body::Fill(content), footer).children(layer)
}
