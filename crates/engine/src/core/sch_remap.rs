// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_remap.cpp (DIALOG_SYMBOL_REMAP::OnRemapSymbols, backupProject,
// createProjectSymbolLibTable, remapSymbolsToLibTable, remapSymbolToLibTable).

use crate::core::Effect;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::design_block::FileOp;
use crate::design_block::library::normalize_path;
use crate::library::LibraryKind;
use crate::project::library_table::{LibraryTable, LibraryTableRow, LibraryTableType};
use crate::project::platform::LocalTime;
use crate::sch::common::LibId;
use crate::sch::screen::SchItem;

use super::args::Args;
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::DocId;
use super::sch_create::flatten;
use super::sch_rescue::{Relink, relink_symbols};
use super::sch_rescue_legacy::{self as legacy, LegacyLib};
use super::CommandError;

pub(super) const PROJECT_REMAP_SYMBOLS: CommandDef = CommandDef {
    name: "project.remap_symbols",
    effects: &[Effect::StagesFiles],
    title: "Remap legacy library symbols",
    description: "Maps the symbols of the schematic that have no library nickname to the symbol library table, as KiCad's Remap Legacy Library \
                  Symbols does: it copies the project files into the folder rescue-backup of the project with a time stamp in the name, adds \
                  each library of the legacy library list of the project (schematic.legacy_lib_list, searched in the project folder and in \
                  schematic.legacy_lib_dir) that no table lists to the project's symbol library table, gives each symbol the nickname of the \
                  library that holds a symbol of its name, and empties the legacy library list. The output lists the messages of the report.",
    args: &[],
    kicad_actions: &["eeschema.EditorControl.remapSymbols"],
    run: project_remap_symbols,
};

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn message(messages: &mut Vec<Value>, severity: &str, text: String) {
    messages.push(json!({ "severity": severity, "message": text }));
}

fn backup_project(commit: &mut Commit, project_dir: &Path, project_name: &str, project_file: &Path, messages: &mut Vec<Value>) {
    let backup = project_dir.join("rescue-backup");
    let stamp = LocalTime::now();
    let stamp = format!("-{:04}-{:02}-{:02}-{:02}-{:02}-{:02}", stamp.year, stamp.month, stamp.day, stamp.hour, stamp.minute, stamp.second);
    let mut ops = Vec::new();
    if !backup.is_dir() {
        ops.push(FileOp::CreateDir(backup.clone()));
    }
    let copy = |ops: &mut Vec<FileOp>, messages: &mut Vec<Value>, source: &Path, destination: PathBuf| {
        message(messages, "info", format!("Backing up file '{}' to '{}'.", source.display(), destination.display()));
        if let (true, Ok(text)) = (source.is_file(), std::fs::read_to_string(source)) {
            if let Some(directory) = destination.parent() {
                let mut missing: Vec<PathBuf> = directory.ancestors().take_while(|ancestor| !ancestor.is_dir() && *ancestor != backup).map(Path::to_path_buf).collect();
                missing.reverse();
                ops.extend(missing.into_iter().map(FileOp::CreateDir));
            }
            ops.push(FileOp::Write { path: destination, text });
        }
    };
    copy(&mut ops, messages, &project_dir.join("sym-lib-table"), backup.join(format!("sym-lib-table{stamp}")));
    let screens: Vec<PathBuf> = commit.design().schematic().screens.iter().map(|loaded| loaded.file.clone()).collect();
    for screen in screens {
        let stem = screen.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let extension = screen.extension().map(|extension| format!(".{}", extension.to_string_lossy())).unwrap_or_default();
        let nested = screen.parent().and_then(|parent| parent.strip_prefix(project_dir).ok()).map(Path::to_path_buf).unwrap_or_default();
        copy(&mut ops, messages, &screen, backup.join(nested).join(format!("{stem}{stamp}{extension}")));
    }
    let project_extension = project_file.extension().map(|extension| format!(".{}", extension.to_string_lossy())).unwrap_or_default();
    copy(&mut ops, messages, project_file, backup.join(format!("{project_name}{stamp}{project_extension}")));
    for (suffix, extension) in [("-cache", "lib"), (".cache", "lib"), ("-rescue", "lib"), ("-rescue", "dcm")] {
        copy(&mut ops, messages, &project_dir.join(format!("{project_name}{suffix}.{extension}")), backup.join(format!("{project_name}{suffix}{stamp}.{extension}")));
    }
    commit.stage_files(ops);
}

fn add_library_rows(commit: &mut Commit, project_dir: &Path, libs: &[LegacyLib], messages: &mut Vec<Value>) -> Result<Vec<(String, PathBuf)>, CommandError> {
    let Some(project) = commit.project() else { return Ok(Vec::new()) };
    let manager = &commit.design().library_manager;
    let missing: Vec<&LegacyLib> = libs.iter().filter(|lib| !manager.rows(LibraryKind::Symbol).iter().any(|row| same_file(&row.path, &lib.file))).collect();
    if missing.is_empty() {
        return Ok(Vec::new());
    }
    let table_file = project_dir.join("sym-lib-table");
    let mut table = if table_file.is_file() {
        LibraryTable::read(&table_file, LibraryTableType::Symbol).map_err(|error| CommandError::Refused(format!("Error saving library table:\n\n{error}")))?
    } else {
        LibraryTable { table_type: LibraryTableType::Symbol, version: None, rows: Vec::new() }
    };
    let mut names: Vec<String> = manager.rows(LibraryKind::Symbol).iter().map(|row| row.nickname.clone()).collect();
    let mut added = Vec::new();
    for lib in missing {
        let mut name = lib.name.replace(' ', "-");
        let length = lib.name.chars().count();
        let mut increment = 1;
        while names.contains(&name) {
            name = format!("{}{increment}", lib.name.replace(' ', "-").chars().take(length).collect::<String>());
            increment += 1;
        }
        let uri = normalize_path(&lib.file, &project.environment, Some(project_dir));
        message(messages, "info", format!("Adding library '{name}', file '{uri}' to project symbol library table."));
        names.push(name.clone());
        added.push((name.clone(), lib.file.clone()));
        table.rows.push(LibraryTableRow { nickname: name, library_type: "Legacy".to_owned(), uri, ..LibraryTableRow::default() });
    }
    commit.stage_files(vec![FileOp::WriteText { path: table_file, text: table.write() }]);
    message(messages, "info", "Created project symbol library table.\n".to_owned());
    Ok(added)
}

fn nickname_of(commit: &Commit, added: &[(String, PathBuf)], file: &Path) -> Option<String> {
    let added = added.iter().find(|(_, path)| same_file(path, file)).map(|(name, _)| name.clone());
    added.or_else(|| commit.design().library_manager.rows(LibraryKind::Symbol).iter().find(|row| same_file(&row.path, file)).map(|row| row.nickname.clone()))
}

fn project_remap_symbols(commit: &mut Commit, _: &Args) -> Result<(), CommandError> {
    let Some(project) = commit.project() else { return Err(CommandError::Refused("open a project to remap its symbols".to_string())) };
    let (project_dir, project_name, project_file) = (project.path.parent().map(Path::to_path_buf).unwrap_or_default(), project.name.clone(), project.path.clone());
    let mut messages = Vec::new();
    backup_project(commit, &project_dir, &project_name, &project_file, &mut messages);
    let mut libs = legacy::load_legacy_libs(commit.design(), commit.project_file().ok());
    let candidates = legacy::find_candidates(commit.design(), &libs);
    if !candidates.is_empty() {
        libs = legacy::rescue(commit, &candidates, libs)?;
    }
    libs.retain(|lib| !lib.is_cache);
    let added = add_library_rows(commit, &project_dir, &libs, &mut messages)?;
    let mut changes: Vec<Relink> = Vec::new();
    for (screen, loaded) in commit.design().schematic().screens.iter().enumerate() {
        for item in &loaded.screen.items {
            let SchItem::Symbol(symbol) = item else { continue };
            if !symbol.lib_id.lib_nickname.is_empty() || symbol.lib_id.item_name.is_empty() {
                continue;
            }
            let found = libs.iter().find_map(|lib| lib.lib.symbol(&symbol.lib_id.item_name).map(|found| (lib, flatten(&lib.lib, found))));
            let nickname = found.as_ref().and_then(|(lib, _)| nickname_of(commit, &added, &lib.file));
            match (found, nickname) {
                (Some((_, mut entry)), Some(nickname)) => {
                    message(&mut messages, "action", format!("Symbol {} mapped to symbol library '{nickname}'.", symbol.lib_id.item_name));
                    let lib_id = LibId { lib_nickname: nickname, item_name: symbol.lib_id.item_name.clone() };
                    entry.name = lib_id.format();
                    entry.lib_id = lib_id.clone();
                    changes.push(Relink { doc: DocId::Screen(screen), id: symbol.uuid, lib_id, entry });
                }
                _ => message(&mut messages, "warning", format!("No symbol {} found in symbol library table.", symbol.lib_id.item_name)),
            }
        }
    }
    message(&mut messages, "info", "The symbols now use the new symbol library table.".to_owned());
    let remapped = changes.len();
    relink_symbols(commit, changes)?;
    commit.edit_project(|file| {
        file.set("schematic.legacy_lib_list", json!([]));
        file.set("schematic.legacy_lib_dir", json!(""));
        Ok(())
    })?;
    commit.output(json!({ "remapped": remapped, "messages": messages }));
    Ok(())
}
