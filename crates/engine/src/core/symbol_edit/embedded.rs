// Port of KiCad 10.0.8 common/tool/embed_tool.cpp (EMBED_TOOL::AddFile, RemoveFile, ExtractFile) and common/embedded_files.cpp for the embedded files of a library symbol.

use crate::core::FileArg;
use std::path::Path;

use crate::pcb::embedded::add_file;

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::pcb_embedded::{extract_file, read_file};
use super::super::{CommandError, Engine};
use super::{Edit, LIBRARY, SYMBOL, symbol_in};

pub(in crate::core) const LIB_SYMBOL_ADD_EMBEDDED_FILE: CommandDef = CommandDef {
    name: "lib_symbol.add_embedded_file",
    effects: &[],
    title: "Embed a file in the symbol",
    description: "Reads a file, compresses it and adds it to the embedded files of a library symbol under its file name. The type comes \
                  from the extension as for board.add_embedded_file. A file with the same name stays as it is.",
    args: &[LIBRARY, SYMBOL, ArgDef::new("file", ArgKind::Text, "The file, absolute or relative to the project directory.").file(FileArg::Path).required()],
    kicad_actions: &[],
    run: add_embedded_file,
};

pub(in crate::core) const LIB_SYMBOL_REMOVE_EMBEDDED_FILE: CommandDef = CommandDef {
    name: "lib_symbol.remove_embedded_file",
    effects: &[],
    title: "Remove an embedded file from the symbol",
    description: "Removes the embedded file of that name from a library symbol. A name that no file has changes nothing.",
    args: &[LIBRARY, SYMBOL, ArgDef::new("name", ArgKind::Text, "The name of the embedded file.").required()],
    kicad_actions: &[],
    run: remove_embedded_file,
};

fn add_embedded_file(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open(commit, args)?;
    let file = read_file(commit.design(), args.text("file"))?;
    add_file(&mut edit.symbol.embedded_files, file);
    commit.set_library_symbol(edit.doc, &edit.name, Some(edit.symbol));
    Ok(())
}

fn remove_embedded_file(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open(commit, args)?;
    edit.symbol.embedded_files.remove(args.text("name"));
    commit.set_library_symbol(edit.doc, &edit.name, Some(edit.symbol));
    Ok(())
}

impl Engine {
    pub fn extract_symbol_embedded_file(&self, library: &str, symbol: &str, name: &str, path: &Path) -> Result<(), String> {
        let doc = self.design.library(library).ok_or_else(|| format!("The library '{library}' is not open."))?;
        let held = symbol_in(self.design.lib(doc), symbol).map_err(|error| error.to_string())?;
        extract_file(&held.embedded_files, "symbol", name, path)
    }
}
