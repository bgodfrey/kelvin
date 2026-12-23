use std::path::PathBuf;
use std::sync::mpsc::{TryRecvError, channel};

use serde_json::{Value, json};

use super::super::State;
use crate::shell::open;

fn opened(name: &str) -> (State, PathBuf) {
    opened_demo(name, "pic_programmer", "pic_programmer.kicad_pro")
}

fn opened_demo(name: &str, demo: &str, project: &str) -> (State, PathBuf) {
    let source = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set")).join("kicad/demos").join(demo);
    let dir = crate::test_ref::scratch(&format!("attach-{name}"));
    for entry in std::fs::read_dir(&source).unwrap().flatten().filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    let mut s = State::blank();
    s.install(open::open(&dir.join(project), s.look(), None).unwrap());
    s.agents.sessions.push((1, "Probe".into(), 0.0));
    crate::shell::attach::level::allow_every_level(&mut s);
    (s, dir)
}

fn ask(s: &mut State, tool: &str, args: Value) -> String {
    let (reply, answer) = channel();
    s.agent_call(1, tool, &args, reply);
    let started = std::time::Instant::now();
    loop {
        match answer.try_recv() {
            Ok(Ok(value)) => return value["text"].as_str().map_or_else(|| value.to_string(), str::to_owned),
            Ok(Err(error)) => return error,
            Err(TryRecvError::Disconnected) => panic!("the call was dropped"),
            Err(TryRecvError::Empty) => assert!(started.elapsed() < std::time::Duration::from_secs(60), "{tool} waits for the user"),
        }
        s.agent_events();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn an_attached_call_writes_outside_the_design_only_alone_and_inside_the_project() {
    let (mut s, dir) = opened("outside");
    let outside = dir.with_file_name(format!("kelvin-attach-outside-victim-{}", std::process::id()));
    std::fs::create_dir_all(&outside).unwrap();
    let victim = outside.join("victim.txt");
    std::fs::write(&victim, "precious").unwrap();
    let svg = |file: String| json!({ "command": "lib_symbol.export_svg", "args": { "library": "4xxx", "symbol": "4001", "file": file } });
    let copy = |path: &str| json!({ "command": "sheet.save_copy", "args": { "document": "pic_programmer.kicad_sch", "path": path } });
    let import = json!({ "command": "part.import", "args": { "number": "C987654325" } });
    let move_u1 = json!({ "command": "item.move", "args": { "ids": ["pcb:U1"], "dx": "1mm" } });
    let inside = dir.join("symbol.svg");

    for call in [svg(inside.display().to_string()), import.clone(), copy("copy")] {
        for (tool, args) in [("edit", json!({ "preview": true, "calls": [call] })), ("preview_batch", json!({ "calls": [call] }))] {
            let said = ask(&mut s, tool, args);
            assert!(said.contains("cannot be previewed"), "{tool}: {said}");
        }
        let said = ask(&mut s, "edit", json!({ "calls": [move_u1, call] }));
        assert!(said.contains("run it on its own"), "{said}");
        assert!(s.agents.pending.is_none() && s.agents.proposing.is_none());
    }
    assert!(!inside.exists() && !dir.join("copy.kicad_sch").exists());

    for (tool, args) in [
        ("edit", json!({ "calls": [svg(victim.display().to_string())] })),
        ("apply_batch", json!({ "calls": [svg(victim.display().to_string())] })),
        ("lib_symbol_export_svg", svg(victim.display().to_string())["args"].clone()),
        ("edit", json!({ "calls": [svg(format!("../{}/victim.txt", outside.file_name().unwrap().to_string_lossy()))] })),
        ("edit", json!({ "calls": [copy(&outside.join("copy").display().to_string())] })),
    ] {
        let said = ask(&mut s, tool, args);
        assert!(said.contains("bad output path"), "{tool}: {said}");
    }
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "precious");
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);

    let board = std::fs::read(dir.join("pic_programmer.kicad_sch")).unwrap();
    for call in [copy("pic_programmer"), copy("pic_programmer.kicad_sch"), svg("pic_programmer.kicad_pro".into())] {
        let said = ask(&mut s, "edit", json!({ "calls": [call] }));
        assert!(said.contains("never replaces"), "{said}");
    }
    assert_eq!(std::fs::read(dir.join("pic_programmer.kicad_sch")).unwrap(), board);

    let said = ask(&mut s, "edit", json!({ "calls": [svg("symbol.svg".into())] }));
    assert!(inside.is_file() && !said.contains("error"), "{said}");
    let said = ask(&mut s, "edit", json!({ "calls": [copy("copy")] }));
    assert!(dir.join("copy.kicad_sch").is_file() && !said.contains("error"), "{said}");
    let said = ask(&mut s, "edit", json!({ "calls": [import] }));
    assert!(said.contains("network access is off"), "{said}");
    assert!(s.agents.pending.is_none());

    let vrml = json!({ "copy_models": true, "models_dir": "models", "path": outside.join("b.wrl").display().to_string() });
    for (tool, args) in [("query", json!({ "name": "board.export_vrml", "args": vrml })), ("board_export_vrml", vrml.clone())] {
        let said = ask(&mut s, tool, args);
        assert!(said.contains("copy_models writes model files"), "{tool}: {said}");
    }
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);
    std::fs::remove_dir_all(outside).unwrap();
}

#[test]
fn an_attached_edit_names_no_worksheet_outside_the_project() {
    let (mut s, _) = opened("worksheet");
    let call = json!({ "command": "board.set_page_settings", "args": { "drawing_sheet": "../secret.kicad_wks" } });
    for (tool, args) in [
        ("edit", json!({ "calls": [call] })),
        ("edit", json!({ "preview": true, "calls": [call] })),
        ("preview_batch", json!({ "calls": [call] })),
        ("apply_batch", json!({ "calls": [call] })),
        ("board_set_page_settings", call["args"].clone()),
    ] {
        let said = ask(&mut s, tool, args);
        assert!(said.contains("outside the project folder"), "{tool}: {said}");
        assert!(s.agents.pending.is_none() && s.agents.proposing.is_none(), "{tool}");
    }
}

#[test]
fn an_attached_query_runs_no_simulator() {
    let (mut s, dir) = opened_demo("sim", "simulation/rectifier", "rectifier.kicad_pro");
    let made = |name: &str| dir.join(name);
    let at = |name: &str| made(name).display().to_string();
    let shell = |what: String| format!(".tran 1u 1m\n.control\n{what}\n.endc");
    let library = made("marker.dll");
    std::fs::write(&library, "not a library").unwrap();
    for (tool, args) in [
        ("query", json!({ "name": "sim.run", "args": { "command": shell(format!("shell mkdir {}", at("made-a"))) } })),
        ("query", json!({ "name": "sim.run", "args": { "ngspice": library.display().to_string(), "command": ".tran 1u 1m" } })),
        ("sim_signals", json!({ "command": shell(format!("shell echo ran> {}", at("shell-ran.txt"))) })),
        ("sim_run", json!({})),
    ] {
        let said = ask(&mut s, tool, args);
        assert!(said.contains("the simulator runs commands and loads libraries"), "{tool}: {said}");
    }
    assert!(!made("made-a").exists() && !made("shell-ran.txt").exists());
}

#[test]
fn an_attached_query_reads_no_file_it_is_given() {
    let (mut s, dir) = opened("reads");
    let secret = dir.with_file_name(format!("kelvin-attach-reads-secret-{}.equ", std::process::id()));
    std::fs::write(&secret, "'1N4004' 'SECRETLIB:SECRET_VALUE'\n").unwrap();
    let at = secret.display().to_string();
    for (name, args) in [("footprint.auto_associate", json!({ "equivalence_files": [at] })), ("lib_pin.parse_table", json!({ "library": "4xxx", "symbol": "4001", "path": at }))] {
        let said = ask(&mut s, "query", json!({ "name": name, "args": args }));
        assert!(said.contains("reads no files through a query") && !said.contains("SECRET_VALUE"), "{name}: {said}");
    }
    std::fs::remove_file(secret).unwrap();
}

#[test]
fn an_attached_edit_reads_no_file_it_is_given() {
    let (mut s, dir) = opened("edit-reads");
    let secret = dir.with_file_name(format!("kelvin-attach-edit-secret-{}.csv", std::process::id()));
    std::fs::write(&secret, "SECRET_VALUE,other\n1,2\n").unwrap();
    std::fs::write(dir.join("pins.csv"), "OWN_COLUMN,other\n1,2\n").unwrap();
    let import = |path: String| json!({ "calls": [{ "command": "lib_pin.import_table", "args": { "library": "4xxx", "symbol": "4001", "path": path } }] });
    let up = format!("../{}", secret.file_name().unwrap().to_string_lossy());
    for path in [secret.display().to_string(), secret.with_extension("missing").display().to_string(), up] {
        let said = ask(&mut s, "edit", import(path));
        assert!(said.contains("outside the project folder") && !said.contains("SECRET_VALUE") && !said.contains("os error"), "{said}");
    }
    let own = ask(&mut s, "edit", import("pins.csv".to_string()));
    assert!(own.contains("OWN_COLUMN"), "a file of the project is still read: {own}");
    let mut calls = vec![kelvin_engine::core::Call { command: "board.append_board".into(), args: json!({ "file": "other.kicad_pcb" }) }];
    kelvin_plugins::admit(s.engine.as_ref().unwrap(), &mut calls).unwrap();
    assert!(std::path::Path::new(calls[0].args["file"].as_str().unwrap()).is_absolute(), "this command reads relative names from the working directory: {}", calls[0].args["file"]);
    std::fs::remove_file(secret).unwrap();
}

#[test]
fn a_lone_staged_write_offers_no_undo_of_the_users_own_edit() {
    let (mut s, dir) = opened("undo");
    let board = |s: &State| s.engine.as_ref().unwrap().design().render(kelvin_engine::core::DocId::Board);
    let before = board(&s);
    let moved: Vec<kelvin_engine::core::Call> = serde_json::from_value(json!([{ "command": "item.move", "args": { "ids": ["pcb:U1"], "dx": "5mm" } }])).unwrap();
    let engine = s.engine.as_mut().unwrap();
    let calls = engine.ax().resolve(&moved).unwrap();
    engine.apply_batch(&calls).unwrap();
    let after = board(&s);
    assert_ne!(before, after);
    let said = ask(&mut s, "edit", json!({ "calls": [{ "command": "sheet.save_copy", "args": { "document": "pic_programmer.kicad_sch", "path": "copy" } }] }));
    assert!(dir.join("copy.kicad_sch").is_file() && !said.contains("undo"), "{said}");
    assert!(s.ui.toasts.iter().all(|toast| toast.title != "Run for an agent"), "an agent run speaks in the presence chip, not a toast: {:?}", s.ui.toasts.iter().map(|toast| &toast.title).collect::<Vec<_>>());
    assert_eq!(board(&s), after);
}

#[test]
fn an_attached_edit_writes_a_staged_file_only_inside_the_project_and_shows_its_path() {
    let (mut s, dir) = opened("staged");
    let outside = dir.with_file_name(format!("kelvin-attach-staged-outside-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&outside);
    std::fs::create_dir_all(&outside).unwrap();
    let target = outside.join("written-outside.kicad_sch");
    let nudge = json!({ "command": "item.move", "args": { "ids": ["pcb:U1"], "dx": "1mm" } });
    let sheet = |file: String| json!({ "command": "sheet.add_from_file", "args": { "document": "pic_programmer.kicad_sch", "source": "pic_sockets.kicad_sch", "file": file, "name": "copy", "at": [254000, 254000], "size": [254000, 254000] } });
    let edit = |file: String| json!({ "calls": [nudge, nudge, nudge, nudge, sheet(file)] });
    for call in [
        edit(target.display().to_string()),
        edit(format!("../{}/written-outside.kicad_sch", outside.file_name().unwrap().to_string_lossy())),
        json!({ "calls": [{ "command": "symbol_library.create", "args": { "path": outside.join("made.kicad_sym").display().to_string() } }] }),
        json!({ "calls": [nudge, { "command": "footprint_library.create", "args": { "path": outside.join("made.pretty").display().to_string() } }] }),
    ] {
        let said = ask(&mut s, "edit", call);
        assert!(said.contains("names a file outside the project folder"), "{said}");
        assert!(s.agents.pending.is_none() && s.doc.agent.proposal.is_none());
    }
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);

    let (reply, answer) = channel();
    s.agent_call(1, "edit", &edit("inside-copy.kicad_sch".into()), reply);
    let started = std::time::Instant::now();
    while s.doc.agent.proposal.is_none() {
        assert!(started.elapsed() < std::time::Duration::from_secs(60), "{:?}", answer.try_recv());
        s.agent_events();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let proposal = s.doc.agent.proposal.clone().unwrap();
    assert_eq!(proposal.files, 1, "{:?}", proposal.commands);
    assert!(proposal.commands[0].starts_with("Draw sheet from file") && proposal.commands[0].contains("inside-copy.kicad_sch") && proposal.commands[0].contains("pic_sockets.kicad_sch"), "{:?}", proposal.commands);
    assert_eq!(proposal.commands.last().unwrap(), "and 1 more");
    s.settle_proposal(true);
    assert!(dir.join("inside-copy.kicad_sch").is_file());
    std::fs::remove_dir_all(outside).unwrap();
}
