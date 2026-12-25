use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

#[path = "common/folder.rs"]
mod folder;

use folder::folder;

const BOARD: &str = r#"(kicad_pcb (version 20260206) (generator "pcbnew") (generator_version "10.0") (general (thickness 1.6)) (paper "A4") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user)))"#;

struct Client {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Client {
    fn start(project: &Path, level: &str) -> Client {
        let mut child = Command::new(env!("CARGO_BIN_EXE_kelvin"))
            .env_remove("KELVIN_LEVEL")
            .args(["mcp", "--level", level])
            .arg(project)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("kelvin starts");
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Client { child, input, output }
    }

    fn act(&mut self, arguments: Value) -> (bool, String) {
        writeln!(self.input, "{}", json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "do", "arguments": arguments } })).unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        (reply["result"]["isError"] != true, reply["result"]["content"][0]["text"].as_str().unwrap_or_default().to_owned())
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Err(error) = self.child.kill().and_then(|()| self.child.wait().map(drop)) {
            eprintln!("{error}");
        }
    }
}

fn project(name: &str) -> PathBuf {
    let dir = folder(&format!("job-run-{name}"));
    std::fs::write(dir.join("t.kicad_pcb"), BOARD).unwrap();
    std::fs::write(dir.join("t.kicad_pro"), "{}\n").unwrap();
    dir
}

fn dsn(path: &str) -> Value {
    json!({ "plan": [{ "command": "board.export_specctra_dsn", "args": { "path": path } }] })
}

#[test]
fn contract_a_dsn_plan_step_writes_the_named_file_once_inside_the_project() {
    let dir = project("dsn");
    let mut client = Client::start(&dir.join("t.kicad_pro"), "project");
    let mut look = dsn("out/t.dsn");
    look["preview"] = json!(true);
    let (_, looked) = client.act(look);
    assert!(!dir.join("out").exists() && looked.contains("applying this writes a new file that undo does not remove"), "{looked}");
    let (ok, made) = client.act(dsn("out/t.dsn"));
    assert!(ok && made.contains("files_written") && !made.contains("truncated"), "{made}");
    assert!(made.contains("undo does not take back the files of step 1 (board.export_specctra_dsn)"), "{made}");
    let first = std::fs::read_to_string(dir.join("out/t.dsn")).unwrap();
    assert!(first.starts_with("(pcb ") && first.trim_end().ends_with(')'), "{first}");
    let (_, again) = client.act(dsn("out/t.dsn"));
    assert!(again.contains("never replaced"), "{again}");
    assert_eq!(std::fs::read_to_string(dir.join("out/t.dsn")).unwrap(), first);
    for path in ["../t.dsn", "t.kicad_pro"] {
        let (_, refused) = client.act(dsn(path));
        assert!(refused.contains("inside the project folder"), "{path}: {refused}");
    }
    assert_eq!(std::fs::read_to_string(dir.join("t.kicad_pro")).unwrap(), "{}\n");
    drop(client);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn contract_a_refused_dsn_step_stops_the_plan_before_its_first_edit() {
    let dir = project("dsn-first");
    for (level, path) in [("design", "t.dsn"), ("project", "../t.dsn"), ("project", "t.kicad_pro")] {
        let mut client = Client::start(&dir.join("t.kicad_pro"), level);
        let title = json!({ "command": "board.set_page_settings", "args": { "title": "changed" } });
        let mut plan = dsn(path);
        plan["plan"].as_array_mut().unwrap().insert(0, title);
        let (_, refused) = client.act(plan);
        assert!(refused.to_lowercase().contains("no step ran"), "{level} {path}: {refused}");
        let (_, read) = client.act(json!({ "code": "return 'title=' + (kelvin.query('setup', {page: 'title_block'}).title || 'none');" }));
        assert!(read.contains("title=none"), "{level} {path}: {read}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn contract_a_dsn_step_whose_write_fails_says_that_files_may_have_changed() {
    let dir = project("dsn-failed");
    let mut client = Client::start(&dir.join("t.kicad_pro"), "project");
    let (_, failed) = client.act(dsn(&format!("new/{}.dsn", "a".repeat(300))));
    assert!(failed.contains("may_have_changed") && failed.contains("failed and may have left files"), "{failed}");
    drop(client);
    std::fs::remove_dir_all(dir).unwrap();
}

fn export() -> Value {
    json!({ "plan": [{ "command": "job.run", "args": { "argv": ["pcb", "export", "ipcd356", "-o", "out/t.d356", "t.kicad_pcb"] } }] })
}

#[test]
fn contract_one_call_edits_saves_and_exports_and_a_refused_export_leaves_the_edit_unmade() {
    let dir = project("after-save");
    let mut client = Client::start(&dir.join("t.kicad_pro"), "project");
    let call = |title: &str| {
        let mut args = export();
        args["code"] = json!(format!("kelvin.apply('board.set_page_settings', {{title: '{title}'}})"));
        args["save"] = json!(true);
        args
    };
    let (ok, made) = client.act(call("first"));
    assert!(ok && made.contains("persisted: true") && made.contains("exports"), "{made}");
    assert!(dir.join("out/t.d356").is_file(), "{made}");
    let saved = std::fs::read(dir.join("t.kicad_pcb")).unwrap();
    assert!(String::from_utf8_lossy(&saved).contains("first"), "{made}");
    let (ok, refused) = client.act(call("second"));
    assert!(!ok && refused.contains("already exists"), "{refused}");
    assert_eq!(std::fs::read(dir.join("t.kicad_pcb")).unwrap(), saved);
    let (ok, later) = client.act(json!({ "save": true }));
    assert!(ok, "{later}");
    assert_eq!(std::fs::read(dir.join("t.kicad_pcb")).unwrap(), saved, "{later}");
    drop(client);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn contract_an_mcp_agent_below_level_project_exports_nothing() {
    let dir = project("level");
    let mut client = Client::start(&dir.join("t.kicad_pro"), "design");
    let (_, refused) = client.act(export());
    assert!(refused.contains("needs level project"), "{refused}");
    assert!(!dir.join("out").exists());
    drop(client);
    std::fs::remove_dir_all(dir).unwrap();
}
