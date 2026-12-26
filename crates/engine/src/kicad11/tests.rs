use std::path::PathBuf;

use crate::core::{Call, Engine};
use crate::core::checks::{DrcInput, erc_input, erc_report_file};
use crate::jobs::{ExportPcbGerbers, Job};
use crate::pcb::drc::provider::RunOptions;
use crate::pcb::layer::{B_CU, F_CU};
use crate::sch::erc::describe::Units;

use crate::pcb::zone::{ThievingPattern, ZoneFillMode};

use super::{Output, refusal};

const TABLE: &str = "22222222-2222-2222-2222-222222222222";

fn board_with_a_hidden_table() -> String {
    format!(
        r#"(kicad_pcb (version 20261031) (generator "pcbnew") (generator_version "11.0")
(general (thickness 1.6)) (paper "A4")
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
(setup (pad_to_mask_clearance 0))
(gr_line (start 0 0) (end 10 0) (stroke (width 0.1) (type solid)) (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111"))
(gr_line (start 0 5) (end 10 5) (stroke (width 0.1) (type solid)) (layer "F.Cu") (uuid "33333333-3333-3333-3333-333333333333"))
(stackup_table (layer "F.Cu") (uuid "{TABLE}"))
(group "G" (uuid "44444444-4444-4444-4444-444444444444") (members "11111111-1111-1111-1111-111111111111" "{TABLE}"))
)
"#
    )
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kelvin-kicad11-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch folder");
    dir
}

#[test]
fn a_hidden_copper_item_blocks_that_layers_outputs_only() {
    let board = crate::pcb::parse_board(&board_with_a_hidden_table()).expect("the view parses");
    let found = &board.unread();
    let front = refusal(found, Output::Plot(&[F_CU])).expect("the front copper plot lacks the table");
    assert!(front.contains("stackup tables on F.Cu (1 on the board)"), "{front}");
    assert!(refusal(found, Output::Fabrication).is_some());
    assert_eq!(refusal(found, Output::Plot(&[B_CU])), None);
    assert_eq!(refusal(found, Output::DrillFiles), None);
    assert_eq!(refusal(found, Output::Netlist), None);
}

#[test]
fn the_gerber_job_writes_no_file_for_a_board_it_cannot_draw() {
    let dir = folder("gerber");
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, board_with_a_hidden_table()).expect("the board is written");
    let mut job = ExportPcbGerbers::default();
    job.plot.filename = file.to_string_lossy().into_owned();
    job.base.output_path = format!("{}/", dir.join("out").display());
    let outcome = crate::pcb::plot::jobs::run(&Job::ExportPcbGerbers(job)).expect("a plot job");
    let written = std::fs::read_dir(dir.join("out")).map_or(0, Iterator::count);
    std::fs::remove_dir_all(&dir).ok();
    assert_ne!(outcome.code, 0);
    assert_eq!(written, 0, "{:?}", outcome.reporter.messages);
}

#[test]
fn a_drc_report_of_a_board_with_hidden_items_is_never_clean() {
    let dir = folder("drc");
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, board_with_a_hidden_table()).expect("the board is written");
    let engine = Engine::open(&file).expect("the board opens");
    let options = RunOptions { units: crate::libeval::units::EdaUnits::Mm, report_all_track_errors: false, test_footprints: false };
    let report = DrcInput::new(&engine).expect("a board").report(options, crate::jobs::RPT_SEVERITY_ERROR, false, None).expect("a report");
    let notices = engine.unread_notices().join(" ");
    std::fs::remove_dir_all(&dir).ok();
    assert!(report.contains("This check is incomplete"), "{report}");
    assert!(notices.contains("Kelvin cannot save it as KiCad 10"), "{notices}");
}

#[test]
fn an_erc_report_and_the_netlist_name_what_the_schematic_hides() {
    let dir = folder("erc");
    let file = dir.join("s.kicad_sch");
    let source = r#"(kicad_sch (version 20261130) (generator "eeschema") (generator_version "11.0") (uuid "55555555-5555-5555-5555-555555555555") (paper "A4")
(lib_symbols (symbol "d:P" (associated_footprints (footprint "F:P" (map "m"))) (pin_maps (pin_map "m")) (symbol "P_1_1" (pin passive line (at 0 0 0) (length 1.27) (name "A") (number "A")))))
(symbol (lib_id "d:P") (at 50.8 50.8 0) (unit 1) (uuid "77777777-7777-7777-7777-777777777777") (property "Reference" "P1") (property "Footprint" "F:P"))
(sheet_instances (path "/" (page "1")))
)
"#;
    std::fs::write(&file, source).expect("the schematic is written");
    let engine = Engine::open(&file).expect("the schematic opens");
    let report = erc_report_file(&erc_input(&engine).expect("a schematic"), crate::jobs::RPT_SEVERITY_ERROR, Units::Mm, false, false, None).expect("a report");
    let netlist = crate::sch::netlist::export_file(&file, crate::jobs::SchNetlistFormat::KicadSexpr, &[]);
    std::fs::remove_dir_all(&dir).ok();
    assert!(report.contains("This check is incomplete"), "{report}");
    let refused = netlist.expect_err("a pin map changes the netlist");
    assert!(refused.message().contains("does not name every pin"), "{refused}");
}

#[test]
fn a_group_keeps_its_hidden_member_when_its_members_change() {
    let mut board = crate::pcb::parse_board(&board_with_a_hidden_table()).expect("the view parses");
    let second = board.drawings.iter().map(|drawing| drawing.uuid()).nth(1).expect("two lines");
    board.groups[0].members.push(second);
    let written = crate::pcb::write_board(&board);
    let group = &written[written.find("(group").expect("a group")..];
    assert!(group.contains(TABLE), "{group}");
    assert!(group.contains("33333333-3333-3333-3333-333333333333"), "{group}");
}

#[test]
fn a_rewritten_footprint_attribute_keeps_exclude_from_sim() {
    let source = r#"(footprint "X" (version 20261031) (generator "pcbnew") (layer "F.Cu") (attr smd exclude_from_sim))
"#;
    let mut footprint = crate::pcb::parse_footprint(source).expect("the view parses");
    footprint.attributes |= crate::pcb::footprint::FP_BOARD_ONLY;
    let changed = crate::pcb::write_footprint(&footprint);
    assert!(changed.contains("board_only") && changed.contains("exclude_from_sim"), "{changed}");
    footprint.attributes = 0;
    let cleared = crate::pcb::write_footprint(&footprint);
    assert!(cleared.contains("(attr exclude_from_sim)"), "{cleared}");
}

#[test]
fn a_footprint_with_a_kicad_11_only_part_is_not_added_to_a_kicad_10_board() {
    let dir = folder("place");
    std::fs::create_dir_all(dir.join("t.pretty")).expect("a library folder");
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)))\n").expect("the board is written");
    std::fs::write(dir.join("b.kicad_pro"), "{}").expect("the project is written");
    std::fs::write(dir.join("fp-lib-table"), "(fp_lib_table (version 7) (lib (name \"t\") (type \"KiCad\") (uri \"${KIPRJMOD}/t.pretty\") (options \"\") (descr \"\")))\n").expect("the table is written");
    let parts = [
        ("(fp_ellipse (center 0 0) (major_radius 1) (minor_radius 1) (rotation_angle 0) (stroke (width 0.1) (type solid)) (fill no) (layer \"F.Cu\") (uuid \"77777777-7777-7777-7777-777777777777\"))", "cannot hold ellipses"),
        ("(model (type extruded) (uuid \"77777777-7777-7777-7777-777777777778\") (overall_height 2) (body_pcb_gap 0) (layer auto) (material plastic) (color unspecified))", "cannot hold extruded 3D bodies"),
    ];
    for (part, message) in parts {
        std::fs::write(dir.join("t.pretty/E.kicad_mod"), format!("(footprint \"E\" (version 20261031) (generator \"pcbnew\") (layer \"F.Cu\") {part})\n")).expect("the footprint is written");
        let mut engine = Engine::open(&file).expect("the board opens");
        let call = Call { command: "board.place_footprint".to_owned(), args: serde_json::json!({ "footprint": "t:E", "at": [0, 0] }) };
        let placed = engine.apply_batch(&[call]).map(|_| ());
        let footprints = engine.design().board.as_ref().map_or(0, |(_, board)| board.footprints.len());
        let refused = placed.expect_err("KiCad 10 could not open the saved file");
        let refused = format!("{refused:?}");
        assert!(refused.contains(message), "{refused}");
        assert_eq!(footprints, 0);
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_refill_keeps_the_saved_fill_of_a_zone_with_unread_copper_on_its_layer() {
    let zone = |layer: &str, uuid: &str| {
        format!(
            "(zone (net \"GND\") (layer \"{layer}\") (uuid \"{uuid}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5))\n(polygon (pts (xy 0 0) (xy 20 0) (xy 20 20) (xy 0 20)))\n(filled_polygon (layer \"{layer}\") (pts (xy 1 1) (xy 2 1) (xy 2 2))))\n"
        )
    };
    let front = "88888888-8888-8888-8888-888888888888";
    let back = "99999999-9999-9999-9999-999999999999";
    let edge = "(gr_rect (start -1 -1) (end 21 21) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\") (uuid \"aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa\"))\n";
    let source = board_with_a_hidden_table().replace("(group \"G\"", &format!("{edge}{}{}(group \"G\"", zone("F.Cu", front), zone("B.Cu", back)));
    let dir = folder("fill");
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, &source).expect("the board is written");
    let mut board = crate::pcb::parse_board(&source).expect("the view parses");
    let saved = board.zones[0].clone();
    let other = board.zones[1].clone();
    let report = crate::pcb::zone_fill::fill_board_zones(&mut board, &file);
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(report.refused.iter().map(ToString::to_string).collect::<Vec<_>>(), [front]);
    assert_eq!(board.zones[0], saved);
    assert_ne!(board.zones[1], other);
    let said = crate::pcb::zone_fill::kept_zone_warning(&board, board.zones[0].uuid);
    assert!(said.contains("stackup tables on F.Cu"), "{said}");
}

#[test]
fn routing_and_stitching_are_refused_around_unread_copper() {
    let dir = folder("route");
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, board_with_a_hidden_table()).expect("the board is written");
    let mut engine = Engine::open(&file).expect("the board opens");
    let refused = ["board.autoroute", "board.stitch_vias"].map(|command| {
        let call = Call { command: command.to_owned(), args: serde_json::json!({}) };
        format!("{:?}", engine.apply_batch(&[call]).map(|_| ()))
    });
    std::fs::remove_dir_all(&dir).ok();
    for reply in refused {
        assert!(reply.contains("stackup tables on F.Cu"), "{reply}");
    }
}

#[test]
fn a_non_component_pad_opens_and_stays_non_component_when_its_number_changes() {
    let source = "(footprint \"X\" (version 20261031) (generator \"pcbnew\") (layer \"F.Cu\") (pad \"1\" non_component circle (at 0 0) (size 1 1) (layers \"F.Cu\") (uuid \"bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb\")))\n";
    let mut footprint = crate::pcb::parse_footprint(source).expect("the view parses");
    let copper = refusal(&footprint.unread(), Output::Plot(&[F_CU])).expect("the aperture attribute differs");
    assert!(copper.contains("non-component pads"), "{copper}");
    assert_eq!(refusal(&footprint.unread(), Output::DrillFiles), None);
    footprint.pads[0].number = "2".to_owned();
    let written = crate::pcb::write_footprint(&footprint);
    assert!(written.contains("\"2\" non_component circle"), "{written}");
}

#[test]
fn an_unread_item_on_the_edge_refuses_hyperlynx_and_statistics() {
    let dir = folder("outline");
    let file = dir.join("b.kicad_pcb");
    let ask = |source: &str| {
        std::fs::write(&file, source).expect("the board is written");
        let engine = Engine::open(&file).expect("the board opens");
        ["board.export_hyperlynx", "board.statistics"].map(|query| engine.query(query, &serde_json::json!({})).is_ok())
    };
    let on_copper = ask(&board_with_a_hidden_table());
    let on_edge = ask(&board_with_a_hidden_table().replace("(stackup_table (layer \"F.Cu\")", "(stackup_table (layer \"Edge.Cuts\")"));
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(on_copper, [true, true]);
    assert_eq!(on_edge, [false, false]);
}

#[test]
fn bold_text_of_a_kicad_11_file_is_drawn_1_6_times_as_thick_and_saved_at_its_base_width() {
    let source = "(footprint \"X\" (version 20261031) (generator \"pcbnew\") (layer \"F.Cu\") (fp_text user \"A\" (at 0 0) (layer \"F.SilkS\") (uuid \"cccccccc-cccc-cccc-cccc-cccccccccccc\") (effects (font (size 1 1) (thickness 0.15) (bold yes)))))\n";
    let mut footprint = crate::pcb::parse_footprint(source).expect("the view parses");
    let crate::pcb::item::Drawing::Text(label) = &mut footprint.drawings[0] else { panic!("a text") };
    assert_eq!(label.base.effective_pen_width(), 240_000);
    assert_eq!(crate::pcb::text_polygons::attributes(&label.base, label.base.angle).stroke_width, 150_000);
    label.base.stroke_width = 320_000;
    let written = crate::pcb::write_footprint(&footprint);
    assert!(written.contains("(thickness 0.2)"), "{written}");
}

#[test]
fn a_board_with_drill_tolerances_saves_unchanged_and_refuses_the_outputs_that_would_drop_them() {
    let source = r#"(kicad_pcb (version 20261217) (generator "pcbnew") (generator_version "11.0")
(general (thickness 1.6)) (paper "A4")
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
(setup (pad_to_mask_clearance 0) (drill_symbol_profile (size 1) (width 0.1) (freeze_assignments yes) (tolerance (plated 0.076 0.076) (non_plated 0.05 0.05))))
)
"#;
    let board = crate::pcb::parse_board(source).expect("the view parses");
    assert_eq!(crate::pcb::write_board(&board), source);
    let refused = refusal(&board.unread(), Output::Fabrication).expect("IPC-2581 and ODB++ quote the tolerance");
    assert!(refused.contains("drill hole tolerances"), "{refused}");
    assert_eq!(refusal(&board.unread(), Output::Plot(&[F_CU])), None);
}

#[test]
fn a_replaced_teardrop_without_a_uuid_keeps_one_net_when_the_file_lists_teardrops_in_another_order() {
    let zone = |net: &str, x: u32| format!("(zone (net \"{net}\") (layer \"F.Cu\") (attr (teardrop (type padvia))) (polygon (pts (xy {x} 0) (xy {x} 1) (xy 9 9))))\n");
    let board = |zones: &[String]| format!("(kicad_pcb (version 20261031) (generator \"pcbnew\")\n{})\n", zones.concat());
    let original = board(&[zone("a", 1), zone("b", 2)]);
    let base = board(&[zone("b", 2), zone("a", 1)]);
    let new = board(&[zone("b", 2), zone("c", 3)]);
    let merged = super::merge::merge(&original, &base, &new, super::Kind::Board, crate::sexpr::FormatMode::Normal).expect("three boards");
    let root = crate::sexpr::parse(&merged).expect("the merged text parses");
    let zones: Vec<Vec<&str>> = root.children().filter(|child| child.name() == "zone").map(|zone| zone.children().filter(|child| child.name() == "net").filter_map(|net| net.atom(0)).map(|net| net.raw).collect()).collect();
    assert_eq!(zones, [vec!["b"], vec!["c"]], "{merged}");
}

#[test]
fn a_footprint_zone_and_point_stored_relative_to_the_footprint_are_read_where_kicad_10_has_them_and_saved_relative_again() {
    let source = r#"(kicad_pcb (version 20261031) (generator "pcbnew") (generator_version "11.0")
(general (thickness 1.6)) (paper "A4")
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
(setup (pad_to_mask_clearance 0))
(footprint "X" (layer "F.Cu") (uuid "dddddddd-dddd-dddd-dddd-dddddddddddd") (transform (translate 169.12 104.98) (rotate -90) (scale 1 1))
(point (at 3.81 1) (size 1) (layer "F.Cu") (uuid "eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee"))
(zone (layer "F.Cu") (uuid "ffffffff-ffff-ffff-ffff-ffffffffffff") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25) (keepout (tracks allowed) (vias not_allowed) (pads allowed) (copperpour not_allowed) (footprints allowed)) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5))
(polygon (pts (xy 5.5 -2.4) (xy 5.5 -8.4) (xy -5.5 -8.4)))))
)
"#;
    let mut board = crate::pcb::parse_board(source).expect("the view parses");
    let outline: Vec<[i32; 2]> = board.footprints[0].zones[0].outline.iter().flat_map(|chain| chain.points.iter()).map(|point| [point.x, point.y]).collect();
    assert_eq!(outline, [[171_520_000, 110_480_000], [177_520_000, 110_480_000], [177_520_000, 99_480_000]]);
    let mut added = board.footprints[0].clone();
    added.uuid = crate::kiid::Kiid::parse("12121212-1212-1212-1212-121212121212").expect("an id");
    board.footprints.push(added);
    let written = crate::pcb::write_board(&board);
    for relative in ["(xy 5.5 -2.4) (xy 5.5 -8.4) (xy -5.5 -8.4)", "(at 3.81 1)", "(translate 169.12 104.98)"] {
        assert_eq!(written.matches(relative).count(), 2, "{relative} in {written}");
    }
}

#[test]
fn a_file_with_crlf_lines_is_written_with_plain_newlines_for_the_text_writer_to_convert() {
    let source = board_with_a_hidden_table().replace('\n', "\r\n");
    let mut board = crate::pcb::parse_board(&source).expect("the view parses");
    assert_eq!(crate::pcb::write_board(&board), board_with_a_hidden_table());
    board.drawings.remove(1);
    let edited = crate::pcb::write_board(&board);
    assert!(!edited.contains('\r') && edited.contains("stackup_table"), "{edited:?}");
}

#[test]
fn pasting_a_line_with_an_end_shape_into_a_kicad_10_board_is_refused() {
    let dir = folder("paste-ends");
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)))\n").expect("the board is written");
    let mut engine = Engine::open(&file).expect("the board opens");
    let text = "(kicad_pcb (version 20260206) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)) (gr_line (start 0 0) (end 10 0) (stroke (width 0.1) (type solid)) (start_shape arrow) (layer \"F.Cu\") (uuid \"11111111-1111-1111-1111-111111111111\")))";
    let pasted = engine.apply_batch(&[Call { command: "clipboard.paste".to_owned(), args: serde_json::json!({ "text": text }) }]).map(|_| ());
    let drawings = engine.design().board.as_ref().map_or(0, |(_, board)| board.drawings.len());
    std::fs::remove_dir_all(&dir).ok();
    let refused = format!("{:?}", pasted.expect_err("KiCad 10 could not open the saved file"));
    assert!(refused.contains("cannot hold line end shapes"), "{refused}");
    assert_eq!(drawings, 0);
}

#[test]
fn pasting_a_line_with_an_end_shape_into_a_kicad_10_schematic_is_refused() {
    let dir = folder("paste-ends-sch");
    let file = dir.join("s.kicad_sch");
    std::fs::write(&file, "(kicad_sch (version 20250114) (generator \"eeschema\") (generator_version \"9.0\") (uuid \"66666666-6666-6666-6666-666666666666\") (paper \"A4\") (lib_symbols))\n").expect("the schematic is written");
    let mut engine = Engine::open(&file).expect("the schematic opens");
    let text = "(polyline (pts (xy 10 10) (xy 30 10)) (stroke (width 0.3) (type default)) (start_shape arrow) (uuid \"11111111-1111-1111-1111-111111111111\"))";
    let pasted = engine.apply_batch(&[Call { command: "clipboard.paste".to_owned(), args: serde_json::json!({ "text": text }) }]).map(|_| ());
    std::fs::remove_dir_all(&dir).ok();
    let refused = format!("{:?}", pasted.expect_err("KiCad 10 could not open the saved file"));
    assert!(refused.contains("cannot hold line end shapes"), "{refused}");
}

#[test]
fn a_netlist_of_a_mapped_symbol_names_the_footprint_pads() {
    let pin = |number: &str, x: i32| format!(r#"(pin passive line (at {x} 0 0) (length 1.27) (name "P{number}") (number "{number}"))"#);
    let lib = |name: &str, value: &str, footprint: &str| {
        format!(
            r#"(symbol "L:{name}" (property "Reference" "Q") (property "Value" "{value}") (property "Footprint" "{footprint}")
(associated_footprints (footprint "F:P" (map "m")) (footprint "F:Q" (map "n"))) (pin_maps (pin_map "m" (entry "B" "1") (entry "C" "2")) (pin_map "n" (entry "B" "3") (entry "C" "4")))
(symbol "{name}_1_1" {} {}))"#,
            pin("B", -5),
            pin("C", 5)
        )
    };
    let libs = format!("(lib_symbols {} {})", lib("Q", "Q", "F:P"), lib("R", "R2", "F:Q"));
    let part = |path: &str, reference: &str, change: &str| {
        format!(
            r#"(symbol (lib_id "L:Q") (at 50.8 50.8 0) (unit 1) (uuid "22222222-2222-2222-2222-222222222222") (property "Reference" "{reference}") (property "Value" "Q") (property "Footprint" "F:P")
(instances (project "p" (path "{path}" (reference "{reference}") (unit 1) (variant (name "Alt") {change})))))"#
        )
    };
    let sheet = |uuid: &str, inside: &str| format!(r#"(kicad_sch (version 20261130) (generator "eeschema") (generator_version "11.0") (uuid "{uuid}") (paper "A4") {inside})"#);
    let root_uuid = "11111111-1111-1111-1111-111111111111";
    let sheet_uuid = "33333333-3333-3333-3333-333333333333";
    let dir = folder("pin-map");
    let on_root = part(&format!("/{root_uuid}"), "Q1", r#"(field (name "Footprint") (value "F:Q"))"#);
    let on_child = part(&format!("/{root_uuid}/{sheet_uuid}"), "Q1", r#"(symbol_override "L:R")"#);
    let child_box = format!(r#"(lib_symbols) (sheet (at 100 100) (size 20 20) (uuid "{sheet_uuid}") (property "Sheetname" "c") (property "Sheetfile" "child.kicad_sch"))"#);
    std::fs::write(dir.join("root.kicad_sch"), sheet(root_uuid, &format!("{libs} {on_root}"))).unwrap();
    std::fs::write(dir.join("top.kicad_sch"), sheet(root_uuid, &child_box)).unwrap();
    std::fs::write(dir.join("child.kicad_sch"), sheet("44444444-4444-4444-4444-444444444444", &format!("{libs} {on_child}"))).unwrap();
    use crate::jobs::SchNetlistFormat::{Allegro, KicadSexpr, KicadXml, OrcadPcb2};
    let export = |file: &str, format, variant: &[String]| crate::sch::netlist::export_file(&dir.join(file), format, variant).unwrap();
    let alt = ["Alt".to_owned()];
    for (file, value) in [("root.kicad_sch", "Q"), ("top.kicad_sch", "R2")] {
        let plain = export(file, KicadXml, &[]);
        assert!(plain.contains(r#"pin="1" pinfunction="PB_1""#) && !plain.contains(r#"pin="B" pinfunction"#), "{plain}");
        let xml = export(file, KicadXml, &alt);
        assert!(xml.contains("<footprint>F:Q</footprint>") && xml.contains(&format!("<value>{value}</value>")), "{xml}");
        assert!(xml.contains(r#"pin="3" pinfunction="PB_3""#), "{xml}");
        let orcad = export(file, OrcadPcb2, &alt);
        assert!(orcad.contains(&format!("F:Q  Q1 {value}\n")) && orcad.contains("(    3 "), "{orcad}");
        let allegro = export(file, Allegro, &alt);
        assert!(allegro.contains("f_q") && allegro.contains("Q1.3"), "{allegro}");
        let board = export(file, KicadSexpr, &alt);
        assert!(board.contains(r#"(pin "1")"#) && !board.contains(r#"(pin "3")"#), "{board}");
    }
}

#[test]
fn a_scaled_footprint_shows_scaled_and_saves_an_edit_without_a_size_change() {
    let source = r#"(kicad_pcb (version 20261031) (generator "pcbnew") (generator_version "11.0")
(general (thickness 1.6)) (paper "A4")
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
(setup (pad_to_mask_clearance 0))
(footprint "a:b" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111")
(transform (translate 100 50) (rotate 90) (scale 2 0.5))
(fp_circle (center 0 0) (end 1 0) (stroke (width 0.1) (type solid)) (fill no) (layer "F.Cu") (uuid "22222222-2222-2222-2222-222222222222"))
(pad "1" smd rect (at 1 2 90) (size 1 0.4) (layers "F.Cu") (uuid "33333333-3333-3333-3333-333333333333"))
)
)
"#;
    let mut board = crate::pcb::parse_board(source).expect("the board opens");
    let pad = &mut board.footprints[0].pads[0];
    assert_eq!((pad.pos.x, pad.pos.y), (101_000_000, 48_000_000));
    let size = pad.padstack.copper_layer(F_CU).shape.size;
    assert_eq!((size.x, size.y), (2_000_000, 200_000));
    pad.pos.x += 1_000_000;
    pad.padstack.set_size(crate::geom::V2::new(4_000_000, 400_000), F_CU);
    let written = crate::pcb::write_board(&board);
    let flat = written.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(flat.contains("(scale 2 0.5)"), "{flat}");
    assert!(flat.contains("(at 1 4 90) (size 2 0.8)"), "{flat}");
    assert!(flat.contains("(fp_circle (center 0 0) (end 1 0)"), "{flat}");
    board.footprints[0].pads[0].padstack.copper_layer_mut(F_CU).shape.shape = crate::pcb::padstack::PadShape::Custom;
    let written = crate::pcb::write_board(&board);
    let flat = written.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(flat.contains("(scale 1 1)") && flat.contains("(at 2 2 90) (size 4 0.4)"), "a custom pad cannot be written at a scale: {flat}");
}

#[test]
fn a_thieving_zone_keeps_its_fill_until_the_edit_names_another() {
    let dir = folder("thieving");
    let file = dir.join("b.kicad_pcb");
    let source = r#"(kicad_pcb (version 20261031) (generator "pcbnew") (generator_version "11.0")
(general (thickness 1.6)) (paper "A4")
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
(setup (pad_to_mask_clearance 0))
(zone (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (hatch edge 0.5) (connect_pads no (clearance 0.5)) (min_thickness 0.25)
(fill (mode thieving) (thieving (type dots) (size 0.5) (gap 1) (width 0.3) (stagger no) (orientation 0)))
(polygon (pts (xy 0 0) (xy 10 0) (xy 10 10))))
)
"#;
    std::fs::write(&file, source).expect("the board is written");
    let mut engine = Engine::open(&file).expect("the board opens");
    let edit = |engine: &mut Engine, mut args: serde_json::Value| {
        args["selection"] = serde_json::json!(["11111111-1111-1111-1111-111111111111"]);
        engine.apply_batch(&[Call { command: "board.edit_zone".to_owned(), args }]).expect("the zone is edited");
        let zone = engine.design().pcb().zones[0].clone();
        (zone.fill_mode, zone.thieving.pattern)
    };
    let kept = edit(&mut engine, serde_json::json!({ "thieving_pattern": "squares" }));
    let solid = edit(&mut engine, serde_json::json!({ "fill_mode": "solid" }));
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(kept, (ZoneFillMode::CopperThieving, ThievingPattern::Squares));
    assert_eq!(solid.0, ZoneFillMode::Polygons);
}

#[test]
fn mirroring_a_turned_image_of_a_kicad_11_schematic_saves_the_opposite_angle() {
    let png = crate::sch::items::base64_encode(&crate::sch::wx_image::encode_png(&crate::sch::wx_image::WxImage {
        width: 2,
        height: 1,
        rgb: vec![0; 6],
        alpha: None,
        mask: None,
        palette: false,
        resolution: Default::default(),
    }));
    let source = format!(
        "(kicad_sch (version 20261130) (generator \"eeschema\") (generator_version \"11.0\") (uuid \"11111111-1111-4111-8111-111111111111\") (paper \"A4\") (lib_symbols)\n(image (at 101.6 101.6) (rotate 30) (opacity 0.5) (uuid \"22222222-2222-4222-8222-222222222222\") (data \"{png}\")))\n"
    );
    let mut screen = crate::sch::parse_schematic(&source).expect("opens");
    let Some(crate::sch::screen::SchItem::Bitmap(bitmap)) = screen.items.first_mut() else { panic!("an image") };
    assert!(bitmap.mirror(bitmap.position.x, crate::geom::shape::FlipDirection::LeftRight));
    let saved = crate::sch::write_schematic(&screen);
    assert!(saved.contains("(rotate 330)") && saved.contains("(opacity 0.5)"), "{saved}");
}
