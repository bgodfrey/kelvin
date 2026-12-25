use serde_json::json;

use crate::pcb::track::BoardTrack;

use super::pcb_tests::{board_with_project, call, footprint};

#[test]
fn import_specctra_session_moves_the_footprint_and_replaces_the_tracks() {
    let mut engine = board_with_project("specctra-ses", &footprint(""));
    let session = "(session \"b.ses\"\n  (base_design \"b.dsn\")\n  (placement\n    (resolution um 10)\n    (component \"R\"\n      (place \"R1\" 200000 -100000 front 90)\n      (place \"R9\" 0 0 front 0)\n    )\n  )\n  (routes\n    (resolution um 10)\n    (library_out\n      (padstack \"Via[0-1]_800:400_um\"\n        (shape (circle \"F.Cu\" 8000 0 0))\n        (shape (circle \"B.Cu\" 8000 0 0))\n        (attach off)\n      )\n    )\n    (network_out\n      (net \"\"\n        (wire (path \"F.Cu\" 2500 0 0 100000 0))\n        (wire (path \"In1.Cu\" 2500 0 0 100000 0))\n        (via \"Via[0-1]_800:400_um\" 100000 0)\n      )\n    )\n  )\n)\n";
    let applied = engine.apply_batch(&[call("board.import_specctra_session", json!({ "text": session }))]).unwrap();
    assert_eq!(applied.output[0]["skipped"], 2, "{:?}", applied.output);
    let dsn = engine.query("board.export_specctra_dsn", &json!({})).unwrap();
    let text = dsn["text"].as_str().unwrap();
    assert!(text.contains("(place R1 20000 -10000 front 90 (PN 10k))"), "{text}");
    let tracks = &engine.design().pcb().tracks;
    assert_eq!(tracks.len(), 2, "{tracks:?}");
    assert!(tracks.iter().any(|track| matches!(track, BoardTrack::Track(track) if track.end.x == 10_000_000 && track.width == 250_000)));
    assert!(tracks.iter().any(|track| matches!(track, BoardTrack::Via(via) if via.pos.x == 10_000_000 && via.padstack.drill.size.x == 400_000)));

    engine.apply_batch(&[call("net_classes.merge", json!({ "classes": [{ "name": "Default", "via_drill_mm": 0.4 }] }))]).unwrap();
    engine.apply_batch(&[call("board.import_specctra_session", json!({ "text": session }))]).unwrap();
    assert!(engine.design().pcb().tracks.iter().any(|track| matches!(track, BoardTrack::Via(via) if via.padstack.drill.size.x == 400_000)), "a via with the drill of its class keeps that drill");

    assert!(engine.apply_batch(&[call("board.import_specctra_session", json!({ "text": "(session)" }))]).is_err());
}
