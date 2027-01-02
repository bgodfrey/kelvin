use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::import::altium::project_files::altium_project_parameters;
use crate::import::common::string_utils::fix_illegal_library_name_chars;
use crate::library::footprint::footprint_names;
use crate::library::{LibraryKind, LibraryManager};
use crate::library::tables::configured_rows;
use crate::pcb::footprint::LibId as FootprintId;
use crate::project::library_table::{LibraryTable, LibraryTableRow, LibraryTableType};
use crate::project::project_file::ProjectFile;
use crate::sch::annotate::{AnnotateAlgo, AnnotateOrder, AnnotateScope, SymbolFilter};
use crate::sch::common::LibId;
use crate::sch::erc::library::project_environment;
use crate::sch::field::{Field, FieldId};
use crate::sch::hierarchy::{Schematic, load_top_level_sheets, normalize, project_top_level_sheets};
use crate::sch::screen::{SchItem, Screen};
use crate::sch::{LibSymbol, SymbolLib, write_screen, write_symbol_lib};

use super::commit::Commit;
use super::design::Design;
use super::project_import::{cache_nickname, kicad_row, project_table, write, write_text};
use super::project_import_sch::is_altium_project;
use super::sch_annotate::{AnnotateOptions, annotate_symbols};
use super::{CommandError, refused};

pub(super) fn finish(project: &Path, source: &Path, written: &[PathBuf]) -> Result<Vec<String>, CommandError> {
    finish_staged(project, source, written).map_err(|error| CommandError::Refused(format!("Cannot finish the import of {}: {error}", source.display())))
}

fn finish_staged(project: &Path, source: &Path, written: &[PathBuf]) -> Result<Vec<String>, CommandError> {
    let project = &std::path::absolute(project).map_err(refused)?;
    let name = project.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    if is_altium_project(source) {
        add_parameters(project, source)?;
    }
    let Some(schematic) = load(project, &name, written)? else { return Ok(Vec::new()) };
    let mut schematic = number_power_symbols(schematic, project)?;
    link_symbols(&mut schematic, project, &name)?;
    let mut notes = Vec::new();
    let board = board_footprints(project).unwrap_or_else(|error| {
        notes.push(format!("The footprint fields were not matched with the board: {name}.kicad_pcb cannot be read back: {error}"));
        Vec::new()
    });
    let (nicknames, ambiguous) = link_footprints(&mut schematic, &board, project, &name);
    write_sheets(&schematic)?;
    let unlinked = nicknames.iter().filter(|nickname| nickname.is_empty()).count();
    notes.extend(match unlinked {
        0 => None,
        1 => Some("1 footprint field names no library: no board or footprint library beside the schematic has its footprint".to_owned()),
        count => Some(format!("{count} footprint fields name no library: no board or footprint library beside the schematic has their footprints")),
    });
    notes.extend(match ambiguous {
        0 => None,
        1 => Some("1 footprint field was not matched: more than one library has a footprint of its name".to_owned()),
        count => Some(format!("{count} footprint fields were not matched: more than one library has a footprint of their names")),
    });
    notes.extend(outside_the_table(&nicknames, project));
    Ok(notes)
}

fn outside_the_table(nicknames: &[String], project: &Path) -> Option<String> {
    let table = project_table(project.parent().unwrap_or(Path::new("")), LibraryTableType::Footprint).ok();
    let outside: Vec<&str> = nicknames
        .iter()
        .filter(|nickname| !nickname.is_empty() && !table.as_ref().is_some_and(|(_, table)| table.row(nickname).is_some()))
        .map(String::as_str)
        .collect();
    let names = outside.iter().copied().collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(", ");
    match outside.len() {
        0 => None,
        1 => Some(format!("1 footprint field names a library that is not in the project's table: {names}")),
        count => Some(format!("{count} footprint fields name a library that is not in the project's table: {names}")),
    }
}

fn add_parameters(project: &Path, source: &Path) -> Result<(), CommandError> {
    let parameters = altium_project_parameters(source);
    if parameters.is_empty() {
        return Ok(());
    }
    let mut file = ProjectFile::parse(&fs::read_to_string(project).map_err(refused)?).map_err(refused)?;
    let mut variables = file.text_variables();
    for (name, value) in parameters {
        variables.entry(name.to_uppercase()).or_insert(value);
    }
    file.set_text_variables(&variables);
    write(project, &file.write())
}

fn number_power_symbols(schematic: Schematic, project: &Path) -> Result<Schematic, CommandError> {
    let dir = project.parent().unwrap_or(Path::new(""));
    let sheets = schematic.hierarchy.clone();
    let mut design = Design::new(dir.to_path_buf(), Some(schematic), None, LibraryManager::for_directory(Some(dir)));
    let mut commit = Commit::new(&mut design, None);
    for sheet in &sheets {
        let items = &commit.design().schematic().screens[sheet.screen].screen.items;
        let symbols: Vec<_> = items.iter().filter_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol.uuid),
            _ => None,
        }).collect();
        let options = AnnotateOptions {
            scope: AnnotateScope::Selection,
            order: AnnotateOrder::XPosition,
            method: AnnotateAlgo::IncrementalByRef,
            start_number: 0,
            recursive: false,
            reset: false,
            regroup: false,
            filter: SymbolFilter::Power,
        };
        if let Err(error) = annotate_symbols(&mut commit, sheet, &symbols, &[], options) {
            commit.revert();
            return Err(error);
        }
    }
    commit.finish();
    Ok(design.schematic.take().expect("the design holds the schematic that it was made with"))
}

fn load(project: &Path, name: &str, written: &[PathBuf]) -> Result<Option<Schematic>, CommandError> {
    let dir = project.parent().unwrap_or(Path::new(""));
    let text = fs::read_to_string(project).map_err(refused)?;
    let files: Vec<_> = project_top_level_sheets(&text, dir, name).into_iter().map(|sheet| (dir.join(sheet.file_name), sheet.uuid)).filter(|(file, _)| file.is_file()).collect();
    if files.is_empty() || written.is_empty() {
        return Ok(None);
    }
    let mut schematic = load_top_level_sheets(&files, name).map_err(refused)?;
    for loaded in &mut schematic.screens {
        if !among(written, &loaded.file) {
            loaded.file = PathBuf::new();
            *loaded.screen = Screen::new();
        }
    }
    if schematic.screens.iter().all(|loaded| loaded.file.as_os_str().is_empty()) {
        return Err(CommandError::Refused("none of its sheets is among the files that the import wrote".to_owned()));
    }
    match schematic.screens.iter().find_map(|loaded| loaded.screen.load_error.as_ref()) {
        Some(failure) => Err(CommandError::Refused(failure.error.clone())),
        None => Ok(Some(schematic)),
    }
}

pub(super) fn among(written: &[PathBuf], file: &Path) -> bool {
    let full = |path: &Path| std::path::absolute(path).map(|path| normalize(&path)).ok();
    let Some(file) = full(file) else { return false };
    written.iter().any(|written| full(written).as_ref() == Some(&file))
}

fn write_sheets(schematic: &Schematic) -> Result<(), CommandError> {
    for (index, loaded) in schematic.screens.iter().enumerate() {
        if !loaded.file.as_os_str().is_empty() {
            write_text(&loaded.file, &write_screen(&loaded.screen, &schematic.save_context(index)))?;
        }
    }
    Ok(())
}

fn link_symbols(schematic: &mut Schematic, project: &Path, name: &str) -> Result<(), CommandError> {
    if schematic.screens.iter().all(|loaded| loaded.screen.lib_symbols.is_empty()) {
        return Ok(());
    }
    let dir = project.parent().unwrap_or(Path::new(""));
    let (table_file, mut table) = project_table(dir, LibraryTableType::Symbol)?;
    let nickname = free_nickname(&table, &fix_illegal_library_name_chars(&format!("{name}-altium-import")));
    let mut library = SymbolLib::default();
    for loaded in &mut schematic.screens {
        let screen = &mut *loaded.screen;
        let mut embedded = BTreeMap::new();
        for item in &mut screen.items {
            let SchItem::Symbol(symbol) = item else { continue };
            let Some(mut own) = screen.lib_symbols.get(&symbol.sch_symbol_library_name()).cloned() else { continue };
            let base = symbol.lib_id.item_name.clone();
            let mut entry = base.clone();
            let mut count = 0;
            loop {
                own.name = entry.clone();
                own.lib_id = LibId { lib_nickname: nickname.clone(), item_name: entry.clone() };
                match library.symbol(&entry) {
                    None => library.symbols.push(own.clone()),
                    Some(found) if written_text(found) == written_text(&own) => {}
                    Some(_) => {
                        count += 1;
                        entry = format!("{base}_{count}");
                        continue;
                    }
                }
                break;
            }
            symbol.lib_id = own.lib_id.clone();
            symbol.lib_name.clear();
            embedded.insert(symbol.lib_id.format(), own);
        }
        screen.lib_symbols = embedded;
    }
    let row = symbol_row(&nickname);
    write_text(&dir.join(format!("{nickname}.kicad_sym")), &write_symbol_lib(&library))?;
    if table.row(&nickname).is_none() {
        table.rows.push(row);
    }
    write_text(&table_file, &table.write())
}

fn symbol_row(nickname: &str) -> LibraryTableRow {
    kicad_row(nickname, &format!("{nickname}.kicad_sym"), "")
}

fn free_nickname(table: &LibraryTable, base: &str) -> String {
    let (mut nickname, mut count) = (base.to_owned(), 0);
    while let Some(row) = table.row(&nickname) {
        let own = symbol_row(&nickname);
        if !row.disabled && row.library_type == own.library_type && row.uri == own.uri {
            break;
        }
        count += 1;
        nickname = format!("{base}_{count}");
    }
    nickname
}

fn written_text(symbol: &LibSymbol) -> String {
    write_symbol_lib(&SymbolLib { symbols: vec![symbol.clone()], ..SymbolLib::default() })
}

fn field_text(fields: &[Field], id: FieldId) -> &str {
    fields.iter().find(|field| field.id == id).map_or("", |field| &field.text.text)
}

fn board_footprints(project: &Path) -> Result<Vec<(String, FootprintId)>, CommandError> {
    let file = project.with_extension("kicad_pcb");
    if !file.is_file() {
        return Ok(Vec::new());
    }
    let board = crate::pcb::parse_board(&fs::read_to_string(file).map_err(refused)?).map_err(refused)?;
    Ok(board.footprints.iter().map(|footprint| (footprint.reference().to_owned(), footprint.fpid.clone())).collect())
}

fn library_footprints(project: &Path) -> Vec<FootprintId> {
    let dir = project.parent().unwrap_or(Path::new(""));
    let rows = configured_rows(LibraryKind::Footprint, None, Some(dir), &project_environment(dir));
    rows.iter()
        .filter(|row| !row.disabled)
        .flat_map(|row| footprint_names(row).unwrap_or_default().into_iter().map(|item| FootprintId { library: row.nickname.clone(), item }))
        .collect()
}

fn link_footprints(schematic: &mut Schematic, board: &[(String, FootprintId)], project: &Path, name: &str) -> (Vec<String>, usize) {
    let cache = cache_nickname(name);
    let mut libraries = None;
    let (mut nicknames, mut ambiguous) = (Vec::new(), 0);
    for loaded in &mut schematic.screens {
        for item in &mut loaded.screen.items {
            let SchItem::Symbol(symbol) = item else { continue };
            let Ok(mut id) = LibId::parse(field_text(&symbol.fields, FieldId::Footprint)) else { continue };
            if id.item_name.is_empty() {
                continue;
            }
            let wanted = id.item_name.to_lowercase();
            let reference = field_text(&symbol.fields, FieldId::Reference);
            let named = |footprint: &FootprintId| !footprint.library.is_empty() && footprint.item.to_lowercase() == wanted;
            let mut several = false;
            let found = board.iter().find(|(at, footprint)| at == reference && named(footprint)).map(|(_, footprint)| footprint).or_else(|| {
                let libraries: &Vec<FootprintId> = libraries.get_or_insert_with(|| library_footprints(project));
                let placed: Vec<_> = board.iter().map(|(_, footprint)| footprint).filter(|footprint| named(footprint)).collect();
                let stored: Vec<_> = libraries.iter().filter(|footprint| named(footprint)).collect();
                let own = placed.iter().chain(&stored).find(|footprint| footprint.library == id.lib_nickname);
                if own.is_none() && !id.lib_nickname.is_empty() && id.lib_nickname != cache {
                    return None;
                }
                let others: Vec<_> = placed.iter().chain(stored.iter().filter(|footprint| placed.is_empty() || footprint.library != cache)).collect();
                several = own.is_none() && others.iter().any(|footprint| footprint.library != others[0].library);
                own.or(others.first().copied().filter(|_| !several)).copied()
            });
            match found {
                Some(footprint) => id = LibId { lib_nickname: footprint.library.clone(), item_name: footprint.item.clone() },
                None if id.lib_nickname == cache => id.lib_nickname.clear(),
                None => {}
            }
            symbol.field_mut(FieldId::Footprint).set_text(&id.format());
            if several {
                ambiguous += 1;
            } else {
                nicknames.push(id.lib_nickname);
            }
        }
    }
    (nicknames, ambiguous)
}
