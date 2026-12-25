// Port of KiCad 10.0.8 qa/tests/pcbnew/pcb_io/geda/test_geda_pcb_import.cpp.

use std::path::PathBuf;

use crate::import::common::wx_log::WxLog;

use super::{footprint_enumerate, footprint_load};

const SO8_FP: &str = "Element[\"\" \"SO8\" \"U1\" \"\" 0 0 0 0 0 100 \"\"]\n(\n\tPad[0 0 0 0 5000 2000 5500 \"1\" \"1\" \"square\"]\n\tPad[1000 0 1000 0 5000 2000 5500 \"2\" \"2\" \"\"]\n\tPin[2000 0 6000 2000 6500 3000 \"3\" \"3\" \"\"]\n\tElementLine[0 0 100 0 10]\n)\n";

fn library(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = crate::test_ref::scratch(&format!("geda-pcb-{name}"));
    for (file, text) in files {
        std::fs::write(dir.join(file), text).expect("write a footprint file");
    }
    dir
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
    assert!(error.message().contains("Unknown token 'Foo' in '"), "{error}");
    assert!(error.message().contains("bad.fp', line 1, offset 0."), "{error}");
    assert!(error.message().contains("empty.fp: empty file"), "{error}");
    assert!(error.message().contains("\n\n"), "{error}");
}
