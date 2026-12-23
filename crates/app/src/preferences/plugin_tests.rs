use rune::TextEdit;

use super::pages::{PAGES, Row};
use crate::shell::State;

fn page() -> usize {
    PAGES.iter().position(|page| page.title == "KiCad API").expect("the Plugins group has the KiCad API page")
}

fn opened() -> State {
    let mut s = State::blank();
    s.open_preferences();
    s.preferences_page(page());
    s
}

fn row_of(path: &str) -> usize {
    PAGES[page()].rows.iter().position(|row| matches!(row, Row::Text(_, p) | Row::Check(_, p) if *p == path)).expect("the page has the row")
}

#[test]
fn ok_saves_the_interpreter_only_when_it_is_valid_or_empty() {
    let typed = |s: &mut State, text: &str| {
        let path = row_of("api.interpreter_path");
        s.preferences.as_mut().unwrap().edits[page()][path] = TextEdit::new(text);
        s.preferences_edited(page(), path);
    };
    let mut s = opened();
    typed(&mut s, "C:/missing/python.exe");
    s.preferences_ok();
    assert_eq!(s.ui.common.api_interpreter_path, "", "an invalid path is not saved: the opening value stays");
    #[cfg(windows)]
    {
        let folder = crate::test_ref::scratch("python-ok");
        let fake = folder.join("python3.bat");
        std::fs::write(&fake, "@echo Python 3.11.4\r\n").unwrap();
        let name = fake.to_string_lossy().into_owned();
        let mut s = opened();
        typed(&mut s, &name);
        s.preferences_ok();
        assert_eq!(s.ui.common.api_interpreter_path, name, "a valid interpreter is saved");
        let mut s2 = opened();
        s2.ui.common.api_interpreter_path = String::new();
        typed(&mut s2, "");
        s2.preferences_ok();
        assert_eq!(s2.ui.common.api_interpreter_path, "", "an empty path is saved");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
