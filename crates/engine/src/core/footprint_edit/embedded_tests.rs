use serde_json::json;

use super::super::{Call, Engine};
use super::tests::{R, write_library_project};

fn run(engine: &mut Engine, command: &str, args: serde_json::Value) -> Result<(), String> {
    engine.apply_batch(&[Call { command: command.to_string(), args }]).map(|_| ()).map_err(|error| format!("{error:?}"))
}

#[test]
fn a_file_is_embedded_in_a_library_footprint_extracted_and_removed_and_undo_brings_it_back() {
    let dir = crate::test_ref::scratch("fp-embed");
    write_library_project(&dir, R);
    let file = dir.join("p.kicad_pcb");
    std::fs::write(&file, crate::pcb::write_board(&crate::pcb::board::Board::default())).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    run(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" })).unwrap();
    let document = engine.design().documents().into_iter().map(|doc| engine.design().name(doc)).find(|name| name.contains(":R")).expect("the footprint document is open");

    std::fs::write(dir.join("model.step"), b"step bytes").unwrap();
    run(&mut engine, "footprint.add_embedded_file", json!({ "document": document, "file": "model.step" })).unwrap();
    let names = |engine: &Engine| {
        let doc = engine.design().document(&document).unwrap();
        engine.design().footprint(doc).embedded_files.keys().cloned().collect::<Vec<_>>()
    };
    assert_eq!(names(&engine), ["model.step"]);
    let out = dir.join("out.step");
    engine.extract_footprint_embedded_file(&document, "model.step", &out).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), b"step bytes");
    run(&mut engine, "footprint.remove_embedded_file", json!({ "document": document, "name": "model.step" })).unwrap();
    assert!(names(&engine).is_empty());
    engine.undo().unwrap();
    assert_eq!(names(&engine), ["model.step"]);
    let fonts = |engine: &Engine| engine.design().footprint(engine.design().document(&document).unwrap()).embedded_fonts;
    assert!(!fonts(&engine));
    run(&mut engine, "footprint.set_embedded_fonts", json!({ "document": document, "embed": true })).unwrap();
    assert!(fonts(&engine), "the fonts are embedded");
    engine.undo().unwrap();
    assert!(!fonts(&engine), "undo turns it off");
    let _ = std::fs::remove_dir_all(&dir);
}
