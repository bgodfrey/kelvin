use super::*;
use serde_json::json;

fn agent(name: &str) -> Author {
    Author::Agent { name: name.into() }
}

fn set_value(engine: &mut Engine, reference: &str, text: &str, author: Author) {
    let call = Call { command: "field.set".into(), args: json!({ "id": reference, "field": "Value", "text": text }) };
    edit(engine, &[call], false, author).unwrap();
}

fn who(since: &Since) -> Vec<(String, Vec<String>)> {
    since.changes.iter().map(|moved| (moved.by.clone(), moved.items.clone())).collect()
}

#[test]
fn what_the_user_and_another_agent_changed_is_named_and_the_own_edits_are_left_out() {
    let mut engine = Engine::open(&whole_project("pic_programmer")).unwrap();
    let seen = engine.revision();
    set_value(&mut engine, "R1", "22k", Author::Human);
    set_value(&mut engine, "R2", "33k", agent("claude"));
    set_value(&mut engine, "R3", "44k", agent("codex"));
    let since = changes_since(&engine, seen, Some("claude"));
    assert_eq!(who(&since), [("the user".to_owned(), vec!["R1".to_owned()]), ("codex".to_owned(), vec!["R3".to_owned()])]);
    assert!(since.moved());
    let alone = changes_since(&engine, engine.revision() - 1, Some("codex"));
    assert!(!alone.moved(), "{alone:?}");
}

#[test]
fn edits_older_than_the_kept_list_read_as_moved_and_newer_ones_stay_listable() {
    let mut engine = Engine::open(&whole_project("pic_programmer")).unwrap();
    let start = engine.revision();
    for n in 0..70 {
        set_value(&mut engine, "R1", &format!("{n}k"), Author::Human);
    }
    let old = changes_since(&engine, start, None);
    assert!(!old.complete && old.moved());
    let seen = engine.revision();
    set_value(&mut engine, "R2", "5k", Author::Human);
    let recent = changes_since(&engine, seen, None);
    assert!(recent.complete);
    assert_eq!(who(&recent), [("the user".to_owned(), vec!["R2".to_owned()])]);
}
