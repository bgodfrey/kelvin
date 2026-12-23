use std::time::Duration;

use kelvin_engine::core::Engine;

use crate::tests::{BOARD, engine, error, go, value};
use crate::{Limits, Mode, Script, run};

pub(crate) fn folder_bytes(root: &std::path::Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    fn walk(dir: &std::path::Path, root: &std::path::Path, out: &mut std::collections::BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if path.is_dir() {
                walk(&path, root, out);
            } else {
                out.insert(path.strip_prefix(root).unwrap().display().to_string(), std::fs::read(&path).unwrap());
            }
        }
    }
    let mut out = std::collections::BTreeMap::new();
    if root.is_dir() {
        walk(root, root, &mut out);
    }
    out
}

#[test]
fn a_long_drc_stops_at_the_wall_limit() {
    let dir = crate::testing::scratch("slow-drc-timeout");
    let file = dir.join("slow-t.kicad_pcb");
    std::fs::write(&file, BOARD).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    unsafe { std::env::set_var("KELVIN_SLOW_BOARD", "slow-t.kicad_pcb") };
    let mut script = Script::agent("return kelvin.drc()", crate::Caller::User);
    script.limits = Limits { wall: Duration::from_millis(500), ..Limits::default() };
    let started = std::time::Instant::now();
    let outcome = run(&mut engine, script, Mode::Apply);
    let elapsed = started.elapsed();
    unsafe { std::env::remove_var("KELVIN_SLOW_BOARD") };
    let text = error(outcome);
    assert!(text.contains("time limit"), "{text}");
    assert!(elapsed < Duration::from_millis(1500), "the run failed after {elapsed:?}");
    assert!(!engine.drafting() && engine.modified().is_empty() && engine.undo_depth() == 0);
}

#[test]
fn a_failed_run_removes_an_imported_part() {
    let mut engine = engine("part-rollback");
    let folder = engine.design().dir.clone();
    std::fs::write(folder.join("t.kicad_pro"), "{}\n").unwrap();
    let cache = crate::testing::scratch("part-rollback-cache");
    for sub in ["component", "data", "model"] {
        std::fs::create_dir_all(cache.join(sub)).unwrap();
    }
    std::fs::write(cache.join("component/C900001.json"), include_bytes!("../../engine/src/parts/fixtures/component/C900001.json")).unwrap();
    std::fs::write(cache.join("data/C900001.json"), include_bytes!("../../engine/src/parts/fixtures/data/C900001.json")).unwrap();
    let cube = include_str!("../../engine/src/pcb/model3d/step/cube.step");
    for model in ["model01", "model02", "model03", "model04", "model07"] {
        std::fs::write(cache.join(format!("model/{model}.step")), cube).unwrap();
    }
    std::fs::write(cache.join("model/model06.step"), format!("{cube}/* another body */\n")).unwrap();
    unsafe { std::env::set_var("KELVIN_PARTS_CACHE", &cache) };
    let before = folder_bytes(&folder);
    let failed = error(go(&mut engine, "kelvin.parts.import({number: 'C900001'}); throw new Error('boom')", Mode::Apply));
    assert!(failed.contains("boom"), "{failed}");
    assert_eq!(folder_bytes(&folder), before, "the failed run left imported part files behind");
    let imported = value(go(&mut engine, "return kelvin.parts.import({number: 'C900001'})", Mode::Apply));
    unsafe { std::env::remove_var("KELVIN_PARTS_CACHE") };
    assert!(imported["symbol_id"].as_str().is_some_and(|id| !id.is_empty()), "{imported:#}");
    assert_ne!(folder_bytes(&folder), before, "the same import wrote nothing on success");
}
