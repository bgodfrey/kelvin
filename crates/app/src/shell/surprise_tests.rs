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
    let placed = |s: &crate::shell::State| s.footprint_editor.board.as_ref().unwrap().footprints[0].pads[1].pos;
    let before = placed(&s);
    s.set_view(crate::shell::View::Footprint);
    s.toggle_footprint_3d();
    s.run_command("footprint_item.move", json!({ "ids": [pad.to_string()], "dx": -1_270_000 }));
    let turned = kelvin_engine::core::Call { command: "footprint_item.rotate".into(), args: json!({ "ids": [pad.to_string()], "angle": 90 }) };
    assert!(s.engine_apply(turned).is_err(), "the path of a running move is refused too");
    assert_eq!(placed(&s), before, "a footprint shown in 3D is not edited unseen");
    s.toggle_footprint_3d();
    s.run_command("footprint_item.move", json!({ "ids": [pad.to_string()], "dx": -1_270_000 }));
    assert_ne!(placed(&s), before, "2D edits again");

    let width = |s: &mut crate::shell::State, text: &str| {
        s.set_selection([pad].into_iter().collect());
        s.begin_edit("Size X", &mut rune::Tx::default());
        s.ui.inspect.field.text = text.into();
        let taken = s.commit_edit(&mut rune::Tx::default());
        (taken, s.footprint_editor.board.as_ref().unwrap().footprints[0].pads[1].size(kelvin_engine::pcb::layer::F_CU).x)
    };
    assert_eq!(width(&mut s, "3.21"), (true, 3_210_000), "the inspector writes a property of a pad of the open footprint");
    s.toggle_footprint_3d();
    assert_eq!(width(&mut s, "1.5"), (false, 3_210_000), "and refuses it in 3D");
}

