use std::path::PathBuf;

use crate::project::env_vars::Environment;

use super::search::{FootprintFilter, chooser_search, search};
use super::{LibraryKind, LibraryManager};

const SYMBOLS: &str = r#"(kicad_symbol_lib (version 20251024) (generator "test") (generator_version "10.0")
  (symbol "R" (pin_numbers (hide yes)) (pin_names (offset 0)) (exclude_from_sim no) (in_bom yes) (on_board yes)
    (property "Reference" "R" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (property "Value" "R" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (property "Footprint" "" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes)))
    (property "Datasheet" "~" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes)))
    (property "Description" "Resistor" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes)))
    (property "ki_keywords" "R res resistor" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes)))
    (property "ki_fp_filters" "R_*" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes)))
    (symbol "R_1_1"
      (pin passive line (at 0 3.81 270) (length 1.27) (name "~" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
      (pin passive line (at 0 -3.81 90) (length 1.27) (name "~" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))))
  (symbol "R_Small" (extends "R")
    (property "Reference" "R" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (property "Value" "R_Small" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (property "Footprint" "" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes)))
    (property "Datasheet" "~" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes)))
    (property "Description" "" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes)))))
"#;

fn footprint(name: &str, description: &str, pads: &[&str]) -> String {
    let mut text = format!(
        "(footprint \"{name}\"\n\t(version 20260206)\n\t(generator \"test\")\n\t(layer \"F.Cu\")\n\t(descr \"{description}\")\n\t(tags \"resistor\")\n\t(attr smd)\n"
    );
    for (index, number) in pads.iter().enumerate() {
        text.push_str(&format!(
            "\t(pad \"{number}\" smd roundrect (at {} 0) (size 0.8 0.95) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\") (roundrect_rratio 0.25))\n",
            index as f64 - 0.5
        ));
    }
    text.push_str(")\n");
    text
}

struct Project {
    dir: PathBuf,
}

impl Project {
    fn new(name: &str) -> Project {
        let dir = crate::test_ref::scratch(&format!("library-project-{name}"));
        std::fs::create_dir_all(dir.join("Resistor_SMD.pretty")).unwrap();
        std::fs::write(dir.join("Device.kicad_sym"), SYMBOLS).unwrap();
        std::fs::write(
            dir.join("sym-lib-table"),
            "(sym_lib_table\n\t(version 7)\n\t(lib (name \"Device\") (type \"KiCad\") (uri \"${KIPRJMOD}/Device.kicad_sym\") (options \"\") (descr \"Parts\"))\n\t(lib (name \"Off\") (type \"KiCad\") (uri \"${KIPRJMOD}/Off.kicad_sym\") (options \"\") (descr \"\") (disabled))\n)\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("fp-lib-table"),
            "(fp_lib_table\n\t(version 7)\n\t(lib (name \"Resistor_SMD\") (type \"KiCad\") (uri \"${KIPRJMOD}/Resistor_SMD.pretty\") (options \"\") (descr \"\"))\n)\n",
        )
        .unwrap();
        std::fs::write(dir.join("Resistor_SMD.pretty/R_0603.kicad_mod"), footprint("R_0603", "Resistor SMD 0603", &["1", "2"])).unwrap();
        std::fs::write(dir.join("Resistor_SMD.pretty/R_Array_4.kicad_mod"), footprint("R_Array_4", "Resistor array", &["1", "2", "3", "4"])).unwrap();
        std::fs::write(dir.join("Resistor_SMD.pretty/Broken.kicad_mod"), "(footprint \"Broken\" (version").unwrap();
        Project { dir }
    }

    fn manager(&self) -> LibraryManager {
        LibraryManager::new(Environment::new(), Some(&self.dir), None, None)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_footprint_library_lists_its_files_and_reports_the_one_that_does_not_read() {
    let project = Project::new("footprints");
    let manager = project.manager();
    let library = manager.footprint_library("Resistor_SMD").unwrap();
    assert_eq!(library.infos.iter().map(|info| (info.name.as_str(), info.unique_pad_count)).collect::<Vec<_>>(), [("R_0603", 2), ("R_Array_4", 4)]);
    assert_eq!(library.errors.len(), 1);
    assert_eq!(library.errors[0].name, "Broken");
    let detail = library.detail("R_0603").unwrap();
    assert_eq!(detail.attributes, ["smd"]);
    assert_eq!(detail.pads.len(), 2);
    assert_eq!(detail.pads[0].shape, "roundrect");
    assert_eq!(detail.layers, ["F.Cu", "F.Mask", "F.Paste"]);
    assert_eq!(manager.footprint("Resistor_SMD:R_0603").unwrap().fpid.format(), "Resistor_SMD:R_0603");
}

#[test]
fn a_library_loads_again_when_its_file_changed() {
    let project = Project::new("stale");
    let manager = project.manager();
    let first = manager.symbol_library("Device").unwrap();
    assert!(std::sync::Arc::ptr_eq(&first, &manager.symbol_library("Device").unwrap()));
    let footprints = manager.footprint_library("Resistor_SMD").unwrap();
    std::fs::write(project.dir.join("Device.kicad_sym"), SYMBOLS.replace("(symbol \"R_Small\"", "(symbol \"R_Tiny\"").replace("\"R_Small\"", "\"R_Tiny\"")).unwrap();
    std::fs::write(project.dir.join("Resistor_SMD.pretty/R_1206.kicad_mod"), footprint("R_1206", "Resistor SMD 1206", &["1", "2"])).unwrap();
    let (held, row) = (super::manager::Cache::default(), manager.row(LibraryKind::Symbol, "Device").unwrap());
    let refusal = super::LibraryError::Read { path: row.path.clone(), message: crate::database::permission::REFUSAL.to_string() };
    super::manager::cached(&held, row, || None, |_| Err::<u8, _>(refusal)).unwrap_err();
    std::thread::sleep(super::manager::RECHECK_AFTER + std::time::Duration::from_millis(100));
    assert_eq!(*super::manager::cached(&held, row, || None, |_| Ok(1)).unwrap(), 1, "a library that the user allowed since is read");
    let late_preview = manager.share();
    let refreshed = manager.share();
    assert_eq!(refreshed.symbol_library("Device").unwrap().infos[1].name, "R_Tiny");
    assert_eq!(refreshed.footprint_library("Resistor_SMD").unwrap().infos.len(), footprints.infos.len() + 1);
    manager.adopt(refreshed);
    manager.adopt(late_preview);
    assert_eq!(chooser_search(&manager, LibraryKind::Symbol, "R_Tiny", 1).hits[0].lib_id, "Device:R_Tiny");
    assert_eq!(chooser_search(&manager, LibraryKind::Footprint, "R_1206", 1).hits[0].lib_id, "Resistor_SMD:R_1206");
}

#[test]
fn search_ranks_by_name_then_score_and_filters_footprints_by_symbol() {
    let project = Project::new("search");
    let manager = project.manager();
    let result = search(&manager, LibraryKind::Symbol, "res", 10, None);
    assert_eq!(result.hits.iter().map(|hit| hit.lib_id.as_str()).collect::<Vec<_>>(), ["Device:R", "Device:R_Small"]);
    assert_eq!(search(&manager, LibraryKind::Symbol, "r", 10, None).hits[0].lib_id, "Device:R");
    assert!(search(&manager, LibraryKind::Symbol, "res zzz", 10, None).hits.is_empty());
    assert_eq!(search(&manager, LibraryKind::Symbol, "", 1, None).total, 2);

    let footprints = search(&manager, LibraryKind::Footprint, "0603", 10, None);
    assert_eq!(footprints.hits.iter().map(|hit| hit.lib_id.as_str()).collect::<Vec<_>>(), ["Resistor_SMD:R_0603"]);
    let filter = FootprintFilter::for_symbol(&manager, "Device:R").unwrap();
    assert_eq!((filter.patterns.as_slice(), filter.pin_count), (["R_*".to_string()].as_slice(), 2));
    let kept = search(&manager, LibraryKind::Footprint, "", 10, Some(&filter));
    assert_eq!(kept.hits.iter().map(|hit| hit.name.as_str()).collect::<Vec<_>>(), ["R_0603"]);

    let stored = |kind, text| {
        let mut fresh = project.manager();
        fresh.index_dir = Some(project.dir.join("search"));
        search(&fresh, kind, text, 10, None).hits.into_iter().map(|hit| hit.name).collect::<Vec<_>>()
    };
    assert_eq!(stored(LibraryKind::Symbol, "res"), ["R", "R_Small"]);
    assert_eq!(stored(LibraryKind::Footprint, "0603"), ["R_0603"]);
    for (kind, text) in [(LibraryKind::Symbol, "res"), (LibraryKind::Footprint, "resistor")] {
        let mut listed = project.manager();
        listed.index_dir = Some(project.dir.join("search"));
        listed.list_all_reporting(kind, &|_| {});
        let loaded = project.manager();
        loaded.load_all(kind);
        assert!(listed.all_listed(kind) && listed.unread(LibraryKind::Symbol, "Device") && listed.loaded_symbol_library("Device").is_none());
        let found = chooser_search(&listed, kind, text, 10);
        assert_eq!(found.total, 2);
        assert_eq!(found, chooser_search(&loaded, kind, text, 10), "a chooser finds the same in the index as in the libraries");
        assert_eq!(listed.symbol_units("Device", "R"), 1);
    }
    std::fs::write(project.dir.join("Device.kicad_sym"), SYMBOLS.replace("R_Small", "R_Tiny")).unwrap();
    std::fs::rename(project.dir.join("Resistor_SMD.pretty/R_0603.kicad_mod"), project.dir.join("Resistor_SMD.pretty/R_0604.kicad_mod")).unwrap();
    assert_eq!(stored(LibraryKind::Symbol, "res"), ["R", "R_Tiny"]);
    assert_eq!(stored(LibraryKind::Footprint, "060"), ["R_0604"]);
    std::fs::write(project.dir.join("Resistor_SMD.pretty/R_0603_1608Metric.kicad_mod"), footprint("R_0603_1608Metric", "Resistor", &["1", "2"])).unwrap();
    let choices = |text: &str| {
        let manager = project.manager();
        super::part_query::part_choices(text).into_iter().map(|mut c| {
            c.resolve(&manager, true);
            (c.value, c.footprint, c.label, c.availability)
        }).collect::<Vec<_>>()
    };
    use super::part_query::Availability::{MissingFootprint, Ready};
    let row = |value: &str, footprint: &str, label: &str, state| (Some(value.to_string()), format!("Resistor_SMD:{footprint}"), label.to_string(), state);
    assert_eq!(
        choices("10k 0603"),
        [
            row("10k", "R_0603_1608Metric", "10 kΩ · 0603 imperial · 1.6 × 0.8 mm", Ready),
            row("10k", "R_0201_0603Metric", "10 kΩ · 0603 metric · 0.6 × 0.3 mm", MissingFootprint),
        ]
    );
    assert_eq!(choices("4k7 1608metric resistor"), [row("4k7", "R_0603_1608Metric", "4.7 kΩ · 1608 metric · 1.6 × 0.8 mm", Ready)]);
    assert!(choices("10k 0603 RC0603FR").is_empty() && choices("100nF res 0603").is_empty() && choices("0603").is_empty());
    assert!(choices("10k 0603metric imperial").is_empty() && choices("metric 0603imperial 10k").is_empty());
}

const LEGACY_FOOTPRINTS: &str = "PCBNEW-LibModule-V1  2024-01-01\n# encoding utf-8\nUnits mm\n$INDEX\nA\n$EndINDEX\n$MODULE A\nPo 0 0 0 15 00000000 00000000 ~~\nLi A\nCd test\nSc 00000000\nAR\nOp 0 0 0\nT0 0 -1 1 1 0 0.1 N V 21 N \"REF**\"\nT1 0 1 1 1 0 0.1 N V 21 N \"A\"\n$PAD\nSh \"1\" R 1 1 0 0 0\nDr 0.5 0 0\nAt STD N 00E0FFFF\nNe 0 \"\"\nPo 0 0\n$EndPAD\n$EndMODULE A\n$EndLIBRARY\n";

const LEGACY_SYMBOLS: &str = "EESchema-LIBRARY Version 2.4\n#encoding utf-8\n#\n# R\n#\nDEF R R 0 0 N Y 1 F N\nF0 \"R\" 0 0 50 H V C CNN\nF1 \"R\" 0 0 50 H V C CNN\nDRAW\nS -50 -50 50 50 0 1 0 N\nENDDRAW\nENDDEF\n#\n#End Library\n";

#[test]
fn migrating_a_legacy_library_writes_the_current_format_next_to_it() {
    use super::migrate::{migrate_footprint_library, migrate_symbol_library};
    let dir = crate::test_ref::scratch("library-migrate");
    std::fs::write(dir.join("old.mod"), LEGACY_FOOTPRINTS).unwrap();
    std::fs::write(dir.join("old.lib"), LEGACY_SYMBOLS).unwrap();
    let footprints = migrate_footprint_library(&dir.join("old.mod"), &dir.join("old.pretty"));
    assert!(footprints.done, "{:?}", footprints.messages);
    assert!(std::fs::read_to_string(dir.join("old.pretty/A.kicad_mod")).unwrap().starts_with("(footprint \"A\""));
    let symbols = migrate_symbol_library(&dir.join("old.lib"), &dir.join("old.kicad_sym"));
    assert!(symbols.done, "{:?}", symbols.messages);
    assert!(std::fs::read_to_string(dir.join("old.kicad_sym")).unwrap().contains("(symbol \"R\""));
    let missing = migrate_footprint_library(&dir.join("none.mod"), &dir.join("none.pretty"));
    assert!(!missing.done && !missing.messages.is_empty(), "a library that no plugin reads is refused with a message");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn library_table_rows_of_the_other_plugin_types_read_through_their_plugins() {
    let reference = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set in .cargo/config.toml")).join("kicad/qa/data");
    let project = Project::new("plugins");
    let pro = project.dir.join("pads.elibz2");
    let mut zip = crate::project::zip::ZipWriter::new(Vec::new());
    let time = crate::project::platform::LocalTime::from_dos(0x21, 0);
    let head = r#"{"type":"DOCHEAD"}||{"docType":"FOOTPRINT","uuid":"fp"}|"#;
    let pad = r#"{"layerId":1,"num":"A7","centerX":10,"centerY":-20,"padAngle":0,"defaultPad":{"padType":"RECT","width":30,"height":40}}"#;
    let stale = pad.replace("A7", "B8");
    let old = format!(r#"{head}
{{"type":"PAD","id":"old","ticket":20}}||{stale}|"#);
    let current = format!(r#"{head}
{{"type":"META","id":"META"}}||{{"title":"Contact"}}|
{head}
{{"type":"PAD","id":"live","ticket":1}}||{pad}|
{{"type":"PAD","id":"gone","ticket":3}}|||
{{"type":"PAD","id":"gone","ticket":2}}||{stale}|"#);
    zip.add("footprint2.json", time, br#"{"footprints":{"fp":{"title":"Contact"}}}"#).unwrap();
    zip.add("old.elibu", time, old.as_bytes()).unwrap();
    zip.add("current.elibu", time, current.as_bytes()).unwrap();
    std::fs::write(&pro, zip.finish().unwrap()).unwrap();
    let sources = [
        ("Pro", "EasyEDA / JLCEDA Pro", pro),
        ("Sparks", "Eagle", reference.join("pcbnew/plugins/eagle/lbr/SparkFun-GPS.lbr")),
        ("Esp", "Altium Designer", reference.join("pcbnew/plugins/altium/pcblib/Tracks.v6.PcbLib")),
    ];
    let mut table = String::from("(fp_lib_table\n\t(version 7)\n");
    for (nickname, library_type, path) in &sources {
        table.push_str(&format!("\t(lib (name \"{nickname}\") (type \"{library_type}\") (uri \"{}\") (options \"\") (descr \"\"))\n", path.to_string_lossy().replace('\\', "/")));
    }
    table.push_str(")\n");
    std::fs::write(project.dir.join("fp-lib-table"), table).unwrap();
    let manager = project.manager();
    for (nickname, _, _) in &sources {
        let library = manager.footprint_library(nickname).unwrap_or_else(|error| panic!("{nickname}: {error}"));
        assert!(!library.infos.is_empty(), "{nickname} lists footprints");
        let first = library.infos[0].name.clone();
        let footprint = manager.footprint(&format!("{nickname}:{first}")).unwrap();
        assert_eq!(footprint.fpid.format(), format!("{nickname}:{first}"));
    }

    let contact = manager.footprint("Pro:Contact").unwrap();
    assert_eq!(contact.pads.len(), 1);
    let pad = &contact.pads[0];
    assert_eq!(pad.number, "A7");
    assert_eq!(pad.pos, crate::geom::V2::new(254000, 508000));
    assert_eq!(pad.size(crate::pcb::layer::F_CU), crate::geom::V2::new(762000, 1016000));

    let data = reference.join("eeschema");
    let symbol_sources = [
        ("Mount", "Altium", data.join("plugins/altium/issue22943/mounting_holes.SchLib")),
        ("Spark", "EAGLE", reference.join("pcbnew/plugins/eagle/lbr/SparkFun-GPS.lbr")),
        ("Csa", "CADSTAR Schematic Archive", data.join("io/cadstar/dummycadstarlibwithheader.lib")),
        ("EasyStd", "EasyEDA (JLCEDA) Std", reference.join("pcbnew/plugins/easyeda/SCH_ESP32-PICO-D4 smart watch_2023-09-02.json")),
        ("EasyPro", "EasyEDA (JLCEDA) Pro", reference.join("pcbnew/plugins/easyedapro/ProProject_Yuzuki Chameleon_2023-09-02.epro")),
        ("Pads", "PADS Logic", data.join("plugins/pads/parts_schematic.txt")),
    ];
    let mut table = String::from("(sym_lib_table\n\t(version 7)\n");
    for (nickname, library_type, path) in &symbol_sources {
        table.push_str(&format!("\t(lib (name \"{nickname}\") (type \"{library_type}\") (uri \"{}\") (options \"\") (descr \"\"))\n", path.to_string_lossy().replace('\\', "/")));
    }
    table.push_str(")\n");
    std::fs::write(project.dir.join("sym-lib-table"), table).unwrap();
    for (nickname, library_type, _) in &symbol_sources {
        let library = project.manager().symbol_library(nickname).unwrap_or_else(|error| panic!("{nickname} ({library_type}): {error}"));
        if *nickname == "Csa" {
            continue;
        }
        assert!(!library.infos.is_empty(), "{nickname} ({library_type}) lists symbols");
        let first = library.infos[0].name.clone();
        assert!(project.manager().symbol_library(nickname).unwrap().symbol(&first).is_ok(), "{nickname}: the first symbol loads");
    }
}
