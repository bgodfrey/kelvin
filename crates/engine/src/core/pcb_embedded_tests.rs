use serde_json::json;

use super::{Call, DocId, Engine};
use crate::pcb::embedded::EmbeddedFileType;

fn engine(name: &str) -> (std::path::PathBuf, Engine) {
    let dir = crate::test_ref::scratch(&format!("board-embed-{name}"));
    std::fs::write(
        dir.join("b.kicad_pcb"),
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6) (legacy_teardrops no)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0)))\n",
    )
    .unwrap();
    let engine = Engine::open(&dir.join("b.kicad_pcb")).unwrap();
    (dir, engine)
}

fn run(engine: &mut Engine, command: &str, args: serde_json::Value) -> bool {
    engine.apply_batch(&[Call { command: command.to_string(), args }]).is_ok()
}

#[test]
fn a_file_is_embedded_under_its_name_and_type_then_extracted_and_removed() {
    let (dir, mut engine) = engine("flow");
    let data: Vec<u8> = (0..3000u32).map(|index| (index * 13 % 251) as u8).collect();
    std::fs::write(dir.join("sheet.PDF"), &data).unwrap();
    std::fs::write(dir.join("notes.txt"), b"first").unwrap();
    assert!(run(&mut engine, "board.add_embedded_file", json!({ "file": "sheet.PDF" })));
    assert!(run(&mut engine, "board.add_embedded_file", json!({ "file": "notes.txt" })));
    let files = &engine.design().pcb().embedded_files;
    assert_eq!(files["sheet.PDF"].file_type, EmbeddedFileType::Datasheet);
    assert_eq!(files["notes.txt"].file_type, EmbeddedFileType::Other);

    std::fs::write(dir.join("notes.txt"), b"second").unwrap();
    run(&mut engine, "board.add_embedded_file", json!({ "file": "notes.txt" }));
    let out = dir.join("out.pdf");
    engine.extract_board_embedded_file("sheet.PDF", &out).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), data);
    engine.extract_board_embedded_file("notes.txt", &dir.join("n.txt")).unwrap();
    assert_eq!(std::fs::read(dir.join("n.txt")).unwrap(), b"first", "a file of the same name stays");
    assert!(engine.extract_board_embedded_file("none", &dir.join("x")).is_err());
    assert!(!run(&mut engine, "board.add_embedded_file", json!({ "file": "missing.bin" })));

    assert!(run(&mut engine, "board.remove_embedded_file", json!({ "name": "sheet.PDF" })));
    assert_eq!(engine.design().pcb().embedded_files.keys().collect::<Vec<_>>(), ["notes.txt"]);
    let text = engine.design().render(DocId::Board);
    assert!(text.contains("(embedded_files") && text.contains("notes.txt") && !text.contains("sheet.PDF"));
    engine.undo();
    assert_eq!(engine.design().pcb().embedded_files.len(), 2);
}

#[test]
fn the_embed_fonts_flag_of_the_board_is_set_written_and_undone() {
    let (dir, mut engine) = engine("fonts");
    assert!(!engine.design().pcb().embedded_fonts);
    assert!(run(&mut engine, "board.set_embedded_fonts", json!({ "embed": true })));
    assert!(engine.design().pcb().embedded_fonts);
    assert!(engine.design().render(DocId::Board).contains("(embedded_fonts yes)"));
    engine.undo().unwrap();
    assert!(!engine.design().pcb().embedded_fonts);
    let _ = std::fs::remove_dir_all(&dir);
}

const EMPTY_WORKSHEET_DATA: &str = "(data |KLUv/SDtTQQA8kcaGIDLAwBiogoFsUFMFCJNEHJ/tI5rJHMpFsopt9T/SjD1kcMt5EX9sHKJb7Ti\nBH5wIT/9aeqKEx6vjvw+1N9SUkzzfeEbWGS2vs+OCsOWrS9t0z5aUm5g5gCAwKLVr22nJXWTJ05Z\neNICCyAQIoF8eJTajUPCXqolYFHFD/FgziWduMYHggI=|)";
const EMPTY_WORKSHEET_SHA256: &str = "5461e2865dde077176852a4d6c1233db19de8539b47df9e1b3f4dae4360febf7";
const EMPTY_WORKSHEET_MMH3_BY_KICAD: &str = "0D054F65E3E0563620A9E16BBBB777DD";

#[test]
fn legacy_sha256_board_upgrades_only_verified_embedded_files() {
    let wrong_sha256 = format!("0{}", &EMPTY_WORKSHEET_SHA256[1..]);
    let file = |name: &str, data: &str, checksum: &str| format!("(file (name \"{name}\") (type worksheet) {data} (checksum \"{checksum}\"))");
    let text = format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6) (legacy_teardrops no)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0)) (embedded_files {} {} {} {}))\n",
        file("sha.kicad_wks", EMPTY_WORKSHEET_DATA, EMPTY_WORKSHEET_SHA256),
        file("wrong.kicad_wks", EMPTY_WORKSHEET_DATA, &wrong_sha256),
        file("mmh3.kicad_wks", EMPTY_WORKSHEET_DATA, EMPTY_WORKSHEET_MMH3_BY_KICAD),
        file("broken.kicad_wks", "(data |AAAA|)", EMPTY_WORKSHEET_SHA256),
    );
    let board = crate::pcb::parse_board(&text).unwrap();
    let hash = |name: &str| board.embedded_files[name].data_hash.clone();
    assert_eq!(hash("sha.kicad_wks"), EMPTY_WORKSHEET_MMH3_BY_KICAD);
    assert_eq!(hash("mmh3.kicad_wks"), EMPTY_WORKSHEET_MMH3_BY_KICAD);
    assert_eq!(hash("wrong.kicad_wks"), wrong_sha256);
    assert_eq!(hash("broken.kicad_wks"), EMPTY_WORKSHEET_SHA256);
    assert_eq!(board.embedded_files["broken.kicad_wks"].compressed_encoded_data, "AAAA");
    let written = crate::pcb::write_board(&board);
    assert_eq!(written.matches(&format!("(checksum \"{EMPTY_WORKSHEET_MMH3_BY_KICAD}\")")).count(), 2);
}
