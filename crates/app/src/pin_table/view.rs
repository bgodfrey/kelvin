// Port of KiCad 10.0.8 eeschema/dialogs/dialog_lib_edit_pin_table_base.cpp: the summary, the filters, the grid of pins and the buttons of the dialog in Kelvin's look.

use std::borrow::Cow;

use rune::{Cursor, El, GrowthSpec, Key, KeyEvent, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, SegmentedControl};

use super::{COLUMNS, Filter, Kind, NUMBER, PinTable, cell_key, row_key, table};
use crate::cells::{self, ROW_H};
use crate::shell::State;
use crate::shell::dialog_shell;
use crate::shell::model::typed_text;
use crate::theme::{Colors, space, text as ty};

const WIDTH: f32 = 1320.0;
const HEIGHT: f32 = 720.0;
const MARK_W: f32 = 36.0;
const COUNT_W: f32 = 76.0;
const GRID_HEAD_H: f32 = 30.0;
pub(super) const EDIT: &str = "pins-cell-edit";
const WIDTHS: [Option<f32>; 13] = [
    Some(72.0),
    None,
    Some(112.0),
    Some(128.0),
    Some(84.0),
    Some(132.0),
    Some(120.0),
    Some(96.0),
    Some(76.0),
    Some(76.0),
    Some(64.0),
    Some(104.0),
    Some(92.0),
];

fn total_width(t: &PinTable) -> f32 {
    let widths: f32 = WIDTHS.iter().map(|width| width.unwrap_or(120.0)).sum();
    widths + MARK_W + if t.counted { COUNT_W } else { 0.0 } + 16.0
}

fn sized(e: El, column: usize) -> El {
    cells::sized(e, WIDTHS[column], 120.0)
}

fn cell_keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match &ev.key {
        Key::Up if ev.mods.shift => s.pin_table_extend(-1, tx),
        Key::Down if ev.mods.shift => s.pin_table_extend(1, tx),
        Key::Up => s.pin_table_step(-1, 0, tx),
        Key::Down => s.pin_table_step(1, 0, tx),
        Key::Left => s.pin_table_step(0, -1, tx),
        Key::Right => s.pin_table_step(0, 1, tx),
        Key::Delete => s.pin_table_delete(),
        Key::Enter | Key::Function(2) => {
            let (row, column) = table(s).active;
            s.pin_table_begin(row, column, None, tx);
        }
        _ => match typed_text(ev) {
            Some(" ") => {
                let (row, column) = table(s).active;
                s.pin_table_begin(row, column, None, tx);
            }
            Some(typed) => {
                let (row, column) = table(s).active;
                if matches!(COLUMNS[column].kind, Kind::Text | Kind::Length) {
                    s.pin_table_begin(row, column, Some(typed), tx);
                }
            }
            None => return false,
        },
    }
    true
}

fn cell(t: &PinTable, shown_row: usize, column: usize, c: &Colors) -> El {
    let spec = &COLUMNS[column];
    if t.cell == Some((shown_row, column)) {
        let invalid = t.invalid == Some((shown_row, column));
        let mut input = cells::editor(&t.edit, EDIT, spec.label, invalid, c)
            .invalid(invalid)
            .on_edit(|s: &mut State| &mut table(s).edit)
            .on_input_key(cells::commit_keys(State::pin_table_commit, State::pin_table_cancel));
        if let Some((message, true)) = t.status.as_ref().filter(|_| invalid) {
            let hint = if matches!(spec.kind, Kind::Length) { format!(" Type a number in {}, or add mm, mil or in.", t.length_unit()) } else { String::new() };
            input = input.description(format!("{message}{hint}"));
        }
        return sized(input, column);
    }
    let shown = t.row_text(shown_row, column);
    let mixed = t.row_value(shown_row, column).1;
    let count = t.layout.get(shown_row).map_or(1, Vec::len);
    let active = t.active == (shown_row, column);
    let duplicate = column == NUMBER && t.row_is_duplicate(shown_row);
    let ink = if duplicate { c.error } else if mixed { c.ink_muted } else if t.row_changed(shown_row, column) { c.accent } else { c.ink };
    let face = if matches!(spec.kind, Kind::Text | Kind::Length) { ty::FIGURE } else { ty::LABEL };
    let mut body = text(if mixed { String::new() } else { shown.clone() }).font(face).color(ink).truncate().help_when_truncated(shown.clone());
    if mixed {
        body = body.help(format!("Mixed values in {count} pins"));
    }
    let flips = !matches!(spec.kind, Kind::Text | Kind::Length);
    sized(cells::frame(cell_key(shown_row, column), active, c).child(body), column)
        .cursor(if flips { Cursor::Pointer } else { Cursor::Text })
        .focus_ring(1.5, -1.5, c.accent)
        .label(if mixed { format!("{}: mixed values in {count} pins", spec.label) } else { format!("{}: {shown}", spec.label) })
        .on_press_tx(move |s: &mut State, tx| {
            s.pin_table_commit(0, 0, tx);
            if table(s).cell.is_some() {
                return;
            }
            if flips || table(s).active == (shown_row, column) {
                s.pin_table_begin(shown_row, column, None, tx);
            } else {
                s.pin_table_activate(shown_row, column, tx);
            }
        })
        .on_key(cell_keys)
}

fn mark_cell(t: &PinTable, shown_row: usize) -> El {
    let on = t.marked.contains(&shown_row);
    let box_ = Checkbox::new(on).label("Select pin row").hide_label().on_toggle(move |s: &mut State| s.pin_table_mark(shown_row)).build(&t.kit).key(format!("pins-mark-{shown_row}"));
    row().w(MARK_W).shrink().h(ROW_H - 2.0).items_center().child(box_)
}

fn count_cell(t: &PinTable, shown_row: usize, c: &Colors) -> El {
    let count = t.layout[shown_row].len();
    let label = if count == 1 { "1 pin".to_owned() } else { format!("{count} pins") };
    row().w(COUNT_W).shrink().h(ROW_H - 2.0).px(space::ROW_PAD).items_center().child(crate::shell::chrome::Cut::Tail.text(label).font(ty::FIGURE).color(c.ink))
}

fn grid_row(s: &State, shown_row: usize) -> El {
    let c = &s.theme.c;
    let Some(t) = s.pin_table.as_ref() else { return el() };
    if shown_row >= t.layout.len() {
        return el();
    }
    let wash = if t.row_is_duplicate(shown_row) {
        c.error.alpha(0.12)
    } else if t.marked.contains(&shown_row) {
        c.accent_wash
    } else {
        crate::shell::chrome::stripe(s, shown_row, rune::Color::TRANSPARENT)
    };
    let count = t.counted.then(|| count_cell(t, shown_row, c));
    cells::grid_row(wash, c)
        .child(mark_cell(t, shown_row))
        .children(count)
        .children((0..COLUMNS.len()).map(|column| cell(t, shown_row, column, c)))
}

fn grid_key(s: &State, shown_row: usize) -> Cow<'_, str> {
    match s.pin_table.as_ref() {
        Some(t) => Cow::Owned(row_key(t, shown_row)),
        None => Cow::Borrowed("missing"),
    }
}

fn header(t: &PinTable, c: &Colors) -> El {
    let heads = COLUMNS.iter().enumerate().map(|(at, column)| {
        let title = if column.kind == Kind::Length { format!("{} ({})", column.label, t.length_unit()) } else { column.label.to_owned() };
        sized(row().h(GRID_HEAD_H).px(space::ROW_PAD).items_center().child(text(title).font(ty::MICRO).color(c.ink).max_lines(2)), at)
    });
    let count = t.counted.then(|| row().w(COUNT_W).shrink().h(GRID_HEAD_H).px(space::ROW_PAD).items_center().child(text("Pins").font(ty::MICRO).color(c.ink)));
    cells::head_row(GRID_HEAD_H, c).child(el().w(MARK_W).shrink()).children(count).children(heads)
}

fn grid(t: &PinTable, c: &Colors) -> El {
    let count = t.layout.len();
    if count == 0 {
        let (title, hint) = if t.rows.is_empty() {
            ("This symbol has no pins", "Add pin puts the first row in the table.")
        } else {
            ("No pin matches the filters", "Clear a filter to see the other pins.")
        };
        return cells::empty(title, hint, c);
    }
    let rows = col().key("pins-rows").growth(GrowthSpec::default()).virtual_rows(count, ROW_H, grid_key, grid_row);
    let content = col().w(total_width(t)).grow(1.0).min_h(0.0).child(header(t, c)).child(crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0)).child(rows));
    col().key("pins-scroll").scroll_x().scroll_edge_fade(24.0).w_full().grow(1.0).min_h(0.0).child(content)
}

fn summary(t: &PinTable, c: &Colors) -> El {
    let numbers = t.numbers();
    let count = t.rows.len();
    let duplicates = numbers.get_duplicates();
    let facts = [
        ("Pin numbers", numbers.get_summary()),
        ("Pins", count.to_string()),
        ("Duplicate pins", duplicates.clone()),
    ];
    let items = facts.into_iter().map(|(label, value)| cells::fact(label, value, label == "Duplicate pins" && duplicates != "none", c));
    cells::summary_bar(c).children(items)
}

fn filters(t: &PinTable, c: &Colors) -> El {
    let k = &t.kit;
    let group = Checkbox::new(t.by_name).label("Group by name").on_toggle(|s: &mut State| s.pin_table_group_by_name()).build(k).key("pins-group-name");
    let selected = Button::new("Group selected pins")
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Regular)
        .disabled(t.marked.len() < 2)
        .on_press(|s: &mut State| s.pin_table_group_selected())
        .build(k)
        .key("pins-group-selected");
    let hint = (t.marked.len() < 2).then(|| text("Tick two rows to group them.").font(ty::LABEL).color(c.ink_muted));
    let unit = Checkbox::new(t.by_unit).label("Current unit only").on_toggle(|s: &mut State| s.pin_table_filter(Filter::Unit)).build(k).key("pins-filter-unit");
    let body = Checkbox::new(t.by_body).label("Current body style only").on_toggle(|s: &mut State| s.pin_table_filter(Filter::Body)).build(k).key("pins-filter-body");
    let picked = Checkbox::new(t.by_selection).label("Selected pins only").on_toggle(|s: &mut State| s.pin_table_filter(Filter::Selection)).build(k).key("pins-filter-selection");
    row()
        .key("pins-filters")
        .h(44.0)
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .gap(16.0)
        .items_center()
        .scroll_x()
        .scroll_edge_fade(24.0)
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(group)
        .child(selected)
        .children(hint)
        .child(spacer())
        .child(unit)
        .child(body)
        .child(picked)
}

fn transfer(t: &PinTable, c: &Colors) -> El {
    let k = &t.kit;
    let export = SegmentedControl::new(&["All pins", "Only shown pins"], Some(usize::from(t.export_shown_only)))
        .label("Export")
        .fit()
        .on_pick(|s: &mut State, index, _| table(s).export_shown_only = index == 1)
        .build(k)
        .key("pins-export-scope");
    let import = SegmentedControl::new(&["Replace all existing pins", "Append to existing pins"], Some(usize::from(!t.import_replace)))
        .label("Import")
        .fit()
        .on_pick(|s: &mut State, index, _| table(s).import_replace = index == 0)
        .build(k)
        .key("pins-import-mode");
    let small = |label: &'static str, key: &'static str, press: fn(&mut State, &mut Tx)| Button::new(label).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press_tx(press).build(k).key(key);
    row()
        .key("pins-transfer")
        .h(48.0)
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .gap(8.0)
        .items_center()
        .scroll_x()
        .scroll_edge_fade(24.0)
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(text("Export").font(ty::LABEL_STRONG).color(c.ink))
        .child(export)
        .child(small("To file\u{2026}", "pins-export-file", |s, tx| s.pin_table_export(true, tx)))
        .child(small("To clipboard", "pins-export-clipboard", |s, tx| s.pin_table_export(false, tx)))
        .child(spacer())
        .child(text("Import").font(ty::LABEL_STRONG).color(c.ink))
        .child(import)
        .child(small("From file\u{2026}", "pins-import-file", |s, tx| s.pin_table_import(true, tx)))
        .child(small("From clipboard", "pins-import-clipboard", |s, tx| s.pin_table_import(false, tx)))
}

fn pending(t: &PinTable, c: &Colors) -> Option<El> {
    let pending = t.pending.as_ref()?;
    let k = &t.kit;
    let messages = pending.messages.join("  ");
    Some(
        row()
            .key("pins-import-errors")
            .px(16.0)
            .py(8.0)
            .gap(12.0)
            .items_center()
            .fill(c.error.alpha(0.1))
            .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
            .role("alert")
            .label("Errors")
            .child(text(messages.clone()).font(ty::LABEL).color(c.error).min_w(0.0).shrink().truncate().help_when_truncated(messages))
            .child(spacer())
            .child(Button::new("Import anyway").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|s: &mut State| s.pin_table_import_answer(true)).build(k).key("pins-import-anyway"))
            .child(Button::new("Cancel import").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|s: &mut State| s.pin_table_import_answer(false)).build(k).key("pins-import-discard")),
    )
}

pub fn view(s: &State, t: &PinTable, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let content = col().w_full().h_full().min_h(0.0).child(summary(t, c)).child(filters(t, c)).child(transfer(t, c)).children(pending(t, c)).child(grid(t, c));
    let spec = dialog_shell::Spec {
        key: "pin-table",
        scrim: "pin-table-scrim",
        content: "pin-table-content",
        subject: Some(format!("{} \u{b7} {}", t.library, t.symbol)),
        width: dialog_shell::Width::Wide { ideal: WIDTH, max: WIDTH * 1.4 },
        height_hint: Some(HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H),
        ..crate::dialogs::sheet_spec(super::TITLE, State::close_pin_table)
    };
    let (summary, error) = cells::outcome(t.status.as_ref(), t.changed());
    let delete_label = match t.marked.len() {
        0 | 1 => "Delete pin".to_owned(),
        count => format!("Delete {count} pins"),
    };
    let delete = dialog_shell::Action::new("pins-delete", delete_label, |s: &mut State, _tx| s.pin_table_delete()).danger();
    let delete = if t.layout.is_empty() { delete.disabled("Select a pin first") } else { delete };
    let footer = dialog_shell::Footer::Actions {
        summary,
        error,
        extra: vec![
            dialog_shell::Action::new("pins-add", "Add pin", |s: &mut State, _tx| s.pin_table_add()),
            delete,
        ],
        cancel: Some(("Cancel", State::close_pin_table)),
        primary: dialog_shell::Primary::Ready { key: "pins-ok".to_owned(), label: "Save pin changes".to_owned(), press: State::pin_table_ok },
    };
    dialog_shell::dialog(s, window, spec, dialog_shell::Body::Fill(content), footer)
}
