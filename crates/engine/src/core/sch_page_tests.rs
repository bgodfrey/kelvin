use crate::drawing_sheet::PageSizeType;
use serde_json::json;


use super::sheet_fixture_tests::{open_sheet, write_sheet};
use super::{Call, Engine};

const ROOT: &str = "eeeeeeee-0000-4000-8000-0000000000ff";

fn engine(name: &str) -> Engine {
    let dir = crate::test_ref::scratch(&format!("page-{name}"));
    open_sheet(&dir.join("t.kicad_sch"), ROOT, "", "")
}

fn apply(engine: &mut Engine, command: &str, args: serde_json::Value) {
    engine.apply_batch(&[Call { command: command.to_string(), args }]).unwrap_or_else(|error| panic!("{command}: {error:?}"));
}

#[test]
fn page_settings_and_the_root_page_number_change_and_undo_as_one_step_each() {
    let mut engine = engine("settings");
    let before = engine.design().schematic().hierarchy[0].page_number.clone();
    apply(&mut engine, "schematic.set_page_settings", json!({ "paper": "A3", "portrait": true, "title": "Filter", "comment2": "checked" }));
    let settings = engine.design().screen_settings(0);
    assert_eq!((settings.page.page_type, settings.page.portrait), (PageSizeType::A3, true));
    assert_eq!((settings.title_block.title.as_str(), settings.title_block.comments[1].as_str()), ("Filter", "checked"));
    apply(&mut engine, "sheet.set_page_number", json!({ "page": "7" }));
    assert_eq!(engine.design().schematic().hierarchy[0].page_number, "7");
    engine.undo().unwrap();
    assert_eq!(engine.design().schematic().hierarchy[0].page_number, before);
    engine.undo().unwrap();
    let settings = engine.design().screen_settings(0);
    assert_eq!((settings.page.page_type, settings.title_block.title.as_str()), (PageSizeType::A4, ""));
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
