// Port of KiCad 10.0.8 eeschema/tools/symbol_editor_control.cpp (AddSymbol, CutCopyDelete, DuplicateSymbol,
// RenameSymbol, FlattenSymbol) and eeschema/tools/sch_inspection_tool.cpp (CheckSymbol) with
// eeschema/symbol_editor/symbol_editor.cpp (CreateNewSymbol, DeleteSymbolFromLibrary, CopySymbolToClipboard,
// DuplicateSymbol, ensureUniqueName) and SYMBOL_EDIT_FRAME::AddLibraryFile with SYMBOL_LIBRARY_MANAGER::addLibrary.

mod clipboard;
mod draw;

pub use draw::orientation_name;
mod edit;
mod export;
mod fields_table;
mod files;
mod import_graphics;
mod items;
mod libraries;
mod links;
mod pin_table;
mod point_editor;
mod embedded;
mod props;
mod save_as;
mod stacked;
#[cfg(test)]
mod export_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod validation_tests;

use crate::core::FileArg;
use crate::core::ReadScope;
use std::path::Path;

use serde_json::{Value, json};

use crate::kiid::Kiid;
use crate::libeval::units::EdaUnits;
use crate::library::LibraryKind;
use crate::sch::erc::mismatch::flatten;
use crate::sch::field::FieldId;
use crate::sch::lib_symbol::{LibItem, LibSymbol, SymbolLib};
use crate::sch::symbol_editor::checker::check_lib_symbol;
use crate::sch::symbol_editor::{
    NewSymbolProperties, create_symbol, derived_symbol_names, dialog_symbol_name, renew_ids, symbol_name_in_use, unique_name,
};
use crate::sch::parse_symbol_lib;
use crate::sexpr::{FormatMode, Writer};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId};
use super::queries::QueryDef;
use super::{CommandError, Engine};

pub(super) use import_graphics::LIB_IMPORT_GRAPHICS;
pub(super) use clipboard::{LIB_ITEM_COPY, LIB_ITEM_DUPLICATE, LIB_ITEM_PASTE};
pub(super) use draw::{LIB_PIN_ADD, LIB_PIN_REPEAT, LIB_PIN_SET, LIB_SHAPE_ADD, LIB_SHAPE_SET, LIB_TEXT_ADD, LIB_TEXT_BOX_ADD};
pub(super) use export::SCHEMATIC_EXPORT_SYMBOLS;
pub(super) use fields_table::{SYMBOL_LIBRARY_APPLY_FIELDS_TABLE, SYMBOL_LIBRARY_FIELDS_TABLE};
pub(super) use libraries::{LIBRARY_SET_PINNED, SYMBOL_LIBRARY_ADD};
pub(super) use links::{SYMBOL_LIBRARY_LINKS, SYMBOL_SET_LIBRARY_LINKS};
pub(super) use files::{LIB_SYMBOL_EXPORT, LIB_SYMBOL_EXPORT_SVG, LIB_SYMBOL_FILE_SYMBOLS, LIB_SYMBOL_IMPORT, SYMBOL_LIBRARY_SAVE_AS};
pub(super) use embedded::{LIB_SYMBOL_ADD_EMBEDDED_FILE, LIB_SYMBOL_REMOVE_EMBEDDED_FILE};
pub(super) use props::{LIB_FIELD_MOVE, LIB_FIELD_REMOVE, LIB_FIELD_SET, LIB_SYMBOL_SET_PROPERTIES, LIB_SYMBOL_UPDATE_FIELDS};
pub(super) use edit::{LIB_ITEM_DELETE, LIB_ITEM_MIRROR, LIB_ITEM_MOVE, LIB_ITEM_ROTATE, LIB_ITEM_SWAP, LIB_PIN_PUSH, LIB_SYMBOL_MOVE_ANCHOR};
pub(super) use pin_table::{LIB_PIN_IMPORT_TABLE, LIB_PIN_PARSE_TABLE, LIB_SYMBOL_PIN_TABLE, LIB_SYMBOL_PIN_TABLE_TEXT};
pub(super) use point_editor::{LIB_SHAPE_ADD_CORNER, LIB_SHAPE_EDIT_POINTS, LIB_SHAPE_MOVE_POINT, LIB_SHAPE_REMOVE_CORNER};
pub(super) use save_as::LIB_SYMBOL_SAVE_AS;
pub(super) use stacked::{LIB_PIN_CONVERT_STACKED, LIB_PIN_EXPLODE_STACKED};

const LIBRARY: ArgDef = ArgDef::new("library", ArgKind::Text, "The library nickname, as the project's symbol library tables name it.").required();
const SYMBOL: ArgDef = ArgDef::new("symbol", ArgKind::Text, "The symbol name in the library.").required();

pub(super) const SYMBOL_LIBRARY_CREATE: CommandDef = CommandDef {
    name: "symbol_library.create",
    effects: &[],
    title: "New symbol library",
    description: "Creates an empty symbol library file, named by its file name as KiCad names it, and adds it to the \
                  project's symbol library table, as KiCad's New Library does with the project table chosen. The save \
                  writes the file and the table row; undo before the save takes the library back.",
    args: &[
        ArgDef::new("path", ArgKind::Text, "The new .kicad_sym file, absolute or relative to the project directory.").file(FileArg::Path).required(),
        ArgDef::new("table", ArgKind::Text, "The table that gets the row.").default("\"project\"").values(&["project", "global"]),
    ],
    kicad_actions: &["common.Control.newLibrary"],
    run: symbol_library_create,
};

pub(super) const LIB_SYMBOL_FROM_PINS: CommandDef = CommandDef {
    name: "lib_symbol.from_pins",
    effects: &[],
    title: "Create symbol from pins",
    description: "Draws a new symbol and links it to an open footprint. The pin and pad numbers must match. For both at once use kelvin.lib.create.",
    args: &[
        LIBRARY,
        ArgDef::new("name", ArgKind::Text, "Unused symbol name without spaces.").required(),
        ArgDef::new("reference", ArgKind::Text, "Designator prefix.").default("\"U\""),
        ArgDef::new("description", ArgKind::Text, "Part description.").default("\"\""),
        ArgDef::new("footprint", ArgKind::Text, "Open library footprint, Nickname:Name.").required(),
        ArgDef::new("pins", ArgKind::Json, "List of {number, name, type, side?, group?, unit?}.").required(),
    ],
    kicad_actions: &[],
    run: from_pins,
};

fn from_pins(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let library = args.text("library");
    let name = args.text("name");
    if name.is_empty() || dialog_symbol_name(name) != name {
        return Err(CommandError::argument("name", "use a symbol name without spaces or library separators".to_string()));
    }
    let doc = commit.open_library(library)?;
    if symbol_name_in_use(commit.design().lib(doc), name) {
        return Err(CommandError::Refused(format!("Symbol '{name}' already exists in library '{library}'.")));
    }
    let fp = super::footprint_edit::footprint_document(commit.design(), args.text("footprint"))?;
    let pins: Vec<crate::parts::create::PinSpec> = serde_json::from_value(args.json("pins").clone())
        .map_err(|e| CommandError::argument("pins", e.to_string()))?;
    let symbol = crate::parts::create::linked_symbol(
        library, name, args.text("reference"), args.text("description"), &pins, commit.design().footprint(fp),
    ).map_err(|e| CommandError::Refused(e.to_string()))?;
    commit.set_library_symbol(doc, name, Some(symbol));
    Ok(())
}

pub(super) const LIB_SYMBOL_CREATE: CommandDef = CommandDef {
    name: "lib_symbol.create",
    effects: &[],
    title: "New symbol",
    description: "Creates a symbol in a library with the values of KiCad's New Symbol dialog. A symbol derived from a \
                  parent takes the parent's mandatory fields (a power parent gives its value the new name), and \
                  optionally its footprint, datasheet, and user fields; the other options then do not apply. A name \
                  that is in use, ignoring case, is refused.",
    args: &[
        LIBRARY,
        ArgDef::new("name", ArgKind::Text, "The symbol name. A space becomes an underscore.").required(),
        ArgDef::new("parent", ArgKind::Text, "A symbol of the same library to derive from, e.g. \"R\". Omitted: a new root symbol."),
        ArgDef::new("reference", ArgKind::Text, "The default reference designator.").default("\"U\""),
        ArgDef::new("unit_count", ArgKind::Integer, "The number of units per package, 1 to 64.").default("1"),
        ArgDef::new("units_interchangeable", ArgKind::Bool, "All units are interchangeable.").default("false"),
        ArgDef::new("alternate_body_style", ArgKind::Bool, "Creates an alternate De Morgan body style.").default("false"),
        ArgDef::new("power", ArgKind::Bool, "A power symbol; it is excluded from the BOM and the board.").default("false"),
        ArgDef::new("exclude_from_bom", ArgKind::Bool, "Excludes the symbol from the bill of materials.").default("false"),
        ArgDef::new("exclude_from_board", ArgKind::Bool, "Excludes the symbol from the board.").default("false"),
        ArgDef::new("pin_name_inside", ArgKind::Bool, "Draws pin names inside the body.").default("true"),
        ArgDef::new("pin_text_position", ArgKind::Integer, "The pin name offset in nanometres, for names inside.").default("508000"),
        ArgDef::new("show_pin_number", ArgKind::Bool, "Shows pin numbers.").default("true"),
        ArgDef::new("show_pin_name", ArgKind::Bool, "Shows pin names.").default("true"),
        ArgDef::new("keep_footprint", ArgKind::Bool, "A derived symbol keeps its parent's footprint.").default("false"),
        ArgDef::new("keep_datasheet", ArgKind::Bool, "A derived symbol keeps its parent's datasheet.").default("false"),
        ArgDef::new("transfer_user_fields", ArgKind::Bool, "A derived symbol takes its parent's user fields.").default("false"),
        ArgDef::new("keep_user_field_content", ArgKind::Bool, "Transferred user fields keep their text.").default("false"),
        ArgDef::new("overwrite", ArgKind::Bool, "Replaces a symbol of this name, as the Overwrite answer of KiCad's New Symbol does.").default("false"),
    ],
    kicad_actions: &["eeschema.SymbolLibraryControl.newSymbol", "eeschema.SymbolLibraryControl.deriveFromExistingSymbol"],
    run: lib_symbol_create,
};

pub(super) const LIB_SYMBOL_DELETE: CommandDef = CommandDef {
    name: "lib_symbol.delete",
    effects: &[],
    title: "Delete symbol",
    description: "Removes a symbol from its library, with every symbol derived from it, as KiCad's Delete Symbol does \
                  after its warning.",
    args: &[LIBRARY, SYMBOL],
    kicad_actions: &["eeschema.SymbolLibraryControl.deleteSymbol", "eeschema.SymbolLibraryControl.cutSymbol"],
    run: lib_symbol_delete,
};

pub(super) const LIB_SYMBOL_RENAME: CommandDef = CommandDef {
    name: "lib_symbol.rename",
    effects: &[],
    title: "Rename symbol",
    description: "Renames a symbol. A value equal to the old name follows the name. A symbol of the new name, ignoring \
                  case, is replaced, as KiCad's Overwrite answer does. Symbols derived from the renamed one keep it as \
                  their parent.",
    args: &[LIBRARY, SYMBOL, ArgDef::new("new_name", ArgKind::Text, "The new name.").required()],
    kicad_actions: &["eeschema.SymbolLibraryControl.renameFootprint"],
    run: lib_symbol_rename,
};

pub(super) const LIB_SYMBOL_DUPLICATE: CommandDef = CommandDef {
    name: "lib_symbol.duplicate",
    effects: &[],
    title: "Duplicate symbol",
    description: "Copies a symbol in its library under the first free name of the form <name>_<n>; a derived copy \
                  keeps the parent.",
    args: &[LIBRARY, SYMBOL],
    kicad_actions: &["eeschema.SymbolLibraryControl.duplicateSymbol"],
    run: lib_symbol_duplicate,
};

pub(super) const LIB_SYMBOL_ADD: CommandDef = CommandDef {
    name: "lib_symbol.add",
    effects: &[],
    title: "Paste symbols",
    description: "Adds symbols written as KiCad library text, (symbol \"Name\" ...) one or more times, as Paste Symbol \
                  does with the clipboard text that lib_symbol.text gives. A name in use gets the first free <name>_<n>.",
    args: &[LIBRARY, ArgDef::new("text", ArgKind::Text, "One or more (symbol ...) lists.").required()],
    kicad_actions: &["eeschema.SymbolLibraryControl.pasteSymbol"],
    run: lib_symbol_add,
};

pub(super) const LIB_SYMBOL_FLATTEN: CommandDef = CommandDef {
    name: "lib_symbol.flatten",
    effects: &[],
    title: "Flatten symbol",
    description: "Removes the inheritance of a derived symbol: it takes its parents' drawing, fields, keywords, and \
                  footprint filters, as KiCad's Flatten Symbol does.",
    args: &[LIBRARY, SYMBOL],
    kicad_actions: &["eeschema.SymbolLibraryControl.flattenSymbol"],
    run: lib_symbol_flatten,
};

pub(super) const LIB_SYMBOL_TEXT: QueryDef = QueryDef {
    name: "lib_symbol.text",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Copy symbol",
    description: "The KiCad library text of a symbol with its inheritance flattened, as Copy Symbol puts it on the \
                  clipboard; lib_symbol.add pastes it.",
    args: &[LIBRARY, SYMBOL],
    run: lib_symbol_text,
};

pub(super) const LIB_SYMBOL_ITEMS: QueryDef = QueryDef {
    name: "lib_symbol.items",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "List symbol items",
    description: "The fields and the draw items of a library symbol, each draw item with the identifier that the \
                  lib_item and lib_pin commands take, its kind, unit and body style (0 is common to all), and its \
                  position in nanometres. Pins add number, name, type, shape, orientation, length, and visibility.",
    args: &[LIBRARY, SYMBOL],
    run: lib_symbol_items,
};

pub(super) const LIB_SYMBOL_CHECK: QueryDef = QueryDef {
    name: "lib_symbol.check",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Symbol checker",
    description: "The messages of KiCad's symbol checker for a library symbol with its inheritance flattened, in \
                  KiCad's order and HTML markup: an empty or numbered reference prefix, duplicate pin numbers, \
                  power symbol rules, hidden power input pins, pins off the pin grid, and zero-size shapes. An \
                  empty list is KiCad's message \"No symbol issues found.\".",
    args: &[
        LIBRARY,
        SYMBOL,
        ArgDef::new("grid", ArgKind::Integer, "The canvas grid in nanometres; pins must lie on it, or on 25 mils when it is finer.")
            .default("1270000"),
        ArgDef::new("units", ArgKind::Text, "The units of the coordinates in the messages.").default("\"mils\"").values(&["mils", "mm", "in"]),
    ],
    run: lib_symbol_check,
};

pub(super) struct Edit {
    pub doc: DocId,
    pub name: String,
    pub symbol: LibSymbol,
}

impl Edit {
    pub(super) fn open(commit: &mut Commit, args: &Args) -> Result<Edit, CommandError> {
        let doc = commit.open_library(args.text("library"))?;
        let name = args.text("symbol").to_string();
        let symbol = symbol_in(commit.design().lib(doc), &name)?.clone();
        Ok(Edit { doc, name, symbol })
    }

    pub(super) fn open_drawing(commit: &mut Commit, args: &Args) -> Result<Edit, CommandError> {
        let edit = Edit::open(commit, args)?;
        if edit.symbol.is_derived {
            return Err(CommandError::Refused(format!(
                "symbol {} derives from {}; its drawing is the parent's, so edit {} or flatten {} first",
                edit.name, edit.symbol.parent_name, edit.symbol.parent_name, edit.name
            )));
        }
        Ok(edit)
    }

    pub(super) fn store(self, commit: &mut Commit) {
        commit.set_library_symbol(self.doc, &self.name, Some(self.symbol));
    }
}

pub(super) fn symbol_in<'a>(lib: &'a SymbolLib, name: &str) -> Result<&'a LibSymbol, CommandError> {
    lib.symbol(name).ok_or_else(|| CommandError::Refused(format!("the library has no symbol {name:?}")))
}

fn symbol_library_create(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let design = commit.design();
    let given = Path::new(args.text("path"));
    let file = if given.is_absolute() { given.to_path_buf() } else { design.dir.join(given) };
    if file.extension().and_then(|extension| extension.to_str()) != Some("kicad_sym") {
        return Err(CommandError::argument("path", "a symbol library file ends in .kicad_sym".to_string()));
    }
    let nickname = file.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default().to_string();
    if nickname.is_empty() {
        return Err(CommandError::argument("path", "the file has no name".to_string()));
    }
    if design.library(&nickname).is_some() || design.library_manager.row(LibraryKind::Symbol, &nickname).is_ok() {
        return Err(CommandError::Refused(format!("Library '{nickname}' already exists.")));
    }
    let table = if args.text("table") == "global" {
        design
            .library_manager
            .global_table_file(LibraryKind::Symbol)
            .ok_or_else(|| CommandError::argument("table", "the global table needs the user's settings directory".to_string()))?
    } else {
        let Some(project) = commit.project() else {
            return Err(CommandError::Refused("a new library goes into the project's library table; open a project".to_string()));
        };
        project.path.with_file_name("sym-lib-table")
    };
    let lib = SymbolLib { version: crate::backplane::symbol_lib_file_version(), generator_version: crate::backplane::generator_version().to_string(), symbols: Vec::new(), kicad11: None };
    commit.new_library(&nickname, file, lib, Some(table));
    Ok(())
}

pub(in crate::core) fn normalize_path(file: &Path, project_dir: &Path) -> String {
    match file.parent().and_then(|dir| dir.strip_prefix(project_dir).ok()) {
        Some(relative) => {
            let mut path = "${KIPRJMOD}/".to_string();
            for part in relative.components() {
                path.push_str(&part.as_os_str().to_string_lossy());
                path.push('/');
            }
            path.push_str(&file.file_name().unwrap_or_default().to_string_lossy());
            path
        }
        None => file.to_string_lossy().into_owned(),
    }
}

pub(super) fn write_table_row(design: &mut Design, index: usize) -> std::io::Result<()> {
    use crate::project::library_table::{LibraryTable, LibraryTableRow, LibraryTableType};
    let doc = &design.libraries[index];
    let Some(table_path) = doc.table_row.clone() else { return Ok(()) };
    let mut table = if table_path.is_file() {
        LibraryTable::read(&table_path, LibraryTableType::Symbol).map_err(|error| std::io::Error::other(error.to_string()))?
    } else {
        LibraryTable { table_type: LibraryTableType::Symbol, version: None, rows: Vec::new() }
    };
    let project_dir = table_path.parent().unwrap_or(Path::new("")).to_path_buf();
    table.rows.push(LibraryTableRow {
        nickname: doc.nickname.clone(),
        library_type: "KiCad".to_string(),
        uri: normalize_path(&doc.file, &project_dir),
        options: String::new(),
        description: String::new(),
        disabled: false,
        hidden: false,
    });
    crate::atomic_file::write_text(&table_path, &table.write())?;
    design.libraries[index].table_row = None;
    design.library_manager.reload_tables();
    Ok(())
}

fn lib_symbol_create(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = commit.open_library(args.text("library"))?;
    let lib = commit.design().lib(doc);
    let mut props = NewSymbolProperties::new(&dialog_symbol_name(args.text("name")));
    if props.name.is_empty() {
        return Err(CommandError::argument("name", "Symbol must have a name.".to_string()));
    }
    if !args.bool("overwrite") && symbol_name_in_use(lib, &props.name) {
        return Err(CommandError::Refused(format!("Symbol '{}' already exists in library '{}'.", args.text("name"), args.text("library"))));
    }
    let parent = match args.opt_text("parent").filter(|parent| !parent.is_empty()) {
        Some(parent) => Some(symbol_in(lib, &crate::font::strings::escape_string(parent, crate::font::strings::EscapeContext::LibId))?.clone()),
        None => None,
    };
    props.parent_symbol_name = parent.as_ref().map(|parent| parent.name.clone()).unwrap_or_default();
    props.reference = args.text("reference").to_string();
    props.unit_count = match args.int("unit_count") {
        count @ 1..=64 => count as i32,
        count => return Err(CommandError::argument("unit_count", format!("{count} is outside 1 to 64"))),
    };
    props.units_interchangeable = args.bool("units_interchangeable");
    props.alternate_body_style = args.bool("alternate_body_style");
    props.power_symbol = args.bool("power");
    props.include_in_bom = !(args.bool("exclude_from_bom") || props.power_symbol);
    props.include_on_board = !(args.bool("exclude_from_board") || props.power_symbol);
    props.pin_name_inside = args.bool("pin_name_inside");
    props.pin_text_position = super::sch_create::to_iu("pin_text_position", args.int("pin_text_position"))?;
    props.show_pin_number = args.bool("show_pin_number");
    props.show_pin_name = args.bool("show_pin_name");
    props.keep_footprint = args.bool("keep_footprint");
    props.keep_datasheet = args.bool("keep_datasheet");
    props.transfer_user_fields = args.bool("transfer_user_fields");
    props.keep_content_user_fields = args.bool("keep_user_field_content");
    let mut symbol = create_symbol(&props, parent.as_ref());
    symbol.lib_id.lib_nickname = args.text("library").to_string();
    let replaced: Vec<String> = commit.design().lib(doc).symbols.iter().filter(|other| other.name != props.name && unescaped_eq(&other.name, &props.name)).map(|other| other.name.clone()).collect();
    for name in replaced {
        commit.set_library_symbol(doc, &name, None);
    }
    commit.set_library_symbol(doc, &props.name.clone(), Some(symbol));
    Ok(())
}

fn lib_symbol_delete(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = commit.open_library(args.text("library"))?;
    let lib = commit.design().lib(doc);
    let name = symbol_in(lib, args.text("symbol"))?.name.clone();
    let derived = derived_symbol_names(lib, &name);
    commit.set_library_symbol(doc, &name, None);
    for child in derived {
        commit.set_library_symbol(doc, &child, None);
    }
    Ok(())
}

fn lib_symbol_rename(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = commit.open_library(args.text("library"))?;
    let old_name = symbol_in(commit.design().lib(doc), args.text("symbol"))?.name.clone();
    let new_name = crate::font::strings::escape_string(args.text("new_name"), crate::font::strings::EscapeContext::LibId);
    if new_name.is_empty() {
        return Err(CommandError::argument("new_name", "Symbol must have a name.".to_string()));
    }
    if new_name == old_name {
        return Ok(());
    }
    let lib = commit.design().lib(doc);
    let overwritten: Vec<String> = lib
        .symbols
        .iter()
        .filter(|symbol| symbol.name != old_name && unescaped_eq(&symbol.name, &new_name))
        .map(|symbol| symbol.name.clone())
        .collect();
    let children: Vec<String> = lib.symbols.iter().filter(|symbol| symbol.is_derived && symbol.parent_name == old_name).map(|s| s.name.clone()).collect();
    for name in overwritten {
        commit.set_library_symbol(doc, &name, None);
    }
    let lib = commit.design().lib(doc);
    let mut symbol = symbol_in(lib, &old_name)?.clone();
    symbol.name = new_name.clone();
    symbol.lib_id.item_name = new_name.clone();
    if let Some(value) = symbol.field_mut(FieldId::Value).filter(|value| value.text.text == old_name) {
        value.set_text(&new_name);
    }
    commit.set_library_symbol(doc, &old_name, None);
    commit.set_library_symbol(doc, &new_name, Some(symbol));
    for child in children {
        let mut derived = symbol_in(commit.design().lib(doc), &child)?.clone();
        derived.parent_name = new_name.clone();
        commit.set_library_symbol(doc, &child, Some(derived));
    }
    Ok(())
}

fn unescaped_eq(a: &str, b: &str) -> bool {
    use crate::sch::common::unescape_string;
    unescape_string(a).to_lowercase() == unescape_string(b).to_lowercase()
}

fn lib_symbol_duplicate(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = commit.open_library(args.text("library"))?;
    let lib = commit.design().lib(doc);
    let mut copy = symbol_in(lib, args.text("symbol"))?.clone();
    copy.name = unique_name(lib, &copy.name);
    copy.lib_id.item_name = copy.name.clone();
    renew_ids(&mut copy);
    commit.set_library_symbol(doc, &copy.name.clone(), Some(copy));
    Ok(())
}

fn lib_symbol_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = commit.open_library(args.text("library"))?;
    let symbol_lib_file_version = crate::backplane::symbol_lib_file_version();
    let text = format!("(kicad_symbol_lib (version {symbol_lib_file_version}) {})", args.text("text"));
    let parsed = parse_symbol_lib(&text).map_err(|error| CommandError::Text(error.to_string()))?;
    if parsed.symbols.is_empty() {
        return Err(CommandError::argument("text", "the text holds no (symbol ...) list".to_string()));
    }
    for mut symbol in parsed.symbols {
        let lib = commit.design().lib(doc);
        symbol.name = unique_name(lib, &symbol.name);
        symbol.lib_id = crate::sch::common::LibId { lib_nickname: args.text("library").to_string(), item_name: symbol.name.clone() };
        renew_ids(&mut symbol);
        commit.set_library_symbol(doc, &symbol.name.clone(), Some(symbol));
    }
    Ok(())
}

fn lib_symbol_flatten(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let edit = Edit::open(commit, args)?;
    let mut flat = flatten(commit.design().lib(edit.doc), &edit.symbol);
    renew_ids(&mut flat);
    Edit { symbol: flat, ..edit }.store(commit);
    Ok(())
}

fn lib_symbol_text(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let lib = engine.design().library_view(args.text("library"))?;
    let symbol = flatten(&lib, symbol_in(&lib, args.text("symbol"))?);
    let mut w = Writer::new();
    crate::sch::save_symbol(&mut w, &symbol, None, None);
    Ok(json!({ "text": w.finish(FormatMode::CompactTextProperties) }))
}

fn lib_symbol_check(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let lib = engine.design().library_view(args.text("library"))?;
    let symbol = flatten(&lib, symbol_in(&lib, args.text("symbol"))?);
    let grid = super::sch_create::to_iu("grid", args.int("grid"))?;
    let units = match args.text("units") {
        "mm" => EdaUnits::Mm,
        "in" => EdaUnits::Inch,
        _ => EdaUnits::Mils,
    };
    Ok(json!({ "messages": check_lib_symbol(&symbol, grid, units) }))
}

fn nm(value: i32) -> i64 {
    i64::from(value) * 100
}

fn lib_symbol_items(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let lib = engine.design().library_view(args.text("library"))?;
    let symbol = symbol_in(&lib, args.text("symbol"))?;
    let fields: Vec<Value> = symbol
        .fields
        .iter()
        .map(|field| {
            json!({
                "name": field.display_name(),
                "text": field.text.text,
                "visible": field.text.visible,
                "at": [nm(field.text.pos.x), nm(field.text.pos.y)],
            })
        })
        .collect();
    let items: Vec<Value> = symbol.items.iter().map(item_json).collect();
    Ok(json!({
        "name": symbol.name,
        "derived_from": symbol.is_derived.then(|| symbol.parent_name.clone()),
        "unit_count": symbol.unit_count,
        "body_style_count": symbol.body_style_count(),
        "fields": fields,
        "items": items,
    }))
}

fn item_json(item: &LibItem) -> Value {
    let at = items::position(item);
    let mut value = json!({
        "id": item.uuid().to_string(),
        "kind": item.kind(),
        "unit": item.unit(),
        "body_style": item.body_style(),
        "at": [nm(at.x), nm(at.y)],
    });
    if let LibItem::Pin(pin) = item {
        value["number"] = json!(pin.number);
        value["name"] = json!(pin.name);
        value["type"] = json!(draw::pin_type_name(pin.kind));
        value["shape"] = json!(draw::pin_shape_name(pin.shape));
        value["orientation"] = json!(draw::orientation_name(pin.orientation));
        value["length"] = json!(nm(pin.length));
        value["visible"] = json!(pin.visible);
    }
    value
}

pub(super) fn item_index(symbol: &LibSymbol, id: Kiid, arg: &str) -> Result<usize, CommandError> {
    symbol
        .items
        .iter()
        .position(|item| item.uuid() == id)
        .ok_or_else(|| CommandError::argument(arg, format!("symbol {} has no draw item {id}; lib_symbol.items lists them", symbol.name)))
}
