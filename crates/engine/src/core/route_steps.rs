// Port of KiCad 10.0.8 pcbnew/router/router_tool.cpp (the events of ROUTER_TOOL::MainLoop and performRouting,
// onLayerCommand, onViaCommand, handlePnSCornerModeChange, the track and via size menu, and CustomTrackWidthDialog)
// as the steps of a routing session.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use serde::Serialize;

use crate::geom::direction45::CornerMode;
use crate::pcb::board::Board;
use crate::pcb::layer::PcbLayerId;
use crate::project::layer_pairs::{LayerPair, LayerPairSettings};
use crate::router::part_dragger::Blocked;
use crate::router::pns_kicad_iface::{DiffPairSize, SizeChoice};
use crate::router::pns_routing_settings::{PnsMode, RoutingSettings};
use crate::router::pns_via::ViaType;
use crate::router::router_tool::{GhostEffort, LayerEvent, RoutePatience, RoutePointer, RouterTool};

use super::args::{ArgDef, ArgKind, Args};
use super::pcb_route::{copper_layer, mode, net, point, refusal, size, RouterInputs, Warm};
use super::{Applied, CommandError};

pub struct StepDef {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub args: &'static [ArgDef],
    pub kicad_actions: &'static [&'static str],
    pub(super) run: fn(&mut RouterTool, &Board, &Args) -> Result<Option<String>, CommandError>,
}

#[derive(Default)]
pub(super) struct RouteSession {
    pub(super) tool: Option<RouterTool>,
    pub(super) lent: Option<Receiver<RouteLoan>>,
    pub(super) size_choice: Option<SizeChoice>,
    pub(super) layer_pairs: Option<LayerPairSettings>,
    pub(super) settings: Option<RoutingSettings>,
    pub(super) ratsnest_blocked: bool,
    warm: Option<Warm>,
    pub(super) lent_settings: Option<RoutingSettings>,
    pub(super) generation: u64,
    pub(super) inputs: Option<RouterInputs>,
    tracks: Option<usize>,
    patience: Option<RoutePatience>,
}

impl std::fmt::Debug for RouteSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RouteSession").field("tool", &self.tool.is_some()).field("size_choice", &self.size_choice).field("layer_pairs", &self.layer_pairs).finish()
    }
}

pub(super) enum Make {
    Warm(Warm),
    Build(RouterInputs),
}

impl Make {
    pub(super) fn tool(self, board: &Board) -> Result<RouterTool, CommandError> {
        match self {
            Make::Warm(warm) => warm.tool(),
            Make::Build(inputs) => inputs.build(board),
        }
    }
}

pub struct RouteLoan {
    tool: Option<RouterTool>,
    make: Option<Make>,
    settings: Option<RoutingSettings>,
    board: Arc<Board>,
    ran: Result<Option<String>, CommandError>,
    back: Sender<RouteLoan>,
}

impl RouteLoan {
    pub fn run(&mut self, name: &str, args: &serde_json::Value) {
        if self.ran.is_err() {
            return;
        }
        if let Some(make) = self.make.take() {
            match make.tool(&self.board) {
                Ok(tool) => self.tool = Some(tool),
                Err(error) => {
                    self.ran = Err(error);
                    return;
                }
            }
        }
        let Some(tool) = self.tool.as_mut() else { return };
        if let Some(settings) = self.settings.take() {
            tool.change_settings(|current| *current = settings);
        }
        let ran = find_route_step(name)
            .ok_or_else(|| CommandError::UnknownCommand(name.to_string()))
            .and_then(|def| Ok((def, Args::parse(def.args, args)?)))
            .and_then(|(def, args)| (def.run)(tool, &self.board, &args));
        if name != "route.ghost" {
            self.ran = ran;
        }
    }

    pub fn fail(&mut self, why: &str) {
        self.tool = None;
        self.make = None;
        self.ran = Err(CommandError::Refused(format!("the router stopped: {why}")));
    }

    pub fn give_back(self) {
        let back = self.back.clone();
        let _ = back.send(self);
    }
}

fn discard(router: impl Send + 'static) {
    let _ = std::thread::Builder::new().name("kelvin-router-drop".into()).spawn(move || drop(router));
}

fn blocked_words(tool: &mut RouterTool, board: &Board) -> Option<String> {
    if let Some(blocked) = tool.ribbon_blocked() {
        return Some(format!("{blocked}."));
    }
    tool.drag_blocked_by().map(|blocked| match blocked {
        Blocked::ByPart(uuid) => {
            let part = board.footprints.iter().find(|footprint| footprint.uuid == uuid);
            part.map_or_else(|| "Another part is in the way here.".to_string(), |part| format!("{} is in the way here.", part.reference()))
        }
        Blocked::ByCopper(_) => "Locked copper or the board edge is in the way here.".to_string(),
        Blocked::NoRoom => "The traces have no room here.".to_string(),
    })
}

impl RouteSession {
    pub(super) fn lend(&mut self, board: Arc<Board>) -> Option<RouteLoan> {
        if self.lent.is_some() || !self.tool.as_mut()?.routing_in_progress() {
            return None;
        }
        let mut tool = self.tool.take()?;
        self.size_choice = Some(tool.size_choice());
        self.layer_pairs = Some(tool.layer_pairs());
        self.lent_settings = Some(self.settings.clone().unwrap_or_else(|| tool.settings()));
        self.patience = Some(tool.patience());
        self.patience.iter().for_each(RoutePatience::renew);
        Some(self.loan(board, Some(tool), None))
    }

    pub(super) fn hurry(&self) {
        self.patience.iter().for_each(RoutePatience::end);
    }

    pub(super) fn lend_new(&mut self, board: Arc<Board>, inputs: RouterInputs) -> Option<RouteLoan> {
        if self.lent.is_some() {
            return None;
        }
        let Some(mut tool) = self.tool.take() else {
            let make = self.make(&board, inputs);
            self.lent_settings = self.settings.clone();
            return Some(self.loan(board, None, Some(make)));
        };
        if tool.routing_in_progress() {
            self.tool = Some(tool);
            return None;
        }
        self.lent_settings = Some(self.settings.clone().unwrap_or_else(|| tool.settings()));
        Some(self.loan(board, Some(tool), None))
    }

    fn loan(&mut self, board: Arc<Board>, tool: Option<RouterTool>, make: Option<Make>) -> RouteLoan {
        let (back, lent) = channel();
        self.lent = Some(lent);
        RouteLoan { tool, make, settings: self.settings.take(), board, ran: Ok(None), back }
    }

    pub(super) fn make(&mut self, board: &Arc<Board>, inputs: RouterInputs) -> Make {
        match self.warm.take() {
            Some(warm) if warm.fits(board, &inputs) => Make::Warm(warm),
            Some(warm) => {
                discard(warm);
                Make::Build(inputs)
            }
            None => Make::Build(inputs),
        }
    }

    pub(super) fn warm(&mut self, board: &Arc<Board>, inputs: RouterInputs) {
        if self.tool.is_some() || self.lent.is_some() || self.warm.as_ref().is_some_and(|warm| warm.fits(board, &inputs)) {
            return;
        }
        self.cool();
        self.warm = Warm::spawn(board.clone(), inputs);
    }

    pub(super) fn cool(&mut self) {
        if let Some(warm) = self.warm.take() {
            discard(warm);
        }
    }

    pub(super) fn reclaim(&mut self) {
        let Some(lent) = self.lent.take() else { return };
        match lent.recv() {
            Ok(loan) => {
                let _ = self.home(loan);
            }
            Err(_) => self.generation += 1,
        }
    }

    fn home(&mut self, loan: RouteLoan) -> Result<Option<String>, CommandError> {
        self.lent_settings = None;
        self.inputs = None;
        self.tool = loan.tool;
        self.tracks = Some(crate::pcb::shared::Shared::addr(&loan.board.tracks));
        if self.tool.is_none() {
            self.generation += 1;
        }
        if loan.settings.is_some() {
            self.settings = loan.settings;
        }
        loan.ran
    }

    pub(super) fn returned(&mut self) -> Option<Result<Option<String>, CommandError>> {
        let loan = match self.lent.as_ref()?.try_recv() {
            Ok(loan) => loan,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                self.lent = None;
                self.generation += 1;
                return None;
            }
        };
        self.lent = None;
        Some(self.home(loan))
    }

    pub(super) fn waited(&mut self) -> Option<Result<Option<String>, CommandError>> {
        let loan = self.lent.take()?.recv().ok()?;
        Some(self.home(loan))
    }

    pub(super) fn drop_tool(&mut self) {
        self.reclaim();
        if let Some(tool) = self.tool.take() {
            self.retire(tool);
        }
    }

    pub(super) fn retire(&mut self, mut tool: RouterTool) {
        self.size_choice = Some(tool.size_choice());
        self.layer_pairs = Some(tool.layer_pairs());
        self.settings = Some(tool.settings());
        self.generation += 1;
        self.inputs = None;
        discard(tool);
    }

    pub(super) fn take_for_commit(&mut self) -> Option<RouterTool> {
        self.reclaim();
        self.tool.take()
    }

    pub(super) fn keep(&mut self, tool: RouterTool, board: &Board) {
        self.go_on(tool, board);
        self.generation += 1;
    }

    pub(super) fn go_on(&mut self, tool: RouterTool, board: &Board) {
        self.tool = Some(tool);
        self.stamp(board);
    }

    pub(super) fn stamp(&mut self, board: &Board) {
        self.tracks = Some(crate::pcb::shared::Shared::addr(&board.tracks));
    }

    pub(super) fn expire(&mut self, board: &Board) {
        self.reclaim();
        let stale = self.tool.is_some() && self.tracks != Some(crate::pcb::shared::Shared::addr(&board.tracks));
        if stale {
            self.drop_tool();
        }
    }

    pub(super) fn restore(&mut self, saved: Option<(SizeChoice, LayerPairSettings, RoutingSettings)>) {
        if let Some((sizes, pairs, settings)) = saved {
            self.size_choice = Some(sizes);
            self.layer_pairs = Some(pairs);
            self.settings = Some(settings);
        }
    }
}

#[derive(PartialEq)]
pub(super) struct BoardShape {
    footprints: Vec<usize>,
    drawings: usize,
    zones: Vec<usize>,
    groups: usize,
    generators: usize,
    nets: usize,
}

impl BoardShape {
    pub(super) fn of(board: &Board) -> BoardShape {
        BoardShape {
            footprints: board.footprints.iter().map(crate::pcb::shared::Shared::addr).collect(),
            drawings: crate::pcb::shared::Shared::addr(&board.drawings),
            zones: board.zones.iter().map(crate::pcb::shared::Shared::addr).collect(),
            groups: board.groups.len(),
            generators: board.generators.len(),
            nets: board.nets.len(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RouteStep {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applied: Option<Applied>,
    pub routing: bool,
    pub corner_mode: &'static str,
    pub nets: Vec<i32>,
    pub layer: String,
    pub start: [i32; 2],
    pub end: [i32; 2],
    pub placing_via: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

const AT: ArgDef = ArgDef::new("at", ArgKind::Point, "The mouse position, [x, y] in nanometres.").required();

const MOUSE: ArgDef = ArgDef::new("mouse", ArgKind::Point, "Pointer before grid alignment, in nanometres. When present, check for copper here and use at as the grid fallback.");
const SNAP: ArgDef = ArgDef::new("snap", ArgKind::Bool, "Capture copper under the pointer.").default("true");

fn pointer(args: &Args) -> Result<RoutePointer, CommandError> {
    let grid = point(args, "at")?;
    let mouse = if args.bool("snap") {
        Some(if args.opt_point("mouse").is_some() { point(args, "mouse")? } else { grid })
    } else {
        None
    };
    Ok(RoutePointer { grid, mouse })
}

pub static ROUTE_STEPS: &[StepDef] = &[
    StepDef {
        name: "route.start",
        title: "Start a route",
        description: "Starts a route at `at`, as a click with the routing tool does: on the pad, via or track there, \
                      else at the point. The head follows route.move until route.fix ends the route on an item of its \
                      net, or route.finish or route.cancel ends it. Nothing changes on the board until the route ends; \
                      then the fixed part is one transaction. Sizes given here act as the custom track and via size.",
        args: &[
            AT, MOUSE, SNAP,
            ArgDef::new("net", ArgKind::Text, "A net name such as GND: only an item of this net starts the route. Omit to accept an item of any net at `at`; the route takes its net."),
            ArgDef::new("layer", ArgKind::Text, "The active copper layer, such as F.Cu.").default("\"F.Cu\""),
            ArgDef::new("mode", ArgKind::Text, "How obstacles are handled: walkaround goes around them, shove may move other tracks and vias, mark_obstacles keeps the path and marks collisions. hug slides along obstacles first and pushes tracks and vias only when that does not fit.").default("\"walkaround\"").values(&["walkaround", "shove", "hug", "mark_obstacles"]),
            ArgDef::new("via", ArgKind::Bool, "Start with a through via, as the via key pressed before the click does.").default("false"),
            ArgDef::new("diff_pair", ArgKind::Bool, "Route the differential pair of the item at `at`, as Route Differential Pair does: the head is two tracks.").default("false"),
            ArgDef::new("width", ArgKind::Integer, "A custom track width in nanometres, positive. Giving any size switches to custom sizes. Omit all three to keep the current size choice; an omitted one keeps its stored custom value."),
            ArgDef::new("via_diameter", ArgKind::Integer, "A custom via diameter in nanometres, positive. Giving any size switches to custom sizes. Omit all three to keep the current size choice; an omitted one keeps its stored custom value."),
            ArgDef::new("via_drill", ArgKind::Integer, "A custom via drill in nanometres, positive. Giving any size switches to custom sizes. Omit all three to keep the current size choice; an omitted one keeps its stored custom value."),
        ],
        kicad_actions: &[
            "pcbnew.InteractiveRouter.SingleTrack",
            "pcbnew.InteractiveRouter.DiffPair",
        ],
        run: start,
    },
    StepDef {
        name: "route.set_mode",
        title: "Router mode",
        description: "Sets the router mode, as the mode actions of the routing tool do. A route in progress takes it at once; \
                      the next route starts in it.",
        args: &[ArgDef::new("mode", ArgKind::Text, "The router mode.").required().values(&["walkaround", "shove", "hug", "mark_obstacles"])],
        kicad_actions: &[
            "pcbnew.InteractiveRouter.WalkaroundMode",
            "pcbnew.InteractiveRouter.ShoveMode",
            "pcbnew.InteractiveRouter.HighlightMode",
            "pcbnew.InteractiveRouter.CycleRouterMode",
        ],
        run: |tool, _, args| {
            tool.set_mode(mode(args.text("mode")));
            Ok(None)
        },
    },
    StepDef {
        name: "route.start_ribbon",
        title: "Start a ribbon of traces",
        description: "Starts one trace for each net of the pads and vias `items` and of the `nets`, from the end nearest `at`. All follow route.move side by side in an order that keeps them from crossing, and turn together. route.fix fixes the ribbon at a point, route.place_via and route.switch_layer drop one via for each trace, and route.attempt_finish fans the ribbon out onto the pads at the other ends. The whole ribbon is one transaction.",
        args: &[
            AT,
            ArgDef::new("items", ArgKind::Ids, "The ids of the pads, vias and unfinished tracks to start from. For two pads of one net, the one nearest `at` counts."),
            ArgDef::new("nets", ArgKind::Texts, "Net names. Each net starts from its pad nearest `at`."),
            ArgDef::new("layer", ArgKind::Text, "The active copper layer, such as F.Cu.").default("\"F.Cu\""),
            ArgDef::new("mode", ArgKind::Text, "How obstacles are handled: walkaround leads the ribbon around them, shove may move other tracks and vias. hug slides along obstacles first and pushes tracks and vias only when that does not fit.").default("\"walkaround\"").values(&["walkaround", "shove", "hug"]),
        ],
        kicad_actions: &[],
        run: start_ribbon,
    },
    StepDef {
        name: "route.drag",
        title: "Drag tracks",
        description: "Starts dragging the track segments, arcs and vias `items`, or the footprints `items`, as the drag of a track or a footprint does: the router                       starts at the point of them nearest `at`. A footprint drag takes the pads of the footprint as solids, so the tracks on them follow; a drag of footprints takes no other item, and the free angle does not change it. With one footprint, the drag starts at `at`, or at the anchor of the footprint when `warp_cursor` is set. A locked first item is unlocked for the drag. The steps route.move, route.drag_fix and route.cancel                       take the drag on.",
        args: &[
            AT,
            ArgDef::new("items", ArgKind::Ids, "The ids of the tracks and vias to drag, or the ids of the footprints to drag.").required(),
            ArgDef::new("layer", ArgKind::Text, "The active copper layer, such as F.Cu.").default("\"F.Cu\""),
            ArgDef::new("free_angle", ArgKind::Bool, "Drag a joint with no limit on the angle of the tracks it joins.").default("false"),
            ArgDef::new("warp_cursor", ArgKind::Bool, "Start the drag of a single footprint at its anchor, as the setting Move Warps Cursor does.").default("false"),
            ArgDef::new("pair", ArgKind::Bool, "Drag as one bundle: a track or via of a differential pair takes the other net beside it along, and parallel tracks of one layer keep their spacing.").default("false"),
            ArgDef::new("mode", ArgKind::Text, "The router mode. hug slides along obstacles first and pushes tracks and vias only when that does not fit.").default("\"walkaround\"").values(&["walkaround", "shove", "hug", "mark_obstacles"]),
        ],
        kicad_actions: &["pcbnew.InteractiveRouter.InlineDrag", "pcbnew.InteractiveRouter.Drag45Degree", "pcbnew.InteractiveRouter.DragFreeAngle"],
        run: drag,
    },
    StepDef {
        name: "route.break_track",
        title: "Break a track",
        description: "Splits the track segment or arc `item` into two that meet at the point of it nearest `at`, as Break Track does, and commits the split. Nothing changes when the point lies at an end of the item.",
        args: &[AT, ArgDef::new("item", ArgKind::Id, "The id of the track segment or arc to split.").required()],
        kicad_actions: &["pcbnew.InteractiveRouter.BreakTrack"],
        run: break_track,
    },
    StepDef {
        name: "route.drag_fix",
        title: "Drop the dragged tracks",
        description: "Ends the drag at `at` and commits it, as the release of the mouse button does. A drag that breaks                       the design rules is refused, unless `commit_anyway` is set, as with Ctrl and a click.",
        args: &[AT, ArgDef::new("commit_anyway", ArgKind::Bool, "Apply although the tracks violate the rules.").default("false")],
        kicad_actions: &[],
        run: |tool, _, args| {
            let fixed = tool.fix_drag(point(args, "at")?, args.bool("commit_anyway"));
            Ok((!fixed).then(|| "The dragged tracks violate the design rules.".to_string()))
        },
    },
    StepDef {
        name: "route.move",
        title: "Move the head",
        description: "Moves the end of the head to `at`, as a mouse motion does while routing. While footprints are dragged, their tracks follow and tracks in the way make room; with `push_parts` the footprints in the way move aside too. A place where that is impossible leaves the last possible one.",
        args: &[AT, MOUSE, SNAP, ArgDef::new("push_parts", ArgKind::Bool, "Push other footprints aside while footprints are dragged.").default("false")],
        kicad_actions: &[],
        run: |tool, board, args| {
            tool.push_parts(args.bool("push_parts"));
            tool.move_head(pointer(args)?, true);
            Ok(blocked_words(tool, board))
        },
    },
    StepDef {
        name: "route.settle",
        title: "Finish the last move",
        description: "Finishes a `route.move` of dragged footprints or of a ribbon that stopped at its limit of work and left the last possible place. Does nothing after a move that was complete. `route.drag_fix` does the same before it commits; `route.fix` lays a ribbon as it is, so call this first.",
        args: &[],
        kicad_actions: &[],
        run: |tool, board, _| {
            tool.settle();
            Ok(blocked_words(tool, board))
        },
    },
    StepDef {
        name: "route.fix",
        title: "Fix the route",
        description: "Fixes the head up to `at`, as a click does while routing. On an item of the route's net, the route \
                      ends and is committed; elsewhere the route goes on from the fixed end, on the other layer after a via.",
        args: &[AT, MOUSE, SNAP],
        kicad_actions: &[],
        run: |tool, _, args| {
            tool.fix(pointer(args)?);
            Ok(None)
        },
    },
    StepDef {
        name: "route.finish",
        title: "Finish the route",
        description: "Ends the route at the head's end and commits it, as a double click does.",
        args: &[],
        kicad_actions: &["common.Interactive.finish"],
        run: |tool, _, _| {
            tool.finish();
            Ok(None)
        },
    },
    StepDef {
        name: "route.cancel",
        title: "Cancel the route",
        description: "Ends the route and drops the head, as the escape key does. The part that route.fix fixed is committed.",
        args: &[],
        kicad_actions: &["common.Interactive.cancel", "pcbnew.InteractiveRouter.CancelCurrentItem"],
        run: |tool, _, _| {
            tool.cancel();
            Ok(None)
        },
    },
    StepDef {
        name: "route.attempt_finish",
        title: "Route to the other end",
        description: "Lets the head follow the ratsnest line to the nearest unrouted item of its net. When it gets \
                      there, the route ends and is committed; else the head stays, and the note names the point it reached.",
        args: &[],
        kicad_actions: &["pcbnew.InteractiveRouter.AttemptFinish"],
        run: |tool, _, _| match tool.attempt_finish() {
            Ok(_) => Ok(None),
            Err(failure) => Ok(Some(format!("{}: the head reached [{}, {}]", failure.reason, failure.at.x, failure.at.y))),
        },
    },
    StepDef {
        name: "route.ghost",
        title: "Show the completion",
        description: "Finds the best way from the end of the head to the nearest unrouted item of its net, over all copper layers, and keeps it as the ghost of the route. The ghost keeps every rule and moves nothing. The note gives its length and its vias, or says that there is none. Any step that changes the route drops it.",
        args: &[ArgDef::new("glance", ArgKind::Bool, "Only look when the search from the target already reaches here, for use beside each mouse move.").default("false")],
        kicad_actions: &[],
        run: |tool, _, args| {
            let effort = if args.bool("glance") { GhostEffort::Glance } else { GhostEffort::Full };
            Ok(Some(match tool.find_ghost(effort) {
                Some((length, vias)) => format!("The ghost ends the route in {:.3} mm with {vias} vias.", length as f64 / 1e6),
                None => "There is no completion from here.".to_string(),
            }))
        },
    },
    StepDef {
        name: "route.take_ghost",
        title: "Take the completion",
        description: "Lays the head and the ghost of route.ghost exactly as shown and commits the route.",
        args: &[],
        kicad_actions: &[],
        run: |tool, _, _| Ok((!tool.take_ghost()).then(|| "There is no completion to take.".to_string())),
    },
    StepDef {
        name: "route.continue_from_end",
        title: "Continue from the other end",
        description: "Commits the fixed part, then starts a new route at the nearest unrouted item of the net that runs \
                      back toward the end of the head.",
        args: &[],
        kicad_actions: &["pcbnew.InteractiveRouter.ContinueFromEnd"],
        run: |tool, _, _| tool.continue_from_end().map(|()| None).map_err(refusal),
    },
    StepDef {
        name: "route.undo_segment",
        title: "Undo the last segment",
        description: "Makes the last fixed segment part of the head again. The note names the point the head starts from.",
        args: &[],
        kicad_actions: &["pcbnew.InteractiveRouter.UndoLastSegment"],
        run: |tool, _, _| Ok(tool.undo_segment().map(|p| format!("the head starts at [{}, {}]", p.x, p.y))),
    },
    StepDef {
        name: "route.flip_posture",
        title: "Switch the posture",
        description: "Swaps the order of the straight and the diagonal part of the head.",
        args: &[],
        kicad_actions: &["pcbnew.InteractiveRouter.SwitchPosture"],
        run: |tool, _, _| {
            tool.flip_posture();
            Ok(None)
        },
    },
    StepDef {
        name: "route.corner_mode",
        title: "Track corner mode",
        description: "Sets the corner of the head: mitered or rounded, 45 or 90 degrees, or the next mode in that order.",
        args: &[ArgDef::new("mode", ArgKind::Text, "The corner mode.").default("\"next\"").values(&[
            "next",
            "mitered_45",
            "rounded_45",
            "mitered_90",
            "rounded_90",
        ])],
        kicad_actions: &[
            "pcbnew.InteractiveRouter.SwitchRoundingToNext",
            "pcbnew.InteractiveRouter.SwitchRounding45",
            "pcbnew.InteractiveRouter.SwitchRoundingArc45",
            "pcbnew.InteractiveRouter.SwitchRounding90",
            "pcbnew.InteractiveRouter.SwitchRoundingArc90",
        ],
        run: |tool, _, args| {
            tool.set_corner_mode(match args.text("mode") {
                "mitered_45" => Some(CornerMode::Mitered45),
                "rounded_45" => Some(CornerMode::Rounded45),
                "mitered_90" => Some(CornerMode::Mitered90),
                "rounded_90" => Some(CornerMode::Rounded90),
                _ => None,
            });
            Ok(None)
        },
    },
    StepDef {
        name: "route.switch_layer",
        title: "Switch layer",
        description: "Moves the head to another copper layer: the named one, or the next, the previous, or the other \
                      layer of the route layer pair. When the head cannot change layer where it is, it ends in a through \
                      via to that layer. Without a route in progress, it sets the layer of the next route.",
        args: &[
            ArgDef::new("layer", ArgKind::Text, "The enabled copper layer to go to, such as B.Cu. Omit to move by `direction`."),
            ArgDef::new("direction", ArgKind::Text, "Used when layer is omitted: next or prev copper layer, or toggle to the other layer of the route layer pair.").default("\"toggle\"").values(&["next", "prev", "toggle"]),
        ],
        kicad_actions: &["pcbnew.Control.layerTop", "pcbnew.Control.layerBottom", "pcbnew.Control.layerNext", "pcbnew.Control.layerPrev", "pcbnew.Control.layerToggle"],
        run: |tool, board, args| {
            let event = match args.opt_text("layer") {
                Some(name) => LayerEvent::Direct(copper_layer(board, name)?),
                None => match args.text("direction") {
                    "next" => LayerEvent::Next,
                    "prev" => LayerEvent::Prev,
                    _ => LayerEvent::Toggle,
                },
            };
            tool.layer_event(event).map(|()| None).map_err(refusal)
        },
    },
    StepDef {
        name: "route.place_via",
        title: "Place a via",
        description: "Ends the head in a via, or removes the via that ends it. Without a layer, a through via goes to \
                      the layer of the nearest unrouted item of the net, else to the other layer of the pair.",
        args: &[
            ArgDef::new("type", ArgKind::Text, "The via type; ignored without a route in progress or when a via already ends the head (it is removed).").default("\"through\"").values(&["through", "blind", "micro"]),
            ArgDef::new("layer", ArgKind::Text, "The copper layer the via goes to, such as B.Cu. Omit for the automatic choice: a through via goes to the layer of the nearest unrouted item of the net, else the other layer of the pair; blind and micro vias go to the other layer of the pair. Without a route, the next route just starts with a via."),
        ],
        kicad_actions: &[
            "pcbnew.InteractiveRouter.PlaceVia",
            "pcbnew.InteractiveRouter.PlaceBlindVia",
            "pcbnew.InteractiveRouter.PlaceMicroVia",
            "pcbnew.InteractiveRouter.SelLayerAndPlaceVia",
            "pcbnew.InteractiveRouter.SelLayerAndPlaceBlindVia",
            "pcbnew.InteractiveRouter.SelLayerAndPlaceMicroVia",
        ],
        run: place_via,
    },
    StepDef {
        name: "route.set_settings",
        title: "Router settings",
        description: "Sets the interactive router mode and switches. An option that is not given keeps its value. A route in progress takes them at once; they stay for the next routes. Example: {\"mode\":\"shove\",\"shove_vias\":true}.",
        args: &[
            ArgDef::new("mode", ArgKind::Text, "The router mode. Omit to keep the present mode. hug slides along obstacles first and pushes tracks and vias only when that does not fit.").values(&["walkaround", "shove", "hug", "mark_obstacles"]),
            ArgDef::new("shove_vias", ArgKind::Bool, "Shove vias (shove mode). Omit to keep the present value."),
            ArgDef::new("jump_over_obstacles", ArgKind::Bool, "Jump over movable obstacles (shove mode). Omit to keep the present value."),
            ArgDef::new("remove_loops", ArgKind::Bool, "Remove redundant tracks. Omit to keep the present value."),
            ArgDef::new("smart_pads", ArgKind::Bool, "Optimize pad connections. Omit to keep the present value."),
            ArgDef::new("smooth_dragged_segments", ArgKind::Bool, "Smooth dragged segments. Omit to keep the present value."),
            ArgDef::new("optimize_entire_dragged_track", ArgKind::Bool, "Optimize the entire track being dragged. Omit to keep the present value."),
            ArgDef::new("auto_posture", ArgKind::Bool, "Pick the posture of the next corner from the mouse. Omit to keep the present value."),
            ArgDef::new("fix_all_segments", ArgKind::Bool, "Fix all segments when a route is fixed. Omit to keep the present value."),
            ArgDef::new("orthogonal_pad_entry", ArgKind::Bool, "Tracks leave and enter pads straight along a pad axis, a track width past the pad edge, before they bend. Omit to keep the present value."),
            ArgDef::new("allow_drc_violations", ArgKind::Bool, "Allow DRC violations (mark obstacles mode). Omit to keep the present value."),
            ArgDef::new("free_angle_mode", ArgKind::Bool, "Free angle mode (mark obstacles mode). Omit to keep the present value."),
        ],
        kicad_actions: &["pcbnew.InteractiveRouter.SettingsDialog"],
        run: |tool, _, args| {
            let given = |name| args.opt_bool(name);
            tool.change_settings(|settings| {
                if let Some(value) = args.opt_text("mode") {
                    settings.set_mode(mode(value));
                }
                if let Some(value) = given("shove_vias") { settings.shove_vias = value; }
                if let Some(value) = given("jump_over_obstacles") { settings.jump_over_obstacles = value; }
                if let Some(value) = given("remove_loops") { settings.remove_loops = value; }
                if let Some(value) = given("smart_pads") { settings.smart_pads = value; }
                if let Some(value) = given("smooth_dragged_segments") { settings.smooth_dragged_segments = value; }
                if let Some(value) = given("optimize_entire_dragged_track") { settings.optimize_entire_dragged_track = value; }
                if let Some(value) = given("auto_posture") { settings.auto_posture = value; }
                if let Some(value) = given("fix_all_segments") { settings.fix_all_segments = value; }
                if let Some(value) = given("orthogonal_pad_entry") { settings.orthogonal_pad_entry = value; }
                if let Some(value) = given("allow_drc_violations") { settings.allow_drc_violations = value; }
                if let Some(value) = given("free_angle_mode") { settings.free_angle_mode = value; }
            });
            Ok(None)
        },
    },
    StepDef {
        name: "route.set_magnetic",
        title: "Magnetic pads and tracks",
        description: "Sets whether the end of the route snaps to the item of its net under the mouse, as the editing options Magnetic pads and Magnetic tracks do:                       on when the option is not Never. Both are on at the start. A route in progress takes them at once; they stay for the next routes.                       An option that is not given keeps its value.",
        args: &[
            ArgDef::new("pads", ArgKind::Bool, "Snap to a pad of the net."),
            ArgDef::new("tracks", ArgKind::Bool, "Snap to a track or via of the net."),
        ],
        kicad_actions: &[],
        run: |tool, _, args| {
            tool.change_settings(|settings| {
                if let Some(value) = args.opt_bool("pads") { settings.snap_to_pads = value; }
                if let Some(value) = args.opt_bool("tracks") { settings.snap_to_tracks = value; }
            });
            Ok(None)
        },
    },
    StepDef {
        name: "route.set_sizes",
        title: "Track and via sizes",
        description: "Chooses the track and via sizes, as the size menu of the routing tool does: `custom` with the \
                      given sizes, `auto` for the width of the starting track, `auto_toggle` for the width of the starting track switched on or off as the Automatically select track width action does, `net_class` for the net class values, or \
                      `list` with an index into the project's track width and via size lists. A route in progress takes \
                      them at once; the choice stays for the next routes. Example: {\"choice\":\"custom\",\"width\":250000,\"via_diameter\":600000,\"via_drill\":300000}.",
        args: &[
            ArgDef::new("choice", ArgKind::Text, "custom uses width, via_diameter and via_drill; diff_pair_custom the diff_pair_ sizes; list and diff_pair_list an index; net_class, diff_pair_net_class, auto and auto_toggle as named; the _next and _prev choices step through the project lists.").required().values(&["custom", "auto", "auto_toggle", "net_class", "list", "track_width_next", "track_width_prev", "via_size_next", "via_size_prev", "diff_pair_custom", "diff_pair_net_class", "diff_pair_list"]),
            ArgDef::new("diff_pair_width", ArgKind::Integer, "With diff_pair_custom: width of each track of the pair in nanometres, positive. Omit to keep the stored value (initially 125000)."),
            ArgDef::new("diff_pair_gap", ArgKind::Integer, "With diff_pair_custom: gap between the tracks in nanometres, positive. Omit to keep the stored value (initially 180000)."),
            ArgDef::new("diff_pair_via_gap", ArgKind::Integer, "With diff_pair_custom: gap of the pair at a via in nanometres, positive. Omit to use the track gap."),
            ArgDef::new("diff_pair_index", ArgKind::Integer, "With diff_pair_list: index in the differential pair dimension list; 0 is the net class. Omit for 0."),
            ArgDef::new("width", ArgKind::Integer, "With custom: track width in nanometres, at least 10000. Omit to keep the stored custom value (initially 200000)."),
            ArgDef::new("via_diameter", ArgKind::Integer, "With custom: via diameter in nanometres, at least 10000 and above the drill. Omit to keep the stored custom value (initially 500000)."),
            ArgDef::new("via_drill", ArgKind::Integer, "With custom: via drill in nanometres, at least 10000 and below the diameter. Omit to keep the stored custom value (initially 300000)."),
            ArgDef::new("track_width_index", ArgKind::Integer, "With list: index in the track width list; 0 is the net class. Omit to keep the present track width choice."),
            ArgDef::new("via_size_index", ArgKind::Integer, "With list: index in the via size list; 0 is the net class. Omit to keep the present via size choice."),
        ],
        kicad_actions: &["pcbnew.InteractiveRouter.CustomTrackViaSize", "pcbnew.EditorControl.trackViaSizeChanged", "pcbnew.InteractiveRouter.DiffPairDialog", "pcbnew.EditorControl.autoTrackWidth"],
        run: set_sizes,
    },
    StepDef {
        name: "route.set_layer_pair",
        title: "Layer pair",
        description: "Sets the copper layer pair of the routing tool, as the dialog of Set Layer Pair does: the layer pair                       that the toggle key and the via keys use. A route in progress keeps its head; the next toggle or via                       uses the pair. The note warns when both layers are the same.",
        args: &[
            ArgDef::new("top", ArgKind::Text, "The first layer of the pair, such as F.Cu.").required(),
            ArgDef::new("bottom", ArgKind::Text, "The second layer of the pair, such as B.Cu.").required(),
        ],
        kicad_actions: &["pcbnew.InteractiveRouter.SelectLayerPair"],
        run: set_layer_pair,
    },
    StepDef {
        name: "route.cycle_layer_pair",
        title: "Cycle layer pair presets",
        description: "Takes the next enabled layer pair of the project's presets as the layer pair of the routing tool,                       wrapping at the end. Nothing changes when fewer than two pairs are enabled.",
        args: &[],
        kicad_actions: &["pcbnew.Control.layerPairPresetCycle"],
        run: cycle_layer_pair,
    },
    StepDef {
        name: "route.set_layer_pairs",
        title: "Layer pair presets",
        description: "Replaces the list of layer pair presets of the project, as the presets grid of the Set Layer Pair dialog does when it is accepted: each entry has the two copper layers, whether it is enabled and an optional name. A pair of the same layers in either order is kept once. The list is written to board.layer_pairs of the project file when the project is saved.",
        args: &[ArgDef::new("pairs", ArgKind::Json, "A list of objects with top and bottom (layer names), enabled (default true) and name.").required()],
        kicad_actions: &["pcbnew.InteractiveRouter.SelectLayerPair"],
        run: set_layer_pairs,
    },
];

pub(super) fn settings_json(tool: &mut RouterTool) -> serde_json::Value {
    let settings = tool.settings();
    let mode = match settings.mode() {
        PnsMode::HugThenShove => "hug",
        PnsMode::MarkObstacles => "mark_obstacles",
        PnsMode::Shove => "shove",
        PnsMode::Walkaround => "walkaround",
    };
    serde_json::json!({
        "mode": mode,
        "shove_vias": settings.shove_vias,
        "jump_over_obstacles": settings.jump_over_obstacles,
        "remove_loops": settings.remove_loops,
        "smart_pads": settings.smart_pads,
        "smooth_dragged_segments": settings.smooth_dragged_segments,
        "optimize_entire_dragged_track": settings.optimize_entire_dragged_track,
        "auto_posture": settings.auto_posture,
        "fix_all_segments": settings.fix_all_segments,
        "orthogonal_pad_entry": settings.orthogonal_pad_entry,
        "allow_drc_violations": settings.allow_drc_violations,
        "free_angle_mode": settings.free_angle_mode,
    })
}

pub fn find_route_step(name: &str) -> Option<&'static StepDef> {
    ROUTE_STEPS.iter().find(|def| def.name == name)
}

fn no_route_in_progress(tool: &mut RouterTool) -> Result<(), CommandError> {
    if tool.routing_in_progress() {
        return Err(CommandError::Refused("a route is in progress; fix, finish or cancel it first".to_string()));
    }
    Ok(())
}

fn start(tool: &mut RouterTool, board: &Board, args: &Args) -> Result<Option<String>, CommandError> {
    let at = pointer(args)?;
    let layer = copper_layer(board, args.text("layer"))?;
    let net = net(board, args.opt_text("net"))?;
    let (width, via_diameter, via_drill) = (size(args, "width")?, size(args, "via_diameter")?, size(args, "via_drill")?);
    no_route_in_progress(tool)?;
    tool.set_mode(mode(args.text("mode")));
    tool.set_diff_pair(args.bool("diff_pair"));
    tool.set_active_layer(layer);
    if args.bool("via") {
        tool.layer_event(LayerEvent::Via { via_type: ViaType::Through, select_layer: None }).map_err(refusal)?;
    }
    tool.start(at, net).map_err(refusal)?;
    if width.is_some() || via_diameter.is_some() || via_drill.is_some() {
        tool.change_sizes(|choice| choice.use_custom_sizes(width, via_diameter, via_drill));
    }
    Ok(None)
}

fn start_ribbon(tool: &mut RouterTool, board: &Board, args: &Args) -> Result<Option<String>, CommandError> {
    let at = point(args, "at")?;
    let layer = copper_layer(board, args.text("layer"))?;
    let missing = |name: &String| super::pcb_net_query::missing_net(board, "nets", name);
    let nets = args.opt_texts("nets").unwrap_or_default().iter().map(|name| board.find_net_by_name(name).ok_or_else(|| missing(name))).collect::<Result<Vec<i32>, _>>()?;
    no_route_in_progress(tool)?;
    tool.set_mode(mode(args.text("mode")));
    tool.set_active_layer(layer);
    tool.start_ribbon(at, args.opt_ids("items").unwrap_or_default(), &nets).map(|()| None).map_err(refusal)
}

fn drag(tool: &mut RouterTool, board: &Board, args: &Args) -> Result<Option<String>, CommandError> {
    let at = point(args, "at")?;
    let layer = copper_layer(board, args.text("layer"))?;
    let mut items = args.ids("items").to_vec();
    no_route_in_progress(tool)?;
    if items.len() == 1 && args.bool("pair") {
        items.extend(tool.other_of_pair(items[0], at));
    }
    if items.len() > 1 {
        let selected: std::collections::BTreeSet<_> = items.iter().copied().collect();
        let mut vias = board.tracks.iter().filter_map(|track| match track {
            crate::pcb::track::BoardTrack::Via(via) if selected.contains(&via.uuid) => Some(via),
            _ => None,
        }).peekable();
        if vias.peek().is_some() && vias.filter(|via| !via.locked).count() != items.len() {
            return Err(CommandError::Refused("Select only distinct, unlocked vias to drag together.".into()));
        }
    }
    tool.set_mode(mode(args.text("mode")));
    tool.set_active_layer(layer);
    tool.start_drag(at, &items, args.bool("free_angle"), args.bool("warp_cursor"), args.bool("pair")).map(|()| None).map_err(refusal)
}

fn break_track(tool: &mut RouterTool, _: &Board, args: &Args) -> Result<Option<String>, CommandError> {
    no_route_in_progress(tool)?;
    let broken = tool.break_track(point(args, "at")?, args.id("item")).map_err(refusal)?;
    Ok((!broken).then(|| "Nothing to break there: the point is at an end of the segment.".to_string()))
}

fn place_via(tool: &mut RouterTool, board: &Board, args: &Args) -> Result<Option<String>, CommandError> {
    let via_type = match args.text("type") {
        "blind" => ViaType::Blind,
        "micro" => ViaType::Microvia,
        _ => ViaType::Through,
    };
    let select_layer = args.opt_text("layer").map(|name| copper_layer(board, name)).transpose()?;
    tool.layer_event(LayerEvent::Via { via_type, select_layer }).map(|()| None).map_err(refusal)
}

const MIN_CUSTOM_SIZE: i32 = 10_000;

fn set_sizes(tool: &mut RouterTool, _: &Board, args: &Args) -> Result<Option<String>, CommandError> {
    let index = |name: &str| -> Result<Option<usize>, CommandError> {
        args.opt_int(name)
            .map(|value| usize::try_from(value).map_err(|_| CommandError::argument(name, format!("{value} is not an index"))))
            .transpose()
    };
    match args.text("choice") {
        "custom" => {
            let (width, via_diameter, via_drill) = (size(args, "width")?, size(args, "via_diameter")?, size(args, "via_drill")?);
            let current = tool.size_choice();
            let resulting = (via_diameter.unwrap_or(current.custom_via_size.diameter), via_drill.unwrap_or(current.custom_via_size.drill));
            for (name, value) in [("width", width), ("via_diameter", via_diameter), ("via_drill", via_drill)] {
                if value.is_some_and(|value| value < MIN_CUSTOM_SIZE) {
                    return Err(CommandError::bad_argument(name, "A size is at least 0.01 mm."));
                }
            }
            if resulting.0 <= resulting.1 {
                return Err(CommandError::bad_argument(if via_drill.is_some() { "via_drill" } else { "via_diameter" }, "Via hole size must be smaller than via diameter."));
            }
            tool.change_sizes(|choice| choice.use_custom_sizes(width, via_diameter, via_drill));
        }
        "auto" => tool.change_sizes(SizeChoice::use_auto_width),
        "auto_toggle" => tool.change_sizes(SizeChoice::toggle_auto_width),
        "track_width_next" => return Ok(Some(tool.step_sizes(false, true))),
        "track_width_prev" => return Ok(Some(tool.step_sizes(false, false))),
        "via_size_next" => return Ok(Some(tool.step_sizes(true, true))),
        "via_size_prev" => return Ok(Some(tool.step_sizes(true, false))),
        "net_class" => tool.change_sizes(SizeChoice::use_net_class_values),
        "diff_pair_custom" => {
            let current = tool.size_choice().custom_diff_pair;
            let gap = size(args, "diff_pair_gap")?.unwrap_or(current.gap);
            let width = size(args, "diff_pair_width")?.unwrap_or(current.width);
            let via_gap = size(args, "diff_pair_via_gap")?.unwrap_or(gap);
            tool.change_sizes(|choice| choice.use_custom_diff_pair_sizes(DiffPairSize { width, gap, via_gap }));
        }
        "diff_pair_net_class" => tool.change_sizes(SizeChoice::use_net_class_diff_pair_values),
        "diff_pair_list" => {
            let index = index("diff_pair_index")?.unwrap_or(0);
            tool.change_sizes(|choice| choice.choose_diff_pair(index));
        }
        _ => {
            let (track_width, via_size) = (index("track_width_index")?, index("via_size_index")?);
            tool.change_sizes(|choice| {
                if let Some(index) = track_width {
                    choice.choose_track_width(index);
                }
                if let Some(index) = via_size {
                    choice.choose_via_size(index);
                }
            });
        }
    }
    Ok(Some(tool.size_choice().describe()))
}

fn pair_layer(board: &Board, argument: &str, layer: &str) -> Result<PcbLayerId, CommandError> {
    copper_layer(board, layer).map_err(|error| match error {
        CommandError::Argument { reason, .. } => CommandError::Argument { name: argument.to_string(), reason },
        other => other,
    })
}

fn set_layer_pair(tool: &mut RouterTool, board: &Board, args: &Args) -> Result<Option<String>, CommandError> {
    let pair = LayerPair::new(pair_layer(board, "top", args.text("top"))?, pair_layer(board, "bottom", args.text("bottom"))?);
    tool.set_layer_pair(pair);
    Ok((pair.layer_a == pair.layer_b).then(|| "Warning: top and bottom layers are same.".to_string()))
}

fn set_layer_pairs(tool: &mut RouterTool, board: &Board, args: &Args) -> Result<Option<String>, CommandError> {
    let items = args.json("pairs").as_array().ok_or_else(|| CommandError::bad_argument("pairs", "A list of layer pairs is needed."))?;
    let mut infos = Vec::new();
    for item in items {
        let layer = |key: &str| {
            let name = item.get(key).and_then(serde_json::Value::as_str).ok_or_else(|| CommandError::argument("pairs", format!("A layer pair has no {key} layer.")))?;
            pair_layer(board, "pairs", name)
        };
        let pair = LayerPair::new(layer("top")?, layer("bottom")?);
        let enabled = item.get("enabled").and_then(serde_json::Value::as_bool).unwrap_or(true);
        let name = item.get("name").and_then(serde_json::Value::as_str).filter(|name| !name.is_empty()).map(str::to_owned);
        infos.push(crate::project::layer_pairs::LayerPairInfo { pair, enabled, name });
    }
    tool.set_layer_pairs(&infos);
    Ok(None)
}

fn cycle_layer_pair(tool: &mut RouterTool, board: &Board, _: &Args) -> Result<Option<String>, CommandError> {
    let (presets, current) = tool.layer_pairs().enabled_layer_pairs();
    if presets.len() < 2 {
        return Ok(None);
    }
    let next = (current.unwrap_or(0) + 1) % presets.len();
    tool.set_layer_pair(presets[next].pair);
    Ok(Some(match &presets[next].name {
        Some(name) => name.clone(),
        None => format!("{} / {}", board.layer_name(presets[next].pair.layer_a), board.layer_name(presets[next].pair.layer_b)),
    }))
}

pub(super) fn corner_mode_name(mode: CornerMode) -> &'static str {
    match mode {
        CornerMode::Mitered45 => "mitered_45",
        CornerMode::Rounded45 => "rounded_45",
        CornerMode::Mitered90 => "mitered_90",
        CornerMode::Rounded90 => "rounded_90",
    }
}
