use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::sch::common::LibId;
use crate::sch::field::FieldId;
use crate::sch::lib_symbol::LibSymbol;

use super::connection::DatabaseConnection;
use super::sch_io_database::SchIoDatabase;

const DRIVER: &str = "Microsoft Access Text Driver (*.txt, *.csv)";
const PARTS: &str = "Part ID,Value,Cost,Symbols,Footprints\r\nR-1,10k,0.5,Device:R,Resistor_SMD:R_0603_1608Metric\r\nR-2,4k7,1.25,Device:R,Resistor_SMD:R_0402_1005Metric\r\nR-3,1M,,Device:R,\r\n";

fn scratch(name: &str) -> PathBuf {
    let directory = crate::test_ref::scratch(&format!("database-odbc-{name}"));
    std::fs::write(directory.join("Parts.csv"), PARTS).expect("the table is written");
    directory
}

fn connection_string(directory: &std::path::Path) -> String {
    format!("Driver={{{DRIVER}}};Dbq={};Extensions=asc,csv,tab,txt;", directory.to_string_lossy().replace('\\', "/"))
}

fn names(columns: &[&str]) -> BTreeSet<String> {
    columns.iter().map(|column| column.to_string()).collect()
}

fn connect(directory: &std::path::Path) -> Option<DatabaseConnection> {
    let mut dc = DatabaseConnection::new(&connection_string(directory), 2, false);
    if dc.connect() {
        return Some(dc);
    }
    println!("skipped: the ODBC driver {DRIVER:?} is not usable here: {}", dc.last_error());
    None
}

fn no_source(_: &LibId) -> Option<LibSymbol> {
    None
}

#[test]
fn a_text_source_connects_through_the_odbc_manager_and_reads_rows() {
    let directory = scratch("rows");
    let Some(mut dc) = connect(&directory) else { return };
    assert!(dc.is_connected());
    assert!(dc.cache_table_info("Parts.csv", &names(&["Part ID", "Value", "Cost"]), &BTreeSet::new()));

    let found = dc.select_one("Parts.csv", ("Part ID", "R-2"));
    assert!(found.is_some(), "R-2 is in the table: {}", dc.last_error());
    let row = found.expect("R-2 is in the table");
    assert_eq!(row.get("Value").map(String::as_str), Some("4k7"));
    assert_eq!(row.get("Cost").map(String::as_str), Some("1.25"));

    let row = dc.select_one("Parts.csv", ("Part ID", "R-3")).expect("R-3 is in the table");
    assert_eq!(row.get("Cost").map(String::as_str), Some(""), "an empty number is an empty string");

    let all = dc.select_all("Parts.csv", "Part ID").expect("the table is read");
    assert_eq!(all.len(), 3);

    assert!(dc.select_one("Parts.csv", ("Part ID", "R-9")).is_none());
    assert!(dc.is_connected());
    dc.disconnect();
    assert!(!dc.is_connected());
    let _ = std::fs::remove_dir_all(&directory);
}
