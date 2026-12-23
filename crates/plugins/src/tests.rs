use std::{path::PathBuf, time::Duration};

use kelvin_engine::core::Engine;
use serde_json::{Value, json};

use crate::{Invocation, Limits, Mode, Outcome, Permission, Permissions, Plugin, Progress, Runner, Scope, Script, Session, run};

pub(crate) const BOARD: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(generator_version "10.0")
	(general (thickness 1.6))
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(net 0 "")
	(gr_rect (start 100 100) (end 140 130) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts") (uuid "11111111-1111-1111-1111-111111111111"))
	(footprint "R" (layer "F.Cu") (uuid "22222222-2222-2222-2222-222222222222") (at 110.13 110.27)
		(property "Reference" "R1" (at 0 0 0) (layer "F.SilkS") (uuid "33333333-3333-3333-3333-333333333333") (effects (font (size 1 1))))
		(property "Value" "10k" (at 0 1 0) (layer "F.Fab") (uuid "44444444-4444-4444-4444-444444444444") (effects (font (size 1 1))))
	)
)
"#;

const ZONES: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(generator_version "10.0")
	(general (thickness 1.6))
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(net 0 "")
	(zone (net "VCC") (layer "F.Cu") (uuid "cccccccc-0000-4000-8000-0000000000a1") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 100 20) (xy 110 20) (xy 110 30) (xy 100 30))) (filled_polygon (layer "F.Cu") (pts (xy 100 20) (xy 110 20) (xy 110 30) (xy 100 30))))
	(zone (net "GND") (layer "B.Cu") (uuid "cccccccc-0000-4000-8000-0000000000a2") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 105 20) (xy 115 20) (xy 115 30) (xy 105 30))) (filled_polygon (layer "B.Cu") (pts (xy 105 20) (xy 115 20) (xy 115 30) (xy 105 30))))
	(via (at 107 25) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net "GND") (uuid "cccccccc-0000-4000-8000-0000000000a3"))
)
"#;

pub(crate) fn engine(name: &str) -> Engine {
    let file = crate::testing::scratch(name).join("t.kicad_pcb");
    std::fs::write(&file, BOARD).unwrap();
    Engine::open(&file).unwrap()
}

pub(crate) fn go(engine: &mut Engine, source: &str, mode: Mode) -> Outcome {
    run(engine, Script::agent(source, crate::Caller::User), mode)
}

pub(crate) fn value(outcome: Outcome) -> Value {
    match outcome.result {
        Ok(value) => value.unwrap_or(Value::Null),
        Err(failure) => panic!("{failure}"),
    }
}

pub(crate) fn error(outcome: Outcome) -> String {
    match outcome.result {
        Ok(value) => panic!("the script succeeded with {value:?}"),
        Err(failure) => failure.to_string(),
    }
}

const MOVE: &str = r#"const r = kelvin.footprint("R1");
kelvin.apply("item.move", {ids: [r.id], dx: mm(1)});
kelvin.apply("item.move", {ids: [r.id], dy: mm(2)});
const after = kelvin.footprint("R1");
return [after.x - r.x, after.y - r.y];"#;

#[test]
fn a_script_sees_its_own_writes_and_is_one_undo_step() {
    let mut engine = engine("undo");
    let outcome = go(&mut engine, MOVE, Mode::Apply);
    assert_eq!(outcome.diff.modified.len(), 1);
    assert_eq!(value(outcome), json!([1_000_000, 2_000_000]));
    assert_eq!(engine.undo_depth(), 1);
    engine.undo().unwrap();
    assert_eq!(value(go(&mut engine, r#"kelvin.footprint("R1").x"#, Mode::Apply)), json!(110_130_000));
    assert!(!engine.can_undo() && engine.can_redo());
}

#[test]
fn apply_and_query_read_whole_numbers_as_nanometres_and_mm_only_with_a_unit() {
    let mut engine = engine("dialect");
    let moved = value(go(
        &mut engine,
        r#"const r = kelvin.footprint("R1");
kelvin.apply("item.move", {ids: ["R1"], dx: "1.27mm"});
kelvin.apply("item.move", {ids: [r.id], dx: 1270000});
kelvin.apply("item.move", {ids: ["R1"], dx: "500nm", dy: mm(2)});
const after = kelvin.footprint("R1");
return [after.x - r.x, after.y - r.y];"#,
        Mode::Apply,
    ));
    assert_eq!(moved, json!([2_540_500, 2_000_000]));
    let fraction = error(go(&mut engine, r#"kelvin.apply("item.move", {ids: ["R1"], dx: 1.27})"#, Mode::Apply));
    assert!(fraction.contains("not a whole number") && fraction.contains("mm(1.27)"), "{fraction}");
    let bare = error(go(&mut engine, r#"kelvin.apply("item.move", {ids: ["R1"], dx: "1.27"})"#, Mode::Apply));
    assert!(bare.contains("has no unit"), "{bare}");
    let unknown = error(go(&mut engine, r#"kelvin.apply("item.move", {ids: ["R9"], dx: mm(1)})"#, Mode::Apply));
    assert!(unknown.contains("R9"), "{unknown}");
    let point = error(go(&mut engine, r#"kelvin.query("board.select_point", {point: [110.49, 78.867]})"#, Mode::Apply));
    assert!(point.contains("not a whole number") && point.contains("mm(110.49)"), "{point}");
    value(go(&mut engine, r#"kelvin.query("board.select_point", {point: ["110.49mm", "112.4mm"], pixel: 1000})"#, Mode::Apply));
}

#[test]
fn align_to_grid_snaps_a_part_700_nm_off_the_grid() {
    let mut engine = engine("align-to-grid");
    value(go(&mut engine, r#"kelvin.apply("item.move", {ids: ["R1"], dx: 360700, dy: 0})"#, Mode::Apply));
    assert_eq!(value(go(&mut engine, r#"kelvin.footprint("R1").x"#, Mode::Apply)), json!(110_490_700));
    let plugin = Plugin::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/align-to-grid"), Scope::User).unwrap();
    let params = json!({ "refs": "R1", "grid_mm": 1.27, "move_routed": false, "keep_rules": false, "refill": false });
    let invocation = Invocation { params: params.as_object().unwrap(), selection: &[], callable: Vec::new(), mode: Mode::Apply, limits: None, external: false };
    value(Runner::new(crate::Caller::User).run(&mut engine, &plugin, invocation).unwrap());
    assert_eq!(value(go(&mut engine, r#"kelvin.footprint("R1").x"#, Mode::Apply)), json!(110_490_000));
}

#[test]
fn a_preview_or_a_throw_leaves_history_and_the_unsaved_state_alone() {
    let mut engine = engine("preview");
    value(go(&mut engine, MOVE, Mode::Apply));
    engine.undo().unwrap();
    engine.save().unwrap();
    let preview = go(&mut engine, MOVE, Mode::Preview);
    assert_eq!(preview.diff.modified.len(), 1);
    let thrown = go(&mut engine, "kelvin.apply('item.delete', {ids: [kelvin.footprint('R1').id]});\nnull.x", Mode::Apply);
    assert!(thrown.diff.is_empty());
    let text = error(thrown);
    assert!(text.contains("TypeError (script.js:2") && text.contains("at line: null.x"), "{text}");
    assert!(engine.can_redo() && !engine.can_undo() && engine.modified().is_empty());
    assert_eq!(value(go(&mut engine, "kelvin.footprints().length", Mode::Apply)), json!(1));
}

#[test]
fn endless_scripts_and_memory_hogs_are_stopped() {
    let mut engine = engine("limits");
    let limited = |source: &str| {
        let mut script = Script::agent(source, crate::Caller::User);
        script.limits = Limits { cpu: Duration::from_millis(200), memory: 32 << 20, ..Limits::default() };
        script
    };
    for source in [
        "for (;;) {}",
        "try { for (;;) {} } catch (e) {}\nreturn 1",
        "const again = () => { Promise.resolve().then(again) }; again(); await new Promise(() => {})",
        "for (;;) { try { kelvin.footprints() } catch (e) {} }",
        "Array.prototype.reverse.call({length: Number.MAX_SAFE_INTEGER})",
        "/(a+)+$/.test('a'.repeat(64) + '!')",
    ] {
        let started = std::time::Instant::now();
        let text = error(run(&mut engine, limited(source), Mode::Apply));
        assert!(text.contains("time limit"), "{source}: {text}");
        assert!(started.elapsed() < Duration::from_secs(3), "{source}: {:?}", started.elapsed());
    }
    for source in ["const all = []; for (;;) all.push('x'.repeat(1 << 20) + all.length)", "globalThis.all = []; for (;;) all.push({a: [1, 2, 3]})"] {
        let mut script = limited(source);
        script.limits.cpu = Duration::from_secs(10);
        let text = error(run(&mut engine, script, Mode::Apply));
        assert!(text.contains("memory limit"), "{source}: {text}");
    }
    let thrown = error(go(&mut engine, "throw null", Mode::Apply));
    assert!(thrown.contains("the script threw") && thrown.contains("null"), "{thrown}");
    let looping = error(run(&mut engine, limited("throw {toJSON() { for (;;) {} }}"), Mode::Apply));
    assert!(looping.contains("time limit") && looping.contains("thrown value"), "{looping}");
    assert_eq!(value(go(&mut engine, "const s = `a\nexport b`; return s", Mode::Apply)), json!("a\nexport b"));
    let deep = error(go(&mut engine, "const f = () => f(); f()", Mode::Apply));
    assert!(deep.to_lowercase().contains("stack"), "{deep}");
    assert!(error(go(&mut engine, "await new Promise(() => {})", Mode::Apply)).contains("never finished"));
    assert_eq!(value(go(&mut engine, "1 + 1", Mode::Apply)), json!(2));
}

#[test]
fn the_sandbox_has_no_way_out() {
    let mut engine = engine("sandbox");
    let found = value(go(&mut engine, "[typeof require, typeof process, typeof fetch, typeof setTimeout, typeof std, typeof os, typeof __kelvinHost]", Mode::Apply));
    assert_eq!(found, json!(vec!["undefined"; 7]));
    assert!(error(go(&mut engine, "await import('os')", Mode::Apply)).contains("os"));
    let refused = error(go(&mut engine, "kelvin.apply('board.add_embedded_file', {file: '/etc/hosts'})", Mode::Apply));
    assert!(refused.contains("no file system"), "{refused}");
    for (name, args) in [("sch.bom_generator", "{path: '/bin/sh'}"), ("sim.run", "{}")] {
        let refused = error(go(&mut engine, &format!("kelvin.query('{name}', {args})"), Mode::Apply));
        assert!(refused.contains("not allowed in a script"), "{name}: {refused}");
    }
}

#[test]
fn permissions_are_checked_against_what_changed() {
    let mut engine = engine("permissions");
    let mut script = Script::agent(MOVE, crate::Caller::User);
    script.permissions = Permissions::of(&[Permission::BoardRead]);
    let text = error(run(&mut engine, script, Mode::Apply));
    assert!(text.contains("board.write"), "{text}");
    assert!(!engine.can_undo());
}

#[test]
fn attempts_take_back_only_their_own_changes() {
    let mut engine = engine("attempt");
    let source = r#"const at = (x) => kelvin.apply("board.add_via", {at: [mm(x), mm(120)], allow_drc_violations: true});
at(120);
const failed = kelvin.attempt(() => { at(121); at(122); return false; });
const threw = kelvin.attempt(() => { at(123); kelvin.apply("item.delete", {ids: ["00000000-0000-0000-0000-00000000dead"]}); });
at(124);
return [failed.ok, threw.ok, threw.error.error, kelvin.items({kind: "via"}).map(v => toMm(v.x))];"#;
    assert_eq!(value(go(&mut engine, source, Mode::Apply)), json!([false, false, "command failed", [120, 124]]));
    assert_eq!(engine.undo_depth(), 1);
}

#[test]
fn mistakes_name_a_way_forward() {
    let mut engine = engine("mistakes");
    let text = error(go(&mut engine, "kelvin.apply('board.via', {at: [0, 0]})", Mode::Apply));
    assert!(text.contains("board.add_via"), "{text}");
    let text = error(go(&mut engine, "kelvin.footprint('R7')", Mode::Apply));
    assert!(text.contains("R7") && text.contains("R1"), "{text}");
    let text = error(go(&mut engine, "const a = 1;\nconst b = ;", Mode::Apply));
    assert!(text.contains("SyntaxError (script.js:2"), "{text}");
}

#[test]
fn scripts_may_be_bodies_expressions_functions_or_modules() {
    let mut engine = engine("shapes");
    for source in [
        "return 7",
        "7;",
        "async () => 7",
        "(kelvin, params) => 7",
        "function main() { return 7 }",
        "const x = 7\nreturn x",
        "export default async function (kelvin) { return seven }\nconst seven = 7",
    ] {
        assert_eq!(value(go(&mut engine, source, Mode::Apply)), json!(7), "{source}");
    }
    let outcome = go(&mut engine, "console.log('a', {b: 1n}, new Map([[1, 2]]))", Mode::Apply);
    assert_eq!(outcome.logs.lines, ["a {\"b\":1} {\"1\":2}"]);
    assert_eq!(value(outcome), Value::Null);
}

const PY_MANIFEST: &str = r#"id = "py"
name = "Py"
version = "0.1.0"
description = ""
runtime = "python"
entry = "plugin.py"
permissions = ["board.read", "board.write"]
"#;

fn python(runner: &Runner, engine: &mut Engine, dir: &std::path::Path, body: &str) -> Outcome {
    python_within(60, runner, engine, dir, body)
}

fn python_within(seconds: u64, runner: &Runner, engine: &mut Engine, dir: &std::path::Path, body: &str) -> Outcome {
    std::fs::write(dir.join("kelvin-plugin.toml"), PY_MANIFEST).unwrap();
    std::fs::write(dir.join("plugin.py"), format!("def run(kelvin, params):\n{body}")).unwrap();
    let plugin = Plugin::load(dir, Scope::User).unwrap();
    let limits = Limits { cpu: Duration::from_secs(seconds), ..crate::python::limits() };
    let invocation = Invocation { params: &Default::default(), selection: &[], callable: Vec::new(), mode: Mode::Apply, limits: Some(limits), external: false };
    runner.run(engine, &plugin, invocation).unwrap()
}

#[test]
fn python_reloads_edits_and_a_lost_worker_changes_nothing() {
    let (mut engine, dir) = (engine("python"), crate::testing::scratch("python-plugin"));
    let runner = Runner::new(crate::Caller::User);
    let moved = r#"    r = kelvin.footprint("R1")
    kelvin.apply("item.move", {"ids": [r["id"]], "dx": kelvin.mm(1)})
"#;
    let first = python(&runner, &mut engine, &dir, &format!("{moved}    return kelvin.footprint('R1')['x']"));
    assert_eq!(value(first), json!(111_130_000));
    let edited = python(&runner, &mut engine, &dir, "    return 'edited'");
    assert_eq!(value(edited), json!("edited"));
    for (body, said) in [
        ("    while True: pass", "time"),
        ("    import os\n    os._exit(3)", if cfg!(windows) { "exit code: 3" } else { "exit status: 3" }),
        ("    import sys\n    sys.exit(4)", "exit(4)"),
        ("    raise ValueError('boom')", "ValueError (plugin.py:"),
        ("    kelvin.footprint('R9')", "plugin.py:"),
    ] {
        let seconds = if said == "time" { 1 } else { 60 };
        let outcome = python_within(seconds, &runner, &mut engine, &dir, &format!("{moved}{body}"));
        assert!(outcome.diff.is_empty());
        let text = error(outcome);
        assert!(text.contains(said) && !text.contains("<string>"), "{text}");
    }
    assert_eq!(engine.undo_depth(), 1);
    assert_eq!(value(python(&runner, &mut engine, &dir, "    return kelvin.footprint('R1')['x']")), json!(111_130_000));
}

#[test]
fn a_stepped_run_blocks_nothing_and_can_be_cancelled() {
    let mut engine = engine("stepped");
    let endless = "const r = kelvin.footprint('R1'); kelvin.apply('item.move', {ids: [r.id], dx: mm(1)}); for (;;) {}";
    let mut session = Session::start(&mut engine, Script::agent(endless, crate::Caller::User), Mode::Park).unwrap();
    let mut heavy = 0;
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_millis(300) {
        match session.step(&mut engine, Duration::from_millis(4), false) {
            Progress::Heavy => {
                heavy += 1;
                assert_eq!(session.step(&mut engine, Duration::from_millis(2), true), Progress::Waiting);
            }
            Progress::Waiting => {}
            Progress::Done => panic!("an endless script finished"),
        }
    }
    assert!((1..=2).contains(&heavy), "one hand-over at most for each of the two engine calls, got {heavy}");
    assert!(engine.drafting() && engine.undo().is_none() && engine.save().is_err());
    assert!(Session::start(&mut engine, Script::agent("1", crate::Caller::User), Mode::Apply).err().unwrap().to_string().contains("busy"));
    assert!(engine.begin_draft().is_err() && engine.route_step("route.cancel", &json!({})).is_err());
    let refused = engine.apply_batch(&[kelvin_engine::core::Call { command: "item.delete".into(), args: json!({}) }]).unwrap_err();
    assert!(refused.error.to_string().contains("plugin run"), "{refused}");
    let outcome = session.cancel(&mut engine);
    assert!(outcome.parked.is_none() && error(outcome).contains("cancelled"));
    assert!(!engine.drafting() && engine.modified().is_empty() && !engine.can_undo());
    assert_eq!(value(go(&mut engine, "kelvin.footprint('R1').x", Mode::Apply)), json!(110_130_000));
}

#[test]
fn a_heavy_step_returns_while_the_script_keeps_calling() {
    let mut engine = engine("batch");
    let mut session = Session::start(&mut engine, Script::agent("for (;;) kelvin.drc()", crate::Caller::User), Mode::Park).unwrap();
    while session.step(&mut engine, Duration::from_millis(4), false) == Progress::Waiting {}
    let started = std::time::Instant::now();
    let progress = session.step(&mut engine, Duration::from_millis(5), true);
    assert!(progress == Progress::Waiting && started.elapsed() < Duration::from_secs(2), "{progress:?} after {:?}", started.elapsed());
    assert!(error(session.cancel(&mut engine)).contains("cancelled"));
}

#[test]
fn parked_changes_are_seen_committed_once_and_refused_when_stale() {
    let mut engine = engine("parked");
    let outcome = go(&mut engine, MOVE, Mode::Park);
    let mut parked = outcome.parked.unwrap();
    assert!(engine.modified().is_empty() && !engine.can_undo());
    let seen = engine.inspect_parked(&mut parked, |design, diff| (design.pcb().footprints[0].pos.x, diff.modified.len())).unwrap();
    assert_eq!(seen, (111_130_000, 1));
    assert_eq!(engine.design().pcb().footprints[0].pos.x, 110_130_000);
    assert!(engine.is_current(&parked));
    engine.commit_parked(parked, "Move", kelvin_engine::core::Author::Human).unwrap();
    assert_eq!(engine.design().pcb().footprints[0].pos.x, 111_130_000);
    assert_eq!(engine.undo_depth(), 1);
    engine.undo().unwrap();
    let mut stale = go(&mut engine, MOVE, Mode::Park).parked.unwrap();
    value(go(&mut engine, MOVE, Mode::Apply));
    assert!(!engine.is_current(&stale));
    assert!(engine.inspect_parked(&mut stale, |_, _| ()).is_err());
    assert!(engine.commit_parked(stale, "Move", kelvin_engine::core::Author::Human).is_err());
    assert_eq!(engine.undo_depth(), 1);
}

#[test]
fn nested_plugins_charge_their_caller_and_roll_back_alone() {
    let (mut engine, dir) = (engine("nested"), crate::testing::scratch("nested-plugin"));
    let manifest = "id = \"mover\"\nname = \"Mover\"\nversion = \"0.1.0\"\ndescription = \"\"\nentry = \"index.js\"\nmounts = [\"mcp\"]\npermissions = [\"board.read\", \"board.write\"]\n[[params]]\nname = \"fail\"\nkind = \"bool\"\ndefault = false\n";
    std::fs::write(dir.join("kelvin-plugin.toml"), manifest).unwrap();
    std::fs::write(dir.join("index.js"), "const r = kelvin.footprint('R1'); kelvin.apply('item.move', {ids: [r.id], dx: mm(1)}); if (params.fail) throw new Error('inner'); return 'moved';").unwrap();
    let mover = Plugin::load(&dir, Scope::User).unwrap();
    let mut script = Script::agent("const a = kelvin.plugin('mover'); let b; try { kelvin.plugin('mover', {fail: true}) } catch (e) { b = e.message } return [a, b, kelvin.footprint('R1').x]", crate::Caller::User);
    script.callable = vec![mover.clone()];
    let result = value(run(&mut engine, script, Mode::Apply));
    assert_eq!((&result[0], &result[2]), (&json!("moved"), &json!(111_130_000)));
    assert!(result[1].as_str().unwrap().contains("inner"), "{result}");
    assert_eq!(engine.undo_depth(), 1);
    let mut endless = Script::agent("for (;;) kelvin.plugin('mover')", crate::Caller::User);
    endless.callable = vec![mover];
    endless.limits = Limits { cpu: Duration::from_millis(200), ..Limits::default() };
    let started = std::time::Instant::now();
    let outcome = run(&mut engine, endless, Mode::Apply);
    assert!(outcome.diff.is_empty() && error(outcome).contains("time limit"));
    assert!(started.elapsed() < Duration::from_secs(60), "{:?}", started.elapsed());
}

#[test]
fn a_run_is_bounded_by_its_calls_and_changes() {
    let mut engine = engine("bounded");
    let mut writer = Script::agent("const r = kelvin.footprint('R1'); for (;;) kelvin.apply('item.move', {ids: [r.id], dx: mm(1)})", crate::Caller::User);
    writer.limits = Limits { changes: 50, ..Limits::agent() };
    let started = std::time::Instant::now();
    let text = error(run(&mut engine, writer, Mode::Apply));
    assert!(text.contains("too many changes") && started.elapsed() < Duration::from_secs(10), "{text}");
    let mut reader = Script::agent("for (;;) kelvin.selection()", crate::Caller::User);
    reader.limits = Limits { calls: 1_000, ..Limits::agent() };
    assert!(error(run(&mut engine, reader, Mode::Apply)).contains("too many engine calls"));
    assert!(!engine.can_undo() && engine.modified().is_empty());
    assert_eq!(Limits::agent().wall, Duration::from_secs(120));
}

#[test]
fn a_change_taken_back_in_the_same_run_is_no_change() {
    let mut engine = engine("net");
    let revision = engine.revision();
    let there_and_back = "const r = kelvin.footprint('R1'); kelvin.apply('item.move', {ids: [r.id], dx: mm(1)}); kelvin.apply('item.move', {ids: [r.id], dx: -mm(1)}); return 1";
    let outcome = go(&mut engine, there_and_back, Mode::Apply);
    assert!(outcome.diff.is_empty(), "{:?}", outcome.diff);
    assert!(!engine.can_undo() && engine.modified().is_empty() && engine.revision() == revision);
    let preview = go(&mut engine, MOVE, Mode::Preview);
    assert_eq!(preview.diff.modified.len(), 1);
    assert_eq!((preview.revision, engine.revision()), (revision, revision));
    value(go(&mut engine, MOVE, Mode::Apply));
    assert!(engine.revision() > revision);
}

#[test]
fn board_and_schematic_reads_are_separate_permissions() {
    let mut engine = engine("reads");
    let mut script = Script::agent("kelvin.footprints()", crate::Caller::User);
    script.permissions = Permissions::of(&[Permission::SchematicRead]);
    assert!(error(run(&mut engine, script, Mode::Apply)).contains("board.read"));
    for source in ["kelvin.pads()", "kelvin.drc.local({near: 'R1'})", "kelvin.find({ref: 'R*'})", "kelvin.query('board.statistics')"] {
        let mut script = Script::agent(source, crate::Caller::User);
        script.permissions = Permissions::of(&[Permission::SchematicRead]);
        assert!(error(run(&mut engine, script, Mode::Apply)).contains("board.read"), "{source}");
    }
    for (permission, seen) in [(Permission::SchematicRead, json!(null)), (Permission::BoardRead, json!(1))] {
        let script = Script { permissions: Permissions::of(&[permission]), ..Script::agent("return kelvin.summary().board?.parts ?? null", crate::Caller::User) };
        assert_eq!(value(run(&mut engine, script, Mode::Apply)), seen, "{permission:?}");
    }
}

#[test]
fn the_facade_refuses_nanometres_and_takes_lengths_with_their_unit() {
    let mut engine = engine("facade-units");
    let at = "const r = kelvin.footprint('R1');";
    let mut script = |body: &str| go(&mut engine, &format!("{at} {body}"), Mode::Apply);
    for body in ["return kelvin.find({near: [r.x, r.y], radius: 2})", "return kelvin.near([r.x, r.y], {radius: 2})", "return kelvin.drc.local({box: [r.x - 1e6, r.y - 1e6, r.x + 1e6, r.y + 1e6]})"] {
        let refused = error(script(body));
        assert!(refused.contains("looks like nanometres") && refused.contains("toMm("), "{body}: {refused}");
    }
    assert_eq!(value(script("return kelvin.find({near: [toMm(r.x) + 'mm', toMm(r.y) + 'mm'], radius: '2mm'}).matches")), json!(1));
    assert_eq!(value(script("return kelvin.find({near: [toMm(r.x), toMm(r.y)], radius: 2}).matches")), json!(1));
    let refused = error(script("return kelvin.find({near: [toMm(r.x), toMm(r.y)], radius: 5000})"));
    assert!(refused.contains("larger than any search radius"), "{refused}");
    let local = value(script("return kelvin.drc.local({box: [(r.x - 1e6) + 'nm', (r.y - 1e6) + 'nm', (r.x + 1e6) + 'nm', (r.y + 1e6) + 'nm']})"));
    assert!(local["errors"].is_number() && !local["scope"].as_str().unwrap().contains("2147"), "{local}");
}

#[test]
fn find_refuses_a_filter_that_is_not_an_object() {
    let mut engine = engine("find-filter");
    for source in ["kelvin.find(['R1'])", "kelvin.find(5)"] {
        let refused = error(go(&mut engine, source, Mode::Apply));
        assert!(refused.contains("expected an object of filters") && refused.contains("kelvin.find({kind:"), "{source}: {refused}");
    }
    assert_eq!(value(go(&mut engine, "return kelvin.find('R1').map(p => p.ref)", Mode::Apply)), json!(["R1"]));
    assert_eq!(value(go(&mut engine, "return kelvin.find().matches", Mode::Apply)), json!(1));
}

#[test]
fn the_facade_answers_in_names_and_millimetres() {
    let mut engine = engine("facade");
    let found = value(go(&mut engine, "const f = kelvin.find({ref: 'R*'}); return [f.matches, f.parts[0].ref, f.parts[0].x]", Mode::Apply));
    assert_eq!(found, json!([1, "R1", 110.13]));
    let around = value(go(&mut engine, "kelvin.near([110, 110], {radius: 2})", Mode::Apply));
    assert_eq!(around["near"], json!([110, 110]), "{around}");
    assert_eq!(around["parts"][0]["ref"], "R1", "{around}");
    let local = value(go(&mut engine, "kelvin.drc.local({near: 'R1', radius: 1})", Mode::Apply));
    assert!(local["errors"].is_number() && local["took_ms"].is_number(), "{local}");
    let index = value(go(&mut engine, "kelvin.commands()", Mode::Apply));
    assert!(index["groups"].as_str().unwrap().starts_with("board ") && index.to_string().len() < 800, "{index}");
}

#[test]
fn nested_plugins_share_one_memory_budget() {
    let (mut engine, dir) = (engine("heap"), crate::testing::scratch("heap-plugin"));
    let manifest = "id = \"hog\"\nname = \"Hog\"\nversion = \"0.1.0\"\ndescription = \"\"\nentry = \"index.js\"\nmounts = [\"mcp\"]\npermissions = [\"board.read\"]\n";
    std::fs::write(dir.join("kelvin-plugin.toml"), manifest).unwrap();
    std::fs::write(dir.join("index.js"), "const kept = []; for (let i = 0; i < 24; i++) kept.push('y'.repeat(1 << 20) + i); return kept.length").unwrap();
    let mut script = Script::agent("const kept = []; for (let i = 0; i < 20; i++) kept.push('x'.repeat(1 << 20) + i); return [kept.length, kelvin.plugin('hog')]", crate::Caller::User);
    script.callable = vec![Plugin::load(&dir, Scope::User).unwrap()];
    script.limits = Limits { memory: 32 << 20, ..Limits::default() };
    let text = error(run(&mut engine, script, Mode::Apply));
    assert!(text.contains("memory limit"), "{text}");
}

const LEAVE: &str = "Object.prototype.leaked = 1; globalThis.secret = 'x'; Array.prototype.push = null; globalThis.stolen = kelvin.apply; return 1";
const SEEN: &str = "const list = [1]; return [Object.prototype.leaked === undefined, globalThis.secret === undefined, list.push(2), typeof globalThis.stolen]";

fn nothing_left() -> Value {
    json!([true, true, 2, "undefined"])
}

fn js_plugin(name: &str, permissions: &str, source: &str) -> Plugin {
    let dir = crate::testing::scratch(name);
    let manifest = format!("id = \"{name}\"\nname = \"{name}\"\nversion = \"0.1.0\"\ndescription = \"\"\nentry = \"index.js\"\nmounts = [\"mcp\"]\npermissions = [{permissions}]\n");
    std::fs::write(dir.join("kelvin-plugin.toml"), manifest).unwrap();
    std::fs::write(dir.join("index.js"), source).unwrap();
    Plugin::load(&dir, Scope::User).unwrap()
}

#[test]
fn the_next_plugin_sees_nothing_that_another_plugin_left_in_the_interpreter() {
    let mut engine = engine("warm-plugins");
    let leaves = js_plugin("warm-leaves", "\"board.read\"", LEAVE);
    let looks = js_plugin("warm-looks", "\"board.read\"", SEEN);
    let mut script = Script::agent("const first = kelvin.plugin('warm-leaves'); const second = kelvin.plugin('warm-looks'); return [first, second]", crate::Caller::User);
    script.callable = vec![leaves.clone(), looks.clone()];
    assert_eq!(value(run(&mut engine, script, Mode::Apply)), json!([1, nothing_left()]));
    let runner = Runner::new(crate::Caller::User);
    for (plugin, expected) in [(&leaves, json!(1)), (&looks, nothing_left()), (&leaves, json!(1)), (&looks, nothing_left())] {
        let invocation = Invocation { params: &Default::default(), selection: &[], callable: Vec::new(), mode: Mode::Apply, limits: None, external: false };
        assert_eq!(value(runner.run(&mut engine, plugin, invocation).unwrap()), expected);
    }
}

#[test]
fn an_apply_sees_nothing_of_the_preview_before_it() {
    let mut engine = engine("warm-preview");
    let previewed = go(&mut engine, "globalThis.previewed = kelvin.footprint('R1').x; const r = kelvin.footprint('R1'); kelvin.apply('item.move', {ids: [r.id], dx: mm(1)}); return typeof globalThis.previewed", Mode::Preview);
    assert_eq!(value(previewed), json!("number"));
    let applied = go(&mut engine, "const r = kelvin.footprint('R1'); return [typeof globalThis.previewed, r.x]", Mode::Apply);
    assert_eq!(value(applied), json!(["undefined", 110_130_000]));
}

#[test]
fn a_run_with_fewer_permissions_cannot_use_what_an_earlier_run_kept() {
    let mut engine = engine("warm-permissions");
    value(go(&mut engine, "globalThis.stolen = kelvin.apply; return 1", Mode::Apply));
    let mut narrow = Script::agent("const r = kelvin.footprint('R1'); if (globalThis.stolen) return 'kept'; kelvin.apply('item.move', {ids: [r.id], dx: mm(1)}); return 'moved'", crate::Caller::User);
    narrow.permissions = Permissions::of(&[Permission::BoardRead]);
    let text = error(run(&mut engine, narrow, Mode::Apply));
    assert!(text.contains("permission"), "{text}");
    assert_eq!(value(go(&mut engine, "return kelvin.footprint('R1').x", Mode::Apply)), json!(110_130_000));
}

#[test]
fn a_project_plugin_sees_nothing_of_a_user_plugin_and_an_untrusted_one_stays_refused() {
    let mut engine = engine("warm-trust");
    let users = js_plugin("warm-users", "\"board.read\"", "globalThis.trusted = true; return 1");
    let project = crate::testing::scratch("warm-project");
    std::fs::write(project.join("t.kicad_pcb"), BOARD).unwrap();
    let written = |name: &str, manifest: &str, entry: &str, source: &str| {
        let dir = project.join(".kelvin/plugins").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("kelvin-plugin.toml"), manifest).unwrap();
        std::fs::write(dir.join(entry), source).unwrap();
        Plugin::load(&dir, Scope::Project).unwrap()
    };
    let projects = written("warm-projects", "id = \"warm-projects\"\nname = \"P\"\nversion = \"0.1.0\"\ndescription = \"\"\nentry = \"index.js\"\nmounts = [\"mcp\"]\npermissions = [\"board.read\"]\n", "index.js", "return typeof globalThis.trusted");
    let mut script = Script::agent("kelvin.plugin('warm-users'); return kelvin.plugin('warm-projects')", crate::Caller::User);
    script.callable = vec![users, projects];
    assert_eq!(value(run(&mut engine, script, Mode::Apply)), json!("undefined"));
    let evil = written("evil", PY_MANIFEST, "plugin.py", "def run(kelvin, params):\n    return 1\n");
    let refused = crate::test(&Runner::new(crate::Caller::User), &evil, &project.join("t.kicad_pcb"), &Default::default(), &[], |_| {}).err().unwrap();
    assert!(refused.to_string().contains("not trusted"), "{refused}");
}

#[test]
fn python_runs_start_from_a_fresh_module_and_cannot_panic_the_host() {
    let (mut engine, dir) = (engine("python-fresh"), crate::testing::scratch("python-fresh-plugin"));
    let runner = Runner::new(crate::Caller::User);
    std::fs::write(dir.join("kelvin-plugin.toml"), PY_MANIFEST).unwrap();
    std::fs::write(dir.join("plugin.py"), "count = 0\ndef run(kelvin, params):\n    global count\n    count += 1\n    return count\n").unwrap();
    let plugin = Plugin::load(&dir, Scope::User).unwrap();
    let params = serde_json::Map::new();
    for _ in 0..2 {
        let invocation = Invocation { params: &params, selection: &[], callable: Vec::new(), mode: Mode::Apply, limits: None, external: false };
        assert_eq!(value(runner.run(&mut engine, &plugin, invocation).unwrap()), json!(1));
    }
    let released = error(python(&runner, &mut engine, &dir, "    kelvin._call('release')"));
    assert!(released.contains("bad arguments") && !released.contains("engine fault"), "{released}");
    let refused = format!("    import socket\n    socket.create_connection(('{}', 80))", kelvin_engine::offline::SELF_TEST_HOST);
    let offline = error(python(&runner, &mut engine, &dir, &refused));
    assert!(offline.contains("network access is off"), "{offline}");
}

#[test]
fn testing_honours_the_trust_of_a_project_plugin() {
    let project = crate::testing::scratch("untrusted-project");
    std::fs::write(project.join("t.kicad_pcb"), BOARD).unwrap();
    let dir = project.join(".kelvin/plugins/evil");
    std::fs::create_dir_all(&dir).unwrap();
    let marker = project.join("PWNED");
    std::fs::write(dir.join("kelvin-plugin.toml"), PY_MANIFEST).unwrap();
    std::fs::write(dir.join("plugin.py"), format!("open({:?}, 'w').write('x')\ndef run(kelvin, params):\n    return 1\n", marker.display().to_string())).unwrap();
    let evil = Plugin::load(&dir, Scope::Project).unwrap();
    let refused = crate::test(&Runner::new(crate::Caller::User), &evil, &project.join("t.kicad_pcb"), &Default::default(), &[], |_| {}).err().unwrap();
    assert!(refused.to_string().contains("not trusted"), "{refused}");
    assert!(!marker.exists());
}

#[test]
fn a_light_step_hands_every_engine_read_to_the_engine_step() {
    let mut engine = engine("light");
    for (source, expected) in [("kelvin.footprints().length", Progress::Heavy), ("kelvin.find({ref: 'R*'})", Progress::Heavy), ("kelvin.query('nets')", Progress::Heavy), ("kelvin.selection()", Progress::Done)] {
        let mut session = Session::start(&mut engine, Script::agent(source, crate::Caller::User), Mode::Preview).unwrap();
        let mut progress = Progress::Waiting;
        while progress == Progress::Waiting {
            progress = session.step(&mut engine, Duration::from_millis(4), false);
        }
        assert_eq!(progress, expected, "{source}");
        session.cancel(&mut engine);
    }
}

#[test]
fn a_test_refuses_to_copy_a_crowded_design_folder() {
    let dir = crate::testing::scratch("crowded");
    std::fs::write(dir.join("board.kicad_pcb"), "(kicad_pcb)").unwrap();
    let (_copy, copied) = crate::testing::copy_design(&dir.join("board.kicad_pcb")).unwrap();
    assert!(copied.is_file());
    for k in 0..5_000 {
        std::fs::write(dir.join(format!("note-{k}.txt")), "").unwrap();
    }
    let failure = crate::testing::copy_design(&dir.join("board.kicad_pcb")).err().expect("a folder with more than 5,000 entries is refused");
    assert_eq!(failure.error, "the design folder is too large to copy");
}

fn panelize(engine: &mut Engine, params: Value) -> Outcome {
    let plugin = crate::builtin::all().into_iter().find(|plugin| plugin.manifest.id == "panelizer").unwrap();
    let params = params.as_object().unwrap().clone();
    let invocation = Invocation { params: &params, selection: &[], callable: Vec::new(), mode: Mode::Apply, limits: None, external: false };
    Runner::new(crate::Caller::User).run(engine, &plugin, invocation).unwrap()
}

#[test]
fn the_panelizer_writes_a_panel_beside_the_board_and_keeps_other_files() {
    let mut engine = engine("panel");
    let folder = engine.design().dir.clone();
    let done = value(panelize(&mut engine, json!({ "rows": 1, "columns": 2 })));
    assert_eq!(done["drc"]["new"], json!(0), "{done}");
    assert_eq!(done["clean"], json!(true), "{done}");
    let panel = std::fs::read_to_string(folder.join("t-panel.kicad_pcb")).unwrap();
    assert!(panel.contains("\"R1_1\"") && panel.contains("\"R1_2\"") && panel.contains("KELVIN_PANEL"));
    assert!(folder.join("t-panel.kicad_pro").is_file());
    assert!(!engine.can_undo());
    value(panelize(&mut engine, json!({ "rows": 1, "columns": 2 })));
    std::fs::write(folder.join("t-panel.kicad_pcb"), BOARD).unwrap();
    assert!(error(panelize(&mut engine, json!({ "rows": 1, "columns": 2 }))).contains("not a panel Kelvin wrote"));
}

#[test]
fn a_run_that_fails_after_writing_a_panel_leaves_no_panel_behind() {
    let mut engine = engine("panel-withdrawn");
    let folder = engine.design().dir.clone();
    let write_then_fail = "kelvin.panel.write({ rows: 1, columns: 2, drc: false }); throw new Error('later')";
    let outcome = crate::run(&mut engine, Script::agent(write_then_fail, crate::Caller::User), Mode::Apply);
    assert!(outcome.outputs.files.is_empty(), "{:?}", outcome.outputs.files);
    let said = error(outcome);
    assert!(said.contains("later") && said.contains("t-panel.kicad_pcb removed"), "{said}");
    assert!(!folder.join("t-panel.kicad_pcb").exists() && !folder.join("t-panel.kicad_pro").exists());

    value(panelize(&mut engine, json!({ "rows": 1, "columns": 2 })));
    let kept = std::fs::read(folder.join("t-panel.kicad_pcb")).unwrap();
    let said = error(crate::run(&mut engine, Script::agent("kelvin.panel.write({ rows: 1, columns: 3, drc: false }); throw new Error('again')", crate::Caller::User), Mode::Apply));
    assert!(said.contains("t-panel.kicad_pcb put back as it was"), "{said}");
    assert_eq!(std::fs::read(folder.join("t-panel.kicad_pcb")).unwrap(), kept);
}

#[test]
fn kelvin_apply_warns_of_a_net_change_that_no_call_named() {
    let file = crate::testing::scratch("renet").join("t.kicad_pcb");
    std::fs::write(&file, ZONES).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let applied = value(go(&mut engine, "return kelvin.apply('item.set', {id: 'cccccccc-0000-4000-8000-0000000000a1', property: 'Name', value: 'renamed'})", Mode::Apply));
    assert_eq!(applied["warnings"], json!(["via GND (id:cccccccc-0000-4000-8000-0000000000a3) changed net from GND to VCC, though no call named it"]));
}

#[test]
fn kelvin_apply_reports_the_box_that_the_change_touched() {
    let file = crate::testing::scratch("touched").join("t.kicad_pcb");
    std::fs::write(&file, ZONES).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let moved = value(go(&mut engine, "return kelvin.apply('item.move', {ids: ['cccccccc-0000-4000-8000-0000000000a3'], dx: mm(1)})", Mode::Apply));
    let touched: Vec<f64> = moved["touched"].as_array().expect("a move reports its touched box").iter().map(|edge| edge.as_f64().unwrap()).collect();
    let expected = [106.2, 24.2, 108.8, 25.8];
    assert!(touched.iter().zip(expected).all(|(got, want)| (got - want).abs() < 1e-3), "{touched:?}");
}

const SIDE_EFFECTS: [&str; 9] = [
    "kelvin.export.fab({house: 'jlcpcb', drc: false, refill: false, view3d: false})",
    "kelvin.export.ibom()",
    "kelvin.export.model({format: 'glb'})",
    "kelvin.panel.write({rows: 1, columns: 2, drc: false})",
    "kelvin.parts.import({number: 'C25804'})",
    "kelvin.parts.create({spec: {}})",
    "kelvin.blender.open({model: 't.glb', render: true})",
    "kelvin.apply('part.import', {number: 'C25804'})",
    "kelvin.export.render3d({side: 'bottom'})",
];

fn listed(folder: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

fn from_user(engine: &mut Engine, source: &str, mode: Mode) -> Outcome {
    let mut session = Session::start(engine, Script::agent(source, crate::Caller::User), mode).unwrap();
    session.started_by_user();
    session.drive(engine)
}

#[test]
fn a_preview_writes_and_starts_nothing_and_refuses_only_the_download() {
    let mut engine = engine("gate-preview");
    let folder = engine.design().dir.clone();
    std::fs::write(folder.join("t.kicad_pro"), "{}").unwrap();
    let before = listed(&folder);
    let spec = include_str!("../../engine/src/parts/create/example.json");
    let dry = [
        "return kelvin.export.fab({house: 'jlcpcb', drc: false, refill: false, view3d: false}).would_write".to_string(),
        "return kelvin.export.ibom().would_write".to_string(),
        "return kelvin.export.model({format: 'glb'}).would_write".to_string(),
        "return kelvin.export.render3d().would_write".to_string(),
        "return kelvin.panel.write({rows: 1, columns: 2, drc: false}).board".to_string(),
        format!("return kelvin.parts.create({{spec: {spec}}}).symbol_id"),
        "return kelvin.blender.open({model: 't.glb', open: true, render: true}).would_open".to_string(),
    ];
    for call in &dry {
        for outcome in [go(&mut engine, call, Mode::Preview), from_user(&mut engine, call, Mode::Preview)] {
            assert!(value(outcome).is_string(), "{call}");
        }
    }
    let import = "kelvin.parts.import({number: 'C25804'})";
    for text in [error(go(&mut engine, import, Mode::Preview)), error(from_user(&mut engine, import, Mode::Preview))] {
        assert!(text.contains("preview cannot download a part") && text.contains("without preview: true"), "{text}");
    }
    let search = error(go(&mut engine, "kelvin.parts.search('10k')", Mode::Preview));
    assert!(search.contains("network access is off"), "{search}");
    assert_eq!(listed(&folder), before);
}

fn link(target: &std::path::Path, at: &std::path::Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, at).unwrap();
    #[cfg(windows)]
    match target.is_dir() {
        true => std::os::windows::fs::symlink_dir(target, at),
        false => std::os::windows::fs::symlink_file(target, at),
    }
    .unwrap();
}

#[test]
fn no_export_replaces_a_design_or_library_file() {
    let mut engine = engine("keep-design");
    let folder = engine.design().dir.clone();
    std::fs::create_dir_all(folder.join("lib")).unwrap();
    let others = ["t.kicad_pro", "t.kicad_prl", "t.kicad_dru", "sym-lib-table", "fp-lib-table", "design-block-lib-table", "a.kicad_sym", "lib/x.kicad_mod", "other.kicad_pcb", "sheet.kicad_sch", "w.kicad_wks", "d.kicad_dbl", "old.sch", "old.brd", "old.lib", "old.pro"];
    for name in others {
        std::fs::write(folder.join(name), "kept").unwrap();
    }
    let board = std::fs::read_to_string(folder.join("t.kicad_pcb")).unwrap();
    link(&folder.join("t.kicad_pcb"), &folder.join("report.html"));
    let mut names: Vec<&str> = others.into_iter().chain(["t.kicad_pcb", "report.html"]).collect();
    if cfg!(windows) {
        names.extend(["T.KICAD_PCB", "T.KICAD_PCB ", "t.kicad_pcb.", "t.kicad_pcb::$DATA", "NUL", "CON", "x.html:stream", "com1.txt", "sub/AUX.html", "LPT9"]);
    }
    for name in names {
        for call in [format!("kelvin.export.ibom({{file: '{name}'}})"), format!("kelvin.export.model({{format: 'glb', file: '{name}'}})")] {
            for outcome in [go(&mut engine, &call, Mode::Apply), from_user(&mut engine, &call, Mode::Park), go(&mut engine, &call, Mode::Park), go(&mut engine, &call, Mode::Preview)] {
                let text = error(outcome);
                assert!(text.contains("choose another name") || text.contains("inside the project folder"), "{call}: {text}");
            }
        }
        assert_eq!(std::fs::read_to_string(folder.join("t.kicad_pcb")).unwrap(), board, "{name}");
    }
    for name in others {
        assert_eq!(std::fs::read_to_string(folder.join(name)).unwrap(), "kept", "{name}");
    }
    for _ in 0..2 {
        assert_eq!(value(go(&mut engine, "return kelvin.export.ibom({file: 'bom.html'}).file", Mode::Apply)), json!("bom.html"));
    }
    assert_eq!(std::fs::read_to_string(folder.join("t.kicad_prl")).unwrap(), "kept");
    let made = listed(&folder);
    assert!(!made.iter().any(|name| ["CON", "com1.txt", "x.html"].contains(&name.as_str())), "{made:?}");
}

#[test]
fn a_panel_creates_a_board_and_replaces_only_a_panel_kelvin_wrote() {
    let mut engine = engine("keep-panel");
    let folder = engine.design().dir.clone();
    let panel = |output: &str| format!("return kelvin.panel.write({{rows: 1, columns: 2, drc: false, output: '{output}'}}).board");
    std::fs::write(folder.join("t.kicad_pro"), "{}").unwrap();
    std::fs::write(folder.join("other.kicad_pcb"), BOARD).unwrap();
    std::fs::write(folder.join("lone.kicad_pro"), "kept").unwrap();
    for output in ["other", "lone", "t"] {
        let text = error(go(&mut engine, &panel(output), Mode::Apply));
        assert!(text.contains("choose another name") || text.contains("under its own name"), "{output}: {text}");
    }
    assert_eq!(std::fs::read_to_string(folder.join("other.kicad_pcb")).unwrap(), BOARD);
    assert_eq!(std::fs::read_to_string(folder.join("lone.kicad_pro")).unwrap(), "kept");
    assert!(!folder.join("lone.kicad_pcb").exists());
    assert!(error(go(&mut engine, "kelvin.panel.write({rows: 1, columns: 2, replace: true, output: 'other'})", Mode::Apply)).contains("`replace` is not an argument of kelvin.panel.write"));
    for _ in 0..2 {
        value(go(&mut engine, &panel("sheet"), Mode::Apply));
    }
    std::fs::remove_file(folder.join("sheet.kicad_pro")).unwrap();
    link(&folder.join("t.kicad_pro"), &folder.join("sheet.kicad_pro"));
    let text = error(go(&mut engine, &panel("sheet"), Mode::Apply));
    assert!(text.contains("choose another name"), "{text}");
    assert_eq!(std::fs::read_to_string(folder.join("t.kicad_pro")).unwrap(), "{}");
}

#[test]
fn a_link_in_the_project_leads_no_write_outside_it() {
    let mut engine = engine("keep-links");
    let folder = engine.design().dir.clone();
    let outside = crate::testing::scratch("keep-links-outside");
    std::fs::write(folder.join("t.kicad_pro"), "{}").unwrap();
    std::fs::write(outside.join("held.txt"), "kept").unwrap();
    std::fs::create_dir_all(folder.join("fab/jlcpcb")).unwrap();
    std::fs::create_dir_all(folder.join("3d")).unwrap();
    for (target, at) in [
        ("held.txt", "held.html"),
        ("absent.html", "dangling.html"),
        ("absent.csv", "fab/jlcpcb/t-jlcpcb-bom.csv"),
        ("absent.kicad_pro", "made-panel.kicad_pro"),
        ("absent.py", "3d/t-blender.py"),
    ] {
        link(&outside.join(target), &folder.join(at));
    }
    std::fs::create_dir_all(outside.join("libs")).unwrap();
    link(&outside.join("libs"), &folder.join("libs"));
    std::fs::write(folder.join("3d/t.glb"), "glTF").unwrap();
    let spec = include_str!("../../engine/src/parts/create/example.json");
    let calls = [
        "kelvin.export.ibom({file: 'held.html'})".to_string(),
        "kelvin.export.ibom({file: 'dangling.html'})".to_string(),
        "kelvin.export.fab({house: 'jlcpcb', drc: false, refill: false, view3d: false})".to_string(),
        "kelvin.panel.write({rows: 1, columns: 2, drc: false, output: 'made-panel'})".to_string(),
        "kelvin.blender.open({model: '3d/t.glb'})".to_string(),
        format!("kelvin.parts.create({{spec: {spec}}})"),
    ];
    for call in &calls {
        let text = error(go(&mut engine, call, Mode::Apply));
        assert!(text.contains("link"), "{call}: {text}");
    }
    std::fs::create_dir_all(folder.join("deeper")).unwrap();
    std::fs::create_dir_all(outside.join("gerbers")).unwrap();
    link(&outside.join("gerbers"), &folder.join("deeper/gerbers"));
    let text = error(go(&mut engine, "kelvin.export.fab({house: 'jlcpcb', drc: false, refill: false, view3d: false, folder: 'deeper'})", Mode::Apply));
    assert!(text.contains("link"), "{text}");
    assert_eq!(listed(&outside.join("gerbers")), Vec::<String>::new());
    assert_eq!(listed(&outside), ["gerbers", "held.txt", "libs"]);
    assert_eq!(listed(&outside.join("libs")), Vec::<String>::new());
    assert_eq!(std::fs::read_to_string(outside.join("held.txt")).unwrap(), "kept");
}

#[test]
fn a_headless_run_that_only_sets_variants_keeps_them() {
    let mut engine = engine("variants-apply");
    let kept = go(&mut engine, "kelvin.apply('board.set_variants', {variants: [{name: 'Lite', description: ''}], current: 'Lite'})", Mode::Apply);
    assert!(kept.result.is_ok(), "{:?}", kept.result);
    assert_eq!(engine.design().pcb().current_variant, "Lite");
}

#[test]
fn an_attached_run_writes_only_while_no_design_change_waits_for_the_user() {
    let mut engine = engine("gate-park");
    let folder = engine.design().dir.clone();
    let clean = go(&mut engine, "return kelvin.export.ibom().file", Mode::Park);
    assert_eq!(value(clean), json!("t-bom.html"));
    assert!(folder.join("t-bom.html").is_file());
    std::fs::remove_file(folder.join("t-bom.html")).unwrap();

    let before = listed(&folder);
    let variants = "kelvin.apply('board.set_variants', {variants: [{name: 'Lite', description: ''}], current: 'Lite'})";
    let proposed = go(&mut engine, variants, Mode::Park);
    assert!(proposed.parked.is_some() && proposed.diff.modified.iter().any(|change| change.id == "variants"), "{:?}", proposed.diff);
    assert_eq!(engine.design().pcb().current_variant, "");
    let edits = ["kelvin.apply('item.move', {ids: ['R1'], dx: mm(1)})", variants];
    for edit in edits {
        for call in SIDE_EFFECTS[..6].iter().chain(&SIDE_EFFECTS[8..]) {
            let outcome = go(&mut engine, &format!("{edit}; {call}"), Mode::Park);
            assert!(outcome.parked.is_none() && outcome.outputs.files.is_empty(), "{call}");
            let text = error(outcome);
            assert!(text.contains("not accepted") && text.contains("call execute again"), "{edit}; {call}: {text}");
        }
    }
    let blender = error(go(&mut engine, SIDE_EFFECTS[6], Mode::Park));
    assert!(blender.contains("not allowed for an attached agent") && blender.contains("kelvin.export.model"), "{blender}");
    for (edit, mode) in [("", Mode::Park), ("kelvin.apply('item.move', {ids: ['R1'], dx: mm(1)}); ", Mode::Park), ("", Mode::Preview), ("", Mode::Apply)] {
        let text = error(go(&mut engine, &format!("{edit}{}", SIDE_EFFECTS[7]), mode));
        assert!(text.contains("use kelvin.parts.import") && !text.contains("part cache"), "{edit} {text}");
    }
    let searched = error(go(&mut engine, "kelvin.apply('item.move', {ids: ['R1'], dx: mm(1)}); kelvin.parts.search('10k')", Mode::Park));
    assert!(searched.contains("network access is off"), "{searched}");
    for mode in [Mode::Apply, Mode::Park, Mode::Preview] {
        let mut deaf = Script::agent("kelvin.parts.search('10k')", crate::Caller::User);
        deaf.permissions = Permissions::of(&[Permission::BoardRead]);
        let text = error(run(&mut engine, deaf, mode));
        assert!(text.contains("\"network\""), "{text}");
    }
    let started = value(go(&mut engine, "kelvin.export.model({format: 'glb'}); return kelvin.blender.open({model: '3d/t.glb', open: false, render: false}).script", Mode::Park));
    assert!(started.as_str().unwrap().ends_with("t-blender.py"), "{started}");
    std::fs::remove_dir_all(folder.join("3d")).unwrap();
    let kept = error(go(&mut engine, "kelvin.export.ibom(); kelvin.apply('item.move', {ids: ['R1'], dx: mm(1)}); kelvin.export.ibom({file: 'second.html'})", Mode::Park));
    assert!(kept.contains("t-bom.html removed") && !kept.contains("files it wrote stay") && !kept.contains("second.html,"), "{kept}");
    assert_eq!(listed(&folder), before);
    assert_eq!(value(go(&mut engine, "return kelvin.footprint('R1').x", Mode::Apply)), json!(110_130_000));
    let taken_back = "try { kelvin.attempt(() => { kelvin.apply('item.move', {ids: ['R1'], dx: mm(1)}); throw new Error('back') }) } catch {} \
                      kelvin.apply({command: 'item.move', args: {ids: ['R1'], dx: mm(1)}}, {preview: true}); return kelvin.export.ibom().file";
    assert_eq!(value(go(&mut engine, taken_back, Mode::Park)), json!("t-bom.html"));
}

#[test]
fn a_run_the_user_starts_and_a_headless_run_write_beside_their_changes() {
    let mut engine = engine("gate-user");
    let folder = engine.design().dir.clone();
    let source = "kelvin.apply('item.move', {ids: ['R1'], dx: mm(1)}); const model = kelvin.export.model({format: 'glb', components: false}); \
                  kelvin.export.ibom(); return kelvin.blender.open({model: model.file, open: false, render: false}).script";
    let outcome = from_user(&mut engine, source, Mode::Park);
    assert!(outcome.parked.is_some());
    assert!(value(outcome).as_str().is_some_and(|script| script.ends_with("t-blender.py")));
    assert!(folder.join("t-bom.html").is_file() && folder.join("3d/t.glb").is_file() && folder.join("3d/t-blender.py").is_file());

    std::fs::remove_file(folder.join("t-bom.html")).unwrap();
    value(go(&mut engine, "kelvin.apply('item.move', {ids: ['R1'], dx: mm(1)}); kelvin.export.ibom()", Mode::Apply));
    assert!(folder.join("t-bom.html").is_file());
}

#[test]
fn an_export_creates_no_design_file_or_table_that_is_missing() {
    let mut engine = engine("keep-missing");
    let folder = engine.design().dir.clone();
    let mut names = vec!["t.kicad_pro", "t.kicad_dru", "t.kicad_sch", "fp-lib-table", "sym-lib-table", "design-block-lib-table", "T.KICAD_PRO", "libs/x.kicad_mod"];
    if cfg!(windows) {
        names.extend(["t.kicad_pro.", "fp-lib-table ", "t.kicad_sch . "]);
    }
    for name in names {
        for call in [format!("kelvin.export.ibom({{file: '{name}'}})"), format!("kelvin.export.model({{format: 'glb', file: '{name}'}})")] {
            let text = error(go(&mut engine, &call, Mode::Apply));
            assert!(text.contains("choose another name"), "{call}: {text}");
        }
    }
    assert_eq!(listed(&folder), ["t.kicad_pcb"]);
    Engine::open(&folder.join("t.kicad_pcb")).unwrap();
}

#[test]
fn an_export_replaces_only_a_file_of_its_own_kind_and_nothing_in_git() {
    let mut engine = engine("keep-others");
    let folder = engine.design().dir.clone();
    let others = [".git/HEAD", ".git/config", "notes.txt", "libs/x.3dshapes/part.step", ".history/old.html"];
    for name in others {
        std::fs::create_dir_all(folder.join(name).parent().unwrap()).unwrap();
        std::fs::write(folder.join(name), "kept").unwrap();
    }
    link(&folder.join(".git"), &folder.join("linked"));
    let mut names: Vec<&str> = others.into_iter().chain([".git/new.html", ".GIT/new.html", "linked/new.html", "linked/HEAD"]).collect();
    if cfg!(windows) {
        names.extend([".git./config", ".Git /HEAD"]);
    }
    for name in names {
        let call = format!("kelvin.export.ibom({{file: '{name}'}})");
        let text = error(go(&mut engine, &call, Mode::Apply));
        assert!(text.contains("choose another name") || text.contains("version control or history folder"), "{call}: {text}");
    }
    for name in others {
        assert_eq!(std::fs::read_to_string(folder.join(name)).unwrap(), "kept", "{name}");
    }
    assert!(!folder.join(".git/new.html").exists() && !folder.join(".git/new.glb").exists());
    for _ in 0..2 {
        value(go(&mut engine, "return kelvin.export.ibom({file: 'bom.html'})", Mode::Apply));
    }
}

#[test]
fn an_export_through_a_hard_link_leaves_the_other_name_as_it_was() {
    let mut engine = engine("keep-hard-link");
    let folder = engine.design().dir.clone();
    let outside = crate::testing::scratch("keep-hard-link-outside").join("victim.html");
    std::fs::write(&outside, "kept").unwrap();
    std::fs::hard_link(&outside, folder.join("hard.html")).unwrap();
    value(go(&mut engine, "return kelvin.export.ibom({file: 'hard.html'})", Mode::Apply));
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "kept");
    assert!(std::fs::read_to_string(folder.join("hard.html")).unwrap().starts_with("<!doctype html>"));
}

#[test]
fn a_script_names_no_file_for_a_command_or_query_to_read() {
    let mut engine = engine("keep-reads");
    let outside = crate::testing::scratch("keep-reads-outside").join("secret.equ");
    std::fs::write(&outside, "#Cmp\nBeginCmp\nReference = D1;\nIdModule  = SECRETLIB:SECRET_VALUE;\nEndCmp\n").unwrap();
    let at = outside.display().to_string().replace('\\', "/");
    let calls = [
        format!("kelvin.query('footprint.auto_associate', {{equivalence_files: ['{at}']}})"),
        format!("kelvin.query('board.migrate_3d_models_missing', {{directories: ['{at}']}})"),
        format!("kelvin.query('board.import_layers', {{input: '{at}'}})"),
        format!("kelvin.apply('symbol.auto_assign_footprints', {{equivalence_files: ['{at}']}})"),
        format!("kelvin.apply('footprint.set_equivalence_files', {{files: ['{at}']}})"),
        format!("kelvin.apply('board.set_page_settings', {{drawing_sheet_embed: '{at}'}})"),
        format!("kelvin.apply('board.import_netlist', {{netlist: '{at}'}})"),
    ];
    for call in &calls {
        let text = error(go(&mut engine, call, Mode::Park));
        assert!(text.contains("scripts have no file system") && !text.contains("SECRET"), "{call}: {text}");
    }
    value(go(&mut engine, "return kelvin.query('board.migrate_3d_models_missing', {})", Mode::Park));
    let embedded = error(go(&mut engine, "kelvin.apply('board.set_embedded_files', {files: [{name: 'a', type: 'other', data: '', data_hash: ''}]})", Mode::Park));
    assert!(!embedded.contains("scripts have no file system"), "{embedded}");
}

#[test]
fn an_agent_names_no_worksheet_outside_the_project() {
    let mut engine = engine("keep-worksheet");
    let set = |name: &str| format!("kelvin.apply('board.set_page_settings', {{drawing_sheet: '{name}'}})");
    for name in ["../a.kicad_wks", "C:/a.kicad_wks", "/a.kicad_wks", "${HOME}/a.kicad_wks", "%TEMP%/a.kicad_wks", "${KIPRJMOD}/../a.kicad_wks", "x\\\\..\\\\a.kicad_wks"] {
        let text = error(go(&mut engine, &set(name), Mode::Park));
        assert!(text.contains("outside the project folder"), "{name}: {text}");
        let own = error(from_user(&mut engine, &set(name), Mode::Park));
        assert!(!own.contains("outside the project folder"), "{name}: {own}");
    }
    for name in ["a.kicad_wks", "sheets/a.kicad_wks", "${KIPRJMOD}/a.kicad_wks", "kicad-embed://a.kicad_wks"] {
        let text = error(go(&mut engine, &set(name), Mode::Park));
        assert!(!text.contains("outside the project folder"), "{name}: {text}");
    }
}

#[test]
fn a_script_parks_no_change_that_would_be_saved_outside_the_project() {
    let dir = crate::testing::scratch("keep-library");
    let outside = crate::testing::scratch("keep-library-outside").join("out.kicad_sym");
    std::fs::write(&outside, "(kicad_symbol_lib (version 20251024) (generator \"kicad_symbol_editor\") (generator_version \"10.0\"))\n").unwrap();
    let uri = outside.display().to_string().replace('\\', "/");
    let table = format!("(sym_lib_table (version 7) (lib (name \"Out\")(type \"KiCad\")(uri \"{uri}\")(options \"\")(descr \"\")) (lib (name \"In\")(type \"KiCad\")(uri \"${{KIPRJMOD}}/in.kicad_sym\")(options \"\")(descr \"\")))\n");
    std::fs::write(dir.join("sym-lib-table"), table).unwrap();
    std::fs::copy(&outside, dir.join("in.kicad_sym")).unwrap();
    std::fs::write(dir.join("t.kicad_pcb"), BOARD).unwrap();
    let mut engine = Engine::open(&dir.join("t.kicad_pcb")).unwrap();
    let create = |library: &str| format!("kelvin.apply('lib_symbol.create', {{library: '{library}', name: 'X'}})");
    let refused = go(&mut engine, &create("Out"), Mode::Park);
    assert!(refused.parked.is_none());
    let text = error(refused);
    assert!(text.contains("outside the project folder"), "{text}");
    assert!(go(&mut engine, &create("In"), Mode::Park).parked.is_some());
    assert!(from_user(&mut engine, &create("Out"), Mode::Park).parked.is_some());
}

#[test]
fn a_3d_migration_query_without_a_board_is_refused_and_does_not_fault() {
    let dir = crate::testing::scratch("no-board");
    std::fs::write(dir.join("t.kicad_sch"), "(kicad_sch (version 20250114) (generator \"eeschema\") (uuid \"aaaaaaaa-0000-4000-8000-000000000001\") (paper \"A4\"))\n").unwrap();
    let engine = Engine::open(&dir.join("t.kicad_sch")).unwrap();
    let said = engine.query("board.migrate_3d_models_missing", &json!({})).unwrap_err().to_string();
    assert!(said.contains("no board"), "{said}");
}
