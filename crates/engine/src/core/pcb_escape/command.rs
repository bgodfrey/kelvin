use std::collections::BTreeMap;
use std::time::Instant;

use serde_json::{Value, json};

use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::layer::LayerType;
use crate::pcb::track::BoardTrack;

use super::super::CommandError;
use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::design::{DocId, Item};
use super::super::job::Job;
use super::super::pcb_item::BoardItem;
use super::super::pcb_route::RouterInputs;
use super::chip::{dense, side};
use super::plan::{ChipPlan, Planner, Stuck};
use super::whole::Whole;

const LISTED: usize = 40;

pub(in crate::core) const ESCAPE: CommandDef = CommandDef {
    name: "board.escape",
    effects: &[],
    title: "Escape dense chips",
    description: "Gives every pin of a dense chip (ball grid, QFN, QFP, fine-pitch connector) a way out: a short track on the \
                  chip's side, or a via and a track on another signal layer, to just past the edge of the chip. A pin whose net \
                  has a zone on another layer gets a via to it. All pins of a chip are solved together, in an order that keeps \
                  the nets from crossing outside, and the copper passes the design rules of the board before it is offered. \
                  Pins that copper already leads out of the chip stay as they are. Without chips, every dense chip of the board \
                  is planned, except on a power layer, which takes no tracks. preview is true when not given and writes nothing; preview false adds the copper as one undo step. \
                  The output gives for each chip the pins out, the layers and sizes used, and each stuck pin with its reason; \
                  full names the places that stop more pins with these vias. Example: {\"chips\":[\"U1\"]}, then \
                  {\"chips\":[\"U1\"],\"preview\":false}.",
    args: &[
        ArgDef::new("chips", ArgKind::Texts, "The references of the chips to escape, such as [\"U1\"]. Omit for every dense chip."),
        ArgDef::new("preview", ArgKind::Bool, "Report the plan and write nothing.").default("true"),
    ],
    kicad_actions: &[],
    run: escape,
};

fn chosen(board: &Board, names: &[String]) -> Result<Vec<usize>, CommandError> {
    if names.is_empty() {
        return Ok(dense(board));
    }
    let find = |name: &String| {
        let found = board.footprints.iter().position(|footprint| footprint.reference() == *name);
        found.ok_or_else(|| CommandError::argument("chips", format!("{name:?} is not a footprint of this board")))
    };
    let found = names.iter().map(find).collect::<Result<Vec<_>, _>>()?;
    for &chip in &found {
        let owner = &board.footprints[chip];
        if board.layer_type(side(owner)) == LayerType::Power {
            return Err(CommandError::argument("chips", format!("{} is on {}, a power layer, which takes no tracks", owner.reference(), board.layer_name(side(owner)))));
        }
    }
    Ok(found)
}

fn escape(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let preview = args.bool("preview");
    let design = commit.design();
    let board = design.loaded_board()?;
    let chips = chosen(board, args.texts("chips"))?;
    let project = commit.staged_project();
    let inputs = RouterInputs::of(design, project.as_deref(), None, None);
    let job = commit.run_job_arc();
    let mut planner = Planner::new(board, &inputs, &chips, &job);
    let mut plans = Vec::new();
    let mut took = Vec::new();
    for chip in chips {
        let start = Instant::now();
        if let Some(plan) = planner.plan(chip)? {
            took.push(start.elapsed().as_millis() as u64);
            plans.push(plan);
        }
    }
    drop_harmful(board, &inputs, &mut plans, &job)?;
    let rows: Vec<Value> = plans.iter().zip(took).map(|(plan, took)| row(board, plan, took)).collect();
    if !preview {
        for item in plans.iter().flat_map(ChipPlan::copper) {
            commit.add(DocId::Board, Item::Board(BoardItem::Track(item.clone())))?;
        }
    }
    commit.output(json!({ "preview": preview, "chips": rows }));
    Ok(())
}

fn drop_harmful(board: &Board, inputs: &RouterInputs, plans: &mut [ChipPlan], job: &Job) -> Result<(), CommandError> {
    let ways = plans.iter().flat_map(|plan| &plan.pins).enumerate();
    let planned: Vec<(usize, &BoardTrack)> = ways.flat_map(|(way, pin)| pin.end.iter().flat_map(move |exit| exit.copper.iter().map(move |item| (way, item)))).collect();
    if planned.is_empty() {
        return Ok(());
    }
    let harmful = Whole::of(board, inputs, job)?.harmful(&planned)?;
    for (_, pin) in plans.iter_mut().flat_map(|plan| &mut plan.pins).enumerate().filter(|(way, _)| harmful.contains(way)) {
        pin.end = Err(Stuck::Harmful);
    }
    Ok(())
}

fn row(board: &Board, plan: &ChipPlan, took: u64) -> Value {
    let owner = &board.footprints[plan.footprint];
    let out = plan.pins.iter().filter(|pin| pin.end.is_ok()).count();
    let mut by_layer: BTreeMap<String, usize> = BTreeMap::new();
    for exit in plan.pins.iter().filter_map(|pin| pin.end.as_ref().ok()) {
        *by_layer.entry(if exit.to_plane { "plane".to_string() } else { exit.layer.name() }).or_default() += 1;
    }
    let mut stuck: BTreeMap<Stuck, Vec<String>> = BTreeMap::new();
    for pin in &plan.pins {
        if let (Err(why), ItemRef::Pad { pad, .. }) = (&pin.end, pin.pad) {
            stuck.entry(*why).or_default().push(format!("{} {}", owner.pads[pad as usize].number, board.net_name(pin.net)));
        }
    }
    let millimetres = |size: i32| f64::from(size) / 1e6;
    let stuck: Vec<Value> = stuck.iter().map(|(why, pins)| json!({ "why": why.why(), "count": pins.len(), "pins": pins.iter().take(LISTED).collect::<Vec<_>>() })).collect();
    let mut row = json!({
        "chip": owner.reference(),
        "pins": plan.pins.len(),
        "out": out,
        "by_layer": by_layer,
        "signal_layers": plan.layers.iter().map(|layer| layer.name()).collect::<Vec<_>>(),
        "crossings": plan.crossings,
        "pairs_together": [plan.pairs.0, plan.pairs.1],
        "track_width_mm": millimetres(plan.rules.width),
        "clearance_mm": millimetres(plan.rules.clearance),
        "via_mm": [millimetres(plan.rules.via), millimetres(plan.rules.drill)],
        "stuck": stuck,
        "ms": took,
    });
    if let Some(full) = &plan.full {
        row["full"] = json!({ "pins_behind": full.pins, "places_out": full.room, "note": "with these via places and sizes; another via pattern can hold more" });
    }
    row
}
