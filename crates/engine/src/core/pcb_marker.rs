// Port of KiCad 10.0.8 pcbnew/api/api_handler_pcb.cpp (handleInjectDrcError).

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::marker::PcbMarker;
use crate::settings::layer_ids::{LAYER_DRC_ERROR, LAYER_DRC_WARNING};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::CommandError;

pub const INJECT_MARKER: CommandDef = CommandDef {
    name: "board.inject_marker",
    effects: &[],
    title: "Put a generic DRC marker on the board",
    description: "Adds a marker with the generic DRC error or the generic DRC warning, a message, the ids of the items that it names and a position in nanometres. The output holds the id of the marker.",
    args: &[
        ArgDef::new("severity", ArgKind::Text, "Whether the marker is an error or a warning.").required().values(&["error", "warning"]),
        ArgDef::new("message", ArgKind::Text, "The message of the marker. Omit for an empty message."),
        ArgDef::new("items", ArgKind::Ids, "Ids of the items that the marker names. Omit for none."),
        ArgDef::new("point", ArgKind::Point, "The position of the marker, [x, y] in nanometres.").required(),
    ],
    kicad_actions: &[],
    run: inject_marker,
};

fn inject_marker(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let [x, y] = args.point("point");
    let position = match (i32::try_from(x), i32::try_from(y)) {
        (Ok(x), Ok(y)) => V2::new(x, y),
        _ => return Err(CommandError::bad_argument("point", "a coordinate is out of range")),
    };
    let warning = args.text("severity") == "warning";
    let marker = PcbMarker {
        uuid: Kiid::random(),
        code: if warning { DrcCode::GenericWarning } else { DrcCode::GenericError },
        message: args.opt_text("message").unwrap_or_default().to_string(),
        items: args.opt_ids("items").unwrap_or_default().to_vec(),
        position,
        layer: if warning { LAYER_DRC_WARNING } else { LAYER_DRC_ERROR },
    };
    let uuid = marker.uuid;
    commit.edit_board_markers(|markers| markers.push(marker))?;
    commit.output(serde_json::json!({ "id": uuid }));
    Ok(())
}
