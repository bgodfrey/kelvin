// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_fields_table_base.cpp, the Edit tab: the fields and the toolbar and the grid of the dialog in Kelvin's look.

use crate::shell::chrome::{Cut, Weight, button, ellipsis, icon_button};
use crate::shell::search_pane::chip;
use std::borrow::Cow;
use std::rc::Rc;

use rune::{Color, Cursor, Drag, El, GrowthSpec, Key, KeyEvent, Phase, TextEdit, Tx, col, el, icon, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Menu, MenuItem, TextInput, glyphs};

use super::export::Tab;
use super::range::cell_under;
use super::export_view;
use super::variants;
use super::columns::{LEAST_W, Lifted};
use super::supply::{Known, NAMES, Supplies, price_text, total_text};
use super::{CellTool, Column, FieldsTable, Place, Row, Step, cell_key, row_key, table};
use crate::cells::{self, ROW_H};
use crate::shell::model::typed_text;
use crate::shell::keymap::Action;
use crate::shell::{State, View, icons};
use crate::theme::{Colors, motion, radius, space, text as ty};

const FOOT_H: f32 = ROW_H;
const NOT_IN_BOM: (&str, &str) = ("Not in BOM", "Excluded from BOM");
const FIND_W: f32 = 240.0;
const TOOL_H: f32 = space::ICON_BUTTON;
pub(super) const FIND: &str = "fields-find";
const BOARDS_W: f32 = 56.0;
const BOARDS_CRAMPED_W: f32 = 36.0;
const SUPPLY_W: f32 = 92.0;
const FIND_LEAST_W: f32 = 150.0;
const FIND_CRAMPED_W: f32 = 100.0;
const CHAR_W: f32 = 6.8;
const BUTTON_CHAR_W: f32 = 7.4;
const BUTTON_PAD: f32 = 26.0;
const EYE_W: f32 = 20.0;

type Fit = Option<Rc<[(usize, f32)]>>;
const NARROWEST: f32 = 700.0;
const HANDLE_W: f32 = 6.0;
const DRAGGED: f32 = 8.0;
const GRID_HEAD_H: f32 = ROW_H;
pub(super) const EXPANDER_W: f32 = 20.0;
const EDIT: &str = "fields-cell-edit";

fn grid_row(s: &State, i: usize, fit: &Fit) -> El {
    let c = &s.theme.c;
    let Some(t) = s.fields_table.as_ref() else { return el() };
    let Some(r) = t.rows.get(i) else { return el() };
    let shown = t.shown();
    let count = shown.len();
    let widths: Rc<[(usize, f32)]> = head_widths(t).into();
    let cells = shown.into_iter().enumerate().map(|(place, (column_at, column))| {
        let face = with_pointer(cell(s, t, i, column_at, column, count, fit), t, (i, column_at), &widths);
        if place > 0 || !t.grouped {
            return slid(face, t, column_at, c);
        }
        slid(sized(row().items_center().child(expander(s, r.place, i)).child(face.w_full().min_w(0.0).grow(1.0)), column, column_at, count, t, fit), t, column_at, c)
    });
    let active = t.active.0 == i;
    let line = row().h(ROW_H).grow(1.0).min_w(0.0).items_center().px(space::STRIP_PAD).radius(radius::ROW).fill(if active { c.accent_wash } else { crate::shell::chrome::stripe(s, i, Color::TRANSPARENT) }).hover(c.hover).press(c.hover).children(cells).children(supply_cells(s, t, r));
    row().h(ROW_H).px(space::STRIP_PAD).child(line)
}

fn slid(e: El, t: &FieldsTable, at: usize, c: &Colors) -> El {
    let Some(lifted) = &t.lifted else { return e };
    let e = e.offset(lifted.shift(at), 0.0);
    if at == lifted.from { e.offset_motion(motion::AT_ONCE).h(ROW_H).radius(radius::MARK).fill(c.raised).border_sides([0.0, 0.5, 0.0, 0.5], c.edge).paint_order(1) } else { e.offset_motion(motion::MODERATE) }
}

fn expander(s: &State, place: Place, at: usize) -> El {
    let c = &s.theme.c;
    let base = el().size(if place == Place::Child { 2.0 * EXPANDER_W } else { EXPANDER_W }, ROW_H).shrink();
    if matches!(place, Place::Single | Place::Child) {
        return base;
    }
    let base = base.radius(radius::TIP);
    let open = place == Place::Expanded;
    let words = s.tr(if open { "Collapse the group" } else { "Expand the group" });
    base.key(format!("fields-expand-{at}"))
        .center()
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(words)
        .expanded(open)
        .child(icon(if open { &icons::CHEVRON_DOWN } else { &icons::FORWARD }, 12.0).color(c.ink_muted))
        .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            s.fields_table_commit(Step::Stay, tx);
            s.fields_table_expand(at, !open);
        })
}

fn supply_columns(t: &FieldsTable, supplies: &Supplies) -> Vec<usize> {
    if t.parts.is_empty() || !supplies.knows_any(&t.parts) { Vec::new() } else { (0..NAMES.len()).filter(|&at| supplies.shown[at]).collect() }
}

fn supply_cells(s: &State, t: &FieldsTable, r: &Row) -> Vec<El> {
    let (c, supplies) = (&s.theme.c, &s.workspace.supplies);
    let columns = supply_columns(t, supplies);
    if columns.is_empty() {
        return Vec::new();
    }
    let known = t.known(r, supplies);
    let muted = |words: &str| (s.tr(words).to_owned(), c.ink_muted);
    let money = |value: Option<f64>, words: fn(f64) -> String| value.map_or_else(|| muted("No price"), |value| (words(value), c.ink));
    let cells: [(String, Color); 3] = match &known {
        Known::Nothing => [muted("\u{2014}"), muted(""), muted("")],
        Known::NotFetched => [muted("\u{2014}"), muted(""), muted("")],
        Known::NotSold => [muted("Not listed"), muted(""), muted("")],
        Known::Sold { stock, short, unit, total } => [(stock.to_string(), if *short { c.error } else { c.ink }), money(*unit, price_text), money(*total, total_text)],
        Known::Mixed { total } => [muted("Mixed"), muted(""), total.map_or_else(|| muted(""), |total| (total_text(total), c.ink))],
    };
    let help = match known {
        Known::Sold { short: true, .. } => Some("The stock does not cover this line."),
        Known::NotFetched => Some("Not read yet. Press Update prices."),
        _ => None,
    };
    let face = |at: usize| {
        let (words, color) = &cells[at];
        let words = text(words.clone()).font(ty::FIGURE).color(*color);
        let words = match help.filter(|_| at == 0) {
            Some(help) => words.help(s.tr(help)),
            None => words,
        };
        row().w(SUPPLY_W).shrink().px(space::ROW_PAD).justify_end().child(words)
    };
    columns.into_iter().map(face).collect()
}

fn width(column: &Column, t: &FieldsTable) -> Option<f32> {
    if let Some(chosen) = t.widths.get(&column.name).filter(|chosen| **chosen > 0) {
        return Some((*chosen as f32).max(LEAST_W));
    }
    match column.name.as_str() {
        "Reference" => Some(t.reference_w),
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

fn min_total(t: &FieldsTable, supplies: &Supplies, fit: &Fit) -> f32 {
    let shown = t.shown();
    if let Some(fit) = fit {
        return fit.iter().map(|(_, width)| width).sum::<f32>() + 2.0 * space::ROW_PAD + supply_columns(t, supplies).len() as f32 * SUPPLY_W;
    }
    let floor = floor(shown.len());
    shown.iter().map(|(_, column)| width(column, t).unwrap_or(floor)).sum::<f32>() + 16.0 + supply_columns(t, supplies).len() as f32 * SUPPLY_W
}

fn fit_of(s: &State, t: &FieldsTable, room: f32) -> Fit {
    let supplies = &s.workspace.supplies;
    supplies.fit.then(|| t.fitted(|column| s.heading(column), s.tr_as(NOT_IN_BOM.0, NOT_IN_BOM.1), room - 2.0 * space::ROW_PAD - supply_columns(t, supplies).len() as f32 * SUPPLY_W).into())
}

fn sized(e: El, column: &Column, at: usize, shown: usize, t: &FieldsTable, fit: &Fit) -> El {
    if let Some((_, width)) = fit.as_ref().and_then(|fit| fit.iter().find(|(column, _)| *column == at)) {
        return e.w(*width).shrink();
    }
    let floor = floor(shown);
    match width(column, t) {
        Some(w) => e.w(w).shrink(),
        None if column.name == "Footprint" => e.grow(2.0).min_w(floor),
        None => e.grow(1.0).min_w(floor),
    }
}

fn cell_keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    table(s).cell_dragged = false;
    let top = ev.mods.cmd || ev.mods.ctrl;
    let row = table(s).active.0;
    match &ev.key {
        Key::Right if ev.mods.alt => s.fields_table_expand(row, true),
        Key::Left if ev.mods.alt => s.fields_table_expand(row, false),
        Key::Up if ev.mods.shift => s.fields_table_extend_step(-1, 0, tx),
        Key::Down if ev.mods.shift => s.fields_table_extend_step(1, 0, tx),
        Key::Left if ev.mods.shift => s.fields_table_extend_step(0, -1, tx),
        Key::Right if ev.mods.shift => s.fields_table_extend_step(0, 1, tx),
        Key::Enter if top => s.fields_table_cell_tool(),
        Key::Command('a') => s.fields_table_select_all(),
        Key::Command('c') => s.fields_table_copy(false, tx),
        Key::Command('x') => s.fields_table_copy(true, tx),
        Key::Command('v') => tx.read_clipboard(|s: &mut State, content, _| s.fields_table_paste_content(content)),
        Key::Command('s') => s.fields_table_save(),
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

fn cell_tool(s: &State, tool: CellTool) -> El {
    let c = &s.theme.c;
    let (glyph, words) = match tool {
        CellTool::Footprint => (&icons::MORE, "Choose footprint..."),
        CellTool::Document => (&icons::FORWARD, "Open the document"),
    };
    let words = ellipsis(s.tr(words));
    crate::shell::chrome::icon_button(c, "fields-cell-tool".into(), glyph, ROW_H - 6.0, false).role("button").label(words.clone()).help(words).on_press(|s: &mut State| s.fields_table_cell_tool())
}

fn out_mark(s: &State, r: &Row) -> Option<El> {
    let words = if r.out_of_bom() { s.tr_as(NOT_IN_BOM.0, NOT_IN_BOM.1).to_owned() } else { s.tr_with("%s not in BOM", &[&r.excluded.to_string()]) };
    (r.excluded > 0).then(|| text(words).font(ty::MICRO).color(s.theme.c.ink_muted).shrink().help(s.tr("Excluded from the BOM: left out of the export, the count and the cost.")))
}

pub(super) fn variant_mark(c: &Colors) -> El {
    el().size(space::STRIP_PAD, space::STRIP_PAD).shrink().radius(radius::FULL).fill(c.accent)
}

fn cell(s: &State, t: &FieldsTable, row_at: usize, column_at: usize, column: &Column, columns: usize, fit: &Fit) -> El {
    let c = &s.theme.c;
    let heading = s.heading(column);
    let Some(r) = t.rows.get(row_at) else { return el() };
    let raw = r.cells.get(column_at).map_or("", String::as_str);
    let shown = r.resolved.get(column_at).map_or(raw, String::as_str);
    let editing = t.cell == Some((row_at, column_at));
    if editing {
        let invalid = t.invalid == Some((row_at, column_at));
        let input = cells::editor(&t.edit, EDIT, heading, invalid, c)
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
            Some(status) => input.description(&status.text),
            None => input,
        };
        return sized(input, column, column_at, columns, t, fit);
    }
    let active = t.active == (row_at, column_at);
    let mixed = shown == "-- mixed values --";
    let inherited = r.inherited.get(column_at) == Some(&true);
    let overridden = r.overridden.get(column_at) == Some(&true);
    let out = r.out_of_bom();
    let ink = if mixed || column.derived() || inherited || out { c.ink_muted } else { c.ink };
    let label = if column.attribute() {
        match shown {
            "1" => s.tr("Yes"),
            "0" => s.tr("No"),
            other => s.tr(other),
        }
    } else if mixed {
        s.tr(shown)
    } else {
        shown
    };
    let face = if column.name == "Reference" || column.name.starts_with("${") && !column.attribute() { ty::FIGURE } else { ty::LABEL };
    let body = text(label).font(face).color(ink).truncate().help_when_truncated(label).grow(1.0).min_w(0.0);
    let body = if raw != shown {
        body.help(raw)
    } else if overridden {
        let default = r.defaults.get(column_at).map_or("", String::as_str);
        let default = match (column.attribute(), default) {
            (_, "") => s.tr("empty"),
            (true, "1") => s.tr("Yes"),
            (true, "0") => s.tr("No"),
            (_, value) => value,
        };
        body.help(s.tr_with("The variant %s has its own value here. Default: %s", &[&t.variants.current, default]))
    } else {
        body
    };
    let flips = column.attribute();
    let body = if mixed { body.help(s.tr("The symbols of this row differ here. Type a value to set all of them.")) } else { body };
    let tool = active.then(|| t.tool_at(row_at, column_at)).flatten().map(|tool| cell_tool(s, tool));
    let frame = cells::frame(cell_key(row_at, column_at), active, c).gap(space::STRIP_PAD).children(overridden.then(|| variant_mark(c))).child(body).children((column.name == "Reference").then(|| out_mark(s, r)).flatten()).children(tool);
    let frame = if t.in_range(row_at, column_at) {
        frame.fill(c.active)
    } else {
        frame
    };
    sized(frame, column, column_at, columns, t, fit)
        .cursor(if column.derived() { Cursor::Default } else { Cursor::Text })
        .focus_ring(1.5, -1.5, c.accent)
        .label(format!("{heading}: {label}"))
        .on_press_tx(move |s: &mut State, tx| {
            if std::mem::take(&mut table(s).cell_dragged) {
                return;
            }
            s.fields_table_commit(Step::Stay, tx);
            if tx.mods().shift {
                s.fields_table_extend(row_at, column_at, tx);
                return;
            }
            if flips || table(s).active == (row_at, column_at) {
                s.fields_table_begin(row_at, column_at, None, tx);
            } else {
                s.fields_table_activate(row_at, column_at, tx);
            }
        })
        .on_key(cell_keys)
}

fn head_widths(t: &FieldsTable) -> Vec<(usize, f32)> {
    t.shown().iter().map(|(at, _)| (*at, rune::memo::layout_size(&format!("fields-head-{at}")).map_or(FLOOR, |[w, _]| w))).collect()
}

fn with_pointer(face: El, t: &FieldsTable, from: (usize, usize), widths: &Rc<[(usize, f32)]>) -> El {
    if t.cell == Some(from) {
        return face;
    }
    let (widths, rows) = (widths.clone(), t.rows.len());
    face.on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| {
        if s.fields_table.is_none() {
            return;
        }
        match d.phase {
            Phase::Down => table(s).cell_dragged = false,
            Phase::Move => {
                tx.instant();
                s.fields_table_drag(from, cell_under(&widths, from, [d.x, d.y], ROW_H, rows), tx);
            }
            Phase::Up => {}
        }
    })
    .on_secondary_press(move |s: &mut State, at, tx| s.fields_table_cell_menu(from.0, from.1, [at.x, at.y], tx))
}

fn grid_key(s: &State, i: usize) -> Cow<'_, str> {
    let Some(t) = s.fields_table.as_ref() else { return Cow::Borrowed("missing") };
    Cow::Owned(row_key(t, i))
}

fn resizer(s: &State, at: usize, all: &[(usize, f32)], label: &str) -> El {
    let c = &s.theme.c;
    let current = all.iter().find(|(shown, _)| *shown == at).map_or(FLOOR, |(_, w)| *w);
    let (all, held): (Rc<[(usize, f32)]>, Rc<[(usize, f32)]>) = (all.into(), all.into());
    el().key(format!("fields-size-{at}"))
        .pin(None, Some(0.0), Some(0.0), Some(0.0))
        .w(HANDLE_W)
        .hover(c.active)
        .press(c.pressed)
        .cursor(Cursor::ResizeColumn)
        .focusable(true)
        .role("separator")
        .label(s.tr_with("Width of %s", &[label]))
        .on_key(move |s: &mut State, ev: &KeyEvent, _| {
            let change = match ev.key {
                Key::Left => -16.0,
                Key::Right => 16.0,
                _ => return false,
            };
            s.fields_table_hold_widths(&held);
            s.fields_table_resize(at, Some(current + change));
            s.fields_table_keep_widths();
            true
        })
        .on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| {
            tx.instant();
            if d.phase == Phase::Down {
                d.data = current;
                return;
            }
            if d.dx != 0.0 || d.clicks == 2 {
                s.fields_table_hold_widths(&all);
            }
            if d.clicks == 2 {
                s.fields_table_resize(at, None);
            } else if d.cancelled() {
                s.fields_table_resize(at, Some(d.data));
            } else if d.dx != 0.0 {
                s.fields_table_resize(at, Some(d.data + d.dx));
            }
            if d.phase == Phase::Up {
                s.fields_table_keep_widths();
            }
        })
}

fn expand_all(s: &State, t: &FieldsTable) -> El {
    let c = &s.theme.c;
    let open = t.all_expanded();
    let words = if open { s.tr_as("Collapse all groups", "Collapse All") } else { s.tr_as("Expand all groups", "Expand All") };
    el().key("fields-expand-all")
        .size(EXPANDER_W, ROW_H)
        .ml(-space::ROW_PAD)
        .mr(crate::theme::step::S1H)
        .shrink()
        .center()
        .radius(radius::TIP)
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("button")
        .label(words)
        .help(words)
        .child(icon(if open { &icons::CHEVRON_DOWN } else { &icons::FORWARD }, 12.0).color(c.ink_muted))
        .on_press(|s: &mut State| s.fields_table_expand_all())
}

fn header(s: &State, t: &FieldsTable, fit: &Fit) -> El {
    let (c, supplies) = (&s.theme.c, &s.workspace.supplies);
    let sorted = t.sorted_by();
    let first = t.shown().first().map_or(0, |(at, _)| *at);
    let columns = t.shown().len();
    let widths = head_widths(t);
    let heads = t.shown().into_iter().map(|(at, column)| {
        let widths = widths.clone();
        let heading = s.heading(column);
        let place = sorted.filter(|(current, _)| *current == at);
        let arrow = place.map(|(_, ascending)| crate::shell::chrome::sort_mark(c, ascending));
        let label = Cut::Tail.text(heading).help_when_truncated(heading).font(ty::LABEL_STRONG).color(if place.is_some() { c.ink } else { c.ink_muted });
        let head = row().key(format!("fields-head-{at}")).h(GRID_HEAD_H).px(space::ROW_PAD).gap(crate::theme::step::HALF).items_center().radius(radius::ROW).children((at == first && t.grouped).then(|| expand_all(s, t))).child(label).children(arrow).child(resizer(s, at, &widths, heading));
        let head = sized(head, column, at, columns, t, fit).on_drag(move |s: &mut State, d: &mut Drag, tx: &mut Tx| {
            let t = table(s);
            t.head_dragged = d.phase != Phase::Down && (t.head_dragged || d.dx.abs() > DRAGGED);
            t.lifted = t.head_dragged.then(|| Lifted::new(&widths, at, d.dx)).flatten();
            if d.phase == Phase::Up
                && let Some(lifted) = t.lifted.take()
                && !d.cancelled()
            {
                tx.instant();
                s.fields_table_move_column(at, lifted.to);
            }
        });
        let head = slid(head, t, at, c);
        if column.name == "${ITEM_NUMBER}" {
            return head;
        }
        head.hover(c.hover).press(c.pressed).cursor(if t.lifted.is_some() { Cursor::Grabbing } else { Cursor::Pointer }).focusable(true).role("button").label(s.tr_with("Sort by %s", &[s.heading_in("Sort by %s", column)])).on_key(|s: &mut State, _: &KeyEvent, _| {
            table(s).head_dragged = false;
            false
        }).on_press(move |s: &mut State| {
            if !std::mem::take(&mut table(s).head_dragged) {
                s.fields_table_sort(at);
            }
        })
    });
    row().h(GRID_HEAD_H).px(space::ROW_PAD).items_center().border_sides([0.0, 0.0, 0.5, 0.0], c.rule).children(heads).children(supply_columns(t, supplies).into_iter().map(|at| row().w(SUPPLY_W).shrink().px(space::ROW_PAD).justify_end().child(Cut::Tail.text(s.tr(NAMES[at])).min_w(0.0).font(ty::LABEL_STRONG).color(c.ink_muted))))
}

fn grid(s: &State, t: &FieldsTable, fit: &Fit, room: f32) -> El {
    let (c, supplies) = (&s.theme.c, &s.workspace.supplies);
    if t.rows.is_empty() {
        let searching = !t.find.text.trim().is_empty() && !t.groups.is_empty();
        let (title, hint) = if searching {
            (s.tr_with("Nothing matches \u{201c}%s\u{201d}", &[t.find.text.trim()]), "The search looks in the references and in every field of the symbols.")
        } else if !t.filter.text.trim().is_empty() {
            (s.tr_with("No reference matches %s", &[t.filter.text.trim()]), "Table Options in the sidebar has the filter of the view.")
        } else {
            (s.tr("No symbols").to_owned(), "The schematic has no symbol in this scope.")
        };
        let clear = searching.then(|| {
            Button::new(s.tr("Clear the search")).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|s: &mut State| s.fields_table_stop_finding()).build(&t.kit).key("fields-clear-filter")
        });
        return col().grow(1.0).center().gap(8.0).child(text(title).font(ty::BODY_STRONG).color(c.ink)).child(text(s.tr(hint)).font(ty::LABEL).color(c.ink_muted)).children(clear);
    }
    if t.shown().is_empty() {
        return col().grow(1.0).center().gap(4.0).child(text(s.tr("No column is shown")).font(ty::BODY_STRONG).color(c.ink)).child(text(s.tr("Show a field with its eye in the sidebar.")).font(ty::LABEL).color(c.ink_muted));
    }
    let shared = fit.clone();
    let rows = col().key("fields-rows").growth(GrowthSpec::default()).virtual_rows(t.rows.len(), ROW_H, grid_key, move |s: &State, i| grid_row(s, i, &shared));
    let content = col().grow(1.0).min_h(0.0).child(header(s, t, fit)).child(crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0)).child(rows));
    let total = min_total(t, supplies, fit);
    col().key("fields-scroll").scroll_x().scroll_edge_fade(24.0).w_full().grow(1.0).min_h(0.0).child(content.w(if total > room + 1.0 { total } else { room }))
}

fn finder(s: &State, t: &FieldsTable, width: f32) -> El {
    let c = &s.theme.c;
    let searching = !t.find.text.is_empty();
    let input = TextInput::new(&t.find)
        .plain()
        .width(None)
        .label(s.tr("Search the table"))
        .placeholder(s.tr("Search any field"))
        .text_style(ty::LABEL)
        .height(TOOL_H)
        .on_edit(|s: &mut State| &mut table(s).find)
        .on_change(|s: &mut State, _| s.fields_table_find())
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            let t = table(s);
            match ev.key {
                Key::Escape if !t.find.text.is_empty() => s.fields_table_stop_finding(),
                Key::Down | Key::Enter if !t.rows.is_empty() => {
                    let (row, column) = t.active;
                    tx.scroll_into_view(row_key(t, row));
                    tx.focus_when_shown(cell_key(row, column), true);
                }
                _ => return false,
            }
            true
        })
        .build(&t.kit)
        .key(FIND)
        .grow(1.0)
        .min_w(0.0)
        .autofocus();
    let clear = searching.then(|| crate::shell::chrome::icon_button(c, "fields-find-clear".into(), &glyphs::CLOSE, space::ICON_BUTTON, false).role("button").label(s.tr("Clear the search")).help(s.tr("Clear the search")).on_press(|s: &mut State| s.fields_table_stop_finding()));
    row()
        .w(width)
        .h(TOOL_H)
        .shrink()
        .pl(space::ROW_PAD)
        .items_center()
        .radius(radius::BUTTON)
        .fill(c.hover)
        .focus_within_ring(crate::theme::stroke::RING, 0.0, c.focus_ring)
        .child(icon(&glyphs::SEARCH, 14.0).color(c.ink_muted))
        .child(input)
        .children(clear)
}

fn boards(s: &State, t: &FieldsTable, width: f32, c: &Colors) -> El {
    let input = TextInput::new(&s.workspace.supplies.boards)
        .plain()
        .width(Some(width))
        .label(s.tr("Boards"))
        .text_style(ty::LABEL)
        .height(TOOL_H)
        .on_edit(|s: &mut State| &mut s.workspace.supplies.boards)
        .build(&t.kit)
        .key("fields-boards")
        .help(s.tr("The number of boards that the stock and the totals are for."));
    row().h(TOOL_H).pl(space::ROW_PAD).items_center().radius(radius::BUTTON).fill(c.hover).focus_within_ring(crate::theme::stroke::RING, 0.0, c.focus_ring).child(text(s.tr("Boards")).font(ty::LABEL).color(c.ink_muted)).child(input)
}

fn price_words(s: &State) -> (String, &str) {
    match s.workspace.supplies.progress() {
        Some((done, total)) => (s.tr_with("Stop (%s of %s)", &[&done.to_string(), &total.to_string()]), s.tr("Stop reading prices.")),
        None => (s.tr("Update prices").to_owned(), s.tr("Read stock and prices from JLCPCB. Only the part numbers are sent.")),
    }
}

fn shows(s: &State, key: &'static str, words: &str, on: bool, help: &'static str, press: fn(&mut State)) -> El {
    let c = &s.theme.c;
    row().key(key)
        .h(TOOL_H)
        .px(space::ROW_PAD)
        .gap(crate::theme::step::S1H)
        .items_center()
        .radius(radius::BUTTON)
        .fill(if on { c.accent_wash } else { c.hover })
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("switch")
        .checked(on)
        .label(format!("{} {words}", s.tr("Show")))
        .help(s.tr(help))
        .child(icon(if on { &glyphs::EYE } else { &glyphs::EYE_OFF }, 14.0).color(c.ink_muted))
        .child(text(words).font(ty::LABEL).color(if on { c.ink } else { c.ink_muted }))
        .on_press(press)
}

fn chip_with(s: &State, words: String) -> El {
    let c = &s.theme.c;
    row().key("fields-only")
        .h(TOOL_H)
        .px(space::ROW_PAD)
        .gap(space::STRIP_PAD)
        .items_center()
        .radius(radius::BUTTON)
        .fill(c.accent_wash)
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("button")
        .label(s.tr_with("%s. Remove this filter", &[&words]))
        .child(Cut::Tail.text(words).font(ty::LABEL_STRONG).color(c.ink))
        .child(icon(&glyphs::CLOSE, 12.0).color(c.ink_muted))
}

fn button_w(words: &str) -> f32 {
    words.chars().count() as f32 * BUTTON_CHAR_W + BUTTON_PAD
}

fn tool_w(words: &str) -> f32 {
    words.chars().count() as f32 * CHAR_W + 2.0 * space::ROW_PAD
}

fn table_tools(s: &State, t: &FieldsTable, layer: &mut Vec<El>, width: f32) -> El {
    let c = &s.theme.c;
    let (not_in_bom, variant, only_word) = (s.tr_as(NOT_IN_BOM.0, NOT_IN_BOM.1), s.tr_as("Variant", "Variant:"), s.tr_with("Only %s", &[t.filter.text.trim()]));
    let dnp = shows(s, "fields-include-dnp", "DNP", t.includes_dnp(), "Show the symbols marked Do not populate, in the chosen variant. The export follows this choice.", |s| s.fields_table_include(true));
    let excluded = shows(s, "fields-include-bom", not_in_bom, t.includes_excluded_from_bom(), "Show the symbols that are excluded from the BOM. They are never in the export, the count or the cost.", |s| s.fields_table_include(false));
    let regroup = t.loose.then(|| button(&s.theme.kit, "fields-regroup", s.tr("Regroup"), Weight::Secondary).h(space::BUTTON_H).help(s.tr("Sort and group the rows again by their new values.")).on_press(State::fields_table_regroup));
    let only = (!t.filter.text.trim().is_empty()).then(|| {
        chip_with(s, only_word.clone()).help(s.tr("The view keeps only these references, also in the export. Press to see every symbol; Table Options has the filter.")).on_press(|s: &mut State| {
            table(s).filter = TextEdit::new("");
            s.fields_table_filter();
        })
    });
    let place = s.tr(if s.ui.view == View::Board { "Show on board" } else { "Show in schematic" });
    let export_words = s.tr("Export...");
    let export = button(&s.theme.kit, "fields-tab-export", export_words, Weight::Secondary).h(space::BUTTON_H).help(s.tr("See the file that the table gives, and write it.")).on_press(|s: &mut State| s.fields_table_tab(Tab::Export));
    let (label, help) = price_words(s);
    let priced = !t.parts.is_empty();
    let fits = icon_button(c, "fields-fit".into(), &icons::COLUMNS, space::ICON_BUTTON, s.workspace.supplies.fit)
        .role("switch")
        .checked(s.workspace.supplies.fit)
        .label(s.tr("Fit the columns to the window"))
        .help(s.tr("Fit the columns to the window and to what they hold. Sizing a column by hand turns this off."))
        .on_press(State::fields_table_toggle_fit);
    let gap = space::ROW_PAD;
    let filter = t.filter.text.trim();
    let marks = 2.0 * (EYE_W + gap);
    let mut taken = 2.0 * space::EDGE + (tool_w(variant) + tool_w(&variants::shown(s, t.variants.current_label()))).min(variants::CHOICE_W) + gap + tool_w("DNP") + tool_w(not_in_bom) + marks + space::ICON_BUTTON + gap + button_w(export_words) + gap;
    if !filter.is_empty() {
        taken += tool_w(&only_word) + EYE_W + gap;
    }
    if t.loose {
        taken += button_w(s.tr("Regroup")) + gap;
    }
    if priced {
        taken += tool_w(s.tr("Boards")) + BOARDS_W + gap;
    }
    let spare = width - taken - FIND_LEAST_W;
    let more_w = space::ICON_BUTTON + gap;
    let prices_w = if priced { button_w(&label) + gap } else { 0.0 };
    let locate_w = if t.rows.is_empty() { 0.0 } else { button_w(place) + gap };
    let (prices_out, locate_out, left) = if spare >= prices_w + locate_w {
        (true, true, spare - prices_w - locate_w)
    } else if spare >= prices_w + more_w {
        (true, false, spare - prices_w - more_w)
    } else {
        (false, false, spare - more_w)
    };
    let cramped = left < 0.0;
    let find_w = if cramped { (FIND_LEAST_W + left + tool_w(variant)).clamp(FIND_CRAMPED_W, FIND_LEAST_W) } else { (FIND_LEAST_W + left).min(FIND_W) };
    let line = row().grow(1.0).min_w(0.0).gap(gap).items_center().child(finder(s, t, find_w).shrink().min_w(FIND_CRAMPED_W)).child(variants::choice(s, t, !cramped, layer).h(TOOL_H)).child(dnp).child(excluded).child(fits).children(only).children(regroup).child(spacer()).children(priced.then(|| boards(s, t, if cramped { BOARDS_CRAMPED_W } else { BOARDS_W }, c)));
    let line = line.children((priced && prices_out).then(|| button(&s.theme.kit, "fields-prices", &label, Weight::Secondary).h(space::BUTTON_H).help(help).on_press(State::supplies_refresh)));
    if locate_out {
        let locate = (!t.rows.is_empty()).then(|| button(&s.theme.kit, "fields-locate", place, Weight::Secondary).h(space::BUTTON_H).help(s.tr("Go to the symbols of the selected rows.")).on_press(State::fields_table_locate));
        return line.children(locate).child(export);
    }
    let item = |words: &str, off: bool, press: fn(&mut State)| {
        MenuItem::new(words).disabled(off).on_select(move |s: &mut State| {
            table(s).more = false;
            press(s);
        })
    };
    let trigger = icon_button(c, "fields-more".into(), &icons::MORE, space::ICON_BUTTON, t.more).role("button").label(s.tr("More")).help(s.tr("More")).on_press(|s: &mut State| table(s).more ^= true);
    let menu = Menu::new("fields-more-menu").item(item(place, t.rows.is_empty(), State::fields_table_locate));
    let menu = if priced && !prices_out { menu.item(item(&label, false, State::supplies_refresh)) } else { menu };
    line.child(menu.trigger(trigger).open(t.more).on_close(|s: &mut State| table(s).more = false).build(&t.kit, layer)).child(export)
}

fn plural(s: &State, count: usize, one: &str, many: &str) -> String {
    if count == 1 { s.tr(one).to_owned() } else { s.tr_with(many, &[&count.to_string()]) }
}

fn cost_line(s: &State, t: &FieldsTable) -> Option<String> {
    let supplies = &s.workspace.supplies;
    let cost = t.cost(supplies);
    if cost.priced == 0 {
        return None;
    }
    let mut words = s.tr_with("%s for %s", &[&total_text(cost.total), &plural(s, supplies.boards() as usize, "one board", "%s boards")]);
    if cost.unpriced > 0 {
        words.push_str(", ");
        words.push_str(&plural(s, cost.unpriced, "1 line without a price", "%s lines without a price"));
    }
    words.push_str(". ");
    words.push_str(&match cost.oldest_days {
        Some(0) | None => s.tr("Prices read today").to_owned(),
        Some(days) => plural(s, days as usize, "Prices up to 1 day old", "Prices up to %s days old"),
    });
    Some(words)
}

fn footer(s: &State, t: &FieldsTable, c: &Colors) -> El {
    let count = t.lines();
    let every = plural(s, count.all, "1 line", "%s lines");
    let lines = if count.shown == count.all { every } else { s.tr_with("%s of %s", &[&count.shown.to_string(), &every]) };
    let out = (count.out > 0 && t.tab == Tab::Edit).then(|| text(plural(s, count.out, "1 line not in the BOM", "%s lines not in the BOM")).font(ty::LABEL).color(c.ink));
    let unread = (!t.parts.is_empty() && !s.workspace.supplies.knows_any(&t.parts)).then(|| text(s.tr("Prices not read yet")).font(ty::LABEL).color(c.ink_muted));
    let facts = text(format!("{lines} \u{b7} {}", plural(s, t.pieces(), "1 part", "%s parts"))).font(ty::FIGURE).color(c.ink);
    let status = t.status.as_ref().map(|status| Cut::Tail.text(&status.text).font(ty::LABEL).color(if status.error { c.error } else { c.ink }).min_w(0.0).shrink());
    let cost = cost_line(s, t).map(|words| Cut::Tail.text(words).font(ty::LABEL).color(c.ink_muted).min_w(0.0).shrink());
    let own = t.rows.iter().any(|row| row.overridden.contains(&true));
    let legend = own.then(|| row().gap(crate::theme::step::S1H).items_center().child(variant_mark(c)).child(text(s.tr_with("Differs from %s", &[&variants::shown(s, variants::DEFAULT)])).font(ty::LABEL).color(c.ink_muted)));
    let undo = t.status.as_ref().is_some_and(|status| status.undo).then(|| chip("fields-undo".into(), s.tr("Undo"), false, c).help_keys(s.keymap.caps(Action::Undo)).on_press(|s: &mut State| s.fields_table_history(false)));
    let unsaved = s.unsaved_work();
    let status = status.or_else(|| unsaved.then(|| text(s.tr("Unsaved changes")).font(ty::LABEL).color(c.ink_muted)));
    let save = unsaved.then(|| chip("fields-save".into(), s.tr("Save"), true, c).help(s.tr("Write the schematic to its files")).help_keys(s.keymap.caps(Action::Save)).on_press(State::fields_table_save));
    row().h(FOOT_H).px(space::EDGE).gap(space::EDGE).items_center().border_sides([0.5, 0.0, 0.0, 0.0], c.rule).child(facts).children(out).children(cost).children(unread).children(legend).child(spacer()).children(status).children(undo).children(save)
}

pub fn page(s: &State, t: &FieldsTable, [x, y, width, height]: [f32; 4]) -> El {
    let c = &s.theme.c;
    let mut layer = Vec::new();
    let (tools, body) = match t.tab {
        Tab::Edit => (variants::naming(s, t).unwrap_or_else(|| table_tools(s, t, &mut layer, width)), grid(s, t, &fit_of(s, t, width), width)),
        Tab::Export => (export_view::tools(s, t, c), export_view::body(s, t)),
    };
    let least = if t.tab == Tab::Edit { NARROWEST } else { 0.0 };
    let bar = row().h(space::CONTROL + space::ROW_PAD).px(space::EDGE).items_center().child(tools);
    let bar = if width < least { col().key("fields-tools").w_full().scroll_x().scroll_edge_fade(24.0).child(bar.w(least)) } else { bar };
    col()
        .key("bom-page")
        .role("region")
        .label(s.tr_as(super::TITLE, "Bill of Materials"))
        .absolute(x, y)
        .size(width, height)
        .fill(c.panel)
        .child(bar.border_sides([0.0, 0.0, 0.5, 0.0], c.rule))
        .child(col().grow(1.0).min_h(0.0).min_w(0.0).child(body))
        .child(footer(s, t, c))
        .children(layer)
}
