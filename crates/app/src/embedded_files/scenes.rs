use kelvin_engine::core::Call;
use serde_json::json;

use crate::shell::{State, View};

pub fn open(s: &mut State) {
    s.set_view(View::Board);
    let dir = std::env::temp_dir().join(format!("kelvin-embedded-scene-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scene embedded_files open: create fixture directory");
    for (name, size) in [("pic_programmer_datasheet.pdf", 12_000usize), ("lm7805.step", 40_000), ("notes.txt", 300)] {
        let path = dir.join(name);
        std::fs::write(&path, vec![0x6b_u8; size]).expect("scene embedded_files open: write fixture file");
        s.engine_call(Call { command: "board.add_embedded_file".into(), args: json!({ "file": path.to_string_lossy() }) });
    }
    s.open_embedded_files();
    s.embedded_files_select("lm7805.step");
}

pub fn error(s: &mut State) {
    open(s);
    let dir = std::env::temp_dir().join("kelvin-embedded-scene-missing");
    s.embedded_files_select("pic_programmer_datasheet.pdf");
    s.embedded_files_remove();
    s.embedded_files_add(&dir.join("deleted_datasheet.pdf"));
    s.close_embedded_files_ok();
}

pub fn footprint(s: &mut State) {
    s.show_footprint_editor();
    s.open_library_footprint("Package_SO:SOIC-8_3.9x4.9mm_P1.27mm".into(), true);
    let Some(document) = s.footprint_editor.open.clone() else {
        eprintln!("kelvin: scene set-up embedded-files-footprint: the footprint editor has no document open");
        return;
    };
    let dir = std::env::temp_dir().join(format!("kelvin-embedded-scene-fp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scene embedded_files footprint: create fixture directory");
    let path = dir.join("soic8_datasheet.pdf");
    std::fs::write(&path, vec![0x6b_u8; 9_000]).expect("scene embedded_files footprint: write fixture file");
    s.engine_call(Call { command: "footprint.add_embedded_file".into(), args: json!({ "document": document, "file": path.to_string_lossy() }) });
    s.engine_call(Call { command: "footprint.set_embedded_fonts".into(), args: json!({ "document": document, "embed": true }) });
    s.open_document_embedded_files();
    s.embedded_files_select("soic8_datasheet.pdf");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::keymap::Action;

    #[test]
    fn the_changes_of_the_dialog_reach_the_board_at_ok_and_cancel_drops_them() {
        let project = std::path::Path::new(crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"));
        let mut s = State::blank();
        s.install(crate::shell::open::open(project, s.look(), None).unwrap());
        s.set_view(View::Board);
        let dir = crate::test_ref::scratch("embedded-ok");
        std::fs::write(dir.join("a.pdf"), b"first").unwrap();
        std::fs::write(dir.join("b.ttf"), b"second").unwrap();
        let held = |s: &State| s.engine.as_ref().unwrap().design().pcb().embedded_files.keys().cloned().collect::<Vec<_>>();
        s.run(Action::EmbeddedFiles);
        s.embedded_files_add(&dir.join("a.pdf"));
        s.embedded_files_add(&dir.join("b.ttf"));
        s.embedded_files_select("b.ttf");
        s.embedded_files_remove();
        s.embedded_files_set_fonts(true);
        assert_eq!(s.embedded_file_list(), vec![("a.pdf".to_owned(), "Datasheet")], "a file added and removed again leaves no trace");
        s.embedded_files_extract(&dir.join("out.pdf"));
        assert!(std::fs::read(dir.join("out.pdf")).is_err(), "no file is selected after the removal");
        s.embedded_files_select("a.pdf");
        s.embedded_files_extract(&dir.join("out.pdf"));
        assert_eq!(std::fs::read(dir.join("out.pdf")).unwrap(), b"first", "a staged file extracts from its source");
        assert!(held(&s).is_empty(), "the board holds nothing before OK");
        s.close_embedded_files();
        assert!(held(&s).is_empty() && !s.engine.as_ref().unwrap().design().pcb().embedded_fonts, "Cancel drops the changes");
        s.run(Action::EmbeddedFiles);
        s.embedded_files_add(&dir.join("a.pdf"));
        s.embedded_files_set_fonts(true);
        s.close_embedded_files_ok();
        assert_eq!(held(&s), ["a.pdf"]);
        assert!(s.engine.as_ref().unwrap().design().pcb().embedded_fonts);
        s.run(Action::EmbeddedFiles);
        s.embedded_files_select("a.pdf");
        s.embedded_files_remove();
        assert_eq!(held(&s), ["a.pdf"], "a removal waits for OK");
        s.close_embedded_files_ok();
        assert!(held(&s).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn embedded_files_ok_applies_nothing_when_one_op_fails() {
        let project = std::path::Path::new(crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"));
        let mut s = State::blank();
        s.install(crate::shell::open::open(project, s.look(), None).unwrap());
        s.set_view(View::Board);
        let dir = crate::test_ref::scratch("embedded-atomic");
        std::fs::write(dir.join("held.pdf"), b"held").unwrap();
        std::fs::write(dir.join("gone.pdf"), b"gone").unwrap();
        s.engine_call(Call { command: "board.add_embedded_file".into(), args: json!({ "file": dir.join("held.pdf").to_string_lossy() }) });
        let baseline = s.engine.as_ref().unwrap().undo_depth();
        s.run(Action::EmbeddedFiles);
        s.embedded_files_select("held.pdf");
        s.embedded_files_remove();
        s.embedded_files_add(&dir.join("gone.pdf"));
        std::fs::remove_file(dir.join("gone.pdf")).unwrap();
        assert_eq!(s.embedded_file_list(), vec![("gone.pdf".to_owned(), "Datasheet")], "the staged list shows the removal and the addition");
        s.close_embedded_files_ok();
        assert_eq!(s.engine.as_ref().unwrap().undo_depth(), baseline, "no operation reached the engine");
        let held: Vec<String> = s.engine.as_ref().unwrap().design().pcb().embedded_files.keys().cloned().collect();
        assert_eq!(held, ["held.pdf"], "the valid removal was not applied either");
        assert!(s.embedded_files.is_some(), "the dialog stays open");
        assert!(s.embedded_files.as_ref().is_some_and(|dialog| dialog.error.is_some()), "the dialog shows the reason");
        assert_eq!(s.embedded_file_list(), vec![("gone.pdf".to_owned(), "Datasheet")], "the staged list is still shown");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
