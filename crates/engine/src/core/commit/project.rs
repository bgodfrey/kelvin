use super::super::CommandError;
use super::super::design::Design;

pub(super) fn damaged_project_file(design: &Design) -> Option<std::path::PathBuf> {
    let root = design.board.as_ref().map(|(path, _)| path.clone()).or_else(|| design.schematic.as_ref().map(|schematic| schematic.screens[schematic.top_levels[0].screen].file.clone()))?;
    let file = root.with_extension("kicad_pro");
    file.is_file().then_some(file)
}

pub(super) fn no_project(damaged: Option<std::path::PathBuf>) -> CommandError {
    match damaged {
        Some(file) => CommandError::Refused(format!("the design's project file {} could not be read, so it has no project settings", file.display())),
        None => CommandError::Refused("the design has no project file (.kicad_pro), so it has no project settings".to_string()),
    }
}
