// Port of KiCad 10.0.8 pcbnew/tools/pcb_grid_helper.cpp (PCB_GRID_HELPER::queryVisible): the items a snap looks at
// and their view boxes, held in a packed box tree.

use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, Mutex, Weak};

use crate::core::BoardItems;
use crate::font::strings::unescape_string;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::expr::item::ItemId;
use crate::pcb::item::Drawing;
use crate::pcb::layer::Lset;

use super::{Lookup, View};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Key {
    Footprint(u32),
    Pad(u32, u32),
    FpDrawing(u32, u32),
    FpZone(u32, u32),
    FpPoint(u32, u32),
    FpGroup(u32, u32),
    Drawing(u32),
    Track(u32),
    Zone(u32),
    Point(u32),
    Group(u32),
}

impl Key {
    pub(super) fn view(self, board: &Board) -> View<'_> {
        let footprint = |index: u32| &board.footprints[index as usize];
        match self {
            Key::Footprint(f) => View::Footprint(footprint(f)),
            Key::Pad(f, k) => View::Pad(&footprint(f).pads[k as usize]),
            Key::FpDrawing(f, k) => View::Drawing(Some(footprint(f)), &footprint(f).drawings[k as usize]),
            Key::FpZone(f, k) => View::Zone(Some(footprint(f)), &footprint(f).zones[k as usize]),
            Key::FpPoint(f, k) => View::Point(Some(footprint(f)), &footprint(f).points[k as usize]),
            Key::FpGroup(f, k) => View::Group(&footprint(f).groups[k as usize]),
            Key::Drawing(k) => View::Drawing(None, &board.drawings[k as usize]),
            Key::Track(k) => View::Track(&board.tracks[k as usize]),
            Key::Zone(k) => View::Zone(None, &board.zones[k as usize]),
            Key::Point(k) => View::Point(None, &board.points[k as usize]),
            Key::Group(k) => View::Group(&board.groups[k as usize]),
        }
    }
}

fn shown_drawings(drawings: &[Drawing]) -> impl Iterator<Item = u32> {
    drawings.iter().enumerate().filter(|(_, drawing)| !matches!(drawing, Drawing::Text(_))).map(|(k, _)| k as u32)
}

fn footprint_keys(board: &Board, index: usize, list: &mut Vec<Key>) {
    let n = |index: usize| index as u32;
    let (f, footprint) = (n(index), &board.footprints[index]);
    list.push(Key::Footprint(f));
    list.extend((0..footprint.pads.len()).map(|k| Key::Pad(f, n(k))));
    list.extend(shown_drawings(&footprint.drawings).map(|k| Key::FpDrawing(f, k)));
    list.extend((0..footprint.zones.len()).map(|k| Key::FpZone(f, n(k))));
    list.extend((0..footprint.points.len()).map(|k| Key::FpPoint(f, n(k))));
    list.extend((0..footprint.groups.len()).map(|k| Key::FpGroup(f, n(k))));
}

fn names_another_item(text: &str) -> bool {
    let own = unescape_string(text).replace("${REFERENCE}", "").replace("${VALUE}", "");
    own.contains("${") || own.contains("@{")
}

fn drawing_reads_the_board(drawing: &Drawing) -> bool {
    match drawing {
        Drawing::Shape(_) | Drawing::Target(_) | Drawing::ReferenceImage(_) => false,
        Drawing::Text(text) => names_another_item(&text.base.text),
        _ => true,
    }
}

fn box_reads_the_board(view: View) -> bool {
    match view {
        View::Footprint(footprint) => footprint.drawings.iter().any(drawing_reads_the_board) || footprint.fields.iter().any(|field| names_another_item(&field.text.base.text)) || footprint.variants.iter().flat_map(|variant| variant.fields.values()).any(|text| names_another_item(text)),
        View::Drawing(_, drawing) => drawing_reads_the_board(drawing),
        View::Group(_) => true,
        View::Pad(_) | View::Track(_) | View::Zone(..) | View::Point(..) => false,
    }
}

fn view_keys(board: &Board) -> Vec<Key> {
    let n = |index: usize| index as u32;
    let mut list = Vec::new();
    for f in 0..board.footprints.len() {
        footprint_keys(board, f, &mut list);
    }
    list.extend(shown_drawings(&board.drawings).map(Key::Drawing));
    list.extend((0..board.tracks.len()).map(|k| Key::Track(n(k))));
    list.extend((0..board.zones.len()).map(|k| Key::Zone(n(k))));
    list.extend((0..board.points.len()).map(|k| Key::Point(n(k))));
    list.extend((0..board.groups.len()).map(|k| Key::Group(n(k))));
    list
}

pub(in crate::core) struct SnapIndex {
    pub(super) keys: Arc<Vec<Key>>,
    pub(super) by_id: Arc<Vec<u32>>,
    boxed: BoxIndex,
    unboxed: Arc<Vec<usize>>,
    board_boxes: Arc<Vec<u32>>,
    table: Weak<BoardItems>,
    skips: Mutex<Option<(Vec<Kiid>, Arc<HashSet<Kiid>>)>>,
}

impl Clone for SnapIndex {
    fn clone(&self) -> SnapIndex {
        SnapIndex { keys: self.keys.clone(), by_id: self.by_id.clone(), boxed: self.boxed.clone(), unboxed: self.unboxed.clone(), board_boxes: self.board_boxes.clone(), table: self.table.clone(), skips: Mutex::new(None) }
    }
}

const BOX_FANOUT: usize = 16;

#[derive(Clone)]
struct BoxIndex {
    levels: Vec<Vec<[i32; 4]>>,
    ids: Arc<Vec<u32>>,
}

fn union(group: &[[i32; 4]]) -> [i32; 4] {
    group.iter().fold(group[0], |c, b| [c[0].min(b[0]), c[1].min(b[1]), c[2].max(b[2]), c[3].max(b[3])])
}

fn narrow(corners: [i64; 4]) -> [i32; 4] {
    corners.map(|value| value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
}

fn boxes_overlap(a: &[i32; 4], b: &[i32; 4]) -> bool {
    !(a[0] > b[2] || b[0] > a[2] || a[1] > b[3] || b[1] > a[3])
}

impl BoxIndex {
    fn new(mut entries: Vec<([i32; 4], u32)>) -> BoxIndex {
        let leaves = entries.len().div_ceil(BOX_FANOUT);
        let slice = (leaves as f64).sqrt().ceil().max(1.0) as usize * BOX_FANOUT;
        entries.sort_unstable_by_key(|(b, id)| (i64::from(b[0]) + i64::from(b[2]), *id));
        for part in entries.chunks_mut(slice) {
            part.sort_unstable_by_key(|(b, id)| (i64::from(b[1]) + i64::from(b[3]), *id));
        }
        let ids = Arc::new(entries.iter().map(|(_, id)| *id).collect());
        let mut ground: Vec<[i32; 4]> = entries.into_iter().map(|(b, _)| b).collect();
        ground.shrink_to_fit();
        let mut levels = vec![ground];
        while levels.last().is_some_and(|level| level.len() > BOX_FANOUT) {
            let next = levels[levels.len() - 1].chunks(BOX_FANOUT).map(union).collect();
            levels.push(next);
        }
        BoxIndex { levels, ids }
    }

    fn set(&mut self, keys: usize, changes: &[(u32, [i32; 4])]) {
        let mut wanted = vec![u32::MAX; keys];
        for (at, &(key, _)) in changes.iter().enumerate() {
            wanted[key as usize] = at as u32;
        }
        let mut touched = Vec::new();
        for (slot, &key) in self.ids.iter().enumerate() {
            if let Some(&(_, bbox)) = changes.get(wanted[key as usize] as usize) {
                self.levels[0][slot] = bbox;
                touched.push(slot / BOX_FANOUT);
            }
        }
        for level in 1..self.levels.len() {
            touched.dedup();
            let (below, above) = self.levels.split_at_mut(level);
            let below = &below[level - 1];
            for &i in &touched {
                above[0][i] = union(&below[i * BOX_FANOUT..((i + 1) * BOX_FANOUT).min(below.len())]);
            }
            touched.iter_mut().for_each(|i| *i /= BOX_FANOUT);
        }
    }

    fn search(&self, query: &[i32; 4], found: &mut Vec<usize>) {
        if let Some(top) = self.levels.len().checked_sub(1) {
            self.search_in(top, 0..self.levels[top].len(), query, found);
        }
    }

    fn search_in(&self, level: usize, range: std::ops::Range<usize>, query: &[i32; 4], found: &mut Vec<usize>) {
        let boxes = &self.levels[level];
        for i in range {
            if !boxes_overlap(&boxes[i], query) {
                continue;
            }
            if level == 0 {
                found.push(self.ids[i] as usize);
            } else {
                let below = self.levels[level - 1].len();
                self.search_in(level - 1, i * BOX_FANOUT..((i + 1) * BOX_FANOUT).min(below), query, found);
            }
        }
    }
}

impl SnapIndex {
    pub(in crate::core) fn build(board: &Board) -> SnapIndex {
        let mut keys = view_keys(board);
        keys.shrink_to_fit();
        let mut pairs: Vec<(Kiid, u32)> = keys.iter().enumerate().map(|(index, key)| (key.view(board).uuid(), index as u32)).collect();
        pairs.sort_unstable();
        let by_id: Vec<u32> = pairs.into_iter().map(|(_, index)| index).collect();
        let lookup = Lookup { board, keys: &keys, by_id: &by_id };
        let (mut boxed, mut unboxed, mut board_boxes) = (Vec::new(), Vec::new(), Vec::new());
        for (index, key) in keys.iter().enumerate() {
            if box_reads_the_board(key.view(board)) {
                board_boxes.push(index as u32);
            }
            match lookup.view_bbox(key.view(board)) {
                Some(bbox) => {
                    let (lo, hi) = corners(&bbox);
                    boxed.push((narrow([lo[0], lo[1], hi[0], hi[1]]), index as u32));
                }
                None => unboxed.push(index),
            }
        }
        unboxed.shrink_to_fit();
        SnapIndex { keys: Arc::new(keys), by_id: Arc::new(by_id), boxed: BoxIndex::new(boxed), unboxed: Arc::new(unboxed), board_boxes: Arc::new(board_boxes), table: Weak::new(), skips: Mutex::new(None) }
    }

    pub(in crate::core) fn over(mut self, table: &Arc<BoardItems>) -> SnapIndex {
        self.table = Arc::downgrade(table);
        self
    }

    pub(in crate::core) fn is_over(&self, table: &Arc<BoardItems>) -> bool {
        std::ptr::eq(self.table.as_ptr(), Arc::as_ptr(table))
    }

    pub(in crate::core) fn patch(&mut self, board: &Board, touched: &[ItemId]) -> bool {
        let mut affected: BTreeSet<usize> = self.board_boxes.iter().map(|&k| k as usize).collect();
        let at = |id: Kiid, key: Key| {
            let uuid = |i: u32| self.keys[i as usize].view(board).uuid();
            let past = self.by_id.partition_point(|&i| uuid(i) <= id);
            self.by_id[..past].last().map(|&i| i as usize).filter(|&i| self.keys[i] == key)
        };
        let unlisted = |i: usize, key: Key| box_reads_the_board(key.view(board)) && self.board_boxes.binary_search(&(i as u32)).is_err();
        let footprints: BTreeSet<usize> = touched.iter().filter_map(|&item| if let ItemId::Footprint(f) = item { Some(f as usize) } else { item.parent_footprint() }).collect();
        let mut fresh = Vec::new();
        for f in footprints {
            let Some(start) = at(board.footprints[f].uuid, Key::Footprint(f as u32)) else { return false };
            fresh.clear();
            footprint_keys(board, f, &mut fresh);
            let end = start + fresh.len();
            let follows = |key: &Key| matches!(*key, Key::Pad(of, _) | Key::FpDrawing(of, _) | Key::FpZone(of, _) | Key::FpPoint(of, _) | Key::FpGroup(of, _) if of as usize == f);
            if self.keys.get(start..end) != Some(&fresh[..]) || self.keys.get(end).is_some_and(follows) {
                return false;
            }
            if fresh.iter().zip(start..end).any(|(&key, i)| unlisted(i, key)) {
                return false;
            }
            affected.extend(start..end);
        }
        for &item in touched {
            let (id, key) = match item {
                ItemId::Drawing(k) | ItemId::TableCell { table: k, .. } => {
                    let drawing = &board.drawings[k as usize];
                    let held = at(drawing.uuid(), Key::Drawing(k));
                    if held.is_some() == matches!(drawing, Drawing::Text(_)) {
                        return false;
                    }
                    if held.is_none() {
                        continue;
                    }
                    (drawing.uuid(), Key::Drawing(k))
                }
                ItemId::Track(k) => (board.tracks[k as usize].uuid(), Key::Track(k)),
                ItemId::Zone(k) => (board.zones[k as usize].uuid, Key::Zone(k)),
                ItemId::Point(k) => (board.points[k as usize].uuid, Key::Point(k)),
                ItemId::Group(k) => (board.groups[k as usize].uuid, Key::Group(k)),
                _ => continue,
            };
            let Some(i) = at(id, key) else { return false };
            if unlisted(i, key) {
                return false;
            }
            affected.insert(i);
        }
        let lookup = Lookup { board, keys: &self.keys, by_id: &self.by_id };
        let mut changes = Vec::with_capacity(affected.len());
        for i in affected {
            let bbox = lookup.view_bbox(self.keys[i].view(board));
            if bbox.is_some() != self.is_boxed(i) {
                return false;
            }
            if let Some(bbox) = bbox {
                let (lo, hi) = corners(&bbox);
                changes.push((i as u32, narrow([lo[0], lo[1], hi[0], hi[1]])));
            }
        }
        self.boxed.set(self.keys.len(), &changes);
        *self.skips.get_mut().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        true
    }

    #[cfg(any(test, debug_assertions))]
    pub(in crate::core) fn difference(&self, fresh: &SnapIndex) -> Option<String> {
        if self.keys != fresh.keys {
            return Some(format!("{} keys against {}", self.keys.len(), fresh.keys.len()));
        }
        if self.by_id != fresh.by_id || self.unboxed != fresh.unboxed {
            return Some("the uuid order or the items without a box differ".to_string());
        }
        if fresh.board_boxes.iter().any(|k| self.board_boxes.binary_search(k).is_err()) {
            return Some("an item whose box reads the board is not listed".to_string());
        }
        let by_key = |index: &SnapIndex| {
            let mut boxes = vec![None; index.keys.len()];
            for (&key, &bbox) in index.boxed.ids.iter().zip(&index.boxed.levels[0]) {
                boxes[key as usize] = Some(bbox);
            }
            boxes
        };
        let (mine, theirs) = (by_key(self), by_key(fresh));
        if let Some(i) = (0..mine.len()).find(|&i| mine[i] != theirs[i]) {
            return Some(format!("{:?}: box {:?} against {:?}", self.keys[i], mine[i], theirs[i]));
        }
        for level in 1..self.boxed.levels.len() {
            if self.boxed.levels[level - 1].chunks(BOX_FANOUT).map(union).ne(self.boxed.levels[level].iter().copied()) {
                return Some(format!("level {level} of the tree does not cover its children"));
            }
        }
        None
    }

    #[cfg(test)]
    pub(in crate::core) fn held_bytes(&self) -> (usize, usize, usize) {
        let boxes = self.boxed.levels.iter().map(|level| level.capacity() * size_of::<[i32; 4]>()).sum::<usize>();
        let rest = self.keys.capacity() * size_of::<Key>() + self.by_id.capacity() * 4 + self.boxed.ids.capacity() * 4 + self.unboxed.capacity() * 8;
        (boxes, rest, self.board_boxes.len())
    }

    #[cfg(test)]
    pub(in crate::core) fn shares_keys(&self, other: &SnapIndex) -> bool {
        Arc::ptr_eq(&self.keys, &other.keys)
    }

    pub(super) fn is_boxed(&self, index: usize) -> bool {
        self.unboxed.binary_search(&index).is_err()
    }

    pub(super) fn layer_set(&self, board: &Board, index: usize) -> Lset {
        Lookup { board, keys: &self.keys, by_id: &self.by_id }.layer_set(self.keys[index].view(board), 0)
    }

    pub(super) fn skipped(&self, board: &Board, ids: &[Kiid]) -> Arc<HashSet<Kiid>> {
        let mut last = self.skips.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((key, set)) = last.as_ref()
            && key.as_slice() == ids
        {
            return set.clone();
        }
        let lookup = Lookup { board, keys: &self.keys, by_id: &self.by_id };
        let mut skipped: HashSet<Kiid> = HashSet::new();
        let mut pending: Vec<Kiid> = ids.to_vec();
        while let Some(id) = pending.pop() {
            if !skipped.insert(id) {
                continue;
            }
            match lookup.get(&id) {
                Some(View::Footprint(footprint)) => {
                    pending.extend(footprint.pads.iter().map(|pad| pad.uuid));
                    pending.extend(footprint.drawings.iter().map(Drawing::uuid));
                    pending.extend(footprint.zones.iter().map(|zone| zone.uuid));
                    pending.extend(footprint.points.iter().map(|point| point.uuid));
                    pending.extend(footprint.groups.iter().map(|group| group.uuid));
                }
                Some(View::Group(group)) => pending.extend(group.members.iter().copied()),
                _ => {}
            }
        }
        let skipped = Arc::new(skipped);
        *last = Some((ids.to_vec(), skipped.clone()));
        skipped
    }

    pub(super) fn near(&self, horizon: &Box2I) -> Vec<usize> {
        let (lo, hi) = corners(horizon);
        let mut found = self.unboxed.to_vec();
        self.boxed.search(&narrow([lo[0], lo[1], hi[0], hi[1]]), &mut found);
        found.sort_unstable();
        found
    }
}

fn corners(bbox: &Box2I) -> ([i64; 2], [i64; 2]) {
    let mut bbox = *bbox;
    bbox.normalize();
    let (origin, size) = (bbox.origin(), bbox.size());
    let (x, y) = (i64::from(origin.x), i64::from(origin.y));
    ([x, y], [x + size.x, y + size.y])
}
