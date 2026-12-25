use serde_json::json;


#[test]
fn a_footprint_edited_in_the_library_counts_as_unsaved_work() {
    let mut s = crate::test_ref::pic_schematic();
    crate::shell::scene_table::open_footprint(&mut s, "footprints:TO-92");
    assert!(!s.unsaved_work(), "nothing is edited yet");
    let pad = s.footprint_editor.board.as_ref().unwrap().footprints[0].pads[1].uuid;
    s.run_command("footprint_item.move", json!({ "ids": [pad.to_string()], "dx": -1_270_000 }));
    assert!(s.unsaved_work(), "the edit of a library footprint is unsaved work");
    assert!(super::hud::unsaved(&s), "the status line says so");
}

