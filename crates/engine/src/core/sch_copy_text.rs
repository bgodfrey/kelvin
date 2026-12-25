// Port of KiCad 10.0.8 eeschema/tools/sch_tool_utils.cpp (GetSchItemAsText, GetSelectedItemsAsText), with
// SCH_EDITOR_CONTROL::CopyAsText (eeschema/tools/sch_editor_control.cpp) and SYMBOL_EDITOR_EDIT_TOOL::CopyAsText
// (eeschema/tools/symbol_editor_edit_tool.cpp).

use crate::core::ReadScope;
use std::cell::OnceCell;

use serde_json::{Value, json};

use crate::font::strings::{restore_escaped_markers, unescape_string};
use crate::kiid::Kiid;
use crate::project::Project;
use crate::sch::connectivity::lib_symbol_text;
use crate::sch::label::Label;
use crate::sch::lib_symbol::{LibItem, LibSymbol};
use crate::sch::plot::job::{SchPlotSession, session_of_loaded};
use crate::sch::plot::label::label_shown_text;
use crate::sch::screen::SchItem;
use crate::sch::text::TextBox;

use super::args::{ArgDef, ArgKind, Args};
use super::design::DocId;
use super::queries::QueryDef;
use super::checks::erc_input;
use super::sch_edit::Work;
use super::{CommandError, Engine};

pub(super) const COPY_AS_TEXT: QueryDef = QueryDef {
    name: "clipboard.copy_as_text",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Copy as text",
    description: "Returns the text that KiCad's Copy as Text puts on the clipboard: the shown text of each item in the \
                  order given, trimmed, one per line; an item without text adds nothing. A text, a label, a sheet pin, \
                  a text box and a table cell give their text with the variables of the document's first sheet \
                  resolved; a table gives its cells, a tab between columns and a line end between rows; a pin gives \
                  its shown name. With library and symbol, the ids are draw items of that library symbol, as in the \
                  symbol editor.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "Schematic items, symbol pins, sheet pins or table cells, or draw items of the library symbol.").required(),
        ArgDef::new("library", ArgKind::Text, "Library nickname, for draw items of a library symbol; give both library and symbol or neither. Omitted: ids are schematic or board items."),
        ArgDef::new("symbol", ArgKind::Text, "Symbol name in the library; give both library and symbol or neither. Omitted: ids are schematic or board items."),
    ],
    run: copy_as_text,
};

fn joined(texts: impl Iterator<Item = String>) -> String {
    texts.map(|text| text.trim().to_string()).filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n")
}

fn copy_as_text(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let ids = args.ids("ids");
    let text = match (args.opt_text("library"), args.opt_text("symbol")) {
        (Some(library), Some(name)) => {
            let lib = engine.design().library_view(library)?;
            let symbol = lib.symbol(name).ok_or_else(|| CommandError::Refused(format!("the library has no symbol {name:?}")))?;
            let symbol = lib.flatten(symbol);
            let mut texts = Vec::new();
            for &id in ids {
                let item = symbol.items.iter().find(|item| item.uuid() == id).ok_or(CommandError::UnknownItem(id))?;
                texts.push(lib_item_text(&symbol, item));
            }
            joined(texts.into_iter())
        }
        (None, None) => {
            let mut texts = Vec::new();
            let session = OnceCell::new();
            for &id in ids {
                match super::pcb_copy_text::board_text(engine.design(), id) {
                    Some(text) => texts.push(text),
                    None => texts.extend(schematic_texts(engine, &session, &[id])?),
                }
            }
            joined(texts.into_iter())
        }
        _ => return Err(CommandError::bad_argument("symbol", "library and symbol go together")),
    };
    Ok(json!({ "text": text }))
}

fn lib_item_text(symbol: &LibSymbol, item: &LibItem) -> String {
    let shown = |raw: &str| restore_escaped_markers(&lib_symbol_text(symbol, &unescape_string(raw), 0));
    match item {
        LibItem::Text(text) => shown(&text.text.text),
        LibItem::TextBox(text_box) => shown(&text_box.text.text),
        LibItem::Pin(pin) => pin.name.clone(),
        LibItem::Shape(_) => String::new(),
    }
}

fn schematic_texts(engine: &Engine, session: &OnceCell<Option<SchPlotSession>>, ids: &[Kiid]) -> Result<Vec<String>, CommandError> {
    let design = engine.design();
    let mut texts = Vec::new();
    for &id in ids {
        let found = design.documents().into_iter().filter(|doc| matches!(doc, DocId::Screen(_))).find_map(|doc| {
            let screen = design.screen(doc);
            screen.items.iter().find_map(|item| {
                let work = || Work::new(design, doc);
                let cell_text = |cell: &TextBox| work().text(&cell.text.text);
                match item {
                    _ if item.uuid() == id => Some(match item {
                        SchItem::Text(text) => work().text(&text.text.text),
                        SchItem::Label(label) => label_text(engine, session, doc, label).unwrap_or_else(|| work().text(&label.text.text)),
                        SchItem::TextBox(text_box) => cell_text(text_box),
                        SchItem::Table(table) => {
                            let columns = table.column_count.max(1) as usize;
                            let rows: Vec<String> =
                                table.cells.chunks(columns).map(|row| row.iter().map(cell_text).collect::<Vec<_>>().join("\t")).collect();
                            rows.join("\n")
                        }
                        _ => String::new(),
                    }),
                    SchItem::Symbol(symbol) => symbol
                        .pins
                        .iter()
                        .find(|pin| pin.uuid == id)
                        .map(|pin| if pin.alt.is_empty() { pin.base_name.clone() } else { pin.alt.clone() }),
                    SchItem::Sheet(sheet) => sheet.pins.iter().find(|pin| pin.uuid == id).map(|pin| work().text(&pin.text.text)),
                    SchItem::Table(table) => table.cells.iter().find(|cell| cell.uuid == id).map(cell_text),
                    _ => None,
                }
            })
        });
        texts.push(found.ok_or(CommandError::UnknownItem(id))?);
    }
    Ok(texts)
}

fn label_text(engine: &Engine, session: &OnceCell<Option<SchPlotSession>>, doc: DocId, label: &Label) -> Option<String> {
    if !label.text.text.contains("${") {
        return None;
    }
    let DocId::Screen(screen) = doc else { return None };
    let session = session
        .get_or_init(|| {
            let loaded = erc_input(engine).ok()?;
            let root = loaded.schematic.top_levels.first().map(|top| loaded.schematic.screens[top.screen].file.clone())?;
            let project = engine.project.as_ref().and_then(|project| Project::open(&project.path).ok());
            Some(session_of_loaded(loaded, root, project))
        })
        .as_ref()?;
    let sheet = session.schematic.hierarchy.iter().position(|path| path.screen == screen)?;
    Some(label_shown_text(label, &session.context(sheet)))
}
