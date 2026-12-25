// Port of KiCad 10.0.8 pcbnew/api/api_handler_pcb.cpp (handleSetTitleBlockInfo, handleSetBoardOrigin), with
// pcbnew/tools/pcb_control.cpp (GridSetOrigin) and pcbnew/tools/board_editor_control.cpp (DrillSetOrigin).

use serde_json::{Value, json};

use crate::geom::V2;
use crate::pcb::board::Board;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::CommandError;

pub const SET_TITLE_BLOCK: CommandDef = CommandDef {
    name: "board.set_title_block",
    effects: &[],
    title: "Set the title block of the board",
    description: "Updates the named fields of the board title block. Omitted fields stay unchanged. Use empty text to clear one or replace:true to clear all omitted fields.",
    args: &[
        ArgDef::new("title", ArgKind::Text, "Drawing title. Omit to keep it."),
        ArgDef::new("date", ArgKind::Text, "Issue date as free text. Omit to keep it."),
        ArgDef::new("revision", ArgKind::Text, "Revision printed on the drawing. Omit to keep it."),
        ArgDef::new("company", ArgKind::Text, "Company printed on the drawing. Omit to keep it."),
        ArgDef::new("comment1", ArgKind::Text, "Comment 1. Omit to keep it."),
        ArgDef::new("comment2", ArgKind::Text, "Comment 2. Omit to keep it."),
        ArgDef::new("comment3", ArgKind::Text, "Comment 3. Omit to keep it."),
        ArgDef::new("comment4", ArgKind::Text, "Comment 4. Omit to keep it."),
        ArgDef::new("comment5", ArgKind::Text, "Comment 5. Omit to keep it."),
        ArgDef::new("comment6", ArgKind::Text, "Comment 6. Omit to keep it."),
        ArgDef::new("comment7", ArgKind::Text, "Comment 7. Omit to keep it."),
        ArgDef::new("comment8", ArgKind::Text, "Comment 8. Omit to keep it."),
        ArgDef::new("comment9", ArgKind::Text, "Comment 9. Omit to keep it."),
        ArgDef::new("replace", ArgKind::Bool, "True clears every omitted field, as in KiCad IPC. False keeps it.").default("false"),
    ],
    kicad_actions: &[],
    run: set_title_block,
};

pub const SET_ORIGIN: CommandDef = CommandDef {
    name: "board.set_origin",
    effects: &[],
    title: "Set the grid origin or the drill origin",
    description: "Sets the grid origin or the drill and place file origin of the board, in nanometres.",
    args: &[
        ArgDef::new("type", ArgKind::Text, "Which origin: grid or drill.").required().values(&["grid", "drill"]),
        ArgDef::new("point", ArgKind::Point, "The new origin, [x, y] in nanometres.").required(),
    ],
    kicad_actions: &["common.Control.gridSetOrigin", "pcbnew.EditorControl.drillSetOrigin"],
    run: set_origin,
};

pub(crate) fn read_title_block(board: Option<&Board>) -> Value {
    let Some(board) = board else { return json!({ "board_only": true }) };
    let block = &board.title_block;
    json!({
        "title": block.title,
        "date": block.date,
        "revision": block.revision,
        "company": block.company,
        "comment1": block.comments[0],
        "comment2": block.comments[1],
        "comment3": block.comments[2],
        "comment4": block.comments[3],
        "comment5": block.comments[4],
        "comment6": block.comments[5],
        "comment7": block.comments[6],
        "comment8": block.comments[7],
        "comment9": block.comments[8],
    })
}

fn set_title_block(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    commit.edit_board_settings(|settings| {
        if args.bool("replace") {
            settings.title_block = Default::default();
        }
        super::pcb_page::patch_title(&mut settings.title_block, args);
        Ok(())
    })
}

fn set_origin(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let [x, y] = args.point("point");
    let origin = match (i32::try_from(x), i32::try_from(y)) {
        (Ok(x), Ok(y)) => V2::new(x, y),
        _ => return Err(CommandError::bad_argument("point", "a coordinate is out of range")),
    };
    let grid = args.text("type") == "grid";
    commit.edit_board_settings(|settings| {
        if grid {
            settings.design.grid_origin = origin;
        } else {
            settings.design.aux_origin = origin;
        }
        Ok(())
    })
}
