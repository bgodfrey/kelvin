// Port of KiCad 10.0.8 pcbnew/footprint_libraries_utils.cpp (FOOTPRINT_EDIT_FRAME::SaveFootprintToBoard).

use std::collections::HashMap;

use serde_json::json;

use crate::kiid::Kiid;
use crate::pcb::footprint::Footprint;

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::design::{DocId, Item};
use super::super::pcb_edit::remap_uuids;
use super::super::pcb_item::{BoardItem, move_item};
use super::super::pcb_style::{apply_default_settings, style_flags};
use super::super::sync::exchange::{ExchangeFlags, exchange_footprint};
use super::super::CommandError;
use super::footprint_document;

pub(in super::super) const SAVE_TO_BOARD: CommandDef = CommandDef {
    name: "footprint.save_to_board",
    effects: &[],
    title: "Insert footprint into PCB",
    description: "Puts the footprint of the footprint editor into the board, as Insert Footprint into PCB does. With \
                  add_new (the default) the board gets a new footprint at the origin with new ids and the output has its id \
                  as footprint. Without it, the footprint that the editor loaded from the board (footprint.load_from_board) \
                  is replaced by the edited one, keeping its position, orientation, reference, value, connections and \
                  properties (the Update Footprint command of the editor), and the command refuses when the board no longer \
                  holds that footprint. The pads of the editor have no nets, so they take them from the footprint they \
                  replace. KiCad keeps the board's ids for the children of an inserted copy of a footprint loaded from the \
                  board; the board holds an id once, so an inserted footprint always has new ids.",
    args: &[
        ArgDef::new("document", ArgKind::Text, "The footprint document, as Nickname:Name.").required(),
        ArgDef::new("add_new", ArgKind::Bool, "Insert a new footprint instead of updating the one the editor loaded.").default("true"),
    ],
    kicad_actions: &["pcbnew.ModuleEditor.saveFootprintToBoard"],
    run: save_to_board,
};

fn board_ids(footprint: &Footprint, links: &[(Kiid, Kiid)]) -> HashMap<Kiid, Kiid> {
    let editor: Vec<Kiid> = crate::core::pcb_item::ids(crate::core::pcb_item::BoardRef::Footprint(footprint));
    links.iter().filter(|(_, held)| editor.contains(held)).map(|(board, held)| (*held, *board)).collect()
}

fn save_to_board(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = footprint_document(commit.design(), args.text("document"))?;
    if commit.design().board.is_none() {
        return Err(CommandError::Refused("No board currently open.".to_string()));
    }
    let add_new = args.opt_bool("add_new").unwrap_or(true);
    let editor = commit.design().footprint(doc).clone();
    let origin = commit.design().library_footprint(doc).board_origin.clone();
    let source = origin.as_ref().and_then(|origin| commit.design().pcb().footprints.iter().find(|candidate| candidate.uuid == origin.footprint)).cloned();
    if !add_new && source.is_none() {
        return Err(CommandError::Refused("Unable to find the footprint on the main board.\nCannot save.".to_string()));
    }
    let mut item = BoardItem::Footprint(editor);
    let kept = match (&source, &origin, add_new) {
        (Some(_), Some(origin), false) => {
            let BoardItem::Footprint(footprint) = &item else { unreachable!("the item is a footprint") };
            board_ids(footprint, &origin.uuids)
        }
        _ => HashMap::new(),
    };
    remap_uuids(&mut item, &mut |id| kept.get(&id).copied().unwrap_or_else(Kiid::random));
    let BoardItem::Footprint(footprint) = &mut item else { unreachable!("the item is a footprint") };
    for pad in &mut footprint.pads {
        pad.net = 0;
    }
    apply_default_settings(footprint, commit.design().pcb(), commit.project(), style_flags(commit.project()));
    match source.filter(|_| !add_new) {
        Some(existing) => {
            let BoardItem::Footprint(new) = item else { unreachable!("the item is a footprint") };
            let mut updated = false;
            let exchanged = exchange_footprint(commit.design().pcb(), &existing, new, &ExchangeFlags::ALL, &mut updated);
            commit.modify(DocId::Board, existing.uuid, |slot| *slot = Item::Board(BoardItem::Footprint(exchanged)))?;
            commit.output(json!({ "footprint": existing.uuid }));
        }
        None => {
            let delta = -footprint.pos;
            move_item(&mut item, delta);
            let BoardItem::Footprint(placed) = &item else { unreachable!("the item is a footprint") };
            let id = placed.uuid;
            commit.add(DocId::Board, Item::Board(item))?;
            commit.output(json!({ "footprint": id }));
        }
    }
    Ok(())
}
