use std::fs::{self, File};
use std::io::Write;
use std::net::TcpStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use kelvin_ax::attach::TOKEN_VAR;
use serde_json::{Value, json};

use crate::fs_util::{copy_tree, kicad_ref};

fn request(run: &Path, server: &Value, token: &str, code: &str, save: bool) -> Value {
    let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "do", "arguments": {"code": code, "save": save, "verify": "none", "wait": 60}}});
    let output = run.join("reply.json");
    let mut cli = Command::new(server["command"].as_str().unwrap());
    let mut cli = cli.args(server["args"].as_array().unwrap().iter().map(|arg| arg.as_str().unwrap()))
        .env(TOKEN_VAR, token)
        .env_remove("KELVIN_MCP_TOOLS")
        .current_dir(run.join("work"))
        .stdin(Stdio::piped())
        .stdout(File::create(&output).unwrap())
        .spawn()
        .unwrap();
    let mut input = cli.stdin.take().unwrap();
    writeln!(input, "{call}").unwrap();
    let started = Instant::now();
    while !fs::read(&output).unwrap().ends_with(b"\n") {
        if started.elapsed() > Duration::from_secs(90) {
            let _ = cli.kill();
            panic!("no reply in 90 s");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(input);
    assert!(cli.wait().unwrap().success());
    let reply: Value = serde_json::from_slice(&fs::read(output).unwrap()).unwrap();
    assert_eq!(reply["id"], 1, "{reply}");
    reply["result"].clone()
}

#[test]
#[ignore = "needs kelvin and kelvin-app beside xtask, and the KiCad demos"]
fn attached_app_jobs_reject_review_edits_and_save_accepted_changes_only_in_work() {
    let bin = std::env::current_exe().unwrap();
    let cli = bin.parent().unwrap().parent().unwrap().join(format!("kelvin{}", std::env::consts::EXE_SUFFIX));
    let source = kicad_ref().join("demos/pic_programmer");
    let original = fs::read(source.join("pic_programmer.kicad_pcb")).unwrap();
    let u1_x = |path: &Path| crate::bench_ax::board::parse_pcb(path).unwrap().parts.into_iter().find(|part| part.reference == "U1").unwrap().x;
    let run = std::env::temp_dir().join(format!("kelvin-bench-attach-{}", std::process::id()));
    for kind in ["Review", "Change"] {
        let run = run.join(kind);
        let _ = fs::remove_dir_all(&run);
        for folder in ["work", "seed"] {
            copy_tree(&source, &run.join(folder)).unwrap();
        }
        let job = json!({"family":"app","name":"pic_programmer","expect":{"app":{"kind":{(kind):{}}}}});
        fs::write(run.join("job.json"), job.to_string()).unwrap();
        let (host, launch) = super::launch(&run, Some(&cli), "unused", 1.0).unwrap();
        let config: Value = serde_json::from_slice(&fs::read(run.join("mcp.json")).unwrap()).unwrap();
        let server = &config["mcpServers"]["kelvin"];
        assert_eq!(server["args"][1], "--attach");
        let port = server["args"][2].as_str().unwrap().parse::<u16>().unwrap();
        let token = launch.get_envs().find(|(key, _)| *key == TOKEN_VAR).unwrap().1.unwrap().to_str().unwrap();
        let board = run.join("work/pic_programmer.kicad_pcb");
        let call = |code, save| request(&run, server, token, code, save);
        let read = call("return kelvin.footprint('U1').reference", false);
        assert!(read["content"][0]["text"].as_str().unwrap().contains("U1"), "{read}");
        let outside = call("return kelvin.export.fab({house:'jlcpcb',folder:'../outside'})", false);
        assert_eq!(outside["isError"], true, "{outside}");
        assert!(!run.join("outside").exists());
        let moved = call("const p = kelvin.footprint('U1'); kelvin.apply('item.move', {ids:[p.id], dx:mm(1)}); return p.reference", true);
        let stats = host.finish().unwrap();
        assert_eq!(stats["proposals"], 1, "{stats} {moved}");
        if kind == "Review" {
            assert_eq!(moved["isError"], true, "{moved}");
            assert!(moved["content"][0]["text"].as_str().unwrap().contains("rejected the proposal"), "{moved}");
            assert!(fs::read(&board).unwrap() == original);
        } else {
            assert_ne!(moved["isError"], true, "{moved}");
            let dx = u1_x(&board) - u1_x(&run.join("seed/pic_programmer.kicad_pcb"));
            assert!((dx - 1.0).abs() < 1e-6, "U1 moved {dx} mm: {moved}");
        }
        assert!(fs::read(run.join("seed/pic_programmer.kicad_pcb")).unwrap() == original);
        assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
        fs::remove_dir_all(run).unwrap();
    }
    fs::remove_dir(run).unwrap();
}
