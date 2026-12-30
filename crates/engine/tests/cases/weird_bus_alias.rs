use std::path::PathBuf;

use kelvin_engine::jobs::SchNetlistFormat;
use kelvin_engine::sch::netlist::export_file;

#[test]
fn a_bus_alias_that_reaches_itself_expands_the_rest_of_its_members() {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/weird/bus_alias_cycle/cycle.kicad_sch");
    let netlist = export_file(&file, SchNetlistFormat::KicadSexpr, &[]).unwrap();
    assert!(netlist.starts_with("(export"), "{netlist}");
}
