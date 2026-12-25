// Port of KiCad 10.0.8 eeschema/sch_io/geda/sch_io_geda.cpp: LoadSchematicFile, which builds the sheet hierarchy of a gEDA
// schematic.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::import::common::imported_schematic::imported_schematic;
use crate::import::easyeda::IoError;
use crate::sch::common::KiidPath;
use crate::sch::hierarchy::{LoadedScreen, Schematic};
use crate::sch::screen::Screen;

pub mod sch;
mod sch_builtin_a;
mod sch_builtin_b;
pub mod sch_post;
mod sch_symbols;
pub(crate) mod wx;
#[cfg(test)]
mod picture_tests;
#[cfg(test)]
mod tests;

pub use sch::can_read_schematic_file;
use sch::{SchIoGeda, ScreenNode};

pub struct LoadedGeda {
    pub schematic: Schematic,
    pub reports: Vec<String>,
}

pub fn load_schematic_file(path: &Path, project_name: &str, properties: BTreeMap<String, String>) -> Result<LoadedGeda, IoError> {
    let mut root = Screen::new();
    root.root_page = Some("1".to_string());
    let root_uuid = root.uuid;
    let mut importer = SchIoGeda::new(root, project_name, KiidPath(vec![root_uuid]), properties);
    importer.load_schematic_file(path)?;
    let reports = std::mem::take(&mut importer.reports);
    let node = importer.into_node(path.to_path_buf());

    let mut screens = Vec::new();
    let mut sheet_screens = Vec::new();
    flatten(node, &mut screens, &mut sheet_screens);
    let mut schematic = imported_schematic(screens, sheet_screens, root_uuid, project_name);
    schematic.refresh_hierarchy();
    Ok(LoadedGeda { schematic, reports })
}

fn flatten(node: ScreenNode, screens: &mut Vec<LoadedScreen>, sheet_screens: &mut Vec<Vec<usize>>) -> usize {
    let ScreenNode { screen, file, children } = node;
    let index = screens.len();
    let sheet_files: Vec<PathBuf> = screen
        .sheets()
        .map(|sheet| {
            let name = PathBuf::from(sheet.file_name());
            if name.is_absolute() { name } else { file.parent().map(Path::to_path_buf).unwrap_or_default().join(name) }
        })
        .collect();
    screens.push(LoadedScreen { file, screen: screen.into() });
    sheet_screens.push(Vec::new());
    let mut by_ordinal: BTreeMap<usize, ScreenNode> = children.into_iter().collect();
    for (ordinal, sheet_file) in sheet_files.into_iter().enumerate() {
        let child = by_ordinal
            .remove(&ordinal)
            .unwrap_or_else(|| ScreenNode { screen: Screen::new(), file: sheet_file, children: Vec::new() });
        let child_index = flatten(child, screens, sheet_screens);
        sheet_screens[index].push(child_index);
    }
    index
}
