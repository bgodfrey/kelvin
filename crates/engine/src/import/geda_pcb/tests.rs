// Port of KiCad 10.0.8 qa/tests/pcbnew/pcb_io/geda/test_geda_pcb_import.cpp.

use std::path::{Path, PathBuf};

use crate::import::common::wx_log::WxLog;

use super::{can_read_board, can_read_library, delete_library, footprint_delete, footprint_enumerate, footprint_load, load_board_with_cache, LoadedGedaBoard};

fn data_path(name: &str) -> PathBuf {
    let reference = std::env::var("KELVIN_REF").expect("KELVIN_REF names the reference directory");
    Path::new(&reference).join("kicad/qa/data/pcbnew/io/geda").join(name)
}

fn load(name: &str) -> LoadedGedaBoard {
    load_board_with_cache(&data_path(name)).unwrap_or_else(|error| panic!("loading {name}: {error}"))
}

#[test]
fn gedapcb_can_read() {
    let cases: &[(&str, fn())] = &[
        ("can_read_board_accepts_a_geda_board", || {
    assert!(can_read_board(&data_path("minimal_test.pcb")));
}),
        ("rejects_non_geda_pcb_file", || {
    assert!(!can_read_board(&data_path("non_geda.pcb")));
}),
        ("rejects_non_pcb_extension", || {
    assert!(!can_read_board(&data_path("minimal_test.pcb").with_extension("txt")));
}),
    ];
    crate::test_ref::run_cases(cases);
}

const SO8_FP: &str = "Element[\"\" \"SO8\" \"U1\" \"\" 0 0 0 0 0 100 \"\"]\n(\n\tPad[0 0 0 0 5000 2000 5500 \"1\" \"1\" \"square\"]\n\tPad[1000 0 1000 0 5000 2000 5500 \"2\" \"2\" \"\"]\n\tPin[2000 0 6000 2000 6500 3000 \"3\" \"3\" \"\"]\n\tElementLine[0 0 100 0 10]\n)\n";

fn library(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = crate::test_ref::scratch(&format!("geda-pcb-{name}"));
    for (file, text) in files {
        std::fs::write(dir.join(file), text).expect("write a footprint file");
    }
    dir
}

#[test]
fn a_folder_with_a_fp_file_is_a_library() {
    let with = library("can-read", &[("a.fp", SO8_FP)]);
    let without = library("cannot-read", &[("a.txt", SO8_FP)]);
    assert!(can_read_library(&with));
    assert!(!can_read_library(&without));
}

#[test]
fn footprint_enumerate_lists_the_file_names_in_order() {
    let dir = library("enumerate", &[("b.fp", SO8_FP), ("a.fp", SO8_FP), ("notes.txt", "x")]);
    assert_eq!(footprint_enumerate(&dir, &mut WxLog::default()), Ok(vec!["a".to_string(), "b".to_string()]));
}

#[test]
fn footprint_load_reads_the_pads_and_names_the_footprint_after_the_file() {
    let dir = library("load", &[("so8.fp", SO8_FP)]);
    let footprint = footprint_load(&dir, "so8", &mut WxLog::default()).expect("a readable library").expect("so8 exists");
    assert_eq!(footprint.fpid.item, "so8");
    assert_eq!(footprint.reference(), "U1");
    assert_eq!(footprint.value(), "VAL**");
    let numbers: Vec<&str> = footprint.pads.iter().map(|pad| pad.number.as_str()).collect();
    assert_eq!(numbers, ["3", "2", "1"]);
    assert_eq!(footprint_load(&dir, "missing", &mut WxLog::default()), Ok(None));
}

#[test]
fn a_broken_file_fails_the_whole_library_with_its_message() {
    let dir = library("broken", &[("good.fp", SO8_FP), ("bad.fp", "Foo[1 2 3]\n"), ("empty.fp", "")]);
    let error = footprint_enumerate(&dir, &mut WxLog::default()).expect_err("the library has broken files");
    assert!(error.contains("Unknown token 'Foo' in '"), "{error}");
    assert!(error.contains("bad.fp', line 1, offset 0."), "{error}");
    assert!(error.contains("empty.fp: empty file"), "{error}");
    assert!(error.contains("\n\n"), "{error}");
}

#[test]
fn a_zero_sized_pad_is_logged_and_left_out() {
    let text = SO8_FP.replace("Pad[1000 0 1000 0 5000", "Pad[1000 0 1000 0 0");
    let dir = library("zero-pad", &[("z.fp", &text)]);
    let mut log = WxLog::default();
    let footprint = footprint_load(&dir, "z", &mut log).expect("a readable library").expect("z exists");
    assert_eq!(footprint.pads.len(), 2);
    assert!(log.lines.iter().any(|line| line.contains("Invalid zero-sized pad ignored in\nfile: ")), "{:?}", log.lines);
}

#[test]
fn a_geda_board_loads_the_default_design_settings_and_net_classes() {
    let board = load("minimal_test.pcb").board;
    assert!(board.legacy.design_settings_loaded);
    let loaded = board.legacy.loaded_net_settings.clone().expect("the importer sets the flag of the loaded net classes");
    assert_eq!(loaded, crate::pcb::net_settings::NetSettings::default().loaded());
}

#[test]
fn footprint_delete_removes_the_file_of_the_footprint_and_refuses_a_missing_one() {
    let dir = library("delete-footprint", &[("a.fp", SO8_FP), ("b.fp", SO8_FP)]);
    assert_eq!(footprint_delete(&dir, "a", &mut WxLog::default()), Ok(()));
    assert!(!dir.join("a.fp").exists());
    assert!(dir.join("b.fp").exists());
    let error = footprint_delete(&dir, "a", &mut WxLog::default()).expect_err("a is gone");
    assert!(error.starts_with("Library '") && error.ends_with("has no footprint 'a'."), "{error}");
    assert_eq!(footprint_enumerate(&dir, &mut WxLog::default()), Ok(vec!["b".to_string()]));
}

#[test]
fn footprint_delete_fails_when_a_file_of_the_library_does_not_parse() {
    let dir = library("delete-broken", &[("a.fp", SO8_FP), ("bad.fp", "Foo[1 2 3]\n")]);
    assert!(footprint_delete(&dir, "a", &mut WxLog::default()).is_err());
    assert!(dir.join("a.fp").exists());
}

#[test]
fn delete_library_removes_a_folder_of_kicad_mod_files_and_refuses_the_others() {
    let missing = crate::test_ref::scratch("geda-pcb-no-library").join("missing");
    assert_eq!(delete_library(&missing), Ok(false));

    let only_mod = library("delete-library", &[("a.kicad_mod", "x"), ("b.kicad_mod", "x")]);
    assert_eq!(delete_library(&only_mod), Ok(true));
    assert!(!only_mod.exists());

    let with_fp = library("delete-library-fp", &[("a.fp", SO8_FP)]);
    let error = delete_library(&with_fp).expect_err("KiCad accepts only .kicad_mod files");
    assert!(error.starts_with("Unexpected file '") && error.contains("a.fp"), "{error}");
    assert!(with_fp.join("a.fp").exists());

    let with_folder = library("delete-library-folder", &[("a.kicad_mod", "x")]);
    std::fs::create_dir(with_folder.join("sub")).unwrap();
    let error = delete_library(&with_folder).expect_err("sub-folders are refused");
    assert!(error.contains("has unexpected sub-folders."), "{error}");
}
