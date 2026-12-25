// Port of KiCad 10.0.8 eeschema/dialogs/dialog_lib_edit_pin_table.cpp (DIALOG_LIB_EDIT_PIN_TABLE: TransferDataToWindow,
// OnExportButtonClick, OnImportButtonClick and TransferDataFromWindow).

use crate::core::FileArg;
use crate::core::ReadScope;

use serde_json::{Value, json};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::libeval::units::EdaUnits;
use crate::sch::lib_symbol::{LibItem, Pin};
use crate::sch::symbol_editor::pin_table::{export_data, import_data};

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::design::Design;
use super::super::queries::QueryDef;
use super::super::{CommandError, Engine};
use super::draw::{orientation, orientation_name, pin_shape, pin_shape_name, pin_type, pin_type_name};
use super::{Edit, LIBRARY, SYMBOL, nm, symbol_in};

const UNITS: ArgDef =
    ArgDef::new("units", ArgKind::Text, "The user units of the sizes, lengths and positions in the table.").default("\"mils\"").values(&["mils", "mm", "in"]);

pub(in crate::core) const LIB_SYMBOL_PIN_TABLE: QueryDef = QueryDef {
    name: "lib_symbol.pin_table",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Export pin table",
    description: "The pins of a symbol as the pin table's Export writes them to a file or to the clipboard: a CSV text \
                  with a header row and one row per pin (number, name, electrical type, graphic style, orientation, \
                  number and name text size, length, X and Y position in the given units, visibility, unit, body \
                  style), as csv; and the same pins as pins, rows with their ids, sizes and positions in nanometres \
                  and the tokens that lib_pin.set takes. lib_pin.import_table reads the CSV back.",
    args: &[LIBRARY, SYMBOL, UNITS],
    run: lib_symbol_pin_table,
};

pub(in crate::core) const LIB_PIN_IMPORT_TABLE: CommandDef = CommandDef {
    name: "lib_pin.import_table",
    effects: &[],
    title: "Import pin table",
    description: "Reads pins from a CSV or TSV text, as the pin table's Import does from a file or the clipboard, and \
                  applies the table to the symbol: each column is found by its header, in any order and ignoring case; \
                  each row is a new pin. The new pins replace the symbol's pins, or are added to them. KiCad's error \
                  messages (unknown columns, a visibility that is no boolean) refuse the import unless ignore_errors \
                  is set, as the OK answer to them does. A text without pin rows changes nothing.",
    args: &[
        LIBRARY,
        SYMBOL,
        ArgDef::new("text", ArgKind::Text, "CSV or TSV text with a header row, e.g. \"Number,Name,Electrical Type\\n1,VCC,Power input\"; columns as lib_symbol.pin_table_text writes them, sizes and positions in `units`. Give exactly one of text and path; omit this when the other is given."),
        ArgDef::new("path", ArgKind::Text, "A CSV or TSV file to read, absolute or relative to the project directory. Give exactly one of text and path; omit this when the other is given.").file(FileArg::Path),
        ArgDef::new("mode", ArgKind::Text, "Whether the new pins replace the symbol's pins or are added to them.")
            .default("\"replace\"")
            .values(&["replace", "append"]),
        UNITS,
        ArgDef::new("ignore_errors", ArgKind::Bool, "Imports in spite of error messages.").default("false"),
    ],
    kicad_actions: &["eeschema.InteractiveEdit.pinTable"],
    run: lib_pin_import_table,
};

fn units(args: &Args) -> EdaUnits {
    match args.text("units") {
        "mm" => EdaUnits::Mm,
        "in" => EdaUnits::Inch,
        _ => EdaUnits::Mils,
    }
}

pub(in crate::core) const LIB_SYMBOL_PIN_TABLE_TEXT: QueryDef = QueryDef {
    name: "lib_symbol.pin_table_text",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Export rows of the pin table",
    description: "The CSV text that the pin table's Export writes for the given rows, as the dialog holds them before OK: each row has the keys of the pins that lib_symbol.pin_table returns (number, name, type, shape, orientation, number_size, name_size, length, at in nanometres, visible, unit, body_style), and the symbol gives the names of units and body styles.",
    args: &[LIBRARY, SYMBOL, UNITS, ArgDef::new("rows", ArgKind::Json, "Array of pin objects in file order with the keys number, name, type, shape, orientation, number_size, name_size, length (nm), at ([x, y] nm), visible, unit, body_style, e.g. [{\"number\":\"1\",\"name\":\"VCC\",\"type\":\"power_in\",\"shape\":\"line\",\"orientation\":\"right\",\"number_size\":1270000,\"name_size\":1270000,\"length\":2540000,\"at\":[0,0],\"visible\":true,\"unit\":1,\"body_style\":1}]; a missing size, length or coordinate counts as 0 and missing visible as true.").required()],
    run: lib_symbol_pin_table_text,
};

pub(in crate::core) const LIB_PIN_PARSE_TABLE: QueryDef = QueryDef {
    name: "lib_pin.parse_table",
    effects: &[],
    scope: ReadScope::Any,
    title: "Read rows for the pin table",
    description: "Reads a CSV or TSV text, or a file, as the pin table's Import does and returns the new pins as rows with the keys of lib_symbol.pin_table, without an id and in nanometres, and the messages of KiCad's reader (unknown columns, a visibility that is no boolean). The symbol is not changed: the dialog holds the rows until OK.",
    args: &[
        LIBRARY,
        SYMBOL,
        UNITS,
        ArgDef::new("text", ArgKind::Text, "CSV or TSV text with a header row, e.g. \"Number,Name,Electrical Type\\n1,VCC,Power input\"; columns as lib_symbol.pin_table_text writes them, sizes and positions in `units`. Give exactly one of text and path; omit this when the other is given."),
        ArgDef::new("path", ArgKind::Text, "A CSV or TSV file to read, absolute or relative to the project directory. Give exactly one of text and path; omit this when the other is given.").file(FileArg::Path),
    ],
    run: lib_pin_parse_table,
};

fn row_of(pin: &Pin) -> Value {
    json!({
        "id": pin.uuid.to_string(),
        "number": pin.number,
        "name": pin.name,
        "type": pin_type_name(pin.kind),
        "shape": pin_shape_name(pin.shape),
        "orientation": orientation_name(pin.orientation),
        "number_size": nm(pin.number_text_size),
        "name_size": nm(pin.name_text_size),
        "length": nm(pin.length),
        "at": [nm(pin.position.x), nm(pin.position.y)],
        "visible": pin.visible,
        "unit": pin.unit,
        "body_style": pin.body_style,
    })
}

fn pin_of_row(row: &Value) -> Pin {
    let text = |key: &str| row[key].as_str().unwrap_or_default().to_string();
    let iu = |value: &Value| i32::try_from(value.as_i64().unwrap_or_default() / 100).unwrap_or_default();
    let mut pin = Pin::new();
    pin.number = text("number");
    pin.name = text("name");
    pin.kind = pin_type(&text("type"));
    pin.shape = pin_shape(&text("shape"));
    pin.orientation = orientation(&text("orientation"));
    pin.number_text_size = iu(&row["number_size"]);
    pin.name_text_size = iu(&row["name_size"]);
    pin.length = iu(&row["length"]);
    pin.position = V2::new(iu(&row["at"][0]), iu(&row["at"][1]));
    pin.visible = row["visible"].as_bool().unwrap_or(true);
    pin.unit = row["unit"].as_i64().and_then(|unit| i32::try_from(unit).ok()).unwrap_or_default();
    pin.body_style = row["body_style"].as_i64().and_then(|style| i32::try_from(style).ok()).unwrap_or_default();
    pin
}

fn lib_symbol_pin_table_text(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let lib = engine.design().library_view(args.text("library"))?;
    let symbol = lib.flatten(symbol_in(&lib, args.text("symbol"))?);
    let rows = args.json("rows").as_array().ok_or_else(|| CommandError::argument("rows", "a list of pins is expected".to_string()))?;
    let pins: Vec<Pin> = rows.iter().map(pin_of_row).collect();
    let pin_refs: Vec<&Pin> = pins.iter().collect();
    Ok(json!({ "csv": export_data(&symbol, &pin_refs, units(args)) }))
}

fn table_text(design: &Design, args: &Args) -> Result<String, CommandError> {
    match (args.opt_text("text"), args.opt_text("path")) {
        (Some(text), None) => Ok(text.to_string()),
        (None, Some(path)) => {
            let file = design.dir.join(path);
            std::fs::read_to_string(&file).map_err(|error| CommandError::Refused(format!("{}: {error}", file.display())))
        }
        _ => Err(CommandError::argument("text", "give the table as text or as path, one of them".to_string())),
    }
}

fn lib_pin_parse_table(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let text = table_text(engine.design(), args)?;
    let lib = engine.design().library_view(args.text("library"))?;
    let symbol = lib.flatten(symbol_in(&lib, args.text("symbol"))?);
    let (pins, messages) = import_data(&symbol, &text, units(args));
    let rows: Vec<Value> = pins
        .iter()
        .map(|pin| {
            let mut row = row_of(pin);
            row["id"] = Value::Null;
            row
        })
        .collect();
    Ok(json!({ "pins": rows, "messages": messages }))
}

fn lib_symbol_pin_table(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let lib = engine.design().library_view(args.text("library"))?;
    let mut symbol = lib.flatten(symbol_in(&lib, args.text("symbol"))?);
    symbol.sort_items();
    let pins: Vec<&Pin> = symbol
        .items
        .iter()
        .filter_map(|item| match item {
            LibItem::Pin(pin) => Some(pin),
            _ => None,
        })
        .collect();
    let rows: Vec<Value> = pins.iter().map(|pin| row_of(pin)).collect();
    Ok(json!({ "csv": export_data(&symbol, &pins, units(args)), "pins": rows }))
}

fn lib_pin_import_table(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let text = table_text(commit.design(), args)?;
    let mut edit = Edit::open_drawing(commit, args)?;
    let (new_pins, messages) = import_data(&edit.symbol, &text, units(args));
    if !messages.is_empty() && !args.bool("ignore_errors") {
        return Err(CommandError::Refused(messages.join("\n")));
    }
    if new_pins.is_empty() {
        return Ok(());
    }
    if args.text("mode") == "replace" {
        edit.symbol.items.retain(|item| !matches!(item, LibItem::Pin(_)));
    }
    for mut pin in new_pins {
        pin.uuid = Kiid::random();
        edit.symbol.items.push(LibItem::Pin(pin));
    }
    edit.store(commit);
    Ok(())
}
