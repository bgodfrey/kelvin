// Port of KiCad 10.0.8 common/api/api_handler_editor.cpp: the commits of API clients, and the checks that every editor
// handler makes.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use kelvin_engine::backplane::compatible;
use kelvin_engine::core::design::{DocId, Item};
use kelvin_engine::core::pcb_item::BoardItem;
use kelvin_engine::core::sch_typed::SchematicDraft;
use kelvin_engine::core::typed_items::{ADD_TYPED, REPLACE_TYPED, Typed};
use kelvin_engine::core::{describe, Applied, Author, BatchError, Call, Engine, Transaction};
use kelvin_engine::import::common::render_cache::fill_footprint_render_caches;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::track::BoardTrack;
use prost_types::Any;

use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types::{self as ct, SheetPath};
use crate::kiapi::common::{ApiResponseStatus, ApiStatusCode};
use crate::pcb::items::{ItemRef, child_ref};
use crate::server::{bad_request, status};

const DEFAULT_COMMIT_MESSAGE: &str = "Modification from API";

#[derive(Default)]
pub struct PendingCommit {
    pub calls: Vec<Call>,
    pub footprints: BTreeMap<Kiid, Footprint>,
    pub nets: Option<Vec<String>>,
    pub typed: Vec<BoardItem>,
    pub schematic: Option<SchematicDraft>,
    pub bases: BTreeMap<Kiid, (u64, BoardItem)>,
    pub followed: u64,
}

pub struct Versions {
    pub sheet: Option<SheetPath>,
    pub base: Any,
    pub agent: Any,
    pub from_agent: Vec<String>,
    pub kept_from_person: Vec<String>,
}

pub struct MergedItem {
    pub id: Kiid,
    pub versions: Option<Versions>,
}

fn with_created(base: &Footprint, staged: Footprint) -> Option<Footprint> {
    let mut kept = base.clone();
    kept.fields.extend(staged.fields.into_iter().filter(|field| child_ref(base, field.text.uuid).is_none()));
    kept.pads.extend(staged.pads.into_iter().filter(|pad| child_ref(base, pad.uuid).is_none()));
    kept.drawings.extend(staged.drawings.into_iter().filter(|drawing| child_ref(base, drawing.uuid()).is_none()));
    kept.zones.extend(staged.zones.into_iter().filter(|zone| child_ref(base, zone.uuid).is_none()));
    kept.points.extend(staged.points.into_iter().filter(|point| child_ref(base, point.uuid).is_none()));
    kept.groups.extend(staged.groups.into_iter().filter(|group| child_ref(base, group.uuid).is_none()));
    (kept != *base).then_some(kept)
}

fn renumber(item: &mut BoardItem, codes: &[i32]) {
    let follow = |net: &mut i32| {
        if let Some(code) = usize::try_from(*net).ok().and_then(|at| codes.get(at)) {
            *net = *code;
        }
    };
    let shape = |drawing: &mut Drawing| {
        if let Drawing::Shape(shape) = drawing {
            follow(&mut shape.net);
        }
    };
    match item {
        BoardItem::Track(BoardTrack::Track(track)) => follow(&mut track.net),
        BoardItem::Track(BoardTrack::Via(via)) => follow(&mut via.net),
        BoardItem::Zone(zone) => follow(&mut zone.net),
        BoardItem::Drawing(drawing) => shape(drawing),
        BoardItem::Footprint(footprint) => {
            footprint.pads.iter_mut().for_each(|pad| follow(&mut pad.net));
            footprint.zones.iter_mut().for_each(|zone| follow(&mut zone.net));
            footprint.drawings.iter_mut().for_each(shape);
        }
        BoardItem::Point(_) | BoardItem::Group(_) | BoardItem::Generator(_) => {}
    }
}

fn changes_item(call: &Call, typed: &[BoardItem], id: Kiid) -> bool {
    if call.command == REPLACE_TYPED {
        return call.args["index"].as_u64().and_then(|index| typed.get(index as usize)).is_some_and(|item| item.as_ref().uuid() == id);
    }
    call.args["ids"].as_array().is_some_and(|ids| ids.iter().any(|named| named.as_str() == Some(&id.to_string())))
}

fn put<T: Clone>(list: &mut Vec<T>, item: &T, id: impl Fn(&T) -> Kiid) {
    match list.iter_mut().find(|old| id(old) == id(item)) {
        Some(old) => old.clone_from(item),
        None => list.push(item.clone()),
    }
}

fn put_on(board: &mut Board, item: &BoardItem) {
    match item {
        BoardItem::Track(track) => put(&mut board.tracks, track, BoardTrack::uuid),
        BoardItem::Drawing(drawing) => put(&mut board.drawings, drawing, Drawing::uuid),
        BoardItem::Zone(zone) => put(&mut board.zones, &zone.clone().into(), |zone| zone.uuid),
        BoardItem::Point(point) => put(&mut board.points, point, |point| point.uuid),
        BoardItem::Group(group) => put(&mut board.groups, group, |group| group.uuid),
        BoardItem::Footprint(footprint) => put(&mut board.footprints, &footprint.clone().into(), |footprint| footprint.uuid),
        BoardItem::Generator(_) => {}
    }
}

impl PendingCommit {
    fn stages(&self, id: Kiid) -> bool {
        let of_part = self.footprints.contains_key(&id) || (compatible() && self.footprints.values().any(|footprint| child_ref(footprint, id).is_some()));
        of_part || self.calls.iter().any(|call| changes_item(call, &self.typed, id)) || self.schematic.as_ref().is_some_and(|draft| draft.stages(id))
    }

    fn unstage(&mut self, id: Kiid) -> bool {
        let before = self.calls.len();
        self.calls.retain(|call| !changes_item(call, &self.typed, id));
        let of_schematic = self.schematic.as_mut().is_some_and(|draft| draft.unstage(id));
        let staged = self.footprints.remove(&id);
        let of_part = staged.is_some();
        if let (Some(staged), Some((_, BoardItem::Footprint(base)))) = (staged, self.bases.get(&id))
            && let Some(kept) = with_created(base, staged)
        {
            self.footprints.insert(id, kept);
        }
        of_part || self.calls.len() != before || of_schematic
    }

    pub fn deletes(&self, item: &ItemRef, id: Kiid) -> bool {
        let root = match item {
            ItemRef::Pad(_, parent) | ItemRef::Field(_, parent) => parent.uuid,
            ItemRef::Drawing(_, Some(parent)) | ItemRef::Zone(_, Some(parent)) | ItemRef::Group(_, Some(parent)) | ItemRef::Point(_, Some(parent)) => parent.uuid,
            _ => id,
        };
        compatible() && self.calls.iter().any(|call| ["item.delete", "board_item.ungroup"].contains(&call.command.as_str()) && changes_item(call, &self.typed, root))
    }

    pub fn staged(&self, id: Kiid) -> Option<BoardItem> {
        let part = self.footprints.get(&id).map(|footprint| BoardItem::Footprint(footprint.clone()));
        part.or_else(|| self.calls.iter().rev().filter(|call| call.command == REPLACE_TYPED).find(|call| changes_item(call, &self.typed, id)).and_then(|call| self.typed.get(call.args["index"].as_u64()? as usize)).cloned())
    }

    fn shown_on(&self, board: &Board) -> Board {
        let mut shown = board.clone();
        if let Some(nets) = &self.nets {
            shown.nets.clone_from(nets);
        }
        for footprint in &mut shown.footprints {
            if let Some(staged) = self.footprints.get(&footprint.uuid) {
                *footprint = staged.clone().into();
            }
        }
        for call in &self.calls {
            let typed = call.args["index"].as_u64().and_then(|index| self.typed.get(index as usize));
            if let Some(item) = typed.filter(|_| call.command == ADD_TYPED || call.command == REPLACE_TYPED) {
                put_on(&mut shown, item);
            } else if ["item.delete", "board_item.ungroup"].contains(&call.command.as_str()) {
                let gone: Vec<Kiid> = call.args["ids"].as_array().into_iter().flatten().filter_map(|id| Kiid::parse(id.as_str()?)).collect();
                shown.footprints.retain(|item| !gone.contains(&item.uuid));
                shown.tracks.retain(|item| !gone.contains(&item.uuid()));
                shown.drawings.retain(|item| !gone.contains(&item.uuid()));
                shown.zones.retain(|item| !gone.contains(&item.uuid));
                shown.points.retain(|item| !gone.contains(&item.uuid));
                shown.groups.retain(|item| !gone.contains(&item.uuid));
            }
        }
        shown
    }

    fn as_old_as(&self, id: Kiid) -> Option<u64> {
        let part = || self.footprints.iter().find(|(_, footprint)| child_ref(footprint, id).is_some()).and_then(|(part, _)| self.bases.get(part));
        self.bases.get(&id).or_else(part).map(|(since, _)| *since)
    }

    pub fn restage(&mut self, item: BoardItem) {
        match item {
            BoardItem::Footprint(footprint) => drop(self.footprints.insert(footprint.uuid, footprint)),
            item => {
                let id = item.as_ref().uuid();
                self.typed.iter_mut().filter(|staged| staged.as_ref().uuid() == id).for_each(|staged| staged.clone_from(&item));
            }
        }
    }

    pub fn drop_deleted(&mut self, engine: &Engine) -> Vec<Kiid> {
        let there = |id: Kiid| engine.design().locate(DocId::Board, id).is_some();
        self.calls.retain(|call| call.command != "item.delete" || call.args["ids"].as_array().is_none_or(|ids| ids.iter().filter_map(|id| Kiid::parse(id.as_str()?)).all(there)));
        let added = self.calls.iter().filter(|call| call.command == ADD_TYPED);
        let made: BTreeSet<Kiid> = added.filter_map(|call| Some(self.typed.get(call.args["index"].as_u64()? as usize)?.as_ref().uuid())).collect();
        for item in &mut self.typed {
            if let BoardItem::Group(group) = item {
                group.members.retain(|member| there(*member) || made.contains(member));
            }
        }
        let gone: Vec<Kiid> = self.bases.keys().copied().filter(|id| !there(*id)).collect();
        gone.into_iter().filter(|id| {
            self.bases.remove(id);
            let before = self.calls.len();
            let typed = &self.typed;
            self.calls.retain(|call| !changes_item(call, typed, *id));
            self.footprints.remove(id).is_some() || self.calls.len() != before
        }).collect()
    }

    fn follow_nets(&mut self, live: &[String]) {
        let Some(mine) = self.nets.as_mut().filter(|mine| !mine.starts_with(live)) else { return };
        let mut nets = live.to_vec();
        let mut at: HashMap<String, i32> = nets.iter().cloned().zip(0..).collect();
        let codes: Vec<i32> = std::mem::take(mine).into_iter().map(|name| {
            *at.entry(name.clone()).or_insert_with(|| {
                nets.push(name);
                nets.len() as i32 - 1
            })
        }).collect();
        *mine = nets;
        self.typed.iter_mut().chain(self.bases.values_mut().map(|(_, base)| base)).for_each(|item| renumber(item, &codes));
        for footprint in self.footprints.values_mut() {
            let mut item = BoardItem::Footprint(std::mem::take(footprint));
            renumber(&mut item, &codes);
            if let BoardItem::Footprint(renumbered) = item {
                *footprint = renumbered;
            }
        }
    }

    fn note_bases(&mut self, engine: &Engine) {
        let design = engine.design();
        let replaced = self.calls.iter().filter(|call| call.command == REPLACE_TYPED).filter_map(|call| Some(self.typed.get(call.args["index"].as_u64()? as usize)?.as_ref().uuid()));
        for id in self.footprints.keys().copied().chain(replaced) {
            if !self.bases.contains_key(&id)
                && let Some(slot) = design.locate(DocId::Board, id)
                && let Item::Board(item) = design.get(DocId::Board, slot)
            {
                self.bases.insert(id, (engine.coedit().log().last(), item));
            }
        }
        if !self.typed.is_empty() || !self.footprints.is_empty() {
            self.nets.get_or_insert_with(|| board_nets(engine));
        }
    }
}

#[derive(Default)]
pub struct Commits {
    commits: BTreeMap<(u64, String), (Kiid, PendingCommit)>,
    active_clients: BTreeSet<(u64, String)>,
    merged: Vec<MergedItem>,
}

fn commit_key(connection: u64, client: &str) -> (u64, String) {
    (connection, client.to_owned())
}

fn named(request: &cmd::EndCommit, id: &Kiid) -> Result<(), ApiResponseStatus> {
    let requested = request.id.as_ref().map_or("", |id| id.value.as_str());
    if requested == id.to_string() { Ok(()) } else { Err(bad_request(format!("the id {requested} does not match the commit in progress"))) }
}

impl Commits {
    pub fn left_behind(&self, engine: &Engine, connection: u64, client: &str) -> bool {
        self.is_active(connection, client) && self.commits.get(&commit_key(connection, client)).is_some_and(|(_, pending)| pending.followed != engine.coedit().log().last())
    }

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

    pub fn shown_on<'a>(&self, connection: u64, client: &str, board: &'a Board) -> Cow<'a, Board> {
        let pending = self.commits.get(&commit_key(connection, client)).map(|(_, pending)| pending).filter(|pending| compatible() && (!pending.calls.is_empty() || !pending.footprints.is_empty()));
        pending.map_or(Cow::Borrowed(board), |pending| Cow::Owned(pending.shown_on(board)))
    }

    pub fn as_old_as(&self, connection: u64, client: &str, id: Kiid) -> Option<u64> {
        self.commits.get(&commit_key(connection, client))?.1.as_old_as(id)
    }

    pub fn follow_nets(&mut self, engine: &Engine) {
        if let Some((_, board)) = &engine.design().board {
            self.commits.values_mut().for_each(|(_, pending)| pending.follow_nets(&board.nets));
        }
    }

    pub fn note_bases(&mut self, engine: &Engine) {
        self.commits.values_mut().for_each(|(_, pending)| pending.note_bases(engine));
    }

    pub fn note_merged(&mut self, merged: Vec<MergedItem>) {
        self.merged.extend(merged);
    }

    pub fn take_merged(&mut self) -> Vec<MergedItem> {
        std::mem::take(&mut self.merged)
    }

    pub fn may_end(&self, engine: &Engine, connection: u64, client: &str, request: &cmd::EndCommit) -> Result<bool, ApiResponseStatus> {
        if !compatible() || request.action() != cmd::CommitAction::CmaCommit || !self.is_active(connection, client) {
            return Ok(false);
        }
        if engine.drafting() {
            return Err(status(ApiStatusCode::AsBusy, "an edit is in progress; the commit is still open, end it again"));
        }
        self.commits.get(&commit_key(connection, client)).map_or(Ok(()), |(id, _)| named(request, id))?;
        Ok(true)
    }

    pub fn is_empty(&self) -> bool {
        self.commits.is_empty()
    }

    pub fn stages(&self, id: Kiid) -> bool {
        self.commits.values().any(|(_, pending)| pending.stages(id))
    }

    pub fn deletes(&self, connection: u64, client: &str, item: &ItemRef, id: Kiid) -> bool {
        self.commits.get(&commit_key(connection, client)).is_some_and(|(_, pending)| pending.deletes(item, id))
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

    pub fn drop_leftovers(&mut self) {
        let active = &self.active_clients;
        self.commits.retain(|key, _| active.contains(key));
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
            calls.push(Call { command: REPLACE_TYPED.to_owned(), args: serde_json::json!({ "index": typed.len() }) });
            typed.push(BoardItem::Footprint(footprint));
        }
        if calls.is_empty() {
            return Ok(());
        }
        let label = if message.is_empty() { DEFAULT_COMMIT_MESSAGE } else { message };
        as_client(engine, client, |engine, author| engine.apply_typed(Transaction { label: label.to_owned(), author, calls }, Typed { nets: Some(nets), items: typed, ..Typed::default() }))
            .map(|_| ())
            .map_err(|error| bad_request(error.to_string()))
    }

    pub fn begin(&mut self, connection: u64, client: &str) -> Result<cmd::BeginCommitResponse, ApiResponseStatus> {
        let key = commit_key(connection, client);
        if self.commits.contains_key(&key) && (!compatible() || self.is_active(connection, client)) {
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
                named(request, id)?;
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
    let edited = edit(engine, Author::Agent { name: name.to_owned() });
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
