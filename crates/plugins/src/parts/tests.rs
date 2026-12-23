
use serde_json::json;

use super::*;
use crate::Mode;
use crate::tests::{BOARD, error, go, value};

fn project(name: &str) -> Engine {
    let folder = crate::testing::scratch(name);
    std::fs::write(folder.join("t.kicad_pro"), "{}").unwrap();
    std::fs::write(folder.join("t.kicad_pcb"), BOARD).unwrap();
    Engine::open(&folder.join("t.kicad_pcb")).unwrap()
}

const CONNECTOR: &str = "{type:'connector', rows:1, columns:2, pitch:2.54, body:[5,3], pad:[1.7,1.7], drill:1}";

#[test]
fn a_dry_create_shows_the_planned_part_and_writes_nothing() {
    let folder = crate::testing::scratch("part-preview");
    std::fs::write(folder.join("t.kicad_pro"), "{}").unwrap();
    std::fs::write(folder.join("t.kicad_pcb"), BOARD).unwrap();
    let mut engine = Engine::open(&folder.join("t.kicad_pcb")).unwrap();
    let mut spec: Value = serde_json::from_str(include_str!("../../../engine/src/parts/create/example.json")).unwrap();
    let mut run = |spec: &Value, dry: bool| {
        let mut written = Outputs::default();
        let reach = Reach { external: false, dry, reads: Vec::new() };
        create(&mut engine, &reach, &mut written, CreateArgs { spec: spec.clone(), replace: true, checked: false, picture: None, brief: false }).unwrap();
        written
    };

    let fresh = run(&spec, true);
    assert!(fresh.asked_to_show && fresh.picture.is_some());
    assert!(fresh.files.is_empty() && !folder.join("libs").exists() && !folder.join("sym-lib-table").exists());

    let first = run(&spec, false).picture;
    assert_eq!(fresh.picture, first);

    spec["pins"][2]["name"] = json!("OUTPUT_OF_THE_TIMER");
    let library = PartLibrary::open(&folder).unwrap();
    let kept = std::fs::read(library.symbol_file()).unwrap();
    let preview = run(&spec, true).picture;
    assert_eq!(std::fs::read(library.symbol_file()).unwrap(), kept);
    assert_ne!(preview, first);
    assert_eq!(preview, run(&spec, false).picture);
    let mut written = Outputs::default();
    let reach = Reach { external: false, dry: true, reads: Vec::new() };
    let result = create(&mut engine, &reach, &mut written, CreateArgs { spec, replace: true, checked: false, picture: Some(false), brief: false }).unwrap();
    assert_eq!(result["verification"]["pins"], 8);
    assert!(written.picture.is_none() && written.files.is_empty());
}

#[test]
fn a_library_the_project_does_not_register_is_refused_with_the_deliberate_route_and_nothing_is_written() {
    let mut engine = project("fresh-project");
    let folder = engine.design().dir.clone();
    let source = format!("return kelvin.lib.create({{library: 'Local', name: 'X', package: {CONNECTOR}, pin_type: 'passive', pins: ['A', 'B']}})");
    let text = error(go(&mut engine, &source, Mode::Apply));
    assert!(text.contains("does not register a library named \"Local\", so nothing was created"), "{text}");
    assert!(text.contains("repeat the call with register:true and without library"), "{text}");
    assert!(!folder.join("libs").exists() && !folder.join("sym-lib-table").exists() && !folder.join("fp-lib-table").exists());
    let made = value(go(&mut engine, &format!("return kelvin.lib.create({{register: true, name: 'X', package: {CONNECTOR}, pin_type: 'passive', pins: ['A', 'B']}}).symbol_id"), Mode::Apply));
    assert_eq!(made, "kelvin-parts:X");
    assert!(folder.join("sym-lib-table").is_file() && folder.join("fp-lib-table").is_file());
}
