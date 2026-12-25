// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_fp_edit_pad_table_base.cpp: the summary, the grid of pads and the buttons of the dialog in Kelvin's look.

use crate::shell::chrome::Cut;
use std::borrow::Cow;

use rune::{Cursor, El, GrowthSpec, Key, KeyEvent, Tx, col, el, row, spacer, text};
use super::{COLUMNS, Kind, NUMBER, PadTable, cell_key, row_key, table};
use crate::cells::{self, ROW_H};
use crate::shell::State;
use crate::shell::dialog_shell;
use crate::shell::model::typed_text;
use crate::theme::{Colors, space, text as ty};

const WIDTH: f32 = 1200.0;
const HEIGHT: f32 = 620.0;
const GRID_HEAD_H: f32 = 30.0;
pub(super) const EDIT: &str = "pads-cell-edit";
const WIDTHS: [Option<f32>; 11] = [
    Some(72.0),
    Some(112.0),
    Some(168.0),
    Some(92.0),
    Some(92.0),
    Some(84.0),
    Some(84.0),
    Some(84.0),
    Some(84.0),
    Some(140.0),
    Some(132.0),
];

fn total_width() -> f32 {
    WIDTHS.iter().map(|width| width.unwrap_or(120.0)).sum::<f32>() + 16.0
}

fn sized(e: El, column: usize) -> El {
    cells::sized(e, WIDTHS[column], 120.0)
}

pub(crate) fn cell_keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match &ev.key {
        Key::Up => s.pad_table_step(-1, 0, tx),
        Key::Down => s.pad_table_step(1, 0, tx),
        Key::Left => s.pad_table_step(0, -1, tx),
        Key::Right => s.pad_table_step(0, 1, tx),
        Key::Enter | Key::Function(2) => {
            let (row, column) = table(s).active;
            s.pad_table_begin(row, column, None, tx);
        }
        Key::Text(t) if (ev.mods.cmd || ev.mods.ctrl) && !ev.mods.alt && matches!(t.as_str(), "c" | "x" | "v") => match t.as_str() {
            "v" => s.pad_table_paste(tx),
            other => s.pad_table_copy(tx, other == "x"),
        },
        _ => match typed_text(ev) {
            Some(" ") => {
                let (row, column) = table(s).active;
                s.pad_table_begin(row, column, None, tx);
            }
            Some(typed) => {
                let (row, column) = table(s).active;
                if !matches!(COLUMNS[column].kind, Kind::Choice(_)) {
                    s.pad_table_begin(row, column, Some(typed), tx);
                }
            }
            None => return false,
        },
    }
    true
}

fn cell(t: &PadTable, at: usize, column: usize, c: &Colors) -> El {
    let spec = &COLUMNS[column];
    if t.cell == Some((at, column)) {
        let invalid = t.invalid == Some((at, column));
        let mut input = cells::editor(&t.edit, EDIT, spec.label, invalid, c)
            .invalid(invalid)
            .on_edit(|s: &mut State| &mut table(s).edit)
            .on_input_key(cells::commit_keys(State::pad_table_commit, State::pad_table_cancel));
        if let Some((message, true)) = t.status.as_ref().filter(|_| invalid) {
            let hint = if matches!(spec.kind, Kind::Length) { format!(" Type a number in {}, or add mm, mil or in.", t.length_unit()) } else { String::new() };
            input = input.description(format!("{message}{hint}"));
        }
        return sized(input, column);
    }
    let draft = &t.rows[at];
    let shown = t.shown_text(column, &draft.cells[column]);
    let changed = draft.cells[column] != draft.original[column];
    let active = t.active == (at, column);
    let duplicate = column == NUMBER && t.is_duplicate(at);
    let locked = matches!(column, super::DRILL_X | super::DRILL_Y) && !t.drill_editable(at);
    let ink = if duplicate { c.error } else if locked { c.ink_muted } else if changed { c.accent } else { c.ink };
    let flips = matches!(spec.kind, Kind::Choice(_));
    let face = if flips { ty::LABEL } else { ty::FIGURE };
    let body = text(shown.clone()).font(face).color(ink).truncate().help_when_truncated(shown.clone());
    sized(cells::frame(cell_key(at, column), active, c).child(body), column)
        .cursor(if flips { Cursor::Pointer } else { Cursor::Text })
        .focus_ring(1.5, -1.5, c.accent)
        .label(cell_label(spec.label, &shown, changed, duplicate, locked))
        .on_press_tx(move |s: &mut State, tx| {
            s.pad_table_commit(0, 0, tx);
            if table(s).cell.is_some() {
                return;
            }
            if flips || table(s).active == (at, column) {
                s.pad_table_begin(at, column, None, tx);
            } else {
                s.pad_table_activate(at, column, tx);
            }
        })
        .on_key(cell_keys)
}

fn cell_label(label: &str, shown: &str, changed: bool, duplicate: bool, locked: bool) -> String {
    let mut spoken = format!("{label}: {shown}");
    if duplicate {
        spoken.push_str(", duplicate pad number");
    }
    if locked {
        spoken.push_str(", drill is not used by this pad type");
    }
    if changed {
        spoken.push_str(", changed");
    }
    spoken
}

fn grid_row(s: &State, at: usize) -> El {
    let c = &s.theme.c;
    let Some(t) = s.pad_table.as_ref() else { return el() };
    if at >= t.rows.len() {
        return el();
    }
    let wash = if t.is_duplicate(at) { c.error.alpha(0.12) } else { crate::shell::chrome::stripe(s, at, rune::Color::TRANSPARENT) };
    cells::grid_row(wash, c).children((0..COLUMNS.len()).map(|column| cell(t, at, column, c)))
}

fn grid_key(_: &State, at: usize) -> Cow<'_, str> {
    Cow::Owned(row_key(at))
}

fn header(c: &Colors) -> El {
    let heads = COLUMNS.iter().enumerate().map(|(at, column)| {
        sized(row().h(GRID_HEAD_H).help(column.label).px(space::ROW_PAD).items_center().child(Cut::Tail.text(column.label).font(ty::LABEL_STRONG).color(c.ink)), at)
    });
    cells::head_row(GRID_HEAD_H, c).children(heads)
}

fn grid(t: &PadTable, c: &Colors) -> El {
    let count = t.rows.len();
    if count == 0 {
        return cells::empty("This footprint has no pads", "Place pads in the footprint editor to list them here.", c);
    }
    let rows = col().key("pads-rows").growth(GrowthSpec::default()).virtual_rows(count, ROW_H, grid_key, grid_row);
    let content = col().w(total_width()).grow(1.0).min_h(0.0).child(header(c)).child(crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0)).child(rows));
    col().key("pads-scroll").scroll_x().scroll_edge_fade(24.0).w_full().grow(1.0).min_h(0.0).child(content)
}

fn summary(t: &PadTable, c: &Colors) -> El {
    let numbers = t.numbers();
    let duplicates = numbers.get_duplicates();
    let facts = [("Pad numbers", numbers.get_summary()), ("Pad count", t.rows.len().to_string()), ("Duplicate pads", duplicates.clone())];
    let items = facts.into_iter().map(|(label, value)| cells::fact(label, value, label == "Duplicate pads" && duplicates != "none", c));
    cells::summary_bar(c)
        .children(items)
        .child(spacer())
        .child(text(format!("Lengths in {}, delay in ps", t.length_unit())).font(ty::LABEL).color(c.ink))
}

pub fn view(s: &State, t: &PadTable, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let content = col().w_full().h_full().min_h(0.0).child(summary(t, c)).child(grid(t, c));
    let spec = dialog_shell::Spec {
        key: "pad-table",
        scrim: "pad-table-scrim",
        content: "pad-table-content",
        subject: Some(t.document.clone()),
        width: dialog_shell::Width::Wide { ideal: WIDTH, max: WIDTH * 1.4 },
        height_hint: Some(HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H),
        ..crate::dialogs::sheet_spec(super::TITLE, State::close_pad_table)
    };
    let (summary, error) = cells::outcome(t.status.as_ref(), t.changed());
    let footer = dialog_shell::Footer::Actions {
        summary,
        error,
        extra: Vec::new(),
        cancel: Some(("Cancel", State::close_pad_table)),
        primary: dialog_shell::Primary::Ready { key: "pads-ok".to_owned(), label: "Save pad changes".to_owned(), press: State::pad_table_ok },
    };
    dialog_shell::dialog(s, window, spec, dialog_shell::Body::Fill(content), footer)
}
