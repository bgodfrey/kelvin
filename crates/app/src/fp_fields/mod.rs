// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_footprint_properties_fp_editor.cpp and pcbnew/dialogs/dialog_footprint_properties.cpp (the Fields page: the grid of PCB_FIELDS_GRID_TABLE with Add Field and Delete Field, OK and Cancel) for the footprint editor and for a footprint of the board.


pub mod scenes;
pub mod pick;
mod view;

use kelvin_engine::core::Call;
use rune::{TextEdit, Tx};
use rune_kit::Kit;
use serde_json::{Value, json};

pub use view::view;

use crate::cells;
use crate::shell::model::{Units, field_length};
use crate::shell::palette::form::length_nm;
use crate::shell::{State, View};
use crate::theme::kit;

pub const TITLE: &str = "Footprint Fields";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Length,
    Angle,
    Flag,
}

pub struct Column {
    pub label: &'static str,
    pub arg: &'static str,
    pub kind: Kind,
}

pub const COLUMNS: [Column; 14] = [
    Column { label: "Name", arg: "name", kind: Kind::Text },
    Column { label: "Value", arg: "text", kind: Kind::Text },
    Column { label: "Show", arg: "shown", kind: Kind::Flag },
    Column { label: "Width", arg: "width", kind: Kind::Length },
    Column { label: "Height", arg: "height", kind: Kind::Length },
    Column { label: "Thickness", arg: "thickness", kind: Kind::Length },
    Column { label: "Italic", arg: "italic", kind: Kind::Flag },
    Column { label: "Layer", arg: "layer", kind: Kind::Text },
    Column { label: "Orientation", arg: "orientation", kind: Kind::Angle },
    Column { label: "Keep Upright", arg: "upright", kind: Kind::Flag },
    Column { label: "X Offset", arg: "x", kind: Kind::Length },
    Column { label: "Y Offset", arg: "y", kind: Kind::Length },
    Column { label: "Knockout", arg: "knockout", kind: Kind::Flag },
    Column { label: "Mirrored", arg: "mirrored", kind: Kind::Flag },
];

const NAME: usize = 0;
const LAYER: usize = 7;
const ORIENTATION: usize = 8;
const MIRRORED: usize = 13;
const NEW_SIZE: &str = "1000000";
const NEW_THICKNESS: &str = "150000";

#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub id: String,
    pub mandatory: bool,
    pub cells: Vec<String>,
    pub original: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardFootprint {
    pub id: String,
    pub back: bool,
}

pub struct FpFields {
    pub document: String,
    pub board: Option<BoardFootprint>,
    pub rows: Vec<Draft>,
    pub active: (usize, usize),
    pub cell: Option<(usize, usize)>,
    pub edit: TextEdit,
    pub status: Option<(String, bool)>,
    pub display: Units,
    pub kit: Kit,
    pub removed: bool,
    pub pick: Option<pick::Pick>,
}

fn table(s: &mut State) -> &mut FpFields {
    s.fp_fields.as_mut().expect("the fields table is open")
}

pub fn cell_key(row: usize, column: usize) -> String {
    format!("fpf-cell-{row}-{column}")
}

pub fn row_key(row: usize) -> String {
    format!("fpf-row-{row}")
}

fn is_back_layer(name: &str) -> bool {
    name.starts_with("B.")
}

impl FpFields {
    pub fn length_unit(&self) -> &'static str {
        self.display.short_name()
    }

    pub fn changed(&self) -> bool {
        self.removed || self.rows.iter().any(|draft| draft.id.is_empty() || draft.original != draft.cells)
    }

    pub fn mandatory_count(&self) -> usize {
        self.rows.iter().filter(|draft| draft.mandatory).count()
    }

    pub fn shown_text(&self, column: usize, raw: &str) -> String {
        match COLUMNS[column].kind {
            Kind::Text => raw.to_owned(),
            Kind::Angle => if raw.parse::<f64>().is_ok() { format!("{raw}\u{b0}") } else { raw.to_owned() },
            Kind::Length => raw.parse::<i64>().map_or_else(|_| raw.to_owned(), |nm| field_length(nm, self.display)),
            Kind::Flag => (if raw == "true" { "Yes" } else { "No" }).to_owned(),
        }
    }
}

pub(crate) fn field_table(s: &State, document: &str, board: Option<&BoardFootprint>) -> Result<Value, String> {
    let engine = s.engine.as_ref().ok_or_else(|| "No project is open.".to_owned())?;
    match board {
        Some(held) => engine.query("board.footprint_field_table", &json!({ "footprint": held.id })),
        None => engine.query("footprint.field_table", &json!({ "document": document })),
    }
    .map_err(|error| error.to_string())
}

fn load(s: &State, document: &str, board: Option<&BoardFootprint>) -> Result<Vec<Draft>, String> {
    let answer = field_table(s, document, board)?;
    let text = |field: &Value, key: &str| field[key].as_str().unwrap_or_default().to_owned();
    let number = |field: &Value, key: &str| field[key].as_i64().map(|value| value.to_string()).unwrap_or_default();
    let flag = |field: &Value, key: &str| field[key].as_bool().unwrap_or(false).to_string();
    Ok(answer["fields"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|field| {
            let cells = vec![
                text(field, "name"),
                text(field, "text"),
                flag(field, "shown"),
                number(field, "width"),
                number(field, "height"),
                number(field, "thickness"),
                flag(field, "italic"),
                text(field, "layer"),
                field["orientation"].as_f64().map(|angle| format!("{angle}")).unwrap_or_default(),
                flag(field, "upright"),
                number(field, "x"),
                number(field, "y"),
                flag(field, "knockout"),
                flag(field, "mirrored"),
            ];
            Draft { id: text(field, "id"), mandatory: field["mandatory"].as_bool().unwrap_or(false), original: cells.clone(), cells }
        })
        .collect())
}

impl State {
    pub fn open_fp_fields(&mut self) {
        if self.ui.view != View::Footprint {
            return;
        }
        let Some(document) = self.footprint_editor.open.clone() else {
            self.say(crate::shell::feedback::Kind::Refusal { near: None }, TITLE, "Open a footprint first.");
            return;
        };
        self.show_fp_fields(document, None);
    }

    pub fn open_board_fp_fields(&mut self, ids: &[String]) {
        let found = self.engine.as_ref().and_then(|engine| {
            let (_, board) = engine.design().board.as_ref()?;
            let footprint = board.footprints.iter().find(|footprint| ids.iter().any(|id| *id == footprint.uuid.to_string()))?;
            Some((footprint.reference().to_owned(), BoardFootprint { id: footprint.uuid.to_string(), back: footprint.layer == kelvin_engine::pcb::layer::B_CU }))
        });
        match found {
            Some((reference, held)) => self.show_fp_fields(reference, Some(held)),
            None => self.say(crate::shell::feedback::Kind::Refusal { near: None }, TITLE, "Select a footprint first."),
        }
    }

    fn show_fp_fields(&mut self, document: String, board: Option<BoardFootprint>) {
        let rows = match load(self, &document, board.as_ref()) {
            Ok(rows) => rows,
            Err(reason) => {
                self.say(crate::shell::feedback::Kind::Refusal { near: None }, TITLE, reason);
                return;
            }
        };
        self.fp_fields = Some(Box::new(FpFields {
            document,
            board,
            rows,
            active: (0, 0),
            cell: None,
            edit: TextEdit::new(""),
            status: None,
            display: self.doc.cursor.units,
            kit: kit(&self.theme.c),
            removed: false,
            pick: None,
        }));
        self.kept_form = self.palette.form.take().map(Box::new);
        self.ui.palette_open = false;
    }

    pub fn close_fp_fields(&mut self) {
        self.fp_fields = None;
        self.restore_kept_form();
    }

    pub fn restore_kept_form(&mut self) {
        if let Some(form) = self.kept_form.take() {
            self.palette.form = Some(*form);
            self.ui.palette_open = true;
        }
    }

    pub fn fp_fields_activate(&mut self, row: usize, column: usize, tx: &mut Tx) {
        let t = table(self);
        t.active = (row, column);
        tx.focus_when_shown(cell_key(row, column), false);
    }

    pub fn fp_fields_step(&mut self, rows: isize, columns: isize, tx: &mut Tx) {
        let t = table(self);
        let count = t.rows.len();
        if count == 0 {
            return;
        }
        let (row, column) = cells::step(t.active, rows, columns, (count, COLUMNS.len()));
        t.active = (row, column);
        tx.scroll_into_view(row_key(row));
        tx.focus_when_shown(cell_key(row, column), true);
    }

    pub fn fp_fields_begin(&mut self, row: usize, column: usize, typed: Option<&str>, tx: &mut Tx) {
        let layers = if column == LAYER { pick::layer_choices(self, self.fp_fields.as_ref().is_some_and(|t| t.board.is_some())) } else { Vec::new() };
        let t = table(self);
        if row >= t.rows.len() {
            return;
        }
        t.active = (row, column);
        if column == NAME && t.rows[row].mandatory {
            return;
        }
        if column == LAYER {
            t.pick = pick::open(t, row, column, layers);
            t.cell = None;
            t.status = None;
            if let Some(index) = t.pick.as_ref().and_then(|pick| pick.index) {
                tx.scroll_into_view_in(pick::LIST, pick::option_key(index));
            }
            return;
        }
        if COLUMNS[column].kind == Kind::Flag {
            let flipped = if t.rows[row].cells[column] == "true" { "false" } else { "true" };
            self.fp_fields_set(row, column, flipped);
            return;
        }
        let shown = t.shown_text(column, &t.rows[row].cells[column]);
        t.edit = cells::typed_edit(typed, &shown);
        t.cell = Some((row, column));
        t.pick = pick::open(t, row, column, layers);
        t.status = None;
        tx.focus_when_shown(view::EDIT, true);
    }

    pub fn fp_fields_commit(&mut self, rows: isize, columns: isize, tx: &mut Tx) {
        let t = table(self);
        t.pick = None;
        let Some((row, column)) = t.cell.take() else { return };
        let value = t.edit.text.trim().to_owned();
        let raw = match COLUMNS[column].kind {
            Kind::Length => match length_nm(&value, t.display) {
                Some(nm) => Some(nm.to_string()),
                None => {
                    t.status = Some(("The text is not a length.".to_owned(), true));
                    None
                }
            },
            Kind::Angle => match value.trim_end_matches('°').trim().parse::<f64>() {
                Ok(angle) => Some(format!("{angle}")),
                Err(_) => {
                    t.status = Some(("The text is not an angle in degrees.".to_owned(), true));
                    None
                }
            },
            Kind::Text | Kind::Flag => Some(if column == 1 { t.edit.text.clone() } else { value }),
        };
        if let Some(raw) = raw.filter(|raw| *raw != t.rows[row].cells[column]) {
            self.fp_fields_set(row, column, &raw);
        }
        self.fp_fields_step(rows, columns, tx);
    }

    pub fn fp_fields_cancel(&mut self, tx: &mut Tx) {
        let t = table(self);
        let pick = t.pick.take().map(|pick| (pick.row, pick.column));
        if let Some((row, column)) = t.cell.take().or(pick) {
            tx.focus_when_shown(cell_key(row, column), true);
        }
    }

    pub fn fp_fields_choose(&mut self, index: usize, tx: &mut Tx) {
        let t = table(self);
        let Some(pick) = t.pick.take() else { return };
        t.cell = None;
        let Some(choice) = pick.choices.get(index) else { return };
        if choice.value != t.rows[pick.row].cells[pick.column] {
            self.fp_fields_set(pick.row, pick.column, &choice.value);
        }
        tx.focus_when_shown(cell_key(pick.row, pick.column), true);
    }

    fn fp_fields_set(&mut self, row: usize, column: usize, value: &str) {
        let t = table(self);
        t.rows[row].cells[column] = value.to_owned();
        if column == LAYER {
            t.rows[row].cells[MIRRORED] = is_back_layer(value).to_string();
        }
        t.status = None;
    }

    pub fn fp_fields_add(&mut self, tx: &mut Tx) {
        let t = table(self);
        let last = match &t.board {
            Some(held) => (if held.back { "B.Fab" } else { "F.Fab" }).to_owned(),
            None => t.rows.last().map_or_else(|| "F.Fab".to_owned(), |draft| draft.cells[LAYER].clone()),
        };
        let shown = t.board.is_none().to_string();
        let number = t.rows.len() + 1 - t.mandatory_count();
        let cells = vec![
            format!("Field{number}"),
            String::new(),
            shown,
            NEW_SIZE.to_owned(),
            NEW_SIZE.to_owned(),
            NEW_THICKNESS.to_owned(),
            "false".to_owned(),
            last.clone(),
            "0".to_owned(),
            "false".to_owned(),
            "0".to_owned(),
            "0".to_owned(),
            "false".to_owned(),
            is_back_layer(&last).to_string(),
        ];
        t.rows.push(Draft { id: String::new(), mandatory: false, original: Vec::new(), cells });
        t.status = None;
        let at = t.rows.len() - 1;
        t.active = (at, NAME);
        tx.scroll_into_view(row_key(at));
        self.fp_fields_begin(at, NAME, None, tx);
    }

    pub fn fp_fields_delete(&mut self) {
        let t = table(self);
        let (row, _) = t.active;
        if row >= t.rows.len() {
            return;
        }
        if t.rows[row].mandatory {
            t.status = Some((format!("The first {} fields are mandatory.", t.mandatory_count()), true));
            return;
        }
        if !t.rows[row].id.is_empty() {
            t.removed = true;
        }
        t.rows.remove(row);
        t.active = (row.min(t.rows.len().saturating_sub(1)), t.active.1);
        t.status = None;
    }

    fn fp_fields_rows(&self) -> Vec<Value> {
        let Some(t) = self.fp_fields.as_ref() else { return Vec::new() };
        t.rows
            .iter()
            .map(|draft| {
                let mut row = serde_json::Map::new();
                if !draft.id.is_empty() {
                    row.insert("id".to_owned(), json!(draft.id));
                }
                for (at, column) in COLUMNS.iter().enumerate() {
                    let raw = &draft.cells[at];
                    let value = match column.kind {
                        Kind::Text => json!(raw),
                        Kind::Flag => json!(raw == "true"),
                        Kind::Length => raw.parse::<i64>().map_or(Value::Null, |number| json!(number)),
                        Kind::Angle => raw.parse::<f64>().map_or(Value::Null, |angle| json!(angle)),
                    };
                    row.insert(column.arg.to_owned(), value);
                }
                Value::Object(row)
            })
            .collect()
    }

    pub fn fp_fields_apply(&mut self) -> bool {
        let Some(t) = self.fp_fields.as_ref() else { return false };
        if !t.changed() {
            return true;
        }
        let call = match &t.board {
            Some(held) => Call { command: "board.edit_footprint_fields".to_owned(), args: json!({ "footprint": held.id, "rows": self.fp_fields_rows() }) },
            None => Call { command: "footprint.edit_fields".to_owned(), args: json!({ "document": t.document, "rows": self.fp_fields_rows() }) },
        };
        match self.engine_apply(call) {
            Ok(_) => true,
            Err(reason) => {
                table(self).status = Some((reason, true));
                false
            }
        }
    }

    pub fn fp_fields_ok(&mut self) {
        if self.fp_fields_apply() {
            self.close_fp_fields();
        }
    }
}
