use std::path::PathBuf;

use kelvin_engine::jobs::{ExportSchPlot, SchNetlistFormat, SchPlotFormat};
use kelvin_engine::pcb::drc::job::schematic_netlist;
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
fn a_project_from_before_netclass_patterns_keeps_its_net_classes_in_the_netlist() {
    let netlist = export_file(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/weird/old_net_classes/old.kicad_sch"), SchNetlistFormat::KicadSexpr, &[]).unwrap();
    let class: Vec<&str> = netlist.lines().map(str::trim).filter(|line| line.starts_with("(class ")).collect();
    assert_eq!(class, ["(class \"Power,Default\")"]);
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
