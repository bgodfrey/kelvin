// Port of KiCad 10.0.8 pcbnew/specctra_import_export/specctra_import.cpp (PCB_EDIT_FRAME::ImportSpecctraSession).

use std::collections::{HashMap, HashSet};

use serde_json::json;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::net_settings::NetSettings;
use crate::pcb::track::{BoardTrack, UNDEFINED_DRILL_DIAMETER};
use crate::specctra::import::import_specctra_session;

use super::CommandError;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_item::BoardItem;

pub(super) const IMPORT_SPECCTRA_SESSION: CommandDef = CommandDef {
    name: "board.import_specctra_session",
    effects: &[],
    title: "Import Specctra session",
    description: "Imports a routed Specctra session (.ses text) that an autorouter such as Freerouting returned, as \
                  KiCad's File > Import > Specctra Session does: the footprints take the session's positions, sides \
                  and rotations; the board's tracks and vias that are not locked are replaced by the session's wires \
                  and vias. A session item whose layer, padstack or reference the board lacks is skipped. The output \
                  holds the number of skipped items.",
    args: &[ArgDef::new("text", ArgKind::Text, "The session file text.").required()],
    kicad_actions: &["pcbnew.EditorControl.importSpecctraSession"],
    run: import_session,
};

fn import_session(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().loaded_board()?;
    let mut imported = board.clone();
    let project = commit.project().map(|project| &project.file);
    imported.design.max_error = BoardDesignSettings::load(project, &imported).max_error;
    let skipped = import_specctra_session(&mut imported, project, args.text("text")).map_err(crate::core::refused)?;
    let classes = NetSettings::load(project, &imported.legacy);
    for track in &mut imported.tracks {
        let BoardTrack::Via(via) = track else { continue };
        if via.padstack.drill.size.x == UNDEFINED_DRILL_DIAMETER {
            let net = usize::try_from(via.net).ok().and_then(|net| imported.nets.get(net)).map_or("", String::as_str);
            if let Some(drill) = classes.effective_net_class(net).via_drill.value.or(classes.default_net_class.via_drill.value) {
                via.padstack.drill.size = V2::new(drill, drill);
            }
        }
    }

    let kept: HashSet<Kiid> = imported.tracks.iter().map(BoardTrack::uuid).collect();
    let old: HashMap<Kiid, &BoardTrack> = board.tracks.iter().map(|track| (track.uuid(), track)).collect();
    let removed: Vec<Kiid> = board.tracks.iter().map(BoardTrack::uuid).filter(|id| !kept.contains(id)).collect();
    let added: Vec<BoardTrack> = imported.tracks.iter().filter(|track| !old.contains_key(&track.uuid())).cloned().collect();
    let changed: Vec<BoardTrack> = imported.tracks.iter().filter(|track| old.get(&track.uuid()).is_some_and(|before| *before != *track)).cloned().collect();
    let moved: Vec<_> = board.footprints.iter().zip(&imported.footprints).filter(|(before, after)| before != after).map(|(_, after)| crate::pcb::footprint::Footprint::clone(after)).collect();

    for id in removed {
        commit.remove(DocId::Board, id)?;
    }
    for footprint in moved {
        let id = footprint.uuid;
        commit.modify(DocId::Board, id, |item| *item = Item::Board(BoardItem::Footprint(footprint)))?;
    }
    for track in changed {
        let id = track.uuid();
        commit.modify(DocId::Board, id, |item| *item = Item::Board(BoardItem::Track(track)))?;
    }
    for track in added {
        commit.add(DocId::Board, Item::Board(BoardItem::Track(track)))?;
    }
    commit.output(json!({ "skipped": skipped }));
    Ok(())
}
