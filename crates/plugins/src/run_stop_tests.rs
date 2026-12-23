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
fn a_command_running_when_the_wall_passes_hands_its_result_to_the_script() {
    let mut engine = engine("late-batch");
    let mut script = Script::agent(r#"kelvin.apply(Array.from({length: 15000}, () => ({command: "item.move", args: {ids: ["R1"], dx: 1000}}))); return 1"#, crate::Caller::User);
    script.limits = Limits { wall: Duration::from_millis(300), grace: Duration::from_secs(30), ..Limits::default() };
    assert_eq!(value(run(&mut engine, script, Mode::Apply)), 1);
    assert!(!engine.modified().is_empty());
}

#[test]
fn a_command_that_ignores_the_wall_and_outlasts_the_grace_still_hands_back_its_result() {
    let dir = crate::testing::scratch("late-route");
    let pad = |net: usize, x: usize, y: usize| format!("(footprint \"P\" (layer \"F.Cu\") (uuid \"cccccccc-{y:04}-4000-8000-{net:012}\") (at {x} {y}) (pad \"1\" smd circle (at 0 0) (size 0.8 0.8) (layers \"F.Cu\") (net \"N{net}\") (uuid \"dddddddd-{y:04}-4000-8000-{net:012}\")))\n");
    let pads: String = (0..12).map(|net| pad(net, 100 + 2 * net, 100) + &pad(net, 100 + 2 * (11 - net), 130)).collect();
    let board = format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))\n(gr_rect (start 90 90) (end 170 140) (stroke (width 0.05) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"eeeeeeee-0000-4000-8000-000000000001\"))\n{pads})\n");
    std::fs::write(dir.join("t.kicad_pro"), "{}\n").unwrap();
    std::fs::write(dir.join("t.kicad_pcb"), board).unwrap();
    let mut engine = Engine::open(&dir.join("t.kicad_pcb")).unwrap();
    let mut script = Script::agent("kelvin.apply('board.autoroute', {}); return 1", crate::Caller::User);
    script.limits = Limits { wall: Duration::from_millis(1000), grace: Duration::from_millis(500), ..Limits::default() };
    let started = std::time::Instant::now();
    let outcome = run(&mut engine, script, Mode::Apply);
    assert!(started.elapsed() > Duration::from_millis(1500), "the route was too short to prove anything: {:?}", started.elapsed());
    assert_eq!(value(outcome), 1);
    assert!(!engine.modified().is_empty());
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

#[test]
fn a_batch_longer_than_the_script_limit_is_not_cut_off() {
    let mut engine = engine("long-batch");
    let mut script = Script::agent(r#"kelvin.apply(Array.from({length: 15000}, () => ({command: "item.move", args: {ids: ["R1"], dx: 1000}}))); return 1"#, crate::Caller::User);
    script.limits = Limits { cpu: Duration::from_millis(500), ..Limits::default() };
    let started = std::time::Instant::now();
    value(run(&mut engine, script, Mode::Apply));
    assert!(started.elapsed() > Duration::from_millis(800), "the batch was too short to prove anything: {:?}", started.elapsed());
}
