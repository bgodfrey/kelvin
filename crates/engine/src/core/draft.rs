use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use crate::design_block::FileOp;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::zone::Zone;
use crate::progress_reporter::ProgressReporter;

use super::commit::Picker;
use super::design::{Design, DocId, Held, Item};
use super::{Applied, Author, BatchError, Call, Checkpoint, CommandError, Diff, Engine, Named, pcb_zone_damage, typed_items};

#[derive(Debug)]
pub struct Draft {
    pickers: Vec<Picker>,
    held_routes: Vec<super::pcb_route_contract::Held>,
    dirty_zones: BTreeSet<Kiid>,
    unfilled_edits: Vec<Range<usize>>,
    modified: BTreeSet<DocId>,
    project_modified: bool,
    drc_rules_modified: bool,
    revision: u64,
    named: Named,
    design_files: BTreeSet<PathBuf>,
    checkpoints: Vec<Arc<DraftCheckpoint>>,
    run: Option<u64>,
    files: Vec<FileOp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftMark {
    position: Position,
    checkpoints: Vec<Arc<DraftCheckpoint>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DraftCheckpoint {
    position: Position,
    name: String,
    checkpoint: Checkpoint,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Position {
    pickers: usize,
    ids: usize,
    renets_connected: bool,
    routes: usize,
    dirty_zones: BTreeSet<Kiid>,
    unfilled_edits: Vec<Range<usize>>,
    files: usize,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Refill {
    pub filled: Vec<(Kiid, String)>,
    pub left_stale: Vec<String>,
}

#[derive(Debug)]
pub struct Parked {
    draft: Draft,
    routes: Option<super::pcb_route_contract::Held>,
    revision: u64,
}

impl Parked {
    pub fn file_writes(&self) -> usize {
        self.draft.files.len()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stale;

impl std::fmt::Display for Stale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the design changed after these changes were prepared; run them again")
    }
}

impl std::error::Error for Stale {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Busy;

impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(BUSY)
    }
}

impl std::error::Error for Busy {}

pub(super) const BUSY: &str = "a plugin run is in progress; wait for it or cancel it";

impl Draft {
    fn position(&self) -> Position {
        Position {
            pickers: self.pickers.len(),
            ids: self.named.ids.len(),
            renets_connected: self.named.renets_connected,
            routes: self.held_routes.len(),
            dirty_zones: self.dirty_zones.clone(),
            unfilled_edits: self.unfilled_edits.clone(),
            files: self.files.len(),
        }
    }

    pub fn mark(&self) -> DraftMark {
        DraftMark { position: self.position(), checkpoints: self.checkpoints.clone() }
    }

    pub fn edited_since(&self, mark: &DraftMark) -> bool {
        self.position() != mark.position
    }

    pub fn has_stale_pour(&self, design: &super::Design) -> bool {
        !self.dirty_zones.is_empty() && self.stale_pours(design).next().is_some()
    }

    pub fn stale_pours<'a>(&'a self, design: &'a super::Design) -> impl Iterator<Item = Kiid> + 'a {
        stale_pours(design, &self.dirty_zones)
    }

    pub fn damages_zones(&self) -> bool {
        !self.unfilled_edits.is_empty()
    }

    pub(super) fn settings_changed(&mut self, damaged: BTreeSet<Kiid>, pickers: Vec<Picker>) {
        self.dirty_zones.extend(damaged);
        self.unfilled_edits.push(self.pickers.len()..self.pickers.len() + pickers.len());
        self.pickers.extend(pickers);
    }

    pub fn has_route_changes(&self) -> bool {
        !self.held_routes.is_empty()
    }

    pub fn has_checkpoints(&self) -> bool {
        !self.checkpoints.is_empty()
    }

    pub fn has_file_writes(&self) -> bool {
        !self.files.is_empty()
    }

    pub fn file_writes(&self) -> Vec<PathBuf> {
        self.files.iter().flat_map(FileOp::targets).cloned().collect()
    }

    pub(super) fn checkpoint(&self, name: &str) -> Option<&Checkpoint> {
        self.checkpoints.iter().find(|held| held.name == name).map(|held| &held.checkpoint)
    }
}

impl Engine {
    pub fn drafting(&self) -> bool {
        self.drafting.is_some()
    }

    pub fn is_current(&self, parked: &Parked) -> bool {
        parked.revision == self.revision
    }

    pub fn begin_draft(&mut self) -> Result<Draft, Busy> {
        if self.drafting.is_some() {
            return Err(Busy);
        }
        self.end_route();
        self.design.library_manager.refresh_tables();
        self.drafting = Some(BTreeSet::new());
        Ok(Draft {
            pickers: Vec::new(),
            held_routes: Vec::new(),
            dirty_zones: self.dirty_zones.clone(),
            unfilled_edits: Vec::new(),
            modified: self.modified.clone(),
            project_modified: self.project_modified,
            drc_rules_modified: self.drc_rules_modified,
            revision: self.revision,
            named: Named::default(),
            design_files: self.design_files(),
            checkpoints: Vec::new(),
            run: self.agent_run,
            files: Vec::new(),
        })
    }

    pub fn checkpoint_draft(&self, draft: &mut Draft, name: &str) {
        draft.checkpoints.retain(|held| held.name != name);
        let mark = DraftCheckpoint { position: draft.position(), name: name.to_owned(), checkpoint: self.checkpoint_now() };
        draft.checkpoints.push(Arc::new(mark));
    }

    pub fn draft_targets(&self, draft: &Draft) -> Vec<PathBuf> {
        let mut targets = self.write_targets(&draft.pickers, &draft.design_files);
        targets.extend(draft.file_writes());
        targets
    }

    pub fn write_draft_files(&mut self, draft: &mut Draft) -> Result<(), String> {
        let files = std::mem::take(&mut draft.files);
        self.write_files(&files)
    }

    pub fn extend_draft(&mut self, draft: &mut Draft, calls: &[Call]) -> Result<Applied, BatchError> {
        self.extend_draft_until(draft, calls, &|| false)
    }

    pub fn extend_draft_until(&mut self, draft: &mut Draft, calls: &[Call], stop: &dyn Fn() -> bool) -> Result<Applied, BatchError> {
        self.refuse_edit(calls)?;
        let mut calls = calls.to_vec();
        let fills_dirty = calls.iter().any(|call| call.command == "zone.fill_dirty");
        if fills_dirty && !draft.dirty_zones.is_empty() {
            for call in calls.iter_mut().filter(|call| call.command == "zone.fill_dirty") {
                if call.args.get("zones").is_none() {
                    call.args = serde_json::json!({ "zones": draft.dirty_zones });
                }
            }
        }
        let route = calls.last().map(|call| call.command.as_str());
        let remember = matches!(route, Some("board.autoroute" | "board.merge_autorouted"));
        let previous = (remember || route == Some("board.autoroute_accept")).then(|| self.held_routes());
        let (pickers, output, files) = self.run_stopping(&calls, typed_items::Typed::default(), stop)?;
        draft.files.extend(files);
        if let Some(previous) = previous {
            draft.held_routes.push(previous);
        }
        let description = super::describe(&calls);
        draft.named.join(Named::of(&calls));
        super::engine_apply::settle_filled(&calls, &output, &mut draft.dirty_zones);
        let mut unsettled = BTreeSet::from([Kiid::default()]);
        super::engine_apply::settle_filled(&calls, &output, &mut unsettled);
        if unsettled.is_empty() {
            draft.unfilled_edits.clear();
        }
        if pickers.is_empty() {
            if remember && let Some(report) = output.last() {
                self.remember_route(report);
            }
            return Ok(Applied { revision: self.revision, description, diff: Diff::default(), output });
        }
        let diff = self.diff(&pickers);
        self.record(&pickers, &diff);
        if remember && let Some(report) = output.last() {
            self.remember_route(report);
        }
        if !calls.iter().all(|call| pcb_zone_damage::FILL_COMMANDS.contains(&call.command.as_str())) {
            let mut damaged = BTreeSet::new();
            pcb_zone_damage::mark_drafted(&self.design, &pickers, &mut damaged);
            damaged.extend(pcb_zone_damage::settings_damage(&self.design, self.project.as_ref().map(|project| &project.file), pickers.iter()));
            super::engine_apply::settle_filled(&calls, &output, &mut damaged);
            draft.dirty_zones.extend(damaged);
            if !unsettled.is_empty() {
                draft.unfilled_edits.push(draft.pickers.len()..draft.pickers.len() + pickers.len());
            }
        }
        draft.pickers.extend(pickers);
        Ok(Applied { revision: self.revision, description, diff, output })
    }

    pub fn refill_damaged(&mut self, draft: &mut Draft, progress: &ProgressReporter) -> Result<Refill, BatchError> {
        let refused = |error| BatchError { index: 0, command: "zone.fill_selected".to_string(), error };
        let Some((path, board)) = &self.design.board else { return Ok(Refill::default()) };
        let edits = draft.unfilled_edits.iter().flat_map(|range| &draft.pickers[range.clone()]);
        let project = self.project.as_ref().map(|project| &project.file);
        let mut damaged = pcb_zone_damage::damaged_within_reach(&self.design, project, edits.clone());
        damaged.extend(pcb_zone_damage::settings_damage(&self.design, project, edits));
        let damaging = board.zones.iter().any(|zone| holds_pour(zone) && damaged.contains(&zone.uuid));
        let targets: Vec<u32> = (0u32..)
            .zip(board.zones.iter())
            .filter(|(_, zone)| holds_pour(zone) && (damaged.contains(&zone.uuid) || damaging && self.dirty_zones.contains(&zone.uuid)))
            .map(|(at, _)| at)
            .collect();
        if targets.is_empty() {
            return Ok(Refill::default());
        }
        draft.dirty_zones.extend(targets.iter().map(|&at| board.zone(at).uuid));
        let rules = self.design.rules_source();
        let mut filled = Board::clone(board);
        crate::pcb::zone_fill::set_fill_memo_enabled(true);
        let report = crate::pcb::zone_fill::fill_board_zones_subset_with_progress(&mut filled, path, project, &targets, progress, rules.text, &rules.name);
        board.zone_triangulations.set_fill_memo(filled.zone_triangulations.fill_memo());
        if progress.is_cancelled() {
            return Err(refused(CommandError::Interrupted));
        }
        if let Some(message) = report.rules_refusal("the zones were not refilled") {
            return Err(refused(CommandError::Refused(message)));
        }
        let name = |zone: &Zone| {
            let label = if zone.name.is_empty() { zone.uuid.to_string() } else { zone.name.clone() };
            format!("{label} ({})", board.net_name(zone.net.max(0)))
        };
        if !report.refill_converged || !report.refused.is_empty() {
            let left_stale = targets.iter().map(|&at| name(board.zone(at))).collect();
            return Ok(Refill { filled: Vec::new(), left_stale });
        }
        let changed = targets.iter().map(|&at| at as usize).filter(|&at| board.zones[at] != filled.zones[at]).map(|at| {
            let zone = &board.zones[at];
            let label = if zone.name.is_empty() { board.net_name(zone.net.max(0)).to_string() } else { name(zone) };
            (zone.uuid, label)
        }).collect();
        let targets: Vec<Kiid> = targets.iter().map(|&at| board.zone(at).uuid).collect();
        let mut dirty = draft.dirty_zones.clone();
        dirty.retain(|zone| !targets.contains(zone));
        self.pending_fill = Some(Box::new(filled));
        self.extend_draft(draft, &[Call { command: "zone.merge_filled".to_string(), args: serde_json::json!({}) }])?;
        draft.dirty_zones = dirty;
        Ok(Refill { filled: changed, left_stale: Vec::new() })
    }

    pub fn draft_diff(&self, draft: &Draft) -> Diff {
        let mut diff = self.diff(&draft.pickers);
        let mut first: HashMap<String, Vec<(DocId, &Held)>> = HashMap::new();
        for picker in &draft.pickers {
            if let Picker::Changed { doc, item, .. } = picker {
                let held = first.entry(item.uuid().to_string()).or_default();
                if !held.iter().any(|(seen, _)| seen == doc) {
                    held.push((*doc, item));
                }
            }
        }
        let unchanged = |change: &super::ItemChange| {
            first.get(&change.id).into_iter().flatten().any(|(doc, held)| {
                self.design.name(*doc) == change.document
                    && self.design.locate(*doc, held.uuid()).is_some_and(|slot| same(held, &self.design.get(*doc, slot)))
            })
        };
        diff.modified.retain(|change| !unchanged(change));
        diff
    }

    pub fn rewind_draft(&mut self, draft: &mut Draft, mark: DraftMark) {
        draft.checkpoints = mark.checkpoints;
        let mark = mark.position;
        if mark.routes < draft.held_routes.len() {
            let previous = draft.held_routes[mark.routes].clone();
            self.run_job.rewind_route_limit(previous.limit);
            self.restore_routes(previous);
            draft.held_routes.truncate(mark.routes);
        }
        draft.files.truncate(mark.files);
        draft.dirty_zones = mark.dirty_zones;
        draft.unfilled_edits = mark.unfilled_edits;
        draft.named.ids.truncate(mark.ids);
        draft.named.renets_connected = mark.renets_connected;
        if mark.pickers >= draft.pickers.len() {
            return;
        }
        let tail = draft.pickers.split_off(mark.pickers);
        self.put_back(tail);
        self.modified = draft.modified.iter().chain(self.drafting.iter().flatten()).copied().collect();
        self.project_modified = draft.project_modified || self.project_marked_in_draft;
        self.drc_rules_modified = draft.drc_rules_modified;
        self.mark_changed(&draft.pickers);
        self.next_revision();
    }

    pub fn commit_draft(&mut self, draft: Draft, label: &str, author: Author) -> Applied {
        debug_assert!(draft.files.is_empty(), "write_draft_files runs before a commit");
        if draft.pickers.is_empty() {
            let checkpoints = draft.checkpoints.clone();
            self.take_back(draft);
            for held in checkpoints {
                let DraftCheckpoint { name, checkpoint, .. } = Arc::unwrap_or_clone(held);
                self.keep_checkpoint(name, checkpoint);
            }
            return Applied { revision: self.revision, description: label.to_string(), diff: Diff::default(), output: Vec::new() };
        }
        let Draft { pickers, dirty_zones, mut named, checkpoints, run, mut modified, .. } = draft;
        modified.extend(self.drafting.take().into_iter().flatten());
        self.project_marked_in_draft = false;
        let current = std::mem::replace(&mut self.agent_run, run);
        let diff = self.diff(&pickers);
        let mut after = dirty_zones.clone();
        let before = std::mem::replace(&mut self.dirty_zones, dirty_zones);
        let mut head = pickers;
        let mut segments = Vec::new();
        for held in checkpoints.into_iter().rev() {
            let DraftCheckpoint { position: mark, name, checkpoint } = Arc::unwrap_or_clone(held);
            let tail = head.split_off(mark.pickers.min(head.len()));
            let tail_named = Named { ids: named.ids.split_off(mark.ids.min(named.ids.len())), renets_connected: named.renets_connected };
            let dirty = super::runs::Dirty::between(mark.dirty_zones, after.clone());
            if !tail.is_empty() {
                after = dirty.restore.clone();
            }
            segments.push((Some((name, checkpoint)), tail, tail_named, dirty));
        }
        segments.push((None, head, named, super::runs::Dirty::between(before, after)));
        for (mark, pickers, named, dirty) in segments.into_iter().rev() {
            if let Some((name, checkpoint)) = mark {
                self.keep_checkpoint(name, checkpoint);
            }
            if !pickers.is_empty() {
                let clean = super::runs::Clean::mark(self.revision, &mut modified, &pickers);
                self.push_entry(label.to_string(), author.clone(), pickers, named, dirty, clean);
            }
        }
        self.agent_run = current;
        self.edits.note(self.revision, Some(author), label, &diff);
        Applied { revision: self.revision, description: label.to_string(), diff, output: Vec::new() }
    }

    pub fn abort_draft(&mut self, draft: Draft) {
        if let Some(previous) = draft.held_routes.first() {
            self.restore_routes(previous.clone());
        }
        self.take_back(draft);
    }

    pub fn park_draft(&mut self, draft: Draft) -> Parked {
        let routes = (!draft.held_routes.is_empty()).then(|| self.held_routes());
        if let Some(previous) = draft.held_routes.first() {
            self.restore_routes(previous.clone());
        }
        let draft = self.take_back(draft);
        Parked {
            draft,
            routes,
            revision: self.revision,
        }
    }

    fn take_back(&mut self, mut draft: Draft) -> Draft {
        let marked = self.drafting.take().unwrap_or_default();
        let marked_project = std::mem::take(&mut self.project_marked_in_draft);
        if !draft.pickers.is_empty() {
            draft.pickers = self.put_back(std::mem::take(&mut draft.pickers));
        }
        if self.revision == draft.revision {
            return draft;
        }
        self.modified = draft.modified.iter().chain(&marked).copied().collect();
        self.project_modified = draft.project_modified || marked_project;
        self.drc_rules_modified = draft.drc_rules_modified;
        self.pending_fill = None;
        self.revision = draft.revision;
        self.board_items.forget_after(self.revision);
        self.snap_index.forget_after(self.revision);
        self.board_children.forget_after(self.revision);
        draft
    }

    pub fn untouched_since(&self, parked: &Parked) -> bool {
        let after = self.edits_after(parked.revision);
        let mine: Option<BTreeSet<Kiid>> = parked.draft.pickers.iter().filter(|picker| !matches!(picker, Picker::Nets { .. })).filter(|picker| picker.kind() != Some("zone")).map(|picker| picker.target().map(|(_, id)| id)).collect();
        let Some(mine) = mine.filter(|_| after.complete) else { return false };
        after.notes.iter().all(|note| note.changed == note.items.len() && note.items.iter().all(|change| Kiid::parse(&change.id).is_some_and(|id| !mine.contains(&id))))
    }

    pub fn inspect_parked<R>(&mut self, parked: &mut Parked, look: impl FnOnce(&Design, &Diff) -> R) -> Result<R, Stale> {
        if parked.revision != self.revision {
            return Err(Stale);
        }
        if parked.draft.pickers.is_empty() {
            return Ok(look(&self.design, &Diff::default()));
        }
        let pickers = self.put_back(std::mem::take(&mut parked.draft.pickers));
        let diff = self.diff(&pickers);
        let seen = look(&self.design, &diff);
        parked.draft.pickers = self.put_back(pickers);
        Ok(seen)
    }

    pub fn commit_parked(&mut self, parked: Parked, label: &str, author: Author) -> Result<Applied, String> {
        if parked.revision != self.revision {
            return Err(Stale.to_string());
        }
        if self.view_only {
            return Err(super::VIEW_ONLY.to_string());
        }
        let mut draft = parked.draft;
        self.write_draft_files(&mut draft)?;
        draft.run = self.agent_run;
        if !draft.pickers.is_empty() {
            draft.pickers = self.put_back(std::mem::take(&mut draft.pickers));
            let diff = self.diff(&draft.pickers);
            self.record(&draft.pickers, &diff);
        }
        if let Some(routes) = parked.routes {
            self.restore_routes(routes);
        }
        Ok(self.commit_draft(draft, label, author))
    }
}

pub(super) fn stale_pours<'a>(design: &'a super::Design, dirty: &'a BTreeSet<Kiid>) -> impl Iterator<Item = Kiid> + 'a {
    design.board.iter()
        .flat_map(|(_, board)| board.zones.iter())
        .filter(|zone| holds_pour(zone) && dirty.contains(&zone.uuid))
        .map(|zone| zone.uuid)
}

pub(crate) fn holds_pour(zone: &Zone) -> bool {
    zone.is_filled && !zone.is_rule_area && !zone.is_teardrop_area()
}

fn same(held: &Held, now: &Item) -> bool {
    match (held, now) {
        (Held::Item(before), now) => before == now,
        (Held::Footprint(before), Item::Board(crate::core::pcb_item::BoardItem::Footprint(now))) => **before == *now,
        (Held::Footprint(_), _) => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::super::{Author, Call, CommandError, Engine, TextKind, board_item_map, pcb_snap};
    use crate::kiid::Kiid;
    use crate::pcb::expr::item::ItemId;

    const TRACKS: [&str; 3] = ["cccccccc-0000-4000-8000-000000000001", "cccccccc-0000-4000-8000-000000000002", "cccccccc-0000-4000-8000-000000000003"];

    fn engine(name: &str) -> Engine {
        let dir = crate::test_ref::scratch(&format!("draft-{name}"));
        let file = dir.join("t.kicad_pcb");
        let tracks: String = TRACKS.iter().zip([10, 20, 30]).map(|(id, y)| format!("(segment (start 10 {y}) (end 20 {y}) (width 0.25) (layer \"F.Cu\") (uuid \"{id}\")) ")).collect();
        let board = format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) {tracks})");
        std::fs::write(&file, board).unwrap();
        Engine::open(&file).unwrap()
    }

    fn call(command: &str, args: Value) -> Call {
        Call { command: command.to_string(), args }
    }

    fn edit() -> [Call; 2] {
        [call("item.delete", json!({ "ids": [TRACKS[0]] })), call("item.move", json!({ "ids": [TRACKS[2]], "dx": 5_000_000 }))]
    }

    fn probe() -> Value {
        json!({ "point": [20_000_000, 30_000_000], "layers": ["F.Cu"], "pixel": 10_000.0, "grid": [7_000_000, 7_000_000], "magnetic_tracks": true })
    }

    type Lookups = (Vec<Option<ItemId>>, Value);

    fn cached(engine: &Engine) -> Lookups {
        let items = engine.board_items();
        (TRACKS.iter().map(|id| items.get(&Kiid::parse(id).unwrap()).copied()).collect(), engine.query("board.snap", &probe()).unwrap())
    }

    fn fresh(engine: &Engine) -> Lookups {
        let items = board_item_map(engine.design().pcb());
        (TRACKS.iter().map(|id| items.get(&Kiid::parse(id).unwrap()).copied()).collect(), pcb_snap::snap_board(engine.design().pcb(), &probe()).unwrap())
    }

    #[test]
    fn revision_cache_is_not_stale_after_draft_abort_or_park() {
        for (park, read_before_next_edit) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut engine = engine(&format!("abort-{park}-{read_before_next_edit}"));
            let original = cached(&engine);
            let before = engine.revision();

            let mut draft = engine.begin_draft().unwrap();
            engine.extend_draft(&mut draft, &edit()).unwrap();
            let drafted_revision = engine.revision();
            let drafted = cached(&engine);
            assert!(drafted_revision > before);
            assert_eq!(drafted, fresh(&engine));
            assert_ne!(drafted.0, original.0);
            assert_ne!(drafted.1, original.1);

            match park {
                true => drop(engine.park_draft(draft)),
                false => engine.abort_draft(draft),
            }
            assert_eq!(engine.revision(), before);
            if read_before_next_edit {
                assert_eq!(cached(&engine), original);
                assert_eq!(fresh(&engine), original);
            }

            engine.apply_batch(&[call("item.move", json!({ "ids": [TRACKS[1]], "dy": 1_000_000 }))]).unwrap();
            assert_eq!(cached(&engine), fresh(&engine));
            assert!(engine.revision() > drafted_revision);
        }
    }

    #[test]
    fn revision_caches_hold_around_inspect_parked() {
        let mut engine = engine("inspect");
        let original = cached(&engine);
        let mut draft = engine.begin_draft().unwrap();
        engine.extend_draft(&mut draft, &edit()).unwrap();
        cached(&engine);
        let mut parked = engine.park_draft(draft);
        assert_eq!(cached(&engine), original);

        assert_eq!(engine.inspect_parked(&mut parked, |design, _| design.pcb().tracks.len()), Ok(2));
        assert_eq!(cached(&engine), original);
        assert_eq!(fresh(&engine), original);

        engine.commit_parked(parked, "Edit", Author::Human).unwrap();
        assert_eq!(cached(&engine), fresh(&engine));
        assert_ne!(cached(&engine), original);

        engine.undo().unwrap();
        assert_eq!(cached(&engine), fresh(&engine));
        assert_eq!(cached(&engine).0, original.0);
    }

    #[test]
    fn a_draft_rewound_to_nothing_leaves_the_design_unmodified() {
        for commit in [false, true] {
            let mut engine = engine(&format!("rewound-{commit}"));
            let before = engine.revision();
            let mut draft = engine.begin_draft().unwrap();
            let zone = Kiid::parse("ab112233-1234-4321-8111-111111111111").unwrap();
            draft.dirty_zones.insert(zone);
            let mark = draft.mark();
            engine.extend_draft(&mut draft, &edit()).unwrap();
            draft.dirty_zones.clear();
            engine.rewind_draft(&mut draft, mark);
            assert_eq!(draft.dirty_zones.iter().copied().collect::<Vec<_>>(), [zone]);
            match commit {
                true => drop(engine.commit_draft(draft, "Edit", Author::Human)),
                false => engine.abort_draft(draft),
            }
            assert!(engine.modified().is_empty(), "commit {commit}: {:?}", engine.modified());
            assert_eq!(engine.revision(), before, "commit {commit}");
            assert!(engine.undo().is_none());
        }
    }

    #[test]
    fn a_check_says_a_pour_may_be_stale_until_it_is_filled_again() {
        let file = crate::test_ref::scratch("draft-stale-pour").join("t.kicad_pcb");
        let square = "(pts (xy 100 100) (xy 120 100) (xy 120 120) (xy 100 120))";
        let zone = format!("(zone (net \"\") (layer \"F.Cu\") (uuid \"eeeeeeee-0000-4000-8000-0000000000a1\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon {square}) (filled_polygon (layer \"F.Cu\") {square}))");
        let track = format!("(segment (start 130 110) (end 135 110) (width 0.25) (layer \"F.Cu\") (uuid \"{}\"))", TRACKS[0]);
        std::fs::write(&file, format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) {track} {zone})")).unwrap();
        let mut engine = Engine::open(&file).unwrap();
        let said = |engine: &Engine| {
            let coverage = engine.ax().check(&crate::ax::CheckArgs::default()).unwrap().run().coverage.unwrap();
            (coverage.zones, coverage.refill)
        };
        assert_eq!(said(&engine), (Some("as_filled"), None));
        engine.apply_batch(&[call("item.move", json!({ "ids": [TRACKS[0]], "dx": -20_000_000 }))]).unwrap();
        assert_eq!(said(&engine), (Some("may_be_stale"), Some("zone.fill_dirty")));
        engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
        assert_eq!(said(&engine), (Some("as_filled"), None));
    }

    #[test]
    fn a_batch_stops_between_commands() {
        let mut engine = engine("batch-stop");
        let before = engine.revision();
        let mut draft = engine.begin_draft().unwrap();
        let calls: Vec<Call> = (0..1_000).map(|_| call("item.move", json!({ "ids": [TRACKS[0]], "dx": 1 }))).collect();
        let seen = std::sync::atomic::AtomicUsize::new(0);
        let error = engine.extend_draft_until(&mut draft, &calls, &|| seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= 10).unwrap_err();
        assert_eq!(error.index, 10, "{error}");
        assert_eq!(error.error, CommandError::Interrupted, "{error}");
        assert!(engine.draft_diff(&draft).is_empty(), "the stopped batch left changes in the draft");
        engine.abort_draft(draft);
        assert_eq!(engine.revision(), before);
        assert!(engine.undo().is_none());
        assert_eq!(cached(&engine), fresh(&engine));
    }

    #[test]
    fn a_draft_that_only_sets_variants_is_listed_parked_and_applied() {
        let mut engine = engine("variants");
        let mut draft = engine.begin_draft().unwrap();
        engine.extend_draft(&mut draft, &[call("board.set_variants", json!({ "variants": [{ "name": "Lite", "description": "" }], "current": "Lite" }))]).unwrap();
        let listed = engine.draft_diff(&draft);
        assert_eq!(listed.modified.iter().map(|change| (change.id.as_str(), change.kind)).collect::<Vec<_>>(), [("variants", "settings")]);
        let parked = engine.park_draft(draft);
        assert_eq!(engine.design().pcb().current_variant, "");
        engine.commit_parked(parked, "variants", Author::Human).unwrap();
        assert_eq!(engine.design().pcb().current_variant, "Lite");
    }

    #[test]
    fn a_project_mark_made_while_a_draft_is_open_survives_abort_and_park() {
        for park in [false, true] {
            let mut engine = engine(&format!("mark-{park}"));
            assert!(!engine.project_modified());
            let mut draft = engine.begin_draft().unwrap();
            engine.extend_draft(&mut draft, &edit()).unwrap();
            engine.mark_text_unsaved(TextKind::Project);
            match park {
                true => drop(engine.park_draft(draft)),
                false => engine.abort_draft(draft),
            }
            assert!(engine.project_modified(), "park {park}");
        }
    }
}
