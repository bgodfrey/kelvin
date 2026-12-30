use crate::shell::View;

fn select_u1(s: &mut crate::shell::State) {
    s.set_view(View::Board);
    let id = {
        let (_, board) = s.engine.as_ref().unwrap().design().board.as_ref().unwrap();
        board.footprints.iter().find(|footprint| footprint.reference() == "U1").unwrap().uuid
    };
    s.set_selection([id].into_iter().collect());
}

#[test]
fn a_draft_waits_for_its_item_when_the_selection_moves_and_checks_covering_it_writes_or_keeps_it() {
    let mut s = crate::test_ref::installed_pic();
    select_u1(&mut s);
    let depth = s.engine.as_ref().unwrap().undo_depth();
    let mut tx = rune::Tx::default();
    s.begin_edit("Reference", &mut tx);
    s.ui.inspect.field = rune::TextEdit::new("ZZ9");
    s.ui.inspect.field.focused = true;
    s.set_selection(Default::default());
    assert!(s.ui.inspect.row.is_none(), "the draft left the open field");
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), depth, "moving the selection wrote nothing");
    select_u1(&mut s);
    assert_eq!(s.ui.inspect_held.pending("Reference").map(|kept| kept.text.as_str()), Some("ZZ9"), "the draft waits on its own item");
    s.resume_held("Reference", &mut tx);
    assert_eq!(s.ui.inspect.field.text, "ZZ9", "Resume reopens the field with the draft");
    s.cancel_edit(&mut tx);
    assert!(s.ui.inspect_held.pending("Reference").is_none(), "Escape discards the draft");

    {
        let (mut rt, _) = super::super::right_drag_tests::board();
        let s = &mut rt.state;
        select_u1(s);
        s.first_frame = true;
        s.canvases[crate::shell::BOARD].set_viewport([1440.0, 848.0]);
        s.begin_edit("Value", &mut tx);
        s.ui.inspect.field = rune::TextEdit::new("LT1234");
        s.ui.inspect.field.focused = true;
        assert!(s.commit_edit(&mut tx));
        s.finish_board_rebuild();
        select_u1(s);
        assert!(s.ui.inspect_held.pending("Value").is_none(), "a committed value must not reappear as a draft");

        s.begin_edit("Value", &mut tx);
        s.ui.inspect.field = rune::TextEdit::new("LT1235");
        s.set_selection(Default::default());
        select_u1(s);
        s.begin_edit("Value", &mut tx);
        assert_eq!(s.ui.inspect.field.text, "LT1234");
        s.ui.inspect.field = rune::TextEdit::new("LT1236");
        s.ui.inspect.field.focused = true;
        assert!(s.commit_edit(&mut tx));
        assert_eq!(s.doc.selection.as_ref().unwrap().value, "LT1236", "the inspector must show the applied value before the next paint");
        assert_eq!(s.ui.inspect_held.pending("Value").map(|k| k.text.as_str()), Some("LT1235"), "a different commit must not consume the parked draft");
        s.resume_held("Value", &mut tx);
        assert!(s.ui.inspect.row.is_none(), "the first Resume reports the intervening change");
        s.finish_board_rebuild();
        s.resume_held("Value", &mut tx);
        assert_eq!((s.ui.inspect.field.text.as_str(), s.ui.inspect.original.as_str()), ("LT1235", "LT1236"));
        s.cancel_edit(&mut tx);
    }

    let cover = |s: &mut crate::shell::State, name: &str, typed: &str| {
        let mut tx = rune::Tx::default();
        s.begin_edit(name, &mut tx);
        s.ui.inspect.field = rune::TextEdit::new(typed);
        s.ui.inspect.field.focused = true;
        s.run(crate::shell::keymap::Action::ToggleChecks);
        s.commit_blurred(&mut tx);
        s.commit_blurred(&mut tx);
    };
    cover(&mut s, "Reference", "ZZ9");
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), depth + 1, "text typed before Checks covered the field is written");
    s.run(crate::shell::keymap::Action::ToggleChecks);
    let zone = s.engine.as_ref().unwrap().design().board.as_ref().unwrap().1.zones[0].uuid;
    s.set_selection([zone].into_iter().collect());
    cover(&mut s, "Clearance", "-1");
    s.ui.inspect.field.focused = false;
    s.commit_blurred(&mut tx);
    assert!(s.ui.inspect.error.is_some() && s.ui.inspect.field.text == "-1", "refused text stays behind Checks");

    s.set_view(View::Schematic);
    s.set_selection(Default::default());
    let revision = |s: &crate::shell::State, sheet: usize| s.sheets.as_ref().unwrap().facts[sheet].title_block.revision.clone();
    let root = revision(&s, 0);
    s.go_to_sheet(1);
    s.begin_title_text(super::document::TitleText::Revision, &mut tx);
    s.title_draft.as_mut().unwrap().text = rune::TextEdit::new("Z9");
    s.go_to_sheet(0);
    assert!(s.commit_title_text());
    assert_eq!((revision(&s, 0), revision(&s, 1).as_str()), (root, "Z9"), "text of a title block goes to the sheet it was typed for");
}
