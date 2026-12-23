
use kelvin_engine::ax::engine_docs;
use kelvin_engine::core::{Call, Engine};
use serde_json::{Value, json};

use crate::ax::tests::{copied, scratch};
use crate::ax::{Started, Syntax, Views, call, start};

fn pixels(png: &[u8]) -> Vec<u8> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
    let mut out = vec![0; reader.output_buffer_size().unwrap()];
    let frame = reader.next_frame(&mut out).unwrap();
    out.truncate(frame.buffer_size());
    out
}

#[test]
fn render_3d_returns_a_png_of_the_requested_side() {
    let project = copied("pic_programmer", "render-3d", |board| board);
    let mut engine = Engine::open(&project).unwrap();
    let (mut views, docs) = (Views::default(), engine_docs());
    let mut images = Vec::new();
    for side in ["top", "bottom"] {
        let reply = call(Some(&mut engine), &mut views, &docs, "render", json!({ "view": "3d", "side": side, "size": 200, "format": "json" }), Syntax::Mcp).unwrap();
        let picture: Value = serde_json::from_str(&reply.text).unwrap();
        assert_eq!(picture["view"], json!("3d"), "{picture}");
        let png = &reply.images[0];
        let (width, height) = (u32::from_be_bytes(png[16..20].try_into().unwrap()), u32::from_be_bytes(png[20..24].try_into().unwrap()));
        assert_eq!(picture["size"], json!([width, height]), "{picture}");
        assert!(width <= 200 && width >= 100, "{picture}");
        let (file, board) = (project.with_file_name(format!("cli-{side}.png")), project.with_extension("kicad_pcb"));
        let argv = ["kelvin", "pcb", "render", "--side", side, "--width", "200", "--height", "150", "-o", file.to_str().unwrap(), board.to_str().unwrap()].map(str::to_owned);
        let ran = crate::cli::execute(&argv);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert!(pixels(png) == pixels(&std::fs::read(&file).unwrap()), "render view 3d draws what kelvin pcb render draws");
        let alias = if side == "bottom" { "back" } else { "front" };
        let other = call(Some(&mut engine), &mut views, &docs, "render", json!({ "view": "3d", "side": alias, "size": 200 }), Syntax::Mcp).unwrap();
        assert!(pixels(png) == pixels(&other.images[0]), "3D {alias} must match CLI {side}");
        images.push(png.clone());
    }
    assert_ne!(images[0], images[1], "the top and the bottom differ");
}

#[test]
fn a_layers_render_returns_a_picture_and_writes_no_file() {
    let project = copied("pic_programmer", "render-layers", |board| board);
    let dir = project.parent().unwrap().to_path_buf();
    let mut engine = Engine::open(&project).unwrap();
    let (mut views, docs) = (Views::default(), engine_docs());
    let listing = || {
        let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    };
    let before = listing();
    let reply = call(Some(&mut engine), &mut views, &docs, "render", json!({ "layers": ["F.Cu"], "size": 200, "format": "json" }), Syntax::Mcp).unwrap();
    assert_eq!(listing(), before, "no file was written");
    let full = call(Some(&mut engine), &mut views, &docs, "render", json!({ "size": 200, "format": "json" }), Syntax::Mcp).unwrap();
    assert_ne!(reply.images[0], full.images[0], "one copper layer is not the whole board");
    let refused = call(Some(&mut engine), &mut views, &docs, "render", json!({ "layers": ["NoSuchLayer"], "format": "json" }), Syntax::Mcp).unwrap_err();
    assert!(refused.contains("no layer is named NoSuchLayer"), "{refused}");
}

fn apply(engine: &mut Engine, command: &str, args: Value) {
    engine.apply_batch(&[Call { command: command.to_string(), args }]).unwrap_or_else(|error| panic!("{command}: {error:?}"));
}

fn part_picture(engine: &mut Engine, view: &str, of: &str) -> Result<Vec<u8>, String> {
    let reply = call(Some(engine), &mut Views::default(), &engine_docs(), "render", json!({ "view": view, "of": of, "size": 200, "format": "json" }), Syntax::Mcp)?;
    Ok(pixels(&reply.images[0]))
}

#[test]
fn a_footprint_picture_shows_unsaved_edits_new_names_and_deletions() {
    let dir = scratch("render-unsaved-footprint");
    let library = dir.join("test.pretty");
    std::fs::create_dir_all(&library).unwrap();
    std::fs::write(dir.join("p.kicad_pro"), "{}").unwrap();
    std::fs::write(dir.join("fp-lib-table"), r#"(fp_lib_table (version 7) (lib (name "Test") (type "KiCad") (uri "${KIPRJMOD}/test.pretty") (options "") (descr "")))"#).unwrap();
    let text = r#"(footprint "R" (version 20241229) (generator "pcbnew") (layer "F.Cu") (attr smd) (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu")) (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu")))"#;
    std::fs::write(library.join("R.kicad_mod"), text).unwrap();
    let mut engine = Engine::open(&dir.join("p.kicad_pro")).unwrap();

    let on_disk = part_picture(&mut engine, "footprint", "Test:R").unwrap();
    assert!(engine.design().documents().is_empty(), "a picture opens no document");

    apply(&mut engine, "footprint.edit", json!({ "footprint": "Test:R" }));
    apply(&mut engine, "footprint.place_pad", json!({ "document": "Test:R", "at": [0, 3_000_000] }));
    assert!(part_picture(&mut engine, "footprint", "Test:R").unwrap() != on_disk, "the unsaved pad is drawn");
    apply(&mut engine, "footprint.close", json!({ "document": "Test:R" }));
    assert!(part_picture(&mut engine, "footprint", "Test:R").unwrap() == on_disk, "a closed document leaves the file");

    apply(&mut engine, "footprint.new", json!({ "library": "Test", "name": "Fresh" }));
    part_picture(&mut engine, "footprint", "Test:Fresh").unwrap();

    apply(&mut engine, "footprint.rename", json!({ "footprint": "Test:R", "name": "Renamed" }));
    part_picture(&mut engine, "footprint", "Test:Renamed").unwrap();
    let refused = part_picture(&mut engine, "footprint", "Test:R").unwrap_err();
    assert!(refused.contains("no footprint"), "{refused}");

    apply(&mut engine, "footprint.delete", json!({ "footprint": "Test:Renamed" }));
    for name in ["Test:Renamed", "Test:R"] {
        let refused = part_picture(&mut engine, "footprint", name).unwrap_err();
        assert!(refused.contains("no footprint"), "{refused}");
    }
    assert_eq!(std::fs::read_to_string(library.join("R.kicad_mod")).unwrap(), text);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_symbol_picture_shows_an_unsaved_library_and_unsaved_renames_and_deletions() {
    let dir = scratch("render-unsaved-symbol");
    let project = dir.join("p.kicad_pro");
    std::fs::write(&project, "{}").unwrap();
    let mut engine = Engine::open(&project).unwrap();

    apply(&mut engine, "symbol_library.create", json!({ "path": "mine.kicad_sym" }));
    apply(&mut engine, "lib_symbol.create", json!({ "library": "mine", "name": "Thing" }));
    part_picture(&mut engine, "symbol", "mine:Thing").unwrap();
    assert!(!dir.join("mine.kicad_sym").exists(), "a picture saves nothing");

    let library = engine.design().library("mine").unwrap();
    engine.save_library(library).unwrap();
    let saved = std::fs::read(dir.join("mine.kicad_sym")).unwrap();

    apply(&mut engine, "lib_symbol.rename", json!({ "library": "mine", "symbol": "Thing", "new_name": "Other" }));
    part_picture(&mut engine, "symbol", "mine:Other").unwrap();
    let refused = part_picture(&mut engine, "symbol", "mine:Thing").unwrap_err();
    assert!(refused.contains("no symbol"), "{refused}");

    apply(&mut engine, "lib_symbol.delete", json!({ "library": "mine", "symbol": "Other" }));
    for name in ["mine:Other", "mine:Thing"] {
        let refused = part_picture(&mut engine, "symbol", name).unwrap_err();
        assert!(refused.contains("no symbol"), "{refused}");
    }
    assert_eq!(std::fs::read(dir.join("mine.kicad_sym")).unwrap(), saved);

    let mut reopened = Engine::open(&project).unwrap();
    part_picture(&mut reopened, "symbol", "mine:Thing").unwrap();
    assert!(reopened.design().library("mine").is_none(), "a picture opens no document");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn render_save_replaces_an_existing_picture_only_with_overwrite() {
    let project = copied("pic_programmer", "render-overwrite", |board| board);
    let docs_dir = project.with_file_name("docs");
    std::fs::create_dir_all(&docs_dir).unwrap();
    let (kept, notes) = (docs_dir.join("board.png"), docs_dir.join("notes.png"));
    let users: &[u8] = b"\x89PNG\r\n\x1a\nthe user's own picture";
    std::fs::write(&kept, users).unwrap();
    std::fs::write(&notes, b"not a picture").unwrap();
    let mut engine = Engine::open(&project).unwrap();
    let (mut views, docs) = (Views::default(), engine_docs());
    let mut render = |args: Value| call(Some(&mut engine), &mut views, &docs, "render", args, Syntax::Mcp);
    for args in [
        json!({ "save": "docs/board.png", "size": 200 }),
        json!({ "save": "docs/board.png", "size": 200, "overwrite": false }),
        json!({ "save": "docs/board.png", "size": 200, "view": "schematic" }),
    ] {
        let refused = render(args.clone()).unwrap_err();
        assert!(refused.contains("docs/board.png exists and is not replaced") && refused.contains("overwrite"), "{args}: {refused}");
        assert_eq!(std::fs::read(&kept).unwrap(), users, "{args}");
    }
    let refused = render(json!({ "save": "docs/notes.png", "overwrite": true })).unwrap_err();
    assert!(refused.contains("not a PNG"), "{refused}");
    assert_eq!(std::fs::read(&notes).unwrap(), b"not a picture");
    let reply = render(json!({ "save": "docs/board.png", "size": 200, "overwrite": true, "show": false, "format": "json" })).unwrap();
    let picture: Value = serde_json::from_str(&reply.text).unwrap();
    let bytes = std::fs::read(&kept).unwrap();
    assert_eq!(picture["saved"]["bytes"], json!(bytes.len()), "{picture}");
    assert!(!pixels(&bytes).is_empty() && bytes != users, "the picture replaced the old file");
    assert_eq!(std::fs::read_dir(&docs_dir).unwrap().count(), 2, "no temporary file stays");
    let early = start(Some(&mut engine), &mut views, &docs, "render", json!({ "save": "docs/board.png" }), Syntax::Mcp);
    assert!(matches!(early, Started::Done(Err(_))), "the refusal comes before a board is drawn");
}

#[test]
fn a_picture_that_appears_while_the_render_runs_is_not_replaced() {
    let project = copied("pic_programmer", "render-late-file", |board| board);
    let target = project.with_file_name("late.png");
    let mut engine = Engine::open(&project).unwrap();
    let (mut views, docs) = (Views::default(), engine_docs());
    let Started::Away(job) = start(Some(&mut engine), &mut views, &docs, "render", json!({ "save": "late.png", "size": 200 }), Syntax::Mcp) else {
        panic!("a board picture is drawn away from the engine");
    };
    let users: &[u8] = b"\x89PNG\r\n\x1a\nwritten during the render";
    std::fs::write(&target, users).unwrap();
    let refused = job(&mut views).map(|reply| reply.text).unwrap_err();
    assert!(refused.contains("late.png exists and is not replaced"), "{refused}");
    assert_eq!(std::fs::read(&target).unwrap(), users);
}
