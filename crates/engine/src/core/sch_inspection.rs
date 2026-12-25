// Port of KiCad 10.0.8 eeschema/tools/sch_inspection_tool.cpp (DiffSymbol): the Summary page of the schematic and
// library compare. The Visual page, which draws the two symbols, is not part of the report.

use crate::core::ReadScope;
use serde_json::{Value, json};

use super::sch_item::placed_symbol;
use super::args::{ArgDef, ArgKind, Args};
use super::queries::QueryDef;
use super::{CommandError, Engine};
use crate::kiid::Kiid;
use crate::font::strings::escape_html;
use crate::sch::erc::diff_report::compare_with_report;
use crate::sch::erc::library::{Libraries, SymbolLookup};
use crate::sch::field::FieldId;

const ITEM: ArgDef = ArgDef::new("item", ArgKind::Text, "The uuid of the symbol.").required();

pub(super) const DIFF_SYMBOL: QueryDef = QueryDef {
    name: "sch.diff_symbol",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Compare symbol with library",
    description: "Reports how a symbol of the schematic differs from its library item, as Compare Symbol with Library \
                  of the Inspect menu does: each difference of the graphics, pins, fields, footprint filters and keywords, \
                  or the library that cannot be read. Returns the Summary page of the report.",
    args: &[ITEM],
    run: diff_symbol,
};

const MANAGE: &str = "&nbsp;&nbsp;&nbsp<a href='$CONFIG'>Manage Symbol Libraries</a>";

fn diff_symbol(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let id = Kiid::parse(args.text("item")).ok_or_else(|| CommandError::Argument { name: "item".to_string(), reason: format!("{} is not a uuid", args.text("item")) })?;
    let design = engine.design();
    let Some(schematic) = design.schematic.as_ref() else {
        return Err(CommandError::Refused("the design has no schematic to inspect".to_string()));
    };
    let placed = schematic.screens.iter().find_map(|screen| {
        placed_symbol(&screen.screen, id).map(|symbol| (screen, symbol))
    });
    let Some((screen, symbol)) = placed else { return Err(CommandError::Refused("Select a symbol to diff against its library equivalent.".to_string())) };
    let reference = symbol.fields.iter().find(|field| field.id == FieldId::Reference).map(|field| field.text.text.clone()).unwrap_or_default();
    let (lib_name, symbol_name) = (&symbol.lib_id.lib_nickname, &symbol.lib_id.item_name);
    let mut lines = vec![
        "<h7>Schematic vs library diff for:</h7>".to_string(),
        format!(
            "<ul><li>{}</li><li>Library: {}</li><li>Library item: {}</li></ul>",
            escape_html(&format!("Symbol {}", crate::font::strings::unescape_string(&reference))),
            escape_html(lib_name),
            escape_html(symbol_name)
        ),
        String::new(),
    ];
    let mut libraries = Libraries::new(&design.dir, engine.project.is_some());
    match libraries.find_symbol(lib_name, symbol_name) {
        SymbolLookup::NoRow => lines.push(format!("The library is not included in the current configuration.{MANAGE}")),
        SymbolLookup::Disabled => lines.push(format!("The library is not enabled in the current configuration.{MANAGE}")),
        SymbolLookup::Missing => lines.push(format!("The library no longer contains the item {symbol_name}.")),
        SymbolLookup::Found(library) => {
            let Some(cached) = screen.screen.lib_symbols.get(&symbol.sch_symbol_library_name()) else {
                return Err(CommandError::Refused("The symbol has no library symbol in the schematic.".to_string()));
            };
            let mut placed = cached.clone();
            placed.fields = symbol.fields.clone();
            if !compare_with_report(&placed, &library, &mut lines) {
                lines.push("No relevant differences detected.".to_string());
            }
        }
    }
    Ok(json!({ "pages": [{ "title": "Summary", "lines": lines }] }))
}
