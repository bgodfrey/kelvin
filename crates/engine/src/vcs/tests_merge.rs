use std::collections::BTreeSet;

use crate::kiid::Kiid;

use super::tests::{Temp, git_in, repository, write};
use super::*;

fn uuid(number: u32) -> Kiid {
    Kiid::parse(&format!("00000000-0000-4000-8000-{number:012}")).unwrap()
}

fn line(number: u32, end: i32, layer: &str, width: &str) -> String {
    format!(
        "(gr_line (start 0 0) (end {end} 0) (stroke (width {width}) (type default)) (layer \"{layer}\") (uuid \"00000000-0000-4000-8000-{number:012}\"))\n"
    )
}

fn board(items: &str) -> String {
    format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6) (legacy_teardrops no)) \
         (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user \"F.Silkscreen\") (7 \"B.SilkS\" user \"B.Silkscreen\") \
         (25 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0)) {items} (embedded_fonts no))\n"
    )
}

fn set(numbers: &[u32]) -> BTreeSet<Kiid> {
    numbers.iter().map(|number| uuid(*number)).collect()
}

fn parse(text: &str) -> crate::pcb::board::Board {
    crate::pcb::parse_board(text).unwrap()
}

#[test]
fn an_item_differs_by_what_kicad_compares_and_not_by_the_rest() {
    let base = board(&(line(1, 10, "F.SilkS", "0.1") + &line(2, 10, "F.SilkS", "0.1")));
    let changed = |items: String| compare_boards(&parse(&base), &parse(&board(&items))).changed;
    let both = |first: String| first + &line(2, 10, "F.SilkS", "0.1");
    assert!(changed(both(line(1, 10, "F.SilkS", "0.1"))).is_empty());
    assert_eq!(changed(both(line(1, 11, "F.SilkS", "0.1"))), [uuid(1)]);
    assert_eq!(changed(both(line(1, 10, "B.SilkS", "0.1"))), [uuid(1)]);
    assert_eq!(changed(both(line(1, 10, "F.SilkS", "0.2"))), [uuid(1)]);
    let colored = "(gr_line (start 0 0) (end 10 0) (stroke (width 0.1) (type default) (color 255 0 0 1)) (layer \"F.SilkS\") (uuid \"00000000-0000-4000-8000-000000000001\"))\n".to_string();
    assert!(changed(both(colored)).is_empty());
    let text = |content: &str, at: &str| {
        format!("(gr_text \"{content}\" (at {at} 0) (layer \"F.SilkS\") (uuid \"00000000-0000-4000-8000-000000000009\") (effects (font (size 1 1) (thickness 0.15))))\n")
    };
    let with_text = board(&(text("A", "1 1") + &line(2, 10, "F.SilkS", "0.1")));
    let other_text = board(&(text("B", "1 1") + &line(2, 10, "F.SilkS", "0.1")));
    assert_eq!(compare_boards(&parse(&with_text), &parse(&other_text)).changed, [uuid(9)]);
    let moved = board(&(text("A", "2 2") + &line(2, 10, "F.SilkS", "0.1")));
    assert_eq!(compare_boards(&parse(&with_text), &parse(&moved)).changed, [uuid(9)]);
}

fn footprint(at: &str, pad_at: &str) -> String {
    format!(
        "(footprint \"Test:Part\" (layer \"F.Cu\") (uuid \"00000000-0000-4000-8000-000000000050\") (at {at}) \
         (property \"Reference\" \"U1\" (at 0 -3 0) (layer \"F.SilkS\") (uuid \"00000000-0000-4000-8000-000000000051\") (effects (font (size 1 1) (thickness 0.15)))) \
         (property \"Value\" \"V\" (at 0 3 0) (layer \"F.Fab\") (uuid \"00000000-0000-4000-8000-000000000052\") (effects (font (size 1 1) (thickness 0.15)))) \
         (pad \"1\" smd rect (at {pad_at}) (size 1 1) (layers \"F.Cu\") (uuid \"00000000-0000-4000-8000-000000000053\")))\n"
    )
}

#[test]
fn a_footprint_differs_through_its_pads_and_not_through_its_own_position() {
    let base = parse(&board(&footprint("10 10", "0 0")));
    let same_pads = parse(&board(&footprint("10 10", "0 0")));
    assert!(compare_boards(&base, &same_pads).changed.is_empty());
    let moved_pad = parse(&board(&footprint("10 10", "1 0")));
    assert_eq!(compare_boards(&base, &moved_pad).changed, [uuid(50)]);
}

#[test]
fn a_conflicted_board_file_is_merged_from_the_three_stages_of_the_index() {
    let temp = Temp::new();
    let item = |number, end| line(number, end, "F.SilkS", "0.1");
    let repo = repository(temp.path(), &[("b.kicad_pcb", &board(&[item(1, 10), item(2, 10), item(3, 10), item(4, 10)].concat()))]);
    git_in(temp.path(), &["checkout", "-q", "-b", "theirs"]);
    write(temp.path(), "b.kicad_pcb", &board(&[item(1, 12), item(2, 12), item(4, 10)].concat()));
    git_in(temp.path(), &["commit", "-q", "-a", "-m", "theirs"]);
    git_in(temp.path(), &["checkout", "-q", "main"]);
    write(temp.path(), "b.kicad_pcb", &board(&[item(1, 11), item(3, 11), item(4, 10)].concat()));
    git_in(temp.path(), &["commit", "-q", "-a", "-m", "ours"]);
    let merged = std::process::Command::new("git").arg("-C").arg(temp.path()).args(["merge", "theirs"]).output().unwrap();
    assert!(!merged.status.success());
    let merge = repo.pcb_merge("b.kicad_pcb").unwrap();
    assert_eq!((merge.both_modified, merge.they_modified_we_deleted, merge.we_modified_they_deleted), (set(&[1]), set(&[2]), set(&[3])));
    assert!(matches!(repo.pcb_merge("missing.kicad_pcb"), Err(PcbMergeError::NotFound(_))));
}
