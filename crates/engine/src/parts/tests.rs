use std::path::PathBuf;

use super::create::{create_part, parse_spec};
use super::import::ImportOptions;
use super::jlc::{parse_search, rank};
use super::{Fetcher, LIBRARY_NICKNAME, NAME_BYTES, PartError, PartLibrary, PartNumber, import_part, search};
use crate::pcb::footprint::{FP_SMD, Footprint};
use crate::pcb::layer::{F_CU, F_PASTE, USER_1};
use crate::pcb::pad::{PadAttrib, PadProp};
use crate::pcb::{parse_footprint, write_footprint};
use crate::sch::lib_symbol::{LibItem, PinType};
use crate::sch::{parse_symbol_lib, write_symbol_lib};

macro_rules! fixtures {
    ($($number:literal),*) => {
        [$(($number, include_bytes!(concat!("fixtures/component/", $number, ".json")).as_slice(), include_bytes!(concat!("fixtures/data/", $number, ".json")).as_slice())),*]
    };
}

const FIXTURES: [(&str, &[u8], &[u8]); 8] = fixtures!("C900001", "C900002", "C900003", "C900004", "C900005", "C900006", "C900007", "C900008");
const SEARCH: &[u8] = include_bytes!("fixtures/search.json");
const CUBE: &str = include_str!("../pcb/model3d/step/cube.step");

struct Bench {
    root: PathBuf,
    fetcher: Fetcher,
    library: PartLibrary,
}

impl Bench {
    fn new(name: &str) -> Bench {
        crate::offline::forbid_network();
        let root = crate::test_ref::scratch(&format!("parts-{name}"));
        for folder in ["cache/component", "cache/data", "cache/model", "project"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        for (number, component, data) in FIXTURES {
            std::fs::write(root.join(format!("cache/component/{number}.json")), component).unwrap();
            std::fs::write(root.join(format!("cache/data/{number}.json")), data).unwrap();
        }
        for model in ["model01", "model02", "model03", "model04", "model07"] {
            std::fs::write(root.join(format!("cache/model/{model}.step")), CUBE).unwrap();
        }
        std::fs::write(root.join("cache/model/model06.step"), format!("{CUBE}/* another body */\n")).unwrap();
        std::fs::write(root.join("project/board.kicad_pro"), "{}\n").unwrap();
        let fetcher = Fetcher::new(root.join("cache"));
        let library = PartLibrary::open(&root.join("project")).unwrap();
        Bench { root, fetcher, library }
    }

    fn import(&self, number: &str) -> super::ImportReport {
        import_part(&self.fetcher, &self.library, &PartNumber::parse(number).unwrap(), ImportOptions::default()).unwrap()
    }

    fn pins(&self, symbol_id: &str) -> Vec<(String, String, PinType)> {
        let name = symbol_id.split_once(':').unwrap().1;
        let library = self.library.symbols().unwrap();
        let mut pins: Vec<(String, String, PinType)> = library
            .symbol(name)
            .unwrap()
            .items
            .iter()
            .filter_map(|item| match item {
                LibItem::Pin(pin) => Some((pin.number.clone(), pin.name.clone(), pin.kind)),
                _ => None,
            })
            .collect();
        pins.sort_by(|a, b| crate::sch::lib_symbol::str_num_cmp(&a.0, &b.0));
        pins
    }

    fn named(&self, symbol_id: &str) -> String {
        self.pins(symbol_id).iter().map(|(number, name, _)| format!("{number}={name}")).collect::<Vec<_>>().join(" ")
    }

    fn footprint(&self, footprint_id: &str) -> Footprint {
        self.library.footprint(footprint_id.split_once(':').unwrap().1).unwrap()
    }

    fn pad_centres(&self, footprint_id: &str) -> Vec<(String, f64, f64)> {
        let footprint = self.footprint(footprint_id);
        super::footprint::numbered_pads(&footprint)
            .map(|pad| (pad.number.clone(), (f64::from(pad.pos.x) / 1e4).round() / 100.0, (f64::from(pad.pos.y) / 1e4).round() / 100.0))
            .collect()
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn centre(number: &str, x: f64, y: f64) -> (String, f64, f64) {
    (number.to_string(), x, y)
}

#[test]
fn parts_import_clean_once_and_re_save_unchanged() {
    let bench = Bench::new("import");
    for number in ["C900001", "C900002", "C900003", "C900004", "C900005"] {
        let report = bench.import(number);
        assert!(report.verification.clean(), "{number}: {:?}", report.verification);
        assert_eq!(report.supply.as_ref().map(|supply| supply.price), Some(Some(0.002)), "{number}");
        let footprint = bench.footprint(&report.footprint_id);
        assert!(footprint.zones.iter().all(|zone| zone.layers.seq().all(|layer| layer.0 < USER_1.0)), "{number}: a lead outline of the source is left on a user layer");
        assert_eq!(footprint.attributes & FP_SMD, FP_SMD, "{number}");
        let again = bench.import(number);
        assert!(again.already_present, "{number}");
        assert_eq!((&again.symbol_id, &again.footprint_id), (&report.symbol_id, &report.footprint_id));
        assert!(again.written.is_empty(), "{number}: {:?}", again.written);
    }
    assert_eq!(bench.named(&format!("{LIBRARY_NICKNAME}:TEST-FET")), "1=G 2=S 3=D");
    let symbols = std::fs::read_to_string(bench.library.symbol_file()).unwrap();
    assert_eq!(write_symbol_lib(&parse_symbol_lib(&symbols).unwrap()), symbols);
    assert!(!symbols.contains('\u{3001}') && !symbols.contains('\u{2103}'), "KiCad's stroke font lacks these signs");
    for entry in std::fs::read_dir(bench.library.footprint_dir()).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        assert_eq!(write_footprint(&parse_footprint(&text).unwrap()), text);
    }
    for table in ["sym-lib-table", "fp-lib-table"] {
        let text = std::fs::read_to_string(bench.library.project_dir.join(table)).unwrap();
        assert_eq!(text.matches(&format!("(name \"{LIBRARY_NICKNAME}\")")).count(), 1, "{text}");
    }
}

#[test]
fn footprints_take_the_orientation_of_kicads_libraries() {
    let bench = Bench::new("orientation");
    let led = bench.import("C900005");
    assert_eq!(bench.pad_centres(&led.footprint_id), [centre("1", -0.75, 0.0), centre("2", 0.75, 0.0)]);
    let fet = bench.import("C900004");
    assert_eq!(bench.pad_centres(&fet.footprint_id), [centre("1", -1.19, -0.95), centre("2", -1.19, 0.95), centre("3", 1.19, 0.0)]);
    let mcu = bench.import("C900003");
    let pads = bench.pad_centres(&mcu.footprint_id);
    assert_eq!(pads[0], centre("1", -2.79, -1.91), "{pads:?}");
    assert_eq!(pads[4], centre("5", 2.79, 1.91), "{pads:?}");
    let header = bench.import("C900008");
    assert_eq!(bench.pad_centres(&header.footprint_id), [centre("1", 0.0, 0.0), centre("2", 0.0, 2.54), centre("3", 0.0, 5.08), centre("4", 0.0, 7.62)]);
    let turned = bench.footprint(&mcu.footprint_id);
    assert_eq!(turned.models[0].rotation[2], 90.0);
    let exposed = turned.pads.iter().find(|pad| pad.number == "9").unwrap();
    assert!(!exposed.padstack.layer_set.contains(F_PASTE), "the paste of the exposed pad is windowed");
    let windows = turned.pads.iter().filter(|pad| pad.number.is_empty() && pad.padstack.layer_set.contains(F_PASTE)).count();
    assert_eq!(windows, 9);
    let turn = |footprint: &Footprint| footprint.fields.iter().find(|field| field.name() == "ft_rotation_offset").map(|field| field.text.base.text.clone());
    let turns: Vec<Option<String>> = [&led, &fet, &mcu, &header].iter().map(|part| turn(&bench.footprint(&part.footprint_id))).collect();
    assert_eq!(turns, [Some("180"), Some("270"), Some("270"), Some("270")].map(|turn| turn.map(String::from)));
    let usb = bench.import("C900002");
    assert_eq!(turn(&bench.footprint(&usb.footprint_id)).as_deref(), Some("0"), "an unturned import still records its turn, so fab can tell it from a 0.2.0 import");
}

#[test]
fn pads_keep_clear_of_holes_and_shield_tabs_are_mechanical() {
    let bench = Bench::new("holes");
    let usb = bench.import("C900002");
    let footprint = bench.footprint(&usb.footprint_id);
    let holes: Vec<_> = footprint.pads.iter().filter(|pad| pad.attribute == PadAttrib::Npth).collect();
    assert_eq!(holes.len(), 2);
    for pad in footprint.pads.iter().filter(|pad| pad.attribute == PadAttrib::Smd) {
        let size = pad.size(F_CU);
        assert_eq!((pad.pos.x % 100, pad.pos.y % 100), (0, 0), "pad {}", pad.number);
        for hole in &holes {
            let dx = f64::from(((pad.pos.x - hole.pos.x).abs() - size.x / 2).max(0));
            let dy = f64::from(((pad.pos.y - hole.pos.y).abs() - size.y / 2).max(0));
            let gap = dx.hypot(dy) - f64::from(hole.padstack.drill.size.x) / 2.0;
            assert!(gap >= 250_000.0, "pad {} is {gap} nm from a hole", pad.number);
        }
    }
    for pad in footprint.pads.iter().filter(|pad| pad.attribute == PadAttrib::Pth) {
        assert_eq!(pad.property, PadProp::Mechanical, "{}", pad.number);
    }
    assert!(usb.notes.iter().any(|note| note.contains("shortened")), "{:?}", usb.notes);
    assert!(usb.notes.iter().any(|note| note.contains("titled for 16 pins")), "{:?}", usb.notes);
}

#[test]
fn power_pins_are_inferred_and_every_inferred_pin_is_listed() {
    let bench = Bench::new("types");
    let mcu = bench.import("C900003");
    let kinds: Vec<PinType> = bench.pins(&mcu.symbol_id).into_iter().map(|pin| pin.2).collect();
    use PinType::{Bidi, Output, PowerIn, PowerOut, Unspecified};
    assert_eq!(kinds, [Bidi, PowerIn, PowerIn, PowerOut, PowerIn, Output, Unspecified, PowerIn, PowerIn]);
    let note = mcu.notes.iter().find(|note| note.contains("inferred")).unwrap();
    for pin in ["2 ADC_AVDD power_in", "3 VREG_IN power_in", "4 VREG_VOUT power_out", "7 TESTEN unspecified", "8 IOVDD power_in", "9 GND power_in"] {
        assert!(note.contains(pin), "{pin}: {note}");
    }
}

#[test]
fn a_model_never_replaces_another_parts_model() {
    let bench = Bench::new("models");
    let first = bench.import("C900001");
    let uri = first.model.expect("the cached model is attached");
    let file = bench.library.model_dir().join(uri.rsplit('/').next().unwrap());
    let before = std::fs::read(&file).unwrap();
    let second = bench.import("C900006");
    let other = second.model.expect("the second model is attached");
    assert_ne!(uri, other);
    assert_eq!(std::fs::read(&file).unwrap(), before);
    assert_eq!(bench.footprint(&first.footprint_id).models[0].filename, uri);
    assert_eq!(bench.footprint(&second.footprint_id).models[0].filename, other);
}

#[test]
fn a_model_that_was_missing_is_added_by_the_next_import() {
    let bench = Bench::new("retry");
    let without = bench.import("C900005");
    assert_eq!(without.model, None);
    assert!(without.notes.iter().any(|note| note.contains("not in the part cache")), "{:?}", without.notes);
    std::fs::write(bench.root.join("cache/model/model05.step"), &CUBE[..CUBE.len() / 2]).unwrap();
    let cut = bench.import("C900005");
    assert_eq!(cut.model, None);
    assert!(cut.notes.iter().any(|note| note.contains("cut off")), "{:?}", cut.notes);
    std::fs::write(bench.root.join("cache/model/model05.step"), CUBE).unwrap();
    let with = bench.import("C900005");
    assert!(with.model.is_some(), "{:?}", with.notes);
    assert_eq!(with.footprint_id, without.footprint_id);
    assert_eq!(bench.footprint(&with.footprint_id).models.len(), 1);
}

#[test]
fn long_and_device_names_make_files_and_a_failed_write_leaves_none() {
    let bench = Bench::new("names");
    std::fs::create_dir(bench.root.join("project/fp-lib-table")).unwrap();
    let failed = import_part(&bench.fetcher, &bench.library, &PartNumber::parse("C900007").unwrap(), ImportOptions::default()).unwrap_err();
    assert!(matches!(failed, PartError::Library { .. }), "{failed}");
    let left: Vec<_> = std::fs::read_dir(bench.root.join("project")).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(left.len(), 2, "{left:?}");
    std::fs::remove_dir(bench.root.join("project/fp-lib-table")).unwrap();
    let report = bench.import("C900007");
    assert!(report.footprint_id.split_once(':').unwrap().1.len() <= NAME_BYTES);
    let model = report.model.unwrap();
    assert!(model.rsplit('/').next().unwrap().starts_with("_CON_"), "{model}");
}

#[test]
fn search_puts_the_asked_part_first_and_leaves_out_listings_without_a_drawing() {
    let mut result = parse_search(SEARCH, "the search").unwrap();
    rank(&mut result, "STM32F103VET6");
    assert!(result.exact);
    assert_eq!(result.total, 3);
    let numbers: Vec<&str> = result.parts.iter().map(|part| part.number.as_str()).collect();
    assert_eq!(numbers, ["C800004", "C800002", "C800001"]);
    assert!(!result.parts[0].description.contains(['\u{3001}', '\u{2103}']), "{}", result.parts[0].description);
    rank(&mut result, "STM32F4");
    assert!(!result.exact);
}

#[test]
fn failures_name_the_part_and_write_nothing() {
    let bench = Bench::new("failures");
    let import = |number: &str| import_part(&bench.fetcher, &bench.library, &PartNumber::parse(number).unwrap(), ImportOptions::default()).unwrap_err();
    assert!(matches!(import("C999999"), PartError::Offline { .. }));
    std::fs::write(bench.root.join("cache/component/C404.json"), br#"{"success":false,"code":404,"message":"Component not found"}"#).unwrap();
    assert_eq!(import("C404"), PartError::NotFound("C404".to_string()));
    std::fs::write(bench.root.join("cache/component/C500.json"), b"<html>busy</html>").unwrap();
    let corrupt = import("C500");
    assert!(matches!(corrupt, PartError::BadResponse { .. }));
    assert!(corrupt.to_string().contains("`kelvin lib import C500 --refresh`"), "{corrupt}");
    assert!(!bench.library.symbol_file().exists());
    assert!(matches!(search(&bench.fetcher, "never searched", 5), Err(PartError::Offline { .. })));
    assert_eq!(search(&bench.fetcher, "  ", 5), Err(PartError::EmptyQuery));
    for bad in ["", "25804", "C", "CX1", "C0603", "C25804; rm"] {
        assert!(matches!(PartNumber::parse(bad), Err(PartError::BadNumber(_))), "{bad:?}");
    }
    assert_eq!(PartNumber::parse(" https://www.lcsc.com/product-detail/C25804.html?s=1 ").unwrap().as_str(), "C25804");
    let missing = PartLibrary::open(&bench.root.join("nowhere")).unwrap_err().to_string();
    assert!(missing.contains("nowhere") && missing.contains("does not exist"), "{missing}");
}

const QFN: &str = r#"{"type":"qfn","pins":8,"pins_x":0,"pitch":0.5,"span":[3.0,3.0],"lead_length":[0.3,0.5],"lead_width":[0.18,0.3],"exposed_pad":[1.6,2.4],"thermal_vias":[2,3,0.2]}"#;

#[test]
fn thermal_vias_join_the_exposed_pad_and_keep_the_footprint_smd() {
    let bench = Bench::new("vias");
    let pins: Vec<(String, String, &str)> = (1..=9).map(|n| (n.to_string(), format!("P{n}"), "passive")).collect();
    let pins: Vec<(&str, &str, &str)> = pins.iter().map(|(a, b, c)| (a.as_str(), b.as_str(), *c)).collect();
    let report = create_part(&bench.library, &parse_spec(&spec(QFN, &pins)).unwrap(), false).unwrap();
    assert!(report.verification.clean(), "{:?}", report.verification);
    assert!(report.footprint_id.ends_with("_ThermalVias"), "{}", report.footprint_id);
    let footprint = bench.footprint(&report.footprint_id);
    assert_eq!(footprint.pads.iter().filter(|pad| pad.attribute == PadAttrib::Pth && pad.number == "9").count(), 6);
    assert_eq!(footprint.attributes & FP_SMD, FP_SMD);
    let bare = QFN.replace(r#""exposed_pad":[1.6,2.4],"#, "");
    let refused = create_part(&bench.library, &parse_spec(&spec(&bare, &pins)).unwrap(), false).unwrap_err().to_string();
    assert!(refused.contains("needs package.exposed_pad"), "{refused}");
}

fn spec(package: &str, pins: &[(&str, &str, &str)]) -> String {
    let pins: Vec<String> = pins.iter().map(|(number, name, kind)| format!(r#"{{"number":"{number}","name":"{name}","type":"{kind}"}}"#)).collect();
    format!(r#"{{"mpn":"TEST-1","package":{package},"pins":[{}]}}"#, pins.join(","))
}

const SOT: &str = r#"{"type":"sot","pins":3,"pitch":0.95,"span":[2.1,2.64],"body":[1.3,2.9],"lead_length":[0.3,0.6],"lead_width":[0.3,0.5]}"#;

#[test]
fn a_created_part_passes_both_checkers_and_round_trips() {
    let bench = Bench::new("create");
    let text = spec(SOT, &[("1", "GND", "power_in"), ("2", "VOUT", "power_out"), ("3", "VIN", "power_in")]);
    let report = create_part(&bench.library, &parse_spec(&text).unwrap(), false).unwrap();
    assert!(report.verification.clean(), "{:?}", report.verification);
    assert_eq!(report.footprint_id, "kelvin-parts:SOT-23");
    assert_eq!(bench.pad_centres(&report.footprint_id), [("1".to_string(), -0.94, -0.95), ("2".to_string(), -0.94, 0.95), ("3".to_string(), 0.94, 0.0)]);

    let symbols = std::fs::read_to_string(bench.library.symbol_file()).unwrap();
    assert_eq!(write_symbol_lib(&parse_symbol_lib(&symbols).unwrap()), symbols);

    let again = create_part(&bench.library, &parse_spec(&text).unwrap(), false).unwrap_err();
    assert!(again.to_string().contains("--replace"), "{again}");
    let wider = text.replace("[2.1,2.64]", "[2.7,3.0]");
    let replaced = create_part(&bench.library, &parse_spec(&wider).unwrap(), true).unwrap();
    assert_eq!(replaced.footprint_id, "kelvin-parts:SOT-23");
    assert_eq!(std::fs::read_dir(bench.library.footprint_dir()).unwrap().count(), 1);
}

#[test]
fn a_spec_that_disagrees_with_its_package_is_refused_by_name() {
    let bench = Bench::new("refuse");
    let refused = |text: String| parse_spec(&text).and_then(|spec| create_part(&bench.library, &spec, false)).unwrap_err().to_string();
    let missing = refused(spec(SOT, &[("1", "A", "passive"), ("2", "B", "passive")]));
    assert!(missing.contains("pads 3 have no pin"), "{missing}");
    let extra = refused(spec(SOT, &[("1", "A", "passive"), ("2", "B", "passive"), ("3", "C", "passive"), ("4", "D", "passive")]));
    assert!(extra.contains("pins 4 have no pad"), "{extra}");
    let twice = refused(spec(SOT, &[("1", "A", "passive"), ("1", "B", "passive"), ("3", "C", "passive")]));
    assert!(twice.contains("appear twice: 1"), "{twice}");
    let kind = refused(spec(SOT, &[("1", "A", "power"), ("2", "B", "passive"), ("3", "C", "passive")]));
    assert!(kind.contains("power_in"), "{kind}");
    let unknown = refused(spec(SOT, &[("1", "A", "passive")]).replace("\"mpn\"", "\"mnp\""));
    assert!(unknown.contains("mnp"), "{unknown}");
    assert!(!bench.library.symbol_file().exists());
}

#[test]
fn a_pin_takes_the_number_easyeda_shows_and_links_to_its_pad() {
    let pin = |spice: &str, shown: &str| format!("P~show~0~{spice}~370~290~180~rep9~0^^370~290^^M370,290 h10~#8D2323^^1~383~293~0~NAME~start~~~#8D2323^^1~374~289~0~{shown}~end~~~#8D2323^^0~377~290^^0~M 380 293 L 383 290 L 380 287");
    let sheet = |shapes: Vec<String>| serde_json::json!({ "head": { "x": 0, "y": 0, "c_para": {} }, "shape": shapes });
    let reply = serde_json::json!({
        "success": true,
        "result": {
            "title": "socket",
            "dataStr": sheet(vec![pin("9", "CD"), pin("2", "0"), pin("3", "3"), pin("4", "")]),
            "packageDetail": { "title": "package", "dataStr": sheet(vec!["PAD~RECT~0~0~1~1~1~~CD~0~0 0~0~gge1~0~~Y~0~0~0.4~0,0".to_string()]) }
        }
    });
    let component = super::easyeda::parse_component(reply.to_string().as_bytes(), &PartNumber::parse("C393941").unwrap()).unwrap();
    let numbers: Vec<String> = component.units[0].pins().map(|pin| pin.number).collect();
    assert_eq!(numbers, ["CD", "0", "3", "4"]);
}
