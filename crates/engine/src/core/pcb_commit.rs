// Port of KiCad 10.0.8 pcbnew/board_commit.cpp: the connectivity part of BOARD_COMMIT::Push, with the connectivity
// calls of BOARD::Add and BOARD::Remove.

use crate::geom::box2::Box2I;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::connectivity::algo::Holders;
use crate::pcb::item::Drawing;
use crate::pcb::track::BoardTrack;

use super::commit::{Latest, Picker};
use super::design::{Design, DocId, Held, Item, List, Slot};
use super::pcb_item::BoardItem;

fn connected(board: &Board, slot: Slot) -> Vec<ItemRef> {
    let index = slot.index as u32;
    match slot.list {
        List::Footprints => (0..board.footprints[slot.index].pads.len() as u32).map(|pad| ItemRef::Pad { footprint: index, pad }).collect(),
        List::Tracks => vec![ItemRef::Track(index)],
        List::Zones => vec![ItemRef::Zone(index)],
        List::Drawings if matches!(board.drawings[slot.index], Drawing::Shape(_)) => vec![ItemRef::Shape(index)],
        _ => Vec::new(),
    }
}

fn holders(list: List) -> Option<Holders> {
    match list {
        List::Footprints => Some(Holders::Footprints),
        List::Tracks => Some(Holders::Tracks),
        List::Zones => Some(Holders::Zones),
        List::Drawings => Some(Holders::Shapes),
        _ => None,
    }
}

fn shift(data: &mut ConnectivityData, list: List, from: usize, delta: i32) {
    let Some(holders) = holders(list) else { return };
    let from = from as u32;
    rename(data, list, |index| if index >= from { index.wrapping_add_signed(delta) } else { index });
    match delta {
        1 => data.algo.item_map.open(holders, from as usize),
        -1 => data.algo.item_map.close(holders, from as usize - 1),
        _ => unreachable!("a list grows or shrinks by one item"),
    }
}

fn rename(data: &mut ConnectivityData, list: List, step: impl Fn(u32) -> u32) {
    let moved = |item: ItemRef| match (list, item) {
        (List::Footprints, ItemRef::Pad { footprint, pad }) => ItemRef::Pad { footprint: step(footprint), pad },
        (List::Tracks, ItemRef::Track(index)) => ItemRef::Track(step(index)),
        (List::Zones, ItemRef::Zone(index)) => ItemRef::Zone(step(index)),
        (List::Drawings, ItemRef::Shape(index)) => ItemRef::Shape(step(index)),
        _ => item,
    };
    for item in &mut data.algo.list.items {
        item.parent = moved(item.parent);
    }
}

pub(super) fn rearranged(data: &mut ConnectivityData, list: List, places: &[Option<u32>]) {
    rename(data, list, |index| places.get(index as usize).copied().flatten().unwrap_or(index));
    if let Some(holders) = holders(list) {
        data.algo.item_map.rearrange(holders, places);
    }
}

pub(super) fn inserted(data: &mut ConnectivityData, board: &Board, slot: Slot, len: usize) -> Option<Vec<Option<Box2I>>> {
    if slot.index + 1 < len {
        shift(data, slot.list, slot.index, 1);
    }
    add_connected(data, board, slot)
}

fn add_connected(data: &mut ConnectivityData, board: &Board, slot: Slot) -> Option<Vec<Option<Box2I>>> {
    let items = connected(board, slot);
    if slot.list == List::Footprints {
        return Some(data.add_footprint_pads(board, &items));
    }
    for item in items {
        data.add(board, item);
    }
    None
}

pub(super) fn removing(data: &mut ConnectivityData, board: &Board, slot: Slot, len: usize) {
    for item in connected(board, slot) {
        data.remove(board, item);
    }
    if slot.index + 1 < len {
        shift(data, slot.list, slot.index + 1, -1);
    }
}

pub(super) fn changing(data: &mut ConnectivityData, board: &Board, slot: Slot) {
    for item in connected(board, slot) {
        data.remove(board, item);
    }
}

pub(super) fn changed(data: &mut ConnectivityData, board: &Board, slot: Slot) -> Option<Vec<Option<Box2I>>> {
    add_connected(data, board, slot)
}

fn holder(item: ItemRef) -> Slot {
    match item {
        ItemRef::Pad { footprint, .. } => Slot { list: List::Footprints, index: footprint as usize },
        ItemRef::Track(index) => Slot { list: List::Tracks, index: index as usize },
        ItemRef::Zone(index) => Slot { list: List::Zones, index: index as usize },
        ItemRef::Shape(index) => Slot { list: List::Drawings, index: index as usize },
    }
}

fn set_net(item: &mut BoardItem, at: ItemRef, net: i32) {
    match (item, at) {
        (BoardItem::Footprint(footprint), ItemRef::Pad { pad, .. }) => footprint.pads[pad as usize].net = net,
        (BoardItem::Track(BoardTrack::Track(track)), _) => track.net = net,
        (BoardItem::Track(BoardTrack::Via(via)), _) => via.net = net,
        (BoardItem::Zone(zone), _) => zone.net = net,
        (BoardItem::Drawing(Drawing::Shape(shape)), _) => shape.net = net,
        (item, at) => panic!("{at:?} names no connected item in {}", item.as_ref().kind()),
    }
}

pub(super) fn recalculate(design: &mut Design, pickers: &mut Vec<Picker>) {
    if !pickers.iter().any(|picker| picker.doc() == Some(DocId::Board)) {
        return;
    }
    let changes = design.recalculate_board();
    capture_nets(design, pickers, changes);
}

pub(super) fn settle_every_net(design: &mut Design) -> Vec<Picker> {
    let mut pickers = Vec::new();
    let changes = design.recalculate_every_net();
    capture_nets(design, &mut pickers, changes);
    pickers
}

fn capture_nets(design: &Design, pickers: &mut Vec<Picker>, changes: Option<Vec<(ItemRef, i32)>>) {
    let Some(changes) = changes.filter(|changes| !changes.is_empty()) else { return };
    let mut latest = Latest::default();
    for (at, net) in changes {
        let slot = holder(at);
        let Item::Board(mut item) = design.get(DocId::Board, slot) else { unreachable!("a board slot holds a board item") };
        let id = item.as_ref().uuid();
        let captured = latest.picker(pickers, DocId::Board, id);
        if matches!(captured, Some(Picker::New { .. } | Picker::Changed { .. })) && design.find(id).len() == 1 {
            continue;
        }
        set_net(&mut item, at, net);
        pickers.push(Picker::Changed { doc: DocId::Board, slot, item: Held::Item(Item::Board(item)) });
    }
}
