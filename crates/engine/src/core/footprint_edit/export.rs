// Port of KiCad 10.0.8 PCB_EDIT_FRAME::ExportFootprintsToLibrary (pcbnew/footprint_libraries_utils.cpp) with
// PCB_IO_KICAD_SEXPR::FootprintSave (pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr.cpp). Writing files is the save's
// work: the command opens one library document for each exported footprint.

use crate::kicad11::unplaceable;
use serde_json::json;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::footprint::{Footprint, LibId};
use crate::pcb::text::FieldId;

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::pcb_delete::modify_footprint;
use super::super::pcb_edit::reset_uuids;
use super::super::pcb_item::{BoardItem, move_zone};
use super::super::pcb_transform::{FlipContext, footprint_for_library};
use super::super::CommandError;
use super::library::{check_name, library_dir, make_room, open_new, set_field_text};

pub(in super::super) const EXPORT_FOOTPRINTS: CommandDef = CommandDef {
    name: "board.export_footprints",
    effects: &[],
    title: "Export footprints to a library",
    description: "Adds the footprints of the board to a footprint library, as KiCad's Export Footprints does: each \
                  footprint with a library item name is saved under that name and replaces a footprint of that name, \
                  with the reference REF**, the zones relative to the footprint position, orientation zero, the front \
                  side and no nets; footprints of the same name replace each other in the order of the board. A save \
                  writes the files. With relink the footprints of the board then name the library as their library. \
                  The output lists the names saved.",
    args: &[
        ArgDef::new("library", ArgKind::Text, "The nickname of a footprint library of the library tables.").required(),
        ArgDef::new("relink", ArgKind::Bool, "Update the board footprints to link to the exported footprints.").default("false"),
    ],
    kicad_actions: &["pcbnew.EditorControl.exportFootprints"],
    run: export_footprints,
};

fn export_footprints(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let nickname = args.text("library");
    let dir = library_dir(commit.design(), nickname)?;
    let board = commit.design().pcb();
    if let Some(message) = unplaceable(&board.unread(), "the board footprints to a library") {
        return Err(CommandError::Refused(message));
    }
    if board.footprints.is_empty() {
        return Err(CommandError::Refused("No footprints to export.".to_string()));
    }
    let context = FlipContext::new(board);
    let mut exports: Vec<(Kiid, String, Footprint)> = Vec::new();
    for footprint in &board.footprints {
        let name = footprint.fpid.item.clone();
        if name.is_empty() {
            continue;
        }
        check_name(&name)?;
        let mut item = BoardItem::Footprint(Footprint::clone(footprint));
        reset_uuids(&mut item);
        let BoardItem::Footprint(mut copy) = item else { unreachable!("the item is a footprint") };
        set_field_text(&mut copy, FieldId::Reference, "REF**");
        let origin = V2::new(-copy.pos.x, -copy.pos.y);
        for zone in &mut copy.zones {
            move_zone(zone, origin);
        }
        let mut saved = footprint_for_library(&copy, &context);
        saved.fpid = LibId { library: nickname.to_string(), item: name.clone() };
        exports.push((footprint.uuid, name, saved));
    }
    let relinked: Vec<Kiid> = exports.iter().map(|(id, ..)| *id).collect();
    let mut last: Vec<(String, Footprint)> = Vec::new();
    for (_, name, saved) in exports {
        match last.iter_mut().find(|(held, _)| *held == name) {
            Some((_, held)) => *held = saved,
            None => last.push((name, saved)),
        }
    }
    let names: Vec<String> = last.iter().map(|(name, _)| name.clone()).collect();
    for (name, saved) in last {
        make_room(commit, nickname, &dir, &name, true, None)?;
        open_new(commit, nickname, &dir, &name, saved)?;
    }
    if args.bool("relink") {
        for id in relinked {
            modify_footprint(commit, id, |footprint| {
                footprint.fpid.library = nickname.to_string();
            })?;
        }
    }
    commit.output(json!({ "library": nickname, "footprints": names }));
    Ok(())
}
