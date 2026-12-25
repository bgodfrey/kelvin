use std::collections::HashMap;

use super::{BoardItems, board_item_map};
use crate::kiid::Kiid;
use crate::pcb::expr::item::{ItemId, all_items};

fn old_map(board: &crate::pcb::board::Board) -> (HashMap<Kiid, ItemId>, HashMap<Kiid, Vec<ItemId>>) {
    use std::collections::hash_map::Entry;
    let mut first = HashMap::new();
    let mut shared: HashMap<Kiid, Vec<ItemId>> = HashMap::new();
    for item in all_items(board) {
        match first.entry(item.uuid(board)) {
            Entry::Vacant(slot) => {
                slot.insert(item);
            }
            Entry::Occupied(slot) => shared.entry(*slot.key()).or_insert_with(|| vec![*slot.get()]).push(item),
        }
    }
    (first, shared)
}

fn block_at(text: &str, from: usize) -> (usize, usize) {
    let mut depth = 0i32;
    for (at, ch) in text[from..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return (from, from + at + 1);
                }
            }
            _ => {}
        }
    }
    panic!("unbalanced")
}

fn compare(label: &str, board: &crate::pcb::board::Board) -> (usize, usize) {
    let (first, shared) = old_map(board);
    let new: BoardItems = board_item_map(board);
    for (uuid, item) in &first {
        assert_eq!(new.get(uuid), Some(item), "{label}: get");
        assert!(new.contains_key(uuid), "{label}: contains");
        assert_eq!(new.sharing(uuid), shared.get(uuid).map_or(&[][..], Vec::as_slice), "{label}: sharing {uuid}");
    }
    assert_eq!(new.keys.len(), first.len(), "{label}: key count");
    assert_eq!(new.shared.len(), shared.len(), "{label}: shared count");
    for probe in [[0u8; 16], [0xFF; 16], [0x5A; 16]] {
        let id = Kiid(probe);
        assert_eq!(new.get(&id), first.get(&id), "{label}: absent id");
        assert_eq!(new.contains_key(&id), first.contains_key(&id));
        assert_eq!(new.sharing(&id), shared.get(&id).map_or(&[][..], Vec::as_slice));
    }
    (first.len(), shared.len())
}

#[test]
fn duplicate_uuids_in_a_board_file_answer_as_the_hash_maps_answered() {
    let demos = crate::test_ref::reference("kicad/demos");
    let path = demos.join("pic_programmer/pic_programmer.kicad_pcb");
    let text = std::fs::read_to_string(&path).unwrap();
    let plain = crate::pcb::parse_board(&text).unwrap();
    let base = compare("plain", &plain);

    let seg = text.find("(segment").expect("a track");
    let (a, b) = block_at(&text, seg);
    let mut dup_track = text.clone();
    dup_track.insert_str(b, &format!("\n{}", &text[a..b]));
    let board = crate::pcb::parse_board(&dup_track).unwrap();
    let with_track = compare("duplicate track", &board);

    let fp = text.find("(footprint").expect("a footprint");
    let (a, b) = block_at(&text, fp);
    let mut dup_fp = text.clone();
    dup_fp.insert_str(b, &format!("\n{}", &text[a..b]));
    let board = crate::pcb::parse_board(&dup_fp).unwrap();
    let with_fp = compare("duplicate footprint (every child id twice, across two footprints)", &board);

    let mut triple = text.clone();
    triple.insert_str(b, &format!("\n{}\n{}", &text[a..b], &text[a..b]));
    let board = crate::pcb::parse_board(&triple).unwrap();
    let with_three = compare("triplicate footprint", &board);
    assert!(with_track.1 > base.1 && with_fp.1 > with_track.1 && with_three.1 >= with_fp.1);
}
