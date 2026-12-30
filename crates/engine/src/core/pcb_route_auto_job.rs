use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId};
use super::job::{Job, Stop};
use super::pcb_route::{RouterInputs, command_tool};
use super::pcb_route_contract::caller_set;
use super::pcb_route_check::Joins;
use super::pcb_route_auto::{AUTOROUTE, Connection, Entry, Layers, Plan, Routed, RoutedNet, layers_of, route, search_layers};
use super::pcb_route_close::read_spec;
use super::pcb_route_field::Experiment;
use super::pcb_route_intent::DesignIntent;
use super::pcb_route_limits::apply_to_board;
use super::pcb_route_plan::describe;
use super::pcb_route_report::{NotTried, rows_of};
use super::{CommandError, Engine, Stamp};
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::progress_reporter::ProgressReporter;
use crate::project::Project;
use crate::project::backup::sha256_hex;
use crate::pcb::track::BoardTrack;
use crate::router::pns_kicad_iface::BoardChange;

mod ladder;

// Forced by rayon: a route run splits its work into many small jobs, and waking more than a few workers for each costs more than they save.
pub(super) fn in_route_pool<T: Send>(run: impl FnOnce() -> T + Send) -> T {
    let pool = rayon::ThreadPoolBuilder::new().num_threads(rayon::current_num_threads().min(4)).stack_size(16 << 20).thread_name(|index| format!("kelvin-route-{index}")).build().expect("the route thread pool starts");
    pool.install(run)
}

pub(super) fn autoroute(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    in_route_pool(|| autoroute_here(commit, args))
}

fn autoroute_here(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let resumed = Resume::of(commit, args)?;
    let args = resumed.as_ref().map_or(args, |resumed| &resumed.args);
    let design = commit.design();
    let board = design.open_board()?;
    let job = commit.run_job_arc();
    if resumed.is_some() && args.bool("dry_run") {
        *job.draft() = Default::default();
    } else if resumed.is_some() && job.keeps_drafts() {
        job.draft().resume(request(args));
    }
    job.restart(time_limit(args));
    let (mut inputs, setup_edited) = {
        let project = commit.staged_project();
        (RouterInputs::of(commit.design(), project.as_deref(), None, None), matches!(project, Some(Cow::Owned(_))))
    };
    let intent = DesignIntent::read(design,&inputs,args)?;
    let staged = resumed.as_ref().and_then(|resumed| resumed.planning(board));
    let (base, mut plan) = super::pcb_route_repair::prepare(staged.as_ref().unwrap_or(board), design.file(DocId::Board),args,&inputs,intent,&job).map_err(|error| out_of_time(&job, error))?;
    if let Some(resumed) = &resumed {
        resumed.restrict(&mut plan, &base)?;
    }
    if args.bool("plan_only") {
        let mut spec = read_spec(&plan, &base, &inputs, Some(job.as_ref()));
        let mut output = describe(&base, &plan, &mut spec);
        output["preset"] = super::pcb_route_contract::preset(args);
        commit.output(output);
        return Ok(());
    }
    let clearance = plan.intent.as_ref().map(|i| i.clearance_rules(args)).transpose()?.unwrap_or_default();
    inputs.add_clearance_rules(&clearance);
    let reusable = !setup_edited && plan.repair.is_none() && plan.shove && plan.prepared == 0 && clearance.is_empty() && !args.bool("dry_run") && base.tracks.iter().all(|item| plan.movable(&base, item));
    let tool = if reusable {
        Some(command_tool(commit)?)
    } else {
        drop(commit.take_route_tool());
        None
    };
    let resumable = commit.resume_at.filter(|(index, _)| *index == commit.current_call).map(|(_, revision)| revision);
    let id = match commit.route_stamp.as_ref().filter(|_| args.bool("dry_run")) {
        Some(of) => Some(run_id(commit.design().pcb(), args, plan.intent.as_deref(), of.revision)),
        None => resumable.filter(|_| !args.bool("dry_run")).map(|revision| run_id(commit.design().pcb(), args, plan.intent.as_deref(), revision)),
    };
    let (routed, tool) = route(&plan, &base, &inputs, tool, job.as_ref())?;
    let searched = routed.changes.len();
    let mut routed = follow_up(&plan, &base, resumed.is_none().then(|| commit.design().pcb()), &inputs, routed, args, resumed.as_ref(), job.as_ref());
    let tool = tool.filter(|_| reusable && routed.changes.len() == searched && routed.output["retry"]["kept"] != true);
    if let Some(resumed) = &resumed {
        resumed.consume(commit);
    }
    routed.output["preset"] = super::pcb_route_contract::preset(args);
    if args.bool("dry_run") {
        return hold(commit, routed, args, id);
    }
    if let Some(id) = id {
        routed.output["run_id"] = id;
    }
    if routed.repair.is_some() { return super::pcb_route_repair::apply_repair(commit,routed); }
    let stale = !routed.changes.is_empty() && commit.design().pcb().zones.iter().any(|zone| !zone.is_rule_area);
    land(commit, routed, false, stale)?;
    if let Some(tool) = tool.filter(|_| !stale) {
        commit.give_route_tool(tool);
    }
    Ok(())
}

fn time_limit(args: &Args) -> Option<Duration> {
    u64::try_from(args.int("max_seconds")).ok().filter(|&seconds| seconds > 0).map(Duration::from_secs)
}

fn out_of_time(job: &Job, error: CommandError) -> CommandError {
    if job.stopped_because() != Some("time_limit") {
        return error;
    }
    CommandError::Refused("the time limit ran out before routing could start (the copper zones were being filled); nothing was routed or changed. Allow more time.".into())
}

pub struct AutorouteInput {
    args: Args,
    intent: Option<Arc<super::pcb_route_intent::DesignIntent>>,
    file: PathBuf,
    board: Arc<Board>,
    inputs: RouterInputs,
    of: Stamp,
}

#[derive(Debug)]
pub struct Autorouted {
    pub(super) routed: Routed,
    pub(super) of: Stamp,
    pub(super) dry_run: bool,
}

impl Engine {
    pub fn routable_items(&self, ids: &[Kiid]) -> Vec<Kiid> {
        let Some((_, board)) = &self.design().board else { return Vec::new() };
        let pads = board.footprints.iter().flat_map(|footprint| std::iter::once(footprint.uuid).chain(footprint.pads.iter().map(|pad| pad.uuid)));
        let known: HashSet<Kiid> = pads.chain(board.tracks.iter().map(BoardTrack::uuid)).collect();
        ids.iter().copied().filter(|id| known.contains(id)).collect()
    }

    pub fn autoroute_input(&self, args: &Value) -> Result<AutorouteInput, CommandError> {
        let args = super::pcb_route_contract::parse(args)?;
        if args.opt_text("continue_id").is_some() {
            return Err(CommandError::Refused("Run continue_id through board.autoroute, not as a background run.".into()));
        }
        let Some((_, board)) = &self.design().board else { return Err(super::design::no_board()) };
        let inputs = RouterInputs::of(self.design(), self.project.as_ref(), None, None);
        let intent = super::pcb_route_intent::DesignIntent::read(self.design(), &inputs, &args)?;
        Ok(AutorouteInput { args, intent, file: self.design().file(DocId::Board).to_path_buf(), board: board.clone(), inputs, of: self.stamp() })
    }

    pub fn take_back_autorouted(&mut self) -> Option<Autorouted> {
        let pending = self.pending_autoroute.as_ref()?;
        if pending.dry_run || pending.of != self.stamp() || Arc::strong_count(pending) != 1 {
            return None;
        }
        Arc::into_inner(self.pending_autoroute.take()?)
    }

    pub fn hand_over_autorouted(&mut self, done: Autorouted) -> bool {
        let current = done.of == self.stamp();
        if current {
            self.remember_route(done.output());
            self.pending_autoroute = Some(Arc::new(done));
        }
        current
    }
}

pub(super) fn changes_by_net(plan: &Plan, base_board: &Board, log: Vec<Entry>) -> (Vec<BoardChange>, Vec<RoutedNet>) {
    let mut counts: BTreeMap<i32, usize> = BTreeMap::new();
    let mut order: Vec<i32> = Vec::new();
    for entry in &log {
        if entry.of.is_empty() {
            for item in entry.changes.iter().filter_map(super::pcb_route_limits::written) {
                counts.entry(item.net()).or_insert_with(|| {
                    order.push(item.net());
                    0
                });
            }
        }
        for &index in &entry.of {
            let net = plan.connections[index].net;
            let count = counts.entry(net).or_insert_with(|| {
                order.push(net);
                0
            });
            *count += 1;
        }
    }
    let changes: Vec<BoardChange> = log.into_iter().flat_map(|entry| entry.changes).collect();
    let mut net_of_item: HashMap<Kiid, i32> = base_board.tracks.iter().map(|item| (item.uuid(), item.net())).collect();
    let mut grouped: BTreeMap<i32, Vec<BoardChange>> = BTreeMap::new();
    for change in &changes {
        let net = match change {
            BoardChange::Add { item, .. } => {
                net_of_item.insert(item.uuid(), item.net());
                Some(item.net())
            }
            BoardChange::Modify(item) => Some(item.net()),
            BoardChange::Remove(uuid) => net_of_item.get(uuid).copied(),
            BoardChange::MoveFootprint { .. } => None,
        };
        if let Some(net) = net {
            grouped.entry(net).or_default().push(change.clone());
        }
    }
    let entries: Vec<RoutedNet> = order
        .iter()
        .map(|&net| RoutedNet { net, net_name: plan.net_names[net as usize].clone(), connections: counts[&net], changes: grouped.remove(&net).unwrap_or_default() })
        .collect();
    (changes, entries)
}

impl Autorouted {
    pub fn output(&self) -> &Value {
        &self.routed.output
    }

    pub fn entries(&self) -> &[RoutedNet] {
        &self.routed.entries
    }

    pub fn shoved(&self) -> bool {
        self.routed.shoved
    }
}

impl AutorouteInput {
    fn prepare(&self, job: &Job) -> Result<(Board, Plan), CommandError> {
        super::pcb_route_repair::prepare(&self.board,&self.file,&self.args,&self.inputs,self.intent.clone(),job)
    }

    pub fn describe(&self) -> Result<Value, CommandError> {
        let job = Job::default();
        let (base, plan) = self.prepare(&job)?;
        let mut spec = read_spec(&plan, &base, &self.inputs, Some(&job));
        let mut output = describe(&base, &plan, &mut spec);
        output["preset"] = super::pcb_route_contract::preset(&self.args);
        Ok(output)
    }

    pub fn run(self, job: &Job) -> Result<Autorouted, CommandError> {
        self.run_experiment(job, 0, 0, false, false)
    }

    pub fn run_experiment(self, job: &Job, direction: u8, turns: u8, shove_first: bool, force_rebuild: bool) -> Result<Autorouted, CommandError> {
        let experiment = super::pcb_route_field::Experiment { direction: direction.into(), turns: turns.into(), shove_first, force_rebuild };
        in_route_pool(|| self.run_here(job, experiment))
    }

    fn run_here(mut self, job: &Job, experiment: super::pcb_route_field::Experiment) -> Result<Autorouted, CommandError> {
        if let Some(intent) = &self.intent {
            self.inputs.add_clearance_rules(&intent.clearance_rules(&self.args)?);
        }
        if let Some(limit) = time_limit(&self.args) {
            job.restart(Some(limit));
        }
        let id = run_id(&self.board, &self.args, self.intent.as_deref(), self.of.revision);
        let (base, mut plan) = self.prepare(job).map_err(|error| out_of_time(job, error))?;
        plan.experiment = experiment;
        let (routed, _) = route(&plan, &base, &self.inputs, None, job)?;
        let mut routed = follow_up(&plan, &base, Some(&self.board), &self.inputs, routed, &self.args, None, job);
        routed.output["preset"] = super::pcb_route_contract::preset(&self.args);
        Ok(Autorouted::new(routed, self.of, &self.args, id))
    }
}

pub(super) const MERGE_AUTOROUTED: CommandDef = CommandDef {
    name: "board.merge_autorouted",
    effects: &[],
    title: "Autoroute",
    description: "Internal: puts the tracks that a background autoroute made (`Engine::hand_over_autorouted`) into the board as one undo step. It fails without them. With `nets`, only the routes of those nets are put on the board; a run that allowed existing tracks to move cannot be kept in part.",
    args: &[ArgDef::new("nets", ArgKind::Texts, "Net names to keep: only the routes of these nets are put on the board. Without it, or with every net of the run, the whole run is kept.")],
    kicad_actions: &[],
    run: merge_autorouted,
};

pub(super) const AUTOROUTE_ACCEPT: CommandDef = CommandDef {
    name: "board.autoroute_accept",
    effects: &[],
    title: "Accept autoroute",
    description: "Apply a held autoroute as one undo step, discard it or keep a subset. keep_and_reroute returns the next call without starting it. Run this command on its own. Example: {\"run_id\":\"<run_id>\",\"mode\":\"keep_and_reroute\",\"keep_nets\":[\"GND\"]}.",
    args: &[
        ArgDef::new("run_id", ArgKind::Text, "The run_id of the held autoroute (from a board.autoroute run with dry_run).").required(),
        ArgDef::new("mode", ArgKind::Text, "all applies the whole held run, discard drops it, keep_and_reroute applies only the routes selected by keep_nets or keep_regions_mm and returns the next call.").values(&["all", "discard", "keep_and_reroute"]).default(r#""all""#),
        ArgDef::new("keep_nets", ArgKind::Texts, "Only with mode keep_and_reroute: keep the routes of these net names. A route is kept if its net is named here or a keep_regions_mm rectangle contains it; omit both to keep none."),
        ArgDef::new("keep_regions_mm", ArgKind::Json, "Only with mode keep_and_reroute: keep a route if one box contains all its copper, given as [[x1,y1,x2,y2],...] in millimetres, such as [[10,10,30,20]]."),
    ],
    kicad_actions: &[],
    run: merge_autorouted,
};

impl Autorouted {
    fn new(mut routed: Routed, of: Stamp, args: &Args, id: Value) -> Self {
        routed.open.request = request(args);
        routed.output["run_id"] = match routed.output["continued"].as_str() {
            Some(from) => json!(&sha256_hex(format!("{id}{from}").as_bytes())[..12]),
            None => id,
        };
        routed.output["held"] = json!(true);
        Self { routed, of, dry_run: args.bool("dry_run") }
    }
}

fn hold(commit: &mut Commit, routed: Routed, args: &Args, id: Option<Value>) -> Result<(), CommandError> {
    let (Some(of), Some(id)) = (commit.route_stamp.clone(), id) else {
        return Err(CommandError::Refused("Run a dry autoroute on its own.".into()));
    };
    let done = Arc::new(Autorouted::new(routed, of, args, id));
    let mut output = done.output().clone();
    offer(commit, &done.routed.open, &mut output, Some(done.clone()))?;
    commit.output(output);
    commit.pending_autoroute = Some(done);
    Ok(())
}

fn merge_autorouted(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let done = commit.pending_autoroute.take().ok_or_else(|| CommandError::Refused("no autoroute result waits".into()))?;
    if Some(&done.of) != commit.route_stamp.as_ref() {
        return Err(CommandError::Refused("the board changed since the run; run again".into()));
    }
    let accept = args.declares("run_id");
    if done.dry_run && !accept {
        return Err(CommandError::Refused("Use board.autoroute_accept with the run_id of this dry run.".into()));
    }
    let board = commit.design().pcb();
    let mask = super::pcb_route_protect::Protect::read(board, args)?;
    let names = if accept {
        if done.output()["run_id"] != args.text("run_id") {
            return Err(CommandError::Refused("run_id does not match the held autoroute".into()));
        }
        if args.text("mode") != "keep_and_reroute" && (args.opt_texts("keep_nets").is_some() || args.opt_json("keep_regions_mm").is_some()) {
            return Err(CommandError::Refused("Use keep_and_reroute to select nets or regions.".into()));
        }
        if args.text("mode") == "discard" {
            commit.output(json!({"discarded":true,"held":false}));
            return Ok(());
        }
        None
    } else {
        args.opt_texts("nets")
    };
    let selective = if accept { args.text("mode") == "keep_and_reroute" } else { names.is_some() };
    let selected: BTreeSet<_> = done.entries().iter()
        .filter(|entry| !selective || names.map_or_else(|| mask.selects(board, entry), |names| names.contains(&entry.net_name)))
        .map(|entry| entry.net).collect();
    let partial = selected.len() < done.entries().len();
    if selective && done.routed.repair.is_some() {
        return Err(CommandError::Refused("Keep or discard the whole repair.".into()));
    }
    if partial && done.shoved() {
        let by_retry = done.output()["retry"]["moved"].as_u64().is_some_and(|moved| moved > 0) && done.routed.open.request["shove"] != true;
        let why = if by_retry { "A retry moved tracks to make room" } else { "You allowed existing tracks to move" };
        return Err(CommandError::Refused(format!("{why}. Keep or discard the whole run.")));
    }
    let changes = if partial {
        done.entries().iter().filter(|entry| selected.contains(&entry.net)).flat_map(|entry| entry.changes.iter().cloned()).collect()
    } else {
        done.routed.changes.clone()
    };
    let open = if accept || partial { Open::default() } else { done.routed.open.clone() };
    let mut routed = Routed { repair: done.routed.repair, changes, entries: Vec::new(), shoved: done.shoved(), output: done.output().clone(), open };
    if accept || partial {
        let mut kept = BTreeSet::new();
        let mut reroute = BTreeSet::new();
        for entry in done.entries() {
            if selected.contains(&entry.net) {
                kept.insert(&entry.net_name);
            } else {
                reroute.insert(entry.net_name.as_str());
            }
        }
        for field in ["failed", "not_tried"] {
            for row in rows_of(done.output(), field) {
                if let Some(net) = row["net"].as_str() {
                    reroute.insert(net);
                }
            }
        }
        routed.output = json!({"kept":kept,"reroute_nets":reroute,"held":false});
        if routed.repair.is_some() {
            routed.output["repair"] = done.output()["repair"].clone();
        }
        if !accept {
            for field in ["failed", "not_tried", "skipped"] {
                routed.output[field] = done.output()[field].clone();
            }
        }
        if !reroute.is_empty() {
            let request = &done.routed.open.request;
            let mut next = compact(request);
            let protected: BTreeSet<&str> = rows_of(&request, "keep_nets").filter_map(Value::as_str).chain(kept.iter().map(|name| name.as_str())).collect();
            if !next.contains_key("items") && !next.contains_key("region_mm") {
                next.insert("nets".into(), json!(reroute));
            }
            next.insert("keep_nets".into(), json!(protected));
            routed.output["next"] = json!(format!("board.autoroute {}", Value::Object(next)));
        }
    } else if let Some(output) = routed.output.as_object_mut() {
        output.remove("held");
    }
    if routed.repair.is_some() {
        return super::pcb_route_repair::apply_repair(commit,routed);
    }
    let before = (partial && !routed.changes.is_empty()).then(|| board.clone());
    let stale = !routed.changes.is_empty() && board.zones.iter().any(|zone| !zone.is_rule_area);
    land(commit, routed, accept || partial, stale)?;
    if let Some(before) = before {
        let inputs = RouterInputs::of(commit.design(), commit.project(), None, None);
        super::pcb_route_verify::check_retained(commit.design().file(DocId::Board), &inputs, before, commit.design().pcb())?;
    }
    Ok(())
}

fn drop_stale(board: &Board, changes: &mut Vec<BoardChange>) -> Vec<String> {
    let mut known: HashSet<Kiid> = board.tracks.iter().map(BoardTrack::uuid).chain(board.footprints.iter().map(|footprint| footprint.uuid)).collect();
    let mut stale = Vec::new();
    changes.retain(|change| {
        let (id, found) = match change {
            BoardChange::Add { item, .. } => {
                known.insert(item.uuid());
                (item.uuid(), true)
            }
            BoardChange::Remove(uuid) => (*uuid, known.remove(uuid)),
            BoardChange::Modify(item) => (item.uuid(), known.contains(&item.uuid())),
            BoardChange::MoveFootprint { uuid, .. } => (*uuid, known.contains(uuid)),
        };
        if !found {
            stale.push(id.to_string());
        }
        found
    });
    stale
}

fn affected_pours(commit: &Commit, changes: &[BoardChange]) -> Option<Vec<u32>> {
    let board = commit.design().pcb();
    if !commit.pours_current || board.zones.iter().any(|zone| super::pcb_route_auto::planes::needs_fill(zone, board.enabled_layers)) {
        return None;
    }
    let mut layers = crate::pcb::layer::Lset::default();
    let mut nets = BTreeSet::new();
    for change in changes {
        let BoardChange::Add { item: BoardTrack::Track(track), .. } = change else { return None };
        layers.set(track.layer);
        nets.insert(track.net);
    }
    if crate::pcb::drc::incremental::teardrops_possible(board, commit.project_file().ok()) {
        return None;
    }
    let mut active = BTreeSet::new();
    loop {
        let count = active.len();
        let mut all = 0;
        for (index, zone) in board.zones.iter().enumerate().filter(|(_, z)| !z.is_rule_area) {
            all += 1;
            if (layers.and(zone.layers).any() || nets.contains(&zone.net)) && active.insert(index as u32) {
                layers = layers.or(zone.layers);
                nets.insert(zone.net);
            }
        }
        if active.len() == all {
            return None;
        }
        if active.len() == count {
            return Some(active.into_iter().collect());
        }
    }
}

fn land(commit: &mut Commit, routed: Routed, strict: bool, refill: bool) -> Result<(), CommandError> {
    let open = routed.open.clone();
    let subset = if refill { affected_pours(commit, &routed.changes) } else { None };
    let mut output = keep(commit, routed, strict)?;
    let mut fill = None;
    if refill {
        super::zone_merge::fill(commit, ProgressReporter::new(1), subset.as_deref())?;
        fill = commit.take_output();
    }
    let board = commit.design().pcb();
    let joins = Joins::new(board);
    let nets = open.request["nets"].as_array().map(|names| names.iter().filter_map(Value::as_str).collect::<BTreeSet<_>>());
    let mut total = 0;
    let mut remaining = 0;
    for net in joins.unconnected_nets() {
        total += 1;
        if nets.as_ref().is_none_or(|names| names.contains(board.net_name(net))) {
            remaining += 1;
        }
    }
    output["board_opens"] = json!(total);
    if nets.is_some() {
        output["net_opens"] = json!(remaining);
    }
    if remaining > 0 && open.request.is_object() && ["items", "region_mm", "moved"].iter().all(|key| open.request[key].is_null())
        && output["open_by"].is_null() && output["stopped"].is_null() && rows_of(&output, "skipped").next().is_none()
    {
        let next = if !refill && rows_of(&output, "warnings").any(|row| row["code"] == "zones_filled_before_search") {
            "The search used fresh pours, but the board still has its old fills. Refill with zone.fill and check board.ratsnest."
        } else {
            "Check board.ratsnest for connections still open on the resulting board."
        };
        output["open_by"] = json!({"remaining":remaining,"next":next});
    }
    output["board_copper"] = super::pcb_route_report::board_copper(board);
    offer(commit, &open, &mut output, None)?;
    advise(commit, &open, &joins, &mut output);
    commit.output(output);
    if let Some(fill) = fill {
        commit.output(fill);
    }
    Ok(())
}

fn keep(commit: &mut Commit, mut routed: Routed, strict: bool) -> Result<Value, CommandError> {
    let stale = drop_stale(commit.design().pcb(), &mut routed.changes);
    if strict && !stale.is_empty() {
        return Err(CommandError::Refused("the board changed since the run; run again".into()));
    }
    if !stale.is_empty() {
        routed.output["not_applied"] = json!(stale);
    }
    super::pcb_route::apply(commit, routed.changes)?;
    Ok(routed.output)
}

fn run_id(board: &Board, args: &Args, intent: Option<&super::pcb_route_intent::DesignIntent>, revision_number: u64) -> Value {
    let revision = intent.map_or("", |i| i.revision.as_str());
    let board_id = sha256_hex(crate::pcb::write_board(board).as_bytes());
    let mut canonical = BTreeMap::new();
    for def in AUTOROUTE.args {
        let key = def.name;
        let value = match def.kind {
            ArgKind::Bool => json!(args.bool(key)),
            ArgKind::Integer => json!(args.opt_int(key)),
            ArgKind::Ids => json!(args.opt_ids(key).map(|ids| ids.iter().map(Kiid::to_string).collect::<Vec<_>>())),
            ArgKind::Text => json!(args.opt_text(key)),
            ArgKind::Texts => json!(args.opt_texts(key)),
            ArgKind::Json => json!(args.opt_json(key)),
            _ => unreachable!("unsupported autoroute argument {key}"),
        };
        canonical.insert(key, value);
    }
    let chosen: Vec<&str> = ["shove", "plane_cost"].into_iter().filter(|key| caller_set(args, key)).collect();
    if !chosen.is_empty() {
        canonical.insert("caller_set", json!(chosen));
    }
    let key = json!([board_id, revision_number, canonical, revision]).to_string();
    json!(&sha256_hex(key.as_bytes())[..12])
}

const CONTINUATION_LIFE: Duration = Duration::from_secs(30 * 60);
const CONTINUATIONS_KEPT: usize = 4;
const LONGEST_SEARCH: i64 = 900;
const NETS_NAMED: usize = 20;

#[derive(Debug, Clone, Copy)]
struct Want {
    net: i32,
    source: Kiid,
    target: Kiid,
    from: V2,
    to: V2,
    length: i64,
}

impl Want {
    fn of(board: &Board, connection: &Connection) -> Want {
        Want { net: connection.net, source: board.item_uuid(connection.source), target: board.item_uuid(connection.target), from: connection.from, to: connection.to, length: connection.length }
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Open {
    request: Value,
    untried: Vec<Want>,
    retriable: Vec<Want>,
    carried: Vec<Want>,
    stalled: bool,
}

impl Open {
    pub(super) fn of(board: &Board, connections: &[Connection], untried: &[NotTried], failed: &BTreeMap<usize, String>, rows: &[Value], cut: &BTreeSet<usize>) -> Open {
        let want = |index: usize| Want::of(board, &connections[index]);
        let (unfinished, retriable): (Vec<usize>, Vec<usize>) = failed.keys().zip(rows).filter(|(_, row)| !blocked(row)).map(|(&index, _)| index).partition(|index| cut.contains(index));
        Open {
            untried: untried.iter().map(|row| row.index).chain(unfinished).map(want).collect(),
            retriable: retriable.into_iter().map(want).collect(),
            ..Open::default()
        }
    }
}

#[derive(Debug)]
pub(super) struct Continuation {
    id: String,
    open: Open,
    intent: String,
    file: PathBuf,
    board: String,
    rules: String,
    held: Option<Arc<Autorouted>>,
    pub(super) expires: Instant,
}

impl Continuation {
    pub(super) fn seal(&mut self, design: &Design, project: Option<&Project>) {
        if self.board.is_empty()
            && let Some((_, board)) = &design.board
        {
            self.board = board_digest(board);
            self.rules = rules_digest(design, project);
        }
    }
}

fn request(args: &Args) -> Value {
    let mut out = Map::new();
    for def in AUTOROUTE.args {
        if matches!(def.name, "continue_id" | "intent_rev") || matches!(def.name, "shove" | "plane_cost") && !caller_set(args, def.name) {
            continue;
        }
        let value = match def.kind {
            ArgKind::Bool => Some(json!(args.bool(def.name))),
            ArgKind::Integer => args.opt_int(def.name).map(|value| json!(value)),
            ArgKind::Ids => args.opt_ids(def.name).map(|ids| json!(ids.iter().map(Kiid::to_string).collect::<Vec<_>>())),
            ArgKind::Text => args.opt_text(def.name).map(|value| json!(value)),
            ArgKind::Texts => args.opt_texts(def.name).map(|value| json!(value)),
            ArgKind::Json => args.opt_json(def.name).cloned(),
            _ => unreachable!("unsupported autoroute argument {}", def.name),
        };
        if let Some(value) = value {
            out.insert(def.name.into(), value);
        }
    }
    Value::Object(out)
}

fn blocked(row: &Value) -> bool {
    matches!(row["kind"].as_str(), Some("no_pad_layer" | "rule_forbids"))
}

fn classify(output: &mut Value) {
    let failed = rows_of(output, "failed").count();
    let barred = rows_of(output, "failed").filter(|row| blocked(row)).count();
    let untried = output["not_tried_count"].as_u64().unwrap_or(0);
    if failed > 0 || untried > 0 {
        output["open_by"] = json!({"untried": untried, "attempted": failed - barred, "blocked": barred});
    }
}

fn locate(board: &Board, wants: &[Want]) -> Vec<Option<Connection>> {
    let pads = board.footprints.iter().enumerate().flat_map(|(footprint, item)| {
        item.pads.iter().enumerate().map(move |(pad, item)| (item.uuid, ItemRef::Pad { footprint: footprint as u32, pad: pad as u32 }))
    });
    let tracks = board.tracks.iter().enumerate().map(|(index, item)| (item.uuid(), ItemRef::Track(index as u32)));
    let zones = board.zones.iter().enumerate().map(|(index, zone)| (zone.uuid, ItemRef::Zone(index as u32)));
    let items: HashMap<Kiid, ItemRef> = pads.chain(tracks).chain(zones).collect();
    wants
        .iter()
        .map(|want| Some(Connection { net: want.net, source: *items.get(&want.source)?, target: *items.get(&want.target)?, from: want.from, to: want.to, length: want.length }))
        .collect()
}

fn made(board: &Board, wants: &[Want], joins: &Joins) -> Vec<bool> {
    locate(board, wants)
        .into_iter()
        .map(|connection| connection.is_some_and(|connection| joins.joined(connection.source, connection.target)))
        .collect()
}

fn restrict(plan: &mut Plan, board: &Board, wants: &[Want]) -> bool {
    let Some(found) = locate(board, wants).into_iter().collect::<Option<Vec<_>>>() else { return false };
    let joins = Joins::new(board);
    let connections: Vec<Connection> = found.into_iter().filter(|c| !joins.joined(c.source, c.target)).collect();
    let middle = search_layers(board);
    let planes = plan.planes().to_vec();
    plan.layers_for = connections
        .iter()
        .map(|connection| Layers { source: layers_of(board, connection.source), target: layers_of(board, connection.target), middle: middle.clone(), planes: planes.clone(), vias: plan.vias, bias: None, avoid_pour: None })
        .collect();
    plan.connections = connections;
    plan.searched = middle;
    plan.limit_layers();
    plan.plane_nets.retain(|net| plan.connections.iter().any(|connection| connection.net == *net));
    plan.skipped.clear();
    !plan.connections.is_empty()
}

fn board_digest(board: &Board) -> String {
    sha256_hex(crate::pcb::write_board(board).as_bytes())
}

fn rules_digest(design: &Design, project: Option<&Project>) -> String {
    let rules = design.rules_source();
    let project = project.and_then(|project| serde_json::from_str::<Value>(&project.file.write()).ok());
    let parts = ["/board/design_settings", "/net_settings", "/component_class_settings", "/tuning_profiles", "/text_variables"].map(|pointer| project.as_ref().and_then(|project| project.pointer(pointer)));
    sha256_hex(json!([rules.name, rules.text, parts]).to_string().as_bytes())
}

fn compact(request: &Value) -> Map<String, Value> {
    let plain = super::pcb_route_contract::parse(&Value::Null).map(|args| self::request(&args)).unwrap_or_default();
    let preset = request["preset"] != plain["preset"];
    let mut args = request.as_object().cloned().unwrap_or_default();
    args.retain(|key, value| key != "scope" && (plain.get(key) != Some(&*value) || preset && matches!(key.as_str(), "check" | "variants" | "dfm" | "max_seconds")));
    args
}

fn advise(commit: &Commit, open: &Open, joins: &Joins, output: &mut Value) {
    if !output["continue_id"].is_null() || output["stopped"] == "discarded" || open.request.is_null() || open.request.get("moved").is_some() {
        return;
    }
    let mut args = compact(&open.request);
    let next = if output["stopped"].is_string() && !open.untried.is_empty() {
        if output["stopped"] == "time_limit" && open.stalled && open.request["max_seconds"].as_i64().is_some_and(|given| given >= LONGEST_SEARCH) {
            json!(format!("No connection was searched in {LONGEST_SEARCH} s. Route fewer: pass nets or region_mm."))
        } else {
            json!({"command": "board.autoroute", "args": args})
        }
    } else {
        let Some((_, board)) = &commit.design().board else { return };
        let fresh: &[Want] = if output["retry"].is_null() { &open.retriable } else { &[] };
        let wants: Vec<Want> = fresh.iter().chain(&open.carried).copied().collect();
        if wants.is_empty() {
            return;
        }
        let nets: BTreeSet<&str> = wants.iter().zip(made(board, &wants, joins)).filter(|(_, made)| !made).map(|(want, _)| board.net_name(want.net)).collect();
        if nets.is_empty() {
            return;
        }
        if nets.len() <= NETS_NAMED && !args.contains_key("items") && !args.contains_key("region_mm") {
            args.insert("nets".into(), json!(nets));
        }
        args.insert("retry".into(), json!(true));
        json!({"command": "board.autoroute", "args": args})
    };
    output["open_by"]["next"] = next;
}

fn offer(commit: &mut Commit, open: &Open, output: &mut Value, held: Option<Arc<Autorouted>>) -> Result<(), CommandError> {
    let Some((_, revision)) = commit.resume_at.filter(|(index, _)| *index == commit.current_call) else { return Ok(()) };
    if open.untried.is_empty() || open.request.get("moved").is_some() || output["stopped"].as_str().is_none_or(|why| why == "discarded") {
        return Ok(());
    }
    let given = open.request["max_seconds"].as_i64().unwrap_or(0);
    let starved = output["stopped"] == "time_limit" && open.stalled;
    if starved && given >= LONGEST_SEARCH {
        return Ok(());
    }
    let design = commit.design();
    let Some((_, board)) = &design.board else { return Ok(()) };
    let mut planning = (**board).clone();
    if let Some(held) = &held {
        apply_to_board(&mut planning, &held.routed.changes);
    }
    if locate(&planning, &open.untried).iter().any(Option::is_none) {
        return Ok(());
    }
    let args = super::pcb_route_contract::parse(&open.request)?;
    let inputs = RouterInputs::of(design, commit.staged_project().as_deref(), None, None);
    let intent = DesignIntent::read(design, &inputs, &args)?.map_or_else(String::new, |intent| intent.revision.clone());
    let ends: Vec<[String; 2]> = open.untried.iter().map(|want| [want.source.to_string(), want.target.to_string()]).collect();
    let key = json!([intent, open.request, ends, revision, held.is_some()]).to_string();
    let id = format!("c_{}", &sha256_hex(key.as_bytes())[..16]);
    let file = design.file(DocId::Board).to_path_buf();
    output["continue_id"] = json!(id);
    if starved && given > 0 {
        output["continue_max_seconds"] = json!((given * 2).min(LONGEST_SEARCH));
    }
    let continuation = Continuation { id, open: open.clone(), intent, file, board: String::new(), rules: String::new(), held, expires: Instant::now() + CONTINUATION_LIFE };
    commit.route_resumes.retain(|known| known.id != continuation.id);
    commit.route_resumes.push_front(Arc::new(continuation));
    commit.route_resumes.truncate(CONTINUATIONS_KEPT);
    Ok(())
}

fn stale(why: &str) -> CommandError {
    CommandError::Refused(format!("{why}; nothing was changed. Plan again: board.autoroute {{\"plan_only\":true}}"))
}

struct Resume {
    args: Args,
    known: Arc<Continuation>,
}

impl Resume {
    fn of(commit: &Commit, args: &Args) -> Result<Option<Resume>, CommandError> {
        let Some(id) = args.opt_text("continue_id") else { return Ok(None) };
        if commit.route_stamp.is_none() {
            return Err(CommandError::Refused("Run board.autoroute with continue_id on its own.".into()));
        }
        let known = commit.route_resumes.iter().find(|known| known.id == id).ok_or_else(|| stale("no continuation has this continue_id"))?;
        if Instant::now() >= known.expires {
            return Err(stale("this continue_id expired"));
        }
        let design = commit.design();
        let Some((_, board)) = &design.board else { return Err(stale("the design has no board")) };
        let file: &Path = design.file(DocId::Board);
        if file != known.file.as_path() {
            return Err(stale("this continue_id belongs to another project"));
        }
        if board_digest(board) != known.board {
            return Err(stale("the board changed since that run"));
        }
        if rules_digest(design, commit.project()) != known.rules {
            return Err(stale("the rules or project settings changed since that run"));
        }
        let mut request = known.open.request.clone();
        if args.int("max_seconds") > 0 {
            request["max_seconds"] = json!(args.int("max_seconds"));
        }
        Ok(Some(Resume { args: super::pcb_route_contract::parse(&request)?, known: known.clone() }))
    }

    fn planning(&self, board: &Board) -> Option<Board> {
        let held = self.known.held.as_ref()?;
        let mut staged = board.clone();
        apply_to_board(&mut staged, &held.routed.changes);
        Some(staged)
    }

    fn restrict(&self, plan: &mut Plan, board: &Board) -> Result<(), CommandError> {
        if plan.intent.as_ref().map_or("", |intent| intent.revision.as_str()) != self.known.intent {
            return Err(stale("the inferred constraints changed since that run"));
        }
        if !restrict(plan, board, &self.known.open.untried) {
            return Err(stale("no connection of that run is left to route"));
        }
        Ok(())
    }

    fn consume(&self, commit: &mut Commit) {
        commit.route_resumes.retain(|known| known.id != self.known.id);
    }
}

fn compose(first: &Routed, second: Routed, replaced: &[Want], add_time: bool) -> Routed {
    let mut out = first.clone();
    let total = |key: &str| first.output[key].as_i64().unwrap_or(0) + second.output[key].as_i64().unwrap_or(0);
    for key in ["routed", "vias", "length_nm"] {
        out.output[key] = json!(total(key));
    }
    out.output["elapsed_ms"] = if add_time { json!(total("elapsed_ms")) } else { second.output["elapsed_ms"].clone() };
    let superseded = |row: &Value| replaced.iter().any(|want| row["at"] == json!([want.from.x, want.from.y]) && row["to"] == json!([want.to.x, want.to.y]));
    let failed: Vec<Value> = rows_of(&first.output, "failed").filter(|row| !superseded(row)).chain(rows_of(&second.output, "failed")).cloned().collect();
    out.output["failed"] = Value::Array(failed);
    for key in ["narrowed", "passes", "warnings", "pairs", "vias_short"] {
        let both: Vec<Value> = rows_of(&first.output, key).chain(rows_of(&second.output, key)).cloned().collect();
        if !both.is_empty() {
            out.output[key] = Value::Array(both);
        }
    }
    for key in ["not_tried", "not_tried_count", "stopped", "cancelled"] {
        out.output[key] = second.output[key].clone();
    }
    for key in ["unjoined", "dangling_removed"] {
        out.output["read_back"][key] = json!(first.output["read_back"][key].as_u64().unwrap_or(0) + second.output["read_back"][key].as_u64().unwrap_or(0));
    }
    for key in ["relaxed", "analog_close"] {
        let both: Vec<Value> = [&first.output, &second.output].into_iter().flat_map(|output| output["intent"][key].as_array().into_iter().flatten()).cloned().collect();
        if !both.is_empty() {
            out.output["intent"][key] = Value::Array(both);
        }
    }
    out.changes.extend(second.changes);
    for entry in second.entries {
        match out.entries.iter_mut().find(|known| known.net == entry.net) {
            Some(known) => {
                known.connections += entry.connections;
                known.changes.extend(entry.changes);
            }
            None => out.entries.push(entry),
        }
    }
    out.shoved |= second.shoved;
    out.open.untried = second.open.untried;
    out.open.retriable.retain(|want| !replaced.iter().any(|done| (done.from, done.to) == (want.from, want.to)));
    out.open.retriable.extend(second.open.retriable);
    out
}

fn follow_up(plan: &Plan, base: &Board, source: Option<&Board>, inputs: &RouterInputs, routed: Routed, args: &Args, resumed: Option<&Resume>, job: &Job) -> Routed {
    let mut routed = ladder::retry(plan, base, source, inputs, routed, args, job);
    let stalled = routed.output["routed"] == 0 && routed.output["failed"].as_array().is_none_or(Vec::is_empty);
    if let Some(resumed) = resumed {
        let before = &resumed.known.open;
        if let Some(held) = &resumed.known.held {
            routed = compose(&held.routed, routed, &before.untried, true);
            routed.output["continued"] = json!(resumed.known.id);
        } else {
            routed.open.carried = before.retriable.iter().chain(&before.carried).copied().collect();
        }
    }
    routed.open.request = request(args);
    routed.open.stalled = stalled;
    classify(&mut routed.output);
    routed
}
