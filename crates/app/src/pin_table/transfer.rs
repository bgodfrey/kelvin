// Port of KiCad 10.0.8 eeschema/dialogs/dialog_lib_edit_pin_table.cpp (OnExportButtonClick: all pins or only the shown pins, to a file or the clipboard; OnImportButtonClick: replace or append, from a file or the clipboard, the OK or Cancel answer to the messages).

use std::path::Path;

use rune::{FileDialogOptions, Tx};
use serde_json::{Value, json};

use super::{Draft, NUMBER, PinTable, draft_of, table};
use crate::shell::State;
use crate::shell::model::Units;

pub struct Pending {
    pub rows: Vec<Draft>,
    pub messages: Vec<String>,
}

fn units(t: &PinTable) -> &'static str {
    match t.display {
        Units::Mm => "mm",
        Units::Mil => "mils",
        Units::Inch => "in",
    }
}

fn row_json(draft: &Draft) -> Value {
    let text = |at: usize| &draft.cells[at];
    let number = |at: usize| draft.cells[at].parse::<i64>().unwrap_or_default();
    json!({
        "number": text(NUMBER),
        "name": text(1),
        "type": text(2),
        "shape": text(3),
        "orientation": text(4),
        "number_size": number(5),
        "name_size": number(6),
        "length": number(7),
        "at": [number(8), number(9)],
        "visible": draft.cells[10] == "true",
        "unit": number(11),
        "body_style": number(12),
    })
}

fn csv_filter(options: FileDialogOptions) -> FileDialogOptions {
    options.filter("CSV files", &["csv"]).filter("Tab-separated files", &["tsv", "txt"])
}

impl State {
    fn pin_table_report(&mut self, message: impl Into<String>, error: bool) {
        table(self).status = Some((message.into(), error));
    }

    pub fn pin_table_export_text(&mut self) -> Option<(String, usize)> {
        let t = self.pin_table.as_ref()?;
        let drafts: Vec<&Draft> = if t.export_shown_only { t.layout.iter().flatten().map(|&at| &t.rows[at]).collect() } else { t.rows.iter().collect() };
        let count = drafts.len();
        let args = json!({ "library": t.library, "symbol": t.symbol, "units": units(t), "rows": drafts.into_iter().map(row_json).collect::<Vec<_>>() });
        match self.engine.as_ref()?.query("lib_symbol.pin_table_text", &args) {
            Ok(answer) => Some((answer["csv"].as_str().unwrap_or_default().to_owned(), count)),
            Err(error) => {
                self.pin_table_report(error.to_string(), true);
                None
            }
        }
    }

    pub fn pin_table_export(&mut self, to_file: bool, tx: &mut Tx) {
        let Some((csv, count)) = self.pin_table_export_text() else { return };
        if !to_file {
            tx.copy(csv);
            self.pin_table_report(format!("{count} pins are on the clipboard."), false);
            return;
        }
        let file_name = format!("{}.csv", table(self).symbol);
        let directory = self.engine.as_ref().and_then(|engine| engine.project.as_ref()).and_then(|project| project.path.parent().map(std::path::PathBuf::from));
        let options = csv_filter(FileDialogOptions { title: "Select pin data file".into(), directory, file_name: Some(file_name), ..Default::default() });
        tx.save_file(options, move |s: &mut State, result, _| match result {
            Ok(Some(path)) => {
                let path = if path.extension().is_none() { path.with_extension("csv") } else { path };
                match std::fs::write(&path, &csv) {
                    Ok(()) => s.pin_table_report(format!("{count} pins are written to {}.", path.display()), false),
                    Err(error) => s.pin_table_report(format!("Insufficient permissions to write file '{}': {error}", path.display()), true),
                }
            }
            Ok(None) => {}
            Err(error) => s.pin_table_report(error.to_string(), true),
        });
    }

    pub fn pin_table_import(&mut self, from_file: bool, tx: &mut Tx) {
        if from_file {
            let directory = self.engine.as_ref().and_then(|engine| engine.project.as_ref()).and_then(|project| project.path.parent().map(std::path::PathBuf::from));
            let options = csv_filter(FileDialogOptions { title: "Select pin data file".into(), directory, ..Default::default() });
            tx.open_file(options, |s: &mut State, result, _| match result {
                Ok(Some(path)) => s.pin_table_read(Source::File(&path)),
                Ok(None) => {}
                Err(error) => s.pin_table_report(error.to_string(), true),
            });
        } else {
            tx.read_clipboard(|s: &mut State, content, _| s.pin_table_read(Source::Text(content.text())));
        }
    }

    pub fn pin_table_read(&mut self, source: Source) {
        let Some(t) = self.pin_table.as_ref() else { return };
        let mut args = json!({ "library": t.library, "symbol": t.symbol, "units": units(t) });
        match source {
            Source::File(path) => args["path"] = json!(path.to_string_lossy()),
            Source::Text(text) => args["text"] = json!(text),
        }
        let answer = match self.engine.as_ref().map(|engine| engine.query("lib_pin.parse_table", &args)) {
            Some(Ok(answer)) => answer,
            Some(Err(error)) => return self.pin_table_report(error.to_string(), true),
            None => return,
        };
        let rows: Vec<Draft> = answer["pins"].as_array().into_iter().flatten().map(|pin| draft_of(pin, false)).collect();
        let messages: Vec<String> = answer["messages"].as_array().into_iter().flatten().filter_map(|message| message.as_str().map(str::to_owned)).collect();
        if messages.is_empty() {
            self.pin_table_take(rows);
        } else {
            let t = table(self);
            t.pending = Some(Pending { rows, messages });
            t.status = None;
        }
    }

    pub fn pin_table_import_answer(&mut self, proceed: bool) {
        let Some(pending) = table(self).pending.take() else { return };
        if proceed {
            self.pin_table_take(pending.rows);
        }
    }

    fn pin_table_take(&mut self, rows: Vec<Draft>) {
        let t = table(self);
        if rows.is_empty() {
            t.status = Some(("The table holds no pins.".to_owned(), false));
            return;
        }
        let count = rows.len();
        if t.import_replace {
            let gone = std::mem::take(&mut t.rows);
            t.removed.extend(gone.into_iter().filter_map(|draft| draft.id));
        }
        t.rows.extend(rows);
        t.by_name = false;
        t.rebuild(false, None);
        t.status = Some((format!("{count} pins are read."), false));
    }
}

pub enum Source<'a> {
    File(&'a Path),
    Text(&'a str),
}
