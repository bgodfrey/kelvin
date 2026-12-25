// Port of KiCad 10.0.8 pcbnew/pcb_io/kicad_legacy/pcb_io_kicad_legacy.cpp (LP_CACHE, FootprintEnumerate and FootprintLoad).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::pcb::footprint::{Footprint, LibId};
use crate::pcb::units::{IU_PER_MILS, IU_PER_MM};

use super::board::LegacyBoard;
use super::cline::{from_utf8, replace_illegal_file_name_chars, str_purge, CLine, LineReader};
use super::IoError;

fn units_are_mm(line: &CLine) -> bool {
    let rest = line.c_str(5);
    let token = rest.split(|byte| b" \t\r\n".contains(byte)).find(|token| !token.is_empty());
    token == Some(b"mm".as_slice())
}

fn read_and_verify_header(reader: &mut LineReader, source: &str) -> Result<(f64, Option<CLine>), IoError> {
    let Some(first) = reader.read_line() else {
        return Err(IoError(format!("File '{source}' is empty.")));
    };
    if !first.testline("PCBNEW-LibModule-V1") {
        return Err(IoError(format!("File '{source}' is not a legacy library.")));
    }
    let mut disk_to_biu = IU_PER_MILS / 10.0;
    while let Some(line) = reader.read_line() {
        if line.testline("Units") {
            if units_are_mm(&line) {
                disk_to_biu = IU_PER_MM;
            }
        } else if line.testline("$INDEX") {
            return Ok((disk_to_biu, Some(line)));
        }
    }
    Ok((disk_to_biu, None))
}

fn skip_index(reader: &mut LineReader, first: Option<CLine>) -> Option<CLine> {
    let mut line = first;
    let mut exit = false;
    while let Some(current) = line.take() {
        if current.testline("$INDEX") {
            exit = false;
            while let Some(inner) = reader.read_line() {
                if inner.testline("$EndINDEX") {
                    exit = true;
                    break;
                }
            }
        } else if exit {
            return Some(current);
        }
        line = reader.read_line();
    }
    None
}

fn unique_name(footprints: &BTreeMap<String, Footprint>, name: &str) -> String {
    let mut version = 2;
    loop {
        let candidate = format!("{name}_v{version}");
        if !footprints.contains_key(&candidate) {
            return candidate;
        }
        version += 1;
    }
}

pub fn read_library(source: &str, bytes: &[u8]) -> Result<BTreeMap<String, Footprint>, IoError> {
    let mut reader = LineReader::new(bytes);
    let (disk_to_biu, index) = read_and_verify_header(&mut reader, source)?;
    let mut current = skip_index(&mut reader, index);
    let mut legacy = LegacyBoard::for_library(source, reader, disk_to_biu);
    let mut footprints: BTreeMap<String, Footprint> = BTreeMap::new();
    loop {
        if let Some(line) = &current && line.testline("$MODULE") {
            let name = from_utf8(&replace_illegal_file_name_chars(str_purge(line.c_str(7))));
            let mut footprint = legacy.load_footprint(&name)?;
            if footprints.contains_key(&name) {
                let renamed = unique_name(&footprints, &name);
                footprint.fpid = LibId { library: String::new(), item: renamed.clone() };
                footprints.insert(renamed, footprint);
            } else {
                footprints.insert(name, footprint);
            }
        }
        current = legacy.read_line();
        if current.is_none() {
            break;
        }
    }
    Ok(footprints)
}

pub fn read_library_file(path: &Path) -> Result<BTreeMap<String, Footprint>, IoError> {
    let source = path.display().to_string();
    let bytes = fs::read(path).map_err(|_| IoError(format!("Unable to open file '{source}'")))?;
    read_library(&source, &bytes)
}

pub fn footprint_enumerate(path: &Path) -> Result<Vec<String>, IoError> {
    Ok(read_library_file(path)?.into_keys().collect())
}

pub fn footprint_load(path: &Path, name: &str) -> Result<Option<Footprint>, IoError> {
    Ok(read_library_file(path)?.remove(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(name: &str) -> String {
        format!(
            "$MODULE {name}\nPo 0 0 0 15 00000000 00000000 ~~\nLi {name}\nCd test\nSc 00000000\nAR\nOp 0 0 0\nT0 0 -100 600 600 0 120 N V 21 N \"REF**\"\nT1 0 100 600 600 0 120 N V 21 N \"{name}\"\n$PAD\nSh \"1\" R 600 600 0 0 0\nDr 300 0 0\nAt STD N 00E0FFFF\nNe 0 \"\"\nPo 0 0\n$EndPAD\n$EndMODULE {name}\n"
        )
    }

    fn library(units: &str, body: &str) -> String {
        format!("PCBNEW-LibModule-V1  2024-01-01\n# encoding utf-8\nUnits {units}\n$INDEX\nA\nB\n$EndINDEX\n{body}$EndLIBRARY\n")
    }

    #[test]
    fn names_come_back_in_map_order() {
        let text = library("mm", &format!("{}{}", module("B"), module("A")));
        let footprints = read_library("x.mod", text.as_bytes()).expect("the library loads");
        assert_eq!(footprints.keys().collect::<Vec<_>>(), ["A", "B"]);
        assert_eq!(footprints["A"].pads.len(), 1);
    }

    #[test]
    fn a_duplicate_name_gets_a_version_suffix() {
        let text = library("mm", &format!("{}{}{}", module("A"), module("A"), module("A")));
        let footprints = read_library("x.mod", text.as_bytes()).expect("the library loads");
        assert_eq!(footprints.keys().collect::<Vec<_>>(), ["A", "A_v2", "A_v3"]);
        assert_eq!(footprints["A_v3"].fpid.item, "A_v3");
    }

    #[test]
    fn units_choose_the_scale_of_the_pad() {
        let mm = read_library("x.mod", library("mm", &module("A")).as_bytes()).expect("loads");
        let mils = read_library("x.mod", library("deci-mils", &module("A")).as_bytes()).expect("loads");
        assert_eq!(mm["A"].pads[0].size(crate::pcb::layer::F_CU).x, 600_000_000);
        assert_eq!(mils["A"].pads[0].size(crate::pcb::layer::F_CU).x, 1_524_000);
    }

    #[test]
    fn illegal_characters_in_a_name_are_escaped() {
        let text = library("mm", &module("A/B:C"));
        let footprints = read_library("x.mod", text.as_bytes()).expect("the library loads");
        assert_eq!(footprints.keys().collect::<Vec<_>>(), ["A%2fB%3aC"]);
    }

    #[test]
    fn a_wrong_header_is_refused() {
        assert_eq!(read_library("x.mod", b"").unwrap_err().0, "File 'x.mod' is empty.");
        assert_eq!(read_library("x.mod", b"PCBNEW-BOARD Version 1\n").unwrap_err().0, "File 'x.mod' is not a legacy library.");
    }

    #[test]
    fn a_second_index_section_is_skipped() {
        let text = format!("PCBNEW-LibModule-V1\n$INDEX\nA\n$EndINDEX\n$INDEX\nB\n$EndINDEX\n{}", module("A"));
        assert_eq!(read_library("x.mod", text.as_bytes()).expect("loads").len(), 1);
    }
}
