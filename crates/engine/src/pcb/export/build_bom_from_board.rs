// Port of KiCad 10.0.8 pcbnew/build_BOM_from_board.cpp (GenBOMFileFromBoard).

use std::fmt::Write as _;

use crate::geom::stl_sort;
use crate::pcb::board::Board;
use crate::pcb::footprint::{FP_EXCLUDE_FROM_BOM, LibId};
use crate::pcb::text::FieldId;
use crate::pcb::text_vars::field_shown_text;
use crate::sch::lib_symbol::str_num_cmp_ignore_case;

#[derive(Clone)]
struct BomEntry<'a> {
    refs: Vec<String>,
    val: String,
    raw_val: &'a str,
    fpid: &'a LibId,
    count: i32,
}

pub fn gen_bom_file_from_board(board: &Board) -> Option<String> {
    if board.footprints.is_empty() {
        return None;
    }
    let mut text = String::from("\"Id\";\"Designator\";\"Footprint\";\"Quantity\";\"Designation\";\"Supplier and ref\";\n");
    let mut list: Vec<BomEntry> = Vec::new();
    for footprint in &board.footprints {
        if footprint.attributes & FP_EXCLUDE_FROM_BOM != 0 {
            continue;
        }
        let reference = field_shown_text(board, footprint, footprint.field(FieldId::Reference), 0);
        match list.iter_mut().find(|entry| entry.raw_val == footprint.value() && *entry.fpid == footprint.fpid) {
            Some(entry) => {
                entry.refs.push(reference);
                entry.count += 1;
            }
            None => list.push(BomEntry {
                refs: vec![reference],
                val: field_shown_text(board, footprint, footprint.field(FieldId::Value), 0),
                raw_val: footprint.value(),
                fpid: &footprint.fpid,
                count: 1,
            }),
        }
    }
    for entry in &mut list {
        stl_sort::sort_by(&mut entry.refs, |lhs, rhs| str_num_cmp_ignore_case(lhs, rhs).is_lt());
    }
    stl_sort::sort_by(&mut list, |lhs, rhs| str_num_cmp_ignore_case(&lhs.refs[0], &rhs.refs[0]).is_lt());
    for (index, entry) in list.iter().enumerate() {
        let _ = writeln!(text, "{};\"{}\";\"{}\";{};\"{}\";;;", index + 1, entry.refs.join(", "), entry.fpid.item, entry.count, entry.val);
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bom_of_issue2528() {
        let reference = std::env::var("KELVIN_REF").expect("KELVIN_REF names the reference directory");
        let source = std::fs::read_to_string(std::path::Path::new(&reference).join("kicad/qa/data/pcbnew/issue2528.kicad_pcb")).unwrap();
        let board = crate::pcb::parse_board(&source).unwrap();
        let expected = "\"Id\";\"Designator\";\"Footprint\";\"Quantity\";\"Designation\";\"Supplier and ref\";\n\
            1;\"Q1\";\"SOT-223\";1;\"Q_NPN_Darlington_ECBC\";;;\n\
            2;\"R1, R5\";\"R_0805_2012Metric_Pad1.15x1.50mm_HandSolder\";2;\"10k\";;;\n\
            3;\"R2\";\"R_0805_2012Metric_Pad1.15x1.50mm_HandSolder\";1;\"1k\";;;\n\
            4;\"R3\";\"R_0805_2012Metric_Pad1.15x1.50mm_HandSolder\";1;\"100R\";;;\n\
            5;\"R4\";\"R_0805_2012Metric_Pad1.15x1.50mm_HandSolder\";1;\"10R\";;;\n";
        assert_eq!(gen_bom_file_from_board(&board).as_deref(), Some(expected));
    }

}
