// Port of KiCad 10.0.8 eeschema/fields_data_model.cpp (updateDataStoreSymbolField, SetValue, AddColumn,
// RemoveColumn, RenameColumn, ApplyData, getAttributeValue, setAttributeValue, and storageIsSharedAcrossPaths with a variant) over the list and the columns that
// eeschema/dialogs/dialog_symbol_fields_table.cpp fills (LoadFieldNames, OnAddField, OnRemoveField, OnRenameField,
// with SCH_SHEET_LIST::GetSymbols( SYMBOL_FILTER_NON_POWER )) and FieldNamesAreDuplicates
// (common/template_fieldnames.cpp).

use crate::core::ReadScope;
use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::kiid::Kiid;
use crate::sch::annotate::{Reference, SymbolFilter, sheet_symbols};
use crate::sch::common::KiidPath;
use crate::sch::field::{Field, FieldId, MANDATORY_FIELDS, field_names_are_duplicates, is_generated_field};
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;
use crate::sch::variants::Attribute;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::queries::QueryDef;
use super::sch_properties::convert_refs_to_kiids;
use super::{CommandError, Engine};

pub(super) const SYMBOL_SET_FIELDS: CommandDef = CommandDef {
    name: "symbol.set_fields",
    effects: &[],
    title: "Set symbol fields",
    description: "Sets fields of symbols by reference, as KiCad's symbol fields table applies its edits: every unit with \
                  the reference, on every sheet path, gets the value. A symbol on a shared sheet has one field for all \
                  its sheet paths, so the last edit of it wins. A field that the symbol lacks is added when the value \
                  is not empty: at the symbol's position, at the angle of the reference, hidden unless a field name \
                  template of the project shows it. A private field becomes public when it gets a value. The names \
                  ${DNP}, ${EXCLUDE_FROM_BOARD}, ${EXCLUDE_FROM_BOM}, ${EXCLUDE_FROM_POS_FILES}, and \
                  ${EXCLUDE_FROM_SIM} set the attribute with \"1\" and clear it with any other value. The reference \
                  and other generated names cannot be set. Power symbols are not in the table.",
    args: &[
        ArgDef::new("edits", ArgKind::FieldEdits, "The edits in order: each the reference of the symbols, the field name, and the new value.").required(),
        ArgDef::new(
            "variant",
            ArgKind::Text,
            "A design variant: the edits then change that variant of each symbol on its own sheet path (text, and the attributes dnp, exclude_from_bom, exclude_from_sim, exclude_from_pos_files), not the symbol itself. exclude_from_board always changes the symbol.",
        ),
    ],
    kicad_actions: &["eeschema.EditorControl.editSymbolFields"],
    run: symbol_set_fields,
};

pub(super) const SYMBOL_ADD_FIELD: CommandDef = CommandDef {
    name: "symbol.add_field",
    effects: &[],
    title: "Add symbol field",
    description: "Adds a field column to the symbol fields table and applies the table, as KiCad's Add Field button \
                  and OK do: every symbol of the table that lacks the field gets it, empty, at the symbol's position, \
                  at the angle of the reference, hidden unless a field name template of the project shows it. An empty \
                  name, or a name that a column has already (in any case for a mandatory field), is refused. A \
                  generated name such as ${FOO} adds no field. Power symbols are not in the table.",
    args: &[ArgDef::new("name", ArgKind::Text, "The field name.").required()],
    kicad_actions: &[],
    run: symbol_add_field,
};

pub(super) const SYMBOL_RENAME_FIELD: CommandDef = CommandDef {
    name: "symbol.rename_field",
    effects: &[],
    title: "Rename symbol field",
    description: "Renames a field column of the symbol fields table and applies the table, as KiCad's Rename Field \
                  button and OK do: each symbol of the table whose column text is not empty gets a new field with the \
                  new name and the text, placed as symbol.add_field places one, and loses its public fields of the old \
                  name, with their positions and visibility. The text of a generated column such as ${QUANTITY} is its \
                  name; a generated new name such as ${DNP} sets the attribute, and others add no field. Mandatory \
                  fields are not renamed. An empty new name, or one that a column has already, is refused.",
    args: &[
        ArgDef::new("from", ArgKind::Text, "Current field column name, e.g. \"Part Number\".").required(),
        ArgDef::new("to", ArgKind::Text, "New name for that column, e.g. \"MPN\".").required(),
        ArgDef::new(
            "keep_empty",
            ArgKind::Bool,
            "true: an empty field of the old name is renamed too, as KiCad does for a column added by hand; false: it is removed. Omitted: false.",
        )
        .default("false"),
    ],
    kicad_actions: &[],
    run: symbol_rename_field,
};

pub(super) const SYMBOL_REMOVE_FIELD: CommandDef = CommandDef {
    name: "symbol.remove_field",
    effects: &[],
    title: "Remove symbol field",
    description: "Removes a field column of the symbol fields table and applies the table, as KiCad's Remove Field \
                  button and OK do: every symbol of the table loses its public fields of that name. Mandatory fields \
                  are not removed, and a name that is not a column is refused.",
    args: &[ArgDef::new("name", ArgKind::Text, "The column's field name.").required()],
    kicad_actions: &[],
    run: symbol_remove_field,
};

pub(super) const SYMBOL_FIELDS: QueryDef = QueryDef {
    name: "symbol.fields",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Symbol fields table",
    description: "The symbol fields table of the schematic: one row for each unit of each symbol on each sheet path, \
                  in page order, without power symbols. A row holds the reference, the unit, the symbol id, the sheet \
                  path, the text of each field that is not private (a reference to another symbol shows as the file \
                  stores it), and the attributes dnp, exclude_from_board, exclude_from_bom, exclude_from_pos_files, \
                  and exclude_from_sim. With a variant, the field texts and the attributes are those of that variant on the row's sheet path.",
    args: &[ArgDef::new("variant", ArgKind::Text, "A design variant of the schematic; without it, the symbols as they are.")],
    run: symbol_fields,
};

const ATTRIBUTES: [&str; 5] = ["${DNP}", "${EXCLUDE_FROM_BOARD}", "${EXCLUDE_FROM_BOM}", "${EXCLUDE_FROM_POS_FILES}", "${EXCLUDE_FROM_SIM}"];

pub(crate) fn symbol_list(design: &Design) -> Vec<Reference> {
    let schematic = design.schematic();
    let mut list = Vec::new();
    for sheet in &schematic.hierarchy {
        sheet_symbols(&mut list, schematic, sheet, SymbolFilter::NonPower, false);
    }
    list
}

fn schematic_variant(design: &Design, args: &Args) -> Result<String, CommandError> {
    let requested = args.opt_text("variant").unwrap_or_default();
    if requested.is_empty() || requested.eq_ignore_ascii_case(crate::sch::variants::DEFAULT_VARIANT_NAME) {
        return Ok(String::new());
    }
    if design.schematic().variants.names.contains(requested) {
        Ok(requested.to_string())
    } else {
        Err(CommandError::argument("variant", format!("the schematic has no variant {requested:?}")))
    }
}

type StoreKey = (usize, Kiid, Option<KiidPath>);

fn symbol_set_fields(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let variant = schematic_variant(commit.design(), args)?;
    let list = symbol_list(commit.design());
    let mut store: Vec<(StoreKey, BTreeMap<String, String>)> = Vec::new();
    for edit in args.field_edits("edits") {
        if edit.field == FieldId::Reference.canonical_name() {
            return Err(CommandError::argument("edits", format!("the reference is not edited in the fields table; use field.set {{id: {:?}, field: \"Reference\", text: {:?}}}", edit.reference, edit.value)));
        }
        if is_generated_field(&edit.field) && !ATTRIBUTES.contains(&edit.field.as_str()) {
            return Err(CommandError::argument("edits", format!("{} is a generated field", edit.field)));
        }
        let rows: Vec<&Reference> = list.iter().filter(|row| row.reference == edit.reference).collect();
        if rows.is_empty() {
            return Err(CommandError::argument("edits", format!("no symbol in the fields table has the reference {}", edit.reference)));
        }
        for row in rows {
            let key = (row.screen, row.symbol, (!variant.is_empty()).then(|| row.sheet_path.clone()));
            let index = match store.iter().position(|(existing, _)| *existing == key) {
                Some(index) => index,
                None => {
                    store.push((key, BTreeMap::new()));
                    store.len() - 1
                }
            };
            store[index].1.insert(edit.field.clone(), edit.value.clone());
        }
    }
    for ((screen, id, path), fields) in store {
        let doc = DocId::Screen(screen);
        let design = commit.design();
        let Some(SchItem::Symbol(current)) = design.sch_item(doc, id) else {
            unreachable!("the fields table lists symbols of the design")
        };
        let mut symbol = current.clone();
        for (name, value) in &fields {
            apply_data(design, &mut symbol, name, value, false, path.as_ref(), &variant);
        }
        if symbol != *current {
            commit.modify(doc, id, |item| *item = Item::Sch(SchItem::Symbol(symbol)))?;
        }
    }
    Ok(())
}

fn attribute_of(name: &str) -> Option<Attribute> {
    match name {
        "${DNP}" => Some(Attribute::Dnp),
        "${EXCLUDE_FROM_BOARD}" => Some(Attribute::ExcludedFromBoard),
        "${EXCLUDE_FROM_BOM}" => Some(Attribute::ExcludedFromBom),
        "${EXCLUDE_FROM_POS_FILES}" => Some(Attribute::ExcludedFromPosFiles),
        "${EXCLUDE_FROM_SIM}" => Some(Attribute::ExcludedFromSim),
        _ => None,
    }
}

fn apply_data(design: &Design, symbol: &mut Symbol, name: &str, value: &str, user_added: bool, path: Option<&KiidPath>, variant: &str) {
    if let Some(attribute) = attribute_of(name) {
        let variant = if attribute == Attribute::ExcludedFromBoard { "" } else { variant };
        symbol.set_attribute(attribute, value == "1", path, variant);
        return;
    }
    if is_generated_field(name) {
        return;
    }
    let mut index = symbol.fields.iter().position(|field| field.display_name() == name);
    if let Some(found) = index
        && symbol.fields[found].private
    {
        if value.is_empty() {
            return;
        }
        symbol.fields[found].private = false;
    }
    if index.is_none() && (!value.is_empty() || user_added) {
        symbol.fields.push(new_field(design, symbol, name));
        index = Some(symbol.fields.len() - 1);
    }
    let Some(index) = index else { return };
    let text = convert_refs_to_kiids(design, value);
    if variant.is_empty() {
        symbol.fields[index].set_text(&text);
    } else {
        let name = symbol.fields[index].display_name().into_owned();
        symbol.set_field_text(&name, &text, path, variant);
    }
}

pub(super) fn new_field(design: &Design, symbol: &Symbol, name: &str) -> Field {
    let mut field = Field::new(FieldId::User, name, symbol.next_field_ordinal());
    let size = design.drawing.default_text_size;
    field.text.size.x = size;
    field.text.size.y = size;
    field.text.angle = symbol.fields.iter().find(|field| field.id == FieldId::Reference).map_or(0.0, |field| field.text.angle);
    field.text.visible = design.drawing.template_field_names.iter().find(|(template, _)| template == name).is_some_and(|&(_, visible)| visible);
    field.text.pos = symbol.position;
    field
}

fn is_mandatory_name(name: &str) -> bool {
    MANDATORY_FIELDS.iter().any(|id| field_names_are_duplicates(name, &id.canonical_name()))
}

fn columns(design: &Design, symbols: &[(usize, Kiid)]) -> Vec<String> {
    let mut names: Vec<String> = MANDATORY_FIELDS.iter().map(|id| id.canonical_name().to_owned()).collect();
    names.push("${QUANTITY}".to_string());
    names.push("${ITEM_NUMBER}".to_string());
    let mut user = std::collections::BTreeSet::new();
    for &(screen, id) in symbols {
        user.extend(table_symbol(design, screen, id).fields.iter().filter(|field| !field.id.is_mandatory() && !field.private).map(|field| field.name.clone()));
    }
    names.extend(user);
    names.extend(design.drawing.template_field_names.iter().map(|(name, _)| name.clone()));
    names
}

fn table_symbol(design: &Design, screen: usize, id: Kiid) -> &Symbol {
    let Some(SchItem::Symbol(symbol)) = design.sch_item(DocId::Screen(screen), id) else {
        unreachable!("the fields table lists symbols of the design")
    };
    symbol
}

fn table_symbols(design: &Design) -> Vec<(usize, Kiid)> {
    let mut symbols = Vec::new();
    for row in symbol_list(design) {
        if !symbols.contains(&(row.screen, row.symbol)) {
            symbols.push((row.screen, row.symbol));
        }
    }
    symbols
}

fn apply_columns(commit: &mut Commit, edit: impl Fn(&Design, &mut Symbol)) -> Result<(), CommandError> {
    for (screen, id) in table_symbols(commit.design()) {
        let design = commit.design();
        let current = table_symbol(design, screen, id);
        let mut symbol = current.clone();
        edit(design, &mut symbol);
        if symbol != *current {
            commit.modify(DocId::Screen(screen), id, |item| *item = Item::Sch(SchItem::Symbol(symbol)))?;
        }
    }
    Ok(())
}

fn existing_column(design: &Design, arg: &str, name: &str) -> Result<(), CommandError> {
    if is_mandatory_name(name) {
        return Err(CommandError::Refused(format!("{name} is a mandatory field")));
    }
    if !columns(design, &table_symbols(design)).iter().any(|column| field_names_are_duplicates(column, name)) {
        return Err(CommandError::argument(arg, format!("no column of the fields table is named {name}")));
    }
    Ok(())
}

fn new_column(design: &Design, arg: &str, name: &str) -> Result<(), CommandError> {
    if name.is_empty() {
        return Err(CommandError::bad_argument(arg, "the field needs a name"));
    }
    if columns(design, &table_symbols(design)).iter().any(|column| field_names_are_duplicates(column, name)) {
        return Err(CommandError::Refused(format!("the fields table already has a column {name}")));
    }
    Ok(())
}

fn store_value(symbol: &Symbol, name: &str) -> String {
    match symbol.fields.iter().find(|field| field.display_name() == name) {
        Some(field) if field.private => String::new(),
        Some(field) => field.text.text.clone(),
        None if is_generated_field(name) => name.to_string(),
        None => String::new(),
    }
}

fn symbol_add_field(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let name = args.text("name");
    new_column(commit.design(), "name", name)?;
    apply_columns(commit, |design, symbol| {
        let value = store_value(symbol, name);
        apply_data(design, symbol, name, &value, true, None, "");
    })
}

fn symbol_rename_field(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (from, to) = (args.text("from"), args.text("to"));
    existing_column(commit.design(), "from", from)?;
    if from == to {
        return Ok(());
    }
    new_column(commit.design(), "to", to)?;
    apply_columns(commit, |design, symbol| {
        let value = store_value(symbol, from);
        let had_it = symbol.fields.iter().any(|field| field.display_name() == from);
        apply_data(design, symbol, to, &value, args.bool("keep_empty") && had_it, None, "");
        symbol.fields.retain(|field| field.id.is_mandatory() || field.private || field.name != from);
    })
}

fn symbol_remove_field(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let name = args.text("name");
    existing_column(commit.design(), "name", name)?;
    apply_columns(commit, |_, symbol| symbol.fields.retain(|field| field.id.is_mandatory() || field.private || field.name != name))
}

fn symbol_fields(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let variant = schematic_variant(design, args)?;
    let rows: Vec<Value> = symbol_list(design)
        .iter()
        .map(|row| {
            let Some(SchItem::Symbol(symbol)) = design.sch_item(DocId::Screen(row.screen), row.symbol)
            else {
                unreachable!("the fields table lists symbols of the design")
            };
            let path = Some(&row.sheet_path);
            let fields: Map<String, Value> = symbol
                .fields
                .iter()
                .filter(|field| !field.private)
                .map(|field| {
                    let name = field.display_name();
                    let text = symbol.get_field_text(&name, path, &variant).unwrap_or_else(|| field.text.text.clone());
                    (name.into_owned(), json!(text))
                })
                .collect();
            json!({
                "reference": row.reference,
                "unit": row.unit,
                "id": row.symbol.to_string(),
                "sheet": row.sheet_path.as_string(),
                "fields": fields,
                "dnp": symbol.get_attribute(Attribute::Dnp, path, &variant),
                "exclude_from_board": symbol.excluded_from_board,
                "exclude_from_bom": symbol.get_attribute(Attribute::ExcludedFromBom, path, &variant),
                "exclude_from_pos_files": symbol.get_attribute(Attribute::ExcludedFromPosFiles, path, &variant),
                "exclude_from_sim": symbol.get_attribute(Attribute::ExcludedFromSim, path, &variant),
            })
        })
        .collect();
    Ok(json!({ "rows": rows }))
}
