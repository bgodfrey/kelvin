use kelvin_engine::jobs::jobset::Jobset;

use super::{Pane, jobset};
use crate::shell::State;

#[test]
fn save_writes_the_open_file_then_opens_the_next_and_discard_opens_it_without_saving() {
    let mut s = State::blank();
    jobset::scene_unsaved(&mut s);
    let first = s.manager.editor.as_ref().unwrap().path.clone();
    let before = std::fs::read_to_string(&first).unwrap();
    jobset::open_after_unsaved(&mut s, false);
    assert!(s.manager.editor.as_ref().unwrap().path.ends_with("assembly.kicad_jobset") && s.manager.pane == Pane::Jobset);
    assert_eq!(std::fs::read_to_string(&first).unwrap(), before);
    jobset::scene_unsaved(&mut s);
    let first = s.manager.editor.as_ref().unwrap().path.clone();
    let count = Jobset::parse(&std::fs::read_to_string(&first).unwrap()).unwrap().jobs.len();
    jobset::open_after_unsaved(&mut s, true);
    assert!(s.manager.editor.as_ref().unwrap().path.ends_with("assembly.kicad_jobset"));
    assert_eq!(Jobset::parse(&std::fs::read_to_string(&first).unwrap()).unwrap().jobs.len(), count + 1);
}
