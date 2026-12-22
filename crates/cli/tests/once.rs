use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

const TITLE: &str = "kelvin.apply('board.set_page_settings', {title: 'viaonce'}); return kelvin.query('setup', {page: 'title_block'}).title;";
const SHORT: &str = "kelvin.apply('board.add_track', {layer: 'F.Cu', start: [105000000, 105000000], end: [125000000, 120000000], width: 250000}); return 1;";

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kelvin-once-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn two_nets() -> String {
    let pads: String = [(1, "A", 105, 105), (2, "A", 125, 105), (3, "B", 105, 120), (4, "B", 125, 120)]
        .iter()
        .map(|(n, net, x, y)| {
            let code = if *net == "A" { 1 } else { 2 };
            format!(
                "(footprint \"P\" (layer \"F.Cu\") (uuid \"22222222-0000-4000-8000-00000000000{n}\") (at {x} {y}) (property \"Reference\" \"U{n}\" (at 0 0 0) (layer \"F.SilkS\") (uuid \"33333333-0000-4000-8000-00000000000{n}\")) (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net {code} \"{net}\") (uuid \"44444444-0000-4000-8000-00000000000{n}\")))\n"
            )
        })
        .collect();
    format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (net 1 \"A\") (net 2 \"B\")\n(gr_rect (start 100 96) (end 140 130) (stroke (width 0.05) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"11111111-1111-1111-1111-111111111401\"))\n{pads})\n"
    )
}

fn project(name: &str) -> (PathBuf, PathBuf) {
    let dir = folder(name);
    std::fs::write(dir.join("b.kicad_pro"), "{}").unwrap();
    std::fs::write(dir.join("b.kicad_pcb"), two_nets()).unwrap();
    (dir.clone(), dir.join("b.kicad_pcb"))
}

fn kelvin(dir: &Path, args: &[&str], stdin: Option<&str>, level: Option<&str>) -> (i32, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kelvin"));
    command.current_dir(dir).arg("do").args(args).env("KELVIN_OFFLINE", "1").env("KICAD_CONFIG_HOME", dir.join("config")).env_remove("KELVIN_LEVEL");
    if let Some(level) = level {
        command.env("KELVIN_LEVEL", level);
    }
    let output = match stdin {
        Some(text) => {
            let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
            child.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
            child.wait_with_output().unwrap()
        }
        None => command.stdin(Stdio::null()).output().unwrap(),
    };
    (output.status.code().unwrap_or(-1), String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap())
}

fn object(out: &str) -> Value {
    serde_json::from_str(out).unwrap_or_else(|error| panic!("{error}: {out}"))
}

#[test]
fn contract_a_preview_returns_the_result_of_an_edit_and_writes_nothing() {
    let (dir, board) = project("preview");
    let before = std::fs::read(&board).unwrap();
    let (code, out, err) = kelvin(&dir, &["b.kicad_pro", TITLE, "--json"], None, None);
    assert_eq!(code, 0, "{out}{err}");
    let report = object(&out);
    assert_eq!((report["ok"].clone(), report["mode"].clone(), report["saved"].clone()), (true.into(), "preview".into(), false.into()), "{out}");
    assert_eq!(report["reply"]["result"], "viaonce", "{out}");
    assert_eq!(report["reply"]["preview"], true, "{out}");
    assert_eq!(std::fs::read(&board).unwrap(), before, "a preview writes nothing");
    assert!(!dir.join(".history").exists(), "a preview leaves no history");
    assert!(err.is_empty(), "duplicate status alongside JSON: {err}");
    let (code, _, err) = kelvin(&dir, &["b.kicad_pro", TITLE], None, None);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("preview only"), "{err}");
    assert_eq!(std::fs::read(&board).unwrap(), before);
}

#[test]
fn contract_save_writes_through_the_checked_save_and_the_script_may_come_on_stdin() {
    let (dir, board) = project("save");
    let (code, out, err) = kelvin(&dir, &["b", "-", "--save", "--json"], Some(TITLE), None);
    assert_eq!(code, 0, "{out}{err}");
    let report = object(&out);
    assert_eq!((report["saved"].clone(), report["reply"]["persisted"].clone(), report["dropped_unsaved_edits"].clone()), (true.into(), true.into(), false.into()), "{out}");
    assert!(std::fs::read_to_string(&board).unwrap().contains("(title \"viaonce\")"));
    assert!(!out.contains("result_id") && !out.contains("\"job\""), "{out}");
    assert!(err.is_empty(), "duplicate status alongside JSON: {err}");
}

#[test]
fn contract_a_save_the_checks_hold_back_exits_three_changes_no_file_and_leaves_no_draft() {
    let (dir, board) = project("held");
    let before = std::fs::read(&board).unwrap();
    for json in [true, false] {
        let mut args = vec!["b.kicad_pro", SHORT, "--save"];
        if json {
            args.push("--json");
        }
        let (code, out, err) = kelvin(&dir, &args, None, None);
        assert_eq!(code, 3, "json {json}: {out}{err}");
        assert_eq!(std::fs::read(&board).unwrap(), before, "the board is byte-identical");
        if json {
            assert!(err.is_empty(), "duplicate status alongside JSON: {err}");
            let report = object(&out);
            assert_eq!((report["ok"].clone(), report["saved"].clone(), report["dropped_unsaved_edits"].clone()), (false.into(), false.into(), true.into()), "{out}");
            assert_eq!(report["reply"]["saved"]["no"], "new_error", "{out}");
            assert!(report["reply"]["next"].is_null() && !out.contains("result_id"), "{out}");
        } else {
            assert!(err.contains("NOT SAVED") && err.contains("dropped"), "{err}");
        }
    }
    let (code, out, err) = kelvin(&dir, &["b.kicad_pro", TITLE, "--save"], None, None);
    assert_eq!(code, 0, "an earlier refused run left a draft that blocks the next one: {out}{err}");
    assert!(err.contains("saved:"), "{err}");
    assert!(std::fs::read_to_string(&board).unwrap().contains("(title \"viaonce\")"));
}

#[test]
fn contract_a_script_error_exits_one_names_the_cause_and_changes_nothing() {
    let (dir, board) = project("error");
    let before = std::fs::read(&board).unwrap();
    let (code, out, err) = kelvin(&dir, &["b.kicad_pro", "kelvin.apply('board.set_page_settings', {title: 'half'}); throw new Error('boom')", "--save", "--json"], None, None);
    assert_eq!(code, 1, "{out}{err}");
    let report = object(&out);
    assert_eq!((report["ok"].clone(), report["saved"].clone()), (false.into(), false.into()), "{out}");
    assert!(report["error"]["cause"].as_str().is_some_and(|cause| cause.contains("boom")), "{out}");
    assert_eq!(std::fs::read(&board).unwrap(), before);
}

#[test]
fn contract_a_missing_project_is_refused_and_never_created() {
    let dir = folder("missing");
    for project in ["none.kicad_pro", "none", "sub/none.kicad_pro"] {
        let (code, out, err) = kelvin(&dir, &[project, "return 1", "--save"], None, None);
        assert_eq!(code, 1, "{project}: {out}{err}");
        assert!(err.contains("never creates one"), "{project}: {err}");
    }
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing was created");
}

#[test]
fn contract_a_bad_command_line_exits_two_and_opens_nothing() {
    let (dir, board) = project("usage");
    let before = std::fs::read(&board).unwrap();
    for (args, stdin, needs) in [
        (vec![], None, "needs PROJECT and CODE"),
        (vec!["b.kicad_pro"], None, "needs CODE"),
        (vec!["b.kicad_pro", "return 1", "extra"], None, "not 3 words"),
        (vec!["b.kicad_pro", "return 1", "--bogus"], None, "unknown option --bogus"),
        (vec!["b.kicad_pro", "return 1", "--level=nope"], None, "not a level"),
        (vec!["b.kicad_pro", "return 1", "--level"], None, "--level needs"),
        (vec!["b.kicad_pro", "return 1", "--level", "read", "--level", "all"], None, "given twice"),
        (vec!["b.kicad_pro", "-"], Some(" \n"), "script is empty"),
    ] {
        let (code, out, err) = kelvin(&dir, &args, stdin, None);
        assert_eq!((code, out.as_str()), (2, ""), "{args:?}: {err}");
        assert!(err.contains(needs), "{args:?}: {err}");
    }
    assert_eq!(std::fs::read(&board).unwrap(), before);
}

#[test]
fn contract_the_stricter_of_level_and_the_environment_gates_a_save() {
    let (dir, board) = project("level");
    let before = std::fs::read(&board).unwrap();
    for (level, variable) in [(Some("read"), None), (Some("all"), Some("read")), (None, Some("read"))] {
        let mut args = vec!["b.kicad_pro", TITLE, "--save"];
        if let Some(level) = level {
            args.extend(["--level", level]);
        }
        let (code, out, err) = kelvin(&dir, &args, None, variable);
        assert_eq!(code, 1, "{level:?} {variable:?}: {out}{err}");
        assert!(err.contains("needs level design") && err.contains("level read"), "{err}");
        assert_eq!(std::fs::read(&board).unwrap(), before, "the board is byte-identical");
    }
    let (code, out, err) = kelvin(&dir, &["b.kicad_pro", TITLE, "--save", "--level", "project"], None, None);
    assert_eq!(code, 0, "{out}{err}");
}

fn leave_a_draft(dir: &Path) {
    let mut mcp = Command::new(env!("CARGO_BIN_EXE_kelvin"))
        .current_dir(dir)
        .args(["mcp", "b.kicad_pro"])
        .env("KELVIN_OFFLINE", "1")
        .env("KICAD_CONFIG_HOME", dir.join("config"))
        .env_remove("KELVIN_LEVEL")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let lines = [
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "once", "version": "1"}}}),
        serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "do", "arguments": {"code": TITLE, "verify": "none"}}}),
    ];
    for line in lines {
        writeln!(mcp.stdin.as_mut().unwrap(), "{line}").unwrap();
    }
    drop(mcp.stdin.take());
    mcp.wait_with_output().unwrap();
}

#[test]
fn contract_a_draft_left_by_another_session_is_never_replaced() {
    let (dir, board) = project("draft");
    leave_a_draft(&dir);
    let before = std::fs::read(&board).unwrap();
    let (code, out, err) = kelvin(&dir, &["b.kicad_pro", TITLE.replace("viaonce", "other").as_str(), "--save"], None, None);
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains("earlier session left a draft"), "{err}");
    assert_eq!(std::fs::read(&board).unwrap(), before);
    let (code, out, err) = kelvin(&dir, &["b.kicad_pro", "return 1", "--json"], None, None);
    assert_eq!(code, 0, "a preview still reads the saved files: {out}{err}");
    assert!(object(&out)["recovery_draft"].as_str().is_some_and(|note| note.contains("recovery")), "{out}");
}

#[test]
fn contract_help_says_how_the_path_is_opened_and_writes_nothing() {
    let dir = folder("help");
    for flag in ["--help", "-h"] {
        let (code, out, err) = kelvin(&dir, &["b.kicad_pro", "return 1", flag], None, None);
        assert_eq!((code, err.as_str()), (0, ""), "{out}");
        assert!(out.starts_with("usage: kelvin do PROJECT CODE [--save] [--json] [--level LEVEL]"), "{out}");
        assert!(out.contains("only this path is opened, nothing is created"), "{out}");
    }
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
}

#[test]
fn contract_a_script_can_return_data_whose_keys_also_name_session_metadata() {
    let (dir, _) = project("user-fields");
    let data = serde_json::json!({"rule_id":"copper", "result_id":42, "hint":"snapshot", "next":["job status"], "nested":{"continue_id":7}});
    let (code, out, err) = kelvin(&dir, &["b.kicad_pro", &format!("return {data}"), "--json"], None, None);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(object(&out)["reply"]["result"], data);
}

#[test]
fn contract_a_preview_of_a_failed_build_exits_one_with_the_spec_problem() {
    let (dir, board) = project("spec");
    let schematic = r#"(kicad_sch (version 20260101) (generator "eeschema") (uuid "22222222-0000-4000-8000-000000000001") (paper "A4") (lib_symbols))"#;
    std::fs::write(dir.join("b.kicad_sch"), schematic).unwrap();
    let before = std::fs::read(&board).unwrap();
    let bad = "return kelvin.build({parts:[{ref:'R1',symbol:'Device:R'}],board:{preferred:{R1:[102,101]}}})";
    let (code, out, err) = kelvin(&dir, &["b.kicad_pro", bad, "--json"], None, None);
    assert_eq!(code, 1, "{out}{err}");
    let report = object(&out);
    assert_eq!(report["ok"], false);
    assert!(report["reply"]["build_failed"].as_str().is_some_and(|cause| cause.contains("preferred")), "{out}");
    assert_eq!(std::fs::read(&board).unwrap(), before);
    assert_eq!(std::fs::read_to_string(dir.join("b.kicad_sch")).unwrap(), schematic);
}

#[test]
fn issue_38_a_file_replaced_by_another_tool_after_a_saved_run_is_not_a_draft_that_blocks_the_next_save() {
    let (dir, board) = project("replaced");
    let (code, out, err) = kelvin(&dir, &["b.kicad_pro", SHORT, "--save"], None, None);
    assert_eq!(code, 3, "{out}{err}");
    let (code, out, err) = kelvin(&dir, &["b.kicad_pro", TITLE, "--save"], None, None);
    assert_eq!(code, 0, "{out}{err}");
    std::fs::write(&board, two_nets()).unwrap();
    let (code, out, err) = kelvin(&dir, &["b.kicad_pro", TITLE.replace("viaonce", "second").as_str(), "--save"], None, None);
    assert_eq!(code, 0, "{out}{err}");
    assert!(std::fs::read_to_string(&board).unwrap().contains("(title \"second\")"));
}

#[test]
fn issue_38_discard_draft_drops_the_draft_an_earlier_session_left_and_the_refusal_names_it() {
    let (dir, board) = project("discard");
    leave_a_draft(&dir);
    let before = std::fs::read(&board).unwrap();
    let other = TITLE.replace("viaonce", "other");
    let (code, out, err) = kelvin(&dir, &["b.kicad_pro", other.as_str(), "--save"], None, None);
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains("--discard-draft"), "{err}");
    assert_eq!(std::fs::read(&board).unwrap(), before);
    let (code, out, err) = kelvin(&dir, &["b.kicad_pro", other.as_str(), "--save", "--discard-draft", "--json"], None, None);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(object(&out)["discarded_draft"], true, "{out}");
    assert!(std::fs::read_to_string(&board).unwrap().contains("(title \"other\")"));
    let (code, out, err) = kelvin(&dir, &["b.kicad_pro", TITLE, "--save", "--discard-draft", "--json"], None, None);
    assert_eq!(code, 0, "{out}{err}");
    assert!(object(&out)["discarded_draft"].is_null(), "no draft was left, so none was dropped: {out}");
    let (code, out, err) = kelvin(&dir, &["b.kicad_pro", "return 1", "--discard-draft", "--level", "read"], None, None);
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains("--discard-draft needs level design"), "{err}");
}
