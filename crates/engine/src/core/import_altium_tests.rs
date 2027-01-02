use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::import_altium_finish::among;
use super::import_any::{import_any, plain_note};
use crate::jobs::{RPT_SEVERITY_ERROR, RPT_SEVERITY_WARNING};
use crate::sch::erc::describe::Units;

const HEADER: &str = "|HEADER=Protel for Windows - Schematic Capture Ascii File Version 5.0\r\n";
const TWO: [&str; 15] = [
    "RECORD=31|SHEETSTYLE=5",
    "RECORD=1|LIBREFERENCE=RES 1/4W|PARTCOUNT=2|DISPLAYMODECOUNT=1|INDEXINSHEET=-1|OWNERPARTID=-1|LOCATION.X=300|LOCATION.Y=480|CURRENTPARTID=1|SOURCELIBRARYNAME=Parts.SchLib|UNIQUEID=AAAAAAAA",
    "RECORD=2|OWNERINDEX=1|OWNERPARTID=1|FORMALTYPE=1|ELECTRICAL=4|PINCONGLOMERATE=33|PINLENGTH=20|LOCATION.X=300|LOCATION.Y=480|NAME=2|DESIGNATOR=2",
    "RECORD=14|OWNERINDEX=1|OWNERPARTID=1|LOCATION.X=290|LOCATION.Y=460|CORNER.X=310|CORNER.Y=480|ISSOLID=F|LINEWIDTH=1",
    "RECORD=34|OWNERINDEX=1|OWNERPARTID=-1|LOCATION.X=300|LOCATION.Y=450|TEXT=R1|NAME=Designator",
    "RECORD=44|OWNERINDEX=1",
    "RECORD=45|OWNERINDEX=5|MODELNAME=r0805|MODELTYPE=PCBLIB|ISCURRENT=T",
    "RECORD=17|OWNERPARTID=-1|STYLE=2|LOCATION.X=200|LOCATION.Y=500|ORIENTATION=1|TEXT=+5|SHOWNETNAME=T",
    "RECORD=17|OWNERPARTID=-1|STYLE=4|LOCATION.X=400|LOCATION.Y=700|ORIENTATION=3|TEXT=GND|SHOWNETNAME=T",
    "RECORD=4|OWNERPARTID=-1|LOCATION.X=100|LOCATION.Y=700|TEXT==PROJ_Title",
    "RECORD=27|OWNERPARTID=-1|LINEWIDTH=1|LOCATIONCOUNT=2|X1=100|Y1=500|X2=200|Y2=500",
    "RECORD=27|OWNERPARTID=-1|LINEWIDTH=1|LOCATIONCOUNT=2|X1=200|Y1=500|X2=300|Y2=500",
    "RECORD=27|OWNERPARTID=-1|LINEWIDTH=1|LOCATIONCOUNT=2|X1=300|Y1=500|X2=400|Y2=500",
    "RECORD=29|OWNERPARTID=-1|LOCATION.X=200|LOCATION.Y=500",
    "RECORD=29|OWNERPARTID=-1|LOCATION.X=300|LOCATION.Y=500",
];
const BOARD: &str = "|RECORD=Board|KIND=Protel_Advanced_PCB|LAYER1NAME=Top Layer|LAYER1NEXT=2|LAYER2NAME=Bottom Layer|LAYER2NEXT=0\r\n|RECORD=Component|ID=0|LAYER=TOP|X=100mil|Y=100mil|PATTERN=R0805|ROTATION=0|SOURCEDESIGNATOR=R1|SOURCEFOOTPRINTLIBRARY=Parts.PcbLib\r\n|RECORD=Pad|COMPONENT=0|LAYER=TOP|NAME=2|X=100mil|Y=100mil|XSIZE=50mil|YSIZE=50mil|SHAPE=RECTANGLE|HOLESIZE=0mil\r\n";

fn sheet(records: &[&str]) -> String {
    records.iter().fold(HEADER.to_owned(), |text, record| text + "|" + record + "\r\n")
}

fn design(name: &str) -> PathBuf {
    let folder = crate::test_ref::scratch(&format!("altium-import-{name}"));
    fs::write(folder.join("Two.SchDoc"), sheet(&TWO)).expect("the sheet is written");
    folder
}

fn projects(name: &str, sheets: &[&str]) -> PathBuf {
    let folder = crate::test_ref::scratch(&format!("altium-import-{name}"));
    let mut text = "[Design]\r\nVersion=1.0\r\n".to_owned();
    for (index, file) in sheets.iter().enumerate() {
        text += &format!("[Document{}]\r\nDocumentPath={file}\r\n", index + 1);
        fs::write(folder.join(file), sheet(&TWO)).expect("the sheet is written");
    }
    let project = folder.join("Two.PrjPcb");
    fs::write(&project, text).expect("the project is written");
    project
}

fn run(input: &Path, project: &str) -> (PathBuf, Vec<String>) {
    let out = crate::test_ref::scratch("altium-import-out");
    let result = import_any(input, &out.join(project), None, false, false).expect("the import works");
    let notes = result["notes"].as_array().expect("notes").iter().filter_map(|note| note.as_str().map(str::to_owned)).collect();
    (out, notes)
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).expect("the file is read")
}

fn erc(out: &Path, project: &str) -> String {
    crate::sch::erc::json_report_file(&out.join(format!("{project}.kicad_sch")), RPT_SEVERITY_ERROR | RPT_SEVERITY_WARNING, Units::Mm).expect("ERC runs")
}

#[test]
fn an_altium_design_keeps_its_nets_links_and_parameters_through_import() {
    let cases: &[(&str, fn())] = &[
        ("a_board_that_cannot_be_imported_keeps_the_schematic_beside_it", || {
            for junk in [&b""[..], b"junk", b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1"] {
                let folder = design("junk-board");
                fs::write(folder.join("Two.PcbDoc"), junk).expect("the board is written");
                let (out, notes) = run(&folder.join("Two.SchDoc"), "P");
                assert!(out.join("P.kicad_sch").is_file() && !out.join("P.kicad_pcb").exists());
                assert!(notes.iter().any(|note| note.starts_with("The board Two.PcbDoc was left out: ")), "{notes:?}");
                assert!(!notes.iter().any(|note| note.starts_with("No board was found")), "{notes:?}");
            }
        }),
        ("a_project_that_cannot_be_imported_leaves_the_schematic_that_it_lists", || {
            for other in [None, Some("not an Altium file")] {
                let project = projects("broken-project", &["Two.SchDoc", "Other.SchDoc"]);
                let folder = project.with_file_name("");
                fs::write(folder.join("Two.PcbDoc"), BOARD).expect("the board is written");
                match other {
                    Some(text) => fs::write(folder.join("Other.SchDoc"), text).expect("the sheet is written"),
                    None => fs::remove_file(folder.join("Other.SchDoc")).expect("the sheet is removed"),
                }
                let (out, notes) = run(&folder.join("Two.SchDoc"), "P");
                assert!(out.join("P.kicad_sch").is_file() && out.join("P.kicad_pcb").is_file() && !out.join("Other.kicad_sch").exists());
                assert!(notes.iter().any(|note| note.starts_with("Two.SchDoc belongs to Two.PrjPcb, but the project could not be imported: ")), "{notes:?}");
            }
        }),
        ("a_footprint_field_whose_library_has_no_row_is_named", || {
            let folder = design("no-row");
            fs::write(folder.join("Two.PcbDoc"), BOARD).expect("the board is written");
            let (_, notes) = run(&folder.join("Two.SchDoc"), "P");
            assert!(notes.iter().any(|note| note == "1 footprint field names a library that is not in the project's table: Parts"), "{notes:?}");
        }),
        ("a_sheet_parameter_reaches_the_project_and_the_later_sheet_wins", || {
            let project = projects("sheet-parameters", &["A.SchDoc", "B.SchDoc"]);
            for (file, by) in [("A.SchDoc", "Alice"), ("B.SchDoc", "Bob")] {
                let parameter = format!("RECORD=41|OWNERPARTID=-1|TEXT={by}|NAME=DrawnBy");
                fs::write(project.with_file_name(file), sheet(&[&TWO[..], &[parameter.as_str()]].concat())).expect("the sheet is written");
            }
            fs::write(&project, read(&project) + "[Parameter1]\r\nName=DrawnBy\r\nValue=Carol\r\n").expect("the project is written");
            let (out, _) = run(&project, "Q");
            assert!(read(&out.join("Q.kicad_pro")).contains("\"DRAWNBY\": \"Bob\""), "{}", read(&out.join("Q.kicad_pro")));
        }),
        ("a_power_port_and_a_pin_on_junctions_of_collinear_wires_stay_connected", || {
            let (out, _) = run(&design("junctions").join("Two.SchDoc"), "P");
            let text = read(&out.join("P.kicad_sch"));
            assert_eq!((text.matches("\t(junction").count(), text.matches("\t(wire").count()), (2, 3));
        }),
        ("the_schematic_of_a_project_takes_the_project_s_name", || {
            let (out, _) = run(&projects("root-name", &["Two.SchDoc"]), "Q");
            assert!(out.join("Q.kicad_sch").is_file() && !out.join("Two.kicad_sch").exists());
            assert!(read(&out.join("Q.kicad_pro")).contains("\"filename\": \"Q.kicad_sch\""));
        }),
        ("a_second_sheet_that_has_the_project_s_name_is_not_overwritten", || {
            let (out, _) = run(&projects("name-taken", &["A.SchDoc", "q.SchDoc"]), "Q");
            assert!(out.join("A.kicad_sch").is_file());
            assert_eq!(fs::read_dir(&out).unwrap().flatten().filter(|file| file.path().extension().is_some_and(|e| e == "kicad_sch")).count(), 2);
        }),
        ("a_child_sheet_that_has_the_project_s_name_does_not_replace_the_root_sheet", || {
            let folder = crate::test_ref::scratch("altium-import-child-name");
            fs::write(folder.join("q.SchDoc"), sheet(&TWO)).expect("the sheet is written");
            let root = [
                "RECORD=31|SHEETSTYLE=5",
                "RECORD=15|OWNERPARTID=-1|LOCATION.X=100|LOCATION.Y=400|XSIZE=100|YSIZE=80|UNIQUEID=SHEET001",
                "RECORD=32|OWNERINDEX=1|OWNERPARTID=-1|LOCATION.X=100|LOCATION.Y=400|TEXT=Power",
                "RECORD=33|OWNERINDEX=1|OWNERPARTID=-1|LOCATION.X=100|LOCATION.Y=390|TEXT=q.SchDoc",
            ];
            fs::write(folder.join("Top.SchDoc"), sheet(&root)).expect("the sheet is written");
            let (out, _) = run(&folder.join("Top.SchDoc"), "Q");
            assert!(read(&out.join("Top.kicad_sch")).contains("\"Sheetfile\" \"q.kicad_sch\""));
            assert!(read(&out.join("q.kicad_sch")).contains("\"R1\""));
        }),
        ("both_instances_of_a_repeated_sheet_survive_the_save", || {
            let project = projects("repeated", &["Two.SchDoc", "Top.SchDoc"]);
            let folder = project.parent().unwrap();
            let root = sheet(&[
                "RECORD=31|SHEETSTYLE=5",
                "RECORD=15|OWNERPARTID=-1|LOCATION.X=100|LOCATION.Y=400|XSIZE=100|YSIZE=80|UNIQUEID=SHEET001",
                "RECORD=32|OWNERINDEX=1|LOCATION.X=100|LOCATION.Y=400|TEXT=Left",
                "RECORD=33|OWNERINDEX=1|LOCATION.X=100|LOCATION.Y=390|TEXT=Two.SchDoc",
                "RECORD=15|OWNERPARTID=-1|LOCATION.X=400|LOCATION.Y=400|XSIZE=100|YSIZE=80|UNIQUEID=SHEET002",
                "RECORD=32|OWNERINDEX=4|LOCATION.X=400|LOCATION.Y=400|TEXT=Right",
                "RECORD=33|OWNERINDEX=4|LOCATION.X=400|LOCATION.Y=390|TEXT=Two.SchDoc",
            ]);
            fs::write(folder.join("Top.SchDoc"), root).expect("the parent sheet is written");
            for input in [project.clone(), folder.join("Top.SchDoc")] {
                if input != project {
                    fs::remove_file(&project).unwrap();
                }
                let (out, _) = run(&input, "P");
                let parent = read(&out.join("P.kicad_sch"));
                let uuid = parent.split_once("(uuid \"").unwrap().1.split('"').next().unwrap();
                let child = read(&out.join("Two.kicad_sch"));
                let paths = child.split("(path ").filter(|path| path.starts_with(&format!("\"/{uuid}/"))).collect::<Vec<_>>();
                for name in ["R1_Left", "R1_Right"] {
                    assert_eq!(paths.iter().filter(|path| path.contains(&format!("(reference \"{name}\")"))).count(), 1, "{child}");
                }
            }
        }),
        ("a_schematic_brings_the_board_beside_it", || {
            let folder = design("board-beside");
            fs::write(folder.join("Two.PcbDoc"), BOARD).expect("the board is written");
            let (out, notes) = run(&folder.join("Two.SchDoc"), "P");
            assert!(read(&out.join("P.kicad_pcb")).contains("(footprint \"Parts:R0805\""));
            assert!(!notes.iter().any(|note| note.starts_with("No board was found")), "{notes:?}");
        }),
        ("a_schematic_that_a_project_lists_imports_that_project", || {
            let folder = design("listed");
            fs::write(folder.join("Two.PcbDoc"), BOARD).expect("the board is written");
            fs::write(folder.join("Main.PrjPcb"), "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Two.SchDoc\r\n[Document2]\r\nDocumentPath=Two.PcbDoc\r\n").expect("the project is written");
            let (out, notes) = run(&folder.join("Two.SchDoc"), "P");
            assert!(read(&out.join("P.kicad_pcb")).contains(":R0805\""));
            assert!(notes.iter().any(|note| note == "Two.SchDoc belongs to Main.PrjPcb, so the whole project was imported"), "{notes:?}");
        }),
        ("a_project_of_the_same_name_that_does_not_list_the_schematic_is_not_imported_for_it", || {
            let folder = projects("unlisted", &["Other.SchDoc"]).with_file_name("");
            fs::write(folder.join("Other.SchDoc"), sheet(&["RECORD=31|SHEETSTYLE=5", "RECORD=4|OWNERPARTID=-1|LOCATION.X=100|LOCATION.Y=700|TEXT=OTHER"])).expect("the sheet is written");
            fs::write(folder.join("Two.SchDoc"), sheet(&TWO)).expect("the sheet is written");
            let (out, _) = run(&folder.join("Two.SchDoc"), "P");
            let text = read(&out.join("P.kicad_sch"));
            assert!(text.contains("\"Reference\" \"R1\"") && !text.contains("OTHER"));
        }),
        ("a_schematic_that_cannot_be_read_fails_although_a_board_lies_beside_it", || {
            let folder = design("unreadable");
            fs::write(folder.join("Two.SchDoc"), "not an Altium file").expect("the sheet is written");
            fs::write(folder.join("Two.PcbDoc"), BOARD).expect("the board is written");
            let out = crate::test_ref::scratch("altium-import-out");
            assert!(import_any(&folder.join("Two.SchDoc"), &out.join("P"), None, false, false).is_err());
            assert!(!out.join("P.kicad_pcb").exists() && !out.join("P.kicad_pro").exists());
        }),
        ("a_layer_without_a_kicad_layer_is_not_called_lost", || {
            assert_eq!(plain_note("Error: Unknown mapping of the Altium layer kind 'TentingTop'."), "Altium layer kind 'TentingTop' has no KiCad layer. Its drawings are on a user layer that has the Altium layer's name.");
            assert_eq!(plain_note("Error: Unknown mapping of the Altium layer 'X'."), "Error: Unknown mapping of the Altium layer 'X'.");
        }),
        ("every_symbol_is_in_the_library_of_the_import", || {
            let (out, _) = run(&design("symbols").join("Two.SchDoc"), "P");
            let text = read(&out.join("P.kicad_sch"));
            assert_eq!(text.matches("(lib_id \"P-altium-import:").count(), text.matches("(lib_id ").count());
            let library = crate::sch::parse_symbol_lib(&read(&out.join("P-altium-import.kicad_sym"))).expect("the library parses");
            let names: Vec<&str> = library.symbols.iter().map(|symbol| symbol.name.as_str()).collect();
            assert_eq!(names, ["+5_BAR", "GND_POWER_GROUND", "RES 1/4W"]);
            assert_eq!(read(&out.join("sym-lib-table")).matches("\"P-altium-import\"").count(), 1);
            let report = erc(&out, "P");
            assert!(!report.contains("lib_symbol_issues") && !report.contains("lib_symbol_mismatch"), "{report}");
        }),
        ("symbols_of_one_name_that_differ_between_sheets_both_stay", || {
            let project = projects("two-drawings", &["A.SchDoc", "B.SchDoc"]);
            fs::write(project.with_file_name("B.SchDoc"), sheet(&TWO).replace("PINLENGTH=20", "PINLENGTH=30")).expect("the sheet is written");
            let (out, _) = run(&project, "P");
            let library = read(&out.join("P-altium-import.kicad_sym"));
            assert!(library.contains("(symbol \"RES 1/4W\"") && library.contains("(symbol \"RES 1/4W_1\""), "{library}");
            let report = erc(&out, "P");
            assert!(!report.contains("lib_symbol_mismatch"), "{report}");
        }),
        ("a_footprint_field_takes_the_id_of_the_board", || {
            let folder = design("board-id");
            fs::write(folder.join("Two.PcbDoc"), BOARD).expect("the board is written");
            let (out, notes) = run(&folder.join("Two.SchDoc"), "P");
            let text = read(&out.join("P.kicad_sch"));
            assert!(text.contains("\"Footprint\" \"Parts:R0805\"") && !text.contains("P-import-fps"), "{text}");
            assert!(!notes.iter().any(|note| note.starts_with("Re-linked") || note.contains("no library")), "{notes:?}");
        }),
        ("a_footprint_of_another_part_is_taken_only_when_one_library_has_it", || {
            let (header, parts) = BOARD.split_once("\r\n").expect("the board has a header");
            let other = |library: &str, id: &str, reference: &str| parts.replace("Parts.PcbLib", library).replace("|ID=0", &format!("|ID={id}")).replace("COMPONENT=0", &format!("COMPONENT={id}")).replace("DESIGNATOR=R1", &format!("DESIGNATOR={reference}"));
            for (named, board, field, note) in [
                ("", other("PartsA.PcbLib", "0", "R8"), "PartsA:R0805", false),
                ("PartsB", other("PartsA.PcbLib", "0", "R8"), "PartsB:r0805", false),
                ("PartsB", other("PartsA.PcbLib", "0", "R8") + &other("PartsB.PcbLib", "1", "R9"), "PartsB:R0805", false),
                ("", other("PartsA.PcbLib", "0", "R8") + &other("PartsB.PcbLib", "1", "R9"), "r0805", true),
                ("", other("PartsA.PcbLib", "0", "R8") + &other("PartsB.PcbLib", "1", "R1"), "PartsB:R0805", false),
            ] {
                let folder = design("other-part");
                fs::write(folder.join("Two.SchDoc"), sheet(&TWO).replace("|MODELTYPE", &format!("|MODELDATAFILE0={named}|MODELTYPE"))).expect("the sheet is written");
                fs::write(folder.join("Two.PcbDoc"), format!("{header}\r\n{board}")).expect("the board is written");
                let (out, notes) = run(&folder.join("Two.SchDoc"), "P");
                let text = read(&out.join("P.kicad_sch"));
                assert!(text.contains(&format!("\"Footprint\" \"{field}\"")), "{field}: {text}");
                assert_eq!(notes.iter().any(|note| note == "1 footprint field was not matched: more than one library has a footprint of its name"), note, "{field}: {notes:?}");
            }
        }),
        ("a_library_of_the_target_folder_counts_against_the_footprint_of_another_part", || {
            let folder = design("other-part-and-library");
            fs::write(folder.join("Two.PcbDoc"), BOARD.replace("DESIGNATOR=R1", "DESIGNATOR=R8")).expect("the board is written");
            let out = crate::test_ref::scratch("altium-import-out");
            let library = folder.join("Mine.pretty");
            fs::create_dir(&library).expect("the library is made");
            fs::write(library.join("R0805.kicad_mod"), "").expect("the footprint is written");
            let uri = library.to_string_lossy().replace('\\', "/");
            fs::write(out.join("fp-lib-table"), format!("(fp_lib_table\n\t(version 7)\n\t(lib (name \"Mine\")(type \"KiCad\")(uri \"{uri}\")(options \"\")(descr \"\"))\n)\n")).expect("the table is written");
            let result = import_any(&folder.join("Two.SchDoc"), &out.join("P"), None, false, false).expect("the import works");
            let text = read(&out.join("P.kicad_sch"));
            assert!(text.contains("\"Footprint\" \"r0805\""), "{text}");
            assert!(result["notes"].to_string().contains("1 footprint field was not matched"), "{}", result["notes"]);
        }),
        ("a_lone_schematic_says_that_its_footprints_name_no_library", || {
            for input in [design("lone").join("Two.SchDoc"), projects("lone-project", &["Two.SchDoc"])] {
                let (out, notes) = run(&input, "P");
                let text = read(&out.join("P.kicad_sch"));
                assert!(text.contains("\"Footprint\" \"r0805\"") && !text.contains("P-import-fps"), "{text}");
                assert!(notes.iter().any(|note| note == "1 footprint field names no library: no board or footprint library beside the schematic has its footprint"), "{notes:?}");
                assert!(!notes.iter().any(|note| note.starts_with("Re-linked")), "{notes:?}");
            }
        }),
        ("the_library_tables_of_the_target_folder_stay", || {
            let folder = design("tables");
            let out = crate::test_ref::scratch("altium-import-out");
            fs::write(out.join("sym-lib-table"), "(sym_lib_table\n\t(version 7)\n\t(lib (name \"Mine\")(type \"KiCad\")(uri \"${KIPRJMOD}/Mine.kicad_sym\")(options \"\")(descr \"\"))\n)\n").expect("the table is written");
            import_any(&folder.join("Two.SchDoc"), &out.join("P"), None, false, false).expect("the import works");
            let table = read(&out.join("sym-lib-table"));
            assert_eq!((table.matches("\"Mine\"").count(), table.matches("\"P-altium-import\"").count()), (1, 1), "{table}");
        }),
        ("a_library_row_that_is_not_the_import_s_own_is_not_used_for_its_symbols", || {
            for row in ["(uri \"${KIPRJMOD}/other.kicad_sym\")", "(uri \"${KIPRJMOD}/P-altium-import.kicad_sym\")(disabled)"] {
                let folder = design("taken-row");
                let out = crate::test_ref::scratch("altium-import-out");
                fs::write(out.join("sym-lib-table"), format!("(sym_lib_table\n\t(version 7)\n\t(lib (name \"P-altium-import\")(type \"KiCad\"){row}(options \"\")(descr \"\"))\n)\n")).expect("the table is written");
                import_any(&folder.join("Two.SchDoc"), &out.join("P"), None, false, false).expect("the import works");
                let report = erc(&out, "P");
                assert!(!report.contains("lib_symbol_issues"), "{row}: {report}");
            }
        }),
        ("a_sheet_symbol_without_a_child_file_imports_and_writes_only_the_project", || {
            for file in [None, Some("Child.SchDoc"), Some("..\\Child.SchDoc")] {
                let folder = crate::test_ref::scratch("altium-import-no-child");
                let name = file.map(|file| format!("RECORD=33|OWNERINDEX=1|OWNERPARTID=-1|LOCATION.X=100|LOCATION.Y=390|TEXT={file}"));
                let mut records = vec!["RECORD=31|SHEETSTYLE=5", "RECORD=15|OWNERPARTID=-1|LOCATION.X=100|LOCATION.Y=400|XSIZE=100|YSIZE=80", "RECORD=32|OWNERINDEX=1|OWNERPARTID=-1|LOCATION.X=100|LOCATION.Y=400|TEXT=Sub"];
                records.extend(name.as_deref());
                fs::write(folder.join("Top.SchDoc"), sheet(&records)).expect("the sheet is written");
                let (out, _) = run(&folder.join("Top.SchDoc"), "P");
                let mut written: Vec<String> = fs::read_dir(&out).expect("the folder").flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
                written.sort();
                assert_eq!(written, ["P.kicad_pro", "P.kicad_sch"], "{file:?}");
            }
        }),
        ("symbols_of_one_name_whose_pins_differ_in_name_and_type_keep_their_own", || {
            let folder = crate::test_ref::scratch("altium-import-two-pins");
            let records = [
                "RECORD=31|SHEETSTYLE=5",
                "RECORD=1|LIBREFERENCE=RES|PARTCOUNT=2|DISPLAYMODECOUNT=1|INDEXINSHEET=-1|OWNERPARTID=-1|LOCATION.X=300|LOCATION.Y=480|CURRENTPARTID=1|SOURCELIBRARYNAME=LibA.SchLib",
                "RECORD=2|OWNERINDEX=1|OWNERPARTID=1|FORMALTYPE=1|ELECTRICAL=0|PINCONGLOMERATE=33|PINLENGTH=20|LOCATION.X=300|LOCATION.Y=480|NAME=INPUT|DESIGNATOR=2",
                "RECORD=34|OWNERINDEX=1|OWNERPARTID=-1|LOCATION.X=300|LOCATION.Y=450|TEXT=R1|NAME=Designator",
                "RECORD=1|LIBREFERENCE=RES|PARTCOUNT=2|DISPLAYMODECOUNT=1|INDEXINSHEET=-1|OWNERPARTID=-1|LOCATION.X=600|LOCATION.Y=480|CURRENTPARTID=1|SOURCELIBRARYNAME=LibB.SchLib",
                "RECORD=2|OWNERINDEX=4|OWNERPARTID=1|FORMALTYPE=1|ELECTRICAL=2|PINCONGLOMERATE=33|PINLENGTH=20|LOCATION.X=600|LOCATION.Y=480|NAME=OUTPUT|DESIGNATOR=2",
                "RECORD=34|OWNERINDEX=4|OWNERPARTID=-1|LOCATION.X=600|LOCATION.Y=450|TEXT=R4|NAME=Designator",
            ];
            fs::write(folder.join("Top.SchDoc"), sheet(&records)).expect("the sheet is written");
            let (out, _) = run(&folder.join("Top.SchDoc"), "P");
            let library = read(&out.join("P-altium-import.kicad_sym"));
            assert!(library.contains("\"INPUT\"") && library.contains("\"OUTPUT\""), "{library}");
            let report = erc(&out, "P");
            assert!(!report.contains("lib_symbol_issues") && !report.contains("lib_symbol_mismatch"), "{report}");
        }),
        ("a_board_that_cannot_be_read_back_leaves_the_footprint_libraries", || {
            let folder = design("bad-board");
            fs::write(folder.join("Two.PcbDoc"), BOARD.replace("|LAYER1NAME=Top Layer|LAYER1NEXT=2|LAYER2NAME=Bottom Layer|LAYER2NEXT=0", "")).expect("the board is written");
            let out = crate::test_ref::scratch("altium-import-out");
            let library = folder.join("Mine.pretty");
            fs::create_dir(&library).expect("the library is made");
            fs::write(library.join("R0805.kicad_mod"), "").expect("the footprint is written");
            let uri = library.to_string_lossy().replace('\\', "/");
            fs::write(out.join("fp-lib-table"), format!("(fp_lib_table\n\t(version 7)\n\t(lib (name \"Mine\")(type \"KiCad\")(uri \"{uri}\")(options \"\")(descr \"\"))\n)\n")).expect("the table is written");
            let result = import_any(&folder.join("Two.SchDoc"), &out.join("P"), None, false, false).expect("the import works");
            assert!(read(&out.join("P.kicad_sch")).contains("\"Footprint\" \"Mine:R0805\""));
            assert!(result["notes"].to_string().contains("The footprint fields were not matched with the board: P.kicad_pcb cannot be read back: "), "{}", result["notes"]);
        }),
        ("a_project_brings_its_parameters_and_numbered_power_symbols", || {
            let project = projects("parameters", &["Two.SchDoc", "Sec.SchDoc"]);
            fs::write(project.with_file_name("Sec.SchDoc"), sheet(&TWO).replace("TEXT=R1|", "TEXT=SEC|")).expect("the sheet is written");
            let parameters = "[Parameter1]\r\nName=PROJ_Title\r\nValue=Clock\r\n[Parameter2]\r\nName=DRAFT\r\nValue=\r\n[Parameter3]\r\nName=proj_title\r\nValue=Second\r\n";
            fs::write(&project, read(&project) + parameters).expect("the project is written");
            let (out, _) = run(&project, "Q");
            let file = crate::project::project_file::ProjectFile::parse(&read(&out.join("Q.kicad_pro"))).expect("the project file parses");
            assert_eq!(file.text_variables(), BTreeMap::from([("DRAFT".into(), String::new()), ("PROJ_TITLE".into(), "Clock".into())]));
            let report = erc(&out, "Q");
            assert!(!report.contains("unresolved_variable"), "{report}");
            let text = read(&out.join("Q.kicad_sch")) + &read(&out.join("Two.kicad_sch"));
            for reference in ["#PWR01", "#PWR02", "#PWR03", "#PWR04", "R1", "SEC"] {
                assert!(text.contains(&format!("\"Reference\" \"{reference}\"")) && text.contains(&format!("(reference \"{reference}\")")), "{reference}: {text}");
            }
            assert!(!text.contains("#PWR?"), "{text}");
        }),
        ("a_project_with_a_board_only_brings_its_parameters", || {
            let folder = crate::test_ref::scratch("altium-import-board-parameters");
            fs::write(folder.join("Two.PcbDoc"), BOARD).expect("the board is written");
            fs::write(folder.join("Two.PrjPcb"), "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Two.PcbDoc\r\n[Parameter1]\r\nName=Rev\r\nValue=B\r\n").expect("the project is written");
            let (out, _) = run(&folder.join("Two.PrjPcb"), "P");
            assert!(read(&out.join("P.kicad_pro")).contains("\"REV\": \"B\""));
        }),
        ("a_sheet_that_the_import_wrote_is_known_by_its_relative_path", || {
            let sheet = std::env::current_dir().expect("the working folder").join("out").join("P.kicad_sch");
            assert!(among(&[PathBuf::from("out/../out/P.kicad_sch")], &sheet));
            assert!(!among(&[PathBuf::from("out/Q.kicad_sch")], &sheet));
        }),
    ];
    crate::test_ref::run_cases(cases);
}
