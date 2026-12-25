use std::collections::BTreeMap;

use serde_json::json;

use crate::geom::V2;
use crate::pcb::footprint::Footprint;
use crate::pcb::trigo::ANGLE_0;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::pcb_multichannel::apply_plan;
use super::pcb_multichannel_areas::with_expr;
use super::pcb_multichannel_copy::{Plan, placed_footprint};
use super::CommandError;

pub(super) const REPEAT_SHEET: CommandDef = CommandDef {
    name: "board.repeat_sheet",
    effects: &[],
    title: "Repeat the placement of a sheet",
    description: "Places the footprints of the sheet to_sheet like those of the sheet from_sheet, shifted by offset, without a placement \
                  rule area: each footprint takes the position (plus offset), rotation and side of the footprint of the same \
                  schematic symbol on from_sheet, and its text and pad settings follow. Sheets are named as the footprints \
                  carry them, such as \"/CH1/\"; a sheet of sheets takes its sheets with it. Footprints without a counterpart are \
                  listed and stay. Tracks and zones are not copied; board.repeat_layout copies those between rule areas.",
    args: &[
        ArgDef::new("from_sheet", ArgKind::Text, "The sheet to copy the placement from, such as \"/CH1/\".").required(),
        ArgDef::new("to_sheet", ArgKind::Text, "The sheet to place, such as \"/CH2/\".").required(),
        ArgDef::new("offset", ArgKind::Point, "[dx, dy] added to every position, in nanometres.").required(),
        ArgDef::new("include_locked", ArgKind::Bool, "Also move locked footprints.").default("false"),
    ],
    kicad_actions: &[],
    run: repeat_sheet,
};

fn sheet_of(footprint: &Footprint, sheet: &str) -> Option<String> {
    let name = footprint.sheetname.trim_end_matches('/');
    let wanted = sheet.trim_end_matches('/');
    match name.strip_prefix(wanted) {
        Some("") => Some(String::new()),
        Some(rest) if rest.starts_with('/') => Some(rest.to_owned()),
        _ => None,
    }
}

fn symbol_of(footprint: &Footprint) -> &str {
    footprint.path.rsplit('/').next().unwrap_or_default()
}

fn repeat_sheet(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (from, to) = (args.text("from_sheet"), args.text("to_sheet"));
    if from.trim_end_matches('/') == to.trim_end_matches('/') {
        return Err(CommandError::bad_argument("to_sheet", "a sheet cannot be placed like itself"));
    }
    let [dx, dy] = args.point("offset");
    let too_large = || CommandError::bad_argument("offset", "the offset puts a footprint past the coordinates a board can hold");
    let disp = V2::new(i32::try_from(dx).map_err(|_| too_large())?, i32::try_from(dy).map_err(|_| too_large())?);
    let reaches = |from: i32, by: i32| (i64::from(from) + i64::from(by)).unsigned_abs() <= u64::from(i32::MAX.unsigned_abs() / 2);
    let board = commit.design().pcb();
    let file = commit.project().map(|project| &project.file);
    let mut plan = Plan::default();
    let mut skipped: Vec<String> = Vec::new();
    let mut placed = 0;
    let mut off_the_board = false;
    with_expr(board, file, |expr| {
        let max_error = expr.design.max_error;
        let mut sources: BTreeMap<(String, String), usize> = BTreeMap::new();
        for (at, footprint) in board.footprints.iter().enumerate() {
            if let Some(inside) = sheet_of(footprint, from) {
                sources.insert((inside, symbol_of(footprint).to_owned()), at);
            }
        }
        for (at, footprint) in board.footprints.iter().enumerate() {
            let Some(inside) = sheet_of(footprint, to) else { continue };
            match sources.get(&(inside, symbol_of(footprint).to_owned())) {
                Some(_) if footprint.locked && !args.bool("include_locked") => skipped.push(format!("{} is locked", board.footprints[at].reference())),
                Some(&source) if !(reaches(board.footprints[source].pos.x, disp.x) && reaches(board.footprints[source].pos.y, disp.y)) => off_the_board = true,
                Some(&source) => {
                    plan.footprints.insert(at, placed_footprint(board, max_error, &board.footprints[source], footprint, ANGLE_0, disp));
                    placed += 1;
                }
                None => skipped.push(format!("{} has no counterpart on {from}", footprint.reference())),
            }
        }
    });
    if off_the_board {
        return Err(too_large());
    }
    if placed == 0 {
        let mut sheets: Vec<&str> = board.footprints.iter().map(|footprint| footprint.sheetname.as_str()).filter(|name| !name.is_empty()).collect();
        sheets.sort_unstable();
        sheets.dedup();
        let known = if sheets.is_empty() { "the footprints name no sheet".to_owned() } else { format!("the sheets of the footprints are {}", sheets.join(", ")) };
        return Err(CommandError::argument("from_sheet", format!("no footprint of {to} has a counterpart on {from}; {known}")));
    }
    apply_plan(commit, plan)?;
    commit.output(json!({ "placed": placed, "skipped": skipped }));
    Ok(())
}
