// Port of KiCad 10.0.8 eeschema/symbol_editor/symbol_editor.cpp (SYMBOL_EDIT_FRAME::saveLibrary with a new file,
// ExportSymbol), eeschema/symbol_editor/symbol_editor_import_export.cpp (ImportSymbol) with
// eeschema/symbol_import_manager.cpp (SetSymbolSelected, GetSymbolsToImport), SYMBOL_EDIT_FRAME::backupFile and
// SYMBOL_EDIT_FRAME::addLibTableEntry (eeschema/symbol_editor/symbol_edit_frame.cpp), and
// SYMBOL_LIBRARY_MANAGER::SaveLibrary (eeschema/symbol_library_manager.cpp).

use crate::core::FileArg;
use crate::core::{Effect, ReadScope};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::design_block::FileOp;
use crate::font::strings::{EscapeContext, escape_string};
use crate::library::tables::LibraryScopeName;
use crate::library::LibraryKind;
use crate::project::library_table::{LibraryTable, LibraryTableRow, LibraryTableType};
use crate::sch::common::LibId;
use crate::sch::legacy_lib::LegacyLibCache;
use crate::sch::lib_symbol::{LibSymbol, SymbolLib};
use crate::sch::symbol_editor::renew_ids;
use crate::sch::{parse_symbol_lib, write_symbol_lib};

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::design::{Design, DocId};
use super::super::queries::QueryDef;
use super::super::{CommandError, Engine};
use super::{LIBRARY, SYMBOL, normalize_path, symbol_in};

pub(in crate::core) const SYMBOL_LIBRARY_SAVE_AS: CommandDef = CommandDef {
    name: "symbol_library.save_as",
    effects: &[Effect::StagesFiles],
    title: "Save library as",
    description: "Writes a symbol library, with its changes that are not saved yet, to another .kicad_sym file at once, \
                  as KiCad's Save Library As does. An existing file is copied to <name>.bak first and keeps its other \
                  symbols. With table \"project\" or \"global\", the file gets a row in the project's or the user's \
                  symbol library table, named by the file name (with a number added when the name is taken); with \
                  \"replace\", the row of the library points at the new file. The library itself stays modified and \
                  keeps its file. Undo leaves the written files.",
    args: &[
        LIBRARY,
        ArgDef::new("path", ArgKind::Text, "The .kicad_sym file, absolute or relative to the project directory.").file(FileArg::Path).required(),
        ArgDef::new("table", ArgKind::Text, "Whether a library table gets the new file.").default("\"none\"").values(&["none", "project", "global", "replace"]),
    ],
    kicad_actions: &["eeschema.SymbolLibraryControl.saveLibraryAs"],
    run: symbol_library_save_as,
};

pub(in crate::core) const LIB_SYMBOL_EXPORT: CommandDef = CommandDef {
    name: "lib_symbol.export",
    effects: &[Effect::StagesFiles, Effect::ExportsSymbolFile],
    title: "Export symbol",
    description: "Writes a symbol, with its inheritance flattened, into a .kicad_sym file, as KiCad's Export Symbol \
                  does: a new file holds only that symbol; an existing file keeps its other symbols and a symbol of the \
                  same name is replaced. A file that a library of the project's tables reads gets the symbol in that \
                  library instead, unsaved like any edit. The file is written at once and undo leaves it.",
    args: &[
        LIBRARY,
        SYMBOL,
        ArgDef::new("path", ArgKind::Text, "The .kicad_sym file, absolute or relative to the project directory.").file(FileArg::Path).required(),
    ],
    kicad_actions: &["eeschema.SymbolLibraryControl.exportSymbol"],
    run: lib_symbol_export,
};

pub(in crate::core) const LIB_SYMBOL_EXPORT_SVG: CommandDef = CommandDef {
    name: "lib_symbol.export_svg",
    effects: &[Effect::ExportsPictures],
    title: "Export symbol as SVG",
    description: "Plots a symbol, with its changes that are not saved yet and its inheritance flattened, to SVG files in                   a folder, one for each unit and body style, as KiCad's Export Symbol as SVG does (the plot of                   kicad-cli sym export svg). The files are written at once and undo leaves them.",
    args: &[
        LIBRARY,
        SYMBOL,
        ArgDef::new("directory", ArgKind::Text, "Folder for the SVG files, absolute or relative to the project directory; created when absent. Required when file is omitted; ignored when file is given.").file(FileArg::Path),
        ArgDef::new("file", ArgKind::Text, "One SVG file, absolute or relative to the project directory, for the unit and body style below. Omitted: one file for each unit and body style in directory.").file(FileArg::Path),
        ArgDef::new("unit", ArgKind::Integer, "The unit that `file` holds, from 1.").default("1"),
        ArgDef::new("body_style", ArgKind::Integer, "The body style that `file` holds, from 1.").default("1"),
        ArgDef::new("black_and_white", ArgKind::Bool, "Plots in black and white.").default("false"),
        ArgDef::new("include_hidden_pins", ArgKind::Bool, "Plots the hidden pins.").default("false"),
        ArgDef::new("include_hidden_fields", ArgKind::Bool, "Include hidden fields in the plot.").default("false"),
    ],
    kicad_actions: &["eeschema.SymbolLibraryControl.exportSymbolAsSVG"],
    run: lib_symbol_export_svg,
};

pub(in crate::core) const LIB_SYMBOL_IMPORT: CommandDef = CommandDef {
    name: "lib_symbol.import",
    effects: &[],
    title: "Import symbols",
    description: "Copies symbols of a .kicad_sym or legacy .lib file into a library, as KiCad's Import Symbol does: \
                  the parents of each chosen derived symbol come along, and every symbol is imported in name order. A \
                  symbol whose name the library holds already is overwritten, or skipped with conflicts \"skip\".",
    args: &[
        LIBRARY,
        ArgDef::new("path", ArgKind::Text, "The file to import from, absolute or relative to the project directory.").file(FileArg::Path).required(),
        ArgDef::new("symbols", ArgKind::Texts, "The symbols to import; without it, every symbol of the file."),
        ArgDef::new("conflicts", ArgKind::Text, "What a symbol whose name is in use does.")
            .default("\"overwrite\"")
            .values(&["overwrite", "skip"]),
    ],
    kicad_actions: &["eeschema.SymbolLibraryControl.importSymbol"],
    run: lib_symbol_import,
};

pub(in crate::core) const LIB_SYMBOL_FILE_SYMBOLS: QueryDef = QueryDef {
    name: "lib_symbol.file_symbols",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "List the symbols of a library file",
    description: "The symbols that a .kicad_sym or legacy .lib file holds, in name order, each with whether it derives                   from a parent and whether the library holds a symbol of that name already: the list that KiCad's                   Import Symbols dialog shows.",
    args: &[LIBRARY, ArgDef::new("path", ArgKind::Text, "The file to read, absolute or relative to the project directory.").file(FileArg::Path).required()],
    run: lib_symbol_file_symbols,
};

fn lib_symbol_file_symbols(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let source = import_source(&given_path(engine.design(), args))?;
    let library = engine.design().library_view(args.text("library"))?;
    let mut rows: Vec<&LibSymbol> = source.symbols.iter().collect();
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    let symbols: Vec<Value> = rows
        .into_iter()
        .map(|symbol| json!({ "name": symbol.name, "derived": symbol.is_derived, "exists": library.symbol(&escape_string(&symbol.name, EscapeContext::LibId)).is_some() }))
        .collect();
    Ok(json!({ "symbols": symbols }))
}

pub(super) fn given_path(design: &Design, args: &Args) -> PathBuf {
    design.dir.join(args.text("path"))
}

pub(super) fn kicad_sym(path: &Path) -> Result<(), CommandError> {
    if path.extension().and_then(|extension| extension.to_str()) != Some("kicad_sym") {
        return Err(CommandError::bad_argument("path", "a symbol library file ends in .kicad_sym"));
    }
    Ok(())
}

pub(super) fn new_nickname(design: &Design, file: &Path) -> Result<String, CommandError> {
    kicad_sym(file)?;
    let nickname = file.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default().to_string();
    if nickname.is_empty() {
        return Err(CommandError::bad_argument("path", "the file has no name"));
    }
    if design.library(&nickname).is_some() || design.library_manager.row(LibraryKind::Symbol, &nickname).is_ok() {
        return Err(CommandError::Refused(format!("Library '{nickname}' already exists.")));
    }
    Ok(nickname)
}

pub(super) fn fits_library(lib: &SymbolLib, symbol: &LibSymbol) -> Result<(), CommandError> {
    crate::kicad11::refuse_in_kicad10_library(lib, symbol).map_or(Ok(()), |why| Err(CommandError::Refused(why.to_owned())))
}

pub(super) fn add_copy(commit: &mut Commit, doc: DocId, library: &str, mut symbol: LibSymbol) -> Result<(), CommandError> {
    fits_library(commit.design().lib(doc), &symbol)?;
    symbol.lib_id = LibId { lib_nickname: library.to_string(), item_name: symbol.name.clone() };
    renew_ids(&mut symbol);
    commit.set_library_symbol(doc, &symbol.name.clone(), Some(symbol));
    Ok(())
}

pub(super) fn global_table(design: &Design) -> Result<PathBuf, CommandError> {
    let table = design.library_manager.global_table_file(LibraryKind::Symbol);
    table.ok_or_else(|| CommandError::bad_argument("table", "the global table needs the user's settings directory"))
}

pub(super) fn read_file(path: &Path) -> Result<String, CommandError> {
    std::fs::read_to_string(path).map_err(|error| CommandError::Refused(format!("{}: {error}", path.display())))
}

pub(super) fn empty_library() -> SymbolLib {
    SymbolLib { version: crate::backplane::symbol_lib_file_version(), generator_version: crate::backplane::generator_version().to_string(), symbols: Vec::new(), kicad11: None }
}

fn merged_file(path: &Path, symbols: Vec<LibSymbol>) -> Result<String, CommandError> {
    let mut lib = if path.is_file() {
        parse_symbol_lib(&read_file(path)?).map_err(|error| CommandError::Refused(format!("{}: {error}", path.display())))?
    } else {
        empty_library()
    };
    for symbol in symbols {
        fits_library(&lib, &symbol)?;
        match lib.symbols.iter_mut().find(|existing| existing.name == symbol.name) {
            Some(existing) => *existing = symbol,
            None => lib.symbols.push(symbol),
        }
    }
    Ok(write_symbol_lib(&lib))
}

fn backup(path: &Path) -> Result<Option<FileOp>, CommandError> {
    if !path.is_file() {
        return Ok(None);
    }
    Ok(Some(FileOp::Write { path: path.with_extension("bak"), text: read_file(path)? }))
}

pub(super) fn added_table_entry(commit: &Commit, file: &Path, global: bool) -> Result<FileOp, CommandError> {
    let design = commit.design();
    let (table_path, table_dir) = if global {
        (global_table(design)?, None)
    } else {
        let Some(project) = commit.project() else {
            return Err(CommandError::bad_argument("table", "the project table needs an open project"));
        };
        let path = project.path.with_file_name("sym-lib-table");
        let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
        (path, Some(dir))
    };
    let stem = file.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default().to_string();
    let taken = |name: &str| design.library_manager.row(LibraryKind::Symbol, name).is_ok() || design.library(name).is_some();
    let mut nickname = stem.clone();
    let mut suffix = 1;
    while taken(&nickname) {
        nickname = format!("{stem}{suffix}");
        suffix += 1;
    }
    let mut table = read_table(&table_path)?;
    let uri = match &table_dir {
        Some(dir) => normalize_path(file, dir),
        None => file.to_string_lossy().into_owned(),
    };
    table.rows.push(table_row(nickname, uri));
    Ok(FileOp::WriteText { path: table_path, text: table.write() })
}

pub(super) fn table_row(nickname: String, uri: String) -> LibraryTableRow {
    LibraryTableRow { nickname, library_type: "KiCad".to_string(), uri, options: String::new(), description: String::new(), disabled: false, hidden: false }
}

pub(super) fn read_table(path: &Path) -> Result<LibraryTable, CommandError> {
    if path.is_file() {
        LibraryTable::read(path, LibraryTableType::Symbol).map_err(crate::core::refused)
    } else {
        Ok(LibraryTable { table_type: LibraryTableType::Symbol, version: None, rows: Vec::new() })
    }
}

fn replaced_table_entry(commit: &Commit, nickname: &str, file: &Path) -> Result<FileOp, CommandError> {
    let row = commit
        .design()
        .library_manager
        .row(LibraryKind::Symbol, nickname)
        .map_err(crate::core::refused)?;
    let mut table = read_table(&row.table)?;
    let project_dir = commit.project().and_then(|project| project.path.parent().map(Path::to_path_buf));
    let uri = match (row.scope, &project_dir) {
        (LibraryScopeName::Project, Some(dir)) => normalize_path(file, dir),
        _ => file.to_string_lossy().into_owned(),
    };
    let entry = table
        .rows
        .iter_mut()
        .find(|entry| entry.nickname == nickname)
        .ok_or_else(|| CommandError::Refused(format!("the table {} has no row {nickname}", row.table.display())))?;
    entry.uri = uri;
    entry.library_type = "KiCad".to_string();
    Ok(FileOp::WriteText { path: row.table.clone(), text: table.write() })
}

fn symbol_library_save_as(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = commit.open_library(args.text("library"))?;
    let file = given_path(commit.design(), args);
    kicad_sym(&file)?;
    let symbols = commit.design().lib(doc).symbols.clone();
    let mut ops: Vec<FileOp> = backup(&file)?.into_iter().collect();
    ops.push(FileOp::WriteText { path: file.clone(), text: merged_file(&file, symbols)? });
    match args.text("table") {
        "project" => ops.push(added_table_entry(commit, &file, false)?),
        "global" => ops.push(added_table_entry(commit, &file, true)?),
        "replace" => ops.push(replaced_table_entry(commit, args.text("library"), &file)?),
        _ => {}
    }
    commit.stage_files(ops);
    Ok(())
}

fn lib_symbol_export(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let file = given_path(commit.design(), args);
    let design = commit.design();
    let source = design.library_view(args.text("library"))?;
    let flattened = source.flatten(symbol_in(&source, args.text("symbol"))?);
    let table_library = design
        .library_manager
        .rows(LibraryKind::Symbol)
        .iter()
        .filter(|row| row.path == file)
        .map(|row| row.nickname.clone())
        .last();
    if let Some(nickname) = table_library {
        let doc = commit.open_library(&nickname)?;
        return add_copy(commit, doc, &nickname, flattened);
    }
    kicad_sym(&file)?;
    let text = merged_file(&file, vec![flattened])?;
    commit.stage_files(vec![FileOp::WriteText { path: file, text }]);
    Ok(())
}

fn lib_symbol_export_svg(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let resolved = |name: &str| commit.design().dir.join(args.text(name));
    let single = args.opt_text("file").filter(|file| !file.is_empty()).map(|_| resolved("file"));
    let directory = match (&single, args.opt_text("directory").filter(|directory| !directory.is_empty())) {
        (None, Some(_)) => resolved("directory"),
        (None, None) => return Err(CommandError::bad_argument("directory", "give a folder, or a file for one unit")),
        (Some(_), _) => PathBuf::new(),
    };
    let design = commit.design();
    let source = design.library_view(args.text("library"))?;
    let flattened = source.flatten(symbol_in(&source, args.text("symbol"))?);
    let name = flattened.name.clone();
    let placed = if single.is_some() {
        let (unit_count, body_style_count) = (flattened.unit_count, flattened.body_style_count());
        let (unit, body_style) = super::draw::placement(args, unit_count, body_style_count)?;
        if unit == 0 {
            return Err(CommandError::argument("unit", format!("0 is outside 1 to {unit_count}")));
        }
        if body_style == 0 {
            return Err(CommandError::argument("body_style", format!("0 is outside 1 to {body_style_count}")));
        }
        Some((unit, body_style))
    } else {
        None
    };
    let staged = std::env::temp_dir().join(format!("kelvin-symbol-svg-{}.kicad_sym", std::process::id()));
    let mut drawn = empty_library();
    drawn.symbols.push(flattened);
    std::fs::write(&staged, write_symbol_lib(&drawn)).map_err(|error| CommandError::Refused(format!("{}: {error}", staged.display())))?;
    let mut job = crate::jobs::SymExportSvg::default();
    job.library_path = staged.to_string_lossy().into_owned();
    job.symbol = name;
    job.output_directory = directory.to_string_lossy().into_owned();
    job.black_and_white = args.bool("black_and_white");
    job.include_hidden_pins = args.bool("include_hidden_pins");
    job.include_hidden_fields = args.bool("include_hidden_fields");
    let result = match &single {
        Some(file) => {
            let (unit, body_style) = placed.expect("a single file has a placement");
            crate::sch::plot::sym_export::run_symbol_unit_svg(&job, unit, body_style, file)
        }
        None => crate::sch::plot::sym_export::run_sym_export_svg(&job).map(drop),
    };
    let _ = std::fs::remove_file(&staged);
    result.map_err(crate::core::refused)
}

fn import_source(path: &Path) -> Result<SymbolLib, CommandError> {
    let unreadable = || CommandError::Refused(format!("Unable to find a reader for '{}'.", path.display()));
    let cannot_read = |reason: String| CommandError::Refused(format!("Cannot read symbol library '{}'.\n{reason}", path.display()));
    let not_read = |error: std::io::Error| {
        cannot_read(match error.kind() {
            std::io::ErrorKind::NotFound => "The file does not exist.".to_string(),
            std::io::ErrorKind::PermissionDenied => "You do not have permission to read the file.".to_string(),
            kind => kind.to_string(),
        })
    };
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("kicad_sym") => {
            let text = std::fs::read_to_string(path).map_err(not_read)?;
            parse_symbol_lib(&text).map_err(|error| cannot_read(error.to_string()))
        }
        Some("lib") => {
            std::fs::File::open(path).map_err(not_read)?;
            LegacyLibCache::load(path).map(|cache| cache.symbol_lib()).map_err(|error| cannot_read(error.to_string()))
        }
        _ => Err(unreadable()),
    }
}

fn lib_symbol_import(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = commit.open_library(args.text("library"))?;
    let source = import_source(&given_path(commit.design(), args))?;
    let in_file: BTreeMap<&str, &LibSymbol> = source.symbols.iter().map(|symbol| (symbol.name.as_str(), symbol)).collect();
    let chosen: Vec<String> = match args.opt_texts("symbols") {
        Some(names) => names.to_vec(),
        None => in_file.keys().map(|name| name.to_string()).collect(),
    };
    let mut to_import: BTreeSet<String> = BTreeSet::new();
    for name in chosen {
        if !in_file.contains_key(name.as_str()) {
            return Err(CommandError::argument("symbols", format!("the file has no symbol {name:?}")));
        }
        let mut current = name.clone();
        to_import.insert(name);
        while let Some(parent) = in_file.get(current.as_str()).filter(|symbol| symbol.is_derived).map(|symbol| symbol.parent_name.clone()) {
            if !in_file.contains_key(parent.as_str()) || !to_import.insert(parent.clone()) {
                break;
            }
            current = parent;
        }
    }
    let skip_conflicts = args.text("conflicts") == "skip";
    for name in to_import {
        if skip_conflicts && commit.design().lib(doc).symbol(&name).is_some() {
            continue;
        }
        let mut symbol = in_file[name.as_str()].clone();
        symbol.name = escape_string(&symbol.name, EscapeContext::LibId);
        add_copy(commit, doc, args.text("library"), symbol)?;
    }
    Ok(())
}

