// Port of KiCad 10.0.8 pcbnew/graphics_cleaner.cpp (CleanupBoard and mergePads of the footprint editor) with the options of pcbnew/dialogs/dialog_cleanup_graphics.cpp.

use serde_json::json;

use crate::kiid::Kiid;
use crate::pcb::drc::item_props::map_pad_numbers_to_net_tie_groups;
use crate::pcb::item::Drawing;
use crate::pcb::shape::Shape;

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::pcb_cleanup_graphics::{Options, clean_shapes};
use super::super::CommandError;
use super::pad_edit::{max_error, recombine};
use super::{footprint_document, modify_footprint};

const MERGE_PAD: &str = "Merge overlapping shapes into pad";

pub(in super::super) const CLEANUP_GRAPHICS: CommandDef = CommandDef {
    name: "footprint.cleanup_graphics",
    effects: &[],
    title: "Cleanup graphics of a footprint",
    description: "Cleans up the graphic shapes of a library footprint as KiCad's Cleanup Graphics dialog of the footprint editor does. \
                  delete_redundant removes shapes of no size and the second of two shapes that are the same; merge_rects turns four \
                  lines that form a rectangle into one rectangle; merge_pads regroups the shapes that overlap a pad into the pad, \
                  except for the pads of a net tie pad group. With dry_run nothing changes and the output lists what the cleanup \
                  would do. The output holds the report: a row for each change with its message and the uuids of its items.",
    args: &[
        ArgDef::new("document", ArgKind::Text, "The footprint document, as Nickname:Name.").required(),
        ArgDef::new("merge_rects", ArgKind::Bool, "Merge lines into rectangles.").default("false"),
        ArgDef::new("delete_redundant", ArgKind::Bool, "Delete shapes of no size and duplicated shapes.").default("false"),
        ArgDef::new("merge_pads", ArgKind::Bool, "Merge overlapping graphics into pads.").default("false"),
        ArgDef::new("dry_run", ArgKind::Bool, "Report the changes and make none.").default("false"),
    ],
    kicad_actions: &["pcbnew.GlobalEdit.cleanupGraphics"],
    run: cleanup_graphics,
};

fn cleanup_graphics(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = footprint_document(commit.design(), args.text("document"))?;
    let error = max_error(commit, doc);
    let dry_run = args.bool("dry_run");
    let mut working = commit.design().footprint(doc).clone();
    let shapes: Vec<Shape> = working.drawings.iter().filter_map(|drawing| if let Drawing::Shape(shape) = drawing { Some(shape.clone()) } else { None }).collect();
    let options = Options { merge_rects: args.bool("merge_rects"), delete_redundant: args.bool("delete_redundant"), fix_board_outlines: false, dry_run };
    let cleaned = clean_shapes(shapes, &options, error, 0);
    let mut rows = cleaned.rows;
    if !dry_run {
        for drawing in &mut working.drawings {
            let Drawing::Shape(shape) = drawing else { continue };
            if let Some(changed) = cleaned.shapes.iter().find(|changed| changed.uuid == shape.uuid) {
                shape.base = changed.base.clone();
            }
        }
        working.drawings.retain(|drawing| !matches!(drawing, Drawing::Shape(shape) if cleaned.removed.contains(&shape.uuid)));
        working.drawings.extend(cleaned.added.into_iter().map(Drawing::Shape));
    }
    if args.bool("merge_pads") {
        let net_ties = map_pad_numbers_to_net_tie_groups(&working);
        for index in 0..working.pads.len() {
            if net_ties.get(&working.pads[index].number).is_some_and(|group| *group >= 0) {
                continue;
            }
            let pad = working.pads[index].uuid;
            let merged = recombine(&mut working, index, error, dry_run);
            if !merged.is_empty() {
                let items: Vec<&Kiid> = merged.iter().chain(std::iter::once(&pad)).collect();
                rows.push(json!({ "severity": "action", "message": MERGE_PAD, "items": items }));
            }
        }
    }
    if !dry_run {
        modify_footprint(commit, doc, |footprint| {
            *footprint = working;
            Ok(())
        })?;
    }
    commit.output(json!({ "report": rows }));
    Ok(())
}
