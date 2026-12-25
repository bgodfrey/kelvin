// Port of KiCad 10.0.8 pcbnew/autorouter/autoplace_tool.cpp (autoplace, autoplaceSelected, autoplaceOffboard) as a command.

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_bbox::board_edges_bbox;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::expr::item::{ItemId, pad_principal_layer};
use crate::pcb::pad::Pad;
use crate::project::Project;

use super::ar_autoplacer::{ArAutoplacer, ArResult, AutoplaceHooks, Placement};
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::Design;
use super::pcb_delete::modify_footprint;
use super::pcb_item::move_footprint;
use super::pcb_via_drc::with_drc_engine;
use super::{CommandError, Engine};

const OVERRIDE_LOCKS: ArgDef = ArgDef::new("override_locks", ArgKind::Bool, "Move locked footprints too.").default("false");

pub(super) const AUTOPLACE_SELECTED: CommandDef = CommandDef {
    name: "board.autoplace_selected",
    effects: &[],
    title: "Place selected footprints",
    description: "Places the selected footprints automatically on the free area of the board, as KiCad's Place Selected                   Footprints does: a 1 mm grid of cells inside the board edges, the footprints that stay in place                   filled in as obstacles, then the footprint with the most ratsnest edges first (the largest area                   first among equals) goes to the grid position of least cost, the cost being the ratsnest length                   with a penalty for slopes plus the keep-out cost of the cells under it. Locked footprints are not                   moved unless override_locks. The hooks of the engine (`Engine::set_autoplace_hooks`) give the caller the progress and a cancel flag, and each footprint that moved while the command runs. When the progress reporter is cancelled, the command stops after the footprint in hand, changes nothing and reports `cancelled`. The board edges must be defined on Edge.Cuts. Footprints of equal                   weight keep their order on the board, where KiCad's sort is unstable.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "The footprints to place.").required(), OVERRIDE_LOCKS],
    kicad_actions: &["pcbnew.Autoplacer.autoplaceSelected"],
    run: autoplace_selected,
};

pub(super) const AUTOPLACE_OFFBOARD: CommandDef = CommandDef {
    name: "board.autoplace_offboard",
    effects: &[],
    title: "Place off-board footprints",
    description: "Places the footprints whose position lies outside the board outline automatically on the board, as                   KiCad's Place Off-Board Footprints does. See board.autoplace_selected for the method.",
    args: &[OVERRIDE_LOCKS],
    kicad_actions: &["pcbnew.Autoplacer.autoplaceOffboard"],
    run: autoplace_offboard,
};

fn pad_clearances(design: &Design, project: Option<&Project>, board: &Board) -> Vec<Vec<i32>> {
    with_drc_engine(board.clone(), project, &design.rules_source(), |expr, engine| {
        let clearance = |footprint: usize, pad: usize, shape: &Pad| {
            engine.cached_own_clearance(expr, ItemId::Pad { footprint: footprint as u32, pad: pad as u32 }, pad_principal_layer(shape))
        };
        let footprints = expr.board.footprints.iter().enumerate();
        footprints.map(|(footprint, item)| item.pads.iter().enumerate().map(|(pad, shape)| clearance(footprint, pad, shape)).collect()).collect()
    })
}

pub struct AutoplaceJob {
    placer: ArAutoplacer,
    chosen: Vec<Kiid>,
}

pub enum AutoplaceOutcome {
    Placed(Vec<Placement>),
    Cancelled,
}

impl AutoplaceJob {
    pub fn run(mut self, hooks: AutoplaceHooks) -> Result<AutoplaceOutcome, CommandError> {
        self.placer.set_hooks(hooks);
        let (result, placements) = self.placer.autoplace_footprints(&self.chosen);
        match result {
            ArResult::Failure => Err(CommandError::Refused("The autoplacer could not build its placement matrix.".to_string())),
            ArResult::Cancelled => Ok(AutoplaceOutcome::Cancelled),
            ArResult::Completed => Ok(AutoplaceOutcome::Placed(placements)),
        }
    }
}

fn chosen_selected(board: &Board, ids: &[Kiid]) -> Vec<Kiid> {
    let mut chosen: Vec<Kiid> = Vec::new();
    for &id in ids {
        if board.footprints.iter().any(|footprint| footprint.uuid == id) && !chosen.contains(&id) {
            chosen.push(id);
        }
    }
    chosen
}

fn chosen_offboard(board: &Board) -> Vec<Kiid> {
    let (_, shape) = board_polygon_outlines(board, true);
    board.footprints.iter().filter(|footprint| !shape.contains(footprint.pos, -1, 0, false)).map(|footprint| footprint.uuid).collect()
}

fn prepare(design: &Design, project: Option<&Project>, mut chosen: Vec<Kiid>, override_locks: bool) -> Result<AutoplaceJob, CommandError> {
    let board = design.pcb();
    let bbox = board_edges_bbox(board);
    if bbox.width() == 0 || bbox.height() == 0 {
        return Err(CommandError::Refused("Board edges must be defined on the Edge.Cuts layer.".to_string()));
    }
    if !override_locks {
        chosen.retain(|id| board.footprints.iter().any(|footprint| footprint.uuid == *id && !footprint.locked));
    }
    let clearances = pad_clearances(design, project, board);
    Ok(AutoplaceJob { placer: ArAutoplacer::new(board, clearances), chosen })
}

impl Engine {
    pub fn autoplace_job(&self, selected: Option<&[Kiid]>, override_locks: bool) -> Result<AutoplaceJob, CommandError> {
        let board = self.design.pcb();
        let chosen = match selected {
            Some(ids) => chosen_selected(board, ids),
            None => chosen_offboard(board),
        };
        prepare(&self.design, self.project.as_ref(), chosen, override_locks)
    }
}

fn autoplace_selected(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let chosen = chosen_selected(commit.design().pcb(), args.ids("ids"));
    autoplace(commit, chosen, args.bool("override_locks"))
}

fn autoplace_offboard(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let chosen = chosen_offboard(commit.design().pcb());
    autoplace(commit, chosen, args.bool("override_locks"))
}

fn autoplace(commit: &mut Commit, chosen: Vec<Kiid>, override_locks: bool) -> Result<(), CommandError> {
    let job = prepare(commit.design(), commit.project(), chosen, override_locks)?;
    match job.run(commit.autoplace_hooks().clone())? {
        AutoplaceOutcome::Cancelled => {
            commit.output(serde_json::json!({ "placed": [], "cancelled": true }));
            Ok(())
        }
        AutoplaceOutcome::Placed(placements) => move_placed(commit, &placements),
    }
}

fn move_placed(commit: &mut Commit, placements: &[Placement]) -> Result<(), CommandError> {
    for placement in placements {
        modify_footprint(commit, placement.footprint, |footprint| {
            let delta = placement.position - footprint.pos;
            move_footprint(footprint, delta);
        })?;
    }
    commit.output(serde_json::json!({ "placed": placements.iter().map(|placement| placement.footprint.to_string()).collect::<Vec<_>>() }));
    Ok(())
}

pub(super) const PLACE_FOOTPRINTS: CommandDef = CommandDef {
    name: "board.place_footprints",
    effects: &[],
    title: "Move footprints to the autoplacer's positions",
    description: "Moves footprints to given positions in one undo step, as the end of KiCad's Place Selected Footprints does with the positions that the autoplacer found. The app runs the autoplacer on its own copy of the board while the window stays alive and then sends the positions here.",
    args: &[ArgDef::new("placements", ArgKind::Json, "A list of objects with id (a footprint id) and at ([x, y] in nanometres).").required()],
    kicad_actions: &[],
    run: place_footprints,
};

fn place_footprints(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let list = args.json("placements").as_array().ok_or_else(|| CommandError::argument("placements", "a list is expected".to_string()))?;
    let mut placements = Vec::new();
    for entry in list {
        let id = entry["id"].as_str().and_then(Kiid::parse).ok_or_else(|| CommandError::argument("placements", "each entry names a footprint id, for example {\"id\": \"<footprint id>\", \"at\": [x, y]}; a reference such as U1 is not an id".to_string()))?;
        let at = (entry["at"][0].as_i64(), entry["at"][1].as_i64());
        let (Some(x), Some(y)) = at else { return Err(CommandError::argument("placements", "each entry has a position [x, y]".to_string())) };
        let position = super::pcb_draw::checked_point("placements", [x, y])?;
        placements.push(Placement { footprint: id, position });
    }
    let board = commit.design().pcb();
    let mut seen: Vec<Kiid> = Vec::new();
    for placement in &placements {
        if seen.contains(&placement.footprint) {
            return Err(CommandError::argument("placements", format!("{} appears more than once", placement.footprint)));
        }
        seen.push(placement.footprint);
        let Some(footprint) = board.footprints.iter().find(|footprint| footprint.uuid == placement.footprint) else {
            return Err(CommandError::argument("placements", format!("{} is not a footprint on this board", placement.footprint)));
        };
        if footprint.locked {
            return Err(CommandError::argument("placements", format!("{} is locked and was not moved", footprint.reference())));
        }
    }
    move_placed(commit, &placements)
}
