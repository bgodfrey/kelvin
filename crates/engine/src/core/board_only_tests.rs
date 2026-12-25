use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::args::{ArgDef, ArgKind};
use super::commands::COMMANDS;
use super::queries::QUERIES;
use super::{Call, CommandError, Effect, Engine};

const ISSUE_9_BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6)) (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0)) (net 0 "")
  (gr_rect (start 100 100) (end 120 110) (stroke (width 0.1) (type default)) (fill no)
    (layer "Edge.Cuts") (uuid "6c1f3f0e-6b0d-4c9a-9d55-1d2f1f2a0001")))
"#;

const ISSUE_9_PROJECT: &str = r#"{"meta":{"filename":"boardonly.kicad_pro","version":3}}"#;

const CORPUS_BOARD: &str = "kicad/demos/ecc83/ecc83-pp.kicad_pcb";

fn filler(def: &ArgDef, id: &str, scratch: &Path) -> Value {
    if def.file.is_some() {
        return json!(scratch.join("out.txt").to_string_lossy());
    }
    match def.kind {
        ArgKind::Id => json!(id),
        ArgKind::Ids => json!([id]),
        ArgKind::Text => def.values.first().map_or_else(|| json!("x"), |value| json!(value)),
        ArgKind::Texts => json!(["x"]),
        ArgKind::Json => json!({}),
        ArgKind::Box => json!([0, 0, 1_000_000, 1_000_000]),
        ArgKind::Bool => json!(true),
        ArgKind::Point => json!([0, 0]),
        ArgKind::Points => json!([[0, 0], [1_000_000, 1_000_000]]),
        ArgKind::Anchor => json!([0, 0]),
        ArgKind::Anchors => json!([[0, 0]]),
        ArgKind::FieldEdits => json!([{ "reference": "R1", "field": "Value", "value": "x" }]),
        ArgKind::Angle => json!(90),
        ArgKind::Integer | ArgKind::Length | ArgKind::Number => json!(1),
    }
}

fn argument_sets(defs: &[ArgDef], id: &str, scratch: &Path) -> Vec<Value> {
    let build = |keep: &dyn Fn(&ArgDef) -> bool| {
        let object: serde_json::Map<String, Value> = defs.iter().filter(|def| keep(def)).map(|def| (def.name.to_string(), filler(def, id, scratch))).collect();
        Value::Object(object)
    };
    vec![json!({}), build(&|def| def.required), build(&|_| true)]
}

fn reaches_the_network(effects: &[Effect]) -> bool {
    effects.iter().any(|effect| matches!(effect, Effect::DownloadsPart | Effect::SearchesParts))
}

struct Fixture {
    name: String,
    board: PathBuf,
    open: PathBuf,
}

fn fixtures() -> Vec<Fixture> {
    let mut found = Vec::new();
    let minimal = crate::test_ref::scratch("board-only-issue-9");
    fs::write(minimal.join("boardonly.kicad_pcb"), ISSUE_9_BOARD).unwrap();
    fs::write(minimal.join("boardonly.kicad_pro"), ISSUE_9_PROJECT).unwrap();
    found.push(Fixture { name: "issue 9 project".to_string(), board: minimal.join("boardonly.kicad_pcb"), open: minimal.join("boardonly.kicad_pro") });
    let modern = crate::test_ref::scratch("board-only-modern");
    fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/board-project/modern.kicad_pcb"), modern.join("modern.kicad_pcb")).unwrap();
    found.push(Fixture { name: "modern.kicad_pcb".to_string(), board: modern.join("modern.kicad_pcb"), open: modern.join("modern.kicad_pcb") });
    let source = crate::test_ref::reference(CORPUS_BOARD);
    let folder = crate::test_ref::scratch("board-only-corpus");
    let name = source.file_name().unwrap().to_string_lossy().into_owned();
    fs::copy(&source, folder.join(&name)).unwrap();
    found.push(Fixture { name: name.clone(), board: folder.join(&name), open: folder.join(&name) });
    found
}

fn open(fixture: &Fixture) -> Engine {
    let engine = Engine::open(&fixture.open).unwrap_or_else(|error| panic!("{}: {error:?}", fixture.name));
    assert!(engine.design().schematic.is_none(), "{} is a board on its own", fixture.name);
    engine
}

fn some_board_item(engine: &Engine) -> String {
    engine.design().pcb().footprints.first().map_or_else(|| "cccccccc-0000-4000-8000-000000000099".to_string(), |footprint| footprint.uuid.to_string())
}

fn panicked_query(engine: &Engine, name: &str, args: &Value) -> Option<String> {
    match catch_unwind(AssertUnwindSafe(|| engine.query(name, args))) {
        Ok(Err(CommandError::Internal(text))) => Some(text),
        Ok(_) => None,
        Err(panic) => Some(crate::threads::panic_message(&panic)),
    }
}

fn panicked_command(engine: &mut Engine, name: &str, args: &Value) -> (Option<String>, bool) {
    let call = Call { command: name.to_string(), args: args.clone() };
    match catch_unwind(AssertUnwindSafe(|| engine.apply_batch(&[call]))) {
        Ok(Err(error)) => (if let CommandError::Internal(text) = error.error { Some(text) } else { None }, false),
        Ok(Ok(_)) => (None, true),
        Err(panic) => (Some(crate::threads::panic_message(&panic)), true),
    }
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().chars().take(110).collect()
}

const WORKERS: usize = 8;

fn own_copy(fixture: &Fixture) -> Fixture {
    let folder = crate::test_ref::scratch("board-only-worker");
    for entry in fs::read_dir(fixture.board.parent().unwrap()).unwrap().map(Result::unwrap).filter(|entry| entry.path().is_file()) {
        fs::copy(entry.path(), folder.join(entry.file_name())).unwrap();
    }
    let moved = |path: &Path| folder.join(path.file_name().unwrap());
    Fixture { name: fixture.name.clone(), board: moved(&fixture.board), open: moved(&fixture.open) }
}

fn sweep(fixtures: Vec<Fixture>, open: impl Fn(&Fixture) -> Engine + Sync, some_item: impl Fn(&Engine) -> String + Sync) -> Vec<String> {
    let shares: Vec<(Fixture, usize)> = fixtures.iter().flat_map(|fixture| (0..WORKERS).map(|worker| (own_copy(fixture), worker))).collect();
    let mut panics: Vec<String> = std::thread::scope(|scope| {
        let running: Vec<_> = shares.iter().map(|(fixture, worker)| scope.spawn(|| sweep_share(fixture, *worker, &open, &some_item))).collect();
        running.into_iter().flat_map(|share| share.join().unwrap()).collect()
    });
    panics.sort();
    panics.dedup();
    panics
}

fn sweep_share(fixture: &Fixture, worker: usize, open: impl Fn(&Fixture) -> Engine, some_item: impl Fn(&Engine) -> String) -> Vec<String> {
    let mut panics = Vec::new();
    let scratch = fixture.board.parent().unwrap();
    let mut engine = open(fixture);
    let id = some_item(&engine);
    for def in QUERIES.iter().chain(super::vcs::VCS_QUERIES).skip(worker).step_by(WORKERS).filter(|def| !reaches_the_network(def.effects)) {
        let text = argument_sets(def.args, &id, scratch).iter().find_map(|args| panicked_query(&engine, def.name, args));
        if let Some(text) = text {
            panics.push(format!("query {} on {}: {}", def.name, fixture.name, first_line(&text)));
        }
    }
    for def in COMMANDS.iter().skip(worker).step_by(WORKERS).filter(|def| !reaches_the_network(def.effects)) {
        for args in argument_sets(def.args, &id, scratch) {
            let (panicked, changed) = panicked_command(&mut engine, def.name, &args);
            if changed && engine.undo().is_none() {
                engine = open(fixture);
            }
            if let Some(text) = panicked {
                panics.push(format!("command {} on {}: {}", def.name, fixture.name, first_line(&text)));
                break;
            }
        }
    }
    panics
}

#[test]
fn no_query_or_command_panics_on_a_project_without_a_schematic_issue_9() {
    let panics = sweep(fixtures(), open, some_board_item);
    assert!(panics.is_empty(), "{} panics:\n{}", panics.len(), panics.join("\n"));
}

fn schematic_only_fixtures() -> Vec<Fixture> {
    let folder = crate::test_ref::scratch("schematic-only-issue-17");
    let from = crate::test_ref::reference("kicad/demos/ecc83");
    for name in ["ecc83-pp.kicad_pro", "ecc83-pp.kicad_sch"] {
        fs::copy(from.join(name), folder.join(name)).unwrap();
    }
    let open = folder.join("ecc83-pp.kicad_pro");
    let alone = crate::test_ref::scratch("schematic-only-issue-17-alone");
    fs::copy(crate::test_ref::reference("kicad/demos/pic_programmer/pic_sockets.kicad_sch"), alone.join("pic_sockets.kicad_sch")).unwrap();
    vec![
        Fixture { name: "ecc83 without its board".to_string(), board: open.clone(), open },
        Fixture { name: "a schematic file alone".to_string(), board: alone.join("pic_sockets.kicad_sch"), open: alone.join("pic_sockets.kicad_sch") },
    ]
}

fn open_schematic_only(fixture: &Fixture) -> Engine {
    let engine = Engine::open(&fixture.open).unwrap_or_else(|error| panic!("{}: {error:?}", fixture.name));
    assert!(engine.design().board.is_none(), "{} has no board", fixture.name);
    engine
}

fn some_symbol(engine: &Engine) -> String {
    let items = engine.design().schematic.iter().flat_map(|schematic| &schematic.screens).flat_map(|loaded| &loaded.screen.items);
    items.filter_map(|item| match item {
        crate::sch::screen::SchItem::Symbol(symbol) => Some(symbol.uuid.to_string()),
        _ => None,
    }).next().unwrap_or_else(|| "cccccccc-0000-4000-8000-000000000099".to_string())
}

#[test]
fn no_query_or_command_panics_on_a_project_without_a_board_issue_17() {
    let panics = sweep(schematic_only_fixtures(), open_schematic_only, some_symbol);
    assert!(panics.is_empty(), "{} panics:\n{}", panics.len(), panics.join("\n"));
}

#[test]
fn a_project_with_no_board_file_opens_in_the_app_with_an_empty_board_written_only_after_an_edit_issue_17() {
    let fixture = schematic_only_fixtures().remove(0);
    let board_file = fixture.open.with_extension("kicad_pcb");
    let (mut engine, _) = Engine::open_with(&fixture.open, |_| ()).unwrap();
    assert_eq!(engine.design().board.as_ref().map(|(file, _)| file.clone()), Some(board_file.clone()));
    assert!(engine.design().pcb().footprints.is_empty());
    engine.save().unwrap();
    assert!(!board_file.exists(), "a save with no edit to the board writes no board file");
    engine.apply_batch(&[Call { command: "board.add_text".to_string(), args: json!({ "layer": "F.SilkS", "at": [0, 0], "text": "T" }) }]).unwrap();
    engine.save().unwrap();
    assert_eq!(Engine::open(&board_file).unwrap().design().pcb().drawings.len(), 1);
}
