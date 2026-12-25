use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use serde_json::{Value, json};

use crate::mcp::Tool;
use crate::session::Session;

const MINIMAL_BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6)) (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0)) (net 0 "")
  (gr_rect (start 100 100) (end 120 110) (stroke (width 0.1) (type default)) (fill no)
    (layer "Edge.Cuts") (uuid "6c1f3f0e-6b0d-4c9a-9d55-1d2f1f2a0001")))
"#;

const FIND_KINDS: [&str; 17] = ["part", "symbol", "power", "pad", "hole", "net", "track", "via", "zone", "shape", "graphic", "pin", "label", "sheet", "field", "text", "wire"];

const SCRIPTS: [&str; 12] = [
    "return kelvin.summary()",
    "return kelvin.summary({of: 'U1'})",
    "return kelvin.find({kind: 'symbol'})",
    "return kelvin.find({kind: 'pin', ref: 'U1'})",
    "return kelvin.find({kind: 'sheet'})",
    "return kelvin.erc()",
    "return kelvin.drc()",
    "return kelvin.query('schematic.bus_migrations', {})",
    "return kelvin.query('summary', {})",
    "return kelvin.help('schematic.annotate')",
    "return kelvin.apply([{command: 'schematic.annotate', args: {}}])",
    "return kelvin.apply([{command: 'board.update_from_schematic', args: {}}])",
];

const SCHEMATIC_JOBS: [&[&str]; 10] = [
    &["sch", "erc"],
    &["sch", "upgrade"],
    &["sch", "export", "bom"],
    &["sch", "export", "netlist"],
    &["sch", "export", "python-bom"],
    &["sch", "export", "pdf"],
    &["sch", "export", "svg"],
    &["sch", "export", "dxf"],
    &["sch", "export", "hpgl"],
    &["sch", "export", "ps"],
];

fn describe(panic: &(dyn std::any::Any + Send)) -> String {
    let text = panic.downcast_ref::<&str>().map(|text| (*text).to_owned()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_else(|| "a panic".to_owned());
    text.lines().next().unwrap_or_default().chars().take(120).collect()
}

fn filler(schema: &Value, name: &str, scratch: &Path) -> Value {
    if let Some(first) = schema["enum"].as_array().and_then(|values| values.first()) {
        return first.clone();
    }
    let kind = schema["type"].as_str().or_else(|| schema["type"].as_array().and_then(|kinds| kinds.first()).and_then(Value::as_str)).unwrap_or("string");
    match kind {
        "string" if matches!(name, "path" | "save" | "out" | "output" | "file" | "dir" | "folder") => json!(scratch.join("out.png").to_string_lossy()),
        "string" => json!("x"),
        "integer" => json!(1),
        "number" => json!(1.0),
        "boolean" => json!(true),
        "array" => json!([filler(&schema["items"], name, scratch)]),
        _ => json!({}),
    }
}

fn argument_sets(schema: &Value, scratch: &Path) -> Vec<Value> {
    let properties = schema["properties"].as_object().cloned().unwrap_or_default();
    let required: BTreeSet<&str> = schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let build = |all: bool| Value::Object(properties.iter().filter(|(name, _)| all || required.contains(name.as_str())).map(|(name, schema)| (name.clone(), filler(schema, name, scratch))).collect());
    vec![json!({}), build(false), build(true)]
}

fn skipped(name: &str) -> bool {
    matches!(name, "open" | "save") || name.contains("update") || name.contains("install") || name.contains("download") || name.contains("plugin")
}

fn session_on(file: &Path) -> Session {
    let mut session = Session::new(None);
    let tools = crate::surface::tools();
    let open = tools.iter().find(|tool| tool.name == "open").unwrap();
    (open.call)(&mut session, "open", json!({ "path": file })).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
    session
}

fn run(tool: &Tool<Session>, session: &mut Session, args: Value, what: &str, found: &mut BTreeSet<String>) {
    if let Err(panic) = catch_unwind(AssertUnwindSafe(|| (tool.call)(session, &tool.name, args))) {
        found.insert(format!("{what}: {}", describe(panic.as_ref())));
    }
}

#[test]
fn no_tool_or_script_panics_on_a_project_without_a_schematic_issue_9() {
    let dir = std::env::temp_dir().join(format!("kelvin-board-only-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("boardonly.kicad_pcb"), MINIMAL_BOARD).unwrap();
    std::fs::write(dir.join("boardonly.kicad_pro"), r#"{"meta":{"filename":"boardonly.kicad_pro","version":3}}"#).unwrap();
    let project = dir.join("boardonly.kicad_pro");
    let mut found = BTreeSet::new();
    for (surface, tools) in [("legacy", crate::surface::legacy_tools()), ("default", crate::surface::tools())] {
        let mut session = session_on(&project);
        for tool in tools.iter().filter(|tool| !skipped(&tool.name)) {
            for args in argument_sets(&tool.input_schema, &dir) {
                run(tool, &mut session, args, &format!("{surface} tool {}", tool.name), &mut found);
            }
        }
        if let Some(tool) = tools.iter().find(|tool| tool.name == "find") {
            for kind in FIND_KINDS {
                run(tool, &mut session, json!({ "kind": kind }), &format!("{surface} find {kind}"), &mut found);
            }
        }
        if let Some(tool) = tools.iter().find(|tool| tool.name == "check") {
            for args in [json!({ "erc": true }), json!({ "review": true }), json!({ "pin": true }), json!({ "review": true, "checks": ["power", "decoupling", "crystal", "pairs", "thermal", "fab"] })] {
                run(tool, &mut session, args.clone(), &format!("{surface} check {args}"), &mut found);
            }
        }
        if let Some(tool) = tools.iter().find(|tool| tool.name == "render") {
            for view in ["board", "schematic", "3d", "footprint", "symbol"] {
                run(tool, &mut session, json!({ "view": view }), &format!("{surface} render {view}"), &mut found);
            }
        }
        if let Some(tool) = tools.iter().find(|tool| tool.name == "do") {
            for code in SCRIPTS {
                run(tool, &mut session, json!({ "code": code }), &format!("{surface} do {code}"), &mut found);
            }
        }
    }
    for input in [&project, &dir.join("boardonly.kicad_pcb")] {
        for job in SCHEMATIC_JOBS {
            let mut argv = vec!["kelvin".to_owned()];
            argv.extend(job.iter().map(|word| (*word).to_owned()));
            argv.extend(["-o".to_owned(), dir.join("job-out").to_string_lossy().into_owned(), input.to_string_lossy().into_owned()]);
            if let Err(panic) = catch_unwind(AssertUnwindSafe(|| kelvin_ax::cli::execute(&argv))) {
                found.insert(format!("kelvin {} {}: {}", job.join(" "), input.display(), describe(panic.as_ref())));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(found.is_empty(), "{} panics:\n{}", found.len(), found.into_iter().collect::<Vec<_>>().join("\n"));
}
