use serde_json::json;

use super::sheet_fixture_tests::open_sheet;
use super::{Call, Engine};
use crate::pcb::embedded::EmbeddedFileType;

fn engine(name: &str) -> (std::path::PathBuf, Engine) {
    let dir = crate::test_ref::scratch(&format!("sch-embed-{name}"));
    let engine = open_sheet(&dir.join("s.kicad_sch"), "dddddddd-0000-4000-8000-0000000000fe", "", "(sheet_instances (path \"/\" (page \"1\")))");
    (dir, engine)
}

fn run(engine: &mut Engine, command: &str, args: serde_json::Value) -> bool {
    engine.apply_batch(&[Call { command: command.to_string(), args }]).is_ok()
}

fn files(engine: &Engine) -> std::collections::BTreeMap<String, crate::pcb::embedded::EmbeddedFile> {
    engine.design().schematic.as_ref().unwrap().embedded_files.clone()
}

#[test]
fn a_file_is_embedded_in_the_schematic_extracted_and_removed_and_each_step_undoes() {
    let (dir, mut engine) = engine("flow");
    let data: Vec<u8> = (0..3000u32).map(|index| (index * 7 % 253) as u8).collect();
    std::fs::write(dir.join("part.PDF"), &data).unwrap();
    assert!(run(&mut engine, "sch.add_embedded_file", json!({ "file": "part.PDF" })));
    assert_eq!(files(&engine)["part.PDF"].file_type, EmbeddedFileType::Datasheet);
    let out = dir.join("out.pdf");
    engine.extract_schematic_embedded_file("part.PDF", &out).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), data);
    assert!(engine.extract_schematic_embedded_file("missing", &out).is_err());

    assert!(run(&mut engine, "sch.remove_embedded_file", json!({ "name": "part.PDF" })));
    assert!(files(&engine).is_empty());
    engine.undo().unwrap();
    assert!(files(&engine).contains_key("part.PDF"), "undo brings the file back");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_embed_fonts_flag_of_the_schematic_is_set_and_undone_and_the_file_keeps_it() {
    let (dir, mut engine) = engine("fonts");
    assert!(!engine.design().schematic.as_ref().unwrap().embedded_fonts);
    assert!(run(&mut engine, "sch.set_embedded_fonts", json!({ "embed": true })));
    assert!(engine.design().schematic.as_ref().unwrap().embedded_fonts);
    engine.undo().unwrap();
    assert!(!engine.design().schematic.as_ref().unwrap().embedded_fonts);
    engine.redo().unwrap();
    engine.save_schematic_copy(&dir.join("copy.kicad_sch")).unwrap();
    let saved = std::fs::read_to_string(dir.join("copy.kicad_sch")).unwrap();
    assert!(saved.contains("(embedded_fonts yes)"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn legacy_sha256_schematic_upgrades_to_kicads_mmh3_digest() {
    let text = "(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"dddddddd-0000-4000-8000-0000000000fe\") (paper \"A4\") (lib_symbols) (sheet_instances (path \"/\" (page \"1\"))) (embedded_fonts no) (embedded_files (file (name \"sha.kicad_wks\") (type worksheet) (data |KLUv/SDtTQQA8kcaGIDLAwBiogoFsUFMFCJNEHJ/tI5rJHMpFsopt9T/SjD1kcMt5EX9sHKJb7Ti\nBH5wIT/9aeqKEx6vjvw+1N9SUkzzfeEbWGS2vs+OCsOWrS9t0z5aUm5g5gCAwKLVr22nJXWTJ05Z\neNICCyAQIoF8eJTajUPCXqolYFHFD/FgziWduMYHggI=|) (checksum \"5461e2865dde077176852a4d6c1233db19de8539b47df9e1b3f4dae4360febf7\"))))\n";
    let screen = crate::sch::parse_schematic(text).unwrap();
    assert_eq!(screen.embedded_files["sha.kicad_wks"].data_hash, "0D054F65E3E0563620A9E16BBBB777DD");
}
