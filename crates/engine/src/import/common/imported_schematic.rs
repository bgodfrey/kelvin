use crate::kiid::Kiid;
use crate::sch::hierarchy::{LoadedScreen, Schematic, TopLevel};
use crate::pcb::embedded::EmbeddedFiles;

pub fn imported_schematic(screens: Vec<LoadedScreen>, sheet_screens: Vec<Vec<usize>>, root_uuid: Kiid, project_name: &str) -> Schematic {
    Schematic {
        screens,
        top_levels: vec![TopLevel { screen: 0, uuid: root_uuid }],
        sheet_screens,
        hierarchy: Vec::new(),
        project_name: project_name.to_string(),
        embedded_fonts: false,
        embedded_files: EmbeddedFiles::default(),
        errors: Vec::new(),
        bus_aliases: Vec::new(),
        variants: Default::default(),
    }
}
