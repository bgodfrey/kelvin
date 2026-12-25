use serde_json::json;

use super::pcb_tests::{board, call};

const SEGMENTS: [&str; 4] = [
    "dddddddd-0000-4000-8000-000000000201",
    "dddddddd-0000-4000-8000-000000000202",
    "dddddddd-0000-4000-8000-000000000203",
    "dddddddd-0000-4000-8000-000000000204",
];

fn segments() -> super::Engine {
    let text: Vec<String> = SEGMENTS
        .iter()
        .enumerate()
        .map(|(at, id)| format!("(segment (start {at} 0) (end {} 0) (width 0.25) (layer \"F.Cu\") (uuid \"{id}\"))", at + 1))
        .collect();
    board("group-members", &text.join("\n"))
}

fn members(engine: &super::Engine) -> Vec<Vec<String>> {
    engine.design().pcb().groups.iter().map(|group| group.members.iter().map(ToString::to_string).collect()).collect()
}

fn group_of(engine: &mut super::Engine, ids: &[&str]) -> String {
    engine.apply_batch(&[call("board_item.group", json!({ "ids": ids }))]).unwrap();
    engine.design().pcb().groups.last().unwrap().uuid.to_string()
}

#[test]
fn add_to_group_puts_the_items_into_the_one_selected_group_and_takes_them_out_of_other_groups() {
    let mut engine = segments();
    let first = group_of(&mut engine, &[SEGMENTS[0], SEGMENTS[1]]);
    let second = group_of(&mut engine, &[SEGMENTS[2], SEGMENTS[3]]);
    engine.apply_batch(&[call("board_item.add_to_group", json!({ "ids": [first, SEGMENTS[2]] }))]).unwrap();
    let all = members(&engine);
    assert_eq!(all[0], [SEGMENTS[0], SEGMENTS[1], SEGMENTS[2]], "the segment joins the first group");
    assert_eq!(all[1], [SEGMENTS[3]], "and leaves the second group");
    engine.undo().unwrap();
    assert_eq!(members(&engine)[1], [SEGMENTS[2], SEGMENTS[3]]);
    let both = engine.apply_batch(&[call("board_item.add_to_group", json!({ "ids": [first, second, SEGMENTS[0]] }))]).unwrap_err().to_string();
    assert!(both.contains("only one group"), "{both}");
    let none = engine.apply_batch(&[call("board_item.add_to_group", json!({ "ids": [SEGMENTS[0], SEGMENTS[1]] }))]).unwrap_err().to_string();
    assert!(none.contains("one group"), "{none}");
}
