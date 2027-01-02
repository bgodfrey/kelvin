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

use super::live::{Doc, Live};
use crate::editor::{Versions, reject_if_multiple_editors};
use crate::kiapi::backplane::coedit as co;
use crate::board::USE_FLIP;
use crate::kiapi::board::commands as bc;
use crate::kiapi::board::types as bt;
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::{ApiRequest, ApiRequestHeader, ApiResponseStatus, ApiStatusCode};
use crate::sch::backplane::open_document;
use crate::proto_merge::{Merged, item_id, position, three_way};
use crate::server::{ApiResult, ApiServer, bad_request, run, status};
use crate::utils::{pack_any, unpack_any};

const WAITS: &str = "the person is editing this item; your update is applied when they finish, rebased onto their edit";
const UNSEEN: &str = "the person changed this item after you last read it, and the version that you read is no longer kept; read the item again and send the update again";
const TURNS: &str = "the person is editing an item that you flip, move or rotate; send it again when they finish";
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
    fn holds(&self, id: Kiid, live: &Live) -> bool {
        self.exclusive || self.items.contains(&id) || live.parent.is_some_and(|parent| self.items.contains(&parent)) || (self.all_copper && live.copper)
    }

    fn keeps(&self, id: Kiid, live: &Live) -> bool {
        self.holds(id, live) || (self.defer_deletes && live.replaced)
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
    parent: Option<Kiid>,
    update: Option<(Any, Any)>,
}

impl Collision {
    fn is_about(&self, other: &Collision) -> bool {
        let document = |collision: &Collision| collision.header.as_ref().and_then(|header| header.document.clone());
        self.id == other.id && self.client == other.client && document(self) == document(other)
    }

    fn replaces(&self, other: &Collision) -> bool {
        self.is_about(other) && other.fields.iter().all(|field| self.fields.contains(field))
    }
}

impl Waiting {
    fn op(&self) -> &'static str {
        if self.update.is_some() { "update" } else { "delete" }
    }

    fn root(&self) -> Kiid {
        self.parent.unwrap_or(self.id)
    }

    fn follows_up(&self, op: &Waiting) -> bool {
        (self.connection, &self.client, self.id, &self.header, self.update.is_some()) == (op.connection, &op.client, op.id, &op.header, op.update.is_some())
    }

    fn waits(&self, holds: &Holds, live: &Live) -> bool {
        holds.holds(self.id, live) || (holds.defer_deletes && (self.update.is_none() || live.replaced))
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

struct Sent {
    doc: Doc,
    item: Any,
    answered: Any,
    without_commit: Option<Any>,
}

fn either(base: &Any, one: &Any, other: &Any) -> Any {
    three_way(base, one, other, true).map_or_else(|| one.clone(), |either| either.item)
}

fn other_side(base: &Any, live: &Any, asked: &Any) -> bool {
    let side = |item: &Any| unpack_any::<bt::FootprintInstance>(item).map(|footprint| footprint.layer).filter(|layer| *layer != bt::BoardLayer::BlUnknown as i32);
    side(asked).is_some_and(|asked| side(live).is_some_and(|live| live != asked && side(base).is_none_or(|base| base == live)))
}

#[derive(Default)]
pub struct Desk {
    editor: Option<[Holds; 2]>,
    waiting: Vec<Waiting>,
    staged: BTreeMap<(u64, String), Vec<Waiting>>,
    turned: BTreeMap<(u64, String), BTreeSet<Kiid>>,
    collisions: VecDeque<Collision>,
    raised: BTreeMap<(u64, String), Vec<Collision>>,
    sent: BTreeMap<(String, Kiid, Vec<u8>), Sent>,
    both: Option<Beside>,
    unseen: bool,
}

impl Desk {
    pub fn connection_closed(&mut self, connection: u64) {
        self.staged.retain(|key, _| key.0 != connection);
        self.turned.retain(|key, _| key.0 != connection);
        self.raised.retain(|key, _| key.0 != connection);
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
    let actor = if actor.is_empty() { actor_for_client(actor) } else { actor };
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
        self.drop_leftovers();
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
            "kiapi.board.commands.FlipItems" => self.turn_items::<bc::FlipItems>(connection, request, |asked| (asked.header, asked.items)),
            "kiapi.board.commands.KelvinMoveItems" => self.turn_items::<bc::KelvinMoveItems>(connection, request, |asked| (asked.header, asked.items)),
            "kiapi.board.commands.KelvinRotateItems" => self.turn_items::<bc::KelvinRotateItems>(connection, request, |asked| (asked.header, asked.items)),
            "kiapi.common.commands.CreateItems" | "kiapi.schematic.commands.PlaceSymbolFromLibrary" => {
                self.follow_the_person(connection, request.header.as_ref().map_or("", |header| header.client_name.as_str()))?;
                self.dispatch(connection, request)
            }
            _ => self.dispatch(connection, request),
        }
    }

    pub(super) fn forget_sent(&mut self, client: &str, seen: Option<&BTreeSet<Kiid>>) {
        let of_client = std::mem::take(&mut self.desk.sent).into_iter();
        let keeps = |of: &str, id: Kiid| {
            let parent = || self.live(Doc::Pcb, None, id).and_then(|live| live.parent);
            of != client || seen.is_some_and(|seen| !seen.contains(&id) && !parent().is_some_and(|parent| seen.contains(&parent)))
        };
        let kept = of_client.filter(|((of, id, _), _)| keeps(of, *id)).collect();
        self.desk.sent = kept;
    }

    fn drop_leftovers(&mut self) {
        if let Some(pcb) = &mut self.pcb {
            pcb.commits.drop_leftovers();
        }
        if let Some(sch) = &mut self.sch {
            sch.commits.drop_leftovers();
        }
    }

    fn follow_the_person(&mut self, connection: u64, client: &str) -> Result<(), ApiResponseStatus> {
        let of_board = self.pcb.as_ref().is_some_and(|pcb| pcb.commits.left_behind(&self.engine, connection, client));
        let of_schematic = self.sch.as_ref().is_some_and(|sch| sch.commits.left_behind(&self.engine, connection, client));
        if !of_board && !of_schematic {
            return Ok(());
        }
        if self.engine.drafting() {
            return Err(status(ApiStatusCode::AsBusy, "an edit is in progress; your commit is still open, send this again"));
        }
        if let Some(pcb) = self.pcb.as_mut().filter(|_| of_board) {
            pcb.follow_the_person(&self.engine, connection, client);
        }
        if let Some(sch) = self.sch.as_mut().filter(|_| of_schematic) {
            sch.follow_the_person(&self.engine, connection, client);
        }
        self.note_merged(connection, client);
        Ok(())
    }

    fn turn_items<M: prost::Name + Default>(&mut self, connection: u64, request: &ApiRequest, asked: impl FnOnce(M) -> (Option<ct::ItemHeader>, Vec<ct::Kiid>)) -> ApiResult {
        let Some((header, ids)) = request.message.as_ref().and_then(unpack_any::<M>).map(asked) else { return self.dispatch(connection, request) };
        let holds = self.holds(Doc::Pcb);
        if let Some(refusal) = holds.refusal() {
            return Err(refusal);
        }
        let client = request.header.as_ref().map_or(String::new(), |header| header.client_name.clone());
        self.follow_the_person(connection, &client)?;
        let ids: Vec<Kiid> = ids.iter().filter_map(|id| Kiid::parse(&id.value)).collect();
        let lives: Vec<(Kiid, Live)> = ids.into_iter().filter_map(|id| Some((id, self.live(Doc::Pcb, header.as_ref(), id)?))).collect();
        let staging = self.in_commit(Doc::Pcb, connection, &client);
        if !staging && lives.iter().any(|(id, live)| holds.keeps(*id, live)) {
            return Err(status(ApiStatusCode::AsBusy, TURNS));
        }
        let answer = self.dispatch(connection, request)?;
        if staging {
            self.desk.turned.entry((connection, client)).or_default().extend(lives.into_iter().map(|(id, live)| live.parent.unwrap_or(id)));
        }
        Ok(answer)
    }

    fn merged(&self, doc: Doc, versions: [&Any; 3], agent_wins: bool) -> Option<Merged> {
        let part = self.pcb.as_ref().filter(|_| doc == Doc::Pcb).and_then(|pcb| pcb.merged_part(&self.engine, versions, agent_wins));
        part.or_else(|| three_way(versions[0], versions[1], versions[2], agent_wins))
    }

    fn defer(&mut self, mut op: Waiting) {
        let before = self.desk.waiting.iter().position(|other| other.follows_up(&op)).map(|at| self.desk.waiting.remove(at));
        if let (Some((base, agent)), Some((first, waits))) = (&mut op.update, before.and_then(|before| before.update)) {
            let seen = either(&waits, &first, &either(agent, &first, base));
            *agent = either(base, &waits, agent);
            *base = seen;
        }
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
        self.follow_the_person(connection, &client)?;
        let (mut now, mut later, mut refused, mut sent, mut staged) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let document = asked.header.as_ref().and_then(|header| header.document.as_ref()).map(prost::Message::encode_to_vec).unwrap_or_default();
        for item in asked.items {
            let live = item_id(&item).and_then(|id| Some((id, self.live(doc, asked.header.as_ref(), id)?)));
            let Some((id, live)) = live else {
                now.push(item);
                continue;
            };
            let key = (client.clone(), id, document.clone());
            let (mut known, mut before) = (None, None);
            let stale = match self.desk.sent.get(&key) {
                Some(last) => {
                    let own = either(&last.answered, &last.item, &item);
                    before = Some(either(&own, last.without_commit.as_ref().unwrap_or(&last.item), &item));
                    let base = three_way(&live.packed, &last.item, &last.answered, false).map_or_else(|| last.item.clone(), |base| base.item);
                    known = Some(either(&last.item, &base, &own));
                    Some((Some(base), now_ms()))
                }
                None => self.stale(&client, doc, asked.header.as_ref(), id, &live),
            };
            let stale = match stale {
                Some((None, _)) => {
                    refused.push((item, UNSEEN));
                    continue;
                }
                Some((Some(base), at)) => Some((base, at)),
                None => None,
            };
            let op = |base: Any, agent: Any| Waiting { connection, client: client.clone(), doc, header: asked.header.clone(), id, parent: live.parent, update: Some((base, agent)) };
            if holds.keeps(id, &live) {
                if other_side(stale.as_ref().map_or(&live.packed, |(base, _)| base), &live.packed, &item) {
                    refused.push((item, USE_FLIP));
                    continue;
                }
                self.desk.sent.insert(key, Sent { doc, item: item.clone(), answered: item.clone(), without_commit: None });
                let item = known.unwrap_or(item);
                later.push(op(stale.map_or_else(|| live.packed.clone(), |(base, _)| base), item));
                continue;
            }
            let item = match stale {
                Some((base, person_at)) => {
                    let without_commit = before.or_else(|| Some(base.clone())).filter(|_| staging);
                    sent.push((key, item.clone(), without_commit));
                    let item = known.unwrap_or(item);
                    let stale = Collision { connection, client: client.clone(), doc, header: asked.header.clone(), id, what: live.what.clone(), fields: Vec::new(), base, agent: item, person_at };
                    self.rebase_stale(stale, &live.packed)
                }
                None => item,
            };
            if staging {
                staged.push(op(live.packed.clone(), item.clone()));
            }
            now.push(item);
        }
        let mut response = cmd::UpdateItemsResponse { header: None, status: ct::ItemRequestStatus::IrsOk as i32, updated_items: Vec::new() };
        if !now.is_empty() || (later.is_empty() && refused.is_empty()) {
            let message = cmd::UpdateItems { header: asked.header, items: now };
            response = answer(self.dispatch(connection, &ApiRequest { header: request.header.clone(), message: Some(pack_any(&message)) }))?;
        }
        let done = |done: &&cmd::ItemUpdateResult| done.status.as_ref().is_some_and(|status| status.code() == cmd::ItemStatusCode::IscOk);
        let answers: BTreeMap<Kiid, &Any> = response.updated_items.iter().filter(done).filter_map(|done| Some((item_id(done.item.as_ref()?)?, done.item.as_ref()?))).collect();
        staged.retain(|op| answers.contains_key(&op.id));
        if !staged.is_empty() {
            self.desk.staged.entry((connection, client.clone())).or_default().append(&mut staged);
        }
        for (key, item, without_commit) in sent {
            if let Some(answered) = answers.get(&key.1) {
                self.desk.sent.insert(key, Sent { doc, item, answered: Any::clone(answered), without_commit });
            }
        }
        for (item, why) in refused {
            let status = cmd::ItemStatus { code: cmd::ItemStatusCode::IscInvalidData as i32, error_message: why.to_owned() };
            response.updated_items.push(cmd::ItemUpdateResult { status: Some(status), item: Some(item) });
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
        self.follow_the_person(connection, &client)?;
        let (mut now, mut later) = (Vec::new(), BTreeMap::new());
        for wanted in asked.item_ids {
            let live = Kiid::parse(&wanted.value).and_then(|id| Some((id, self.live(doc, asked.header.as_ref(), id)?)));
            if let Some((id, live)) = live {
                let op = Waiting { connection, client: client.clone(), doc, header: asked.header.clone(), id, parent: live.parent, update: None };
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
        let asked = request.message.as_ref().and_then(unpack_any::<cmd::EndCommit>).unwrap_or_default();
        let document = asked.header.as_ref().map(|header| header.document.as_ref());
        let refused = match document {
            Some(document) => super::validate(&self.engine, document).is_err(),
            None => reject_if_multiple_editors(&self.engine, "EndCommit").is_some(),
        };
        let named = document.and_then(Doc::of);
        let doc = [Doc::Pcb, Doc::Sch].into_iter().find(|doc| named.is_none_or(|named| named == *doc) && self.in_commit(*doc, connection, &client));
        let Some(doc) = doc.filter(|_| !refused) else { return self.dispatch(connection, request) };
        let holds = self.holds(doc);
        if let Some(refusal) = holds.refusal() {
            return Err(refusal);
        }
        match doc {
            Doc::Pcb => self.pcb.as_ref().map(|pcb| pcb.commits.may_end(&self.engine, connection, &client, &asked)),
            Doc::Sch => self.sch.as_ref().map(|sch| sch.commits.may_end(&self.engine, connection, &client, &asked)),
        }
        .transpose()?;
        let key = (connection, client.clone());
        let commits = asked.action() == cmd::CommitAction::CmaCommit;
        if doc == Doc::Pcb {
            let header = asked.header.as_ref();
            let turned = self.desk.turned.get(&key).into_iter().flatten();
            if commits && turned.filter_map(|id| Some((*id, self.live(doc, header, *id)?))).any(|(id, live)| holds.keeps(id, &live)) {
                return Err(status(ApiStatusCode::AsBusy, format!("{TURNS}; your commit is still open")));
            }
            self.desk.turned.remove(&key);
        }
        let (staged, others): (Vec<Waiting>, Vec<Waiting>) = self.desk.staged.remove(&key).unwrap_or_default().into_iter().partition(|op| op.doc == doc);
        if !others.is_empty() {
            self.desk.staged.insert(key, others);
        }
        let mut held: BTreeMap<Kiid, Doc> = BTreeMap::new();
        for op in staged.iter().filter(|_| commits) {
            if self.live(op.doc, op.header.as_ref(), op.id).is_some_and(|live| op.waits(&self.holds(op.doc), &live)) {
                held.insert(op.root(), op.doc);
            }
        }
        held.retain(|root, doc| match doc {
            Doc::Pcb => self.pcb.as_mut().is_some_and(|pcb| pcb.commits.unstage(connection, &client, *root)),
            Doc::Sch => self.sch.as_mut().is_some_and(|sch| sch.commits.unstage(connection, &client, *root)),
        });
        let later: BTreeMap<Kiid, Waiting> = staged.into_iter().filter(|op| held.contains_key(&op.root())).map(|op| (op.id, op)).collect();
        for op in later.into_values() {
            self.defer(op);
        }
        let answer = self.dispatch(connection, request);
        self.show_raised(doc, connection, &client, commits && answer.is_ok());
        for (_, sent) in self.desk.sent.iter_mut().filter(|((of, ..), sent)| *of == client && sent.doc == doc) {
            if let Some(before) = sent.without_commit.take().filter(|_| !commits || answer.is_err()) {
                sent.answered = either(&sent.item, &before, &sent.answered);
                sent.item = before;
            }
        }
        answer
    }

    pub(crate) fn note_merged(&mut self, connection: u64, client: &str) {
        let of_board = self.pcb.as_mut().map(|pcb| pcb.commits.take_merged()).unwrap_or_default();
        let of_schematic = self.sch.as_mut().map(|sch| sch.commits.take_merged()).unwrap_or_default();
        for (doc, merged) in of_board.into_iter().map(|merged| (Doc::Pcb, merged)).chain(of_schematic.into_iter().map(|merged| (Doc::Sch, merged))) {
            let Some(Versions { sheet, base, agent, from_agent, kept_from_person }) = merged.versions else {
                post(&self.engine, "dropped", client, doc, json!({ "op": "update", "item": merged.id.to_string(), "reason": "the item was deleted while your commit was open" }));
                continue;
            };
            let document = match doc {
                Doc::Pcb => self.pcb.as_ref().and_then(|pcb| pcb.document(&self.engine).ok()),
                Doc::Sch => open_document(&self.engine).ok().map(|open| ct::DocumentSpecifier { identifier: sheet.map(ct::document_specifier::Identifier::SheetPath), ..open }),
            };
            let header = Some(ct::ItemHeader { document, ..Default::default() });
            let what = self.live(doc, header.as_ref(), merged.id).map(|live| live.what).unwrap_or_default();
            self.tell(Collision { connection, client: client.to_owned(), doc, header, id: merged.id, what, fields: kept_from_person, base, agent, person_at: now_ms() }, &from_agent, "it was changed while your commit was open");
        }
    }

    fn rebase_stale(&mut self, mut stale: Collision, live: &Any) -> Any {
        let Some(merged) = self.merged(stale.doc, [&stale.base, live, &stale.agent], false) else { return stale.agent };
        stale.fields = merged.kept_from_person;
        self.tell(stale, &merged.from_agent, "the person changed it after you last read it");
        merged.item
    }

    fn tell(&mut self, collision: Collision, from_agent: &[String], reason: &str) {
        let collides = !collision.fields.is_empty();
        let details = json!({ "item": collision.id.to_string(), "reason": reason, "from_agent": from_agent, "kept_from_person": collision.fields });
        post(&self.engine, if collides { "collision" } else { "rebased" }, &collision.client, collision.doc, details);
        if collides && self.in_commit(collision.doc, collision.connection, &collision.client) {
            self.desk.raised.entry((collision.connection, collision.client.clone())).or_default().push(collision);
        } else if collides {
            self.collide(collision);
        }
    }

    fn show_raised(&mut self, doc: Doc, connection: u64, client: &str, landed: bool) {
        if self.in_commit(doc, connection, client) {
            return;
        }
        let key = (connection, client.to_owned());
        let (of_doc, others): (Vec<Collision>, Vec<Collision>) = self.desk.raised.remove(&key).unwrap_or_default().into_iter().partition(|collision| collision.doc == doc);
        if !others.is_empty() {
            self.desk.raised.insert(key, others);
        }
        for collision in of_doc.into_iter().filter(|_| landed) {
            let shown = &mut self.desk.collisions;
            if !shown.iter().any(|newer| newer.replaces(&collision)) {
                let at = shown.iter().position(|newer| newer.is_about(&collision)).unwrap_or(shown.len());
                shown.insert(at, collision);
            }
        }
    }

    fn collide(&mut self, collision: Collision) {
        self.desk.collisions.retain(|other| !collision.replaces(other));
        self.desk.collisions.push_back(collision);
    }

    pub fn has_waiting(&self) -> bool {
        !self.desk.waiting.is_empty()
    }

    pub fn process_deferred_with(&mut self, engine: &mut Engine) -> bool {
        self.with_engine(engine, ApiServer::process_deferred)
    }

    pub fn resolve_collision_with(&mut self, engine: &mut Engine, choice: co::CollisionChoice) -> Result<(), String> {
        self.with_engine(engine, |server| server.resolve_collision(0, choice)).map_err(|refused| refused.error_message)
    }

    fn with_engine<T>(&mut self, engine: &mut Engine, act: impl FnOnce(&mut ApiServer) -> T) -> T {
        std::mem::swap(&mut self.engine, engine);
        let done = act(self);
        std::mem::swap(&mut self.engine, engine);
        done
    }

    pub fn process_deferred(&mut self) -> bool {
        if self.engine.drafting() {
            return false;
        }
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
            if staged || op.waits(&holds, &live) {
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
            let Some(merged) = self.merged(doc, [&base, &live.packed, &agent], false) else {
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

    fn beside(&self, at: usize) -> Option<Beside> {
        let first = self.desk.collisions.get(at).filter(|first| first.doc == Doc::Pcb)?;
        let mine = position(&self.live(first.doc, first.header.as_ref(), first.id)?.packed)?;
        let theirs = position(&first.agent).unwrap_or(mine);
        let mine_box = with_expr_board(&self.engine, |expr, _| Some(item_bounding_box(expr, expr.item_by_uuid(&first.id)?, true)))??;
        Some(Beside { mine: mine_box, shift: V2::new(theirs.x - mine.x, theirs.y - mine.y), label: format!("Agent's {}", first.what) })
    }

    fn resolve_collision(&mut self, at: usize, choice: co::CollisionChoice) -> Result<(), ApiResponseStatus> {
        let see = choice == co::CollisionChoice::CcSeeBoth;
        self.desk.both = if see { self.beside(at) } else { None };
        self.desk.unseen = self.desk.both.is_some();
        let Some(collision) = self.desk.collisions.get(at).filter(|_| !see) else { return Ok(()) };
        let take = choice == co::CollisionChoice::CcTakeAgents;
        if take {
            if self.engine.drafting() {
                return Err(status(ApiStatusCode::AsBusy, "an edit is in progress; answer again when it is done"));
            }
            let Some(live) = self.live(collision.doc, collision.header.as_ref(), collision.id) else {
                let gone = format!("{} is no longer there, so the agent's change cannot be taken", collision.what);
                post(&self.engine, "dropped", &collision.client, collision.doc, json!({ "op": "update", "item": collision.id.to_string(), "reason": "the person deleted the item" }));
                self.desk.collisions.remove(at);
                return Err(bad_request(gone));
            };
            let merged = self.merged(collision.doc, [&collision.base, &live.packed, &collision.agent], true).map_or_else(|| collision.agent.clone(), |merged| merged.item);
            let label = format!("Agent's change to {} (you chose it)", collision.what);
            let (connection, client, header) = (collision.connection, collision.client.clone(), collision.header.clone());
            let failed = self.commit_for(connection, &client, "#resolved", &label, header, vec![merged], Vec::new());
            if let Some((_, why)) = failed.into_iter().next() {
                return Err(bad_request(format!("the agent's change could not be taken: {why}")));
            }
        }
        if let Some(collision) = self.desk.collisions.remove(at) {
            let details = json!({ "item": collision.id.to_string(), "fields": collision.fields, "outcome": if take { "took_agents" } else { "kept_persons" } });
            post(&self.engine, "collision_resolved", &collision.client, collision.doc, details);
        }
        Ok(())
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

    pub(super) fn resolve_for(&mut self, client: &str, document: Option<&ct::DocumentSpecifier>, choice: co::CollisionChoice) -> Result<co::ResolveCollisionResponse, ApiResponseStatus> {
        if client.starts_with("agent:") {
            return Err(bad_request("a collision is the person's to resolve"));
        }
        let doc = Doc::of(document);
        let asked = |collision: &Collision| doc.is_none_or(|doc| collision.doc == doc);
        if let Some(at) = self.desk.collisions.iter().position(asked) {
            self.resolve_collision(at, choice)?;
        }
        Ok(co::ResolveCollisionResponse { remaining: self.desk.collisions.iter().filter(|collision| asked(collision)).count() as u32 })
    }
}
