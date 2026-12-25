// Port of KiCad 10.0.8 eeschema/dialogs/dialog_lib_fields_table.cpp (setScope, UpdateFieldList, AddField, OnAddField,
// OnRemoveField, OnRenameField, TransferDataFromWindow) and eeschema/lib_fields_data_model.cpp (updateDataStoreSymbolField,
// RemoveColumn, RenameColumn, SetValue, getAttributeValue, setAttributeValue, createActualDerivedSymbol, ApplyData).

use crate::core::ReadScope;
use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::jobs::bom_model::generated_field_display_name;
use crate::sch::field::{Field, FieldId, field_names_are_duplicates, is_generated_field};
use crate::sch::lib_symbol::{LibSymbol, PowerKind, SymbolLib};
use crate::sch::symbol_editor::{derived_symbol_names, dialog_symbol_name, symbol_name_in_use};

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::queries::QueryDef;
use super::super::{CommandError, Engine};
use super::LIBRARY;

const SYMBOL_NAME: &str = "Symbol Name";
const KEYWORDS: &str = "Keywords";
const EXCLUDE_FROM_BOM: &str = "${EXCLUDE_FROM_BOM}";
const EXCLUDE_FROM_SIM: &str = "${EXCLUDE_FROM_SIM}";
const EXCLUDE_FROM_BOARD: &str = "${EXCLUDE_FROM_BOARD}";
const POWER: &str = "Power";
const LOCAL_POWER: &str = "LocalPower";

const RELATED_TO: ArgDef = ArgDef::new(
    "related_to",
    ArgKind::Text,
    "A symbol of the library, e.g. \"R\": the table then holds the root symbol of its family and every symbol derived from it. Omitted: the whole library.",
);

pub(in crate::core) const SYMBOL_LIBRARY_FIELDS_TABLE: QueryDef = QueryDef {
    name: "symbol_library.fields_table",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Symbol fields table",
    description: "The grid of KiCad's Bulk Edit Symbol Fields dialog: the columns (the symbol name, the mandatory \
                  fields, the keywords, the attribute check boxes, and every user field of the symbols) and one row \
                  per symbol with its cell texts. Check box cells are \"1\" or \"0\". The symbol_library.apply_fields_table \
                  command writes the table back.",
    args: &[LIBRARY, RELATED_TO],
    run: symbol_library_fields_table,
};

pub(in crate::core) const SYMBOL_LIBRARY_APPLY_FIELDS_TABLE: CommandDef = CommandDef {
    name: "symbol_library.apply_fields_table",
    effects: &[],
    title: "Edit symbol fields table",
    description: "Edits the symbols of a library as KiCad's Bulk Edit Symbol Fields dialog does when it is applied. \
                  The steps run in this order: derive creates symbols derived from other symbols of the table (the \
                  new symbol copies its parent, takes the new name as its value, and joins the table); \
                  remove_fields, rename_fields and add_fields change the columns; values sets cells. Then the table \
                  is applied to every symbol of its scope: each field cell is written to the field, a field of the \
                  symbol that has no column is deleted (private fields too), and a user field that has a text, or \
                  that a new column added, is created if the symbol lacks it. A value cell is never emptied and the \
                  reference is not changed. A power cell \"0\" makes the symbol's root symbol a normal symbol; the \
                  local power cell is applied before the power cell, as KiCad applies the cells in the order of the \
                  column names, so a local power symbol whose cells are unchanged becomes a global power symbol.",
    args: &[
        LIBRARY,
        RELATED_TO,
        ArgDef::new("derive", ArgKind::Json, "Array of {\"symbol\": parent, \"name\": new name} objects, e.g. [{\"symbol\":\"R\",\"name\":\"R_1k\"}].").default("[]"),
        ArgDef::new("remove_fields", ArgKind::Texts, "Column names to remove, e.g. [\"MPN\"]; a field without a column is deleted from every symbol of the scope. Omitted: no column is removed."),
        ArgDef::new("rename_fields", ArgKind::Json, "Array of {\"from\": old, \"to\": new} objects, e.g. [{\"from\":\"MPN\",\"to\":\"PartNumber\"}].").default("[]"),
        ArgDef::new("add_fields", ArgKind::Texts, "Names of user fields to add as columns, e.g. [\"MPN\"]; each reaches every symbol of the scope. Omitted: none."),
        ArgDef::new(
            "values",
            ArgKind::Json,
            "Cells to set as {SYMBOL: {COLUMN: value}}, e.g. {\"R_1k\":{\"Value\":\"1k\"}}; attribute columns take \"1\", \"0\", true or false. The symbol name column cannot be set. Omitted: no cell is set.",
        )
        .default("{}"),
    ],
    kicad_actions: &["eeschema.SymbolLibraryControl.showLibraryFieldsTable", "eeschema.SymbolLibraryControl.showRelatedLibraryFieldsTable"],
    run: symbol_library_apply_fields_table,
};

#[derive(Clone)]
struct Column {
    name: String,
    label: String,
    show: bool,
    user_added: bool,
    check: bool,
}

struct Model {
    lib: SymbolLib,
    names: Vec<String>,
    columns: Vec<Column>,
    store: BTreeMap<String, BTreeMap<String, String>>,
}

fn root_name(lib: &SymbolLib, name: &str) -> String {
    lib.symbol(name).map_or_else(|| name.to_string(), |symbol| lib.root(symbol).name.clone())
}

fn power_kind(lib: &SymbolLib, name: &str) -> PowerKind {
    lib.symbol(&root_name(lib, name)).map_or(PowerKind::Normal, |root| root.power)
}

fn set_power_kind(lib: &mut SymbolLib, name: &str, kind: PowerKind) {
    let root = root_name(lib, name);
    if let Some(root) = lib.symbols.iter_mut().find(|symbol| symbol.name == root) {
        root.power = kind;
    }
}

fn keywords(lib: &SymbolLib, symbol: &LibSymbol) -> String {
    let mut shown = symbol;
    let mut depth = 0;
    while shown.keywords.is_empty() && shown.is_derived && depth <= lib.symbols.len() {
        match lib.symbol(&shown.parent_name) {
            Some(parent) => shown = parent,
            None => break,
        }
        depth += 1;
    }
    shown.keywords.clone()
}

fn flag(value: bool) -> String {
    if value { "1" } else { "0" }.to_string()
}

fn attribute_value(lib: &SymbolLib, symbol: &LibSymbol, name: &str) -> String {
    match name {
        EXCLUDE_FROM_BOARD => flag(symbol.excluded_from_board),
        EXCLUDE_FROM_BOM => flag(symbol.excluded_from_bom),
        EXCLUDE_FROM_SIM => flag(symbol.excluded_from_sim),
        POWER => flag(power_kind(lib, &symbol.name) != PowerKind::Normal),
        LOCAL_POWER => flag(power_kind(lib, &symbol.name) == PowerKind::Local),
        _ => flag(false),
    }
}

fn set_attribute_value(lib: &mut SymbolLib, index: usize, name: &str, value: &str) {
    let on = value == "1";
    let symbol_name = lib.symbols[index].name.clone();
    match name {
        EXCLUDE_FROM_BOARD => lib.symbols[index].excluded_from_board = on,
        EXCLUDE_FROM_BOM => lib.symbols[index].excluded_from_bom = on,
        EXCLUDE_FROM_SIM => lib.symbols[index].excluded_from_sim = on,
        LOCAL_POWER => set_power_kind(lib, &symbol_name, if value == "0" { PowerKind::Global } else { PowerKind::Local }),
        POWER => set_power_kind(lib, &symbol_name, if value == "0" { PowerKind::Normal } else { PowerKind::Global }),
        _ => {}
    }
}

impl Model {
    fn new(lib: SymbolLib, related_to: Option<&str>) -> Result<Model, CommandError> {
        let names: Vec<String> = match related_to {
            Some(name) => {
                let Some(symbol) = lib.symbol(name) else {
                    return Err(CommandError::argument("related_to", format!("the library has no symbol {name:?}")));
                };
                let root = lib.root(symbol).name.clone();
                let mut names = vec![root.clone()];
                names.extend(derived_symbol_names(&lib, &root));
                names
            }
            None => lib.symbols.iter().map(|symbol| symbol.name.clone()).collect(),
        };
        let mut model = Model { lib, names, columns: Vec::new(), store: BTreeMap::new() };
        let add = |model: &mut Model, name: &str, label: &str, show: bool, check: bool| {
            model.add_column(name, label, show, false, check);
        };
        add(&mut model, SYMBOL_NAME, "Symbol Name", true, false);
        for (id, show) in [
            (FieldId::Reference, false),
            (FieldId::Value, true),
            (FieldId::Footprint, true),
            (FieldId::Datasheet, true),
            (FieldId::Description, false),
        ] {
            add(&mut model, &id.canonical_name(), &id.canonical_name(), show, false);
        }
        add(&mut model, KEYWORDS, "Keywords", true, false);
        add(&mut model, EXCLUDE_FROM_BOM, "Exclude From BOM", true, true);
        add(&mut model, EXCLUDE_FROM_SIM, "Exclude From Simulation", true, true);
        add(&mut model, EXCLUDE_FROM_BOARD, "Exclude From Board", true, true);
        add(&mut model, POWER, "Power Symbol", true, true);
        add(&mut model, LOCAL_POWER, "Local Power Symbol", true, true);
        let mut user_fields: Vec<String> = Vec::new();
        for name in &model.names {
            let Some(symbol) = model.lib.symbol(name) else { continue };
            for field in symbol.ordered_fields().into_iter().filter(|field| !field.id.is_mandatory() && !field.private) {
                if !user_fields.contains(&field.name) {
                    user_fields.push(field.name.clone());
                }
            }
        }
        user_fields.sort();
        for name in user_fields {
            add(&mut model, &name, &generated_field_display_name(&name), true, false);
        }
        Ok(model)
    }

    fn column_of(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|column| field_names_are_duplicates(&column.name, name))
    }

    fn cell_of(&self, symbol: &LibSymbol, name: &str) -> String {
        let column = self.column_of(name);
        if column.is_some_and(|column| self.columns[column].check) {
            return attribute_value(&self.lib, symbol, name);
        }
        if let Some(field) = symbol.fields.iter().find(|field| field.display_name() == name) {
            return field.text.text.clone();
        }
        if name == KEYWORDS {
            return keywords(&self.lib, symbol);
        }
        if name == SYMBOL_NAME {
            return symbol.name.clone();
        }
        String::new()
    }

    fn add_column(&mut self, name: &str, label: &str, show: bool, user_added: bool, check: bool) {
        if self.column_of(name).is_some() {
            return;
        }
        self.columns.push(Column { name: name.to_string(), label: label.to_string(), show, user_added, check });
        for symbol_name in self.names.clone() {
            self.fill(&symbol_name, name);
        }
    }

    fn fill(&mut self, symbol_name: &str, column: &str) {
        let Some(symbol) = self.lib.symbol(symbol_name) else { return };
        let text = self.cell_of(symbol, column);
        self.store.entry(symbol_name.to_string()).or_default().insert(column.to_string(), text);
    }

    fn remove_column(&mut self, name: &str) -> Result<(), CommandError> {
        let Some(column) = self.column_of(name) else {
            return Err(CommandError::argument("remove_fields", format!("the table has no column {name:?}")));
        };
        let column = self.columns.remove(column).name;
        for cells in self.store.values_mut() {
            cells.remove(&column);
        }
        Ok(())
    }

    fn rename_column(&mut self, from: &str, to: &str) -> Result<(), CommandError> {
        let Some(column) = self.column_of(from) else {
            return Err(CommandError::argument("rename_fields", format!("the table has no column {from:?}")));
        };
        if self.column_of(to).is_some() {
            return Err(CommandError::argument("rename_fields", format!("Field name '{to}' already exists.")));
        }
        let old = std::mem::replace(&mut self.columns[column].name, to.to_string());
        self.columns[column].label = to.to_string();
        for cells in self.store.values_mut() {
            if let Some(cell) = cells.remove(&old) {
                cells.insert(to.to_string(), cell);
            }
        }
        Ok(())
    }

    fn user_add_column(&mut self, name: &str) -> Result<(), CommandError> {
        if name.is_empty() {
            return Err(CommandError::bad_argument("add_fields", "Field must have a name."));
        }
        if self.column_of(name).is_some() {
            return Err(CommandError::argument("add_fields", format!("Field name '{name}' already in use.")));
        }
        self.add_column(name, &generated_field_display_name(name), true, true, false);
        Ok(())
    }

    fn derive(&mut self, parent: &str, new_name: &str) -> Result<(), CommandError> {
        let Some(parent_symbol) = self.names.iter().any(|name| name == parent).then(|| self.lib.symbol(parent)).flatten() else {
            return Err(CommandError::argument("derive", format!("the table has no symbol {parent:?}")));
        };
        let name = dialog_symbol_name(new_name);
        if name.is_empty() {
            return Err(CommandError::bad_argument("derive", "Symbol must have a name."));
        }
        if symbol_name_in_use(&self.lib, &name) {
            return Err(CommandError::Refused(format!("Symbol '{new_name}' already exists in the library.")));
        }
        let mut symbol = parent_symbol.clone();
        symbol.items.clear();
        symbol.name = name.clone();
        symbol.lib_id.item_name = name.clone();
        symbol.is_derived = true;
        symbol.parent_name = parent.to_string();
        if let Some(value) = symbol.field_mut(FieldId::Value) {
            value.set_text(&name);
        }
        self.lib.symbols.push(symbol);
        self.names.push(name.clone());
        for column in self.columns.clone() {
            self.fill(&name, &column.name);
        }
        Ok(())
    }

    fn set_value(&mut self, symbol: &str, column: &str, value: &Value) -> Result<(), CommandError> {
        let Some(index) = self.column_of(column) else {
            return Err(CommandError::argument("values", format!("the table has no column {column:?}")));
        };
        let Some(cells) = self.store.get_mut(symbol) else {
            return Err(CommandError::argument("values", format!("the table has no symbol {symbol:?}")));
        };
        let text = match value {
            Value::String(text) => text.clone(),
            Value::Bool(on) => flag(*on),
            other => return Err(CommandError::argument("values", format!("{other} is not a text"))),
        };
        let name = self.columns[index].name.clone();
        if name == SYMBOL_NAME {
            return Ok(());
        }
        if let Some(cell) = cells.get_mut(&name) {
            *cell = text;
        }
        Ok(())
    }

    fn apply(&mut self) {
        for name in self.names.clone() {
            let Some(index) = self.lib.symbols.iter().position(|symbol| symbol.name == name) else { continue };
            let cells = self.store.get(&name).cloned().unwrap_or_default();
            for (source, text) in &cells {
                let column = self.column_of(source);
                if source == SYMBOL_NAME {
                    continue;
                }
                if column.is_some_and(|column| self.columns[column].check) {
                    set_attribute_value(&mut self.lib, index, source, text);
                    continue;
                }
                if is_generated_field(source) {
                    continue;
                }
                let symbol = &mut self.lib.symbols[index];
                if source == KEYWORDS {
                    symbol.keywords = text.clone();
                    continue;
                }
                let user_added = column.is_some_and(|column| self.columns[column].user_added);
                let mut destination = symbol.fields.iter().position(|field| field.display_name() == *source);
                if destination.is_none() && (!text.is_empty() || user_added) {
                    let ordinal = symbol.next_field_ordinal();
                    symbol.fields.push(Field::new(FieldId::User, source, ordinal));
                    destination = Some(symbol.fields.len() - 1);
                }
                let Some(destination) = destination else { continue };
                let field = &mut symbol.fields[destination];
                match field.id {
                    FieldId::Reference => {}
                    FieldId::Value => {
                        if !text.is_empty() {
                            field.set_text(text);
                        }
                    }
                    _ => field.set_text(text),
                }
            }
            self.lib.symbols[index].fields.retain(|field| field.id.is_mandatory() || cells.contains_key(field.display_name().as_ref()));
        }
    }

    fn row(&self, symbol: &str) -> Value {
        let cells = self.store.get(symbol);
        let values: Map<String, Value> = self
            .columns
            .iter()
            .map(|column| {
                let text = cells.and_then(|cells| cells.get(&column.name)).cloned().unwrap_or_default();
                (column.name.clone(), Value::String(text))
            })
            .collect();
        json!({ "symbol": symbol, "values": values })
    }
}

fn symbol_library_fields_table(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let lib = engine.design().library_view(args.text("library"))?.into_owned();
    let model = Model::new(lib, args.opt_text("related_to"))?;
    let columns: Vec<Value> = model
        .columns
        .iter()
        .map(|column| json!({ "name": column.name, "label": column.label, "show": column.show, "check": column.check, "generated": is_generated_field(&column.name) && !column.check }))
        .collect();
    let rows: Vec<Value> = model.names.iter().map(|name| model.row(name)).collect();
    Ok(json!({ "columns": columns, "rows": rows }))
}

fn symbol_library_apply_fields_table(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = commit.open_library(args.text("library"))?;
    let original = commit.design().lib(doc).clone();
    let mut model = Model::new(original.clone(), args.opt_text("related_to"))?;
    let text = |link: &Value, key: &str, arg: &str| -> Result<String, CommandError> {
        link.get(key).and_then(Value::as_str).map(str::to_string).ok_or_else(|| CommandError::argument(arg, format!("each entry needs a text {key:?}")))
    };
    for entry in args.json("derive").as_array().into_iter().flatten() {
        model.derive(&text(entry, "symbol", "derive")?, &text(entry, "name", "derive")?)?;
    }
    for name in args.opt_texts("remove_fields").unwrap_or_default() {
        model.remove_column(name)?;
    }
    for entry in args.json("rename_fields").as_array().into_iter().flatten() {
        model.rename_column(&text(entry, "from", "rename_fields")?, &text(entry, "to", "rename_fields")?)?;
    }
    for name in args.opt_texts("add_fields").unwrap_or_default() {
        model.user_add_column(name)?;
    }
    for (symbol, cells) in args.json("values").as_object().into_iter().flatten() {
        let Some(cells) = cells.as_object() else {
            return Err(CommandError::argument("values", format!("the cells of {symbol:?} are not an object")));
        };
        for (column, value) in cells {
            model.set_value(symbol, column, value)?;
        }
    }
    model.apply();
    let mut created = Vec::new();
    let mut changed = Vec::new();
    for symbol in &model.lib.symbols {
        match original.symbol(&symbol.name) {
            None => created.push(symbol.name.clone()),
            Some(before) if before == symbol => continue,
            Some(_) => changed.push(symbol.name.clone()),
        }
        commit.set_library_symbol(doc, &symbol.name, Some(symbol.clone()));
    }
    commit.output(json!({ "created": created, "changed": changed }));
    Ok(())
}
