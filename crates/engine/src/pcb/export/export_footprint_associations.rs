// Port of KiCad 10.0.8 pcbnew/exporters/export_footprint_associations.cpp (RecreateCmpFile).

use std::fmt::Write as _;
use std::path::Path;

use crate::pcb::board::Board;

use super::DateTime;

pub fn recreate_cmp_file(board: &Board, full_cmp_file_name: &Path) -> std::io::Result<()> {
    crate::richio::write_text_output(full_cmp_file_name, cmp_file_text(board, &DateTime::now()).as_bytes())
}

fn cmp_file_text(board: &Board, date: &DateTime) -> String {
    let mut text = format!("Cmp-Mod V01 Created by PcbNew   date = {}\n", date.iso8601());
    for footprint in &board.footprints {
        text.push_str("\nBeginCmp\n");
        let _ = writeln!(text, "TimeStamp = {}", footprint.uuid);
        let _ = writeln!(text, "Path = {}", footprint.path);
        let reference = footprint.reference();
        let _ = writeln!(text, "Reference = {};", if reference.is_empty() { "[NoRef]" } else { reference });
        let value = footprint.value();
        let _ = writeln!(text, "ValeurCmp = {};", if value.is_empty() { "[NoVal]" } else { value });
        let _ = writeln!(text, "IdModule  = {};", footprint.fpid.format());
        text.push_str("EndCmp\n");
    }
    text.push_str("\nEndListe\n");
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cmp_file_of_custom_fields() {
        let reference = std::env::var("KELVIN_REF").expect("KELVIN_REF names the reference directory");
        let source = std::fs::read_to_string(Path::new(&reference).join("kicad/qa/data/pcbnew/custom_fields.kicad_pcb")).unwrap();
        let board = crate::pcb::parse_board(&source).unwrap();
        let date = DateTime { year: 2026, month: 11, day: 19, hour: 1, minute: 2, second: 3 };
        let expected = "Cmp-Mod V01 Created by PcbNew   date = 2026-11-19T01:02:03\n\
            \nBeginCmp\n\
            TimeStamp = 31e64d6a-f88c-4e7b-96a7-e658bb2d65e4\n\
            Path = /ebd12d3c-779b-42b9-beee-e5481760d2bb\n\
            Reference = J1;\n\
            ValeurCmp = Conn_01x02;\n\
            IdModule  = Connector_JST:JST_XH_B2B-XH-A_1x02_P2.50mm_Vertical;\n\
            EndCmp\n\
            \nBeginCmp\n\
            TimeStamp = 42777b9c-6a01-47f9-94ba-51a18313ba4c\n\
            Path = /8e574303-eef9-471f-8bf9-dbda319f7a68\n\
            Reference = R1;\n\
            ValeurCmp = R;\n\
            IdModule  = Resistor_SMD:R_1206_3216Metric;\n\
            EndCmp\n\
            \nEndListe\n";
        assert_eq!(cmp_file_text(&board, &date), expected);
    }
}
