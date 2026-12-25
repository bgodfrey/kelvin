use std::path::Path;

use crate::pcb::model3d::idf_outlines::read_component_outline;
use crate::project::env_vars::Environment;

use super::*;

const BOARD: &str = r#"(kicad_pcb (version 20260206) (generator "pcbnew") (generator_version "10.0")
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(setup)
	(net 0 "")
	(footprint "J" (layer "F.Cu") (at 130 70) (attr through_hole)
		(property "Reference" "J1" (at 0 0 0) (layer "F.SilkS") (effects (font (size 1 1))))
		(property "Value" "Conn" (at 0 0 0) (layer "F.Fab") (effects (font (size 1 1))))
		(pad "1" thru_hole circle (at 0 0) (size 2 2) (drill 1) (layers "*.Cu" "*.Mask"))
		(pad "" np_thru_hole circle (at -5 0) (size 3.2 3.2) (drill 3.2) (layers "*.Cu" "*.Mask"))
		(pad "2" thru_hole oval (at 5 0) (size 1.2 2.2) (drill oval 0.6 1.6) (layers "*.Cu" "*.Mask")))
	(gr_rect (start 100 50) (end 140 80) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
	(gr_circle (center 110 60) (end 112 60) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000002"))
)"#;

const DATE: DateTime = DateTime { year: 2026, month: 1, day: 5, hour: 4, minute: 8, second: 0 };

fn export(unit: IdfUnit) -> IdfFiles {
    let board = crate::pcb::parse_board(BOARD).expect("the test board parses");
    let (x_ref, y_ref) = board_reference_point(&board);
    assert_eq!((x_ref, y_ref), (120.0, 65.0));
    let options = IdfOptions { unit, x_ref, y_ref, include_unspecified: true, include_dnp: true };
    let resolver = FilenameResolver::new(Environment::from_process(), None);
    let models = IdfModels { resolver: &resolver, footprint_libraries: &[] };
    export_idf3(&board, Path::new("D:/boards/idf.kicad_pcb"), &options, &models, &DATE).expect("the board exports")
}

#[test]
fn the_board_file_keeps_kicads_outline_rules() {
    let files = export(IdfUnit::Mm);
    assert_eq!(files.library, ".HEADER\nLIBRARY_FILE 3.0 \"Created by KiCad 10.0.8-kelvin\" 2026/00/5.4:8:0 1\n.END_HEADER\n\n");
    let expected = "\
.HEADER
BOARD_FILE 3.0 \"Created by KiCad 10.0.8-kelvin\" 2026/00/5.4:8:0 1
\"idf.kicad_pcb\" MM
.END_HEADER

.BOARD_OUTLINE UNOWNED
1.60000
0 -20.00000 115.00000 0
0 20.00000 115.00000 0
0 20.00000 145.00000 0
0 -20.00000 145.00000 0
0 -20.00000 115.00000 0
1 -10.00000 5.00000 0
1 -12.00000 5.00000 360
2 15.30000 -4.50000 0
2 15.30000 -5.50000 0
2 14.70000 -5.50000 -180.000
2 14.70000 -4.50000 0
2 15.30000 -4.50000 -180.000
.END_BOARD_OUTLINE

.DRILLED_HOLES
1.000 10.00000 -5.00000 PTH \"J1\" PIN ECAD
3.200 5.00000 -5.00000 NPTH \"J1\" MTG ECAD
.END_DRILLED_HOLES

";
    assert_eq!(files.board, expected);
}

#[test]
fn thou_scales_every_length() {
    let files = export(IdfUnit::Thou);
    assert!(files.board.contains("\"idf.kicad_pcb\" THOU\n.END_HEADER\n\n.BOARD_OUTLINE UNOWNED\n63.0\n0 -787.4 4527.6 0\n"));
    assert!(files.board.contains("\n39.4 393.7 -196.9 PTH \"J1\" PIN ECAD\n"));
}

const BOX_OUTLINE: &str = "# Hand-made for Kelvin
.ELECTRICAL
\"BOX\" \"PART1\" MM 2.5
0 0 0 0
0 4 0 0
0 4 3 0
0 0 3 0
0 0 0 0
PROP \"VENDOR\" \"Kelvin\"
PROP \"COLOR\" \"BLACK\"
.END_ELECTRICAL
";

const CAN_OUTLINE: &str = ".MECHANICAL
\"CAN\" \"TALL\" THOU 100
0 0 0 0
0 200 0 0
0 200 100 0
0 0 100 0
0 0 0 0
.END_MECHANICAL
";

fn footprint_with_model(reference: &str, layer: &str, at: &str, model: &str, offset: &str, rotate_z: f64) -> String {
    format!(
        "(footprint \"M\" (layer \"{layer}\") (at {at}) (attr smd)
		(property \"Reference\" \"{reference}\" (at 0 0 0) (layer \"F.SilkS\") (effects (font (size 1 1))))
		(property \"Value\" \"V\" (at 0 0 0) (layer \"F.Fab\") (effects (font (size 1 1))))
		(model \"{model}\" (offset (xyz {offset})) (scale (xyz 1 1 1)) (rotate (xyz 0 0 {rotate_z}))))
"
    )
}

fn board_with(footprints: &[String]) -> String {
    format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\")
	(paper \"A4\")
	(layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))
	(setup)
	(net 0 \"\")
	{}
	(gr_rect (start 100 50) (end 140 80) (stroke (width 0.1) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"00000000-0000-0000-0000-000000000001\"))
)",
        footprints.join("\t")
    )
}

fn export_models(directory: &str, files: &[(&str, &str)], footprints: &[String]) -> Result<IdfFiles, ExportError> {
    let folder = crate::test_ref::scratch(directory);
    for (name, text) in files {
        std::fs::write(folder.join(name), text).expect("the outline file is written");
    }
    let folder_text = folder.to_string_lossy().replace('\\', "/");
    let text = board_with(&footprints.iter().map(|footprint| footprint.replace("{DIR}", &folder_text)).collect::<Vec<_>>());
    let board = crate::pcb::parse_board(&text).expect("the test board parses");
    let options = IdfOptions { unit: IdfUnit::Mm, x_ref: 120.0, y_ref: 65.0, include_unspecified: true, include_dnp: true };
    let resolver = FilenameResolver::new(Environment::from_process(), None);
    let models = IdfModels { resolver: &resolver, footprint_libraries: &[] };
    export_idf3(&board, Path::new("D:/boards/idf.kicad_pcb"), &options, &models, &DATE)
}

#[test]
fn idf_export_model_cases() {
    let cases: [(&str, fn()); 4] = [
        ("idf_models_become_library_outlines_and_placements", || {
            let top = footprint_with_model("J2", "F.Cu", "130 70 90", "{DIR}/box.idf", "1 2 0.5", 30.0);
            let bottom = footprint_with_model("B1", "B.Cu", "110 60 30", "{DIR}/can.idf", "1 0 0.5", 10.0);
            let files = export_models("kelvin-idf-models", &[("box.idf", BOX_OUTLINE), ("can.idf", CAN_OUTLINE)], &[top, bottom]).expect("the board exports");
            let expected_library = "\
.HEADER
LIBRARY_FILE 3.0 \"Created by KiCad 10.0.8-kelvin\" 2026/00/5.4:8:0 1
.END_HEADER

# Hand-made for Kelvin
.ELECTRICAL
\"BOX\" \"PART1\" MM 2.50000
0 0.00000 0.00000 0
0 4.00000 0.00000 0
0 4.00000 3.00000 0
0 0.00000 3.00000 0
0 0.00000 0.00000 0
PROP \"COLOR\" \"BLACK\"
PROP \"VENDOR\" \"Kelvin\"
.END_ELECTRICAL

.MECHANICAL
\"CAN\" \"TALL\" THOU 100.0
0 0.0 0.0 0
0 200.0 0.0 0
0 200.0 100.0 0
0 0.0 100.0 0
0 0.0 0.0 0
.END_MECHANICAL

";
            assert_eq!(files.library, expected_library);
            let expected_placement = "\
.PLACEMENT
\"CAN\" \"TALL\" B1
-10.86603 5.50000 0.500 160.000 BOTTOM ECAD
\"BOX\" \"PART1\" J2
8.00000 -4.00000 0.500 120.000 TOP ECAD
.END_PLACEMENT
";
            assert!(files.board.ends_with(&format!(".END_DRILLED_HOLES\n\n{expected_placement}")), "{}", files.board);
        }),
        ("a_reference_without_text_gets_a_numbered_placement_name", || {
            let footprint = footprint_with_model("", "F.Cu", "120 65", "{DIR}/box.idf", "0 0 0", 0.0);
            let files = export_models("kelvin-idf-norefdes", &[("box.idf", BOX_OUTLINE)], &[footprint]).expect("the board exports");
            assert!(files.board.ends_with(".PLACEMENT\n\"BOX\" \"PART1\" NOREFDES\n0.00000 0.00000 0.000 0.000 TOP ECAD\n.END_PLACEMENT\n"), "{}", files.board);
        }),
        ("two_footprints_with_one_reference_at_different_places_conflict", || {
            let first = footprint_with_model("U1", "F.Cu", "120 65", "{DIR}/box.idf", "0 0 0", 0.0);
            let second = footprint_with_model("U1", "F.Cu", "121 65", "{DIR}/box.idf", "0 0 0", 0.0);
            let error = export_models("kelvin-idf-conflict", &[("box.idf", BOX_OUTLINE)], &[first, second]).expect_err("the references conflict");
            assert_eq!(
                error.message,
                "* export_idf.cpp:566:idf_export_footprint():\n* conflicting Reference Designator 'U1'\n* X loc: 1 vs. 0\n* Y loc: 0 vs. 0\n* angle: 0 vs. 0\n* TOP vs. TOP"
            );
        }),
        ("two_files_with_one_geometry_and_part_but_different_shapes_are_refused", || {
            let other = BOX_OUTLINE.replace("0 4 3 0", "0 5 3 0");
            let first = footprint_with_model("U1", "F.Cu", "120 65", "{DIR}/box.idf", "0 0 0", 0.0);
            let second = footprint_with_model("U2", "F.Cu", "121 65", "{DIR}/other.idf", "0 0 0", 0.0);
            let error = export_models("kelvin-idf-duplicate", &[("box.idf", BOX_OUTLINE), ("other.idf", &other)], &[first, second]).expect_err("the shapes differ");
            assert!(error.message.contains("duplicate UID for different Component Outlines: 'BOX_PART1'"), "{}", error.message);
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn the_outlines_in_kicads_example_library_read_and_survive_a_write_and_read() {
    let reference = std::env::var("KELVIN_REF").expect("KELVIN_REF names the reference directory");
    let path = Path::new(&reference).join("kicad/utils/idftools/idf_examples/test_idf2.emp");
    let text = std::fs::read_to_string(&path).expect("the example library exists");
    let body = text.split_once(".END_HEADER\n\n").expect("the library has a header").1;
    let sections: Vec<&str> = body.split_inclusive("\n\n").collect();
    assert_eq!(sections.len(), 16);
    for section in sections {
        let mut outline = read_component_outline(section).expect("the section reads");
        let header = section.lines().find(|line| line.starts_with('"')).expect("the section has a name line");
        assert!(header.starts_with(&format!("\"{}\" \"{}\" ", outline.geometry, outline.part)), "{header}");
        assert_eq!(outline.comp_type, CompType::Elec);
        assert!(!outline.comments.is_empty());
        let mut written = String::new();
        write_component_outline(&mut written, &mut outline).expect("the section writes");
        let again = read_component_outline(&written).expect("the written section reads");
        assert_eq!((again.geometry, again.part, again.unit, again.comments, again.props), (outline.geometry, outline.part, outline.unit, outline.comments, outline.props));
        assert!((again.thickness - outline.thickness).abs() < 1e-9, "{header}");
        assert_eq!(again.outlines.len(), outline.outlines.len(), "{header}");
    }
}
