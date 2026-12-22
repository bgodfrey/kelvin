use std::path::PathBuf;

use kelvin_engine::jobs::{ExportSchPlot, RPT_SEVERITY_ERROR, RPT_SEVERITY_EXCLUSION, RPT_SEVERITY_WARNING, SchNetlistFormat, SchPlotFormat};
use kelvin_engine::pcb::drc::job::schematic_netlist;
use kelvin_engine::sch::erc::describe::Units;
use kelvin_engine::sch::erc::json_report_file;
use kelvin_engine::sch::load_schematic;
use kelvin_engine::sch::netlist::export_file;
use kelvin_engine::sch::plot::job::{open_session, run_export};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/weird/sheet_recursion").join(name)
}

fn counts(name: &str) -> (usize, usize) {
    let file = fixture(name);
    let hierarchy = load_schematic(&file, "").unwrap().hierarchy.len();
    let mut job = ExportSchPlot::new(SchPlotFormat::Svg);
    job.plot.filename = file.to_string_lossy().into_owned();
    (hierarchy, open_session(&job).unwrap().plot_sheets().len())
}

#[test]
fn a_sheet_that_includes_itself_is_listed_once_and_not_plotted() {
    assert_eq!(counts("self.kicad_sch"), (2, 1));
}

#[test]
fn a_sheet_pair_loop_keeps_the_empty_sheet_and_does_not_plot_it() {
    assert_eq!(counts("pair.kicad_sch"), (4, 3));
}

#[test]
fn a_sheet_file_that_names_no_file_keeps_its_last_part() {
    let netlist = export_file(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/weird/sheet_files/folders.kicad_sch"), SchNetlistFormat::KicadSexpr, &[]).unwrap();
    let sources: Vec<&str> = netlist.lines().map(str::trim).filter(|line| line.starts_with("(source")).skip(1).collect();
    assert_eq!(sources, ["(source \"folders.kicad_sch\")", "(source)", "(source \".\")"]);
}

#[test]
fn a_removed_recursive_sheet_leaves_the_plot_order_that_the_item_tree_has_after_removal() {
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("self_first");
    std::fs::create_dir_all(&out).unwrap();
    let mut job = ExportSchPlot::new(SchPlotFormat::Svg);
    job.plot.filename = fixture("self_first.kicad_sch").to_string_lossy().into_owned();
    job.base.output_path = format!("{}/", out.display());
    run_export(&job).unwrap();
    let svg = std::fs::read_to_string(out.join("self_first.svg")).unwrap();
    let mut words = ["one", "two", "three"];
    words.sort_by_key(|word| svg.find(&format!("<desc>{word}</desc>")).unwrap());
    assert_eq!(words, ["three", "one", "two"]);
}

#[test]
fn a_project_from_before_netclass_patterns_keeps_its_net_classes_in_the_netlist() {
    let netlist = export_file(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/weird/old_net_classes/old.kicad_sch"), SchNetlistFormat::KicadSexpr, &[]).unwrap();
    let class: Vec<&str> = netlist.lines().map(str::trim).filter(|line| line.starts_with("(class ")).collect();
    assert_eq!(class, ["(class \"Power,Default\")"]);
}

#[test]
fn a_schematic_without_a_project_file_names_its_root_sheet_file_relative_to_the_working_directory() {
    let netlist = export_file(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/weird/no_project/alone.kicad_sch"), SchNetlistFormat::KicadSexpr, &[]).unwrap();
    let values: Vec<&str> = netlist.lines().map(str::trim).filter(|line| line.contains("alone.kicad_sch") && line.starts_with("(value")).collect();
    assert_eq!(values, ["(value \"tests/data/weird/no_project/alone.kicad_sch\")"]);
}

fn erc_descriptions(name: &str, code: &str) -> Vec<(bool, String)> {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/weird").join(name);
    let severities = RPT_SEVERITY_ERROR | RPT_SEVERITY_WARNING | RPT_SEVERITY_EXCLUSION;
    let report: serde_json::Value = serde_json::from_str(&json_report_file(&file, severities, Units::Mm).unwrap()).unwrap();
    let violations = report["sheets"].as_array().unwrap().iter().flat_map(|sheet| sheet["violations"].as_array().unwrap());
    violations
        .filter(|violation| violation["type"] == code)
        .map(|violation| (violation["excluded"] == true, violation["items"][0]["description"].as_str().unwrap().to_string() + " / " + violation["description"].as_str().unwrap()))
        .collect()
}

#[test]
fn an_excluded_violation_is_listed_as_the_marker_restored_from_the_project() {
    let listed = erc_descriptions("restored_marker.kicad_sch", "multiple_net_names");
    assert_eq!(listed, [(true, "Label 'ALPHA' / More than one name given to this bus or net".to_string())]);
}

#[test]
fn an_unresolved_variable_exclusion_restores_only_when_it_names_a_child_text() {
    let listed = erc_descriptions("text_exclusions.kicad_sch", "unresolved_variable");
    assert_eq!(
        listed,
        [
            (false, "Graphic Text '${NOPE}' / Unresolved text variable".to_string()),
            (true, "Field Note 'plain' / Unresolved text variable".to_string()),
        ]
    );
}

#[test]
fn the_parity_netlist_keeps_two_sheets_with_one_page_number_in_position_order() {
    let netlist = schematic_netlist(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/weird/equal_pages/root.kicad_sch")).unwrap();
    let references: Vec<&str> = netlist.components.iter().map(|component| component.reference.as_str()).collect();
    assert_eq!(references, ["R2", "R1"]);
}

#[test]
fn synth_modules_wires_plot_in_kicads_order_when_exclusion_markers_take_part_in_the_sort() {
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("marker_plot_order");
    std::fs::create_dir_all(&out).unwrap();
    let mut job = ExportSchPlot::new(SchPlotFormat::Svg);
    job.plot.filename = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/weird/marker_plot_order.kicad_sch").to_string_lossy().into_owned();
    job.plot.plot_drawing_sheet = false;
    job.base.output_path = format!("{}/", out.display());
    run_export(&job).unwrap();
    let svg = std::fs::read_to_string(out.join("marker_plot_order.svg")).unwrap();
    let wires: Vec<i32> = svg
        .split("<path d=\"M")
        .skip(1)
        .map(|path| {
            let mut start = path.split_whitespace().map(|word| word.parse::<f64>().unwrap());
            let (x, y) = (start.next().unwrap(), start.next().unwrap());
            ((y - 25.4) / 25.4).round() as i32 * 10 + ((x - 20.0) / 25.4).round() as i32
        })
        .collect();
    assert_eq!(wires, [3, 4, 13, 14, 24, 8, 9, 18, 19, 29, 0, 1, 10, 11, 20, 21, 28, 5, 6, 15, 16, 25, 26, 2, 12, 22, 23, 7, 17, 27]);
}

fn plot_of(name: &str) -> String {
    let test = std::thread::current().name().unwrap_or_default().to_string();
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test);
    std::fs::create_dir_all(&out).unwrap();
    let mut job = ExportSchPlot::new(SchPlotFormat::Svg);
    job.plot.filename = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/data/weird/{name}.kicad_sch")).to_string_lossy().into_owned();
    job.plot.plot_drawing_sheet = false;
    job.base.output_path = format!("{}/", out.display());
    run_export(&job).unwrap();
    std::fs::read_to_string(out.join(format!("{name}.svg"))).unwrap()
}

#[test]
fn librevna_global_labels_plot_in_kicads_order_when_intersheet_references_are_shown() {
    let svg = plot_of("intersheet_order");
    let labels: Vec<&str> = svg.split("<desc>n").skip(1).map(|rest| &rest[..2]).collect();
    assert_eq!(labels, ["07", "10", "02", "03", "06", "11", "05", "08", "00", "01", "04", "09"]);
}

#[test]
fn a_root_sheet_global_label_with_no_stored_reference_field_gets_it_placed_beside_the_label_as_kicad_does() {
    assert!(plot_of("intersheet_order").contains("<text x=\"58.7820\" y=\"26.1258\""));
}

#[test]
fn librevna_attenuator_sheet_sizes_a_loading_reference_field_with_a_question_mark_as_kicad_does() {
    let svg = plot_of("loading_refs");
    let labels: Vec<&str> = svg.split("<desc>n").skip(1).map(|rest| &rest[..2]).collect();
    assert_eq!(labels.join(" "), "00 05 10 11 13 19 20 01 02 06 07 08 09 23 04 12 14 16 18 03 15 17 21 22");
}

#[test]
fn oresat_c3_plots_of_a_sheet_named_with_a_colon_are_real_files_on_windows() {
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("colon_sheet");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    let mut job = ExportSchPlot::new(SchPlotFormat::Svg);
    job.plot.filename = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/weird/colon_sheet/colon.kicad_sch").to_string_lossy().into_owned();
    job.base.output_path = format!("{}/", out.display());
    run_export(&job).unwrap();
    let sheet = if cfg!(windows) { "colon-SIP_ A.svg" } else { "colon-SIP: A.svg" };
    let mut files: Vec<String> = std::fs::read_dir(&out).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    files.sort();
    assert_eq!(files, [sheet, "colon.svg"]);
    assert!(std::fs::read_to_string(out.join(sheet)).unwrap().contains("colon-SIP: A.svg"));
}

#[test]
fn zynq_som_sizes_a_current_date_text_with_the_date_while_the_sheet_loads() {
    let svg = plot_of("loading_date");
    let labels: Vec<&str> = svg.split("<desc>n").skip(1).map(|rest| &rest[..2]).collect();
    assert_eq!(labels, ["00", "08", "02", "10", "04", "06", "12"]);
}

#[cfg(unix)]
#[test]
fn a_current_date_and_time_come_from_the_local_clock_as_kicads_do() {
    if std::env::var_os("TZ").is_some_and(|zone| zone == "UTC-14") {
        let utc_hours = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() / 3600;
        assert_eq!(kelvin_engine::drawing_sheet::Clock::now().time_hh_mm_ss[..2], format!("{:02}", (utc_hours + 14) % 24));
        return;
    }
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "a_current_date_and_time_come_from_the_local_clock_as_kicads_do"])
        .env("TZ", "UTC-14")
        .output()
        .unwrap();
    assert!(child.status.success(), "{}", String::from_utf8_lossy(&child.stdout));
}

#[test]
fn a_bus_member_shared_with_a_scalar_port_stays_connected_in_both_sheet_orders() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/weird/hierarchical_bus");
    for root in ["source_first.kicad_sch", "sink_first.kicad_sch"] {
        let netlist = schematic_netlist(&dir.join(root)).unwrap();
        let net = |reference: &str, pin: &str| netlist.component_by_reference(reference).unwrap().net(pin).unwrap().net_name.as_str();
        assert_eq!(net("J1", "1"), net("J2", "1"), "{root}");
        assert_eq!(net("J1", "1"), net("J3", "1"), "{root}");
        assert_eq!(net("J1", "2"), net("J3", "2"), "{root}");
        assert_ne!(net("J1", "1"), net("J1", "2"), "{root}");
    }
}
