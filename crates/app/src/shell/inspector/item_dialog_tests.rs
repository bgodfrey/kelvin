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
fn a_draft_waits_for_its_item_when_the_selection_moves_and_is_never_written() {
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
    s.begin_edit("Reference", &mut tx);
    assert_eq!(s.ui.inspect.field.text, "ZZ9", "the field reopens with the draft");
    s.cancel_edit(&mut tx);
    assert!(s.ui.inspect_held.pending("Reference").is_none(), "Escape discards the draft");
}
