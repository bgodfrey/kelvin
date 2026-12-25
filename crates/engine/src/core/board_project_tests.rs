use std::fs;
use std::path::{Path, PathBuf};

use super::Engine;
use super::design::DocId;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/board-project").join(name)
}

fn work_dir(name: &str) -> PathBuf {
    let dir = crate::test_ref::scratch(&format!("board-project-{name}"));
    dir
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn assert_same_lines(written: &str, expected: &str, what: &str) {
    if written == expected {
        return;
    }
    let first = written.lines().zip(expected.lines()).position(|(a, b)| a != b).unwrap_or(written.lines().count().min(expected.lines().count()));
    let around = |text: &str| text.lines().skip(first.saturating_sub(3)).take(7).collect::<Vec<_>>().join("\n");
    panic!("{what} differs from KiCad at line {}:\n--- Kelvin\n{}\n--- KiCad\n{}", first + 1, around(written), around(expected));
}

#[test]
fn saving_a_kicad_5_board_without_a_project_creates_the_project_files_that_keep_its_legacy_settings_as_kicad_does() {
    let dir = work_dir("new");
    fs::copy(fixture("legacy.kicad_pcb"), dir.join("legacy.kicad_pcb")).unwrap();
    let mut engine = Engine::open(&dir.join("legacy.kicad_pcb")).unwrap();
    assert!(engine.modified().contains(&DocId::Board), "legacy design settings mark the board modified, as PCB_EDIT_FRAME::OpenProjectFiles does");
    let written = engine.save().unwrap();
    for name in ["legacy.kicad_pcb", "legacy.kicad_pro", "legacy.kicad_prl"] {
        assert!(written.contains(&dir.join(name)), "{name} in {written:?}");
    }
    assert_same_lines(&read(&dir.join("legacy.kicad_pro")), &read(&fixture("legacy.kicad_pro.expected")), "the new project file");
    assert_same_lines(&read(&dir.join("legacy.kicad_prl")), &read(&fixture("legacy.kicad_prl.expected")), "the new local settings");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn opening_a_kicad_5_board_with_a_project_moves_its_net_classes_and_design_settings_into_the_project_on_save() {
    let dir = work_dir("kept");
    fs::copy(fixture("legacy.kicad_pcb"), dir.join("legacy.kicad_pcb")).unwrap();
    fs::copy(fixture("legacy.kicad_pro.source"), dir.join("legacy.kicad_pro")).unwrap();
    let mut engine = Engine::open(&dir.join("legacy.kicad_pro")).unwrap();
    let written = engine.save().unwrap();
    for name in ["legacy.kicad_pcb", "legacy.kicad_pro", "legacy.kicad_prl"] {
        assert!(written.contains(&dir.join(name)), "{name} in {written:?}");
    }
    assert_same_lines(&read(&dir.join("legacy.kicad_pro")), &read(&fixture("legacy-kept.kicad_pro.expected")), "the project file");
    assert_same_lines(&read(&dir.join("legacy.kicad_prl")), &read(&fixture("legacy.kicad_prl.expected")), "the local settings");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn saving_an_edited_kicad_10_board_without_a_project_creates_default_project_files_as_kicad_does() {
    let dir = work_dir("modern");
    fs::copy(fixture("modern.kicad_pcb"), dir.join("modern.kicad_pcb")).unwrap();
    let mut engine = Engine::open(&dir.join("modern.kicad_pcb")).unwrap();
    assert!(engine.modified().is_empty());
    assert!(engine.save().unwrap().is_empty(), "an unedited board writes nothing");
    engine.mark_unsaved(DocId::Board);
    engine.save().unwrap();
    assert_same_lines(&read(&dir.join("modern.kicad_pro")), &read(&fixture("modern.kicad_pro.expected")), "the new project file");
    assert_same_lines(&read(&dir.join("modern.kicad_prl")), &read(&fixture("modern.kicad_prl.expected")), "the new local settings");
    engine.mark_unsaved(DocId::Board);
    let again = engine.save().unwrap();
    assert!(!again.contains(&dir.join("modern.kicad_pro")), "a project file that exists is not created again: {again:?}");
    let variables = super::Call { command: "text_variables.set".into(), args: serde_json::json!({ "variables": { "REV": "C" } }) };
    engine.apply_batch(&[variables]).expect("the project that the save created is open, as KiCad's is after SaveProjectAs");
    assert_eq!(engine.design().text_vars.get("REV").map(String::as_str), Some("C"));
    assert!(engine.save().unwrap().contains(&dir.join("modern.kicad_pro")), "the variable goes into the project file");
    let _ = fs::remove_dir_all(&dir);
}
