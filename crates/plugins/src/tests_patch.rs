use kelvin_engine::core::Engine;
use serde_json::Value;

use crate::Mode;
use crate::tests::{error, go, value};

fn demo(name: &str) -> Engine {
    copied(name).0
}

fn copied(name: &str) -> (Engine, std::path::PathBuf) {
    let source = std::path::PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set")).join("kicad/demos").join(name);
    let dir = crate::testing::scratch(&format!("patch-{name}"));
    for entry in std::fs::read_dir(&source).unwrap().flatten().filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    (Engine::open(&dir.join(format!("{name}.kicad_pro"))).unwrap(), dir)
}

fn run(engine: &mut Engine, code: &str) -> Value {
    value(go(engine, code, Mode::Apply))
}

const VALUES: &str = r#"const pick = (rows) => Object.fromEntries(rows.map(r => [r.ref, r.value]));
return {symbols: pick(kelvin.find({kind:"symbol", ref:"R*"})), parts: pick(kelvin.find({kind:"part", ref:"R*"}))};"#;

#[test]
fn a_bad_patch_changes_nothing_and_names_every_problem() {
    let mut engine = demo("pic_programmer");
    let before = run(&mut engine, VALUES);
    let depth = engine.undo_depth();
    let message = error(go(
        &mut engine,
        r#"kelvin.patch([{ref: "R1", value: "1k"}, {ref: "R99", value: "2k"}, {ref: "R2", colour: "red"}, {ref: "R3", width: 0.3}, {value: "5k"}]);"#,
        Mode::Apply,
    ));
    for problem in [
        "4 problems, nothing was changed",
        "edits[1]: R99 matches no symbol, footprint or pad",
        "edits[2]: colour is not a patch key",
        "edits[3]: width does not apply to symbol or footprint",
        "edits[4]: give ref or id",
    ] {
        assert!(message.contains(problem), "{problem} in {message}");
    }
    assert_eq!(engine.undo_depth(), depth);
    assert_eq!(run(&mut engine, VALUES), before);
}

const SETUP: &str = r##"const {id: held, ...plain} = kelvin.query("board.footprint_field_table", {footprint: "pcb:R1"}).fields.at(-1);
kelvin.apply("board.edit_footprint_fields", {footprint: "pcb:R1", rows: [...kelvin.query("board.footprint_field_table", {footprint: "pcb:R1"}).fields, {...plain, name: "Tolerance", text: "1%", shown: false}]});
kelvin.apply("board_item.group", {ids: kelvin.find({kind:"part", ref:"R1,R2", fields:["id"]}).map(r => r.id)});
kelvin.add([{kind:"shape", shape:"circle", layer:"Dwgs.User", cx:50, cy:50, d:4}, {kind:"shape", shape:"poly", layer:"Dwgs.User", points:[[60,50],[64,50],[62,54]]}, {kind:"text", text:"SWEEP", x:70, y:50, layer:"F.SilkS"}, {kind:"text", text:"NOTE", x:30.48, y:30.48, sheet:"/"}]);"##;

const EDITS: &str = r#"const up = r => +(r + 1.27).toFixed(4), more = r => +(r + 0.1).toFixed(4);
const other = layer => layer === "B.Silkscreen" ? "F.Silkscreen" : "B.Silkscreen";
const footprint = kelvin.find({kind:"part", ref:"R1"})[0].footprint, symbol = kelvin.find({kind:"symbol", ref:"R1", fields:["*"]})[0].lib;
return [
  ["track", {}, r => true, r => ({width: more(r.width), layer: r.layer === "F.Cu" ? "B.Cu" : "F.Cu", locked: true, x1: more(r.x1), y1: more(r.y1), x2: more(r.x2), y2: more(r.y2)})],
  ["via", {}, r => true, r => ({x: more(r.x), y: more(r.y), size: more(r.size), drill: more(r.drill), locked: true})],
  ["zone", {}, r => true, r => ({priority: r.priority + 1, name: "Z9", locked: true, layer: r.layers === "B.Cu" ? "F.Cu" : "B.Cu", net: r.net === "VCC" ? "GND" : "VCC", points: [[10,10],[20,10],[20,20]]})],
  ["shape", {}, r => r.shape === "line", r => ({layer: "User.Comments", width: more(r.width), locked: true, x1: more(r.x1), y1: more(r.y1), x2: more(r.x2), y2: more(r.y2)})],
  ["shape", {}, r => r.shape === "circle", r => ({cx: more(r.cx), cy: more(r.cy), d: more(r.d)})],
  ["shape", {}, r => r.shape === "poly", r => ({points: [[61,50],[65,50],[63,55]]})],
  ["text", {}, r => r.on === "board", r => ({text: "T9", x: more(r.x), y: more(r.y), layer: other(r.layer), size: more(r.size), angle: 90, locked: true, bold: true, italic: true, thickness: 0.2})],
  ["text", {}, r => r.on === "schematic", r => ({text: "T9", x: up(r.x), y: up(r.y), size: up(r.size), angle: 90, bold: true, italic: true})],
  ["field", {ref: "R1"}, r => r.on === "board" && r.field === "Value", r => ({text: "9k", shown: !r.shown, x: more(r.x), y: more(r.y), layer: other(r.layer), size: more(r.size), angle: 90, bold: true, italic: true, thickness: 0.2})],
  ["field", {ref: "R1"}, r => r.on === "board" && r.field === "Reference", r => ({x: more(r.x), y: more(r.y)}), r => r.id],
  ["field", {ref: "R1"}, r => r.on === "board" && r.field === "Tolerance", () => null],
  ["field", {}, r => r.on === "board" && r.field === "text" && r.ref, () => null],
  ["field", {}, r => r.on === "board" && r.field === "text" && !r.ref, () => null],
  ["field", {ref: "R1"}, r => r.on === "schematic" && r.field === "Value", r => ({text: "9k", shown: !r.shown, x: up(r.x), y: up(r.y), size: up(r.size), angle: 90, bold: true, italic: true})],
  ["label", {}, r => true, r => ({text: "L9", x: up(r.x), y: up(r.y), size: up(r.size), angle: r.angle === 180 ? 0 : 180})],
  ["sheet", {}, r => r.x !== undefined && r.x !== null, r => ({sheet: "S9", x: up(r.x), y: up(r.y), w: up(r.w), h: up(r.h), page: "9"})],
  ["sheet_pin", {}, r => true, r => ({text: "P9", y: up(r.y), shape: r.shape === "output" ? "input" : "output"})],
  ["wire", {}, r => true, r => ({x2: up(r.x2), y2: up(r.y2)})],
  ["junction", {}, r => true, r => null],
  ["group", {}, r => true, r => ({name: "G9", locked: true})],
  ["power", {}, r => true, r => ({value: "P9", x: up(r.x), y: up(r.y), angle: 90, dnp: true})],
  ["symbol", {ref: "R1"}, r => true, r => ({x: up(r.x), y: up(r.y), angle: 90, value: "9k"})],
  ["part", {ref: "R1"}, r => true, r => ({x: more(r.x), y: more(r.y), value: "9k", locked: true})],
  ["pad", {ref: "R1"}, r => true, r => ({size: [2, 2]})],
  ["pin", {ref: "R1"}, r => r.number === "1", r => ({net: "VCC"})],
  ["net", {}, r => r.net === "/pic_sockets/VCC_PIC", r => ({net: "VPIC9"})],
  ["pad", {document: footprint}, r => r.number === "1", r => ({x: more(r.x), w: more(r.w), h: more(r.h), drill: more(r.drill), shape: "rect"})],
  ["shape", {document: footprint}, r => r.shape === "line", r => ({layer: "F.Fab", width: more(r.width), x1: more(r.x1)})],
  ["field", {document: footprint}, r => r.field === "Value", r => ({text: "v", size: 0.8, shown: !r.shown})],
  ["pin", {document: symbol}, r => r.number === "1", r => ({name: "A", type: "input"})],
  ["field", {document: symbol}, r => r.field === "Value", r => ({text: "R9"})],
  ["hole", {}, r => r.drill > 0 && !r.ref, r => ({x: more(r.x), drill: more(r.drill)})],
];"#;

const SWEEP: &str = r#"const [kind, filter, pick, change, named = r => r] = table[index];
const all = () => kelvin.find({kind, ...filter, fields: ["*"], limit: 1000000});
if (rowsOnly) return filter.document ? all().map(({id, ...rest}) => rest) : null;
const row = all().find(pick);
if (!row) return {kind, missing: true};
const wanted = change(row), count = all().length;
const label = kind === "field" && row.on === "board" && row.field === "Reference";
const owner = () => kelvin.find({kind:"part", ref:row.ref, fields:["id","x","y"]})[0];
const part = label && owner();
kelvin.patch(named(row), wanted);
if (label) {
  const after = owner();
  if (part.x !== after.x || part.y !== after.y) return {kind, wrong:["label moved its part", part, after]};
  if (part.id !== row.part_id || part.id === row.id) return {kind, wrong:["field owner", row.id, row.part_id, part.id]};
}
if (wanted === null) return {kind, wrong: all().length < count ? [] : ["still there"]};
const now = all().find(one => kind === "net" ? one.net.endsWith(wanted.net) : kind === "pin" || kind === "pad" ? one.ref === row.ref && one.number === row.number : one.id === row.id && one.field === row.field) ?? {};
if (kind === "net") now.net = now.net?.split("/").pop();
const same = (a, b) => typeof b === "number" ? Math.abs(a - b) < 0.001 : JSON.stringify(a) === JSON.stringify(b);
const asked = {...wanted};
if (kind === "zone") { now.layer = now.layers; delete asked.points; }
if (kind === "shape") delete asked.points;
if (kind === "pad" && asked.size) { asked.w = 2; asked.h = 2; delete asked.size; }
if (kind === "sheet") { asked.sheet = "/S9/"; delete asked.page; }
if (kind === "power" || kind === "symbol") { asked.rot = asked.angle; delete asked.angle; }
return {kind, wrong: Object.entries(asked).filter(([key, value]) => !same(now[key], value)).map(([key, value]) => `${key} is ${JSON.stringify(now[key])}, asked ${JSON.stringify(value)}`)};"#;

const TWINS: &str = r#"const pads = () => [...kelvin.find({kind:"pad", ref:"R1", fields:["id","number","w","h"]})];
kelvin.patch(pads()[1].id, {number: "1", net: "VCC"});
const [first, second] = pads();
kelvin.patch(first.id, {w: 3});
kelvin.patch(kelvin.find({kind:"pad", ref:"R1.1"})[1], {w: 2.2});
kelvin.patch("R1.1", {net: "GND"});
kelvin.patch(first.id, {net: "VCC"});
return {pads: pads().map(r => [r.w, r.h])};"#;

const DRAWN: &str = r#"const drawn = () => [...kelvin.find({kind:"shape", ref:"R1", fields:["id","width"]})];
kelvin.patch(drawn()[0].id, {width: 0.3});
kelvin.patch(drawn()[1], {width: 0.25});
return drawn().slice(0, 2).map(r => r.width);"#;

fn written(engine: &mut Engine, dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    engine.save().unwrap();
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|extension| extension == "kicad_pcb" || extension == "kicad_sch"))
        .map(|entry| (entry.file_name().to_string_lossy().into_owned(), std::fs::read(entry.path()).unwrap()))
        .collect();
    files.sort();
    files
}

fn leaving_no_step(engine: &mut Engine, code: &str) -> Value {
    let depth = engine.undo_depth();
    let found = run(engine, code);
    while engine.undo_depth() > depth {
        engine.undo().unwrap();
    }
    found
}

#[test]
fn every_kind_that_find_returns_is_changed_by_its_own_field_names_and_undone() {
    let (mut engine, dir) = copied("pic_programmer");
    run(&mut engine, SETUP);
    let before = written(&mut engine, &dir);
    let count = EDITS.matches("\n  [\"").count();
    let mut wrong = Vec::new();
    for index in 0..count {
        let code = format!("const index = {index}, rowsOnly = false;\nconst table = (() => {{ {EDITS} }})();\n{SWEEP}");
        let listed = code.replacen("rowsOnly = false", "rowsOnly = true", 1);
        let rows = leaving_no_step(&mut engine, &listed);
        let depth = engine.undo_depth();
        let outcome = go(&mut engine, &code, Mode::Apply);
        match outcome.result {
            Ok(reply) => {
                let reply = reply.unwrap_or(Value::Null);
                if reply["missing"] == true || reply["wrong"].as_array().is_none_or(|list| !list.is_empty()) {
                    wrong.push(format!("{index}: {reply}"));
                }
            }
            Err(failure) => wrong.push(format!("{index}: {failure}")),
        }
        if engine.undo_depth() > depth {
            if rows.is_null() {
                written(&mut engine, &dir);
                engine.undo().unwrap();
                if written(&mut engine, &dir) != before {
                    wrong.push(format!("{index}: undo does not give the file back"));
                }
            } else {
                engine.undo().unwrap();
                if leaving_no_step(&mut engine, &listed) != rows {
                    wrong.push(format!("{index}: undo does not give the library part back"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    let outcome = go(&mut engine, TWINS, Mode::Apply);
    let warnings = outcome.logs.warnings.clone();
    assert!(warnings.len() == 2 && warnings.iter().all(|warning| warning.contains("\"R1.1\" changes every pad")), "one for the renumbered pad, one for the rewired pad: {warnings:?}");
    let twins = value(outcome);
    assert_eq!(twins["pads"], serde_json::json!([[3, 3], [2.2, 2.2]]), "{twins}");
    assert_eq!(run(&mut engine, DRAWN), serde_json::json!([0.3, 0.25]));
    let message = error(go(&mut engine, r#"kelvin.patch(kelvin.find({kind:"shape", ref:"R1", fields:["id"]})[0].id, null)"#, Mode::Apply));
    assert!(message.contains("leaves with its footprint"), "{message}");
    let message = error(go(&mut engine, r#"kelvin.patch(kelvin.find({kind:"shape", ref:"*", fields:["id","shape"], limit:10000}).find(r => r.shape === "circle").id, {d: 3})"#, Mode::Apply));
    assert!(message.contains("footprint circle cannot change on the board"), "{message}");
}
