// Port of KiCad 10.0.8 pcbnew/router/router_tool.cpp (a single-track route of ROUTER_TOOL::MainLoop and
// performRouting, as one call) on the board adapter of pcbnew/router/pns_kicad_iface.cpp.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::layer::PcbLayerId;
use crate::project::layer_pairs::LayerPairSettings;
use crate::project::project_file::ProjectFile;
use crate::project::Project;
use crate::router::pns_item::NetHandle;
use crate::router::pns_kicad_iface::{net_handle, BoardChange, SizeChoice};
use crate::router::pns_routing_settings::PnsMode;
use crate::pcb::drc::describe::track_length;
use crate::pcb::track::BoardTrack;
use crate::router::router_tool::{RouteFailure, RouterTool};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item, RulesText};
use super::pcb_item::BoardItem;
use super::pcb_route_why::{self, Request};
use super::pcb_route_pair::anchor_point;
use super::CommandError;

pub(super) const ROUTE: CommandDef = CommandDef {
    name: "board.route",
    effects: &[],
    title: "Route a track",
    description: "Routes one track with KiCad's push-and-shove router, as a click at `from` and a click at `to` do in \
                  the board editor: the route starts on the pad, via or track at `from`, and it is committed only when \
                  it reaches an item of its net at `to`. The router keeps the board's design rules; in shove mode it \
                  may move other tracks and vias. Without a width, the width is the start track's width, or the width \
                  of the narrowest track at the start via or pad, when the project's automatic track width is on (the \
                  default); else the track width of the net class. A route that does not reach `to` is refused with \
                  the point where it stops in mm, the item that blocks it by name, and what to try next. Example: {\"from\":\"R4:1\",\"to\":\"U7:3\"}.",
    args: &[
        ArgDef::new("from", ArgKind::Anchor, "The start, on a pad, via or track: a pad as REF:PIN such as \"R4:1\", or [x, y] in nanometres.").required(),
        ArgDef::new("to", ArgKind::Anchor, "The end, on an item of the same net: a pad as REF:PIN such as \"U7:3\", or [x, y] in nanometres.").required(),
        ArgDef::new("net", ArgKind::Text, "A net name such as GND: only an item of this net starts the route. Omit to accept an item of any net at `from`; the route takes that item's net."),
        ArgDef::new(
            "layer",
            ArgKind::Text,
            "The active copper layer, such as F.Cu: the route runs on it when the start item is on it, else on the \
             start item's first layer.",
        )
        .default("\"F.Cu\""),
        ArgDef::new("width", ArgKind::Integer, "The track width in nanometres, positive, such as 250000. Omit to let the router choose it (start item width, else net class width)."),
        ArgDef::new("mode", ArgKind::Text, "How obstacles are handled: walkaround goes around them, shove may move other tracks and vias, mark_obstacles keeps the path and marks collisions. hug slides along obstacles first and pushes tracks and vias only when that does not fit.")
            .default("\"walkaround\"")
            .values(&["walkaround", "shove", "hug", "mark_obstacles"]),
    ],
    kicad_actions: &[
        "pcbnew.InteractiveRouter.SingleTrack",
        "pcbnew.InteractiveRouter.WalkaroundMode",
        "pcbnew.InteractiveRouter.ShoveMode",
        "pcbnew.InteractiveRouter.HighlightMode",
    ],
    run: route,
};

pub(super) fn point(args: &Args, name: &str) -> Result<V2, CommandError> {
    let [x, y] = args.point(name);
    match (i32::try_from(x), i32::try_from(y)) {
        (Ok(x), Ok(y)) => Ok(V2::new(x, y)),
        _ => Err(CommandError::argument(name, format!("[{x}, {y}] is outside the board coordinate range"))),
    }
}

pub(super) fn copper_layer(board: &Board, name: &str) -> Result<PcbLayerId, CommandError> {
    board
        .enabled_layers
        .cu_stack()
        .into_iter()
        .find(|&layer| board.layer_name(layer) == name || layer.standard_name() == name)
        .ok_or_else(|| CommandError::argument("layer", format!("{name:?} is not an enabled copper layer of the board")))
}

pub(super) fn mode(name: &str) -> PnsMode {
    match name {
        "shove" => PnsMode::Shove,
        "hug" => PnsMode::HugThenShove,
        "mark_obstacles" => PnsMode::MarkObstacles,
        _ => PnsMode::Walkaround,
    }
}

pub(super) fn net(board: &Board, name: Option<&str>) -> Result<NetHandle, CommandError> {
    match name {
        Some(name) => {
            let code = super::pcb_net_query::named_net(board, name).ok_or_else(|| super::pcb_net_query::missing_net(board, "net", name))?;
            Ok(net_handle(code))
        }
        None => Ok(NetHandle::NULL),
    }
}

pub(super) fn size(args: &Args, name: &str) -> Result<Option<i32>, CommandError> {
    args.opt_int(name)
        .map(|value| i32::try_from(value).ok().filter(|&v| v > 0).ok_or_else(|| CommandError::argument(name, format!("{value} is not a size"))))
        .transpose()
}

pub(super) fn refusal(failure: RouteFailure) -> CommandError {
    let RouteFailure { reason, at, blocking } = failure;
    let blocked = blocking.map_or(String::new(), |item| format!(", blocked by item {}", item.uuid));
    CommandError::Refused(format!("{reason}: the route stops at [{}, {}]{blocked}", at.x, at.y))
}

fn auto_track_width(project: Option<&Project>) -> bool {
    project.and_then(|p| p.local_settings.as_ref()).is_none_or(|settings| settings.board().auto_track_width)
}

pub(super) fn default_sizes(project: Option<&Project>) -> SizeChoice {
    SizeChoice::new(project.map(|p| &p.file), auto_track_width(project))
}

pub(super) fn router_tool(design: &Design, project: Option<&Project>, size_choice: Option<SizeChoice>, layer_pairs: Option<LayerPairSettings>) -> Result<RouterTool, CommandError> {
    RouterInputs::of(design, project, size_choice, layer_pairs).build(design.pcb())
}

pub(super) const REUSING_COMMANDS: &[&str] = &["board.route", "board.route_ribbon", "board.autoroute_selected", "board.autoroute"];

pub(super) fn command_tool(commit: &mut Commit) -> Result<RouterTool, CommandError> {
    match commit.take_route_tool() {
        Some(mut tool) => {
            let staged = commit.staged_project();
            let project = staged.as_deref();
            tool.reset_session(default_sizes(project), LayerPairSettings::from_project(project.map(|p| &p.file)), RouterTool::command_settings());
            Ok(tool)
        }
        None => router_tool(commit.design(), commit.staged_project().as_deref(), None, None),
    }
}

pub(super) fn finish_command(commit: &mut Commit, mut tool: RouterTool, changes: Vec<BoardChange>) -> Result<(), CommandError> {
    let reusable = tool.idle() && tool.committed(&changes);
    apply(commit, changes)?;
    if reusable {
        commit.give_route_tool(tool);
    }
    Ok(())
}

#[derive(Clone)]
pub(super) struct RouterInputs {
    pub(super) rebuild_teardrops: bool,
    project_file: Option<ProjectFile>,
    auto_track_width: bool,
    rules: Option<RulesText>,
    pub(super) original_rules: Option<RulesText>,
    board_file: PathBuf,
    size_choice: Option<SizeChoice>,
    layer_pairs: Option<LayerPairSettings>,
}

impl PartialEq for RouterInputs {
    fn eq(&self, other: &RouterInputs) -> bool {
        self.rebuild_teardrops == other.rebuild_teardrops
            && self.project_file == other.project_file
            && self.auto_track_width == other.auto_track_width
            && self.rules.as_ref().map(RulesText::stamp) == other.rules.as_ref().map(RulesText::stamp)
            && self.board_file == other.board_file
            && self.size_choice == other.size_choice
            && self.layer_pairs == other.layer_pairs
    }
}

impl RouterInputs {
    pub(super) fn of(design: &Design, project: Option<&Project>, size_choice: Option<SizeChoice>, layer_pairs: Option<LayerPairSettings>) -> RouterInputs {
        RouterInputs {
            rebuild_teardrops: !design.keep_nets_on_commit,
            project_file: project.map(|p| p.file.clone()),
            auto_track_width: auto_track_width(project),
            rules: Some(design.rules_source().to_owned()),
            original_rules: None,
            board_file: design.board.as_ref().map(|(file, _)| file.clone()).unwrap_or_default(),
            size_choice,
            layer_pairs,
        }
    }

    pub(super) fn with_board_rules(&self) -> Self {
        let mut original = self.clone();
        if let Some(rules) = original.original_rules.take() {
            original.rules = Some(rules);
        }
        original
    }

    pub(super) fn add_clearance_rules(&mut self, extra: &str) {
        if extra.is_empty() {
            return;
        }
        self.original_rules = self.rules.clone();
        let rules = self.rules.as_mut().expect("the router received a rules source");
        let text = rules.text.get_or_insert_with(String::new);
        if text.trim().is_empty() {
            text.push_str("(version 1)");
        }
        text.push_str(extra);
    }

    pub(super) fn project_file(&self) -> Option<&ProjectFile> {
        self.project_file.as_ref()
    }

    pub(super) fn rules(&self) -> Option<&RulesText> {
        self.rules.as_ref()
    }

    pub(super) fn board_file(&self) -> &std::path::Path {
        &self.board_file
    }

    pub(super) fn auto_track_width(&self) -> bool {
        self.auto_track_width
    }

    pub(super) fn same_rules(&self, other: &RouterInputs) -> bool {
        self.project_file == other.project_file
            && self.auto_track_width == other.auto_track_width
            && self.rules.as_ref().map(RulesText::stamp) == other.rules.as_ref().map(RulesText::stamp)
    }

    pub(super) fn build(&self, board: &Board) -> Result<RouterTool, CommandError> {
        let project_file = self.project_file.as_ref();
        let layer_pairs = self.layer_pairs.clone().unwrap_or_else(|| LayerPairSettings::from_project(project_file));
        RouterTool::new(board, project_file, self.rules.as_ref(), self.auto_track_width, self.size_choice.clone(), layer_pairs)
            .map_err(|e| CommandError::Refused(e.to_string()))
    }
}

pub(super) struct Warm {
    board: Arc<Board>,
    inputs: RouterInputs,
    thread: JoinHandle<Result<RouterTool, CommandError>>,
}

impl Warm {
    pub(super) fn spawn(board: Arc<Board>, inputs: RouterInputs) -> Option<Warm> {
        let (on, with) = (board.clone(), inputs.clone());
        let thread = std::thread::Builder::new().name("kelvin-router-warm".into()).spawn(move || with.build(&on)).ok()?;
        Some(Warm { board, inputs, thread })
    }

    pub(super) fn fits(&self, board: &Arc<Board>, inputs: &RouterInputs) -> bool {
        Arc::ptr_eq(&self.board, board) && self.inputs == *inputs
    }

    pub(super) fn tool(self) -> Result<RouterTool, CommandError> {
        self.thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    }
}

fn route(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let request = Request {
        from: anchor_point(board, "from", args.anchor("from"))?,
        to: anchor_point(board, "to", args.anchor("to"))?,
        layer: copper_layer(board, args.text("layer"))?,
        net: net(board, args.opt_text("net"))?,
        width: size(args, "width")?,
        mode: mode(args.text("mode")),
        ends: [args.anchor("from").clone(), args.anchor("to").clone()],
    };

    let mut tool = command_tool(commit)?;
    if let Err(failure) = request.run(&mut tool) {
        return Err(pcb_route_why::route(commit.design(), commit.staged_project().as_deref(), &mut tool, &request, failure));
    }
    let changes = tool.take_changes();
    let (length, vias) = added_copper(&changes);
    finish_command(commit, tool, changes)?;
    commit.output(serde_json::json!({ "length_mm": crate::ax::mm(length.round() as i64), "vias": vias }));
    Ok(())
}

pub(super) fn added_copper(changes: &[BoardChange]) -> (f64, usize) {
    let mut added: Vec<&BoardTrack> = Vec::new();
    for change in changes {
        match change {
            BoardChange::Add { item, .. } => added.push(item),
            BoardChange::Remove(uuid) => added.retain(|item| item.uuid() != *uuid),
            BoardChange::Modify(item) => added.iter_mut().filter(|slot| slot.uuid() == item.uuid()).for_each(|slot| *slot = item),
            BoardChange::MoveFootprint { .. } => {}
        }
    }
    added.iter().fold((0.0, 0), |(length, vias), item| match item {
        BoardTrack::Track(track) => (length + track_length(track), vias),
        BoardTrack::Via(_) => (length, vias + 1),
    })
}

pub(super) fn apply(commit: &mut Commit, mut changes: Vec<BoardChange>) -> Result<(), CommandError> {
    let mut named = HashSet::new();
    let mut removed = Vec::new();
    changes.retain(|change| match change {
        BoardChange::Add { item, .. } | BoardChange::Modify(item) => {
            named.insert(item.uuid());
            true
        }
        BoardChange::Remove(uuid) if !named.contains(uuid) => {
            removed.push(*uuid);
            false
        }
        BoardChange::Remove(_) | BoardChange::MoveFootprint { .. } => true,
    });
    commit.remove_many(DocId::Board, &removed)?;
    for change in changes {
        match change {
            BoardChange::Add { item, group } => {
                let uuid = item.uuid();
                commit.add(DocId::Board, Item::Board(BoardItem::Track(item)))?;
                if let Some(group) = group {
                    commit.modify(DocId::Board, group, |slot| slot.members_mut().into_iter().for_each(|members| members.push(uuid)))?;
                }
            }
            BoardChange::Remove(uuid) => commit.remove(DocId::Board, uuid)?,
            BoardChange::Modify(item) => {
                let uuid = item.uuid();
                commit.modify(DocId::Board, uuid, |slot| *slot = Item::Board(BoardItem::Track(item)))?;
            }
            BoardChange::MoveFootprint { uuid, offset } => commit.modify(DocId::Board, uuid, |slot| slot.move_by(offset))?,
        }
    }
    Ok(())
}
