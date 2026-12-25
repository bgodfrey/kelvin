use serde_json::json;

use super::sheet_fixture_tests::write_sheet;
use super::{Call, Engine};

const ROOT: &str = "eeeeeeee-0000-4000-8000-0000000000ff";

fn apply(engine: &mut Engine, command: &str, args: serde_json::Value) {
    engine.apply_batch(&[Call { command: command.to_string(), args }]).unwrap_or_else(|error| panic!("{command}: {error:?}"));
}

#[test]
fn the_drawing_sheet_file_is_a_project_setting_that_loads_refuses_a_bad_file_and_undoes() {
    let dir = crate::test_ref::scratch("page-sheet");
    write_sheet(&dir.join("t.kicad_sch"), ROOT, "", "");
    std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
    std::fs::write(dir.join("own.kicad_wks"), crate::project::drawing_sheet::EMPTY_DRAWING_SHEET).unwrap();
    let mut engine = Engine::open(&dir.join("t.kicad_sch")).unwrap();
    assert_eq!(engine.project.as_ref().unwrap().schematic_drawing_sheet_file, None);
    let bad = Call { command: "schematic.set_page_settings".to_string(), args: json!({ "drawing_sheet": "missing.kicad_wks" }) };
    assert!(engine.apply_batch(&[bad]).is_err(), "a file that does not load is refused");
    apply(&mut engine, "schematic.set_page_settings", json!({ "drawing_sheet": "own.kicad_wks" }));
    let project = engine.project.as_ref().unwrap();
    assert_eq!(project.schematic_drawing_sheet_file, Some(dir.join("own.kicad_wks")));
    assert_eq!(project.file.schematic_drawing_sheet_file(), "own.kicad_wks");
    assert_eq!(engine.design().drawing_sheet.items.len(), 1, "the sheet of the file is the empty one");
    engine.undo().unwrap();
    assert_eq!(engine.project.as_ref().unwrap().schematic_drawing_sheet_file, None);
    assert!(engine.design().drawing_sheet.items.len() > 1, "the default sheet returns with the undo");
    let _ = std::fs::remove_dir_all(&dir);
}
