use crate::pcb::shared::Shared;

use super::super::pcb_commit;
use super::super::pcb_item::BoardItem;
use super::types::{DocId, Held, Item, List, Slot};
use super::Design;

const OWN_KIND: &str = "a board list takes items of its own kind";

fn taken_out<T>(list: &mut Vec<T>, places: &[usize]) -> Vec<T> {
    let mut held: Vec<Option<T>> = std::mem::take(list).into_iter().map(Some).collect();
    let taken = places.iter().map(|&at| held[at].take().expect("an item is taken once")).collect();
    *list = held.into_iter().flatten().collect();
    taken
}

fn put_in<T>(list: &mut Vec<T>, places: &[usize], items: impl Iterator<Item = T>) {
    let mut held: Vec<Option<T>> = Vec::new();
    held.resize_with(list.len() + places.len(), || None);
    for (&at, item) in places.iter().zip(items) {
        held[at] = Some(item);
    }
    let mut rest = std::mem::take(list).into_iter();
    *list = held.into_iter().map(|item| item.or_else(|| rest.next()).expect("each place holds an item")).collect();
}

fn others(len: usize, places: &[usize]) -> Vec<usize> {
    let mut named = vec![false; len];
    for &at in places {
        named[at] = true;
    }
    (0..len).filter(|&at| !named[at]).collect()
}

impl Design {
    pub(in crate::core) fn take_many(&mut self, list: List, places: &[usize]) -> Vec<Held> {
        let len = self.end_slot(DocId::Board, list).index;
        if let Some((data, board)) = self.live() {
            for &index in places {
                pcb_commit::changing(data, board, Slot { list, index });
            }
            let mut moves = vec![None; len];
            for (to, from) in (0u32..).zip(others(len, places)) {
                moves[from] = Some(to);
            }
            pcb_commit::rearranged(data, list, &moves);
        }
        let board = self.pcb_items_mut();
        let taken: Vec<Held> = match list {
            List::Footprints => taken_out(&mut board.footprints, places).into_iter().map(Held::Footprint).collect(),
            List::Drawings => taken_out(&mut board.drawings, places).into_iter().map(|item| Held::Item(Item::Board(BoardItem::Drawing(item)))).collect(),
            List::Tracks => taken_out(&mut board.tracks, places).into_iter().map(|item| Held::Item(Item::Board(BoardItem::Track(item)))).collect(),
            List::Zones => taken_out(&mut board.zones, places).into_iter().map(|item| Held::Item(Item::Board(BoardItem::Zone(item.into_inner())))).collect(),
            _ => unreachable!("only the lists of connected items change in bulk"),
        };
        for item in &taken {
            self.forget_children(item);
        }
        self.uuid_index_mut().board = None;
        taken
    }

    pub(in crate::core) fn insert_many(&mut self, list: List, places: &[usize], items: Vec<Held>) {
        let len = self.end_slot(DocId::Board, list).index + places.len();
        let board = self.pcb_items_mut();
        match list {
            List::Footprints => put_in(&mut board.footprints, places, items.into_iter().map(Held::into_footprint)),
            List::Drawings => put_in(&mut board.drawings, places, items.into_iter().map(|item| if let BoardItem::Drawing(item) = item.into_board() { item } else { unreachable!("{}", OWN_KIND) })),
            List::Tracks => put_in(&mut board.tracks, places, items.into_iter().map(|item| if let BoardItem::Track(item) = item.into_board() { item } else { unreachable!("{}", OWN_KIND) })),
            List::Zones => put_in(&mut board.zones, places, items.into_iter().map(|item| if let BoardItem::Zone(item) = item.into_board() { Shared::from(item) } else { unreachable!("{}", OWN_KIND) })),
            _ => unreachable!("only the lists of connected items change in bulk"),
        }
        self.uuid_index_mut().board = None;
        for &index in places {
            self.count_children(Slot { list, index });
        }
        let moves: Vec<Option<u32>> = others(len, places).into_iter().map(|at| Some(at as u32)).collect();
        if let Some((data, _)) = self.live() {
            pcb_commit::rearranged(data, list, &moves);
        }
        for &index in places {
            let slot = Slot { list, index };
            let built = self.live().and_then(|(data, board)| pcb_commit::changed(data, board, slot));
            self.keep_built_pad_boxes(slot, built);
        }
    }
}
