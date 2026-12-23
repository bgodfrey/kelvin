use std::path::Path;

use super::keymap::Action;
use super::{State, View};

use crate::test_ref::pic_project as pic_path;

fn board_state() -> State {
    let path = Path::new(pic_path());
    let mut s = State::blank();
    s.install(super::open::open(path, s.look(), None).unwrap());
    s.set_view(View::Board);
    s
}


#[test]
fn revert_never_discards_without_the_dialog_answer() {
    use super::confirm::{self, Reply};
    let mut s = board_state();
    let origin = |s: &State| s.engine.as_ref().unwrap().design().board.as_ref().unwrap().1.design.grid_origin.x;
    s.run(Action::Revert);
    assert_eq!(s.ui.toasts.last().map(|t| t.title.as_str()), Some("Nothing to revert"));
    assert!(!s.confirm.is_open(), "nothing to revert asks nothing");
    s.engine_call(kelvin_engine::core::Call { command: "board.set_origin".into(), args: serde_json::json!({ "type": "grid", "point": [4_000_000, 0] }) });
    assert_eq!(origin(&s), 4_000_000);
    s.run(Action::Revert);
    assert!(s.confirm.is_open(), "revert asks in a dialog");
    assert_eq!(origin(&s), 4_000_000, "the dialog alone discards nothing");
    s.ui.now += 10.0;
    s.run(Action::Revert);
    assert_eq!(origin(&s), 4_000_000, "a second press after a pause discards nothing");
    confirm::answer(&mut s, Reply::Cancel);
    confirm::answer(&mut s, Reply::Cancel);
    assert_eq!(origin(&s), 4_000_000, "cancelling both questions keeps the changes");
    assert!(!s.confirm.is_open());
    s.run(Action::Revert);
    confirm::answer(&mut s, Reply::Ok);
    assert_eq!(origin(&s), 0, "only the dialog answer reloads the file");
    assert_eq!(s.ui.view, View::Board, "the editor stays");
    assert!(!s.engine.as_ref().is_some_and(super::plot::unsaved), "nothing is unsaved after the reload");
    assert_eq!(s.ui.toasts.last().map(|t| t.title.as_str()), Some("Reverted"));
}

#[test]
fn revert_reopens_the_open_project_and_not_the_first_one_in_its_folder() {
    let (directory, mut s) = super::plot_board_tests::board_copy("revert-two-projects");
    std::fs::copy(directory.join("pic_programmer.kicad_pro"), directory.join("aaa.kicad_pro")).unwrap();
    std::fs::copy(directory.join("pic_programmer.kicad_pcb"), directory.join("aaa.kicad_pcb")).unwrap();
    s.reopen();
    let board = s.engine.as_ref().unwrap().design().board.as_ref().unwrap().0.clone();
    assert_eq!(board, directory.join("pic_programmer.kicad_pcb"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn revert_reopens_a_board_that_has_no_project() {
    let (directory, _) = super::plot_board_tests::board_copy("revert-no-project");
    let alone = directory.join("alone");
    std::fs::create_dir_all(&alone).unwrap();
    let board = alone.join("pic_programmer.kicad_pcb");
    std::fs::copy(directory.join("pic_programmer.kicad_pcb"), &board).unwrap();
    let mut s = State::blank();
    s.install(super::open::open(&board, s.look(), None).unwrap());
    s.reopen();
    assert!(matches!(s.opening, super::open::Opening::Ready), "the reopen failed");
    assert_eq!(s.engine.as_ref().unwrap().design().board.as_ref().unwrap().0, board);
    let _ = std::fs::remove_dir_all(&directory);
}
