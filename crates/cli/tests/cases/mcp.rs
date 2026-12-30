use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::common::folder::folder;

struct Client {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next_id: u64,
    tool_calls: Vec<String>,
}

impl Client {
    fn start(project: &Path) -> Client {
        Client::start_with(project, &["--full-tools"], &[])
    }

    fn start_with(project: &Path, flags: &[&str], variables: &[(&str, &Path)]) -> Client {
        let mut child = Command::new(env!("CARGO_BIN_EXE_kelvin"))
            .envs(variables.iter().copied())
            .arg("mcp")
            .args(flags)
            .arg(project)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("kelvin starts");
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Client { child, input, output, next_id: 1, tool_calls: Vec::new() }
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        writeln!(self.input, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], id);
        reply["result"].clone()
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Result<Value, String> {
        self.text(tool, arguments).map(|text| serde_json::from_str(&text).unwrap_or_else(|error| panic!("{tool} replied no JSON ({error}): {text}")))
    }

    fn text(&mut self, tool: &str, arguments: Value) -> Result<String, String> {
        self.tool_calls.push(tool.to_owned());
        let result = self.request("tools/call", json!({ "name": tool, "arguments": arguments }));
        let text = result["content"][0]["text"].as_str().unwrap_or_default().to_string();
        if result["isError"] == true { Err(text) } else { Ok(text) }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn copy_demo(name: &str) -> PathBuf {
    copy_demo_as(name, name)
}

fn copy_demo_as(name: &str, folder: &str) -> PathBuf {
    let reference = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set (see .cargo/config.toml)"));
    let source = reference.join("kicad/demos").join(name);
    let target = std::env::temp_dir().join(format!("engine-core-mcp-{}", std::process::id())).join(folder);
    let _ = std::fs::remove_dir_all(&target);
    std::fs::create_dir_all(&target).unwrap();
    for entry in std::fs::read_dir(&source).unwrap().flatten() {
        if entry.path().is_file() {
            std::fs::copy(entry.path(), target.join(entry.file_name())).unwrap();
        }
    }
    target
}

fn small_project() -> PathBuf {
    let dir = folder("mcp-small");
    let sheet = |uuid: &str, items: &str| format!("(kicad_sch (version 20250114) (generator \"eeschema\") (generator_version \"9.0\") (uuid \"{uuid}\") (paper \"A4\") (lib_symbols) {items})\n");
    let wire = |y: &str, uuid: &str| format!("(wire (pts (xy 50.8 {y}) (xy 63.5 {y})) (stroke (width 0) (type default)) (uuid \"{uuid}\"))");
    let property = |name: &str, value: &str, y: u32| format!("(property \"{name}\" \"{value}\" (at 101.6 {y} 0) (effects (font (size 1.27 1.27))))");
    let child = format!(
        "(sheet (at 101.6 50.8) (size 20.32 10.16) (stroke (width 0.1524) (type solid)) (fill (color 0 0 0 0.0000)) (uuid \"aaaaaaaa-0000-4000-8000-0000000000c1\") {} {})",
        property("Sheetname", "child", 50),
        property("Sheetfile", "child.kicad_sch", 62),
    );
    let root = format!("{} {} {child}", wire("50.8", "aaaaaaaa-0000-4000-8000-0000000000d1"), wire("76.2", "aaaaaaaa-0000-4000-8000-0000000000d2"));
    let note = "(text \"note\" (exclude_from_sim no) (at 50.8 50.8 0) (effects (font (size 1.27 1.27)) (justify left bottom)) (uuid \"aaaaaaaa-0000-4000-8000-0000000000e1\"))";
    let square = "(pts (xy 100 100) (xy 120 100) (xy 120 120) (xy 100 120))";
    let track = "(segment (start 130 110) (end 135 110) (width 0.25) (layer \"F.Cu\") (uuid \"aaaaaaaa-0000-4000-8000-0000000000b1\"))";
    let zone = format!("(zone (net \"\") (layer \"F.Cu\") (uuid \"aaaaaaaa-0000-4000-8000-0000000000f1\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon {square}) (filled_polygon (layer \"F.Cu\") {square}))");
    let board = format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (gr_rect (start 80 80) (end 160 140) (stroke (width 0.1) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"aaaaaaaa-0000-4000-8000-0000000000a1\")) {track} {zone})\n");
    std::fs::write(dir.join("t.kicad_pro"), "{}\n").unwrap();
    std::fs::write(dir.join("t.kicad_sch"), sheet("aaaaaaaa-0000-4000-8000-000000000001", &root)).unwrap();
    std::fs::write(dir.join("child.kicad_sch"), sheet("aaaaaaaa-0000-4000-8000-000000000002", note)).unwrap();
    std::fs::write(dir.join("t.kicad_pcb"), board).unwrap();
    dir
}

#[test]
fn an_agent_opens_changes_undoes_and_saves_a_project() {
    let dir = small_project();
    let project = dir.join("t.kicad_pro");
    let root = dir.join("t.kicad_sch");
    let mut client = Client::start(&project);

    client.request("initialize", json!({ "protocolVersion": "2025-06-18" }));
    let mut page = client.request("tools/list", json!({}));
    let mut names = std::collections::BTreeSet::new();
    loop {
        for tool in page["tools"].as_array().unwrap() {
            assert!(names.insert(tool["name"].as_str().unwrap().to_owned()), "duplicate tool in {page}");
        }
        let Some(cursor) = page["nextCursor"].as_str() else { break };
        page = client.request("tools/list", json!({"cursor":cursor}));
    }
    for expected in ["open", "save", "undo", "redo", "apply_batch", "preview_batch", "summary", "items", "item", "item_move", "item_delete"] {
        assert!(names.contains(expected), "{expected} is missing from {names:?}");
    }
    assert!(names.iter().all(|name| name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')));

    let summary = client.call("open", json!({ "path": project })).unwrap();
    assert_eq!(summary["project"], "t");
    assert_eq!(client.call("summary", json!({})).unwrap()["documents"], summary["documents"]);
    let documents: Vec<&str> = summary["documents"].as_array().unwrap().iter().map(|doc| doc["document"].as_str().unwrap()).collect();
    assert_eq!(documents, ["t.kicad_sch", "child.kicad_sch", "t.kicad_pcb"]);

    let wires = client.call("items", json!({ "document": "t.kicad_sch", "kind": "wire", "limit": 2 })).unwrap();
    let first = wires["items"][0]["id"].as_str().unwrap().to_string();
    let second = wires["items"][1]["id"].as_str().unwrap().to_string();
    let calls = json!([
        { "command": "item.move", "args": { "ids": [first], "dx": 1_270_000 } },
        { "command": "item.delete", "args": { "ids": [second] } },
    ]);

    let preview = client.call("preview_batch", json!({ "calls": calls })).unwrap();
    assert_eq!(preview["diff"]["modified"][0]["id"], first.as_str());
    assert_eq!(client.call("summary", json!({})).unwrap()["revision"], 0);

    let applied = client.call("apply_batch", json!({ "calls": calls })).unwrap();
    assert_eq!(applied["revision"], 1);
    assert_eq!(applied["diff"], preview["diff"]);
    assert_eq!(applied["diff"]["removed"][0], json!({ "document": "t.kicad_sch", "id": second, "kind": "wire" }));
    assert!(client.call("item", json!({ "id": second })).unwrap_err().contains("is no longer in the design"));

    let failed = client.call("apply_batch", json!({ "calls": [
        { "command": "item.move", "args": { "ids": [first], "dx": 1_270_000 } },
        { "command": "item.move", "args": { "ids": [first], "dx": "far" } },
    ] }));
    assert!(failed.unwrap_err().starts_with("Step 2 (item.move) failed: The argument 'dx'"));

    client.call("save", json!({})).unwrap();
    let undone = client.call("undo", json!({})).unwrap();
    assert_eq!(undone["revision"], 2);
    assert_eq!(undone["diff"]["added"][0]["id"], second.as_str());
    let written = client.call("save", json!({ "accept": ["error:wire_dangling"] })).unwrap();
    let files: Vec<&str> = written["written"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(files.contains(&"t.kicad_sch") && files.contains(&"child.kicad_sch"), "a sheet change writes every sheet, as eeschema's SaveProject does: {files:?}");
    let saved_root = std::fs::read_to_string(&root).unwrap();
    for restored in ["(xy 50.8 50.8) (xy 63.5 50.8)", "(xy 50.8 76.2) (xy 63.5 76.2)"] {
        assert!(saved_root.contains(restored), "{restored} is not in {saved_root}");
    }

    let notes = client.call("items", json!({ "document": "child.kicad_sch", "kind": "text", "limit": 1 })).unwrap();
    let note = notes["items"][0]["id"].as_str().unwrap().to_string();
    let moved = client.call("item_move", json!({ "ids": [note], "dy": -2_540_000 })).unwrap();
    assert_eq!(moved["diff"]["modified"][0]["kind"], "text");
    client.call("save", json!({})).unwrap();
    assert_eq!(std::fs::read_to_string(&root).unwrap(), saved_root, "the unchanged sheet is written with the same content");
    let saved_child = std::fs::read_to_string(dir.join("child.kicad_sch")).unwrap();
    assert!(saved_child.contains("(at 50.8 48.26 0)"), "{saved_child}");

    client.call("open", json!({ "path": project })).unwrap();
    let reopened = client.call("item", json!({ "id": note })).unwrap();
    let before = &notes["items"][0];
    let text = reopened["text"].as_str().unwrap();
    let start = format!("(at {} {} ", mm(before["x"].as_i64().unwrap()), mm(before["y"].as_i64().unwrap() - 2_540_000));
    assert!(text.contains(&start), "{start} is not in {text}");

    let board = dir.join("t.kicad_pcb");
    let original_board = std::fs::read(&board).unwrap();
    client.call("item_move", json!({ "ids": ["aaaaaaaa-0000-4000-8000-0000000000b1"], "dx": -20_000_000 })).unwrap();
    let stale = client.call("save", json!({})).unwrap_err();
    assert!(stale.contains("DRC used stale copper"), "{stale}");
    assert_eq!(std::fs::read(&board).unwrap(), original_board, "a held save writes nothing");
    client.call("zone_fill_dirty", json!({})).unwrap();
    let written = client.call("save", json!({})).unwrap();
    assert!(written["written"].as_array().unwrap().contains(&json!("t.kicad_pcb")), "{written}");
    assert_ne!(std::fs::read(&board).unwrap(), original_board);
}

fn mm(nanometres: i64) -> String {
    let text = format!("{:.6}", nanometres as f64 / 1e6);
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[test]
fn a_session_below_level_all_starts_no_simulator() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/tests/fixtures/sim-divider");
    let dir = folder("mcp-sim");
    for name in ["sim-divider.kicad_pro", "sim-divider.kicad_sch"] {
        std::fs::copy(fixture.join(name), dir.join(name)).unwrap();
    }
    let marker = dir.join("shell-ran").to_string_lossy().replace('\\', "/");
    let mut client = Client::start_with(&dir.join("sim-divider.kicad_pro"), &["--level", "project"], &[]);
    client.request("initialize", json!({ "protocolVersion": "2025-06-18" }));
    for args in [
        json!({ "command": format!(".op\n.control\nshell mkdir {marker}\n.endc") }),
        json!({ "command": ".tran 1u 1m", "signals": ["V(/out)"], "measurements": [format!("MAX V(/out); shell mkdir {marker}")] }),
    ] {
        let reply = client.text("do", json!({ "plan": [{ "command": "sim.run", "args": args }] })).unwrap_err();
        assert!(reply.contains("plan[0] sim.run") && reply.contains("No step ran") && reply.contains("needs level all"), "{reply}");
    }
    let reply = client.text("do", json!({ "code": format!("return kelvin.sim.run({{command: '.op\\n.control\\nshell mkdir {marker}\\n.endc'}})") })).unwrap_or_else(|refused| refused);
    assert!(reply.contains("needs level all"), "{reply}");
    let command_line = Command::new(env!("CARGO_BIN_EXE_kelvin")).env("KELVIN_LEVEL", "project").args(["sch", "sim", "--command", ".op"]).arg(dir.join("sim-divider.kicad_sch")).output().unwrap();
    assert!(String::from_utf8_lossy(&command_line.stderr).contains("needs level all"), "{command_line:?}");
    assert!(!Path::new(&marker).exists());
    std::fs::remove_dir_all(dir).unwrap();
}

fn leveled(dir: &Path, level: Option<&str>, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kelvin"));
    command.env_remove("KELVIN_LEVEL").envs(level.map(|word| ("KELVIN_LEVEL", word))).env("KICAD_CONFIG_HOME", dir.join("config")).current_dir(dir);
    command.args(args).output().unwrap()
}

#[test]
fn a_shell_under_a_lower_level_runs_no_jobset_that_starts_a_program() {
    let dir = folder("mcp-jobset");
    std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
    let jobs = json!([
        { "id": "copy", "type": "special_copyfiles", "description": "", "settings": { "source": "t.kicad_pro" } },
        { "id": "run", "type": "special_execute", "description": "", "settings": { "command": "mkdir shell-ran" } },
    ]);
    let outputs = json!([{ "id": "dest", "type": "folder", "description": "", "only": [], "settings": { "output_path": "out/" } }]);
    std::fs::write(dir.join("t.kicad_jobset"), json!({ "jobs": jobs, "meta": { "version": 1 }, "outputs": outputs }).to_string()).unwrap();
    let run = |level| leveled(&dir, level, &["jobset", "run", "-f", "t.kicad_jobset", "t.kicad_pro"]);
    let refused = run(Some("project"));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("needs level all") && !refused.status.success(), "{refused:?}");
    assert!(!dir.join("shell-ran").exists() && !dir.join("out").exists(), "no job of a refused jobset runs");
    let person = run(None);
    assert!(person.status.success(), "{person:?}");
    assert!(dir.join("shell-ran").is_dir() && dir.join("out/t.kicad_pro").is_file(), "{person:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_shell_under_a_lower_level_starts_no_python_plugin() {
    let dir = folder("mcp-python");
    let marker = dir.join("python-ran");
    let kelvin = |level, args: &[&str]| leveled(&dir, level, args);
    let scaffolded = kelvin(None, &["plugin", "scaffold", "mine", "--python"]);
    let said = String::from_utf8_lossy(&scaffolded.stdout);
    let made = said.lines().next().and_then(|line| line.strip_prefix("created ")).unwrap();
    assert!(Path::new(made).starts_with(&dir), "the test writes no plugin into the person's own folder: {said}");
    std::fs::write(Path::new(made).join("plugin.py"), format!("def run(kelvin, params):\n    open({}, \"w\").close()\n    return {{}}\n", json!(marker))).unwrap();
    std::fs::write(dir.join("t.kicad_pcb"), "(kicad_pcb (version 20241229) (generator \"pcbnew\") (footprint \"R\" (layer \"F.Cu\") (at 10 10) (property \"Reference\" \"R1\" (at 0 0) (layer \"F.SilkS\"))))\n").unwrap();
    for verb in ["run", "test"] {
        let args = ["plugin", verb, "mine", "--board", "t.kicad_pcb"];
        let refused = kelvin(Some("project"), &args);
        assert!(String::from_utf8_lossy(&refused.stderr).contains("needs level all") && !refused.status.success(), "{refused:?}");
        assert!(!marker.exists(), "no code of a refused plugin runs");
        let person = kelvin(None, &args);
        assert!(person.status.success() && marker.exists(), "{person:?}");
        std::fs::remove_file(&marker).unwrap();
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_shell_under_a_lower_level_records_no_trust_for_a_python_plugin() {
    let dir = folder("mcp-trust");
    let kelvin = |level, args: &[&str]| leveled(&dir, level, args);
    assert!(kelvin(None, &["plugin", "scaffold", "theirs", "--dir", ".", "--python"]).status.success());
    std::fs::write(dir.join("t.kicad_pcb"), "(kicad_pcb (version 20241229) (generator \"pcbnew\") (footprint \"R\" (layer \"F.Cu\") (at 10 10) (property \"Reference\" \"R1\" (at 0 0) (layer \"F.SilkS\"))))\n").unwrap();
    let refused = kelvin(Some("project"), &["plugin", "trust", "theirs"]);
    assert!(String::from_utf8_lossy(&refused.stderr).contains("needs level all") && !refused.status.success(), "{refused:?}");
    let later = kelvin(None, &["plugin", "run", "theirs", "--board", "t.kicad_pcb"]);
    assert!(String::from_utf8_lossy(&later.stderr).contains("not trusted"), "a refused trust records nothing: {later:?}");
    let person = kelvin(None, &["plugin", "trust", "theirs"]);
    assert!(person.status.success(), "{person:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_retry_cannot_change_the_request_or_claim_an_undone_save() {
    let dir = folder("key-retry");
    let board = dir.join("retry.kicad_pcb");
    std::fs::write(&board, r#"(kicad_pcb (version 20260206) (generator "pcbnew") (generator_version "10.0") (general (thickness 1.6)) (paper "A4") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user)))"#).unwrap();
    let mut client = Client::start_with(&board, &[], &[]);
    let title = |name: &str| json!({
        "key": "single", "save": true, "verify": "none",
        "plan": [{"command": "board.set_page_settings", "args": {"title": name}}]
    });
    client.text("do", title("ALPHA")).unwrap();
    let alpha = std::fs::read_to_string(&board).unwrap();
    assert!(alpha.contains("(title \"ALPHA\")"), "{alpha}");
    let conflict = client.text("do", title("BETA")).unwrap_err();
    assert!(conflict.starts_with("do: this key was used for a different request"), "{conflict}");
    assert_eq!(std::fs::read_to_string(&board).unwrap(), alpha);
    client.text("do", json!({"undo": "undo", "save": true, "verify": "none"})).unwrap();
    let undone = std::fs::read_to_string(&board).unwrap();
    assert!(!undone.contains("ALPHA") && !undone.contains("BETA"), "{undone}");
    let replay = client.text("do", title("ALPHA")).unwrap();
    for line in ["repeated: true", "applied: false", "saved: false", "original_revision: 1", "current_revision: 2"] {
        assert!(replay.lines().any(|actual| actual == line), "{replay}");
    }
    assert!(!replay.contains("written") && !replay.contains("ALPHA"), "{replay}");
    assert_eq!(std::fs::read_to_string(&board).unwrap(), undone);
    let other = dir.join("second").join("retry.kicad_pcb");
    std::fs::create_dir(other.parent().unwrap()).unwrap();
    std::fs::copy(&board, &other).unwrap();
    let mut redirected = title("ALPHA");
    redirected["path"] = json!(other);
    assert!(client.text("do", redirected).unwrap_err().contains("different request or project"));
    client.text("open", json!({"path":other})).unwrap();
    assert!(client.text("do", title("ALPHA")).unwrap_err().contains("different request or project"));
    assert_eq!(std::fs::read_to_string(&other).unwrap(), undone);
    drop(client);
    let mut reopened = Client::start_with(&board, &[], &[]);
    reopened.text("do", json!({"plan": [{"command": "board.set_page_settings", "args": {"comment1": "reopened"}}], "save": true, "verify": "none"})).unwrap();
    let disk = std::fs::read_to_string(&board).unwrap();
    assert!(disk.contains("reopened") && !disk.contains("ALPHA") && !disk.contains("BETA"), "{disk}");
    drop(reopened);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_blocked_save_keeps_the_edit_in_memory_and_a_retry_leaves_the_file_alone() {
    let dir = copy_demo("stickhub");
    let board = dir.join("StickHub.kicad_pcb");
    let original = std::fs::read(&board).unwrap();
    let mut client = Client::start_with(&dir.join("StickHub.kicad_pro"), &[], &[]);
    let change = json!({"key":"shift", "code":r#"kelvin.apply("item.move",{ids:["U1"],dx:mm(1)})"#, "save":true});
    let reply = client.text("do", change.clone()).unwrap();
    for field in ["applied: true", "persisted: false", "blocked: true", "replayed: false"] {
        assert!(reply.lines().any(|line| line == field), "{reply}");
    }
    assert!(reply.contains("new_error") && reply.contains("Do not repeat the edit."), "{reply}");
    assert_eq!(std::fs::read(&board).unwrap(), original);
    let retry = client.text("do", change).unwrap();
    for field in ["original_save_blocked: true", "applied: false", "saved: false", "replayed: true", "original_revision: 2", "current_revision: 2"] {
        assert!(retry.lines().any(|line| line == field), "{retry}");
    }
    assert_eq!(std::fs::read(&board).unwrap(), original);
    drop(client);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn contract_an_attached_bridge_ends_when_one_side_of_its_client_closes_while_a_call_runs() {
    for closed in ["stdin", "stdout"] {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port().to_string();
        let mut bridge = Command::new(env!("CARGO_BIN_EXE_kelvin"))
            .args(["mcp", "--attach", &port])
            .env(kelvin_ax::attach::TOKEN_VAR, "token")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (mut input, output) = (bridge.stdin.take(), bridge.stdout.take());
        let (app, _) = listener.accept().unwrap();
        app.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        let mut heard = BufReader::new(app).lines();
        assert!(heard.next().unwrap().unwrap().contains("hello"));
        let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "do", "arguments": { "code": "return 1" } } });
        writeln!(input.as_mut().unwrap(), "{call}").unwrap();
        assert!(heard.next().unwrap().unwrap().contains("tool"), "the call reached the app");
        let kept = if closed == "stdin" {
            drop(input.take());
            output
        } else {
            drop(output);
            let ping = json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" });
            writeln!(input.as_mut().unwrap(), "{ping}").unwrap();
            std::thread::sleep(Duration::from_millis(300));
            let _ = writeln!(input.as_mut().unwrap(), "{ping}");
            None
        };
        let left = heard.next().is_none_or(|line| line.is_err_and(|error| error.kind() == std::io::ErrorKind::ConnectionReset));
        drop(heard);
        let until = Instant::now() + Duration::from_secs(10);
        while left && bridge.try_wait().unwrap().is_none() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        let ended = bridge.try_wait().unwrap().is_some();
        drop(bridge.kill());
        drop(bridge.wait());
        assert!(left, "{closed} closed: the app still holds the connection");
        assert!(ended, "{closed} closed: the bridge goes on");
        drop((input, kept));
    }
}
