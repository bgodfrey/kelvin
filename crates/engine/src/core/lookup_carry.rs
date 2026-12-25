use crate::pcb::board::indices;
use std::sync::Arc;

use super::pcb_snap::SnapIndex;
use super::{BoardItems, Diff, ItemChange, board_item_map};
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::expr::item::{ItemId, each_footprint_item};
use crate::pcb::item::Drawing;

const KEPT_STEPS: usize = 64;
const KEPT_IDS: usize = 16 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Why {
    Added,
    Removed,
    BoardSettings,
    ProjectSettings,
    UnreadableId,
    TooManyItems,
    Untracked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Touch {
    Modified(Vec<Kiid>),
    Rebuild(Why),
}

pub(super) fn touch_of(diff: &Diff, board: Option<&str>, project: Option<&str>) -> Touch {
    let on_board = |change: &ItemChange| Some(change.document.as_str()) == board;
    let all = || diff.added.iter().chain(&diff.removed).chain(&diff.modified);
    if all().any(|change| change.kind == "settings" && on_board(change)) {
        return Touch::Rebuild(Why::BoardSettings);
    }
    if all().any(|change| change.kind == "settings" && Some(change.document.as_str()) == project) {
        return Touch::Rebuild(Why::ProjectSettings);
    }
    if diff.added.iter().any(on_board) {
        return Touch::Rebuild(Why::Added);
    }
    if diff.removed.iter().any(on_board) {
        return Touch::Rebuild(Why::Removed);
    }
    match diff.modified.iter().filter(|change| on_board(change)).map(|change| Kiid::parse(&change.id)).collect() {
        Some(ids) => Touch::Modified(ids),
        None => Touch::Rebuild(Why::UnreadableId),
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Lineage(Vec<(u64, u64, Arc<Touch>)>);

impl Lineage {
    pub(super) fn note(&mut self, from: u64, to: u64, touch: Touch) {
        let touch = match touch {
            Touch::Modified(ids) if ids.len() > KEPT_IDS => Touch::Rebuild(Why::TooManyItems),
            kept => kept,
        };
        self.0.push((from, to, Arc::new(touch)));
        while self.0.len() > KEPT_STEPS || self.held_ids() > KEPT_IDS {
            self.0.remove(0);
        }
    }

    pub(super) fn held_ids(&self) -> usize {
        self.0.iter().map(|(_, _, touch)| if let Touch::Modified(ids) = &**touch { ids.len() } else { 0 }).sum()
    }

    pub(super) fn since(&self, built_at: u64, revision: u64) -> Touch {
        let (mut at, mut ids) = (revision, Vec::new());
        while at != built_at {
            let Some((from, _, touch)) = self.0.iter().rev().find(|(_, to, _)| *to == at) else { return Touch::Rebuild(Why::Untracked) };
            match &**touch {
                Touch::Modified(modified) => ids.extend_from_slice(modified),
                rebuild => return rebuild.clone(),
            }
            at = *from;
        }
        ids.sort_unstable();
        ids.dedup();
        Touch::Modified(ids)
    }

    pub(super) fn items(&self, previous: Option<(u64, Arc<BoardItems>)>, board: &Board, revision: u64) -> Arc<BoardItems> {
        if let Some((built_at, table)) = previous
            && let Touch::Modified(ids) = self.since(built_at, revision)
            && table.still_holds(board, &ids).is_some()
        {
            #[cfg(any(test, debug_assertions))]
            {
                let fresh = board_item_map(board);
                assert!(table.keys == fresh.keys && table.items == fresh.items && table.shared == fresh.shared, "the carried item table differs from a fresh one after {ids:?}");
            }
            return table;
        }
        Arc::new(board_item_map(board))
    }

    pub(super) fn snap(&self, previous: Option<(u64, Arc<SnapIndex>)>, board: &Board, items: &Arc<BoardItems>, revision: u64) -> Arc<SnapIndex> {
        if let Some((built_at, index)) = previous
            && index.is_over(items)
            && let Touch::Modified(ids) = self.since(built_at, revision)
            && let Some(touched) = items.still_holds(board, &ids)
        {
            let mut index = Arc::unwrap_or_clone(index);
            if index.patch(board, &touched) {
                #[cfg(any(test, debug_assertions))]
                if let Some(difference) = index.difference(&SnapIndex::build(board)) {
                    panic!("the carried snap index differs from a fresh one after {ids:?}: {difference}");
                }
                return Arc::new(index);
            }
        }
        Arc::new(SnapIndex::build(board).over(items))
    }
}

impl BoardItems {
    pub(super) fn still_holds(&self, board: &Board, ids: &[Kiid]) -> Option<Vec<ItemId>> {
        if !self.shared.is_empty() {
            return None;
        }
        let touched: Vec<ItemId> = ids.iter().map(|id| self.get(id).copied()).collect::<Option<_>>()?;
        let holds = |item: ItemId, uuid: Kiid| self.get(&uuid) == Some(&item);
        let cells = |drawings: &[Drawing]| drawings.iter().map(|drawing| if let Drawing::Table(table) = drawing { table.cells.len() } else { 0 }).sum::<usize>();
        let inside: usize = board.footprints.iter().map(|f| 1 + f.fields.len() + f.pads.len() + f.drawings.len() + cells(&f.drawings) + f.zones.len() + f.points.len() + f.groups.len()).sum();
        let outside = board.tracks.len() + board.drawings.len() + cells(&board.drawings) + board.zones.len() + board.groups.len() + board.generators.len() + board.points.len();
        if self.keys.len() != inside + outside {
            return None;
        }
        let listed = indices(&board.tracks)
            .map(ItemId::Track)
            .chain(indices(&board.drawings).map(ItemId::Drawing))
            .chain(indices(&board.zones).map(ItemId::Zone))
            .chain(indices(&board.footprints).map(ItemId::Footprint))
            .chain(indices(&board.groups).map(ItemId::Group))
            .chain(indices(&board.generators).map(ItemId::Generator))
            .chain(indices(&board.points).map(ItemId::Point));
        if !listed.into_iter().all(|item| holds(item, item.uuid(board))) {
            return None;
        }
        let mut footprints: Vec<usize> = touched.iter().filter_map(|&item| if let ItemId::Footprint(f) = item { Some(f as usize) } else { item.parent_footprint() }).collect();
        footprints.sort_unstable();
        footprints.dedup();
        if footprints.last().is_some_and(|&f| f >= board.footprints.len()) {
            return None;
        }
        let mut inner = Vec::new();
        for &f in &footprints {
            each_footprint_item(board, f, &mut |item| inner.push(item));
        }
        if !inner.iter().all(|&item| holds(item, item.uuid(board))) {
            return None;
        }
        let held = self.items.iter().filter(|&&item| {
            let of = if let ItemId::Footprint(f) = item { Some(f as usize) } else { item.parent_footprint() };
            of.is_some_and(|f| footprints.binary_search(&f).is_ok())
        });
        if held.count() != inner.len() {
            return None;
        }
        for &item in &touched {
            let table = match item {
                ItemId::Drawing(k) | ItemId::TableCell { table: k, .. } => k,
                _ => continue,
            };
            if let Some(Drawing::Table(cells)) = board.drawings.get(table as usize)
                && !indices(&cells.cells).map(|cell| ItemId::TableCell { table, cell }).all(|item| holds(item, item.uuid(board)))
            {
                return None;
            }
        }
        Some(touched)
    }
}
