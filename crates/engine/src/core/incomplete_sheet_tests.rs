use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::sch::screen::SchItem;

use super::{Call, DocId, Editor, Engine};

const HEAD: &str = "(kicad_sch (version 20250114) (generator \"eeschema\") (uuid \"11111111-1111-4111-8111-111111111111\") (paper \"A4\") (lib_symbols)\n";

fn text(word: &str, digit: char) -> String {
    format!("(text \"{word}\" (at 50.8 25.4 0) (effects (font (size 1.27 1.27))) (uuid \"{}-3333-4333-8333-333333333333\"))\n", digit.to_string().repeat(8))
}

fn sheet(name: &str, file: &str, digit: char, x: i32) -> String {
    format!(
        "(sheet (at {x} 76.2) (size 12.7 12.7) (uuid \"{}-5555-4555-8555-555555555555\") (property \"Sheetname\" \"{name}\" (at {x} 75 0)) (property \"Sheetfile\" \"{file}\" (at {x} 90 0)))\n",
        digit.to_string().repeat(8)
    )
}

fn bad_sheet() -> String {
    format!("{HEAD}{}(not_a_schematic_item)\n{})\n", text("KEEP", '7'), text("LOST", '8'))
}

struct Project {
    dir: PathBuf,
}

impl Project {
    fn new(tag: &str, bad: &[u8]) -> Project {
        let dir = crate::test_ref::scratch(&format!("incomplete-{tag}"));
        fs::write(dir.join("t.kicad_sch"), format!("{HEAD}{}{}{})\n", text("ROOT", '4'), sheet("SUB", "sub.kicad_sch", '5', 127), sheet("GOOD", "good.kicad_sch", '6', 152))).unwrap();
        fs::write(dir.join("sub.kicad_sch"), bad).unwrap();
        fs::write(dir.join("good.kicad_sch"), format!("{HEAD}{})\n", text("FINE", '9'))).unwrap();
        Project { dir }
    }

    fn open(&self) -> Engine {
        Engine::open(&self.dir.join("t.kicad_sch")).unwrap()
    }

    fn read(&self, name: &str) -> Vec<u8> {
        fs::read(self.dir.join(name)).unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn screen_of(engine: &Engine, name: &str) -> usize {
    engine.design().schematic().screens.iter().position(|loaded| loaded.file.file_name().is_some_and(|file| file == name)).unwrap()
}

fn words(engine: &Engine, name: &str) -> Vec<String> {
    engine.design().schematic().screens[screen_of(engine, name)]
        .screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Text(text) => Some(text.text.text.clone()),
            _ => None,
        })
        .collect()
}

fn touch(engine: &mut Engine, name: &str) {
    let screen = screen_of(engine, name);
    engine.mark_unsaved(DocId::Screen(screen));
}

fn assert_kept(engine: &Engine, written: &[PathBuf]) {
    assert!(!written.iter().any(|path| path.ends_with("sub.kicad_sch")), "{written:?}");
    let kept = engine.kept_sheets();
    assert!(kept.len() == 1 && kept[0].contains("sub.kicad_sch") && kept[0].contains("Expecting"), "{kept:?}");
}

#[test]
fn a_sub_sheet_cut_off_in_the_middle_keeps_the_complete_items() {
    let whole = format!("{HEAD}{}{}{})\n", text("ONE", '7'), sheet("DEEP", "good.kicad_sch", '8', 100), text("TWO", '9'));
    let cut = &whole[..whole.find("\"TWO\"").unwrap() + 3];
    let project = Project::new("cut", cut.as_bytes());
    let engine = project.open();
    assert_eq!(words(&engine, "sub.kicad_sch"), ["ONE"]);
    assert_eq!(engine.design().schematic().screens[screen_of(&engine, "sub.kicad_sch")].screen.sheets().count(), 1);
    assert_eq!(engine.load_errors().len(), 1);
}

#[test]
fn a_save_never_writes_over_a_sheet_that_did_not_load_completely() {
    let project = Project::new("save", bad_sheet().as_bytes());
    let mut engine = project.open();
    let before = project.read("sub.kicad_sch");
    let good = project.read("good.kicad_sch");
    touch(&mut engine, "good.kicad_sch");
    let written = engine.save().unwrap();
    assert_eq!(project.read("sub.kicad_sch"), before, "the file with the error stays byte for byte");
    assert_ne!(project.read("good.kicad_sch"), good, "the sheet beside it is saved");
    assert!(written.iter().any(|path| path.ends_with("good.kicad_sch")) && written.iter().any(|path| path.ends_with("t.kicad_sch")), "{written:?}");
    assert_kept(&engine, &written);
    assert!(engine.modified().is_empty(), "nothing the user changed is left unsaved: {:?}", engine.modified());
}

#[test]
fn an_edit_of_the_sheet_that_is_not_written_stays_unsaved() {
    let project = Project::new("edit", bad_sheet().as_bytes());
    let mut engine = project.open();
    let before = project.read("sub.kicad_sch");
    touch(&mut engine, "sub.kicad_sch");
    for _ in 0..2 {
        let written = engine.save().unwrap();
        assert_eq!(project.read("sub.kicad_sch"), before);
        assert_kept(&engine, &written);
        assert!(engine.modified().contains(&DocId::Screen(screen_of(&engine, "sub.kicad_sch"))));
    }
}

#[test]
fn the_save_of_the_app_with_its_later_writes_keeps_the_file_too() {
    for editor in [Editor::Schematic, Editor::Board] {
        let project = Project::new(&format!("later-{editor:?}"), bad_sheet().as_bytes());
        let mut engine = project.open();
        let before = project.read("sub.kicad_sch");
        touch(&mut engine, "sub.kicad_sch");
        touch(&mut engine, "good.kicad_sch");
        let (written, later) = engine.save_board_later(editor).unwrap();
        later.expect("the sheets are written later").write().unwrap();
        assert_eq!(project.read("sub.kicad_sch"), before, "{editor:?}");
        assert_kept(&engine, &written);
        assert!(written.iter().any(|path| path.ends_with("good.kicad_sch")), "{written:?}");
    }
}

#[test]
fn a_sub_sheet_that_does_not_load_at_all_is_not_written_over_either() {
    let future = HEAD.replace("20250114", "29990101").replace("(generator \"eeschema\")", "(generator \"eeschema\") (generator_version \"99.0\")") + &text("NEW", '7') + ")\n";
    let mut latin = format!("{HEAD}{})\n", text("CAF_", '7')).into_bytes();
    let at = latin.iter().position(|&byte| byte == b'_').unwrap();
    latin[at] = 0xe9;
    for (tag, bytes) in [("future", future.into_bytes()), ("latin", latin), ("empty", Vec::new()), ("junk", b"not a schematic".to_vec())] {
        let project = Project::new(tag, &bytes);
        let mut engine = project.open();
        assert_eq!(engine.load_errors().len(), 1, "{tag}");
        touch(&mut engine, "good.kicad_sch");
        engine.save().unwrap();
        assert_eq!(project.read("sub.kicad_sch"), bytes, "{tag}");
        assert_eq!(engine.kept_sheets().len(), 1, "{tag}");
    }
}

#[test]
fn a_sub_sheet_that_is_missing_is_created_and_saved_as_usual() {
    let project = Project::new("missing", b"");
    fs::remove_file(project.dir.join("sub.kicad_sch")).unwrap();
    let mut engine = project.open();
    for _ in 0..2 {
        touch(&mut engine, "sub.kicad_sch");
        let written = engine.save().unwrap();
        assert!(written.iter().any(|path| path.ends_with("sub.kicad_sch")), "{written:?}");
        assert!(engine.kept_sheets().is_empty());
    }
}

#[test]
fn save_as_to_a_new_folder_writes_what_was_loaded_and_save_as_beside_the_file_leaves_it_and_its_project_opens_the_new_sheet() {
    let project = Project::new("save-as", bad_sheet().as_bytes());
    let engine = project.open();
    let before = project.read("sub.kicad_sch");

    let (written, kept) = engine.save_schematic_copy(&project.dir.join("copy/moved")).unwrap();
    assert!(kept.is_empty(), "{kept:?}");
    assert!(written.iter().any(|path| path.ends_with(Path::new("copy/sub.kicad_sch"))), "{written:?}");
    let copied = String::from_utf8(project.read("copy/sub.kicad_sch")).unwrap();
    assert!(copied.contains("\"KEEP\"") && !copied.contains("\"LOST\""), "{copied}");

    fs::write(project.dir.join("t.kicad_pro"), r#"{"meta": {"version": 3}, "schematic": {"top_level_sheets": [{"uuid": "00000000-0000-0000-0000-000000000000", "filename": "copy/../t.kicad_sch", "name": "t"}]}}"#).unwrap();
    let engine = Engine::open(&project.dir.join("t.kicad_pro")).unwrap();
    let (written, kept) = engine.save_schematic_copy(&project.dir.join("renamed")).unwrap();
    assert!(kept.len() == 1 && kept[0].contains("sub.kicad_sch"), "{kept:?}");
    assert!(!written.iter().any(|path| path.ends_with("sub.kicad_sch")), "{written:?}");
    assert!(written.iter().any(|path| path.ends_with("renamed.kicad_sch")), "{written:?}");
    assert_eq!(project.read("sub.kicad_sch"), before);
    let renamed = Engine::open(&project.dir.join("renamed.kicad_pro")).unwrap();
    assert_eq!(renamed.design().file(DocId::Screen(0)), project.dir.join("renamed.kicad_sch"), "the project beside the file opens the new sheet");

    let (written, kept) = engine.save_schematic_copy(&project.dir.join("sub")).unwrap();
    assert!(!kept.is_empty());
    assert!(!written.iter().any(|path| path.ends_with("sub.kicad_sch")), "{written:?}");
    assert_eq!(project.read("sub.kicad_sch"), before);
}

#[test]
fn a_copy_of_the_sheet_goes_to_a_new_name_and_never_onto_the_file_itself() {
    let project = Project::new("sheet-copy", bad_sheet().as_bytes());
    let mut engine = project.open();
    let before = project.read("sub.kicad_sch");
    let copy = |path: &str| Call { command: "sheet.save_copy".into(), args: json!({ "document": "sub.kicad_sch", "path": path }) };
    let refused = engine.apply_batch(&[copy("sub.kicad_sch")]).unwrap_err();
    assert!(refused.error.to_string().contains("did not load completely"), "{}", refused.error);
    assert_eq!(project.read("sub.kicad_sch"), before);
    engine.apply_batch(&[copy("fixed.kicad_sch")]).unwrap();
    let copied = String::from_utf8(project.read("fixed.kicad_sch")).unwrap();
    assert!(copied.contains("\"KEEP\"") && !copied.contains("\"LOST\""), "{copied}");
}

#[test]
fn the_schematic_upgrade_job_does_not_write_a_sheet_with_an_error() {
    let project = Project::new("upgrade", bad_sheet().as_bytes());
    let before = project.read("sub.kicad_sch");
    for (file, code_is_ok) in [("sub.kicad_sch", false), ("t.kicad_sch", true)] {
        let job = crate::jobs::Job::SchUpgrade(crate::jobs::SchUpgrade { filename: project.dir.join(file).display().to_string(), force: true, ..Default::default() });
        let outcome = crate::jobs::upgrade::run(&job).unwrap();
        assert_eq!(outcome.code == 0, code_is_ok, "{file}");
        assert_eq!(project.read("sub.kicad_sch"), before, "{file}");
    }
}

#[test]
fn an_embedded_files_block_that_does_not_read_is_reported_and_its_sheet_is_never_written_over() {
    let dir = crate::test_ref::scratch("incomplete-embedded");
    let project = Project { dir };
    let file = project.dir.join("t.kicad_sch");
    let embedded = "(embedded_files (file (name \"a.txt\") (type other) (data |YWJj|) (checksum \"x\")) (file (name \"plan.dxf\") (type drawing) (data |YWJj|) (checksum \"y\")))";
    fs::write(&file, format!("{HEAD}{}{embedded})\n", text("ROOT", '4'))).unwrap();
    let mut engine = project.open();
    let before = project.read("t.kicad_sch");
    let errors = engine.load_errors();
    assert!(errors.len() == 1 && errors[0].contains("t.kicad_sch") && errors[0].contains("Expecting datasheet"), "{errors:?}");
    assert_eq!(words(&engine, "t.kicad_sch"), ["ROOT"]);
    touch(&mut engine, "t.kicad_sch");
    let written = engine.save().unwrap();
    assert!(written.is_empty() && engine.kept_sheets().len() == 1, "{written:?}");
    let upgrade = crate::jobs::Job::SchUpgrade(crate::jobs::SchUpgrade { filename: file.to_string_lossy().into_owned(), force: true, ..Default::default() });
    let outcome = crate::jobs::upgrade::run(&upgrade).unwrap();
    assert_ne!(outcome.code, 0, "{:?}", outcome.reporter.messages);
    assert_eq!(project.read("t.kicad_sch"), before);
}
