// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/api/api_handler_editor.cpp (checkForExclusive,
// isHeld, deferOp, ProcessDeferred, rebaseStale, raiseCollision, ResolveCollision, handleGetHolds and the holds in
// handleUpdateItems, handleDeleteItems and handleEndCommit) and common/api/api_server.cpp (isReadOnlyRequest, an open dialog).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use kelvin_engine::core::pcb_item_reads::{item_bounding_box, with_expr_board};
use kelvin_engine::core::{Engine, Notice, actor_for_client, now_ms};
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use prost_types::Any;
use serde_json::{Value, json};

use super::live::{Doc, Live, modified_by_person};
use crate::kiapi::backplane::coedit as co;
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::{ApiRequest, ApiRequestHeader, ApiResponseStatus, ApiStatusCode};
use crate::proto_merge::{item_id, position, three_way};
use crate::server::{ApiResult, ApiServer, bad_request, run, status};
use crate::utils::{pack_any, unpack_any};

const WAITS: &str = "the person is editing this item; your update is applied when they finish, rebased onto their edit";
const UNDER_A_DIALOG: [&str; 7] = [
    "kiapi.common.commands.CreateItems",
    "kiapi.common.commands.UpdateItems",
    "kiapi.common.commands.DeleteItems",
    "kiapi.common.commands.BeginCommit",
    "kiapi.common.commands.EndCommit",
    "kiapi.backplane.coedit.SetAgentActivity",
    "kiapi.backplane.coedit.EditCustomRules",
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Holds {
    pub dialog: Option<String>,
    pub exclusive: bool,
    pub reason: String,
    pub defer_deletes: bool,
    pub all_copper: bool,
    pub items: BTreeSet<Kiid>,
}

impl Holds {
    fn active(&self) -> bool {
        self.exclusive || self.defer_deletes || self.all_copper || !self.items.is_empty()
    }

    fn holds(&self, id: Kiid, live: &Live) -> bool {
        self.exclusive || self.items.contains(&id) || live.parent.is_some_and(|parent| self.items.contains(&parent)) || (self.all_copper && live.copper)
    }

    fn refusal(&self) -> Option<ApiResponseStatus> {
        self.exclusive.then(|| {
            let text = if self.reason.is_empty() {
                "KiCad is busy and cannot respond to API requests right now".to_owned()
            } else {
                format!("the person is in '{}', which rewrites the document; writes wait until it ends", self.reason)
            };
            status(ApiStatusCode::AsBusy, text)
        })
    }
}

#[derive(Clone)]
struct Waiting {
    connection: u64,
    client: String,
    doc: Doc,
    header: Option<ct::ItemHeader>,
    id: Kiid,
    update: Option<(Any, Any)>,
}

impl Waiting {
    fn op(&self) -> &'static str {
        if self.update.is_some() { "update" } else { "delete" }
    }
}

struct Collision {
    connection: u64,
    client: String,
    doc: Doc,
    header: Option<ct::ItemHeader>,
    id: Kiid,
    what: String,
    fields: Vec<String>,
    base: Any,
    agent: Any,
    person_at: u64,
}

#[derive(Clone)]
pub struct Beside {
    pub mine: Box2I,
    pub shift: V2,
    pub label: String,
}

#[derive(Default)]
pub struct Desk {
    editor: Option<[Holds; 2]>,
    waiting: Vec<Waiting>,
    staged: BTreeMap<(u64, String), Vec<Waiting>>,
    collisions: VecDeque<Collision>,
    both: Option<Beside>,
    unseen: bool,
}

impl Desk {
    pub fn connection_closed(&mut self, connection: u64) {
        self.staged.retain(|key, _| key.0 != connection);
    }
}

fn only_reads(name: &str) -> bool {
    if let Some(embed) = name.strip_prefix("kiapi.backplane.embed.") {
        return !["Close", "SelectItems", "ReloadDocument", "ResolveConflict", "CommentSelection"].contains(&embed);
    }
    let name = name.rsplit('.').next().unwrap_or_default();
    ["Get", "List", "Ping", "HitTest", "Check", "Expand"].iter().any(|prefix| name.starts_with(prefix))
}

fn verb(fields: &[String]) -> String {
    let known = |field: &String| {
        Some(match field.as_str() {
            "position" => "move",
            "orientation" => "rotate",
            "layer" => "move to another layer",
            _ => return None,
        })
    };
    fields.iter().find_map(known).map_or_else(|| format!("change {} of", fields.join(", ")), str::to_owned)
}

fn ago(at: u64) -> String {
    match now_ms().saturating_sub(at) / 1000 {
        ..60 => "just now".to_owned(),
        seconds @ 60..3600 => format!("{} min ago", seconds / 60),
        seconds => format!("{} h ago", seconds / 3600),
    }
}

impl Collision {
    fn text(&self) -> String {
        format!("{} wants to {} {}; you changed it {}.", self.client.replace("agent:", "Agent "), verb(&self.fields), self.what, ago(self.person_at))
    }
}

fn post(engine: &Engine, kind: &'static str, actor: &str, doc: Doc, details: Value) {
    engine.coedit().log().post(Notice { kind, actor: actor.to_owned(), doc: doc.name(), details });
}

fn request_of<M: prost::Name>(client: &str, message: &M) -> ApiRequest {
    ApiRequest { header: Some(ApiRequestHeader { client_name: client.to_owned(), ..Default::default() }), message: Some(pack_any(message)) }
}

fn answer<M: prost::Name + Default>(result: ApiResult) -> Result<M, ApiResponseStatus> {
    let response = result?;
    match response.message.as_ref().and_then(unpack_any) {
        Some(message) => Ok(message),
        None => Err(response.status.unwrap_or_default()),
    }
}

impl ApiServer {
    pub fn set_holds(&mut self, board_and_schematic: Option<[Holds; 2]>) {
        self.desk.editor = board_and_schematic;
    }

    fn holds(&self, doc: Doc) -> Holds {
        self.desk.editor.as_ref().map(|editor| editor[doc as usize].clone()).unwrap_or_default()
    }

    pub(crate) fn dispatch_beside_the_person(&mut self, connection: u64, request: &ApiRequest) -> ApiResult {
        let url = request.message.as_ref().map_or("", |message| message.type_url.as_str());
        let name = url.rsplit_once('/').map_or("", |(_, name)| name);
        if self.desk.editor.is_none() || only_reads(name) {
            return self.dispatch(connection, request);
        }
        let dialog = [Doc::Pcb, Doc::Sch].into_iter().map(|doc| self.holds(doc)).find(|holds| holds.dialog.is_some());
        if let Some(Holds { dialog: Some(title), exclusive, .. }) = dialog
            && (exclusive || !UNDER_A_DIALOG.contains(&name))
        {
            return Err(status(ApiStatusCode::AsBusy, format!("KiCad is showing the dialog '{title}'; only reads and item edits are served until it is closed")));
        }
        match name {
            "kiapi.common.commands.UpdateItems" => self.update_items(connection, request),
            "kiapi.common.commands.DeleteItems" => self.delete_items(connection, request),
            "kiapi.common.commands.EndCommit" => self.end_commit(connection, request),
            _ => self.dispatch(connection, request),
        }
    }

    fn defer(&mut self, op: Waiting) {
        post(&self.engine, "deferred", &op.client, op.doc, json!({ "op": op.op(), "item": op.id.to_string() }));
        self.desk.waiting.push(op);
    }

    fn in_commit(&self, doc: Doc, connection: u64, client: &str) -> bool {
        match doc {
            Doc::Pcb => self.pcb.as_ref().is_some_and(|pcb| pcb.commits.is_active(connection, client)),
            Doc::Sch => self.sch.as_ref().is_some_and(|sch| sch.commits.is_active(connection, client)),
        }
    }

    fn update_items(&mut self, connection: u64, request: &ApiRequest) -> ApiResult {
        let Some((doc, asked)) = request.message.as_ref().and_then(unpack_any::<cmd::UpdateItems>).and_then(|asked| Some((Doc::of(asked.header.as_ref()?.document.as_ref())?, asked))) else {
            return self.dispatch(connection, request);
        };
        let holds = self.holds(doc);
        if let Some(refusal) = holds.refusal() {
            return Err(refusal);
        }
        let client = request.header.as_ref().map_or(String::new(), |header| header.client_name.clone());
        let staging = self.in_commit(doc, connection, &client);
        let (mut now, mut later) = (Vec::new(), Vec::new());
        for item in asked.items {
            let live = item_id(&item).and_then(|id| Some((id, self.live(doc, asked.header.as_ref(), id)?)));
            let Some((id, live)) = live else {
                now.push(item);
                continue;
            };
            let op = Waiting { connection, client: client.clone(), doc, header: asked.header.clone(), id, update: Some((live.packed.clone(), item.clone())) };
            if holds.holds(id, &live) || (holds.defer_deletes && live.replaced) {
                later.push(op);
                continue;
            }
            if staging {
                self.desk.staged.entry((connection, client.clone())).or_default().push(op);
            }
            now.push(self.rebase_stale(connection, &client, doc, asked.header.as_ref(), id, &live, item));
        }
        let mut response = cmd::UpdateItemsResponse { header: None, status: ct::ItemRequestStatus::IrsOk as i32, updated_items: Vec::new() };
        if !now.is_empty() || later.is_empty() {
            let message = cmd::UpdateItems { header: asked.header, items: now };
            response = answer(self.dispatch(connection, &ApiRequest { header: request.header.clone(), message: Some(pack_any(&message)) }))?;
        }
        for op in later {
            let waits = cmd::ItemStatus { code: cmd::ItemStatusCode::IscDeferred as i32, error_message: WAITS.to_owned() };
            response.updated_items.push(cmd::ItemUpdateResult { status: Some(waits), item: op.update.as_ref().map(|(_, agent)| agent.clone()) });
            self.defer(op);
        }
        run(request, |_, _: cmd::UpdateItems| Ok(response))
    }

    fn delete_items(&mut self, connection: u64, request: &ApiRequest) -> ApiResult {
        let Some((doc, asked)) = request.message.as_ref().and_then(unpack_any::<cmd::DeleteItems>).and_then(|asked| Some((Doc::of(asked.header.as_ref()?.document.as_ref())?, asked))) else {
            return self.dispatch(connection, request);
        };
        let holds = self.holds(doc);
        if let Some(refusal) = holds.refusal() {
            return Err(refusal);
        }
        let client = request.header.as_ref().map_or(String::new(), |header| header.client_name.clone());
        let staging = self.in_commit(doc, connection, &client);
        let (mut now, mut later) = (Vec::new(), BTreeMap::new());
        for wanted in asked.item_ids {
            let live = Kiid::parse(&wanted.value).and_then(|id| Some((id, self.live(doc, asked.header.as_ref(), id)?)));
            if let Some((id, live)) = live {
                let op = Waiting { connection, client: client.clone(), doc, header: asked.header.clone(), id, update: None };
                if holds.defer_deletes || holds.holds(id, &live) {
                    later.insert(id, op);
                    continue;
                }
                if staging {
                    self.desk.staged.entry((connection, client.clone())).or_default().push(op);
                }
            }
            now.push(wanted);
        }
        let mut response = cmd::DeleteItemsResponse { header: None, status: ct::ItemRequestStatus::IrsOk as i32, deleted_items: Vec::new() };
        if !now.is_empty() || later.is_empty() {
            let message = cmd::DeleteItems { header: asked.header, item_ids: now };
            response = answer(self.dispatch(connection, &ApiRequest { header: request.header.clone(), message: Some(pack_any(&message)) }))?;
        }
        for (id, op) in later {
            response.deleted_items.push(cmd::ItemDeletionResult { id: Some(ct::Kiid { value: id.to_string() }), status: cmd::ItemDeletionStatus::IdsDeferred as i32 });
            self.defer(op);
        }
        run(request, |_, _: cmd::DeleteItems| Ok(response))
    }

    fn end_commit(&mut self, connection: u64, request: &ApiRequest) -> ApiResult {
        let client = request.header.as_ref().map_or(String::new(), |header| header.client_name.clone());
        for doc in [Doc::Pcb, Doc::Sch] {
            if self.in_commit(doc, connection, &client)
                && let Some(refusal) = self.holds(doc).refusal()
            {
                return Err(refusal);
            }
        }
        let staged = self.desk.staged.remove(&(connection, client.clone())).unwrap_or_default();
        let commits = request.message.as_ref().and_then(unpack_any::<cmd::EndCommit>).is_some_and(|asked| asked.action() == cmd::CommitAction::CmaCommit);
        let mut later: BTreeMap<Kiid, Waiting> = BTreeMap::new();
        for op in staged.into_iter().filter(|_| commits) {
            let holds = self.holds(op.doc);
            let Some(live) = self.live(op.doc, op.header.as_ref(), op.id) else { continue };
            let waits = holds.holds(op.id, &live) || (holds.defer_deletes && (op.update.is_none() || live.replaced));
            let taken = waits && match op.doc {
                Doc::Pcb => self.pcb.as_mut().is_some_and(|pcb| pcb.commits.unstage(connection, &client, op.id)),
                Doc::Sch => self.sch.as_mut().is_some_and(|sch| sch.commits.unstage(connection, &client, op.id)),
            };
            if taken || later.contains_key(&op.id) {
                later.insert(op.id, op);
            }
        }
        for op in later.into_values() {
            self.defer(op);
        }
        self.dispatch(connection, request)
    }

    fn rebase_stale(&mut self, connection: u64, client: &str, doc: Doc, header: Option<&ct::ItemHeader>, id: Kiid, live: &Live, item: Any) -> Any {
        let actor = actor_for_client(client);
        if actor.is_empty() {
            return item;
        }
        let since = self.engine.coedit().log().last_read(actor);
        let Some(person_at) = modified_by_person(&self.engine, &id.to_string(), since) else { return item };
        let Some(base) = self.before(doc, header, id, since) else { return item };
        let Some(merged) = three_way(&base, &live.packed, &item, false) else { return item };
        let collides = !merged.kept_from_person.is_empty();
        let details = json!({ "item": id.to_string(), "reason": "the person changed it after you last read it", "from_agent": merged.from_agent, "kept_from_person": merged.kept_from_person });
        post(&self.engine, if collides { "collision" } else { "rebased" }, client, doc, details);
        if collides {
            self.collide(Collision { connection, client: client.to_owned(), doc, header: header.cloned(), id, what: live.what.clone(), fields: merged.kept_from_person, base, agent: item, person_at });
        }
        merged.item
    }

    fn collide(&mut self, collision: Collision) {
        self.desk.collisions.retain(|other| other.id != collision.id || other.client != collision.client);
        self.desk.collisions.push_back(collision);
    }

    pub fn has_waiting(&self) -> bool {
        !self.desk.waiting.is_empty()
    }

    pub fn process_deferred_with(&mut self, engine: &mut Engine) -> bool {
        self.with_engine(engine, ApiServer::process_deferred)
    }

    pub fn resolve_collision_with(&mut self, engine: &mut Engine, choice: co::CollisionChoice) {
        self.with_engine(engine, |server| server.resolve_collision(choice));
    }

    fn with_engine<T>(&mut self, engine: &mut Engine, act: impl FnOnce(&mut ApiServer) -> T) -> T {
        std::mem::swap(&mut self.engine, engine);
        let done = act(self);
        std::mem::swap(&mut self.engine, engine);
        done
    }

    pub fn process_deferred(&mut self) -> bool {
        let mut ready: BTreeMap<(u64, String, &'static str), Vec<Waiting>> = BTreeMap::new();
        for op in std::mem::take(&mut self.desk.waiting) {
            let holds = self.holds(op.doc);
            if holds.exclusive {
                self.desk.waiting.push(op);
                continue;
            }
            let Some(live) = self.live(op.doc, op.header.as_ref(), op.id) else {
                post(&self.engine, "dropped", &op.client, op.doc, json!({ "op": op.op(), "item": op.id.to_string(), "reason": "the person deleted the item" }));
                continue;
            };
            let staged = match op.doc {
                Doc::Pcb => self.pcb.as_ref().is_some_and(|pcb| pcb.commits.stages(op.id)),
                Doc::Sch => self.sch.as_ref().is_some_and(|sch| sch.commits.stages(op.id)),
            };
            if staged || holds.holds(op.id, &live) || (op.update.is_none() && holds.defer_deletes) {
                self.desk.waiting.push(op);
            } else {
                ready.entry((op.connection, op.client.clone(), op.doc.name())).or_default().push(op);
            }
        }
        let any = !ready.is_empty();
        for ((connection, client, _), ops) in ready {
            self.apply_after_the_person(connection, &client, ops);
        }
        any
    }

    fn apply_after_the_person(&mut self, connection: u64, client: &str, ops: Vec<Waiting>) {
        let Some(first) = ops.first() else { return };
        let (doc, header) = (first.doc, first.header.clone());
        let (mut report, mut items, mut deletes) = (Vec::new(), Vec::new(), Vec::new());
        for op in ops {
            let id = op.id.to_string();
            let Some((base, agent)) = op.update else {
                deletes.push(ct::Kiid { value: id.clone() });
                report.push(json!({ "op": "delete", "item": id, "outcome": "applied" }));
                continue;
            };
            let Some(live) = self.live(doc, op.header.as_ref(), op.id) else { continue };
            let Some(merged) = three_way(&base, &live.packed, &agent, false) else {
                items.push(agent);
                report.push(json!({ "op": "update", "item": id, "outcome": "applied" }));
                continue;
            };
            let collides = !merged.kept_from_person.is_empty();
            report.push(json!({ "op": "update", "item": id, "outcome": if collides { "collision" } else { "rebased" }, "from_agent": merged.from_agent, "kept_from_person": merged.kept_from_person }));
            items.push(merged.item);
            if collides {
                self.collide(Collision { connection, client: client.to_owned(), doc, header: op.header, id: op.id, what: live.what, fields: merged.kept_from_person, base, agent, person_at: now_ms() });
            }
        }
        let failed = self.commit_for(connection, client, "#rebased", "Agent edit, applied after yours", header, items, deletes);
        report.extend(failed.into_iter().map(|(item, error)| json!({ "op": "update", "item": item, "outcome": "failed", "error": error })));
        post(&self.engine, "rebased", client, doc, Value::Array(report));
    }

    fn commit_for(&mut self, connection: u64, client: &str, suffix: &str, label: &str, header: Option<ct::ItemHeader>, items: Vec<Any>, deletes: Vec<ct::Kiid>) -> Vec<(String, String)> {
        let own = format!("{client}{suffix}");
        let before = self.engine.act_as(actor_for_client(client));
        self.engine.set_rebasing(suffix == "#rebased");
        let mut failed = Vec::new();
        let begun = answer::<cmd::BeginCommitResponse>(self.dispatch(connection, &request_of(&own, &cmd::BeginCommit { header: header.clone() })));
        if !items.is_empty() {
            match answer::<cmd::UpdateItemsResponse>(self.dispatch(connection, &request_of(&own, &cmd::UpdateItems { header: header.clone(), items }))) {
                Ok(response) => {
                    let bad = response.updated_items.into_iter().filter_map(|result| Some((result.item?, result.status?))).filter(|(_, status)| status.code() != cmd::ItemStatusCode::IscOk);
                    failed.extend(bad.map(|(item, status)| (item_id(&item).map(|id| id.to_string()).unwrap_or_default(), status.error_message)));
                }
                Err(error) => failed.push((String::new(), error.error_message)),
            }
        }
        if !deletes.is_empty()
            && let Err(error) = self.dispatch(connection, &request_of(&own, &cmd::DeleteItems { header: header.clone(), item_ids: deletes }))
        {
            failed.push((String::new(), error.error_message));
        }
        let ended = begun.and_then(|begun| self.dispatch(connection, &request_of(&own, &cmd::EndCommit { header, id: begun.id, action: cmd::CommitAction::CmaCommit as i32, message: label.to_owned() })));
        if let Err(error) = ended {
            failed.push((String::new(), error.error_message));
        }
        self.engine.set_rebasing(false);
        self.engine.act_as(&before);
        failed
    }

    pub fn collision(&self) -> Option<String> {
        let first = self.desk.collisions.front()?;
        let more = self.desk.collisions.len();
        Some(if more > 1 { format!("{}  (1 of {more})", first.text()) } else { first.text() })
    }

    pub fn shown_beside(&self) -> Option<&Beside> {
        self.desk.both.as_ref()
    }

    pub fn take_unseen(&mut self) -> bool {
        std::mem::take(&mut self.desk.unseen)
    }

    fn beside(&self) -> Option<Beside> {
        let first = self.desk.collisions.front().filter(|first| first.doc == Doc::Pcb)?;
        let mine = position(&self.live(first.doc, first.header.as_ref(), first.id)?.packed)?;
        let theirs = position(&first.agent).unwrap_or(mine);
        let mine_box = with_expr_board(&self.engine, |expr, _| Some(item_bounding_box(expr, expr.item_by_uuid(&first.id)?, true)))??;
        Some(Beside { mine: mine_box, shift: V2::new(theirs.x - mine.x, theirs.y - mine.y), label: format!("Agent's {}", first.what) })
    }

    pub fn resolve_collision(&mut self, choice: co::CollisionChoice) -> usize {
        self.desk.both = if choice == co::CollisionChoice::CcSeeBoth { self.beside() } else { None };
        self.desk.unseen = self.desk.both.is_some();
        if choice != co::CollisionChoice::CcSeeBoth
            && let Some(collision) = self.desk.collisions.pop_front()
        {
            let take = choice == co::CollisionChoice::CcTakeAgents;
            if take && let Some(live) = self.live(collision.doc, collision.header.as_ref(), collision.id)
                && let Some(merged) = three_way(&collision.base, &live.packed, &collision.agent, true)
            {
                let label = format!("Agent's change to {} (you chose it)", collision.what);
                self.commit_for(collision.connection, &collision.client, "#resolved", &label, collision.header, vec![merged.item], Vec::new());
            }
            let details = json!({ "item": collision.id.to_string(), "fields": collision.fields, "outcome": if take { "took_agents" } else { "kept_persons" } });
            post(&self.engine, "collision_resolved", &collision.client, collision.doc, details);
        }
        self.desk.collisions.len()
    }

    pub(super) fn holds_response(&self, document: Option<&ct::DocumentSpecifier>) -> Option<co::GetHoldsResponse> {
        let doc = Doc::of(document)?;
        let holds = self.holds(doc);
        let mut collisions = self.desk.collisions.iter().filter(|collision| collision.doc == doc);
        let first = collisions.next();
        Some(co::GetHoldsResponse {
            exclusive: holds.exclusive,
            reason: holds.reason,
            defer_deletes: holds.defer_deletes,
            all_copper: holds.all_copper,
            items: holds.items.iter().map(Kiid::to_string).collect(),
            deferred: self.desk.waiting.iter().filter(|op| op.doc == doc).count() as u32,
            collisions: (collisions.count() + usize::from(first.is_some())) as u32,
            collision: first.map(Collision::text).unwrap_or_default(),
        })
    }

    pub(super) fn resolve_for(&mut self, client: &str, choice: co::CollisionChoice) -> Result<co::ResolveCollisionResponse, ApiResponseStatus> {
        if client.starts_with("agent:") {
            return Err(bad_request("a collision is the person's to resolve"));
        }
        Ok(co::ResolveCollisionResponse { remaining: self.resolve_collision(choice) as u32 })
    }
}
