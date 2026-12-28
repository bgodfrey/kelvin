use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::import::altium::designer::footprint_enumerate;
use crate::import::common::wx_log::WxLog;
use crate::project::library_table::{LibraryTable, LibraryTableType};

use super::project::project_op;
use super::project_import_board::SourceLibraries;
use super::project_import_libs::{add_local_libraries, source_library_nicknames};
use crate::project::platform::LocalTime;
use crate::project::zip::ZipWriter;

fn corpus(relative: &str) -> PathBuf {
    PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set in .cargo/config.toml")).join("kicad/qa/data/pcbnew/plugins/altium").join(relative)
}

fn private_dir(name: &str) -> PathBuf {
    let directory = crate::test_ref::scratch(&format!("altium-project-{name}"));
    directory
}

fn import(input: &Path, project: &Path) -> Value {
    let args = json!({ "format": "altium", "input": input, "path": project, "create_folder": false });
    project_op("project.import", &args).expect("the project import works")
}

fn table(dir: &Path, kind: LibraryTableType) -> LibraryTable {
    let file = dir.join(if kind == LibraryTableType::Symbol { "sym-lib-table" } else { "fp-lib-table" });
    LibraryTable::read(&file, kind).expect("the library table is read")
}

fn board_footprint_names(board: &str) -> BTreeSet<String> {
    board.lines().filter_map(|line| line.strip_prefix("\t(footprint \"")).filter_map(|rest| rest.split('"').next()).filter(|name| !name.is_empty()).map(str::to_string).collect()
}

#[test]
fn an_altium_project_or_its_zip_imports_the_board() {
    let cases: &[(&str, fn())] = &[
        ("a_project_imports_its_board_and_caches_the_footprints_of_the_board", || {
        let source = private_dir("source").join("eDP");
        crate::test_ref::copy_dir(&corpus("eDP_adapter_dvt1_source"), &source);
        let target = private_dir("target");
        let project = target.join("imported.kicad_pro");
        let result = import(&source.join("eDP_adapter_dvt1.PrjPcb"), &project);

        let board = fs::read_to_string(target.join("imported.kicad_pcb")).expect("the board is written");
        let names = board_footprint_names(&board);
        assert!(!names.is_empty());
        assert!(names.iter().all(|name| name.starts_with("imported-import-fps:")), "{names:?}");
        let saved = fs::read_dir(target.join("imported-import-fps.pretty")).expect("the cache library exists").count();
        assert_eq!(saved, names.len());
        assert_eq!(result["footprints_saved_to_cache"], saved);
        assert_eq!(result["footprints_linked_to_source"], 0);
        assert_eq!(result["footprints_unresolved"], 0);
        let row = table(&target, LibraryTableType::Footprint).row("imported-import-fps").cloned().expect("the cache has a row");
        assert!(row.options_map().contains_key("kicad_import_cache"));
        assert_eq!(row.uri, "${KIPRJMOD}/imported-import-fps.pretty");
        assert_eq!(result["schematics"].as_array().expect("schematic files").len(), 2);
    }),
        ("a_project_zip_imports_its_schematic_and_board_and_refuses_a_zip_without_a_project", || {
        let source = corpus("eDP_adapter_dvt1_source");
        let mut zip = ZipWriter::new(Vec::new());
        add_folder_to_zip(&mut zip, &source, &source);
        let archive = private_dir("zip-source").join("eDP_adapter_dvt1.zip");
        fs::write(&archive, zip.finish().expect("the archive finishes")).expect("the archive is written");
        let target = private_dir("zip-target");
        let result = import(&archive, &target.join("imported.kicad_pro"));
        let board = fs::read_to_string(target.join("imported.kicad_pcb")).expect("the board is written");
        assert!(!board_footprint_names(&board).is_empty());
        assert_eq!(result["schematics"].as_array().expect("schematic files").len(), 2);
        assert_eq!(result["footprints_unresolved"], 0);
        let empty_archive = private_dir("zip-empty").join("empty.zip");
        let mut zip = ZipWriter::new(Vec::new());
        zip.add("notes.txt", LocalTime::now(), b"no project").expect("the entry enters the archive");
        fs::write(&empty_archive, zip.finish().expect("the empty archive finishes")).expect("the empty archive is written");
        let project = private_dir("zip-empty-target").join("imported.kicad_pro");
        let refused = project_op("project.import", &json!({ "format": "altium", "input": empty_archive, "path": project, "create_folder": false })).expect_err("a zip without a PrjPcb is refused");
        assert!(refused.to_string().contains("no Altium project file (.PrjPcb)"), "{refused}");
    }),
        ("a_project_with_a_text_sheet_imports_what_the_sheet_holds", || {
        let source = private_dir("text-source").join("eDP");
        crate::test_ref::copy_dir(&corpus("eDP_adapter_dvt1_source"), &source);
        fs::write(source.join("power.SchDoc"), "|HEADER=Protel for Windows - Schematic Capture Ascii File Version 5.0\r\n|RECORD=31|SHEETSTYLE=5\r\n|RECORD=25|OWNERPARTID=-1|LOCATION.X=100|LOCATION.Y=100|TEXT=FROM_TEXT_SHEET\r\n").expect("the text sheet is written");
        let target = private_dir("text-target");
        let result = import(&source.join("eDP_adapter_dvt1.PrjPcb"), &target.join("imported.kicad_pro"));
        let sheets: String = result["schematics"].as_array().expect("schematic files").iter().map(|file| fs::read_to_string(file.as_str().expect("a path")).expect("the schematic is read")).collect();
        assert!(sheets.contains("FROM_TEXT_SHEET"), "the label of the text sheet is missing");
    }),
        ("libraries_beside_the_project_folder_in_a_zip_are_copied_and_no_temporary_path_is_written", || {
        let source = corpus("eDP_adapter_dvt1_source");
        let mut zip = ZipWriter::new(Vec::new());
        for entry in fs::read_dir(&source).expect("the source folder reads") {
            let path = entry.expect("the source entry reads").path();
            let name = path.file_name().expect("a name").to_string_lossy().into_owned();
            let mut bytes = fs::read(&path).expect("the file reads");
            if name.ends_with(".PrjPcb") {
                bytes.extend_from_slice(b"\r\n[Document90]\r\nDocumentPath=..\\One\\Parts.PcbLib\r\n[Document91]\r\nDocumentPath=..\\Two\\Parts.PcbLib\r\n");
            }
            zip.add(&format!("Project/{name}"), LocalTime::now(), &bytes).expect("the entry enters the archive");
        }
        let libraries = [("One", "pcblib/Tracks.v6.PcbLib"), ("Two", "pcblib/Espressif ESP32-WROOM-32.PcbLib")];
        for (folder, library) in libraries {
            zip.add(&format!("{folder}/Parts.PcbLib"), LocalTime::now(), &fs::read(corpus(library)).expect("the library reads")).expect("the library enters the archive");
        }
        let archive = private_dir("zip-libs-source").join("libs.zip");
        fs::write(&archive, zip.finish().expect("the archive finishes")).expect("the archive is written");
        let target = private_dir("zip-libs-target");
        import(&archive, &target.join("imported.kicad_pro"));
        let rows = table(&target, LibraryTableType::Footprint).rows;
        for ((_, library), (nickname, file)) in libraries.into_iter().zip([("Parts", "Parts.PcbLib"), ("Parts_2", "Parts_2.PcbLib")]) {
            assert_eq!(fs::read(target.join(file)).expect("the library is copied"), fs::read(corpus(library)).expect("the library reads"), "{file}");
            assert!(rows.iter().any(|row| row.nickname == nickname && row.uri == format!("${{KIPRJMOD}}/{file}")), "{rows:?}");
        }
        for entry in fs::read_dir(&target).expect("the target reads") {
            let path = entry.expect("the entry reads").path();
            if path.is_file() {
                assert!(!String::from_utf8_lossy(&fs::read(&path).expect("the file reads")).contains("kelvin-lceda-"), "{}", path.display());
            }
        }
    }),
        ("the_fill_copper_of_an_ascii_board_is_imported_and_its_unread_records_are_named", || {
        let source = private_dir("ascii-source").join("fill.PcbDoc");
        fs::write(&source, "|RECORD=Board|KIND=Protel_Advanced_PCB\r\n|RECORD=Fill|LAYER=TOP|X1=100mil|Y1=100mil|X2=500mil|Y2=300mil\r\n|RECORD=Track|LAYER=TOP|X1=100mil|Y1=600mil|X2=oops|Y2=600mil|WIDTH=10mil\r\n|RECORD=Dimension|LAYER=TOP\r\n").expect("the board is written");
        let mut log = WxLog::default();
        let board = crate::import::altium::designer::load_board_for_job(&source, &mut log).expect("the board loads");
        assert!(board.drawings.iter().any(|drawing| matches!(drawing, crate::pcb::item::Drawing::Shape(shape) if shape.layer == crate::pcb::layer::F_CU)));
        assert!(log.lines.iter().any(|line| line.contains("1 Dimension records of the ASCII PcbDoc are not read")), "{:?}", log.lines);
        assert!(log.lines.iter().any(|line| line.contains("X2=\"oops\" is not a length")), "{:?}", log.lines);
    }),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn the_schematic_footprint_fields_of_an_altium_project_point_to_the_cache() {
    let source = private_dir("fields-source").join("eDP");
    crate::test_ref::copy_dir(&corpus("eDP_adapter_dvt1_source"), &source);
    let target = private_dir("fields-target");
    let result = import(&source.join("eDP_adapter_dvt1.PrjPcb"), &target.join("imported.kicad_pro"));
    let relinked = result["footprint_assignments_relinked"].as_u64().expect("a count");
    let mut assigned = 0;
    for file in result["schematics"].as_array().expect("schematic files") {
        let text = fs::read_to_string(file.as_str().expect("a path")).expect("the schematic is read");
        for line in text.lines().filter(|line| line.contains("(property \"Footprint\"")) {
            let value = line.split('"').nth(3).unwrap_or_default();
            if !value.is_empty() {
                assigned += 1;
                assert!(value.starts_with("imported-import-fps:"), "{value}");
            }
        }
    }
    assert_eq!(assigned, relinked);
    let message = format!("Re-linked {relinked} imported footprint assignment(s) to library 'imported-import-fps'.");
    let logged = result["log"].as_array().expect("the log").iter().any(|line| line.as_str().is_some_and(|line| line.contains(&message)));
    assert_eq!(logged, relinked > 0);
}

#[test]
fn a_library_under_the_source_project_is_copied_and_one_outside_keeps_its_path() {
    let source = private_dir("libs-source");
    fs::create_dir_all(source.join("lib")).expect("the library folder is created");
    let inside = source.join("lib").join("Inside.PcbLib");
    fs::copy(corpus("pcblib/Tracks.v6.PcbLib"), &inside).expect("the library is copied");
    let outside = private_dir("libs-outside").join("Outside.PcbLib");
    fs::copy(corpus("pcblib/Tracks.v6.PcbLib"), &outside).expect("the library is copied");
    let missing = source.join("Missing.PcbLib");
    let target = private_dir("libs-target");
    let names: BTreeSet<String> = [&inside, &outside, &missing].iter().map(|path| path.display().to_string()).collect();
    let mut log = WxLog::default();
    add_local_libraries(LibraryTableType::Footprint, &names, &source, &target, None, &mut log).expect("the libraries are added");

    assert!(target.join("Inside.PcbLib").is_file());
    assert!(!target.join("Outside.PcbLib").exists());
    assert!(!target.join("Missing.PcbLib").exists());
    let rows = table(&target, LibraryTableType::Footprint).rows;
    let find = |nickname: &str| rows.iter().find(|row| row.nickname == nickname).cloned();
    let inside_row = find("Inside").expect("the library under the project has a row");
    assert_eq!((inside_row.uri.as_str(), inside_row.library_type.as_str()), ("${KIPRJMOD}/Inside.PcbLib", "Altium Designer"));
    let slashed = |text: String| text.replace('\\', "/");
    assert_eq!(slashed(find("Outside").expect("the outside library has a row").uri), slashed(outside.display().to_string()));
    assert!(find("Missing").is_none());
    let mut nicknames = source_library_nicknames(&names);
    nicknames.sort();
    assert_eq!(nicknames, vec!["Inside".to_string(), "Missing".to_string(), "Outside".to_string()]);
    add_local_libraries(LibraryTableType::Footprint, &names, &source, &target, None, &mut log).expect("the second call works");
    assert_eq!(table(&target, LibraryTableType::Footprint).rows.len(), 2);
}

#[test]
fn a_footprint_that_one_source_library_holds_resolves_to_that_library() {
    let target = private_dir("resolve");
    fs::copy(corpus("pcblib/Tracks.v6.PcbLib"), target.join("Tracks.PcbLib")).expect("the library is copied");
    fs::copy(corpus("pcblib/Espressif ESP32-WROOM-32.PcbLib"), target.join("Espressif.PcbLib")).expect("the library is copied");
    let tracks = footprint_enumerate(&target.join("Tracks.PcbLib")).expect("the library lists its footprints");
    let espressif = footprint_enumerate(&target.join("Espressif.PcbLib")).expect("the library lists its footprints");
    assert!(!tracks.is_empty() && !espressif.is_empty());
    let set: BTreeSet<String> = ["Tracks.PcbLib", "Espressif.PcbLib"].iter().map(|name| target.join(name).display().to_string()).collect();
    add_local_libraries(LibraryTableType::Footprint, &set, &target, &target, None, &mut WxLog::default()).expect("the libraries are added");
    let mut sources = SourceLibraries::new(&target, table(&target, LibraryTableType::Footprint));
    let libraries = vec!["Tracks".to_string(), "Espressif".to_string()];
    for name in tracks.iter().filter(|name| !espressif.contains(name)) {
        assert_eq!(sources.resolve_source("", &libraries, name).as_deref(), Some("Tracks"));
        assert_eq!(sources.resolve_source("Espressif", &libraries, name).as_deref(), Some("Tracks"));
    }
    for name in espressif.iter().filter(|name| !tracks.contains(name)) {
        assert_eq!(sources.resolve_source("", &libraries, name).as_deref(), Some("Espressif"));
    }
    for name in tracks.iter().filter(|name| espressif.contains(name)) {
        assert_eq!(sources.resolve_source("", &libraries, name), None);
    }
    assert_eq!(sources.resolve_source("", &libraries, "no such footprint"), None);
}

#[test]
fn net_names_take_the_schematic_case_in_a_project_and_keep_the_file_case_alone() {
    let directory = corpus("issue25374");
    let board = directory.join("altium_import_netname.CSPcbDoc");
    let schematic = directory.join("altium_import_netname.SchDoc");
    let has = |nets: &[String], name: &str| nets.iter().any(|net| net == name);

    let in_project = crate::import::altium::circuit_studio::load_board_in_project(&board, &[schematic], &mut WxLog::default(), &mut crate::import::common::layer_mapping::LayerMapping::default()).expect("the board loads");
    for name in ["all_low_letter", "UperCamelCase", "lowerCamelCase", "ALL_BIG_LETTER", "GND"] {
        assert!(has(&in_project.nets, name), "{name}");
    }
    assert!(!has(&in_project.nets, "ALL_LOW_LETTER"));

    let alone = crate::import::altium::circuit_studio::load_board_for_job(&board, &mut WxLog::default()).expect("the board loads");
    assert!(has(&alone.nets, "ALL_LOW_LETTER"));
    assert!(!has(&alone.nets, "all_low_letter"));
}

#[test]
fn the_net_classes_of_an_altium_board_reach_the_net_settings_of_the_board() {
    let board = crate::import::altium::designer::load_board_for_job(&corpus("eDP_adapter_dvt1_source/eDP_adapter_dvt1.PcbDoc"), &mut WxLog::default()).expect("the board loads");
    let loaded = board.legacy.loaded_net_settings.clone().expect("the Classes6 stream sets the flag");
    let read = crate::pcb::net_settings::NetSettings::load(None, &board.legacy);
    assert_eq!(read.loaded(), loaded);
    assert!(!loaded.net_classes.is_empty());
}

fn add_folder_to_zip(zip: &mut ZipWriter<Vec<u8>>, root: &Path, folder: &Path) {
    for entry in fs::read_dir(folder).expect("the source folder reads") {
        let path = entry.expect("the source entry reads").path();
        if path.is_dir() {
            add_folder_to_zip(zip, root, &path);
        } else {
            let name = path.strip_prefix(root).expect("the source lies under its root").to_string_lossy().replace('\\', "/");
            let data = fs::read(&path).expect("the source file reads");
            zip.add(&name, LocalTime::now(), &data).expect("the source file enters the archive");
        }
    }
}
