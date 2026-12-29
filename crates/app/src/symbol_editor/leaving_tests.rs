use rune::TextEdit;

use super::tests::editor;

#[test]
fn a_symbol_library_edit_is_unsaved_work_that_leaving_the_project_asks_about() {
    let mut s = editor();
    s.open_library_symbol("Device:R".into(), false);
    assert!(!crate::shell::leaving::holds(&s));
    s.symbol_editor.field_text = TextEdit::new("https://example.com/r.pdf");
    s.symbol_editor.edit = Some(super::FieldEdit { name: "Datasheet".into(), error: None, armed: true, item: None });
    assert!(crate::shell::leaving::holds(&s), "a quit would drop text that is typed and not yet written");
    assert!(s.commit_symbol_field());
    assert!(crate::shell::leaving::holds(&s), "a quit would drop the edit of the library");
    let left = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = left.clone();
    s.before_leaving_the_project(move |_| seen.set(true));
    assert!(s.confirm.is_open() && !left.get());
    crate::shell::confirm::answer(&mut s, crate::shell::confirm::Reply::No);
    assert!(left.get());
}
