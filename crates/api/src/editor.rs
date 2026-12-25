// Port of KiCad 10.0.8 common/api/api_handler_editor.cpp: the commits of API clients, and the checks that every editor
// handler makes.

use std::collections::{BTreeMap, BTreeSet};

use kelvin_engine::core::pcb_item::BoardItem;
use kelvin_engine::core::sch_typed::SchematicDraft;
use kelvin_engine::core::typed_items::{Typed, REPLACE_TYPED};
use kelvin_engine::core::{describe, Applied, Author, BatchError, Call, Engine, Transaction};
use kelvin_engine::import::common::render_cache::fill_footprint_render_caches;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::footprint::Footprint;

use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;

const DEFAULT_COMMIT_MESSAGE: &str = "Modification from API";

#[derive(Default)]
pub struct PendingCommit {
    pub calls: Vec<Call>,
    pub footprints: BTreeMap<Kiid, Footprint>,
    pub nets: Option<Vec<String>>,
    pub typed: Vec<BoardItem>,
    pub schematic: Option<SchematicDraft>,
}

fn changes_item(call: &Call, typed: &[BoardItem], id: Kiid) -> bool {
    if call.command == REPLACE_TYPED {
        return call.args["index"].as_u64().and_then(|index| typed.get(index as usize)).is_some_and(|item| item.as_ref().uuid() == id);
    }
    call.args["ids"].as_array().is_some_and(|ids| ids.iter().any(|named| named.as_str() == Some(&id.to_string())))
}

impl PendingCommit {
    fn stages(&self, id: Kiid) -> bool {
        self.footprints.contains_key(&id) || self.calls.iter().any(|call| changes_item(call, &self.typed, id)) || self.schematic.as_ref().is_some_and(|draft| draft.stages(id))
    }

    fn unstage(&mut self, id: Kiid) -> bool {
        let before = self.calls.len();
        self.calls.retain(|call| !changes_item(call, &self.typed, id));
        let of_schematic = self.schematic.as_mut().is_some_and(|draft| draft.unstage(id));
        self.footprints.remove(&id).is_some() || self.calls.len() != before || of_schematic
    }
}

#[derive(Default)]
pub struct Commits {
    commits: BTreeMap<(u64, String), (Kiid, PendingCommit)>,
    active_clients: BTreeSet<(u64, String)>,
}

fn commit_key(connection: u64, client: &str) -> (u64, String) {
    (connection, client.to_string())
}

impl Commits {
    pub fn is_active(&self, connection: u64, client: &str) -> bool {
        self.active_clients.contains(&commit_key(connection, client))
    }

    pub fn any_active(&self) -> bool {
        !self.active_clients.is_empty()
    }

    pub fn staged_calls(&self) -> usize {
        self.commits.values().map(|(_, pending)| pending.calls.len() + usize::from(pending.schematic.is_some())).sum()
    }

    pub fn current(&mut self, connection: u64, client: &str) -> &mut PendingCommit {
        &mut self.commits.entry(commit_key(connection, client)).or_insert_with(|| (Kiid::random(), PendingCommit::default())).1
    }

    pub fn staged_footprint(&self, connection: u64, client: &str, id: Kiid) -> Option<&Footprint> {
        self.commits.get(&commit_key(connection, client))?.1.footprints.get(&id)
    }

    pub fn is_empty(&self) -> bool {
        self.commits.is_empty()
    }

    pub fn stages(&self, id: Kiid) -> bool {
        self.commits.values().any(|(_, pending)| pending.stages(id))
    }

    pub fn unstage(&mut self, connection: u64, client: &str, id: Kiid) -> bool {
        self.commits.get_mut(&commit_key(connection, client)).is_some_and(|(_, pending)| pending.unstage(id))
    }

    pub fn draft(&self, connection: u64, client: &str) -> Option<&SchematicDraft> {
        self.commits.get(&commit_key(connection, client))?.1.schematic.as_ref()
    }

    pub fn edit_schematic<T>(
        &mut self,
        engine: &mut Engine,
        connection: u64,
        client: &str,
        message: &str,
        edit: impl FnOnce(&mut SchematicDraft) -> Result<T, ApiResponseStatus>,
    ) -> Result<T, ApiResponseStatus> {
        if self.is_active(connection, client) {
            return edit(self.current(connection, client).schematic.get_or_insert_with(|| SchematicDraft::new(engine)));
        }
        let mut draft = SchematicDraft::new(engine);
        let answer = edit(&mut draft)?;
        push_schematic(engine, client, message, draft)?;
        Ok(answer)
    }

    pub fn drop_connection(&mut self, connection: u64) {
        self.commits.retain(|key, _| key.0 != connection);
        self.active_clients.retain(|key| key.0 != connection);
    }

    pub fn push(&mut self, engine: &mut Engine, connection: u64, client: &str, message: &str) -> Result<(), ApiResponseStatus> {
        let key = commit_key(connection, client);
        self.active_clients.remove(&key);
        let Some((_, pending)) = self.commits.remove(&key) else {
            return Ok(());
        };
        if let Some(draft) = pending.schematic {
            return push_schematic(engine, client, message, draft);
        }
        let mut calls = pending.calls;
        let nets = pending.nets.unwrap_or_else(|| board_nets(engine));
        let mut typed = pending.typed;
        if !pending.footprints.is_empty() && engine.design().board.is_none() {
            return Err(bad_request("the board is not open"));
        }
        for mut footprint in pending.footprints.into_values() {
            let Some((_, board)) = engine.design().board.as_ref() else {
                return Err(bad_request("the board is not open"));
            };
            fill_footprint_render_caches(board, &mut footprint);
            calls.push(Call { command: REPLACE_TYPED.to_string(), args: serde_json::json!({ "index": typed.len() }) });
            typed.push(BoardItem::Footprint(footprint));
        }
        if calls.is_empty() {
            return Ok(());
        }
        let label = if message.is_empty() { DEFAULT_COMMIT_MESSAGE } else { message };
        as_client(engine, client, |engine, author| engine.apply_typed(Transaction { label: label.to_string(), author, calls }, Typed { nets: Some(nets), items: typed, ..Typed::default() }))
            .map(|_| ())
            .map_err(|error| bad_request(error.to_string()))
    }

    pub fn begin(&mut self, connection: u64, client: &str) -> Result<cmd::BeginCommitResponse, ApiResponseStatus> {
        let key = commit_key(connection, client);
        if self.commits.contains_key(&key) {
            return Err(bad_request(format!("the client {client} already has a commit in progress")));
        }
        let id = Kiid::random();
        self.commits.insert(key.clone(), (id, PendingCommit::default()));
        self.active_clients.insert(key);
        Ok(cmd::BeginCommitResponse { id: Some(ct::Kiid { value: id.to_string() }) })
    }

    pub fn end(&mut self, engine: &mut Engine, connection: u64, client: &str, request: &cmd::EndCommit) -> Result<cmd::EndCommitResponse, ApiResponseStatus> {
        let key = commit_key(connection, client);
        let Some((id, _)) = self.commits.get(&key) else {
            return Err(bad_request(format!("the client {client} does not has a commit in progress")));
        };
        match request.action() {
            cmd::CommitAction::CmaDrop => {
                self.commits.remove(&key);
                self.active_clients.remove(&key);
            }
            cmd::CommitAction::CmaCommit => {
                let requested = request.id.as_ref().map_or("", |id| id.value.as_str());
                if requested != id.to_string() {
                    return Err(bad_request(format!("the id {requested} does not match the commit in progress")));
                }
                self.push(engine, connection, client, &request.message)?;
            }
            _ => {}
        }
        Ok(cmd::EndCommitResponse {})
    }
}

fn push_schematic(engine: &mut Engine, client: &str, message: &str, draft: SchematicDraft) -> Result<(), ApiResponseStatus> {
    if draft.is_empty() {
        return Ok(());
    }
    let label = if message.is_empty() { DEFAULT_COMMIT_MESSAGE } else { message }.to_string();
    let (calls, typed) = draft.into_transaction();
    apply_typed_as(engine, client, &label, calls, typed)
}

pub(crate) fn apply_as(engine: &mut Engine, client: &str, calls: &[Call]) -> Result<Applied, BatchError> {
    as_client(engine, client, |engine, author| engine.apply(Transaction { label: describe(calls), author, calls: calls.to_vec() }))
}

pub(crate) fn apply_typed_as(engine: &mut Engine, client: &str, label: &str, calls: Vec<Call>, typed: Typed) -> Result<(), ApiResponseStatus> {
    as_client(engine, client, |engine, author| engine.apply_typed(Transaction { label: label.to_string(), author, calls }, typed)).map(|_| ()).map_err(|error| bad_request(error.to_string()))
}

fn as_client<T>(engine: &mut Engine, client: &str, edit: impl FnOnce(&mut Engine, Author) -> T) -> T {
    let name = if client.is_empty() { "API client" } else { client };
    let run = engine.agent_run();
    engine.set_agent_run(None);
    let edited = edit(engine, Author::Agent { name: name.to_string() });
    engine.set_agent_run(run);
    edited
}

fn board_nets(engine: &Engine) -> Vec<String> {
    engine.design().board.as_ref().map_or_else(Vec::new, |(_, board)| board.nets.clone())
}

pub fn reject_if_multiple_editors(engine: &Engine, func_name: &str) -> Option<ApiResponseStatus> {
    let design = engine.design();
    let editors = usize::from(design.board.is_some()) + usize::from(design.schematic.is_some());
    (editors > 1).then(|| bad_request(format!("{func_name} without a document specified is not allowed when multiple editors are open")))
}
