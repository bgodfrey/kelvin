use super::*;
use crate::autosave::kill_point::STOP_BEFORE_THE_UNSAVED_DRAFT;

#[test]
#[ignore = "bug: save-recovery partial-save-buries-draft: the mark of a save lands over the draft of a document it did not save, and the new draft comes later; the fix builds both commits as objects and moves HEAD once (docs/progress/022-fv-save.md)"]
fn a_kill_between_the_mark_of_a_library_save_and_the_new_draft_of_the_unsaved_sheet_still_offers_the_sheet() {
    let directory = copied_pic("library-save-kill");
    let library = directory.join("parts.kicad_sym");
    std::fs::write(&library, "(version one)").unwrap();
    let mut s = opened(&directory);
    retitle(&mut s, "Not yet saved");
    assert!(s.run_autosave(&HistoryConfig::load()));
    STOP_BEFORE_THE_UNSAVED_DRAFT.lock().unwrap().push(directory.clone());
    std::fs::write(&library, "(saved by the library editor)").unwrap();
    s.autosave_saved(std::slice::from_ref(&library));
    s.finish_autosave_for_test();
    std::mem::forget(s);
    let (mut s, _) = asked_on_open(&directory);
    let shown = crate::shell::confirm::shown_texts(&s).expect("the sheet that the library save did not write is still offered");
    assert_eq!(shown.buttons, ["Restore", "Discard"], "{:?}", shown.extra);
    press_enter(&mut s);
    assert!(schematic(&directory).contains("Not yet saved"));
    let _ = std::fs::remove_dir_all(&directory);
}
