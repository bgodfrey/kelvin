// Port of KiCad 10.0.8 pcbnew/footprint_libraries_utils.cpp (PCB_BASE_EDIT_FRAME::AddLibrary, createNewLibrary) and
// pcbnew/tools/pcb_control.cpp (PCB_CONTROL::DdAddLibrary): a footprint library is a .pretty folder with a row in the
// project's or the user's footprint library table.

use crate::core::FileArg;
use crate::core::Effect;
use std::path::{Path, PathBuf};

use crate::design_block::FileOp;
use crate::library::LibraryKind;
use crate::project::library_table::{LibraryTable, LibraryTableRow, LibraryTableType};

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::symbol_edit::normalize_path;
use super::super::CommandError;

const PRETTY: &str = "pretty";

pub(in super::super) const LIBRARY_ADD: CommandDef = CommandDef {
    name: "footprint_library.add",
    effects: &[Effect::StagesFiles],
    title: "Add footprint library",
    description: "Adds an existing .pretty folder to the project's or the user's footprint library table, as KiCad's \
                  Add Library does in the footprint editor and as a folder dropped on the footprint editor does (the \
                  project table). The nickname is the folder name without .pretty; a folder with another extension \
                  keeps its full name. A nickname that a library has already is refused. The table row is written at \
                  once and undo leaves it.",
    args: &[
        ArgDef::new("path", ArgKind::Text, "The library folder, absolute or relative to the project directory.").file(FileArg::Path).required(),
        ArgDef::new("table", ArgKind::Text, "The table that gets the row.").default("\"project\"").values(&["project", "global"]),
    ],
    kicad_actions: &["common.Control.addLibrary", "common.Control.ddaddLibrary"],
    run: library_add,
};

pub(in super::super) const LIBRARY_CREATE: CommandDef = CommandDef {
    name: "footprint_library.create",
    effects: &[Effect::StagesFiles],
    title: "New footprint library",
    description: "Creates an empty .pretty folder and adds it to the project's or the user's footprint library table, as \
                  KiCad's New Library does in the footprint editor. A folder that exists is refused unless overwrite is \
                  set, which empties it first (the Overwrite button of KiCad's question). The folder and the table row \
                  are written at once and undo leaves them.",
    args: &[
        ArgDef::new("path", ArgKind::Text, "The new folder, absolute or relative to the project directory; .pretty is added when missing.").file(FileArg::Path).required(),
        ArgDef::new("table", ArgKind::Text, "The table that gets the row.").default("\"project\"").values(&["project", "global"]),
        ArgDef::new("overwrite", ArgKind::Bool, "Replaces a folder that exists.").default("false"),
    ],
    kicad_actions: &["common.Control.newLibrary"],
    run: library_create,
};

fn given(commit: &Commit, args: &Args) -> PathBuf {
    let path = Path::new(args.text("path"));
    if path.is_absolute() { path.to_path_buf() } else { commit.design().dir.join(path) }
}

fn nickname_of(folder: &Path) -> String {
    let name = folder.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    if folder.extension().and_then(|extension| extension.to_str()) == Some(PRETTY) {
        folder.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default().to_string()
    } else {
        name.to_string()
    }
}

fn table_row(commit: &Commit, folder: &Path, global: bool) -> Result<FileOp, CommandError> {
    let design = commit.design();
    let nickname = nickname_of(folder);
    if nickname.is_empty() {
        return Err(CommandError::bad_argument("path", "the folder has no name"));
    }
    if design.library_manager.row(LibraryKind::Footprint, &nickname).is_ok() {
        return Err(CommandError::Refused(format!("Library '{nickname}' already exists.")));
    }
    let (table_path, project_dir) = if global {
        let path = design
            .library_manager
            .global_table_file(LibraryKind::Footprint)
            .ok_or_else(|| CommandError::bad_argument("table", "the global table needs the user's settings directory"))?;
        (path, None)
    } else {
        let Some(project) = commit.project() else {
            return Err(CommandError::bad_argument("table", "the project table needs an open project"));
        };
        let path = project.path.with_file_name("fp-lib-table");
        let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
        (path, Some(dir))
    };
    let mut table = if table_path.is_file() {
        LibraryTable::read(&table_path, LibraryTableType::Footprint).map_err(crate::core::refused)?
    } else {
        LibraryTable { table_type: LibraryTableType::Footprint, version: None, rows: Vec::new() }
    };
    let uri = match &project_dir {
        Some(dir) => normalize_path(folder, dir),
        None => folder.to_string_lossy().into_owned(),
    };
    table.rows.push(LibraryTableRow { nickname, library_type: "KiCad".to_string(), uri, options: String::new(), description: String::new(), disabled: false, hidden: false });
    Ok(FileOp::WriteText { path: table_path, text: table.write() })
}

fn library_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let folder = given(commit, args);
    if !folder.is_dir() {
        return Err(CommandError::argument("path", format!("{} is not a folder", folder.display())));
    }
    let row = table_row(commit, &folder, args.text("table") == "global")?;
    commit.stage_files(vec![row]);
    Ok(())
}

fn library_create(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut folder = given(commit, args);
    if folder.extension().and_then(|extension| extension.to_str()) != Some(PRETTY) {
        let mut name = folder.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".{PRETTY}"));
        folder.set_file_name(name);
    }
    let mut ops = Vec::new();
    if folder.exists() {
        if !args.bool("overwrite") {
            return Err(CommandError::Refused(format!("Library {} already exists.", folder.display())));
        }
        ops.push(FileOp::RemoveDir(folder.clone()));
    }
    let row = table_row(commit, &folder, args.text("table") == "global")?;
    ops.push(FileOp::CreateDir(folder));
    ops.push(row);
    commit.stage_files(ops);
    Ok(())
}
