// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_fields_table.cpp (LoadFieldNames, setScope, ApplyBomPreset) over
// eeschema/fields_data_model.cpp: the rows and columns that the symbol fields table shows.

use crate::core::ReadScope;
use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::jobs::bom_model::{DataModel, GridRow, ITEM_NUMBER_VARIABLE, QUANTITY_VARIABLE, Reference, Scope, generated_field_display_name};
use crate::sch::field::{FieldId, MANDATORY_FIELDS};
use crate::sch::field::template_field_names;
use crate::sch::netlist::with_loaded;
use crate::settings::bom_settings::{BomFmtPreset, BomPreset};
use crate::settings::params::ParamValue;

use super::args::{ArgDef, ArgKind, Args};
use super::checks::erc_input;
use super::queries::QueryDef;
use super::sch_create::screen_document;
use super::{CommandError, Engine};

pub(super) const SYMBOL_FIELDS_TABLE: QueryDef = QueryDef {
    name: "symbol.fields_table",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Symbol fields table grid",
    description: "The grid of KiCad's Symbol Fields Table: the columns with their labels, visibility and grouping, and one \
                  row for each symbol or group of symbols, with the text of each column as the table shows it (the \
                  reference column lists the references of a group as a range). The columns are the mandatory fields, \
                  ${QUANTITY} and ${ITEM_NUMBER}, the user fields of the symbols, and the project's template field names, \
                  then those of the preset. The preset is the argument, else the project's `schematic.bom_settings`, \
                  else Default Editing. Power symbols are not in the table.",
    args: &[
        ArgDef::new("scope", ArgKind::Text, "The symbols that the table lists: all sheets, the sheet, or the sheet and those below it.")
            .values(&["all", "sheet", "sheet_down"])
            .default("\"all\""),
        ArgDef::new("document", ArgKind::Text, "Schematic document of the sheet for the scopes sheet and sheet_down, which require it. Omitted: allowed only with scope all."),
        ArgDef::new("page", ArgKind::Text, "Page number of that sheet, when several sheets use the document's file. Omitted: the first sheet path."),
        ArgDef::new(
            "preset",
            ArgKind::Json,
            "View preset in the project file's shape: name, fields_ordered ({name, label, show, group_by} objects), sort_field, sort_asc, filter_string, group_symbols, exclude_dnp, and include_excluded_from_bom (false when left out), e.g. {\"name\":\"by value\",\"fields_ordered\":[{\"name\":\"Reference\",\"label\":\"Refs\",\"show\":true,\"group_by\":false},{\"name\":\"Value\",\"label\":\"Value\",\"show\":true,\"group_by\":true}],\"sort_field\":\"Value\",\"sort_asc\":true,\"filter_string\":\"\",\"group_symbols\":true,\"exclude_dnp\":false}. Omitted: the project's schematic.bom_settings, else Default Editing.",
        ),
        ArgDef::new("format", ArgKind::Json, "BOM format preset, all keys required: name, field_delimiter, string_delimiter, ref_delimiter, ref_range_delimiter, keep_tabs, keep_line_breaks, e.g. {\"name\":\"CSV\",\"field_delimiter\":\",\",\"string_delimiter\":\"\\\"\",\"ref_delimiter\":\",\",\"ref_range_delimiter\":\"\",\"keep_tabs\":false,\"keep_line_breaks\":false}; the answer then holds `export`, the table as BOM file text. Omitted: no export."),
        ArgDef::new("detail", ArgKind::Bool, "Add to each row `resolved` (the cells with their variables resolved), `overridden` (true where the current variant sets its own value), `defaults` (the values without the variant, empty when no variant is current), `dnp` and `excluded` (how many are marked DNP, and how many are excluded from the BOM and so never exported), `populated` (the quantity without both) and `children` (the rows of a group, one for each symbol, as the expanded group shows them).").default("false"),
        ArgDef::new("resolve", ArgKind::Bool, "Show the text with its variables resolved, as the cell tooltip does.").default("false"),
    ],
    run: symbol_fields_table,
};

fn scope_of(name: &str) -> Scope {
    match name {
        "sheet" => Scope::Sheet,
        "sheet_down" => Scope::SheetRecursive,
        _ => Scope::All,
    }
}

fn symbol_fields_table(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let loaded = erc_input(engine)?;
    let design = engine.design();
    let scope = scope_of(args.text("scope"));
    let current = match args.opt_text("document") {
        Some(name) => Some(super::sch_clipboard::current_sheet(design, screen_document(design, name)?, args.opt_text("page"))?.path),
        None if scope != Scope::All => return Err(CommandError::bad_argument("document", "the sheet scopes need a document")),
        None => None,
    };
    let variant = design.schematic().variants.get_current_variant().to_string();
    let project_preset = loaded.project.as_ref().and_then(|project| project.get("schematic.bom_settings")).and_then(BomPreset::from_json);
    let preset = match args.opt_json("preset") {
        Some(given) => BomPreset::from_json(given).ok_or_else(|| CommandError::bad_argument("preset", "is not a BOM preset"))?,
        None => project_preset.unwrap_or_else(BomPreset::default_editing),
    };
    let format = match args.opt_json("format") {
        Some(given) => Some(BomFmtPreset::from_json(given).ok_or_else(|| CommandError::bad_argument("format", "is not a BOM format preset"))?),
        None => None,
    };
    let template_names: Vec<String> =
        template_field_names(loaded.project.as_ref().and_then(|project| project.get("schematic.drawing.field_names"))).into_iter().map(|(name, _)| name).collect();
    with_loaded(&loaded, |netlist| {
        let design = netlist.design;
        let mut references: Vec<Reference> = Vec::new();
        for sheet in netlist.hierarchy() {
            for (screen, _, symbol) in netlist.sheet_symbols(sheet) {
                if design.symbol_ref(screen, symbol, sheet, false).starts_with('#') || design.lib_symbol(screen, symbol).is_none() {
                    continue;
                }
                references.push(Reference::new(design, sheet, screen, symbol));
            }
        }
        let mut model = DataModel::new(netlist, references);
        model.set_current_variant(&variant);
        for id in MANDATORY_FIELDS {
            let name = id.canonical_name();
            model.add_column(&name, &name);
        }
        for variable in [QUANTITY_VARIABLE, ITEM_NUMBER_VARIABLE] {
            model.add_column(variable, &generated_field_display_name(variable));
        }
        let mut user_field_names: BTreeSet<String> = BTreeSet::new();
        for symbol in model.symbols() {
            for field in &symbol.fields {
                if !field.id.is_mandatory() && !field.private {
                    user_field_names.insert(field.display_name().into_owned());
                }
            }
        }
        for name in &user_field_names {
            model.add_column(name, &generated_field_display_name(name));
        }
        for name in &template_names {
            if !user_field_names.contains(name) {
                model.add_column(name, &generated_field_display_name(name));
            }
        }
        let path = current.as_ref().and_then(|path| design.sheets.iter().position(|sheet| sheet.path == *path)).unwrap_or(0);
        model.set_scope(scope, path);
        model.apply_bom_preset(&preset);
        let columns: Vec<Value> = model
            .fields_ordered()
            .into_iter()
            .map(|field| json!({ "name": field.name, "label": field.label, "show": field.show, "group_by": field.group_by }))
            .collect();
        let detail = args.bool("detail");
        let grid = if detail { model.grid_detailed(args.bool("resolve")) } else { model.grid(args.bool("resolve")) };
        let row_json = |row: &GridRow| {
            let symbols: Vec<Value> =
                row.symbols.iter().map(|s| json!({ "id": s.id.to_string(), "reference": s.reference, "unit": s.unit, "sheet": design.sheets[s.sheet].path.as_string() })).collect();
            let mut answer = json!({ "cells": row.cells, "inherited": row.inherited, "symbols": symbols });
            if detail {
                answer["resolved"] = json!(row.resolved);
                answer["overridden"] = json!(row.overridden);
                answer["populated"] = json!(row.populated);
                answer["dnp"] = json!(row.dnp);
                answer["excluded"] = json!(row.excluded);
                answer["defaults"] = json!(row.defaults);
            }
            answer
        };
        let rows: Vec<Value> = grid
            .iter()
            .map(|row| {
                let mut answer = row_json(row);
                if detail {
                    answer["children"] = row.children.iter().map(row_json).collect();
                }
                answer
            })
            .collect();
        let mut answer = json!({ "reference_column": FieldId::Reference.canonical_name(), "preset": preset.to_json(), "columns": columns, "rows": rows });
        if let Some(format) = &format {
            answer["export"] = json!(model.export(format));
        }
        Ok(answer)
    })
    .map_err(CommandError::from)
}
