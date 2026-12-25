// Port of KiCad 10.0.8 eeschema/dialogs/dialog_lib_fields_table_base.cpp: the fields list, the toolbar, the grid and the buttons of the dialog in Kelvin's look.

use std::borrow::Cow;

use rune::{Cursor, El, GrowthSpec, Key, KeyEvent, Tx, col, el, icon, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, Select, SelectAppearance, TextInput};

use super::{Column, LibFields, Scope, Step, TITLE, cell_key, row_key, table};
use crate::shell::chrome::group_label;
use crate::cells::{self, AddField, ROW_H};
use crate::shell::dialog_shell;
use crate::shell::model::typed_text;
use crate::shell::{State, icons};
use crate::theme::{Colors, radius, size, space, text as ty};

const WIDTH: f32 = 1320.0;
const HEIGHT: f32 = 700.0;
const SIDE_W: f32 = 280.0;
const TOOLBAR_H: f32 = 52.0;
const GRID_HEAD_H: f32 = 52.0;
const TEXT_W: f32 = 150.0;
const EDIT: &str = "libfields-cell-edit";

fn width(column: &Column) -> Option<f32> {
    if column.symbol_name() {
        Some(190.0)
    } else if column.check {
        Some(76.0)
    } else {
        None
    }
}

fn wide(window: [f32; 2], t: &LibFields) -> bool {
    let (dialog, _) = dialog_shell::fit(window, &dialog_shell::Width::Wide { ideal: WIDTH, max: WIDTH * 1.4 }, space::HEADER_H, space::DIALOG_FOOTER_H);
    total_width(t) > dialog - if t.side_open { SIDE_W } else { 0.0 } - 32.0
}

fn total_width(t: &LibFields) -> f32 {
    t.shown().iter().map(|(_, column)| width(column).unwrap_or(TEXT_W)).sum::<f32>() + 16.0
}

fn sized(e: El, column: &Column, wide: bool) -> El {
    match width(column) {
        Some(w) => e.w(w),
        None if wide => e.w(TEXT_W),
        None => e.grow(1.0).min_w(TEXT_W),
    }
}

fn cell_keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match &ev.key {
        Key::Up => s.lib_fields_step(-1, 0, tx),
        Key::Down => s.lib_fields_step(1, 0, tx),
        Key::Left => s.lib_fields_step(0, -1, tx),
        Key::Right => s.lib_fields_step(0, 1, tx),
        Key::PageUp => s.lib_fields_page(false, tx),
        Key::PageDown => s.lib_fields_page(true, tx),
        Key::Enter | Key::Function(2) => s.lib_fields_enter(tx),
        Key::Delete | Key::Backspace => s.lib_fields_clear(),
        _ => match typed_text(ev) {
            Some(" ") => s.lib_fields_enter(tx),
            Some(typed) => {
                let (row, column) = table(s).active;
                s.lib_fields_begin(row, column, Some(typed), tx);
            }
            None => return false,
        },
    }
    true
}

fn cell(t: &LibFields, shown_row: usize, at: usize, column_at: usize, column: &Column, wide: bool, c: &Colors) -> El {
    if t.cell == Some((shown_row, column_at)) {
        let input = cells::editor(&t.edit, EDIT, &column.label, false, c)
            .on_edit(|s: &mut State| &mut table(s).edit)
            .on_input_key(|s: &mut State, ev, tx| {
                match ev.key {
                    Key::Enter => s.lib_fields_commit(Step::Down, tx),
                    Key::Tab => s.lib_fields_commit(if ev.mods.shift { Step::Left } else { Step::Right }, tx),
                    Key::Escape => s.lib_fields_cancel(tx),
                    _ => return false,
                }
                true
            });
        return sized(input, column, wide);
    }
    let shown_text = t.shown_cell(shown_row, column_at);
    let raw = shown_text.as_str();
    let changed = t.targets(shown_row).into_iter().any(|member| {
        let draft = &t.rows[member];
        let own = draft.cells[column_at].as_str();
        match &column.origin {
            Some(origin) => draft.original.get(origin).map(String::as_str) != Some(own),
            None => !own.is_empty(),
        }
    });
    let active = t.active == (shown_row, column_at);
    let ink = if column.read_only() { c.read_only_ink } else { c.ink };
    let label = if column.check {
        match raw {
            "1" => "Yes",
            _ => "No",
        }
    } else {
        raw
    };
    let face = if column.symbol_name() { ty::FIGURE } else { ty::LABEL };
    let body = text(label.to_owned()).font(face).color(ink).truncate().help_when_truncated(label.to_owned()).grow(1.0).min_w(0.0);
    let first = t.shown().first().is_some_and(|(first, _)| *first == column_at);
    let leader = t.is_group(shown_row);
    let lead = if !first {
        None
    } else if leader {
        let open = t.expanded.contains(&t.rows[at].symbol);
        Some(
            row()
                .key(format!("libfields-expand-{shown_row}"))
                .w(20.0)
                .h(ROW_H - 2.0)
                .center()
                .cursor(Cursor::Pointer)
                .role("button")
                .label(if open { "Collapse group" } else { "Expand group" })
                .child(icon(if open { &icons::CHEVRON_DOWN } else { &icons::FORWARD }, 12.0).color(c.ink_muted))
                .on_press(move |s: &mut State| s.lib_fields_expand(shown_row)),
        )
    } else if t.child_row[shown_row] {
        Some(el().w(20.0))
    } else {
        None
    };
    sized(cells::frame(cell_key(shown_row, column_at), active, c).children(lead).child(body).children(changed.then(|| el().size(size::DOT, size::DOT).radius(radius::FULL).fill(c.edited_dot).a11y_hidden())), column, wide)
        .fill(if active { c.selected_wash } else { rune::Color::TRANSPARENT })
        .cursor(if column.read_only() { Cursor::Default } else if column.check { Cursor::Pointer } else { Cursor::Text })
        .focus_ring(1.5, -1.5, c.accent)
        .label(if changed { format!("{}: {label}, changed", column.label) } else { format!("{}: {label}", column.label) })
        .on_press_tx(move |s: &mut State, tx| {
            s.lib_fields_commit(Step::Stay, tx);
            if table(s).columns.get(column_at).is_some_and(|column| column.check) || table(s).active == (shown_row, column_at) {
                s.lib_fields_begin(shown_row, column_at, None, tx);
            } else {
                s.lib_fields_activate(shown_row, column_at, tx);
            }
        })
        .on_key(cell_keys)
}

fn grid_row(s: &State, shown_row: usize) -> El {
    let c = &s.theme.c;
    let Some(t) = s.lib_fields.as_ref() else { return el() };
    let Some(&at) = t.shown_rows.get(shown_row) else { return el() };
    let wide = wide(s.ui.window_size, t);
    let cells = t.shown().into_iter().map(|(column_at, column)| cell(t, shown_row, at, column_at, column, wide, c));
    cells::grid_row(crate::shell::chrome::stripe(s, shown_row, rune::Color::TRANSPARENT), c).children(cells)
}

fn grid_key(s: &State, shown_row: usize) -> Cow<'_, str> {
    match s.lib_fields.as_ref() {
        Some(t) => Cow::Owned(row_key(t, shown_row)),
        None => Cow::Borrowed("missing"),
    }
}

fn header(t: &LibFields, c: &Colors, wide: bool) -> El {
    let heads = t.shown().into_iter().map(|(at, column)| {
        let arrow = t.sort.filter(|(current, _)| *current == at).map(|(_, ascending)| icon(if ascending { &icons::MOVE_UP } else { &icons::MOVE_DOWN }, 12.0).color(c.ink_muted));
        let label = text(column.label.clone()).font(ty::LABEL_STRONG).color(c.ink).wrap().grow(1.0).min_w(0.0);
        let head = row().key(format!("libfields-head-{at}")).h(GRID_HEAD_H).px(space::ROW_PAD).gap(4.0).items_center().child(label).children(arrow);
        sized(head, column, wide).hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).focusable(true).role("button").label(format!("Sort by {}", column.label)).on_press(move |s: &mut State| s.lib_fields_sort(at))
    });
    cells::head_row(GRID_HEAD_H, c).children(heads)
}

fn grid(t: &LibFields, c: &Colors, wide: bool) -> El {
    if t.shown_rows.is_empty() {
        let (title, hint) = if t.rows.is_empty() { ("The library has no symbol", "Create a symbol to see its fields here.") } else { ("No symbol matches the filter", "Clear the filter to see every symbol of the scope.") };
        return cells::empty(title, hint, c);
    }
    if t.shown().is_empty() {
        return cells::empty("No column is shown", "Tick a field in the list to see its column.", c);
    }
    let rows = col().key("libfields-rows").growth(GrowthSpec::default()).virtual_rows(t.shown_rows.len(), ROW_H, grid_key, grid_row);
    let content = col().grow(1.0).min_h(0.0).child(header(t, c, wide)).child(crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0)).child(rows));
    if wide {
        return col().scroll_x().scroll_edge_fade(24.0).w_full().grow(1.0).min_h(0.0).child(content.w(total_width(t)));
    }
    content.w_full()
}

fn toolbar(t: &LibFields, c: &Colors, layer: &mut Vec<El>) -> El {
    let k = &t.kit;
    let filter = TextInput::new(&t.filter)
        .width(Some(260.0))
        .label("Filter")
        .placeholder("Filter, Down to edit")
        .on_edit(|s: &mut State| &mut table(s).filter)
        .on_change(|s: &mut State, _| s.lib_fields_filter())
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            let enter = matches!(ev.key, Key::Down | Key::Enter);
            let t = table(s);
            if enter && !t.shown_rows.is_empty() {
                let (row, column) = t.active;
                tx.scroll_into_view(row_key(t, row));
                tx.focus_when_shown(cell_key(row, column), true);
            }
            enter
        })
        .build(k)
        .key("libfields-filter")
        .autofocus();
    let names: Vec<&str> = Scope::ALL.iter().map(|scope| scope.label()).collect();
    let scope = Select::new("libfields-scope", &names)
        .appearance(SelectAppearance::Field)
        .width(200.0)
        .current(Some(t.scope.label()))
        .label("Scope")
        .disabled(t.symbol.is_none())
        .open(t.menu)
        .on_toggle(|s: &mut State| {
            let t = table(s);
            t.menu = !t.menu;
        })
        .on_close(|s: &mut State| table(s).menu = false)
        .on_choose(|s: &mut State, chosen, _| {
            if let Some(scope) = Scope::ALL.into_iter().find(|scope| scope.label() == chosen) {
                s.lib_fields_scope(scope);
            }
        })
        .build(k, layer);
    let sidebar = Button::new("Fields").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).icon(&icons::SIDEBAR).help("Show or hide the list of fields.").on_press(|s: &mut State| s.lib_fields_sidebar()).build(k).key("libfields-sidebar");
    let refresh = Button::new("Refresh").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).icon(&icons::REFRESH).help("Group the symbols again with the values that the table holds now.").on_press(|s: &mut State| s.lib_fields_regroup()).build(k).key("libfields-refresh");
    let grouping = Checkbox::new(t.grouping).on_toggle(|s: &mut State| s.lib_fields_grouping()).build(k).key("libfields-grouping").label("Group symbols");
    row().h(TOOLBAR_H).px(16.0).gap(16.0).items_center().border_sides([0.0, 0.0, 0.5, 0.0], c.rule).child(sidebar).child(filter).child(scope).child(grouping).child(text("Group symbols").font(ty::LABEL).color(c.ink)).child(refresh)
}

fn field_row(t: &LibFields, at: usize, column: &Column, c: &Colors) -> El {
    let k = &t.kit;
    let selected = t.selected == Some(at);
    let show = Checkbox::new(column.show).on_toggle(move |s: &mut State| s.lib_fields_show(at)).build(k).key(format!("libfields-show-{at}")).label(format!("Show {}", column.label));
    let name = cells::field_name(format!("libfields-field-{at}"), &column.label, c)
        .on_press(move |s: &mut State| s.lib_fields_select(at));
    let group = Checkbox::new(column.group).on_toggle(move |s: &mut State| s.lib_fields_group_by(at)).build(k).key(format!("libfields-group-{at}")).label(format!("Group by {}", column.label));
    let line = row().h(ROW_H).px(space::ROW_PAD).gap(8.0).items_center().child(show).child(group).child(name);
    if !selected {
        return line;
    }
    col().mx(4.0).my(2.0).radius(radius::ROW).fill(c.well).child(line).child(detail(t, column, c))
}

fn detail(t: &LibFields, column: &Column, c: &Colors) -> El {
    let k = &t.kit;
    let user = column.user_field();
    let name = TextInput::new(&t.name_edit)
        .width(None)
        .label("Field name")
        .text_style(ty::LABEL)
        .height(ROW_H)
        .disabled(!user)
        .invalid(t.field_error.is_some())
        .on_edit(|s: &mut State| &mut table(s).name_edit)
        .on_submit(|s: &mut State, _| s.lib_fields_rename())
        .build(k)
        .key("libfields-name");
    let name = if user { name } else { name.help("A mandatory field, the keywords and the attributes keep their names.") };
    let error = t.field_error.as_ref().map(|message| text(message.clone()).font(ty::LABEL).color(c.error).wrap().w_full());
    let remove = Button::new("Remove")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .icon(&icons::REMOVE)
        .disabled(!user)
        .help(if user { "Every symbol loses this field when you apply." } else { "Mandatory and generated columns cannot be removed. Untick one to hide it." })
        .on_press(|s: &mut State| s.lib_fields_remove())
        .build(k)
        .key("libfields-remove");
    col().px(8.0).pb(8.0).gap(6.0).child(name).children(error).child(row().child(spacer()).child(remove))
}

fn add_field(t: &LibFields, c: &Colors) -> El {
    let add = AddField {
        key: "libfields",
        edit: &t.new_field,
        error: t.new_error.as_deref(),
        disabled: t.new_field.text.trim().is_empty(),
        help: "Every symbol of the scope gets the field.",
        field: |s| &mut table(s).new_field,
        changed: |s| table(s).new_error = None,
        add: |s, tx| s.lib_fields_add(tx),
    };
    cells::add_field(&t.kit, add, c)
}

fn side(t: &LibFields, c: &Colors) -> El {
    let rows = t.columns.iter().enumerate().map(|(at, column)| field_row(t, at, column, c));
    let heads = row().h(20.0).px(space::ROW_PAD + 4.0).gap(8.0).items_center().child(text("Show").font(ty::LABEL).color(c.ink_muted).w(28.0)).child(text("Group").font(ty::LABEL).color(c.ink_muted).w(36.0)).child(text("Field").font(ty::LABEL).color(c.ink_muted));
    col().w(SIDE_W).border_sides([0.0, 0.5, 0.0, 0.0], c.rule).child(group_label(c, "Fields")).child(heads).child(crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0).px(4.0)).children(rows)).child(add_field(t, c))
}

pub fn view(s: &State, t: &LibFields, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let mut layer = Vec::new();
    let body = col().grow(1.0).min_w(0.0).min_h(0.0).h_full().child(toolbar(t, c, &mut layer)).child(grid(t, c, wide(window, t)));
    let content = row().w_full().h_full().min_h(0.0).children(t.side_open.then(|| side(t, c).h_full())).child(body);
    let spec = dialog_shell::Spec {
        key: "lib-fields",
        scrim: "lib-fields-scrim",
        content: "lib-fields-content",
        width: dialog_shell::Width::Wide { ideal: WIDTH, max: WIDTH * 1.4 },
        height_hint: Some(HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H),
        ..crate::dialogs::sheet_spec(format!("{TITLE} ('{}' Library)", t.library), State::close_lib_fields)
    };
    let count = t.shown_rows.len();
    let (summary, error) = match &t.status {
        Some((message, error)) => (Some(message.clone()), *error),
        None => (Some(format!("{count} {}", if count == 1 { "symbol" } else { "symbols" })), false),
    };
    let apply = dialog_shell::Action::new("libfields-apply", "Apply and stay", |s: &mut State, _tx| s.lib_fields_apply_and_stay());
    let apply = if t.dirty() { apply } else { apply.disabled("No changes to apply.") };
    let footer = dialog_shell::Footer::Actions {
        summary,
        error,
        extra: vec![apply],
        cancel: Some(("Cancel", State::close_lib_fields)),
        primary: dialog_shell::Primary::Ready { key: "libfields-ok".to_owned(), label: "Save and close".to_owned(), press: State::lib_fields_ok },
    };
    dialog_shell::dialog(s, window, spec, dialog_shell::Body::Fill(content), footer).children(layer)
}
