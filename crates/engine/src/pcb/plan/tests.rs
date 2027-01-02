use serde_json::{Value, json};

use super::{Audit, BoardPlan, Ids, PERSON, Progress, Status, TrackSpace, describe_layer, layer_chip};
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::layer::{B_CU, F_CU};

const SPACE: TrackSpace = TrackSpace { track: 150_000, clearance: 150_000 };

fn sample() -> Value {
    json!({
        "groups": [{ "id": "g-1", "nets": ["A", "B", "C", "D"], "diff_pairs": [["A", "B"]] }],
        "corridors": [
            { "id": "c-1", "group": "g-1", "layer": "F.Cu", "path": [[0, 0], [10, 10]] },
            { "id": "c-2", "layer": "F.Cu", "path": [[0, 10], [10, 0]], "status": "approved", "author": "person", "vias": [[1.5, 2]] },
            { "id": "c-3", "layer": "B.Cu", "path": [[0, 10], [10, 0]], "progress": { "routed": 1, "total": 2, "failed": 1 } }
        ],
        "planes": [{ "id": "p-1", "net": "A", "layer": "B.Cu", "outline": [[[0, 0], [5, 0], [5, 5]]] }],
        "splits": [{ "id": "s-1", "layer": "B.Cu", "path": [[5, 0], [5, 20]] }]
    })
}

fn plan() -> BoardPlan {
    BoardPlan::from_json(&sample()).expect("the plan reads")
}

#[test]
fn a_plan_reads_back_as_it_was_written() {
    let plan = plan();
    assert_eq!(BoardPlan::from_json(&plan.to_json()).unwrap(), plan);
    assert_eq!((plan.corridors[0].width, plan.splits[0].gap, plan.groups[0].name.as_str()), (1_000_000, 300_000, "g-1"));
    assert_eq!(plan.new_id("c"), "c-4");
    assert_eq!(plan.new_id_beside("c", &["c-4".to_owned()].into()), "c-5", "an id that the board still has is not given again");
}

#[test]
fn a_plan_that_makes_no_sense_is_refused_with_the_reason() {
    for (given, why) in [
        (json!([]), "a plan is a JSON object"),
        (json!({ "format": 2 }), "plan format 2 is newer than this KiCad (1)"),
        (json!({ "groups": [{ "id": "g", "status": "done" }] }), "unknown status 'done'"),
        (json!({ "corridors": [{ "id": "c", "layer": "F.Cu", "path": [[0, 0]] }] }), "corridor c needs at least two points"),
        (json!({ "planes": [{ "id": "p", "layer": "F.Cu", "outline": [[[0, 0], [1, 1]]] }] }), "plane p needs an outline of 3+ points"),
        (json!({ "notes": [{ "id": "n", "at": [1] }] }), "a point is [x, y] in millimetres"),
    ] {
        assert_eq!(BoardPlan::from_json(&given).unwrap_err(), why);
    }
}

#[test]
fn the_history_keeps_the_newest_500_changes() {
    let mut plan = plan();
    for _ in 0..501 {
        plan.note("", "update", vec!["c-1".to_string()]);
    }
    assert_eq!((plan.history.len(), plan.revision, plan.history[0].revision), (500, 501, 2));
    assert_eq!(plan.history[0].actor, PERSON);
    assert!(plan.person_changed_since("c-1", 500) && !plan.person_changed_since("c-1", 501) && !plan.person_changed_since("c-2", 0));
}

#[test]
fn a_layer_takes_its_judgeable_items_with_it() {
    let mut plan = plan();
    plan.set_item_status("c-1", Status::Routed);
    plan.set_layer_status("F.Cu", Status::Rejected);
    assert_eq!((plan.corridors[0].status, plan.corridors[1].status, plan.corridors[2].status), (Status::Routed, Status::Rejected, Status::Proposed));
    plan.set_item_status("c-2", Status::Approved);
    assert!(!plan.corridor_approved(&plan.corridors[1]));
}

#[test]
fn the_audit_finds_crossings_splits_congestion_and_missing_nets() {
    let audit = Audit::run(&plan(), &Board::default(), SPACE);
    let kinds: Vec<&str> = audit.warnings.iter().map(|warning| warning.kind).collect();
    assert_eq!(kinds, ["crossing", "congestion", "split", "split", "split", "missing_net"]);
    assert_eq!(audit.warnings[0].text, "c-1 crosses c-2 on F.Cu");
    assert_eq!(audit.warnings[1].text, "c-1: 4 nets need about 1.2 mm, the corridor is 1.0 mm");
    assert_eq!(audit.warnings[5].text, "g-1: 4 net(s) not on the board (A, ...)");
    let progress = Progress::run(&plan(), &Board::default(), None, &audit).to_json();
    assert_eq!(progress["items"]["c-1"]["problems"], json!([0, 1, 2, 5]));
    assert_eq!(progress["layers"]["F.Cu"], json!({ "groups": 2, "done": 0 }));
}

#[test]
fn a_layer_is_named_by_its_place_and_its_neighbour() {
    let mut board = Board::default();
    assert_eq!(layer_chip(&board, B_CU), "L2 · B.Cu");
    assert_eq!(describe_layer(&board, F_CU, None), "Microstrip next to B.Cu across 1510 µm");
    board.layers[B_CU.0 as usize].user_name = "GND".to_string();
    assert_eq!(describe_layer(&board, F_CU, None), "Microstrip over GND across 1510 µm");
}

#[test]
fn a_file_is_written_for_a_plan_and_an_unreadable_one_stays() {
    let dir = crate::test_ref::scratch("board-plan");
    let board = dir.join("a.kicad_pcb");
    assert_eq!(BoardPlan::default().save_for(&board).unwrap(), None);
    let file = plan().save_for(&board).unwrap().expect("a plan is written");
    assert_eq!(BoardPlan::load_for(&board), BoardPlan { board: "a.kicad_pcb".to_string(), ..plan() });
    std::fs::write(&file, "{\"format\": 7}").unwrap();
    let unread = BoardPlan::load_for(&board);
    assert_eq!(unread.load_error, "plan format 7 is newer than this KiCad (1)");
    assert_eq!(unread.save_for(&board).unwrap(), None);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"format\": 7}");
}

fn ids(of: &[&str]) -> Ids {
    of.iter().map(|id| (*id).to_owned()).collect()
}

fn told(plan: &BoardPlan) -> Vec<(&str, &str, &str)> {
    plan.constraints.iter().map(|c| (c.kind.as_str(), c.target.as_str(), c.text.as_str())).collect()
}

#[test]
fn neighbours_moved_later_keep_their_order_and_stop_at_the_end() {
    let mut plan = plan();
    let orders = |plan: &BoardPlan| plan.corridors.iter().map(|corridor| corridor.order).collect::<Vec<_>>();
    plan.reorder(&ids(&["c-1", "c-2"]), true);
    assert_eq!(orders(&plan), [2, 3, 1]);
    plan.reorder(&ids(&["c-1", "c-2"]), true);
    assert_eq!(orders(&plan), [2, 3, 1]);
    plan.reorder(&ids(&["c-2"]), false);
    assert_eq!(orders(&plan), [3, 2, 1]);
    assert_eq!(told(&plan), [("order", "c-1", "the person wants c-1 routed as number 2"), ("order", "c-2", "the person wants c-2 routed as number 2")]);
}

#[test]
fn a_split_group_shares_the_width_and_a_merge_brings_the_nets_back_once() {
    let mut plan = plan();
    plan.corridors[0].width = 2_000_000;
    let made = plan.split_group("c-1", &ids(&["D"])).expect("the group splits");
    let new = plan.corridor(&made).unwrap();
    assert_eq!((new.id.as_str(), new.group.as_str(), new.width, new.order, new.path[0]), ("c-4", "g-2", 500_000, 4, V2::new(0, 1_500_000)));
    assert_eq!((plan.corridors[0].width, plan.groups[0].nets.join(","), plan.groups[1].nets.join(",")), (1_500_000, "A,B,C".to_owned(), "D".to_owned()));
    plan.merge_groups(&ids(&["c-1", "c-4"]));
    assert_eq!((plan.groups.len(), plan.groups[0].nets.join(",")), (1, "A,B,C,D".to_owned()));
    assert_eq!(plan.corridor("c-4").unwrap().group, "g-1");
    assert_eq!(told(&plan)[0], ("group", "g-2", "the person split 1 nets out of g-1 into g-2"));
}

#[test]
fn an_unlocked_item_and_a_second_move_leave_no_old_word_for_the_agent() {
    let mut plan = plan();
    plan.toggle_lock(&ids(&["p-1"]));
    plan.move_items(&ids(&["p-1"]), V2::new(1_000_000, 0));
    plan.move_items(&ids(&["p-1"]), V2::new(0, -1_005_000));
    plan.toggle_lock(&ids(&["p-1"]));
    assert_eq!(told(&plan), [("path", "p-1", "the person moved p-1 by (0.00, -1.00) mm: keep it there")]);
    assert!(plan.planes[0].edited && plan.planes[0].outline[0][0] == V2::new(1_000_000, -1_005_000));
}

#[test]
fn a_click_takes_the_note_then_a_held_corner_then_the_corridor_routed_last_then_the_plane() {
    let mut plan = plan();
    for corridor in &mut plan.corridors {
        corridor.layer = "F.Cu".to_owned();
    }
    plan.planes[0].layer = "F.Cu".to_owned();
    (plan.corridors[0].order, plan.corridors[1].order, plan.corridors[2].order) = (3, 1, 2);
    let hit = |plan: &BoardPlan, x: i32, y: i32, held: &[&str]| plan.hit(V2::new(x * 100_000, y * 100_000), "F.Cu", &ids(held), 10_000.0).map(|hit| (hit.id, hit.corner));
    assert_eq!(hit(&plan, 50, 50, &[]), Some(("c-1".to_owned(), None)), "three cross here and c-1 is routed last");
    assert_eq!(hit(&plan, 0, 100, &["c-2"]), Some(("c-2".to_owned(), Some(0))), "a corner of the selected one wins over c-3 on top");
    assert_eq!(hit(&plan, 40, 5, &[]), Some(("p-1".to_owned(), None)));
    assert_eq!(hit(&plan, 90, 50, &[]), None);
    plan.add_note(V2::new(4_900_000, 4_900_000), "*", "", "wide");
    assert_eq!(hit(&plan, 50, 50, &["c-1"]), Some(("n-1".to_owned(), None)));
}

#[test]
fn a_click_on_nothing_here_finds_the_corridor_of_another_layer_before_its_plane() {
    let mut plan = plan();
    plan.planes[0].layer = "In1.Cu".to_owned();
    plan.planes[0].outline[0] = vec![V2::ZERO, V2::new(10_000_000, 0), V2::new(10_000_000, 10_000_000), V2::new(0, 10_000_000)];
    let other = |x: i32, y: i32| plan.hit_other_layer(V2::new(x * 1_000_000, y * 1_000_000), "F.Cu", &Ids::new(), 10_000.0);
    assert_eq!(other(5, 5), Some(("c-3".to_owned(), "B.Cu".to_owned())));
    assert_eq!(other(8, 6), Some(("p-1".to_owned(), "In1.Cu".to_owned())));
    assert_eq!(other(20, 20), None);
}
