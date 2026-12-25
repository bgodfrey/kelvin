use crate::project::Project;
use crate::project::embedded_sheet::embedded_sheet_path;

use crate::pcb::board::Board;
use crate::sch::Schematic;

use super::design::Design;

pub(super) fn sync_embedded_sheets(design: &Design, project: &mut Project) {
    sync_embedded_sheets_of(design.board.as_ref().map(|(_, board)| &**board), design.schematic.as_ref(), project);
}

pub(super) fn sync_embedded_sheets_of(board: Option<&Board>, schematic: Option<&Schematic>, project: &mut Project) {
    project.board_embedded_sheets = embedded_sheet_path(&project.file.board_drawing_sheet_file(), |name| {
        board?.embedded_files.get(name).map(|file| (file.data_hash.clone(), file.compressed_encoded_data.clone()))
    })
    .into_iter()
    .collect();
    project.schematic_embedded_sheets = embedded_sheet_path(&project.file.schematic_drawing_sheet_file(), |name| {
        schematic?.embedded_files.get(name).map(|file| (file.data_hash.clone(), file.compressed_encoded_data.clone()))
    })
    .into_iter()
    .collect();
}
