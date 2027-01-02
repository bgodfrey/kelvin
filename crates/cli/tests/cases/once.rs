use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::common::{folder::folder, two_nets::two_nets};

const TITLE: &str = "kelvin.apply('board.set_page_settings', {title: 'viaonce'}); return kelvin.query('setup', {page: 'title_block'}).title;";
const SHORT: &str = "kelvin.apply('board.add_track', {layer: 'F.Cu', start: [105000000, 105000000], end: [125000000, 120000000], width: 250000}); return 1;";

fn project(name: &str) -> (PathBuf, PathBuf) {
    let dir = folder(&format!("once-{name}"));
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

    let (dir, board) = project("stopped");
    let stopped = "kelvin.apply('board.set_page_settings', {title: 'viaonce'}); return {stopped: 'time_limit', not_tried: 1};";
    let (code, out, err) = kelvin(&dir, &["b", stopped, "--save"], None, None);
    assert_eq!(code, 3, "{out}{err}");
    assert!(err.contains("--keep-stopped"), "{err}");
    assert!(!std::fs::read_to_string(&board).unwrap().contains("viaonce"));
    let before = std::fs::read(&board).unwrap();
    for cancelled in [
        stopped.replace("time_limit", "discarded"),
        stopped.replace("time_limit", "stopped"),
        stopped.replace("return {", "return [{stopped: 'discarded', not_tried_count: 1}, {").replace("};", "}];"),
    ] {
        let (code, out, err) = kelvin(&dir, &["b", &cancelled, "--save", "--keep-stopped"], None, None);
        assert_eq!(code, 3, "{out}{err}");
        assert!(!err.contains("--keep-stopped"), "{err}");
        assert_eq!(std::fs::read(&board).unwrap(), before);
    }
    let (code, out, err) = kelvin(&dir, &["b", stopped, "--save", "--keep-stopped"], None, None);
    assert_eq!(code, 0, "{out}{err}");
    assert!(std::fs::read_to_string(&board).unwrap().contains("(title \"viaonce\")"), "{out}{err}");
}

#[test]
fn contract_a_held_save_preserves_the_board_and_keeps_a_draft_only_when_requested() {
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

    let before = std::fs::read(&board).unwrap();
    let (code, out, err) = kelvin(&dir, &["b", SHORT, "--save", "--keep-draft", "--json"], None, None);
    assert_eq!(code, 3, "{out}{err}");
    let report = object(&out);
    assert_eq!(report["saved"], false);
    assert_eq!(report["draft_kept"], true);
    assert_eq!(report["dropped_unsaved_edits"], false);
    let (code, _, err) = kelvin(&dir, &["b", TITLE, "--save", "--keep-draft"], None, None);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("earlier session left a draft"), "{err}");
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
