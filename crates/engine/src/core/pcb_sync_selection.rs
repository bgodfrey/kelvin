// Port of KiCad 10.0.8 pcbnew/cross-probing.cpp (PCB_EDIT_FRAME::FindItemsFromSyncSelection) and pcbnew/tools/pcb_selection_tool.cpp (doSyncSelection, selectConnections).

use crate::pcb::board::indices;
use crate::core::ReadScope;
use serde_json::{Value as Json, json};

use crate::font::strings::{EscapeContext, escape_string, unescape_string};
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::footprint::Footprint;

use super::args::{ArgDef, ArgKind, Args};
use super::pcb_expand::Selection;
use super::pcb_select::{Candidate, FILTER_DOC, Scope, select_pad_connections};
use super::pcb_item::BoardRef;
use super::queries::QueryDef;
use super::{CommandError, Engine};

pub(super) const SYNC_SELECTION: QueryDef = QueryDef {
    name: "board.sync_selection",
    effects: &[],
    scope: ReadScope::Board,
    title: "Items of a selection sent by the schematic editor",
    description: "Returns the board items that KiCad's SyncSelection and SyncSelectionWithNets select for the list of \
                  the schematic editor: F<reference> a footprint, P<reference>/<pad number> a pad, S<sheet path> the \
                  footprints of a sheet and its sub-sheets, each part written with the escapes of the IPC text. The \
                  items come in the order of the list. With nets, the tracks, vias and copper shapes that connect \
                  the selected pads follow, as in Select Connection.",
    args: &[
        ArgDef::new("spec", ArgKind::Text, "The parts, separated by commas, such as F{comma}R1,PR1/1.").required(),
        ArgDef::new("with_nets", ArgKind::Bool, "True for SyncSelectionWithNets."),
        ArgDef::new("filter", ArgKind::Json, FILTER_DOC),
    ],
    run: sync_selection,
};

fn sheet_of(footprint: &Footprint) -> &str {
    match footprint.path.rfind('/') {
        Some(0) | None => "/",
        Some(end) => &footprint.path[..end],
    }
}

fn sync_selection(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let scope = Scope::new(engine, args, None)?;
    let board = scope.board;
    let entries: Vec<&str> = args.text("spec").split(',').collect();
    let mut found: Vec<(usize, Option<usize>, usize)> = Vec::new();
    for (index, footprint) in board.footprints.iter().enumerate() {
        let sheet = sheet_of(footprint);
        let reference = escape_string(footprint.reference(), EscapeContext::Ipc);
        for (entry_index, entry) in entries.iter().enumerate() {
            let Some(kind) = entry.chars().next() else { continue };
            let data = &entry[kind.len_utf8()..];
            match kind {
                'S' if sheet.starts_with(data) => found.push((entry_index, None, index)),
                'F' if data == reference => found.push((entry_index, None, index)),
                'P' if data.starts_with(&reference) => {
                    let number = unescape_string(data.get(reference.len() + 1..).unwrap_or(""));
                    found.extend(footprint.pads.iter().enumerate().filter(|(_, pad)| pad.number == number).map(|(pad, _)| (entry_index, Some(pad), index)));
                }
                _ => {}
            }
        }
    }
    found.sort_by_key(|(entry, _, _)| *entry);
    let mut selection = Selection::default();
    let mut pads: Vec<ItemRef> = Vec::new();
    for &(_, pad, index) in &found {
        let footprint = &board.footprints[index];
        match pad {
            None => {
                selection.select(&scope, Candidate::Item(BoardRef::Footprint(footprint)));
                pads.extend(indices(&footprint.pads).map(|pad| ItemRef::Pad { footprint: index as u32, pad }));
            }
            Some(pad) => {
                selection.select(&scope, Candidate::Pad(footprint, &footprint.pads[pad]));
                pads.push(ItemRef::Pad { footprint: index as u32, pad: pad as u32 });
            }
        }
    }
    if args.opt_bool("with_nets") == Some(true) {
        select_pad_connections(&scope, &mut selection, pads)?;
    }
    Ok(json!({ "ids": selection.ids }))
}
