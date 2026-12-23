// Port of KiCad 10.0.8 pcbnew/tools/pcb_control.cpp (PCB_CONTROL::AppendBoardFromFile, AppendBoard).

use crate::kicad11::unplaceable;
use crate::core::FileArg;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::design_block::pcb::appended_items;
use super::CommandError;

pub(super) const APPEND_BOARD: CommandDef = CommandDef {
    name: "board.append_board",
    effects: &[],
    title: "Append board",
    description: "Adds the items of another KiCad board file to the board, as Append Board does: footprints, tracks, vias, \
                  zones, drawings, points, groups and generators come with new ids, the nets of the file join the net \
                  list, and the settings and layers of the file are not used. The items stay where the file has them; \
                  the editor then carries them with the cursor.",
    args: &[ArgDef::new("file", ArgKind::Text, "The path of the board file.").file(FileArg::Path).required()],
    kicad_actions: &["pcbnew.EditorControl.appendBoard"],
    run: append_board,
};

fn append_board(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    if !commit.design().documents().contains(&DocId::Board) {
        return Err(CommandError::Refused("The project has no board.".to_string()));
    }
    let file = args.text("file");
    let text = crate::richio::read_utf8_text(std::path::Path::new(file)).map_err(|error| CommandError::Refused(format!("The board '{file}' could not be loaded: {error}.")))?;
    let loaded = crate::pcb::parse_board(&text).map_err(|error| CommandError::Refused(format!("The board could not be loaded: {error}.")))?;
    if let Some(message) = unplaceable(&loaded.unread(), file) {
        return Err(CommandError::Refused(message));
    }
    for item in appended_items(commit, &loaded)? {
        commit.add(DocId::Board, Item::Board(item))?;
    }
    Ok(())
}
