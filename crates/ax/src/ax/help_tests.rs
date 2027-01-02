use kelvin_engine::ax::{Doc, operation_guide};
use kelvin_engine::core::Engine;
use serde_json::{Value, json};

use super::tests::{copied, scratch};
use super::{Syntax, Views, call};

#[test]
fn creation_refuses_missing_names_and_legacy_board_collisions_before_writing() {
    let dir = scratch("ax-create-unnamed");
    let root = dir.to_str().unwrap();
    let inside = [format!("{root}/."), format!("{root}/.."), format!("{root}/sub/."), format!("{root}/.kicad_pro"), format!("{root}/..kicad_pro"), format!("{root}/  ")];
    for path in inside.iter().map(String::as_str).chain(["", ".", "..", "/", ".kicad_pro"]) {
        let Err(refused) = super::create_project(json!({ "path": path }), Syntax::Mcp) else { panic!("{path:?} made a project") };
        assert!(refused.contains("names no project"), "{path:?}: {refused}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "{path:?} wrote into the folder");
    }
    let legacy = dir.join("node.brd");
    std::fs::write(&legacy, b"legacy board").unwrap();
    let Err(refused) = super::create_project(json!({ "path": dir.join("node.kicad_pro") }), Syntax::Mcp) else { panic!("created over a legacy board") };
    assert!(refused.contains("node.brd already exists"), "{refused}");
    assert_eq!(std::fs::read(&legacy).unwrap(), b"legacy board");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

fn replied(docs: &[Doc], query: &str, limit: usize) -> Value {
    let reply = call(None, &mut Views::default(), docs, "search", json!({ "query": query, "limit": limit, "format": "json" }), Syntax::Mcp).unwrap_or_else(|error| panic!("{query}: {error}"));
    serde_json::from_str(&reply.text).unwrap()
}

fn ranked_names(reply: &Value) -> Vec<String> {
    let name = |row: &Value| row["name"].as_str().map_or_else(|| row.as_str().unwrap().split('(').next().unwrap().split(" [").next().unwrap().to_owned(), str::to_owned);
    reply["results"].as_array().unwrap().iter().map(name).collect()
}

#[test]
fn a_forbidden_step_is_never_promoted_to_the_recipe_or_the_first_result() {
    let docs = crate::codemode::docs();
    for (query, action) in [
        ("Check the board, don't export STEP", "kelvin.inspect"),
        ("check design without a STEP export", "kelvin.inspect"),
        ("route board but do not save project files", "board.autoroute"),
        ("rename net, preview only", "net.rename"),
        ("rename net and don't save", "net.rename"),
        ("show changes but don’t compare Git commits", "kelvin.changes"),
    ] {
        let reply = replied(&docs, query, 3);
        assert_eq!(ranked_names(&reply)[0], action, "{query}: {reply}");
        assert_eq!(reply.get("recipe"), None, "{query}: {reply}");
        assert!(!reply["needs"].to_string().contains("save:true"), "{query}: {reply}");
    }
    for (query, action) in [
        ("pathfinding", "board.autoroute"),
        ("path finding", "board.autoroute"),
        ("voltage drop", "kelvin.xray"),
        ("voltage drop in cable", "calc.cable_size"),
    ] {
        assert_eq!(ranked_names(&replied(&docs, query, 1))[0], action, "{query}");
    }
    let export = replied(&docs, "export STEP", 3);
    assert_eq!(ranked_names(&export)[0], "job.run");
    assert!(export["recipe"].as_str().unwrap().contains("--board-only"), "{export}");
    let editable = replied(&docs, "rename net", 3);
    assert!(editable["recipe"].as_str().unwrap().contains("kelvin.apply('net.rename'"), "{editable}");
}

#[test]
fn every_search_example_runs_and_does_what_its_effect_says() {
    let project = copied("ecc83", "search-examples", |board| board).with_file_name("ecc83-pp.kicad_pro");
    let mut engine = Engine::open(&project).unwrap();
    let run = |engine: &mut Engine, op: &str| {
        let code = operation_guide(op).and_then(|guide| guide.example).unwrap_or_else(|| panic!("{op} has no example"));
        crate::codemode::execute(&mut Default::default(), Some(engine), json!({ "code": code }), kelvin_plugins::Level::All).unwrap_or_else(|error| panic!("{op}: {error}"));
    };
    let r1 = |engine: &Engine| engine.design().pcb().footprints.iter().find(|footprint| footprint.reference() == "R1").unwrap().clone();
    let shown = |engine: &Engine| r1(engine).fields.iter().map(|field| (field.name(), field.text.base.text.clone(), field.text.base.visible)).collect::<Vec<_>>();
    let setup = |engine: &Engine, page: &str| engine.query("setup", &json!({ "page": page })).unwrap();

    let mut wanted = shown(&engine);
    wanted[0].2 = false;
    run(&mut engine, "board.patch_fields");
    assert_eq!(shown(&engine), wanted);

    let revision = engine.revision();
    run(&mut engine, "board.footprint_field_table");
    run(&mut engine, "board.tidy_silkscreen");
    assert_eq!(engine.revision(), revision, "a read and a preview change nothing");

    run(&mut engine, "text_variables.set");
    assert_eq!(setup(&engine, "text_variables")["variables"], json!({ "REVISION": "B" }));
    run(&mut engine, "kelvin.setup");
    assert_eq!(setup(&engine, "title_block")["title"], json!("Node"));

    run(&mut engine, "constraints.set");
    assert_eq!(setup(&engine, "constraints")["min_through_hole_diameter"], json!(300_000));
    run(&mut engine, "net_classes.merge");
    let classes = setup(&engine, "net_classes");
    let power = classes["classes"].as_array().unwrap().iter().find(|class| class["name"] == "Power");
    assert_eq!(power.map(|class| &class["via_drill"]), Some(&json!(400_000)), "{classes}");
    run(&mut engine, "board.set_pad_properties");
    assert_eq!(r1(&engine).pads.iter().map(|pad| pad.padstack.drill.size.x == 900_000).collect::<Vec<_>>(), [true, false]);
    run(&mut engine, "zone.fill");
    run(&mut engine, "board_item.lock");
    assert!(r1(&engine).locked);
    std::fs::remove_dir_all(project.parent().unwrap()).unwrap();
}
