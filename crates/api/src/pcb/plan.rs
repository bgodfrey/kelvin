// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/api/api_pcb_plan.cpp: agents and the host read, propose,
// update, approve and check the routing plan of the board.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use kelvin_engine::core::typed_items::{SET_PLAN, Typed};
use kelvin_engine::core::{Call, Engine};
use kelvin_engine::pcb::design_settings::BoardDesignSettings;
use kelvin_engine::pcb::drc::describe::track_length;
use kelvin_engine::pcb::net_settings::NetSettings;
use kelvin_engine::pcb::plan::{describe_layer, layer_chip, marker_counts, Audit, BoardPlan, Group, PERSON, Progress, Status, TrackSpace};
use kelvin_engine::pcb::track::BoardTrack;
use serde_json::{json, Map, Value};

use super::info::validate_document;
use super::{board, PcbHandler};
use crate::editor::apply_typed_as;
use crate::kiapi::backplane::plan as bp;
use crate::kiapi::common::{ApiRequest, ApiResponseStatus, ApiStatusCode};
use crate::server::{bad_request, run, status, ApiResult};

const EDITS: [&str; 2] = ["ProposePlan", "UpdatePlan"];
const ARRAYS: [(&str, &str, &str); 6] =
    [("corridor", "corridors", "c"), ("plane", "planes", "p"), ("group", "groups", "g"), ("split", "splits", "s"), ("note", "notes", "n"), ("constraint", "constraints", "k")];

pub(super) struct Change<'a> {
    pub client: &'a str,
    pub label: &'a str,
    pub op: &'a str,
    pub items: Vec<String>,
}

fn is_agent(client: &str) -> bool {
    client.starts_with("agent:")
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn find(doc: &Value, id: &str) -> Option<(&'static str, usize)> {
    ARRAYS.iter().find_map(|&(_, array, _)| doc[array].as_array()?.iter().position(|item| text(item, "id") == id).map(|index| (array, index)))
}

fn merge_patch(target: &mut Value, patch: &Value) {
    let Some(fields) = patch.as_object() else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = json!({});
    }
    for (key, value) in fields {
        if value.is_null() {
            target.as_object_mut().expect("the target is an object").remove(key);
        } else {
            merge_patch(&mut target[key], value);
        }
    }
}

pub(super) fn audit(engine: &Engine, plan: &BoardPlan) -> Result<(Audit, Progress), ApiResponseStatus> {
    let (_, board) = board(engine)?;
    let project = engine.project.as_ref().map(|project| &project.file);
    let design = BoardDesignSettings::load(project, board);
    let space = TrackSpace::of(&NetSettings::load(project, &board.legacy), design.track_min_width, design.min_clearance);
    let audit = Audit::run(plan, board, space);
    let progress = Progress::run(plan, board, engine.design().connectivity(), &audit);
    Ok((audit, progress))
}

pub(super) fn plan(engine: &Engine) -> Result<Arc<BoardPlan>, ApiResponseStatus> {
    board(engine).map(|(_, board)| board.plan.clone())
}

fn answer(engine: &Engine) -> Result<bp::PlanResponse, ApiResponseStatus> {
    let plan = plan(engine)?;
    Ok(bp::PlanResponse { json: plan.to_json().to_string(), revision: plan.revision, in_plan_view: false })
}

fn put<T: Clone>(list: &mut Vec<T>, item: T, id_of: impl Fn(&T) -> &String, kept: impl Fn(&T) -> Option<&'static str>, outcome: &mut Outcome) {
    let id = id_of(&item).clone();
    match list.iter_mut().find(|existing| *id_of(existing) == id) {
        Some(existing) => {
            if let Some(why) = kept(existing) {
                outcome.reasons.insert(id, why.into());
                return;
            }
            *existing = item;
        }
        None => list.push(item),
    }
    outcome.applied.push(id);
}

#[derive(Default)]
struct Outcome {
    applied: Vec<String>,
    reasons: Map<String, Value>,
}

pub(super) const ZONE_PREFIX: &str = "plan:";
const POURED: &str = "a plane that is no longer in the plan was poured under this id: use another one";
const LOCKED: &str = "locked by the person";
const EDITED: &str = "edited by the person; their version stays";

fn kept(locked: bool, edited: bool) -> Option<&'static str> {
    if locked { Some(LOCKED) } else { edited.then_some(EDITED) }
}

fn proposed(status: Status) -> Status {
    if matches!(status, Status::Approved | Status::Verified | Status::Routing) { Status::Proposed } else { status }
}

fn merge_proposal(next: &mut BoardPlan, proposal: BoardPlan, client: &str, taken: &BTreeSet<String>) -> Outcome {
    let mut outcome = Outcome::default();
    let author = |given: String| if given.is_empty() || (given == PERSON && is_agent(client)) { client.to_string() } else { given };
    for group in proposal.groups {
        put(&mut next.groups, group, |g| &g.id, |old| kept(old.locked, false), &mut outcome);
    }
    for mut corridor in proposal.corridors {
        corridor.author = author(corridor.author);
        corridor.status = proposed(corridor.status);
        put(&mut next.corridors, corridor, |c| &c.id, |old| kept(old.locked, old.edited || old.author == PERSON), &mut outcome);
    }
    for mut plane in proposal.planes {
        if taken.contains(&plane.id) {
            outcome.reasons.insert(plane.id, POURED.into());
            continue;
        }
        plane.author = author(plane.author);
        plane.status = proposed(plane.status);
        put(&mut next.planes, plane, |p| &p.id, |old| kept(old.locked, old.edited || old.author == PERSON), &mut outcome);
    }
    for split in proposal.splits {
        put(&mut next.splits, split, |s| &s.id, |_| None, &mut outcome);
    }
    for mut note in proposal.notes {
        note.author = author(note.author);
        put(&mut next.notes, note, |n| &n.id, |old| kept(false, old.author == PERSON), &mut outcome);
    }
    for mut layer in proposal.layers {
        match next.layers.iter_mut().find(|existing| existing.layer == layer.layer) {
            Some(existing) => (existing.role, existing.note) = (layer.role, layer.note),
            None => {
                layer.status = Status::Proposed;
                next.layers.push(layer);
            }
        }
    }
    outcome
}

fn ask_again(next: &mut BoardPlan, current: &BoardPlan) {
    let same = |group: &Group| current.group(&group.id).is_some_and(|old| old.status != Status::Rejected && old.nets == group.nets);
    let changed: BTreeSet<String> = next.groups.iter().filter(|group| group.status != Status::Rejected && !same(group)).map(|group| group.id.clone()).collect();
    for corridor in next.corridors.iter_mut().filter(|corridor| changed.contains(&corridor.group)) {
        corridor.status = proposed(corridor.status);
    }
}

fn poured_ids(engine: &Engine) -> Result<BTreeSet<String>, ApiResponseStatus> {
    Ok(board(engine)?.1.zones.iter().filter_map(|zone| zone.name.strip_prefix(ZONE_PREFIX)).map(str::to_string).collect())
}

struct Editor<'a> {
    current: &'a BoardPlan,
    poured: BTreeSet<String>,
    client: &'a str,
    base: u64,
    doc: Value,
    outcome: Outcome,
}

impl Editor<'_> {
    fn refuse(&mut self, id: &str, why: impl Into<Value>) {
        self.outcome.reasons.insert(id.to_string(), why.into());
    }

    fn may_route(&self, id: &str) -> Result<bool, String> {
        let plan = BoardPlan::from_json(&self.doc)?;
        Ok(plan.corridor(id).is_some_and(|corridor| plan.corridor_approved(corridor)) || plan.plane(id).is_some_and(|plane| plan.plane_approved(plane)))
    }

    fn add(&mut self, id: &str, op: &Value) -> Result<(), String> {
        let kind = text(op, "kind");
        let place = ARRAYS.iter().find(|(name, _, _)| *name == kind);
        let (Some(&(_, array, prefix)), Some(mut item)) = (place, op.get("item").filter(|item| item.is_object()).cloned()) else {
            self.refuse(if id.is_empty() { "add" } else { id }, "add needs kind and item");
            return Ok(());
        };
        let mut new_id = text(&item, "id").to_string();
        if new_id.is_empty() || find(&self.doc, &new_id).is_some() || self.poured.contains(&new_id) {
            let is_free = |id: &String| find(&self.doc, id).is_none() && !self.poured.contains(id);
            new_id = (1..).map(|n| format!("{prefix}-{n}")).find(is_free).expect("the ids never run out");
            item["id"] = json!(new_id);
        }
        if is_agent(self.client) {
            item["author"] = json!(self.client);
            item["edited"] = json!(false);
            if matches!(text(&item, "status"), "approved" | "verified" | "routing") {
                item["status"] = json!("proposed");
            }
        }
        self.doc[array].as_array_mut().expect("a plan holds an array of each kind").push(item);
        self.outcome.applied.push(new_id);
        Ok(())
    }

    fn apply(&mut self, op: &Value) -> Result<(), String> {
        let (kind, id) = (text(op, "op"), text(op, "id"));
        if kind == "add" {
            return self.add(id, op);
        }
        let agent = is_agent(self.client);
        let Some((array, index)) = find(&self.doc, id) else {
            self.refuse(id, "no such item");
            return Ok(());
        };
        let item = &mut self.doc[array][index];
        if agent && item["locked"] == json!(true) {
            self.refuse(id, LOCKED);
            return Ok(());
        }
        if agent && self.current.person_changed_since(id, self.base) {
            self.refuse(id, format!("the person changed it after revision {}; get the plan again and keep their edit", self.base));
            return Ok(());
        }
        match kind {
            "set" => {
                let mut fields = op.get("fields").cloned().unwrap_or_else(|| json!({}));
                if let Some(fields) = fields.as_object_mut().filter(|_| agent) {
                    fields.retain(|key, _| !matches!(key.as_str(), "status" | "locked" | "edited" | "author" | "id"));
                }
                let approved = matches!(text(item, "status"), "approved" | "verified" | "routing");
                merge_patch(item, &fields);
                if !item.is_object() {
                    return Err("fields are a JSON object".to_string());
                }
                if agent && approved {
                    item["status"] = json!("proposed");
                }
            }
            "delete" if agent && text(item, "author") == PERSON => {
                self.refuse(id, "the person made it");
                return Ok(());
            }
            "delete" => {
                self.doc[array].as_array_mut().expect("the item is in this array").remove(index);
            }
            "status" => {
                let status = text(op, "status");
                if agent && matches!(status, "approved" | "verified") {
                    self.refuse(id, "approval is the person's (ApprovePlan); verification is VerifyPlan's");
                    return Ok(());
                }
                if agent && status == "routing" && !self.may_route(id)? {
                    self.refuse(id, "only what the person approved is routed");
                    return Ok(());
                }
                self.doc[array][index]["status"] = json!(status);
            }
            "progress" => {
                let count = |key: &str| op.get(key).and_then(Value::as_i64).unwrap_or_default();
                item["progress"] = json!({ "routed": count("routed"), "total": count("total"), "failed": count("failed") });
            }
            _ => {
                self.refuse(id, format!("unknown op '{kind}'"));
                return Ok(());
            }
        }
        self.outcome.applied.push(id.to_string());
        Ok(())
    }
}

#[derive(Default)]
struct Checked {
    unrouted: usize,
    drc: usize,
    lengths: Vec<f64>,
}

fn check(plan: &mut BoardPlan, engine: &Engine) -> Result<(Vec<String>, Value), ApiResponseStatus> {
    let (_, board) = board(engine)?;
    let mut lengths: BTreeMap<i32, f64> = BTreeMap::new();
    for track in board.tracks.iter() {
        if let BoardTrack::Track(track) = track {
            *lengths.entry(track.net).or_default() += track_length(track);
        }
    }
    let markers = marker_counts(board);
    let open: BTreeSet<i32> = engine.design().connectivity().map(|connectivity| connectivity.unconnected_edges().iter().map(|edge| edge.net).collect()).unwrap_or_default();
    let (mut verified, mut report) = (Vec::new(), Map::new());
    for group in &plan.groups {
        let mut checked = Checked::default();
        for (net, code) in group.nets.iter().filter_map(|net| board.find_net_by_name(net).map(|code| (net, code))) {
            checked.unrouted += usize::from(open.contains(&code));
            checked.drc += markers.get(net).copied().unwrap_or_default();
            checked.lengths.push(lengths.get(&code).copied().unwrap_or_default());
        }
        let shortest = checked.lengths.iter().copied().reduce(f64::min).unwrap_or_default();
        let longest = checked.lengths.iter().copied().fold(0.0, f64::max);
        let skew = (longest - shortest) / 1e6;
        let (shortest, longest) = (shortest / 1e6, longest / 1e6);
        let within = |limit: f64, value: f64| limit <= 0.0 || value <= limit;
        let ok = checked.unrouted == 0 && checked.drc == 0 && within(group.max_length, longest) && within(group.max_skew, skew);
        report.insert(group.id.clone(), json!({ "ok": ok, "drc": checked.drc, "unrouted": checked.unrouted, "min_length": shortest, "max_length": longest, "skew": skew }));
        for corridor in plan.corridors.iter_mut().filter(|corridor| corridor.group == group.id) {
            if ok && matches!(corridor.status, Status::Routed | Status::Verified) {
                corridor.status = Status::Verified;
                verified.push(corridor.id.clone());
            } else if corridor.status == Status::Verified {
                corridor.status = Status::Routed;
            }
        }
    }
    for plane in plan.planes.iter_mut().filter(|plane| plane.status == Status::Routed && !markers.contains_key(&plane.net)) {
        plane.status = Status::Verified;
        verified.push(plane.id.clone());
    }
    Ok((verified, Value::Object(report)))
}

impl PcbHandler {
    pub(super) fn handle_plan(&mut self, name: &str, request: &ApiRequest, engine: &mut Engine) -> Option<ApiResult> {
        if self.session.plan_view.1 && EDITS.contains(&name) {
            return Some(Err(status(ApiStatusCode::AsBusy, "the person is dragging plan items; retry in a moment")));
        }
        Some(match name {
            "GetPlan" => run(request, |_, request: bp::GetPlan| {
                validate_document(engine, request.board.as_ref())?;
                get_plan(engine, request.derived).map(|plan| bp::PlanResponse { in_plan_view: self.session.plan_view.0, ..plan })
            }),
            "ProposePlan" => run(request, |client, request: bp::ProposePlan| {
                validate_document(engine, request.board.as_ref())?;
                self.propose_plan(engine, client, &request)
            }),
            "UpdatePlan" => run(request, |client, request: bp::UpdatePlan| {
                validate_document(engine, request.board.as_ref())?;
                self.update_plan(engine, client, &request)
            }),
            "ApprovePlan" => run(request, |client, request: bp::ApprovePlan| {
                validate_document(engine, request.board.as_ref())?;
                self.approve_plan(engine, client, &request)
            }),
            "StopPlanRouting" => run(request, |client, request: bp::StopPlanRouting| {
                validate_document(engine, request.board.as_ref())?;
                let mut next = (*plan(engine)?).clone();
                next.stop_routing();
                self.commit_plan(engine, next, Change { client, label: "Back to planning", op: "replan", items: Vec::new() })?;
                answer(engine)
            }),
            "RoutePlan" => run(request, |client, request: bp::RoutePlan| {
                validate_document(engine, request.board.as_ref())?;
                self.route_plan(engine, client, &request)
            }),
            "VerifyPlan" => run(request, |client, request: bp::VerifyPlan| {
                validate_document(engine, request.board.as_ref())?;
                let mut next = (*plan(engine)?).clone();
                let (verified, report) = check(&mut next, engine)?;
                self.commit_plan(engine, next, Change { client, label: "Verify routing plan", op: "verify", items: verified.clone() })?;
                Ok(bp::VerifyPlanResponse { verified, report: report.to_string() })
            }),
            "SelectPlanItems" if !self.keep_reverted => run(request, |_, request: bp::SelectPlanItems| -> Result<bp::SelectPlanItemsResponse, _> {
                validate_document(engine, request.board.as_ref())?;
                Err(status(ApiStatusCode::AsUnimplemented, "SelectPlanItems is not available in headless mode"))
            }),
            _ => return None,
        })
    }

    pub(super) fn commit_plan(&self, engine: &mut Engine, next: BoardPlan, change: Change) -> Result<(), ApiResponseStatus> {
        let current = plan(engine)?;
        let actor = match change.client {
            "" if self.keep_reverted && change.op != "approve" && change.op != "reject" => "api",
            client if self.keep_reverted && client.starts_with("person:") => "",
            client => client,
        };
        let Some(next) = next.following(&current, actor, change.op, change.items) else { return Ok(()) };
        let calls = vec![Call { command: SET_PLAN.to_string(), args: json!({}) }];
        apply_typed_as(engine, change.client, change.label, calls, Typed { plan: Some(Arc::new(next)), ..Typed::default() })
    }

    fn propose_plan(&self, engine: &mut Engine, client: &str, request: &bp::ProposePlan) -> Result<bp::ProposePlanResponse, ApiResponseStatus> {
        let proposal = serde_json::from_str(&request.json).map_err(|error| error.to_string()).and_then(|value: Value| BoardPlan::from_json(&value));
        let proposal = proposal.map_err(|error| bad_request(format!("invalid plan: {error}")))?;
        let mut next = (*plan(engine)?).clone();
        let taken = poured_ids(engine)?.into_iter().filter(|id| next.plane(id).is_none()).collect();
        if request.mode() == bp::ProposeMode::PmReplaceProposed {
            let stays = |status, locked, edited, author: &str| status != Status::Proposed || locked || edited || author == PERSON;
            next.corridors.retain(|c| stays(c.status, c.locked, c.edited, &c.author));
            next.planes.retain(|p| stays(p.status, p.locked, p.edited, &p.author));
        }
        let Outcome { applied, reasons } = merge_proposal(&mut next, proposal, client, &taken);
        ask_again(&mut next, &*plan(engine)?);
        self.commit_plan(engine, next, Change { client, label: "Agent proposed a routing plan", op: "propose", items: applied.clone() })?;
        let refused = reasons.keys().cloned().collect();
        Ok(bp::ProposePlanResponse { revision: plan(engine)?.revision, applied, refused, reasons: Value::Object(reasons).to_string() })
    }

    fn update_plan(&self, engine: &mut Engine, client: &str, request: &bp::UpdatePlan) -> Result<bp::UpdatePlanResponse, ApiResponseStatus> {
        let ops: Value = serde_json::from_str(&request.ops).map_err(|error| bad_request(format!("ops are a JSON array: {error}")))?;
        let ops = ops.as_array().filter(|ops| ops.iter().all(Value::is_object)).ok_or_else(|| bad_request("ops are a JSON array"))?;
        let current = plan(engine)?;
        let base = if request.base == 0 { current.revision } else { request.base };
        let mut editor = Editor { current: &current, poured: poured_ids(engine)?, client, base, doc: current.to_json(), outcome: Outcome::default() };
        let next = ops.iter().try_for_each(|op| editor.apply(op)).and_then(|()| BoardPlan::from_json(&editor.doc));
        let mut next = next.map_err(|error| bad_request(format!("the ops make an invalid plan: {error}")))?;
        if is_agent(client) {
            ask_again(&mut next, &current);
        }
        let Outcome { applied, reasons } = editor.outcome;
        let label = if is_agent(client) { "Agent updated the routing plan" } else { "Updated the routing plan" };
        self.commit_plan(engine, next, Change { client, label, op: "update", items: applied.clone() })?;
        let refused = reasons.keys().cloned().collect();
        Ok(bp::UpdatePlanResponse { revision: plan(engine)?.revision, applied, refused, reasons: Value::Object(reasons).to_string() })
    }

    fn approve_plan(&self, engine: &mut Engine, client: &str, request: &bp::ApprovePlan) -> Result<bp::PlanResponse, ApiResponseStatus> {
        if is_agent(client) {
            return Err(bad_request("approval is the person's: ask them to approve it in KiCad or in Backplane"));
        }
        let mut next = (*plan(engine)?).clone();
        let (status, label, op) = if request.approve { (Status::Approved, "Approve routing plan", "approve") } else { (Status::Rejected, "Reject routing plan", "reject") };
        let mut items = Vec::new();
        if !request.layer.is_empty() {
            next.set_layer_status(&request.layer, status);
            items.push(request.layer.clone());
        }
        for id in &request.ids {
            if !next.set_item_status(id, status) {
                let Some(group) = next.groups.iter_mut().find(|group| group.id == *id) else { continue };
                group.status = status;
                for corridor in next.corridors.iter_mut().filter(|corridor| corridor.group == *id && corridor.status == Status::Proposed) {
                    corridor.status = status;
                }
            }
            items.push(id.clone());
        }
        self.commit_plan(engine, next, Change { client: "", label, op, items })?;
        answer(engine)
    }
}

fn get_plan(engine: &Engine, derived: bool) -> Result<bp::PlanResponse, ApiResponseStatus> {
    let plan = plan(engine)?;
    let mut out = plan.to_json();
    if !plan.load_error.is_empty() {
        out["load_error"] = json!(plan.load_error);
    }
    if derived {
        let (_, board) = board(engine)?;
        let layers = board.enabled_layers.cu_stack().into_iter();
        let stackup: Map<String, Value> = layers.map(|layer| (layer.name(), json!({ "chip": layer_chip(board, layer), "text": describe_layer(board, layer, None) }))).collect();
        let (audit, progress) = audit(engine, &plan)?;
        out["derived"] = json!({ "stackup": stackup, "audit": audit.to_json(), "progress": progress.to_json() });
    }
    Ok(bp::PlanResponse { json: out.to_string(), revision: plan.revision, in_plan_view: false })
}
