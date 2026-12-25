// Port of KiCad 10.0.8 eeschema/dialogs/dialog_edit_symbols_libid.cpp (DIALOG_EDIT_SYMBOLS_LIBID::initDlg,
// onClickOrphansButton, validateLibIds, TransferDataFromWindow) and SCH_SYMBOL::UpdateFields
// (eeschema/sch_symbol.cpp).

use crate::core::{Effect, ReadScope};
use std::cmp::Ordering;

use serde_json::{Value, json};

use crate::kiid::Kiid;
use crate::library::LibraryKind;
use crate::sch::LibSymbol;
use crate::sch::annotate::{self, SymbolFilter};
use crate::sch::common::{LibId, unescape_string};
use crate::sch::field::{Field, FieldId};
use crate::sch::lib_symbol::str_num_cmp_ignore_case;
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;

use super::super::sch_item::placed_symbol;
use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::design::{Design, DocId, Item};
use super::super::queries::QueryDef;
use super::super::sch_change_symbols::append_lib_symbol;
use super::super::sch_create::{add_user_field, index_of_field};
use super::super::{CommandError, Engine};
use super::export::library_symbol;

pub(in crate::core) const SYMBOL_SET_LIBRARY_LINKS: CommandDef = CommandDef {
    name: "symbol.set_library_links",
    effects: &[Effect::ContactsLibraryServer],
    title: "Edit symbol library links",
    description: "Changes the library identifier of every symbol that has the identifier in from, as KiCad's Bulk Edit \
                  Symbol Library Links does for each row of its grid whose new identifier is set. Each symbol takes \
                  the flattened library symbol of the new identifier; a value that is the old symbol name follows the \
                  new name. With update_fields the symbol's fields take the library symbol's text. A new identifier \
                  that is not valid or whose symbol cannot be loaded refuses the command, and nothing changes.",
    args: &[
        ArgDef::new("links", ArgKind::Json, "Array of {\"from\",\"to\"} LIBRARY:NAME objects, e.g. [{\"from\":\"Device:R\",\"to\":\"Mylib:R\"}]; the from values are lib_id of rows of symbol.library_links. Omitted or not an array: nothing changes."),
        ArgDef::new("update_fields", ArgKind::Bool, "Replaces the symbols' fields by the fields of the new library symbols.").default("false"),
    ],
    kicad_actions: &["eeschema.EditorControl.editSymbolLibraryLinks"],
    run: symbol_set_library_links,
};

pub(in crate::core) const SYMBOL_LIBRARY_LINKS: QueryDef = QueryDef {
    name: "symbol.library_links",
    effects: &[Effect::ContactsLibraryServer],
    scope: ReadScope::Schematic,
    title: "Symbol library links",
    description: "The rows of KiCad's Bulk Edit Symbol Library Links grid: each library identifier that the schematic's \
                  symbols use, with the references of its symbols (sorted, a reference once) and whether the library \
                  symbol is missing (orphan). An orphan row lists as candidates the identifiers of the libraries that \
                  hold a symbol of its name, in the order of the library names.",
    args: &[],
    run: symbol_library_links,
};

struct Candidate {
    screen: usize,
    symbol: Kiid,
    reference: String,
    lib_id: LibId,
    orphan: bool,
    row: usize,
}

fn uni_string(id: &LibId) -> String {
    if id.lib_nickname.is_empty() { id.item_name.clone() } else { format!("{}:{}", id.lib_nickname, id.item_name) }
}

fn candidates(design: &Design) -> (Vec<Candidate>, Vec<(String, String, bool)>) {
    let schematic = design.schematic();
    let mut references = Vec::new();
    for sheet in &schematic.hierarchy {
        annotate::sheet_symbols(&mut references, schematic, sheet, SymbolFilter::All, true);
    }
    let mut symbols: Vec<Candidate> = references
        .into_iter()
        .map(|reference| {
            let screen = &schematic.screens[reference.screen].screen;
            let lib_id = placed_symbol(screen, reference.symbol).map(|symbol| symbol.lib_id.clone()).unwrap_or_default();
            Candidate { screen: reference.screen, symbol: reference.symbol, reference: reference.reference, lib_id, orphan: reference.lib.is_none(), row: 0 }
        })
        .collect();
    symbols.sort_by(|a, b| match a.lib_id.cmp(&b.lib_id) {
        Ordering::Equal => a.reference.as_bytes().cmp(b.reference.as_bytes()),
        other => other,
    });
    let mut rows: Vec<(String, String, bool)> = Vec::new();
    let Some(first) = symbols.first() else { return (symbols, rows) };
    let mut last_libid = uni_string(&first.lib_id);
    let (mut row, mut references, mut last_ref, mut mark) = (0, String::new(), String::new(), first.orphan);
    for symbol in &mut symbols {
        let libid = uni_string(&symbol.lib_id);
        if last_libid != libid {
            rows.push((last_libid.clone(), std::mem::take(&mut references), mark));
            mark = symbol.orphan;
            last_libid = libid;
            row += 1;
        } else if symbol.reference == last_ref {
            symbol.row = row;
            continue;
        }
        last_ref = symbol.reference.clone();
        if !references.is_empty() {
            references.push_str(", ");
        }
        references.push_str(&symbol.reference);
        symbol.row = row;
    }
    rows.push((last_libid, references, mark));
    (symbols, rows)
}

fn orphan_candidates(design: &Design, orphan: &str) -> Vec<String> {
    let name = LibId::parse(orphan).map(|id| id.item_name).unwrap_or_else(|_| orphan.to_string());
    let mut libraries: Vec<&str> = design
        .library_manager
        .rows(LibraryKind::Symbol)
        .iter()
        .filter(|row| !row.disabled)
        .map(|row| row.nickname.as_str())
        .collect();
    libraries.sort_by(|a, b| str_num_cmp_ignore_case(a, b));
    design.library_manager.load_all(LibraryKind::Symbol);
    let holds = |nickname: &str| match design.library(nickname) {
        Some(doc) => design.lib(doc).symbol(&name).is_some(),
        None => design.library_manager.symbol_library(nickname).is_ok_and(|library| library.lib.symbol(&name).is_some()),
    };
    libraries.into_iter().filter(|nickname| holds(nickname)).map(|nickname| format!("{nickname}:{name}")).collect()
}

fn symbol_library_links(engine: &Engine, _args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let (_, rows) = candidates(design);
    let rows: Vec<Value> = rows
        .into_iter()
        .map(|(lib_id, references, orphan)| {
            let candidates = if orphan { orphan_candidates(design, &lib_id) } else { Vec::new() };
            json!({ "lib_id": unescape_string(&lib_id), "references": unescape_string(&references), "orphan": orphan, "candidates": candidates })
        })
        .collect();
    Ok(json!({ "rows": rows }))
}

fn reset_other_fields(symbol: &mut Symbol, lib: &LibSymbol) {
    let position = symbol.position;
    for lib_field in lib.ordered_fields() {
        let index = match index_of_field(symbol, lib_field) {
            Some(index) => index,
            None if lib_field.id.is_mandatory() => continue,
            None => {
                let index = add_user_field(symbol, lib_field);
                let field = &mut symbol.fields[index];
                *field = Field { id: field.id, name: field.name.clone(), ordinal: field.ordinal, ..lib_field.clone() };
                field.text.pos = position + lib_field.text.pos;
                index
            }
        };
        let field = &mut symbol.fields[index];
        field.private = lib_field.private;
        if lib_field.id == FieldId::Value {
            field.set_text(&unescape_string(&lib_field.text.text));
        } else {
            field.set_text(&lib_field.text.text);
        }
    }
}

fn symbol_set_library_links(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let links: Vec<(String, LibId)> = args
        .opt_json("links")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|link| {
            let text = |key: &str| link.get(key).and_then(Value::as_str).ok_or_else(|| CommandError::argument("links", format!("each link needs a text {key:?}")));
            let (from, to) = (text("from")?, text("to")?);
            let id = LibId::parse(to).ok().filter(LibId::is_valid).ok_or_else(|| {
                CommandError::argument("links", format!("Symbol library identifier {to} is not valid."))
            })?;
            Ok((from.to_string(), id))
        })
        .collect::<Result<_, CommandError>>()?;
    let (symbols, _) = candidates(commit.design());
    let mut targets: Vec<(Kiid, usize, LibId, LibSymbol)> = Vec::new();
    for (from, id) in &links {
        if uni_string(id) == *from {
            continue;
        }
        let Some(lib) = library_symbol(commit, id) else {
            return Err(CommandError::Refused(format!(
                "Error loading symbol {} from library {}.",
                unescape_string(&id.item_name),
                unescape_string(&id.lib_nickname)
            )));
        };
        for candidate in symbols.iter().filter(|candidate| uni_string(&candidate.lib_id) == *from) {
            if !targets.iter().any(|(symbol, ..)| *symbol == candidate.symbol) {
                targets.push((candidate.symbol, candidate.screen, id.clone(), lib.clone()));
            }
        }
    }
    for (symbol_id, screen, id, lib) in targets {
        let doc = DocId::Screen(screen);
        let Some(SchItem::Symbol(current)) = commit.design().sch_item(doc, symbol_id) else { continue };
        let mut symbol = current.clone();
        let proxy = unescape_string(&symbol.lib_id.item_name);
        if let Some(value) = symbol.fields.iter_mut().find(|field| field.id == FieldId::Value)
            && proxy == value.text.text
        {
            value.set_text(&unescape_string(&id.item_name));
        }
        symbol.lib_id = id;
        let entry = append_lib_symbol(commit, doc, &mut symbol, lib)?;
        symbol.update_pins(Some(&entry));
        if args.bool("update_fields") {
            reset_other_fields(&mut symbol, &entry);
        }
        commit.modify(doc, symbol_id, |item| *item = Item::Sch(SchItem::Symbol(symbol)))?;
    }
    Ok(())
}
