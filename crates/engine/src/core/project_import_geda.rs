// Port of KiCad 10.0.8 eeschema/files-io.cpp (SCH_EDIT_FRAME::importFile) for the sub-schematics of a gEDA import: the
// pages go to the project folder as .kicad_sch files, and every page gets its sheet path.
// Port of KiCad 10.0.8 kicad/import_proj.cpp (IMPORT_PROJ_HELPER::GedaProjectHandler) for the .prj file of a gEDA project,
// without the file dialogs that ask for a file that is missing.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use crate::io_error::IoError;
use crate::sch::common::KiidPath;
use crate::sch::field::FieldId;
use crate::sch::hierarchy::Schematic;
use crate::sch::screen::SchItem;
use crate::sch::sheet::SheetInstance;

pub(super) struct GedaProject {
    pub schematic: Option<PathBuf>,
    pub board: Option<PathBuf>,
    pub properties: BTreeMap<String, String>,
}

fn make_absolute(path: &str, base: &Path) -> PathBuf {
    let joined = if Path::new(path).is_absolute() { PathBuf::from(path) } else { base.join(path) };
    let mut normal = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normal.pop();
            }
            other => normal.push(other),
        }
    }
    normal
}

fn symbol_folders(base: &Path, folders: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(base) else { return };
    let mut subdirectories: Vec<PathBuf> = entries.filter_map(Result::ok).map(|entry| entry.path()).filter(|path| path.is_dir()).collect();
    subdirectories.sort();
    for subdirectory in subdirectories {
        let has_symbols = std::fs::read_dir(&subdirectory)
            .is_ok_and(|entries| entries.filter_map(Result::ok).any(|entry| entry.path().is_file() && entry.path().extension().is_some_and(|extension| extension == "sym")));
        if has_symbols {
            folders.push(subdirectory.to_string_lossy().into_owned());
        }
    }
}

pub(super) fn geda_project_handler(project: &Path) -> Result<GedaProject, IoError> {
    let text = std::fs::read(project).map_err(|_| IoError::new(format!("Could not open gEDA / Lepton EDA project file '{}'.", project.display())))?;
    let text = String::from_utf8_lossy(&text);
    let folder = project.parent().unwrap_or(Path::new(""));
    let mut listed: Vec<PathBuf> = Vec::new();
    let mut output_name = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let line = line.split('#').next().unwrap_or_default().trim();
        let Some(keyword) = line.split_whitespace().next() else { continue };
        if keyword.eq_ignore_ascii_case("schematics") {
            listed.extend(line.split_whitespace().skip(1).map(|token| make_absolute(token, folder)));
        } else if keyword.eq_ignore_ascii_case("output-name") {
            output_name = line[keyword.len()..].trim().to_owned();
        }
    }
    if listed.is_empty() {
        let candidate = project.with_extension("sch");
        if candidate.is_file() {
            listed.push(candidate);
        }
    }
    let resolved: Vec<PathBuf> = listed.into_iter().filter(|file| file.is_file()).collect();
    let mut properties = BTreeMap::new();
    if resolved.len() > 1 {
        properties.insert("additional_schematics".to_owned(), resolved[1..].iter().map(|file| file.to_string_lossy()).collect::<Vec<_>>().join(";"));
    }
    let mut folders = Vec::new();
    symbol_folders(folder, &mut folders);
    if let Some(schematic_folder) = resolved.first().and_then(|file| file.parent()).filter(|schematic_folder| *schematic_folder != folder) {
        symbol_folders(schematic_folder, &mut folders);
    }
    if !folders.is_empty() {
        properties.insert("sym_search_paths".to_owned(), folders.join("\n"));
    }
    let layout = folder.parent().unwrap_or(Path::new("")).join("layout");
    let stem = project.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let candidates = [(!output_name.is_empty()).then(|| layout.join(&output_name).with_extension("pcb")), Some(folder.join(&stem).with_extension("pcb")), Some(layout.join(&stem).with_extension("pcb"))];
    let board = candidates.into_iter().flatten().find(|candidate| candidate.is_file());
    Ok(GedaProject { schematic: resolved.into_iter().next(), board, properties })
}

pub(super) fn relocate_pages(schematic: &mut Schematic, dir: &Path, project_name: &str) {
    let root_screen = schematic.top_levels[0].screen;
    let root_path = KiidPath(vec![schematic.top_levels[0].uuid]);
    let mut used = BTreeSet::from([format!("{project_name}.kicad_sch")]);
    let mut page = 1;
    visit(schematic, root_screen, root_path, dir, &mut used, &mut page);
    schematic.refresh_hierarchy();
}

fn visit(schematic: &mut Schematic, screen: usize, path: KiidPath, dir: &Path, used: &mut BTreeSet<String>, page: &mut usize) {
    let children = schematic.sheet_screens[screen].clone();
    let sheet_items: Vec<usize> = schematic.screens[screen]
        .screen
        .items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| matches!(item, SchItem::Sheet(_)).then_some(index))
        .collect();
    for (&item_index, &child) in sheet_items.iter().zip(&children) {
        *page += 1;
        let SchItem::Sheet(sheet) = &mut schematic.screens[screen].screen.items[item_index] else { continue };
        let stem = Path::new(sheet.file_name()).file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let mut name = format!("{stem}.kicad_sch");
        let mut count = 1;
        while !used.insert(name.clone()) {
            count += 1;
            name = format!("{stem}_{count}.kicad_sch");
        }
        if let Some(field) = sheet.fields.iter_mut().find(|field| field.id == FieldId::SheetFilename) {
            field.set_text(&name);
        }
        sheet.instances.push(SheetInstance { path: path.clone(), page_number: page.to_string(), project_name: String::new(), variants: Default::default() });
        let mut child_path = path.0.clone();
        child_path.push(sheet.uuid);
        let child_path = KiidPath(child_path);
        schematic.screens[child].file = dir.join(&name);
        for item in &mut schematic.screens[child].screen.items {
            if let SchItem::Symbol(symbol) = item {
                for instance in &mut symbol.instances {
                    instance.path = child_path.clone();
                }
            }
        }
        visit(schematic, child, child_path, dir, used, page);
    }
}
