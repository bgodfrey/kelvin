use std::path::Path;

use kelvin_engine::font::stroke::StrokeFont;
use kelvin_engine::font::{Font, Metrics};
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::connectivity::{ConnectivityData, build_connectivity};
use kelvin_engine::pcb::design_settings::BoardDesignSettings;
use kelvin_engine::pcb::drc::engine::DrcEngine;
use kelvin_engine::pcb::export::{BoardFile, DateTime};
use kelvin_engine::pcb::expr::ExprBoard;
use kelvin_engine::pcb::net_settings::NetSettings;
use kelvin_engine::pcb::export::export_d356::Ipc356dWriter;
use kelvin_engine::pcb::plot::gerber_jobfile::GerberJobfileWriter;
use kelvin_engine::pcb::drc::describe::track_length;
use kelvin_engine::pcb::plot::jobs::loaded_from;
use kelvin_engine::pcb::plot::layers::PlotConnectivity;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::pcb::{parse_board, write_board};
use kelvin_engine::project::project_file::ProjectFile;
use kelvin_engine::sch::eeschema_helpers::load_schematic;
use kelvin_engine::sch::erc::settings::ErcSettings;
use kelvin_engine::sch::netlist::load_item_orders;
use kelvin_engine::sch::{parse_schematic, parse_symbol_lib, write_schematic, write_symbol_lib};
use kelvin_engine::sexpr::{ParseErrorKind, parse};

#[test]
fn a_via_with_drill_zero_keeps_it_in_the_file_and_drills_the_net_class_size() {
    let board = parse_board(include_str!("../data/weird/zero_drill_via.kicad_pcb")).unwrap();
    assert!(write_board(&board).contains("(drill 0)"));
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("zero_drill_via.d356");
    assert!(Ipc356dWriter::new(&board, BoardFile::new(Path::new("zero_drill_via.kicad_pcb"))).write(&scratch));
    let written = std::fs::read_to_string(&scratch).unwrap();
    let via = written.lines().find(|line| line.contains("VIA")).unwrap();
    assert!(via.contains("D0118PA00"), "{via}");
}

#[test]
fn a_quoted_string_ends_on_its_own_line() {
    for source in ["(a \"b\nc\")", "(a \"b\\\nc\")"] {
        assert_eq!(parse(source).unwrap_err().kind, ParseErrorKind::UnterminatedString, "{source:?}");
    }
    assert!(parse("(a \"b\\nc\"\n(d \"e\"))").is_ok());
}

#[test]
fn the_gerber_job_file_reads_the_net_classes_of_an_old_board() {
    let board = parse_board(include_str!("../data/weird/legacy_net_class.kicad_pcb")).unwrap();
    let file = BoardFile::new(Path::new("legacy_net_class.kicad_pcb"));
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("legacy_net_class-job.gbrjob");
    assert!(GerberJobfileWriter::new(&board, &file, None, PlotConnectivity::Built(&ConnectivityData::default())).create_job_file(&scratch, &DateTime::now()));
    let written = std::fs::read_to_string(&scratch).unwrap();
    assert!(written.contains("\"TrackToTrack\": 0.15"), "{written}");
}

#[test]
fn a_nearly_straight_arc_has_kicads_length() {
    let board = parse_board(include_str!("../data/weird/nearly_straight_arc.kicad_pcb")).unwrap();
    let Some(BoardTrack::Track(arc)) = board.tracks.first() else { panic!("the board has one arc") };
    assert_eq!(format!("{:.4}", track_length(arc) / 1e6), "4.9311");
}

#[test]
fn a_rules_file_names_a_layer_by_the_boards_own_name() {
    let board = parse_board(include_str!("../data/weird/user_layer_names.kicad_pcb")).unwrap();
    let design = BoardDesignSettings::load(None, &board);
    let net_settings = NetSettings::load(None, &board.legacy);
    let connectivity = ConnectivityData::default();
    let expr = ExprBoard::new(&board, &design, &net_settings, &connectivity);
    let rules = "(version 1)\n(rule x (layer \"?.Silkscreen\") (constraint text_height (min 1mm)))\n";
    let error = DrcEngine::with_rules_text(&expr, Some(rules), "x").1;
    assert!(error.is_none(), "{error:?}");
}

#[test]
fn an_extends_that_would_close_a_cycle_is_dropped_as_set_parent_does() {
    let lib = parse_symbol_lib(include_str!("../data/weird/extends_cycle.kicad_sym")).unwrap();
    let written = write_symbol_lib(&lib);
    let lines: Vec<&str> = written.lines().filter(|line| line.starts_with("\t(symbol \"") || line.contains("(extends ")).map(str::trim).collect();
    assert_eq!(lines, ["(symbol \"B\"", "(symbol \"C\"", "(symbol \"A\"", "(extends \"B\")"]);
}

#[test]
fn boards_that_reach_the_coordinate_limits_load_and_save_without_a_panic() {
    for text in [include_str!("../data/weird/limits/spans_everything.kicad_pcb"), include_str!("../data/weird/limits/tracks_and_vias.kicad_pcb"), include_str!("../data/weird/limits/footprints.kicad_pcb")] {
        let mut board = parse_board(text).unwrap();
        build_connectivity(&mut board);
        assert!(write_board(&board).ends_with(")\n"));
    }
}

#[test]
fn a_hole_with_no_copper_takes_no_net_from_a_numbered_net() {
    let pad = |name: &str, size: f64| format!("(pad \"{name}\" np_thru_hole circle (at 0 0) (size {size} {size}) (drill 3.2) (layers F&B.Cu *.Mask) (net 1 \"x\"))");
    let text = format!(
        "(kicad_pcb (version 20210126) (generator pcbnew) (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal)) (net 0 \"\") (net 1 \"x\") (footprint \"A\" (layer \"F.Cu\") (at 0 0) {} {}))",
        pad("1", 3.2),
        pad("2", 4.0)
    );
    let saved = write_board(&parse_board(&text).unwrap());
    assert_eq!(saved.matches("(net \"x\")").count(), 1, "{saved}");
}

#[test]
fn a_mirror_written_after_the_fields_turns_them_with_the_symbol() {
    let screen = parse_schematic(include_str!("../data/weird/mirror_after_fields.kicad_sch")).unwrap();
    let saved = write_schematic(&screen);
    assert!(saved.contains("(at 220.98 43.18 0)") && saved.contains("(at 220.98 45.72 0)"), "{saved}");
}

#[test]
fn the_revision_of_the_gerber_header_expands_the_projects_text_variables() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("revision");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("rev.kicad_pcb");
    std::fs::write(path.with_extension("kicad_pro"), "{\"text_variables\": {\"version\": \"d33ed0f\"}}").unwrap();
    let board = parse_board("(kicad_pcb (version 20241229) (generator \"pcbnew\") (title_block (rev \"${version}\")))").unwrap();
    let loaded = loaded_from(board, &path, None);
    let writer = GerberJobfileWriter::new(&loaded.board, &loaded.file, None, PlotConnectivity::Built(&loaded.connectivity));
    let job = folder.join("rev.gbrjob");
    assert!(writer.create_job_file(&job, &DateTime::now()));
    assert!(std::fs::read_to_string(&job).unwrap().contains("\"Revision\": \"d33ed0f\""));
}

#[test]
fn an_erc_exclusion_is_a_marker_item_that_reorders_the_screen() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/weird/excluded_markers.kicad_sch");
    let loaded = load_schematic(&file).unwrap();
    assert_eq!(load_item_orders(&loaded), [[1, 2, 4, 0, 3, 5]]);
}

#[test]
fn an_erc_exclusion_in_the_old_form_is_migrated() {
    let project = ProjectFile::parse(include_str!("../data/weird/legacy_exclusion.kicad_pro")).unwrap();
    let settings = ErcSettings::from_project(Some(&project));
    let first = "endpoint_off_grid|300000|400000|00000000-0000-4000-8000-000000000002|00000000-0000-0000-0000-000000000000|||";
    assert_eq!(settings.exclusions.iter().next().map(String::as_str), Some(first));
    assert_eq!(settings.exclusions.len(), 2);
}

#[test]
fn project_quiver_lost_a_silk_edge_violation_to_stored_glyphs_that_kicad_drops_on_load() {
    let board = parse_board(include_str!("../data/weird/stored_glyphs.kicad_pcb")).unwrap();
    let model = format!("{board:?}");
    assert_eq!(model.matches("RenderCache {").count(), 1);
}

#[test]
fn circuit_collection_crashed_an_svg_export_on_a_tab_in_mirrored_silk_text() {
    let size = V2::new(-1_000_000, 1_000_000);
    let width = Font::Stroke(StrokeFont::default_font()).string_boundary_limits("a\tb", size, 150_000, false, false, &Metrics::DEFAULT).x;
    assert_eq!(format!("{:.4}", f64::from(width) / 1e6), "2146.9506");
}
