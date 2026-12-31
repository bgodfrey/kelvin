// Port of KiCad 10.0.8 common/grid_tricks.cpp (cutcopy, paste_clipboard, paste_text, onKeyDown) and eeschema/dialogs/dialog_symbol_fields_table.cpp (OnTableRangeSelected): the range of cells of the table, and its copy, cut, paste and clear.

use std::borrow::Cow;

use rune::{ClipboardContent, Tx};

use super::{FieldsTable, INDETERMINATE, Place, cell_key, row_key, table};
use crate::shell::State;

fn attribute_text(typed: &str) -> Option<&'static str> {
    match typed.trim().to_lowercase().as_str() {
        "1" | "yes" | "true" => Some("1"),
        "0" | "no" | "false" | "" => Some("0"),
        _ => None,
    }
}

fn quoted_cell(text: &str) -> Option<(String, &str)> {
    let mut rest = text.strip_prefix('"')?;
    let mut cell = String::new();
    loop {
        let (before, after) = rest.split_once('"')?;
        cell.push_str(before);
        match after.strip_prefix('"') {
            Some(more) => {
                cell.push('"');
                rest = more;
            }
            None => return (after.is_empty() || after.starts_with(['\t', '\n'])).then_some((cell, after)),
        }
    }
}

fn lines_of(text: &str) -> Vec<Vec<String>> {
    let text = text.replace("\r\n", "\n");
    let mut rest = text.strip_suffix('\n').unwrap_or(&text);
    let mut lines = vec![Vec::new()];
    loop {
        let (cell, after) = quoted_cell(rest).unwrap_or_else(|| {
            let end = rest.find(['\t', '\n']).unwrap_or(rest.len());
            (rest[..end].to_owned(), &rest[end..])
        });
        lines.last_mut().expect("a line is open").push(cell);
        if after.starts_with('\n') {
            lines.push(Vec::new());
        }
        match after.get(1..) {
            Some(more) => rest = more,
            None => return lines,
        }
    }
}

fn spreadsheet_cell(text: &str) -> Cow<'_, str> {
    if text.starts_with('"') || text.contains(['\t', '\n', '\r']) { format!("\"{}\"", text.replace('"', "\"\"")).into() } else { text.into() }
}

impl FieldsTable {
    fn shown_places(&self) -> Vec<usize> {
        self.shown().into_iter().map(|(at, _)| at).collect()
    }

    pub fn range(&self) -> (std::ops::RangeInclusive<usize>, Vec<usize>) {
        let shown = self.shown_places();
        let place = |column: usize| shown.iter().position(|&at| at == column).unwrap_or(0);
        let (row, column) = self.active;
        let (from_row, from_column) = self.anchor.unwrap_or(self.active);
        let (a, b) = (place(column), place(from_column));
        let columns = shown.get(a.min(b)..=a.max(b)).unwrap_or_default().to_vec();
        (row.min(from_row)..=row.max(from_row), columns)
    }

    pub fn in_range(&self, row: usize, column: usize) -> bool {
        if self.anchor.is_none() {
            return false;
        }
        let (rows, columns) = self.range();
        rows.contains(&row) && columns.contains(&column)
    }

    pub fn range_text(&self) -> String {
        let (rows, columns) = self.range();
        rows.filter_map(|row| self.rows.get(row))
            .map(|row| columns.iter().map(|&column| spreadsheet_cell(row.cells.get(column).map_or("", String::as_str))).collect::<Vec<_>>().join("\t"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn range_editable(&self) -> bool {
        let (rows, columns) = self.range();
        rows.into_iter().any(|row| columns.iter().any(|&column| self.accepts(row, column)))
    }

    fn accepts(&self, row: usize, column: usize) -> bool {
        self.columns.get(column).is_some_and(|c| !c.derived() && (c.attribute() || !c.generated())) && self.rows.get(row).is_some_and(|r| r.inherited.get(column) != Some(&true))
    }
}

pub fn cell_under(widths: &[(usize, f32)], from: (usize, usize), at: [f32; 2], row_h: f32, rows: usize) -> (usize, usize) {
    let row = (from.0 as f32 + (at[1] / row_h).floor()).clamp(0.0, rows.saturating_sub(1) as f32) as usize;
    let mut place = widths.iter().position(|(column, _)| *column == from.1).unwrap_or(0);
    let mut x = at[0];
    while x < 0.0 && place > 0 {
        place -= 1;
        x += widths[place].1;
    }
    while place + 1 < widths.len() && x >= widths[place].1 {
        x -= widths[place].1;
        place += 1;
    }
    (row, widths.get(place).map_or(from.1, |(column, _)| *column))
}

impl State {
    pub fn fields_table_drag(&mut self, from: (usize, usize), to: (usize, usize), tx: &mut Tx) {
        let t = table(self);
        if !t.cell_dragged {
            if from == to {
                return;
            }
            self.fields_table_commit(super::Step::Stay, tx);
            let t = table(self);
            if t.cell.is_some() {
                return;
            }
            t.cell_dragged = true;
            t.active = from;
            t.anchor = None;
        }
        if table(self).active != to {
            self.fields_table_extend(to.0, to.1, tx);
        }
    }

    pub fn fields_table_extend(&mut self, row: usize, column: usize, tx: &mut Tx) {
        let t = table(self);
        if t.anchor.is_none() {
            t.anchor = Some(t.active);
        }
        t.active = (row, column);
        tx.scroll_into_view(row_key(t, row));
        tx.focus_when_shown(cell_key(row, column), true);
        self.fields_table_probe();
    }

    pub fn fields_table_extend_step(&mut self, rows: isize, columns: isize, tx: &mut Tx) {
        let t = table(self);
        let shown = t.shown_places();
        if shown.is_empty() || t.rows.is_empty() {
            return;
        }
        let at = shown.iter().position(|&c| c == t.active.1).unwrap_or(0) as isize;
        let column = shown[(at + columns).clamp(0, shown.len() as isize - 1) as usize];
        let row = (t.active.0 as isize + rows).clamp(0, t.rows.len() as isize - 1) as usize;
        self.fields_table_extend(row, column, tx);
    }

    pub fn fields_table_select_all(&mut self) {
        let t = table(self);
        let shown = t.shown_places();
        let (Some(&first), Some(&last)) = (shown.first(), shown.last()) else { return };
        if t.rows.is_empty() {
            return;
        }
        t.anchor = Some((t.rows.len() - 1, last));
        t.active = (0, first);
    }

    pub fn fields_table_copy(&mut self, cut: bool, tx: &mut Tx) {
        tx.copy(table(self).range_text());
        if cut {
            self.fields_table_clear();
        }
    }

    pub fn fields_table_paste_content(&mut self, content: &ClipboardContent) {
        if self.fields_table.is_some() && !(content.text().is_empty() && content.is_rich()) {
            self.fields_table_paste(content.text());
        }
    }

    pub fn fields_table_paste(&mut self, text: &str) {
        let t = table(self);
        let lines = lines_of(text);
        let (rows, columns) = t.range();
        let mut wanted = Vec::new();
        if rows.start() != rows.end() || columns.len() > 1 {
            for (row, line) in rows.zip(lines.iter().cycle()) {
                wanted.extend(columns.iter().zip(line.iter().cycle()).map(|(&column, cell)| (row, column, cell.clone())));
            }
        } else {
            let shown = t.shown_places();
            let first = columns.first().and_then(|column| shown.iter().position(|at| at == column)).unwrap_or(0);
            for (row, line) in (*rows.start()..t.rows.len()).zip(&lines) {
                wanted.extend(shown[first..].iter().zip(line).map(|(&column, cell)| (row, column, cell.clone())));
            }
        }
        self.fields_table_write(wanted);
    }

    pub fn fields_table_clear(&mut self) {
        let t = table(self);
        let (rows, columns) = t.range();
        let cells = rows.flat_map(|row| columns.iter().map(move |&column| (row, column)));
        let wanted = cells.filter(|&(_, column)| !t.columns[column].attribute()).map(|(row, column)| (row, column, String::new())).collect();
        self.fields_table_write(wanted);
    }

    fn fields_table_write(&mut self, wanted: Vec<(usize, usize, String)>) {
        let t = table(self);
        let asked = wanted.len();
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        let covered = |edits: &[(usize, usize, String)], row: usize, column: usize| {
            t.rows[row].place == Place::Child && edits.iter().any(|(above, at, _)| *at == column && t.rows[*above].group() && t.rows[*above].members.contains(&t.rows[row].members[0]))
        };
        let mut skipped = 0;
        for (row, column, value) in wanted {
            let value = if t.columns[column].attribute() { attribute_text(&value).map(str::to_owned) } else { Some(value) };
            match value.filter(|value| value != INDETERMINATE && t.accepts(row, column)) {
                Some(value) if t.rows[row].cells[column] == value && !covered(&edits, row, column) => {}
                Some(value) => edits.push((row, column, value)),
                None => skipped += 1,
            }
        }
        if edits.is_empty() {
            if skipped > 0 && skipped == asked {
                self.fields_table_refuse("These cells cannot be changed here.", &[]);
            }
            return;
        }
        let what = if let [(row, column, _)] = edits.as_slice() { self.cell_name(*row, *column) } else { self.tr_with("%s cells", &[&edits.len().to_string()]) };
        if self.fields_table_apply(&edits, &what) && skipped > 0 {
            self.fields_table_say("%s changed, %s left out: they cannot be changed here.", &[&what, &skipped.to_string()], true);
        }
    }
}
