use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::project::project_file::ProjectFile;

use super::project::project_op;

#[test]
fn the_net_classes_and_design_rules_of_an_eagle_board_reach_the_project_file() {
    let reference = std::env::var("KELVIN_REF").expect("KELVIN_REF is set in .cargo/config.toml");
    let source = PathBuf::from(reference).join("kicad/qa/data/pcbnew/plugins/eagle/Adafruit-AHT20-PCB/Adafruit AHT20 Temperature & Humidity.brd");
    let directory = crate::test_ref::scratch("project-settings");
    let project = directory.join("imported.kicad_pro");
    let args = json!({ "format": "eagle", "input": source, "path": project, "create_folder": false });
    project_op("project.import", &args).expect("the project import works");

    let file = ProjectFile::parse(&fs::read_to_string(&project).expect("the project is written")).expect("the project parses");
    let settings = file.net_settings();
    let names: Vec<&str> = settings.classes.iter().map(|class| class.name.as_str()).collect();
    assert_eq!(names, ["Default", "highpower", "lowpower"]);
    let default = &settings.classes[0];
    assert_eq!((default.priority, default.clearance, default.track_width, default.via_diameter, default.via_drill), (Some(i64::from(i32::MAX)), Some(0.2), Some(0.2), Some(0.6), Some(0.3)));
    let highpower = &settings.classes[1];
    assert_eq!((highpower.via_diameter, highpower.via_drill, highpower.clearance), (Some(0.889), Some(0.4826), Some(0.2)));
    assert_eq!(settings.netclass_patterns.iter().map(|p| (p.pattern.as_str(), p.netclass.as_str())).collect::<Vec<_>>(), [("VCC", "highpower")]);
    assert_eq!(file.get("board.design_settings.rules.min_clearance"), Some(&json!(0.2032)));
    let _ = fs::remove_dir_all(&directory);
}

fn private_directory(name: &str) -> PathBuf {
    let directory = crate::test_ref::scratch(&format!("project-boards-{name}"));
    directory
}

fn reference(relative: &str) -> PathBuf {
    Path::new(&std::env::var("KELVIN_REF").expect("KELVIN_REF is set in .cargo/config.toml")).join("kicad/qa/data").join(relative)
}

#[test]
fn a_board_of_another_tool_replaces_the_board_of_an_existing_project_and_hands_its_settings_to_the_project() {
    let directory = private_directory("replace");
    let project = directory.join("target.kicad_pro");
    fs::write(&project, "{}\n").expect("the project is written");
    fs::write(directory.join("target.kicad_pcb"), "(kicad_pcb (version 20240108))\n").expect("the old board is written");

    let cadstar = reference("pcbnew/plugins/cadstar/route_offset/minimal_route_offset_curved_track.cpa");
    let result = project_op("project.import_board", &json!({ "project": project, "input": cadstar })).expect("the CADSTAR board imports");
    assert_eq!(result["format"], "CADSTAR PCB Archive");
    assert_eq!(PathBuf::from(result["board"].as_str().expect("the result names the board")), project.with_extension("kicad_pcb"));
    let board = fs::read_to_string(project.with_extension("kicad_pcb")).expect("the board is written");
    assert!(board.contains("(footprint") || board.contains("(segment") || board.contains("(gr_"), "the old board is replaced");
    let file = ProjectFile::parse(&fs::read_to_string(&project).expect("the project is read")).expect("the project parses");
    let names: Vec<String> = file.net_settings().classes.into_iter().map(|class| class.name).collect();
    assert_eq!(names, ["Default", "Route code: Signal"]);

    let pads = reference("pcbnew/plugins/pads/issue23297.asc");
    let result = project_op("project.import_board", &json!({ "project": project, "input": pads })).expect("the PADS board imports");
    assert_eq!(result["format"], "PADS");
    assert_ne!(fs::read_to_string(project.with_extension("kicad_pcb")).unwrap(), board);

    let kicad = project_op("project.import_board", &json!({ "project": project, "input": project.with_extension("kicad_pcb") })).expect("a KiCad board has a loader, as in the reference tool");
    assert_eq!(kicad["format"], "KiCad");
    let _ = fs::remove_dir_all(&directory);
}

fn imported(format: &str, tag: &str, relative: &str, sch_id: &str) -> (PathBuf, PathBuf, serde_json::Value) {
    let directory = private_directory(tag);
    let source = directory.join(Path::new(relative).file_name().expect("the sample has a file name"));
    fs::copy(reference(relative), &source).expect("the sample is copied");
    let project = directory.join("target/imported.kicad_pro");
    fs::create_dir_all(project.parent().unwrap()).expect("the target folder is created");
    let result = project_op("project.import", &json!({ "format": format, "input": source, "path": project, "create_folder": false, "sch_id": sch_id })).expect("the project import works");
    (directory, project, result)
}

#[test]
fn an_easyeda_board_a_geda_board_and_an_easyeda_pro_project_import_their_board_through_the_project_command() {
    let (directory, project, result) = imported("easyeda", "easyeda-board", "pcbnew/plugins/easyeda/PCB_USBMETER-PD QC修改版_2023-09-02.json", "");
    assert!(project.with_extension("kicad_pcb").is_file(), "{result}");
    assert!(result["schematics"].is_null(), "a board file has no schematic: {result}");
    assert!(result["footprints_saved_to_cache"].as_u64().unwrap_or(0) > 0, "the footprints of the board go to the cache: {result}");
    let _ = fs::remove_dir_all(&directory);

    let (directory, project, result) = imported("easyeda", "easyeda-sch", "pcbnew/plugins/easyeda/SCH_ESP32-PICO-D4 smart watch_2023-09-02.json", "");
    assert!(!project.with_extension("kicad_pcb").exists(), "a schematic file has no board: {result}");
    assert!(result["board"].is_null(), "{result}");
    let _ = fs::remove_dir_all(&directory);

    let (directory, project, result) = imported("geda", "geda-board", "pcbnew/io/geda/minimal_test.pcb", "");
    assert!(project.with_extension("kicad_pcb").is_file(), "{result}");
    let _ = fs::remove_dir_all(&directory);

    let (directory, project, result) = imported("easyedapro", "easyedapro", "pcbnew/plugins/easyedapro/ProProject_Scanning Tunneling Microscope OpenSTM_2023-09-02.zip", "5f1c1aeb5cb54df2af66023ebba1da4c");
    assert!(project.with_extension("kicad_pcb").is_file(), "{result}");
    assert!(!result["schematics"].is_null(), "{result}");
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn a_loaded_board_without_a_copper_edge_clearance_gets_the_half_of_its_widest_edge_line() {
    use crate::pcb::board::Board;
    use crate::pcb::item::Drawing;
    use crate::pcb::layer::EDGE_CUTS;
    use crate::pcb::shape::{Shape, ShapeType};

    let directory = private_directory("edge-clearance");
    let project = directory.join("p.kicad_pro");
    fs::write(&project, "{}\n").expect("the project is written");
    let mut board = Board::default();
    board.legacy.design_settings_loaded = true;
    for width in [100_000, 250_000] {
        let mut shape = Shape::new(ShapeType::Segment);
        shape.layer = EDGE_CUTS;
        shape.base.stroke.width = width;
        board.drawings.push(Drawing::Shape(shape));
    }
    super::project_import_settings::store_loaded_settings(&project, &mut board).expect("the settings are stored");
    let read = |project: &Path| ProjectFile::parse(&fs::read_to_string(project).expect("the project is read")).expect("the project parses");
    assert_eq!(read(&project).get("board.design_settings.rules.min_copper_edge_clearance"), Some(&json!(0.125)));

    board.legacy.copper_edge_clearance = Some(500_000);
    super::project_import_settings::store_loaded_settings(&project, &mut board).expect("the settings are stored");
    assert_eq!(read(&project).get("board.design_settings.rules.min_copper_edge_clearance"), Some(&json!(0.5)), "a loaded clearance is kept");
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn a_geda_project_file_lists_its_schematics_and_names_the_board_of_the_layout_folder() {
    let directory = private_directory("geda-prj");
    let schematics = directory.join("project");
    fs::create_dir_all(&schematics).expect("the schematic folder is created");
    fs::create_dir_all(directory.join("layout")).expect("the layout folder is created");
    for (relative, target) in [("eeschema/io/geda/bezier_test.sch", "project/a.sch"), ("eeschema/io/geda/bus_test.sch", "project/b.sch"), ("pcbnew/io/geda/minimal_test.pcb", "layout/main_board.pcb")] {
        fs::copy(reference(relative), directory.join(target)).expect("the sample is copied");
    }
    let file = schematics.join("design.prj");
    fs::write(&file, "# a comment\n; another\nschematics a.sch ./b.sch missing.sch   # the pages\noutput-name main_board\n").expect("the project file is written");
    let project = directory.join("target/imported.kicad_pro");
    fs::create_dir_all(project.parent().unwrap()).expect("the target folder is created");
    let result = project_op("project.import", &json!({ "format": "geda", "input": file, "path": project, "create_folder": false, "sch_id": "" })).expect("the project import works");
    let files = result["schematics"].as_array().expect("the schematic files are listed");
    assert!(files.len() >= 2, "the second listed page becomes a sub-sheet of the first: {result}");
    assert!(project.with_extension("kicad_sch").is_file(), "{result}");
    assert!(project.with_extension("kicad_pcb").is_file(), "the board of output-name in the layout folder is imported: {result}");

    fs::write(&file, "schematics a.sch\n").expect("the project file is written");
    fs::remove_file(directory.join("layout/main_board.pcb")).expect("the board is removed");
    let other = directory.join("target2/imported.kicad_pro");
    fs::create_dir_all(other.parent().unwrap()).expect("the target folder is created");
    let result = project_op("project.import", &json!({ "format": "geda", "input": file, "path": other, "create_folder": false, "sch_id": "" })).expect("the project import works");
    assert!(result["board"].is_null(), "without a board file nothing is asked and no board is made: {result}");
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn an_easyeda_pro_board_with_teardrops_imports_them_as_filled_unspecified_teardrop_zones() {
    let (directory, project, result) = imported("easyedapro", "easyedapro-teardrops", "pcbnew/plugins/easyedapro/ProProject_Yuzuki Chameleon_2023-09-02.epro", "0e8ed464f1274d2b83c480e6d5501db7");
    let board = project.with_extension("kicad_pcb");
    assert!(board.is_file(), "{result}");
    let text = fs::read_to_string(&board).expect("the board is read");
    assert!(text.contains("(type track_end)"), "the teardrop areas are written with the type of an unspecified teardrop");
    let _ = fs::remove_dir_all(&directory);
}
