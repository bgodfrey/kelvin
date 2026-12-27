// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_exchange_footprints.cpp (isMatch, processMatchingFootprints, processFootprint) and pcbnew/tools/global_edit_tool.cpp (ExchangeFootprints).

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::kiid::Kiid;
use crate::libeval::units::wild_compare_string;
use crate::pcb::drc::footprint_diff::footprint_diff;
use crate::pcb::footprint::{Footprint, LibId};

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::design::{DocId, Item};
use super::super::pcb_item::BoardItem;
use super::super::CommandError;
use super::exchange::{ExchangeFlags, exchange_footprint, fix_up_pads_for_board, load_library_footprint};

pub(in crate::core) const EXCHANGE_FOOTPRINTS: CommandDef = CommandDef {
    name: "board.exchange_footprints",
    effects: &[],
    title: "Update or change footprints from the library",
    description: "Replaces footprints of the board by library footprints, as KiCad's Update Footprints from Library and Change \
                  Footprints dialogs do. Mode update loads the library footprint of each matching footprint again; mode change \
                  loads the footprint given in footprint. The match is all, selected (the selection), reference or value (a \
                  pattern with * and ? wildcards, not case sensitive) or library_id (the footprints with that library id). The \
                  position, side, orientation, lock, net of each pad and the identity of every item stay. The reset options say \
                  what the library footprint overrides: with an option off, the board value stays. The output holds the report \
                  with a row for each footprint: its severity (info, action, error) and message. The library is read from its \
                  file: a warning names footprints whose unsaved edits were not used.",
    args: &[
        ArgDef::new("mode", ArgKind::Text, "Update loads the library footprint again; change loads another footprint.").values(&["update", "change"]).required(),
        ArgDef::new("match", ArgKind::Text, "Which footprints of the board to replace.").values(&["all", "selected", "reference", "value", "library_id"]).required(),
        ArgDef::new("selection", ArgKind::Ids, "The ids of the footprints to replace when match is selected; the other matches ignore it. Left out, selected replaces none."),
        ArgDef::new("pattern", ArgKind::Text, "The wildcard pattern, such as R*, for match reference or value, or the library:name for match library_id. Left out, it is empty."),
        ArgDef::new("footprint", ArgKind::Text, "The new library id, library:name. Required for mode change; omit it for update, which ignores it."),
        ArgDef::new("remove_extra_texts", ArgKind::Bool, "Remove text items and fields that the library footprint does not have. Without it they stay.").default("false"),
        ArgDef::new("reset_text_layers", ArgKind::Bool, "Take the text layers from the library footprint. Left out, false for mode update and true for mode change."),
        ArgDef::new("reset_text_effects", ArgKind::Bool, "Take the text sizes and styles from the library footprint. Left out, false for mode update and true for mode change."),
        ArgDef::new("reset_text_positions", ArgKind::Bool, "Take the text positions from the library footprint. Left out, false for mode update and true for mode change."),
        ArgDef::new("reset_text_content", ArgKind::Bool, "Take the text content from the library footprint. Left out, false for mode update and true for mode change."),
        ArgDef::new("reset_fabrication_attributes", ArgKind::Bool, "Take the fabrication attributes from the library footprint. Left out, false for mode update and true for mode change."),
        ArgDef::new("reset_clearance_overrides", ArgKind::Bool, "The clearance overrides, mask and paste margins and zone connection come from the library. Without it true.").default("true"),
        ArgDef::new("reset_3d_models", ArgKind::Bool, "The 3D models come from the library. Without it true.").default("true"),
    ],
    kicad_actions: &["pcbnew.GlobalEdit.updateFootprints", "pcbnew.GlobalEdit.changeFootprints"],
    run: exchange_footprints,
};

const UNSAVED_NAMED: usize = 5;

fn row(severity: &str, message: String) -> Value {
    json!({ "severity": severity, "message": message })
}

fn exchange_footprints(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let update = args.text("mode") == "update";
    let new_id = match update {
        true => None,
        false => {
            let id = LibId::parse(args.opt_text("footprint").unwrap_or_default());
            if id.library.is_empty() || id.item.is_empty() {
                return Err(CommandError::bad_argument("footprint", "Give the new footprint as library:name."));
            }
            Some(id)
        }
    };
    let flags = ExchangeFlags {
        delete_extra_texts: args.opt_bool("remove_extra_texts").unwrap_or(false),
        reset_text_layers: args.opt_bool("reset_text_layers").unwrap_or(!update),
        reset_text_effects: args.opt_bool("reset_text_effects").unwrap_or(!update),
        reset_text_positions: args.opt_bool("reset_text_positions").unwrap_or(!update),
        reset_text_content: args.opt_bool("reset_text_content").unwrap_or(!update),
        reset_fabrication_attrs: args.opt_bool("reset_fabrication_attributes").unwrap_or(!update),
        reset_clearance_overrides: args.opt_bool("reset_clearance_overrides").unwrap_or(true),
        reset_3d_models: args.opt_bool("reset_3d_models").unwrap_or(true),
    };
    let selection: &[Kiid] = args.opt_ids("selection").unwrap_or_default();
    let pattern = args.opt_text("pattern").unwrap_or_default();
    let specified = LibId::parse(pattern);
    let matched = |footprint: &Footprint| match args.text("match") {
        "all" => true,
        "selected" => selection.contains(&footprint.uuid),
        "reference" => wild_compare_string(pattern, footprint.reference(), false),
        "value" => wild_compare_string(pattern, footprint.value(), false),
        _ => footprint.fpid == specified,
    };
    let design = commit.design();
    let board = design.pcb();
    let max_error = board.design.max_error;
    let mut rows = Vec::new();
    let mut replacements: Vec<(Kiid, Footprint)> = Vec::new();
    let mut unsaved: BTreeSet<String> = BTreeSet::new();
    let matched_any = board.footprints.iter().any(|footprint| matched(footprint));
    let mut left: Vec<Value> = Vec::new();
    match args.text("match") {
        "selected" => {
            for id in selection.iter().filter(|id| !board.footprints.iter().any(|footprint| footprint.uuid == **id)).take(5) {
                left.push(json!({ "what": id, "why": "no footprint has this id", "fix": "pass ids from find {kind: \"part\"}, or match: \"reference\" with a pattern" }));
            }
        }
        "all" => {
            if board.footprints.is_empty() {
                left.push(json!({ "what": "any footprint", "why": "the board has no footprints to exchange", "fix": "place a footprint first" }));
            }
        }
        kind => {
            if !matched_any {
                let why = match kind {
                    "reference" => format!("no footprint reference matches {pattern:?}"),
                    "value" => format!("no footprint value matches {pattern:?}"),
                    _ => format!("no footprint has library id {pattern}"),
                };
                left.push(json!({ "what": pattern, "why": why, "fix": "check the pattern with find {kind: \"part\"}" }));
            }
        }
    }
    for existing in board.footprints.iter().rev().filter(|footprint| matched(footprint)) {
        let target = new_id.clone().unwrap_or_else(|| existing.fpid.clone());
        let reference = existing.reference().to_string();
        let old_id = existing.fpid.format();
        let prefix = match update {
            true => format!("Updated footprint {reference} ({old_id})"),
            false => format!("Changed footprint {reference} from '{old_id}' to '{}'", target.format()),
        };
        let loaded = load_library_footprint(design, &target);
        let source = loaded.as_ref().map_or(&target, |library| &library.fpid);
        if design.has_unsaved_footprint(source) {
            unsaved.insert(source.format());
        }
        let Ok(mut library) = loaded else {
            rows.push(row("error", format!("{prefix}: *** library footprint not found ***")));
            continue;
        };
        fix_up_pads_for_board(&mut library, board);
        let mut updated = !update || footprint_diff(board, existing, &library, max_error, 0, None).unwrap_or(true);
        let exchanged = exchange_footprint(board, existing, library, &flags, &mut updated);
        updated = updated || footprint_diff(board, existing, &exchanged, max_error, 0, None).unwrap_or(false);
        match update && !updated {
            true => rows.push(row("info", format!("{prefix}: (no changes)"))),
            false => rows.push(row("action", format!("{prefix}: OK"))),
        }
        replacements.push((existing.uuid, exchanged));
    }
    for (id, footprint) in replacements {
        commit.modify(DocId::Board, id, |slot| *slot = Item::Board(BoardItem::Footprint(footprint)))?;
    }
    let mut output = json!({ "report": rows });
    if !left.is_empty() {
        output["left"] = json!(left);
    }
    if !unsaved.is_empty() {
        let count = unsaved.len();
        let names = unsaved.into_iter().take(UNSAVED_NAMED).collect::<Vec<_>>().join(", ");
        output["warning"] = json!(format!("Unsaved library edits were not used ({count} edited). Save, then run this again: the board takes footprints from the library file. Edited: {names}"));
    }
    commit.output(output);
    Ok(())
}
