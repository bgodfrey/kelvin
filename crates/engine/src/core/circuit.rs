use crate::core::ReadScope;
use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Value, json};

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::item_bbox::footprint_bbox;
use crate::pcb::footprint::Footprint;
use crate::pcb::track::BoardTrack;
use crate::sch::common::KiidPath;
use crate::sch::screen::SchItem;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId};
use super::queries::QueryDef;
use super::sch_clipboard::{Anchor, PasteMode, copy_text, current_sheet, paste};
use super::circuit_routing::{clusters, connection_changes, connection_words, pin_nets, track_net};
use super::{CommandError, Engine, design_block, pcb_clipboard, pcb_item, sch_create, sync};

const BESIDE_BOARD: i32 = 10_000_000;

pub(super) const CIRCUIT_COPY: QueryDef = QueryDef {
    name: "circuit.copy",
    effects: &[],
    scope: ReadScope::Both,
    title: "Copy a circuit with its layout",
    description: "Copies schematic items of one sheet together with the board layout of their symbols, for circuit.paste \
                  in another project. The board part holds the footprints of the copied symbols and each connected \
                  run of tracks and vias that reaches pads of those footprints and no pad of another footprint. The \
                  answer holds `schematic` and `board` (clipboard texts), the copied references, the counts, and \
                  `left_out`: the tracks and vias of runs that also reach other parts. Zones are not copied.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "Schematic items of one sheet: the symbols, wires and labels of the circuit.").required(),
        ArgDef::new("page", ArgKind::Text, "The page number, or a sheet path such as /uuid/uuid, when several sheets show the document. Left out, the first of them in the hierarchy."),
    ],
    run: circuit_copy,
};

pub(super) const CIRCUIT_PASTE: CommandDef = CommandDef {
    name: "circuit.paste",
    effects: &[],
    title: "Paste a circuit with its layout",
    description: "Pastes what circuit.copy returned into this project as one step: the schematic items onto a sheet with \
                  new unique references, the footprints at the same places relative to each other and linked to the new \
                  symbols, then Update PCB from Schematic with the given options so that the footprints take the \
                  references, fields and nets of the new symbols, then each run of tracks and vias on the net that the \
                  pads it reaches now have. A run whose pads now have different nets is left out, so that it shorts \
                  nothing. The paste is refused while the board waits for updates from its schematic under those options. A footprint keeps its own geometry and library id. The output names the new references, \
                  the counts, the update report, and in connections and connection_summary the pins already on the board whose connections \
                  change, because KiCad's wire cleanup merged pasted wires with the wires of the sheet; Undo takes the paste back.",
    args: &[
        ArgDef::new("document", ArgKind::Text, "The schematic document, as summary names it; leave it out when the design has one."),
        ArgDef::new("page", ArgKind::Text, "The page number, or a sheet path such as /uuid/uuid, when several sheets show the document. Left out, the first of them in the hierarchy."),
        ArgDef::new("schematic", ArgKind::Text, "The schematic text of circuit.copy.").required(),
        ArgDef::new("board", ArgKind::Text, "The board text of circuit.copy; empty when the circuit has no layout.").default("\"\""),
        ArgDef::new("at", ArgKind::Point, "Where the top-left item of the schematic part lands, in nanometres. Left out, the items keep their copied positions."),
        ArgDef::new("board_at", ArgKind::Point, "Where the top-left corner of the layout lands, in nanometres; left out, beside the board."),
        ArgDef::new("options", ArgKind::Json, "An object of board.update_from_schematic options, such as {\"delete_extra_footprints\":false,\"replace_footprints\":true}. It takes relink_footprints, replace_footprints, delete_extra_footprints, override_locks, update_fields, remove_extra_fields, transfer_groups and dry_run (true skips the update, so the pasted footprints get no nets and no track is kept). Other names are refused. Left out, {}, KiCad's defaults.").default("{}"),
    ],
    kicad_actions: &[],
    run: circuit_paste,
};

fn footprint_box(board: &Board, index: usize) -> Option<Box2I> {
    footprint_bbox(board, &board.footprints[index], false)
}

fn symbol_ids(engine: &Engine, ids: &[Kiid]) -> (HashSet<Kiid>, HashMap<Kiid, Kiid>) {
    let design = engine.design();
    let picked: HashSet<Kiid> = design
        .schematic()
        .screens
        .iter()
        .flat_map(|screen| &screen.screen.items)
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) if ids.contains(&symbol.uuid) => Some(symbol.uuid),
            _ => None,
        })
        .collect();
    let components = sync::schematic_netlist(design, engine.project.as_ref()).map(|netlist| netlist.components).unwrap_or_default();
    let mut units = HashMap::new();
    for component in &components {
        if let Some(&copied) = component.kiids.iter().find(|kiid| picked.contains(kiid)) {
            units.extend(component.kiids.iter().filter(|kiid| !picked.contains(kiid)).map(|&other| (other, copied)));
        }
    }
    (picked, units)
}

fn circuit_copy(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    if design.schematic.is_none() {
        return Err(CommandError::Refused("the project has no schematic".to_string()));
    }
    let ids = args.ids("ids");
    let (_, _, schematic) = copy_text(design, ids, args.opt_text("page"))?;
    let (symbols, units) = symbol_ids(engine, ids);
    let Some((_, board)) = design.board.as_ref() else {
        return Ok(json!({ "schematic": schematic, "board": "", "references": [], "footprints": 0, "tracks": 0, "left_out": 0 }));
    };
    let linked: Vec<usize> = (0..board.footprints.len())
        .filter(|&index| KiidPath::parse(&board.footprints[index].path).0.last().is_some_and(|uuid| symbols.contains(uuid) || units.contains_key(uuid)))
        .collect();
    let nets: HashSet<i32> = linked.iter().flat_map(|&index| board.footprints[index].pads.iter().map(|pad| pad.net)).filter(|&net| net > 0).collect();
    let candidates: Vec<BoardTrack> = board.tracks.iter().filter(|track| nets.contains(&track_net(track))).cloned().collect();
    let footprints: Vec<&Footprint> = board.footprints.iter().map(|footprint| &**footprint).collect();
    let copied = |cluster: &super::circuit_routing::Cluster| !cluster.pads.is_empty() && cluster.pads.iter().all(|(footprint, _)| linked.contains(footprint));
    let runs = clusters(&candidates, &footprints, board.design.max_error);
    let routed: Vec<Kiid> = runs.iter().filter(|cluster| copied(cluster)).flat_map(|cluster| cluster.tracks.iter().map(|&index| candidates[index].uuid())).collect();
    let left_out: usize = runs.iter().filter(|cluster| !copied(cluster) && cluster.pads.iter().any(|(footprint, _)| linked.contains(footprint))).map(|cluster| cluster.tracks.len()).sum();
    let mut board_ids: Vec<Kiid> = linked.iter().map(|&index| board.footprints[index].uuid).collect();
    board_ids.extend(&routed);
    let mut board_text = if board_ids.is_empty() { String::new() } else { pcb_clipboard::copy(design, &board_ids, None)? };
    for &index in &linked {
        if let Some(copied) = KiidPath::parse(&board.footprints[index].path).0.last().and_then(|uuid| units.get(uuid)) {
            let path = &board.footprints[index].path;
            let relinked = format!("{}{copied}", &path[..path.rfind('/').map_or(0, |at| at + 1)]);
            board_text = board_text.replace(&format!("(path \"{path}\")"), &format!("(path \"{relinked}\")"));
        }
    }
    let references: Vec<&str> = linked.iter().map(|&index| board.footprints[index].reference()).collect();
    Ok(json!({ "schematic": schematic, "board": board_text, "references": references, "footprints": linked.len(), "tracks": routed.len(), "left_out": left_out }))
}

fn layout_corner(clip: &Board) -> V2 {
    let mut corner: Option<Box2I> = None;
    for index in 0..clip.footprints.len() {
        if let Some(bbox) = footprint_box(clip, index) {
            corner.get_or_insert(bbox).merge(&bbox);
        }
    }
    corner.map_or(V2::ZERO, |bbox| bbox.position())
}

fn beside_board(design: &Design) -> V2 {
    let board = design.pcb();
    let mut right: Option<Box2I> = None;
    for index in 0..board.footprints.len() {
        if let Some(bbox) = footprint_box(board, index) {
            right.get_or_insert(bbox).merge(&bbox);
        }
    }
    right.map_or(V2::ZERO, |bbox| V2::new(bbox.right() + BESIDE_BOARD, bbox.top()))
}

fn new_paths(commit: &Commit, renamed: &BTreeMap<Kiid, Kiid>) -> Result<HashMap<Kiid, (String, String)>, CommandError> {
    let netlist = sync::schematic_netlist(commit.design(), commit.project())?;
    let mut paths = HashMap::new();
    for (&old, &new) in renamed {
        if let Some(component) = netlist.components.iter().find(|component| component.kiids.contains(&new)) {
            let mut path = component.path.clone();
            path.0.push(new);
            paths.insert(old, (path.as_string(), component.reference.clone()));
        }
    }
    Ok(paths)
}

fn circuit_paste(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    if commit.design().board.is_none() {
        return Err(CommandError::Refused("the project has no board".to_string()));
    }
    let options = args.json("options").clone();
    if !options.is_object() {
        return Err(CommandError::bad_argument("options", "is not an object of board.update_from_schematic options"));
    }
    let pending = sync::pending_updates(commit.design(), commit.project(), &options)?;
    if pending > 0 {
        return Err(CommandError::Refused(format!(
            "the board waits for {pending} updates from its schematic; run board.update_from_schematic first, so that the paste changes only the pasted circuit"
        )));
    }
    let pins_before = pin_nets(commit.design().pcb());
    let doc = super::args::schematic_document_for_commit(commit, args)?;
    let current = current_sheet(commit.design(), doc, args.opt_text("page"))?;
    let at = args.opt_point("at").map(|at| sch_create::point_iu("at", at)).transpose()?;
    let renamed = paste(commit, doc, &current, args.text("schematic"), Some(PasteMode::Unique), true, at.map(|at| (at, Anchor::TopLeft)))?;
    super::sch_wire::push_hook(commit)?;
    let paths = new_paths(commit, &renamed)?;
    let mut clip = match args.text("board") {
        "" => Board::default(),
        text => pcb_clipboard::parse(text).ok_or_else(|| CommandError::bad_argument("board", "is not a board clipboard text"))?,
    };
    let target = match args.opt_point("board_at") {
        Some([x, y]) => commit.design().offset(DocId::Board, x, y)?,
        None => beside_board(commit.design()),
    };
    let delta = target - layout_corner(&clip);
    let mut linked_paths = Vec::new();
    let mut footprints = std::mem::take(&mut clip.footprints);
    footprints.retain(|footprint| KiidPath::parse(&footprint.path).0.last().and_then(|old| paths.get(old)).is_some());
    let max_error = commit.design().pcb().design.max_error;
    let runs: Vec<(Vec<usize>, Vec<(usize, String)>)> = {
        let held: Vec<&Footprint> = footprints.iter().map(|footprint| &**footprint).collect();
        clusters(&clip.tracks, &held, max_error)
            .into_iter()
            .map(|cluster| (cluster.tracks, cluster.pads.into_iter().map(|(footprint, pad)| (footprint, held[footprint].pads[pad].number.clone())).collect()))
            .collect()
    };
    for footprint in &mut footprints {
        let footprint = &mut **footprint;
        let old = *KiidPath::parse(&footprint.path).0.last().expect("kept footprints have a path");
        let (path, _) = &paths[&old];
        for pad in &mut footprint.pads {
            pad.net = 0;
        }
        footprint.path.clone_from(path);
        linked_paths.push(path.clone());
    }
    let parts = Board { footprints, tracks: Default::default(), drawings: Default::default(), zones: Default::default(), groups: Vec::new(), generators: Vec::new(), points: Vec::new(), ..clip.clone() };
    for mut item in design_block::appended_items(commit, &parts)? {
        pcb_item::move_item(&mut item, delta);
        commit.add(DocId::Board, super::design::Item::Board(item))?;
    }
    let update = Args::parse(sync::UPDATE_FROM_SCHEMATIC.args, &options)?;
    (sync::UPDATE_FROM_SCHEMATIC.run)(commit, &update)?;
    let report = commit.take_output();
    let board = commit.design().pcb();
    let net_now = |footprint: usize, number: &str| -> Option<String> {
        let pad = board.footprints.iter().find(|placed| placed.path == linked_paths[footprint])?.pads.iter().find(|pad| pad.number == number)?;
        board.nets.get(usize::try_from(pad.net).ok()?).filter(|_| pad.net > 0).cloned()
    };
    let mut nets = vec![String::new()];
    let mut kept = Vec::new();
    let mut shorted = 0;
    for (members, pads) in runs {
        let mut names: Vec<Option<String>> = pads.iter().map(|(footprint, number)| net_now(*footprint, number)).collect();
        names.sort();
        names.dedup();
        match names.as_slice() {
            [Some(name)] => {
                nets.push(name.clone());
                let net = i32::try_from(nets.len() - 1).expect("net count fits");
                kept.extend(members.into_iter().map(|index| {
                    let mut track = clip.tracks[index].clone();
                    match &mut track {
                        BoardTrack::Track(track) => track.net = net,
                        BoardTrack::Via(via) => via.net = net,
                    }
                    track
                }));
            }
            _ => shorted += members.len(),
        }
    }
    let routing = Board { nets, tracks: kept.into(), footprints: Vec::new(), drawings: Default::default(), zones: Default::default(), groups: Vec::new(), generators: Vec::new(), points: Vec::new(), ..clip };
    let mut tracks = 0;
    for mut item in design_block::appended_items(commit, &routing)? {
        pcb_item::move_item(&mut item, delta);
        commit.add(DocId::Board, super::design::Item::Board(item))?;
        tracks += 1;
    }
    let references: Vec<String> = linked_paths.iter().filter_map(|path| paths.values().find(|(found, _)| found == path).map(|(_, reference)| reference.clone())).collect();
    let connections = connection_changes(&pins_before, &pin_nets(commit.design().pcb()));
    let connection_summary = connection_words(&connections);
    commit.output(json!({ "symbols": paths.len(), "footprints": references.len(), "tracks": tracks, "left_out": shorted, "references": references, "connections": connections, "connection_summary": connection_summary, "update": report }));
    Ok(())
}
