use std::path::PathBuf;

use serde_json::json;

use super::Engine;
use super::checks::DrcInput;
use super::pcb_tests::call;
use crate::pcb::board::Board;
use crate::progress_reporter::ProgressReporter;

fn copy_of(relative: &str) -> (PathBuf, Engine) {
    let reference = std::env::var("KELVIN_REF").expect("KELVIN_REF names the reference directory");
    let source = PathBuf::from(reference).join("kicad/qa/data").join(relative);
    static COPIES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let copy = COPIES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = crate::test_ref::scratch(&format!("zone-merge-{copy}-{}", source.file_stem().unwrap().to_string_lossy()));
    let file = dir.join(source.file_name().unwrap());
    std::fs::copy(&source, &file).unwrap_or_else(|error| panic!("{}: {error}", source.display()));
    for extension in ["kicad_pro", "kicad_dru"] {
        let companion = source.with_extension(extension);
        if companion.exists() {
            std::fs::copy(&companion, file.with_extension(extension)).unwrap();
        }
    }
    let engine = Engine::open(&file).unwrap();
    (dir, engine)
}

fn filled_parts(board: &Board) -> (Vec<crate::pcb::zone::Zone>, Vec<crate::pcb::footprint::Footprint>, Vec<crate::pcb::track::BoardTrack>) {
    let forced = |footprint: &crate::pcb::footprint::Footprint| {
        let mut footprint = footprint.clone();
        for pad in &mut footprint.pads {
            pad.zone_layer_overrides.drop_unforced();
        }
        footprint
    };
    (board.zones.iter().map(|zone| crate::pcb::zone::Zone::clone(zone)).collect(), board.footprints.iter().map(|footprint| forced(footprint)).collect(), board.tracks.to_vec())
}

#[test]
fn a_zone_fill_reports_no_footprint_as_modified_for_the_overrides_it_clears() {
    let (dir, mut engine) = copy_of("cli/artwork_generation_regressions/ZoneFill-4.0.7.kicad_pcb");
    assert!(!engine.design().pcb().footprints.is_empty());
    let applied = engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
    assert!(applied.diff.modified.iter().all(|change| change.kind != "footprint"), "{:?}", applied.diff.modified.iter().filter(|change| change.kind == "footprint").count());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn refilled_zones_are_kept_when_ids_repeat_in_the_board_or_in_the_teardrops_and_one_undo_takes_them_back() {
    for relative in ["cli/artwork_generation_regressions/ZoneFill-4.0.7.kicad_pcb", "pcbnew/issue19405_roundrect_teardrop.kicad_pcb"] {
        let (dir, mut engine) = copy_of(relative);
        let before = filled_parts(engine.design().pcb());
        let mut input = DrcInput::new(&engine).unwrap();
        let filled = input.refill_zones(&ProgressReporter::new(0)).unwrap().0;
        let of = engine.stamp();
        assert!(engine.hand_over_filled_board(filled.clone(), &of));

        engine.apply_batch(&[call("zone.merge_filled", json!({}))]).unwrap_or_else(|error| panic!("{relative}: {error}"));
        let (zones, footprints, tracks) = filled_parts(engine.design().pcb());
        let (want_zones, want_footprints, want_tracks) = filled_parts(&filled);
        assert_eq!(zones, want_zones, "{relative}: the zones are the refilled ones");
        assert_eq!(footprints, want_footprints, "{relative}");
        assert_eq!(tracks, want_tracks, "{relative}");

        engine.undo().unwrap();
        assert_eq!(filled_parts(engine.design().pcb()), before, "{relative}: one undo takes the fill back");

        engine.redo().unwrap();
        assert_eq!(filled_parts(engine.design().pcb()).0, want_zones, "{relative}: redo gives it again");
        engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap_or_else(|error| panic!("{relative}: second fill: {error}"));
        assert_eq!(engine.design().pcb().footprints.len(), before.1.len(), "{relative}: a second fill removes no footprint");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn the_merge_of_a_background_fill_marks_no_zone_for_a_refill() {
    let (dir, mut engine) = copy_of("pcbnew/issue18142.kicad_pcb");
    engine.apply_batch(&[call("zone.unfill", json!({}))]).unwrap();
    let input = engine.zone_fill_input().unwrap();
    let of = input.stamp().clone();
    let filled = input.run(&ProgressReporter::new(0)).unwrap().unwrap().0;
    assert!(engine.hand_over_filled_board(filled, &of));
    engine.apply_batch(&[call("zone.merge_filled", json!({}))]).unwrap();
    assert!(engine.dirty_zones().is_empty(), "the zones were just filled: {:?}", engine.dirty_zones());
    let _ = std::fs::remove_dir_all(&dir);
}
