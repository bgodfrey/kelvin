use serde_json::{Value, json};

use crate::library::search::{FootprintFilter, search_in as library_search};
use crate::library::{LibraryError, LibraryKind, split_lib_id};

use super::args::{ArgDef, ArgKind, Args};
use super::{CommandError, Engine};

pub const LIST_ARGS: &[ArgDef] = &[ArgDef::new("kind", ArgKind::Text, "The kind of library.").values(LibraryKind::NAMES).required()];

pub const ITEMS_ARGS: &[ArgDef] = &[
    ArgDef::new("kind", ArgKind::Text, "The kind of library.").values(LibraryKind::NAMES).required(),
    ArgDef::new("library", ArgKind::Text, "The library nickname, as library.list names it.").required(),
    ArgDef::new("offset", ArgKind::Integer, "The number of items to skip.").default("0"),
    ArgDef::new("limit", ArgKind::Integer, "The largest number of items to return.").default("200"),
];

pub const ITEM_ARGS: &[ArgDef] = &[
    ArgDef::new("kind", ArgKind::Text, "The kind of library item.").values(LibraryKind::NAMES).required(),
    ArgDef::new("lib_id", ArgKind::Text, "The item as Nickname:Name.").required(),
];

fn kind(args: &Args) -> LibraryKind {
    LibraryKind::parse(args.text("kind")).expect("the argument table limits the kind")
}

fn refused(error: LibraryError) -> CommandError {
    CommandError::Refused(error.to_string())
}

fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("a library summary is plain data")
}

pub fn list(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let kind = kind(args);
    let libraries = engine.libraries();
    let rows: Vec<Value> = libraries
        .rows(kind)
        .iter()
        .map(|row| {
            let mut value = to_json(row);
            value["exists"] = json!(row.path.exists());
            value
        })
        .collect();
    Ok(json!({ "kind": kind.name(), "libraries": rows, "problems": to_json(&libraries.problems()) }))
}

pub fn items(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let kind = kind(args);
    let nickname = args.text("library");
    let (offset, limit) = (args.int("offset").max(0) as usize, args.int("limit").max(0) as usize);
    let libraries = engine.libraries();
    let (total, items, errors) = match kind {
        LibraryKind::Symbol => {
            let library = libraries.symbol_library(nickname).map_err(refused)?;
            (library.infos.len(), page(&library.infos, offset, limit), Value::Array(Vec::new()))
        }
        LibraryKind::Footprint => {
            let library = libraries.footprint_library(nickname).map_err(refused)?;
            (library.infos.len(), page(&library.infos, offset, limit), to_json(&library.errors))
        }
    };
    Ok(json!({ "kind": kind.name(), "library": nickname, "total": total, "offset": offset, "items": items, "errors": errors }))
}

fn page<T: serde::Serialize>(all: &[T], offset: usize, limit: usize) -> Value {
    Value::Array(all.iter().skip(offset).take(limit).map(to_json).collect())
}

pub fn item(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let kind = kind(args);
    let (nickname, name) = split_lib_id(args.text("lib_id")).map_err(refused)?;
    let libraries = engine.libraries();
    let detail = match kind {
        LibraryKind::Symbol => to_json(&engine.design().listed_or_open_library(nickname).map_err(refused)?.detail(name).map_err(refused)?),
        LibraryKind::Footprint => to_json(&libraries.footprint_library(nickname).map_err(refused)?.detail(name).map_err(refused)?),
    };
    Ok(json!({ "kind": kind.name(), "item": detail }))
}

pub const SEARCH_ARGS: &[ArgDef] = &[
    ArgDef::new("kind", ArgKind::Text, "The kind of library item.").values(LibraryKind::NAMES).required(),
    ArgDef::new("text", ArgKind::Text, "The words to search for. Every word must match; a word may be a wildcard (`10k*`), a `/regular expression/`, or a relation (`res<10k`).")
        .default("\"\""),
    ArgDef::new("offset", ArgKind::Integer, "The number of ranked hits to skip.").default("0"),
    ArgDef::new("limit", ArgKind::Integer, "The largest number of rows to return.").default("20"),
    ArgDef::new("library", ArgKind::Text, "Search only this exact library nickname, as library.list gives it. Left out, every library that a chooser lists. An unknown nickname gives no hits and says so in problems."),
    ArgDef::new("footprint_filter_for", ArgKind::Text, "A symbol as Nickname:Name. Footprint search then keeps only the footprints that its footprint filters and pin count allow. Left out, no filter; a symbol search refuses it.",),
];

pub fn search(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let kind = kind(args);
    let libraries = engine.libraries();
    let filter = match args.opt_text("footprint_filter_for") {
        Some(lib_id) if kind == LibraryKind::Footprint => Some(FootprintFilter::for_symbol(libraries, lib_id).map_err(refused)?),
        Some(_) => return Err(CommandError::bad_argument("footprint_filter_for", "only a footprint search takes it")),
        None => None,
    };
    let limit = args.int("limit").max(0) as usize;
    let offset = args.int("offset").max(0) as usize;
    let mut result = to_json(&library_search(libraries, kind, args.text("text"), offset, limit, filter.as_ref(), args.opt_text("library")));
    result["offset"] = Value::from(offset);
    Ok(result)
}
