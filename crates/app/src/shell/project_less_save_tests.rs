use std::fs;
use std::path::PathBuf;

use kelvin_engine::core::Engine;
use rune::{Key, KeyEvent, Mods, Tx};

use super::State;
use super::confirm::{self, Reply};
use super::keymap::Action;

fn schematic_without_project(name: &str) -> PathBuf {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../engine/tests/data/bus-alias-v9");
    let dir = crate::test_ref::scratch(&format!("app-no-project-{name}"));
    for file in ["alias.kicad_sch", "sub.kicad_sch"] {
        fs::copy(fixture.join(file), dir.join(file)).unwrap();
    }
    dir
}

fn opened(dir: &std::path::Path) -> State {
    let mut s = State::blank();
    s.engine = Some(Engine::open(&dir.join("alias.kicad_sch")).unwrap());
    s
}

#[test]
fn saving_a_schematic_without_a_project_names_the_bus_aliases_it_drops_before_the_write_and_creates_the_project_by_default() {
    let dir = schematic_without_project("create");
    let mut s = opened(&dir);
    s.run(Action::Save);
    let shown = confirm::shown_texts(&s).expect("the notice is open before the write");
    assert_eq!(shown.title, "Save without a project file?");
    assert!(shown.message.contains("drops 2 bus aliases: ADDR, DATA"), "{}", shown.message);
    assert_eq!(shown.buttons, ["Create project file", "Save without them", "Cancel"]);
    assert!(fs::read_to_string(dir.join("alias.kicad_sch")).unwrap().contains("(bus_alias"), "nothing is written while the notice waits");
    assert!(!dir.join("alias.kicad_pro").exists());

    confirm::on_key(&mut s, &KeyEvent { key: Key::Enter, mods: Mods::default() }, &mut Tx::default());
    assert!(!s.confirm.is_open());
    let project: serde_json::Value = serde_json::from_str(&fs::read_to_string(dir.join("alias.kicad_pro")).unwrap()).unwrap();
    assert_eq!(project["schematic"]["bus_aliases"], serde_json::json!({ "ADDR": ["A0", "A1"], "DATA": ["D0", "D1"] }));
    assert!(!fs::read_to_string(dir.join("alias.kicad_sch")).unwrap().contains("(bus_alias"), "the save wrote the KiCad 10 sheet");
    s.run(Action::Save);
    assert!(!s.confirm.is_open(), "with the project the save asks nothing");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_save_of_the_close_prompt_shows_the_same_notice_and_its_answer_finishes_the_close() {
    let dir = schematic_without_project("close");
    let mut s = opened(&dir);
    s.engine.as_mut().unwrap().mark_unsaved(kelvin_engine::core::DocId::Screen(0));
    s.run(Action::QuitEditor);
    assert_eq!(confirm::shown_texts(&s).expect("the close prompt").buttons, ["Save", "Discard Changes", "Cancel"]);
    confirm::answer(&mut s, Reply::Yes);
    let shown = confirm::shown_texts(&s).expect("the notice follows before any write");
    assert_eq!(shown.title, "Save without a project file?");
    assert!(fs::read_to_string(dir.join("alias.kicad_sch")).unwrap().contains("(bus_alias"), "nothing is written while the notice waits");
    assert!(!s.manager.shown, "the editor stays open while the notice waits");
    confirm::answer(&mut s, Reply::Ok);
    assert!(dir.join("alias.kicad_pro").is_file(), "the default creates the project file");
    assert!(!fs::read_to_string(dir.join("alias.kicad_sch")).unwrap().contains("(bus_alias"), "then the save writes the KiCad 10 sheet");
    assert!(s.manager.shown, "and the close finishes");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cancelling_assignment_save_from_board_keeps_the_file_and_dirty_sheet_until_retry() {
    use kelvin_engine::core::{Call, DocId, sch_cvpcb::read_components};
    use kelvin_engine::sch::cvpcb::{associate::Association, footprints::FootprintList};

    let dir = schematic_without_project("assign");
    let path = dir.join("alias.kicad_sch");
    let before = fs::read(&path).unwrap();
    let mut s = opened(&dir);
    s.ui.view = super::View::Board;
    let sheet = DocId::Screen(0);
    let document = s.engine.as_ref().unwrap().design().name(sheet);
    s.engine_apply(Call {
        command: "symbol.place".into(),
        args: serde_json::json!({ "document": document, "lib_id": "Device:R", "at": [50_000_000, 50_000_000], "annotate": true }),
    }).unwrap();
    s.open_footprint_assignment_with(FootprintList::default());
    let footprint = "Resistor_SMD:R_0805_2012Metric";
    s.assign.as_mut().unwrap().model.associate_footprint(&Association::new(0, footprint), true, true).unwrap();

    assert!(super::on_key(&mut s, &KeyEvent { key: Key::Command('s'), mods: Mods::default() }, &mut Tx::default()));
    assert_eq!(confirm::shown_texts(&s).unwrap().title, "Save without a project file?");
    confirm::answer(&mut s, Reply::Cancel);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(!dir.join("alias.kicad_pro").exists());
    let engine = s.engine.as_ref().unwrap();
    assert!(engine.modified().contains(&sheet));
    assert_eq!(read_components(engine).unwrap().components[0].fpid.format(), footprint);
    assert_eq!(s.assign.as_ref().unwrap().message.as_deref(), Some("The footprint assignments are in the schematic."));
    assert_eq!(s.ui.feedback.saved_at, None);

    assert!(s.fp_save(true));
    confirm::answer(&mut s, Reply::Ok);
    assert_eq!(s.ui.feedback.saved_at, Some(s.ui.now));
    assert!(!s.engine.as_ref().unwrap().modified().contains(&sheet));
    assert_eq!(read_components(&Engine::open(&path).unwrap()).unwrap().components[0].fpid.format(), footprint);
    s.finish_autosave_for_test();
    kelvin_engine::fs_retry::remove_dir_all(&dir).unwrap();
}
