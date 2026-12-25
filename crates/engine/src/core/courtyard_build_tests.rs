use std::sync::mpsc;
use std::time::Duration;

use serde_json::json;

use super::Engine;
use super::pcb_courtyard_conflicts::Conflict;
use super::pcb_tests::call;
use crate::geom::V2;
use crate::kiid::Kiid;

fn open() -> Engine {
    Engine::open(&crate::test_ref::reference("kicad/demos").join("pic_programmer/pic_programmer.kicad_pcb")).unwrap()
}

fn colliding() -> (Kiid, V2) {
    let engine = open();
    let footprints = &engine.design().pcb().footprints;
    let found = footprints.iter().take(12).find_map(|a| {
        footprints.iter().take(12).filter(|b| b.uuid != a.uuid).map(|b| b.pos - a.pos).find(|&by| engine.courtyard_conflicts(&[a.uuid], by, true).is_ok_and(|found| !found.is_empty())).map(|by| (a.uuid, by))
    });
    found.expect("one of the first footprints collides when it moves onto another")
}

fn built_in_the_background(label: &str, engine: &Engine, id: Kiid, offset: V2) -> Vec<Conflict> {
    let (tell, told) = mpsc::channel();
    let cold = engine.courtyard_conflicts_without_waiting(&[id], offset, true, move || {
        let _ = tell.send(());
    });
    assert!(cold.is_none(), "{label}: a cold session gives no answer and builds nothing on the caller's thread");
    told.recv_timeout(Duration::from_secs(60)).expect("the build tells when it has landed");
    engine.courtyard_conflicts_without_waiting(&[id], offset, true, || {}).expect("the built session answers").unwrap()
}

#[test]
fn every_cold_courtyard_session_is_built_off_the_calling_thread_and_then_answers_as_a_warm_one() {
    let (moving, offset) = colliding();
    let (engine, mut warm) = (open(), open());
    let expected = warm.courtyard_conflicts(&[moving], offset, true).unwrap();
    assert!(!expected.is_empty());
    assert_eq!(built_in_the_background("a project just opened", &engine, moving, offset), expected);

    let mut engine = engine;
    let other = engine.design().pcb().footprints.iter().find(|footprint| footprint.uuid != moving).unwrap().uuid.to_string();
    let edit = [call("item.move", json!({ "ids": [other], "dx": 5_000_000, "dy": 0 }))];
    engine.apply_batch(&edit).unwrap();
    warm.apply_batch(&edit).unwrap();
    let edited = warm.courtyard_conflicts(&[moving], offset, true).unwrap();
    assert_eq!(built_in_the_background("after an edit", &engine, moving, offset), edited);

    engine.undo().unwrap();
    warm.undo().unwrap();
    let undone = warm.courtyard_conflicts(&[moving], offset, true).unwrap();
    assert_eq!(undone, expected);
    assert_eq!(built_in_the_background("after an undo", &engine, moving, offset), undone);

    std::thread::sleep(Duration::from_millis(900));
    assert_eq!(built_in_the_background("after the idle drop", &engine, moving, offset), expected);
}
