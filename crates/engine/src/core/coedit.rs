// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/backplane_coedit.cpp, common/undo_redo_container.cpp
// (Overlaps, FindNewest, DependentsAfter, ChangeFromUndoList) and pcbnew/undo_redo.cpp (takeAt, UndoChangeBySeq).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use crate::kiid::Kiid;
use crate::pcb::footprint::Footprint;
use crate::sch::screen::SchItem;

use super::commit::Picker;
use super::design::{Design, DocId, Held, Slot};
use super::pcb_item::BoardRef;
use super::runs::Entry;
use super::{Applied, Engine};

const LOG_CAPACITY: usize = 4096;
const NOTICE_CAPACITY: usize = 256;
const PAST_CAPACITY: usize = 64;
const READ_CAPACITY: usize = 1 << 17;

impl Applied {
    pub fn join(&mut self, next: Applied) {
        self.revision = next.revision;
        self.description = next.description;
        self.diff.added.extend(next.diff.added);
        self.diff.removed.extend(next.diff.removed);
        self.diff.modified.extend(next.diff.modified);
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Change {
    pub seq: u64,
    pub doc: &'static str,
    pub actor: String,
    pub description: String,
    pub created: Vec<String>,
    pub modified: Vec<String>,
    pub deleted: Vec<String>,
    pub rebased: bool,
    pub undo: bool,
    pub by: String,
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub kind: &'static str,
    pub actor: String,
    pub doc: &'static str,
    pub details: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    pub task: String,
    pub state: String,
    pub updated: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    Change(Change),
    Notice(Notice),
}

pub enum Kept<'a> {
    Copy(&'a Held),
    Unchanged,
    Lost,
}

#[derive(Debug, Default)]
struct Reads {
    documents: BTreeMap<&'static str, u64>,
    items: BTreeMap<Kiid, u64>,
}

#[derive(Debug, Default)]
pub struct Log {
    last: u64,
    changes: VecDeque<Change>,
    notices: VecDeque<Notice>,
    heard: VecDeque<Heard>,
    reads: BTreeMap<String, Reads>,
    activities: BTreeMap<String, Activity>,
}

#[derive(Debug, Clone, Default)]
pub struct CoEdit(Arc<Mutex<Log>>);

impl CoEdit {
    pub fn log(&self) -> MutexGuard<'_, Log> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

pub fn actor_for_client(client: &str) -> &str {
    match client {
        "" => "api",
        client if client.starts_with("person:") => "",
        client => client,
    }
}

impl Log {
    fn hear(&mut self, heard: Heard) {
        self.heard.push_back(heard);
        if self.heard.len() > LOG_CAPACITY {
            self.heard.pop_front();
        }
    }

    pub(super) fn record(&mut self, change: Change) -> u64 {
        self.last += 1;
        let change = Change { seq: self.last, at: now_ms(), ..change };
        self.changes.push_back(change.clone());
        if self.changes.len() > LOG_CAPACITY {
            self.changes.pop_front();
        }
        self.hear(Heard::Change(change));
        self.last
    }

    pub fn post(&mut self, notice: Notice) {
        self.notices.push_back(notice.clone());
        if self.notices.len() > NOTICE_CAPACITY {
            self.notices.pop_front();
        }
        self.hear(Heard::Notice(notice));
    }

    pub fn last(&self) -> u64 {
        self.last
    }

    pub fn since(&self, since: u64, doc: &str) -> (Vec<Change>, bool) {
        let lost = self.changes.front().is_some_and(|first| since + 1 < first.seq);
        (self.changes.iter().filter(|change| change.seq > since && (doc.is_empty() || change.doc == doc)).cloned().collect(), lost)
    }

    pub fn notices_for(&mut self, actor: &str, clear: bool) -> Vec<Notice> {
        let wanted = |notice: &Notice| actor.is_empty() || notice.actor == actor;
        let found = self.notices.iter().filter(|notice| wanted(notice)).cloned().collect();
        if clear {
            self.notices.retain(|notice| !wanted(notice));
        }
        found
    }

    pub fn last_read(&self, actor: &str, doc: &str, ids: &[Kiid]) -> u64 {
        let Some(reads) = self.reads.get(actor) else { return 0 };
        ids.iter().filter_map(|id| reads.items.get(id)).chain(reads.documents.get(doc)).max().copied().unwrap_or(0)
    }

    pub fn person_changed_after(&self, ids: &[Kiid], since: u64) -> Option<u64> {
        let ids: Vec<String> = ids.iter().map(Kiid::to_string).collect();
        let by_person = |change: &Change| if change.undo { !change.by.starts_with("agent:") } else { change.actor.is_empty() };
        let of_person = |change: &&Change| by_person(change) && change.modified.iter().any(|modified| ids.contains(modified));
        self.changes.iter().rev().take_while(|change| change.seq > since).find(of_person).map(|change| change.at)
    }

    fn naming(&self, id: Kiid, since: u64) -> impl Iterator<Item = u64> {
        let id = id.to_string();
        let names = move |change: &&Change| change.seq > since && [&change.created, &change.modified, &change.deleted].iter().any(|ids| ids.contains(&id));
        self.changes.iter().filter(names).map(|change| change.seq)
    }

    pub fn note_read(&mut self, actor: &str, items: impl IntoIterator<Item = (Kiid, u64)>) {
        let first = self.changes.front().map_or(0, |first| first.seq);
        let known = &mut self.reads.entry(actor.to_owned()).or_default().items;
        known.extend(items);
        if known.len() > READ_CAPACITY {
            known.retain(|_, read| *read >= first);
        }
    }

    pub fn note_read_document(&mut self, actor: &str, doc: &'static str, read: u64) {
        self.reads.entry(actor.to_owned()).or_default().documents.insert(doc, read);
    }

    pub fn set_activity(&mut self, actor: String, activity: Activity) {
        self.activities.insert(actor, Activity { updated: now_ms(), ..activity });
    }

    pub fn set_state(&mut self, actor: &str, state: &str) {
        let activity = self.activities.entry(actor.to_owned()).or_insert_with(|| Activity { task: String::new(), state: String::new(), updated: 0 });
        (activity.state, activity.updated) = (state.to_owned(), now_ms());
    }

    pub fn at_work(&self) -> impl Iterator<Item = (&String, &Activity)> {
        self.activities.iter().filter(|(_, activity)| activity.state != "idle")
    }

    pub fn recent_items(&self, actor: &str, window_ms: u64) -> BTreeSet<&String> {
        let since = now_ms().saturating_sub(window_ms);
        let own = |change: &&Change| change.actor.split('#').next() == Some(actor) && !change.undo;
        self.changes.iter().rev().take_while(|change| change.at >= since).filter(own).flat_map(|change| change.created.iter().chain(&change.modified)).collect()
    }

    pub fn of_agents(&self) -> impl Iterator<Item = &Change> {
        self.changes.iter().rev().filter(|change| !change.actor.is_empty() && change.actor != "file" && !change.undo)
    }

    pub fn take_heard(&mut self) -> VecDeque<Heard> {
        std::mem::take(&mut self.heard)
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Key<'a> {
    Item(Kiid),
    LibSymbol(DocId, &'a str),
    Snapshot(&'static str, usize),
}

fn key(picker: &Picker) -> Key<'_> {
    match picker {
        Picker::New { id, .. } => Key::Item(*id),
        Picker::Deleted { item, .. } | Picker::Changed { item, .. } => Key::Item(item.uuid()),
        Picker::LibSymbol { doc, name, .. } => Key::LibSymbol(*doc, name),
        Picker::Nets { .. } => Key::Snapshot("nets", 0),
        Picker::DrawingSheet { .. } => Key::Snapshot("drawing_sheet", 0),
        Picker::Screen { index, .. } => Key::Snapshot("screen", *index),
        Picker::ScreenSettings { index, .. } => Key::Snapshot("page_settings", *index),
        Picker::Project { .. } => Key::Snapshot("project", 0),
        Picker::BoardSettings { .. } => Key::Snapshot("board_structure", 0),
        Picker::Distances { .. } => Key::Snapshot("distances", 0),
        Picker::DrcRules { .. } => Key::Snapshot("rules", 0),
        Picker::Target { index, .. } => Key::Snapshot("target", *index),
        Picker::PadMaster { .. } => Key::Snapshot("pad_master", 0),
        Picker::SchVariants { .. } => Key::Snapshot("sch_variants", 0),
        Picker::BusAliases { .. } => Key::Snapshot("bus_aliases", 0),
        Picker::BoardVariants { .. } => Key::Snapshot("variants", 0),
        Picker::BoardEmbeddedFiles { .. } => Key::Snapshot("embedded_files", 0),
        Picker::BoardMarkers { .. } => Key::Snapshot("markers", 0),
        Picker::BoardPlan { .. } => Key::Snapshot("plan", 0),
        Picker::RepeatItems { .. } => Key::Snapshot("repeat", 0),
        Picker::SchEmbeddedFiles { .. } => Key::Snapshot("sch_embedded_files", 0),
        Picker::Library { index, .. } => Key::Snapshot("library", *index),
        Picker::Schematic { .. } => Key::Snapshot("schematic", 0),
    }
}

fn overlap(a: &[Picker], b: &[Picker]) -> bool {
    let counts = |picker: &&Picker| !matches!(picker, Picker::RepeatItems { .. } | Picker::BoardMarkers { .. } | Picker::Nets { .. });
    let mine: BTreeSet<Key> = a.iter().filter(counts).map(key).collect();
    let whole = |pickers: &[Picker]| pickers.iter().any(|picker| matches!(picker, Picker::Schematic { .. }));
    whole(a) || whole(b) || b.iter().filter(counts).any(|picker| mine.contains(&key(picker)))
}

fn dependents(stack: &[Entry], index: usize, all: bool) -> Vec<usize> {
    let mut found = vec![index];
    for later in index + 1..stack.len() {
        if all || found.iter().any(|&seed| overlap(&stack[seed].pickers, &stack[later].pickers)) {
            found.push(later);
        }
    }
    found
}

fn doc_name(doc: Option<DocId>) -> Option<&'static str> {
    Some(match doc? {
        DocId::Board => "pcb",
        DocId::Screen(_) => "sch",
        DocId::Footprint(_) => "footprint",
        DocId::SymbolLib(_) => "symbol",
        DocId::DrawingSheet => return None,
    })
}

fn changes(entry: &Entry, undo: bool) -> Vec<Change> {
    let mut found: BTreeMap<&'static str, Change> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for picker in &entry.pickers {
        let Some(doc) = doc_name(picker.doc()) else { continue };
        let id = match picker {
            Picker::New { id, .. } => id.to_string(),
            Picker::Deleted { item, .. } | Picker::Changed { item, .. } => item.uuid().to_string(),
            Picker::BoardPlan { .. } => "plan".to_owned(),
            Picker::BoardSettings { .. } => "board_structure".to_owned(),
            Picker::ScreenSettings { .. } => "page_settings".to_owned(),
            Picker::LibSymbol { doc: DocId::SymbolLib(_), name, .. } => name.clone(),
            _ => continue,
        };
        if !seen.insert((doc, id.clone())) {
            continue;
        }
        let change = found.entry(doc).or_insert_with(|| Change { doc, actor: entry.actor.clone(), description: entry.label.clone(), undo, ..Change::default() });
        match picker {
            Picker::New { .. } => change.created.push(id),
            Picker::Deleted { .. } => change.deleted.push(id),
            _ => change.modified.push(id),
        }
    }
    found.into_values().collect()
}

fn extends(now: &[String], before: &[String]) -> bool {
    now.starts_with(before)
}

pub(super) fn placed(design: &Design, picker: Picker) -> Option<Picker> {
    Some(match picker {
        Picker::New { doc, slot, id, kind } => Picker::New { doc, slot: design.locate_near(doc, id, slot)?, id, kind },
        Picker::Changed { doc, slot, item } => Picker::Changed { doc, slot: design.locate_near(doc, item.uuid(), slot)?, item },
        Picker::Deleted { doc, slot, item } => {
            if design.locate(doc, item.uuid()).is_some() {
                return None;
            }
            let end = design.end_slot(doc, slot.list).index;
            Picker::Deleted { doc, slot: Slot { index: slot.index.min(end), ..slot }, item }
        }
        Picker::Nets { other } if extends(design.nets(), &other) => return None,
        Picker::LibSymbol { doc: doc @ DocId::Screen(_), name, other: None } => {
            let used = design.screen(doc).items.iter().any(|item| matches!(item, SchItem::Symbol(symbol) if symbol.sch_symbol_library_name() == name));
            return (!used).then_some(Picker::LibSymbol { doc, name, other: None });
        }
        other => other,
    })
}

fn differing<'a, T: 'a>(doc: &'static str, old: impl Iterator<Item = (Kiid, T)>, new: impl Iterator<Item = (Kiid, T)>, same: impl Fn(&T, &T) -> bool) -> Option<Change> {
    let mut old: BTreeMap<Kiid, T> = old.collect();
    let mut change = Change { doc, ..Change::default() };
    for (id, now) in new {
        match old.remove(&id) {
            None => change.created.push(id.to_string()),
            Some(before) if !same(&before, &now) => change.modified.push(id.to_string()),
            Some(_) => {}
        }
    }
    change.deleted.extend(old.keys().map(Kiid::to_string));
    (change.created.len() + change.modified.len() + change.deleted.len() > 0).then_some(change)
}

fn same_on_board(old: &BoardRef, new: &BoardRef) -> bool {
    let without_generated_ids = |footprint: &Footprint| {
        let mut bare = footprint.clone();
        let generated: Vec<Kiid> = std::mem::take(&mut bare.generated_field_ids).into_iter().map(|(id, _)| id).collect();
        for field in bare.fields.iter_mut().filter(|field| generated.contains(&field.text.uuid)) {
            field.text.uuid = Kiid::NIL;
        }
        bare
    };
    match (old, new) {
        (BoardRef::Footprint(old), BoardRef::Footprint(new)) if !old.generated_field_ids.is_empty() => without_generated_ids(old) == without_generated_ids(new),
        _ => old == new,
    }
}

fn board_items(design: &Design) -> impl Iterator<Item = (Kiid, BoardRef<'_>)> {
    design.board.iter().flat_map(|_| design.board_items()).map(|(_, item)| (item.uuid(), item))
}

fn sheet_items(design: &Design) -> impl Iterator<Item = (Kiid, &SchItem)> {
    design.schematic.iter().flat_map(|schematic| &schematic.screens).flat_map(|entry| &entry.screen.items).map(|item| (item.uuid(), item))
}

impl Engine {
    pub fn take_over(&mut self, previous: &Engine, description: &str) {
        self.join_coedit(&previous.coedit);
        if !crate::backplane::compatible() {
            return;
        }
        let (old, new) = (&previous.design, &self.design);
        let changes = [differing("pcb", board_items(old), board_items(new), same_on_board), differing("sch", sheet_items(old), sheet_items(new), PartialEq::eq)];
        for change in changes.into_iter().flatten() {
            self.coedit.log().record(Change { description: description.to_owned(), ..change });
        }
    }

    pub fn coedit(&self) -> &CoEdit {
        &self.coedit
    }

    pub fn join_coedit(&mut self, shared: &CoEdit) {
        if !Arc::ptr_eq(&self.coedit.0, &shared.0) {
            self.past.clear();
            for entry in self.undo.iter_mut().chain(&mut self.redo) {
                entry.seqs.clear();
                entry.steps.clear();
            }
        }
        self.coedit = shared.clone();
    }

    pub fn actor(&self) -> &str {
        &self.actor
    }

    pub fn act_as(&mut self, actor: &str) -> String {
        std::mem::replace(&mut self.actor, actor.to_owned())
    }

    pub fn set_rebasing(&mut self, rebasing: bool) {
        self.rebasing = rebasing;
    }

    pub fn copy_at(&self, id: Kiid, since: u64) -> Kept<'_> {
        let of_item = |picker: &Picker| match picker {
            Picker::New { id: new, .. } => *new == id,
            Picker::Changed { item, .. } | Picker::Deleted { item, .. } => item.uuid() == id,
            _ => false,
        };
        let entries: Vec<&Entry> = self.undo.iter().chain(&self.redo).chain(&self.past).filter(|entry| entry.pickers.iter().any(of_item)).collect();
        let known = |seq: u64| entries.iter().any(|entry| entry.seqs.contains(&seq) || entry.steps.contains(&seq));
        let joined = |entry: &&Entry| entry.seqs.iter().any(|seq| *seq <= since) && entry.seqs.iter().any(|seq| *seq > since);
        if !self.coedit.log().naming(id, since).all(known) || entries.iter().any(joined) {
            return Kept::Lost;
        }
        let first_after = |entry: &&Entry| {
            let mut after = entry.steps.iter().filter(|step| **step > since);
            let first = after.next().copied()?;
            (after.count() % 2 == 0).then_some(first)
        };
        let Some((_, entry)) = entries.iter().filter_map(|entry| Some((first_after(entry)?, *entry))).min_by_key(|found| found.0) else { return Kept::Unchanged };
        let copy = entry.pickers.iter().find_map(|picker| match picker {
            Picker::Changed { item, .. } if item.uuid() == id => Some(item),
            _ => None,
        });
        copy.map_or(Kept::Lost, Kept::Copy)
    }

    pub(super) fn record_newest(&mut self) {
        let Some(entry) = self.undo.last_mut() else { return };
        self.mingled |= !entry.actor.is_empty();
        entry.steps.pop();
        for change in changes(entry, false) {
            entry.seqs.push(self.coedit.log().record(Change { rebased: self.rebasing, ..change }));
        }
        entry.steps.extend(entry.seqs.last());
    }

    pub(super) fn record_undone(&self, entry: &mut Entry) {
        let steps = changes(entry, true).into_iter().map(|change| self.coedit.log().record(Change { by: self.actor.clone(), ..change }));
        entry.steps.extend(steps.last());
    }

    pub(super) fn clear_redo_after(&mut self) {
        let Some(newest) = self.undo.last() else { return };
        let other_nets = |entry: &Entry| entry.pickers.iter().any(|picker| matches!(picker, Picker::Nets { other } if !extends(other, self.design.nets())));
        if newest.actor.is_empty() || self.redo.iter().any(|entry| overlap(&entry.pickers, &newest.pickers) || other_nets(entry)) {
            self.past.append(&mut self.redo);
            self.past.drain(..self.past.len().saturating_sub(if crate::backplane::compatible() { PAST_CAPACITY } else { 0 }));
        }
    }

    pub(super) fn append_at(&mut self) -> bool {
        let Some(index) = self.undo.iter().rposition(|entry| entry.actor == self.actor) else { return false };
        if dependents(&self.undo, index, false).len() > 1 {
            return false;
        }
        let entry = self.undo.remove(index);
        self.undo.push(entry);
        true
    }

    pub(super) fn newest_of_person(&self, redo: bool) -> Option<usize> {
        if redo { &self.redo } else { &self.undo }.iter().rposition(|entry| entry.actor.is_empty())
    }

    pub(super) fn step(&mut self, index: usize, redo: bool) -> Option<Applied> {
        let (stack, verb) = if redo { (&self.redo, "Redo") } else { (&self.undo, "Undo") };
        let renumbers = stack.get(index)?.pickers.iter().any(|picker| matches!(picker, Picker::Nets { other } if !extends(self.design.nets(), other) && !redo));
        let taken = dependents(stack, index, renumbers);
        self.mingled |= index + taken.len() != stack.len();
        let because = stack[index].label.clone();
        let mut all: Option<Applied> = None;
        for at in taken.into_iter().rev() {
            let entry = if redo { self.redo.remove(at) } else { self.undo.remove(at) };
            if at != index {
                let by = if self.actor.is_empty() { "person" } else { &self.actor };
                let doc = entry.pickers.iter().find_map(|picker| doc_name(picker.doc())).unwrap_or("pcb");
                let details = json!({ "seq": entry.seqs.last(), "description": entry.label, "because": because, "by": by });
                self.coedit.log().post(Notice { kind: "undo_took_back", actor: entry.actor.clone(), doc, details });
            }
            let step = self.restore(entry, verb, redo);
            match all.as_mut() {
                Some(all) => all.join(step),
                None => all = Some(step),
            }
        }
        all
    }

    pub fn step_in_order(&mut self, redo: bool) -> Option<Applied> {
        let depth = if redo { self.redo.len() } else { self.undo.len() };
        self.ready_to_step(!redo)?;
        self.step(depth.checked_sub(1)?, redo)
    }

    pub fn undo_change(&mut self, seq: u64) -> Result<Applied, &'static str> {
        let index = self.undo.iter().position(|entry| entry.seqs.contains(&seq)).ok_or("that change is no longer in the undo history")?;
        self.ready_to_step(true).and_then(|()| self.step(index, false)).ok_or("an edit is in progress")
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::core::Call;

    const TRACKS: [&str; 4] =
        ["dddddddd-0000-4000-8000-0000000000a1", "dddddddd-0000-4000-8000-0000000000a2", "dddddddd-0000-4000-8000-0000000000a3", "dddddddd-0000-4000-8000-0000000000a4"];

    fn board(name: &str) -> Engine {
        let file = crate::test_ref::scratch(name).join("t.kicad_pcb");
        let tracks: String = TRACKS.iter().enumerate().map(|(at, id)| format!("(segment (start {} 110) (end {} 110) (width 0.25) (layer \"F.Cu\") (uuid \"{id}\"))", 100 + 10 * at, 105 + 10 * at)).collect();
        std::fs::write(&file, format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) {tracks})")).unwrap();
        Engine::open(&file).unwrap()
    }

    fn edit(engine: &mut Engine, actor: &str, command: &str, args: Value) {
        let before = engine.act_as(actor);
        engine.apply_batch(&[Call { command: command.to_owned(), args }]).unwrap();
        engine.act_as(&before);
    }

    fn shift(engine: &mut Engine, actor: &str, track: usize) {
        edit(engine, actor, "item.move", json!({ "ids": [TRACKS[track]], "dx": 1_000_000, "dy": 0 }));
    }

    fn starts(engine: &Engine) -> BTreeMap<String, i32> {
        engine.design().pcb().tracks.iter().filter_map(|track| match track {
            crate::pcb::track::BoardTrack::Track(track) => Some((track.uuid.to_string(), track.start.x)),
            crate::pcb::track::BoardTrack::Via(_) => None,
        }).collect()
    }

    #[test]
    fn the_person_s_undo_leaves_a_newer_agent_change_and_finds_its_own_track_after_the_agent_removed_one_before_it() {
        let mut engine = board("coedit-own-undo");
        let before = starts(&engine);
        shift(&mut engine, "", 2);
        edit(&mut engine, "agent:one", "item.delete", json!({ "ids": [TRACKS[0]] }));
        engine.undo().unwrap();
        let mut left = before.clone();
        left.remove(TRACKS[0]);
        assert_eq!(starts(&engine), left);
        assert!(!engine.can_undo(), "the agent's change is not the person's to undo with Ctrl+Z");
        assert!(engine.has_unsaved_changes(), "the agent's change still has to be saved");
        let seq = engine.coedit().log().since(0, "pcb").0.iter().find(|change| change.actor == "agent:one").unwrap().seq;
        engine.undo_change(seq).unwrap();
        assert_eq!(starts(&engine), before);
        assert_eq!(engine.undo_change(seq), Err("that change is no longer in the undo history"));
    }

    #[test]
    fn an_undo_first_takes_back_the_agent_changes_built_on_it_and_tells_the_agent() {
        let mut engine = board("coedit-took-back");
        let before = starts(&engine);
        shift(&mut engine, "", 1);
        shift(&mut engine, "agent:one", 1);
        shift(&mut engine, "agent:two", 3);
        engine.undo().unwrap();
        let mut expected = before.clone();
        *expected.get_mut(TRACKS[3]).unwrap() += 1_000_000;
        assert_eq!(starts(&engine), expected);
        let notices = engine.coedit().log().notices_for("", true);
        assert_eq!(notices.iter().map(|notice| (notice.kind, notice.actor.as_str(), &notice.details["by"])).collect::<Vec<_>>(), [("undo_took_back", "agent:one", &json!("person"))]);
        shift(&mut engine, "agent:two", 3);
        assert!(engine.can_redo(), "an agent's change elsewhere keeps the person's redo");
        shift(&mut engine, "agent:two", 1);
        assert!(!engine.can_redo(), "an agent's change of the same track clears it");
    }

    #[test]
    fn an_older_change_goes_back_to_its_own_track_and_a_redo_never_moves_copper_of_an_agent_to_another_net() {
        let mut engine = board("coedit-older");
        let before = starts(&engine);
        shift(&mut engine, "", 2);
        edit(&mut engine, "", "item.delete", json!({ "ids": [TRACKS[0]] }));
        engine.undo_change(1).unwrap();
        let mut left = before.clone();
        left.remove(TRACKS[0]);
        assert_eq!(starts(&engine), left);
        engine.undo().unwrap();
        assert_eq!(starts(&engine), before);

        let mut engine = board("coedit-redo-nets");
        let add = |engine: &mut Engine, actor: &str, net: &str| {
            let before = engine.act_as(actor);
            let mut nets = engine.design().nets().to_vec();
            nets.push(net.to_owned());
            let mut track = engine.design().pcb().tracks[0].clone();
            if let crate::pcb::track::BoardTrack::Track(track) = &mut track {
                (track.uuid, track.net) = (Kiid::random(), nets.len() as i32 - 1);
            }
            let calls = vec![Call { command: crate::core::typed_items::ADD_TYPED.to_owned(), args: json!({ "index": 0 }) }];
            let typed = crate::core::typed_items::Typed { nets: Some(nets), items: vec![crate::core::pcb_item::BoardItem::Track(track)], ..Default::default() };
            engine.apply_typed(crate::core::Transaction { label: net.to_owned(), author: crate::core::Author::Human, calls }, typed).unwrap();
            engine.act_as(&before);
        };
        add(&mut engine, "", "OF_PERSON");
        engine.undo().unwrap();
        add(&mut engine, "agent:one", "OF_AGENT");
        engine.redo();
        let board = engine.design().pcb();
        let Some(crate::pcb::track::BoardTrack::Track(track)) = board.tracks.iter().find(|track| starts(&engine).contains_key(&track.uuid().to_string()) && !TRACKS.contains(&track.uuid().to_string().as_str())) else { panic!("the track of the agent is there") };
        assert_eq!(board.nets[track.net as usize], "OF_AGENT");
    }

    #[test]
    fn a_plugin_run_is_folded_only_when_all_of_it_is_by_one_actor_and_the_note_of_an_undo_names_the_person_s_items() {
        let mut engine = board("coedit-fold");
        let before = starts(&engine);
        let run = |engine: &mut Engine, actor: &str, track: usize| {
            let before = engine.act_as(actor);
            let calls = vec![Call { command: "item.move".to_owned(), args: json!({ "ids": [TRACKS[track]], "dx": 1_000_000, "dy": 0 }) }];
            engine.apply(crate::core::Transaction { label: "move".to_owned(), author: crate::core::Author::Agent { name: actor.to_owned() }, calls }).unwrap();
            engine.act_as(&before);
        };
        run(&mut engine, "plugin", 0);
        run(&mut engine, "agent:one", 1);
        engine.merge_undo_since(0, "run");
        engine.undo_change(2).unwrap();
        let mut left = before.clone();
        *left.get_mut(TRACKS[0]).unwrap() += 1_000_000;
        assert_eq!(starts(&engine), left, "the change of the agent has its own number");
        run(&mut engine, "plugin", 2);
        engine.merge_undo_since(0, "run");
        assert_eq!(engine.undo_depth(), 1);
        shift(&mut engine, "", 3);
        run(&mut engine, "agent:one", 1);
        assert_eq!(engine.history_items(false).map(|(_, id, _)| id.to_string()).collect::<Vec<_>>(), [TRACKS[3]]);
        engine.undo_change(4).unwrap();
        assert_eq!(starts(&engine).iter().filter(|(id, at)| before[*id] != **at).count(), 2, "either number of the run takes all of it back");
    }

    #[test]
    fn any_mix_of_changes_undos_and_redos_by_three_authors_steps_back_to_the_first_board() {
        for seed in 1..=60_u64 {
            let mut engine = board("coedit-mix");
            let first = starts(&engine);
            let mut state = seed;
            let mut pick = |below: usize| {
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                (state >> 33) as usize % below
            };
            for _ in 0..40 {
                let actor = ["", "agent:one", "agent:two"][pick(3)];
                let live: Vec<String> = starts(&engine).into_keys().collect();
                match pick(6) {
                    0 | 1 if !live.is_empty() => edit(&mut engine, actor, "item.move", json!({ "ids": [live[pick(live.len())]], "dx": 1_000_000, "dy": 0 })),
                    2 if !live.is_empty() => edit(&mut engine, actor, "item.delete", json!({ "ids": [live[pick(live.len())]] })),
                    3 => drop(engine.undo()),
                    4 => drop(engine.redo()),
                    _ => {
                        let seqs: Vec<u64> = engine.undo.iter().filter_map(|entry| entry.seqs.last().copied()).collect();
                        if !seqs.is_empty() {
                            engine.undo_change(seqs[pick(seqs.len())]).unwrap();
                        }
                    }
                }
            }
            while engine.step_in_order(false).is_some() {}
            assert_eq!(starts(&engine), first, "seed {seed}");
        }
    }
}
