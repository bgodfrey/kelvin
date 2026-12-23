use serde_json::json;

use super::{Call, Engine};
use crate::pcb::track::BoardTrack;

const SUPPLY: &str = "aaaaaaaa-0000-4000-8000-000000000001";

fn project(name: &str, neighbour_y: f64) -> Engine {
    project_of(name, neighbour_y, 20241229, "")
}

fn project_of(name: &str, neighbour_y: f64, version: u32, extra: &str) -> Engine {
    let pad = |reference: &str, x: f64, uuid: u8| {
        format!(
            "(footprint \"t:p\" (layer \"F.Cu\") (uuid \"bbbbbbbb-0000-4000-8000-0000000000{uuid:02}\") (at {x} 100)
               (property \"Reference\" \"{reference}\" (at 0 0) (layer \"F.Fab\") (uuid \"cccccccc-0000-4000-8000-0000000000{uuid:02}\"))
               (pad \"1\" smd rect (at 0 0) (size 0.2 0.2) (layers \"F.Cu\") (net 1 \"VCC\") (pintype \"power_in\") (uuid \"dddddddd-0000-4000-8000-0000000000{uuid:02}\"))
               (pad \"2\" smd rect (at 0 2) (size 0.2 0.2) (layers \"F.Cu\") (net 2 \"GND\") (pintype \"power_in\") (uuid \"eeeeeeee-0000-4000-8000-0000000000{uuid:02}\")))"
        )
    };
    let board = format!(
        "(kicad_pcb (version {version}) (generator \"pcbnew\") (general (thickness 1.6))
         (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))
         (net 0 \"\") (net 1 \"VCC\") (net 2 \"GND\") (net 3 \"N\") {extra}
         {} {}
         (segment (start 100 100) (end 130 100) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"{SUPPLY}\"))
         (segment (start 100 102) (end 130 102) (width 0.25) (layer \"F.Cu\") (net 2) (uuid \"aaaaaaaa-0000-4000-8000-000000000002\"))
         (segment (start 105 {neighbour_y}) (end 125 {neighbour_y}) (width 0.25) (layer \"F.Cu\") (net 3) (uuid \"aaaaaaaa-0000-4000-8000-000000000003\")))",
        pad("J1", 100.0, 1),
        pad("U1", 130.0, 2),
    );
    let dir = crate::test_ref::scratch(name);
    std::fs::write(dir.join("t.kicad_pcb"), board).unwrap();
    std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
    Engine::open(&dir.join("t.kicad_pro")).unwrap()
}

fn width(engine: &Engine) -> i32 {
    engine
        .design()
        .pcb()
        .tracks
        .iter()
        .find_map(|item| match item {
            BoardTrack::Track(track) if track.uuid.to_string() == SUPPLY => Some(track.width),
            _ => None,
        })
        .unwrap()
}

fn widen(engine: &mut Engine) -> bool {
    engine.apply_batch(&[Call { command: "board.xray_widen".into(), args: json!({ "power": ["J1=5"] }) }]).map_err(|error| eprintln!("widen: {error:?}")).is_ok()
}

#[test]
fn widening_takes_the_widest_step_the_clearance_allows_and_undoes() {
    let mut free = project("xray-widen-free", 105.0);
    assert!(widen(&mut free));
    assert_eq!(width(&free), 500_000);
    free.undo();
    assert_eq!(width(&free), 250_000);

    let mut near = project("xray-widen-near", 100.55);
    assert!(widen(&mut near));
    assert_eq!(width(&near), 375_000, "0.5 mm would leave less than 0.2 mm to the neighbour at 0.55 mm");

    let mut tight = project("xray-widen-tight", 100.46);
    assert!(!widen(&mut tight));
    assert_eq!(width(&tight), 250_000);
}

#[test]
fn widening_reports_a_second_fault_on_a_track_that_already_has_one() {
    let other = "(net 4 \"M\") (segment (start 105 100.38) (end 125 100.38) (width 0.25) (layer \"F.Cu\") (net 4) (uuid \"aaaaaaaa-0000-4000-8000-000000000004\"))";
    let mut engine = project_of("xray-widen-second-fault", 99.45, 20241229, other);
    assert!(widen(&mut engine));
    assert_eq!(width(&engine), 375_000, "0.5 mm would add a clearance fault to the second neighbour");
}

#[test]
fn a_stopped_widening_leaves_the_board_as_it_was() {
    let mut engine = project("xray-widen-stopped", 105.0);
    let job = std::sync::Arc::new(super::job::Job::default());
    engine.set_run_job(job.clone());
    job.cancel();
    assert!(!widen(&mut engine));
    assert_eq!(width(&engine), 250_000);
    assert_eq!(engine.undo_depth(), 0);
}

#[test]
fn a_kicad_11_board_with_copper_kelvin_cannot_read_is_reported_incomplete_and_not_widened() {
    let ellipse = "(gr_ellipse (center 115 110) (radius_x 1) (radius_y 1) (rotation_angle 0) (stroke (width 0.1) (type solid)) (fill no) (layer \"F.Cu\") (uuid \"77777777-7777-7777-7777-777777777777\"))";
    let mut engine = project_of("xray-widen-unread", 105.0, 20261031, ellipse);
    let board = engine.design().pcb();
    let report = crate::xray::analyze(board, &crate::xray::guess_setup(board), None).unwrap();
    assert!(report.text().starts_with("This result is incomplete"), "{}", report.text());
    assert!(!widen(&mut engine));
    assert_eq!(width(&engine), 250_000);
}

#[test]
fn without_a_part_widening_moves_on_from_a_chip_whose_tracks_cannot_be_widened() {
    let branch = "bbbbbbbb-0000-4000-8000-000000000099";
    let second = format!(
        "(footprint \"t:p\" (layer \"F.Cu\") (uuid \"bbbbbbbb-0000-4000-8000-000000000003\") (at 125 104)
           (property \"Reference\" \"U2\" (at 0 0) (layer \"F.Fab\") (uuid \"cccccccc-0000-4000-8000-000000000003\"))
           (pad \"1\" smd rect (at 0 0) (size 0.2 0.2) (layers \"F.Cu\") (net 1 \"VCC\") (pintype \"power_in\") (uuid \"dddddddd-0000-4000-8000-000000000003\")))
         (segment (start 100 100) (end 100 104) (width 0.25) (locked yes) (layer \"F.Cu\") (net 1) (uuid \"aaaaaaaa-0000-4000-8000-000000000005\"))
         (segment (start 100 104) (end 125 104) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"{branch}\"))"
    );
    let built = project_of("xray-widen-next-chip", 108.0, 20241229, &second);
    let file = built.design().dir.join("t.kicad_pcb");
    let text = std::fs::read_to_string(&file).unwrap().replace(&format!("(net 1) (uuid \"{SUPPLY}\")"), &format!("(net 1) (locked yes) (uuid \"{SUPPLY}\")"));
    std::fs::write(&file, text).unwrap();
    let mut engine = Engine::open(&file.with_extension("kicad_pro")).unwrap();
    assert!(widen(&mut engine));
    let widths: Vec<i32> = engine.design().pcb().tracks.iter().filter_map(|item| match item {
        BoardTrack::Track(track) if track.uuid.to_string() == branch => Some(track.width),
        _ => None,
    }).collect();
    assert_eq!(widths, [500_000]);
    assert_eq!(width(&engine), 250_000, "the locked track of the first chip stays");
}
