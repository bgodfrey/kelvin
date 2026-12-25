use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitCode, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use kelvin_ax::attach::TOKEN_VAR;
use kelvin_engine::project::backup::sha256_hex;
use serde_json::{Value, json};

use super::host::Host;
use crate::fs_util::{copy_tree, kicad_ref};
use crate::proc_stats::Sampler;

const USAGE: &str = "usage: cargo xtask bench-attach [--board NAME] [--mode review|auto|trusted] [--kelvin BIN] [--steps FILE] [--label TEXT] [--out FILE]
  Runs a fixed sequence of calls through `kelvin mcp --attach` against a kelvin-app benchmark host on a copy of a corpus board.
  Writes a table to stdout and, with --out, the JSON (and FILE.replies.json with every reply text). Tokens are an estimate: 4 bytes a token for text, width x height / 750 for a PNG.";
const STEP_LIMIT: Duration = Duration::from_secs(300);

struct Flags {
    board: String,
    mode: String,
    kelvin: Option<PathBuf>,
    steps: Option<PathBuf>,
    label: String,
    out: Option<PathBuf>,
}

struct Step {
    name: String,
    tool: String,
    args: Value,
}

struct Client {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    next: u64,
}

struct Measured {
    name: String,
    tool: String,
    wall_ms: f64,
    text_bytes: usize,
    text_tokens: usize,
    png_bytes: usize,
    png_tokens: usize,
    is_error: bool,
    text: String,
}

fn flags(args: &[&str]) -> Result<Flags, String> {
    let mut flags = Flags { board: "pic_programmer".into(), mode: "review".into(), kelvin: None, steps: None, label: "run".into(), out: None };
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let mut value = || words.next().map(std::string::ToString::to_string).ok_or_else(|| format!("{word} needs a value"));
        match *word {
            "--board" => flags.board = value()?,
            "--mode" => flags.mode = value()?,
            "--kelvin" => flags.kelvin = Some(std::path::absolute(value()?).map_err(|e| e.to_string())?),
            "--steps" => flags.steps = Some(std::path::absolute(value()?).map_err(|e| e.to_string())?),
            "--label" => flags.label = value()?,
            "--out" => flags.out = Some(std::path::absolute(value()?).map_err(|e| e.to_string())?),
            _ => return Err(USAGE.into()),
        }
    }
    if !matches!(flags.mode.as_str(), "review" | "auto" | "trusted") {
        return Err(format!("--mode is review, auto or trusted, not {}", flags.mode));
    }
    Ok(flags)
}

fn scenario(flags: &Flags) -> Result<Vec<Step>, String> {
    let text = match &flags.steps {
        Some(path) => fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?,
        None => match flags.board.as_str() {
            "pic_programmer" => include_str!("scenarios/pic_programmer.json").to_owned(),
            other => return Err(format!("no built-in scenario for {other}; pass --steps FILE")),
        },
    };
    let rows: Vec<Value> = serde_json::from_str(&text).map_err(|e| format!("the steps are not a JSON list: {e}"))?;
    rows.into_iter()
        .map(|row| match (row["name"].as_str(), row["tool"].as_str()) {
            (Some(name), Some(tool)) => Ok(Step { name: name.into(), tool: tool.into(), args: row.get("args").cloned().unwrap_or_else(|| json!({})) }),
            _ => Err(format!("a step needs name and tool: {row}")),
        })
        .collect()
}

impl Client {
    fn start(kelvin: &Path, run: &Path, port: u16, token: &str) -> Result<Client, String> {
        let log = fs::File::create(run.join("mcp.stderr.log")).map_err(|e| e.to_string())?;
        let mut child = Command::new(kelvin)
            .args(["mcp", "--attach", &port.to_string()])
            .current_dir(run.join("work"))
            .env(TOKEN_VAR, token)
            .env("KELVIN_AGENT_NAME", "Claude")
            .env("KELVIN_AGENT_RUN", format!("bench-{port}"))
            .env("KELVIN_OFFLINE", "1")
            .env_remove("KELVIN_MCP_TOOLS")
            .env_remove("KELVIN_MCP_INSTRUCTIONS")
            .env_remove("KELVIN_ATTACH_PORT")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(log)
            .spawn()
            .map_err(|e| format!("start {}: {e}", kelvin.display()))?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let (send, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Client { child, stdin, lines, next: 1 })
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        writeln!(self.stdin, "{message}").and_then(|_| self.stdin.flush()).map_err(|e| format!("write to kelvin mcp: {e}"))
    }

    fn request(&mut self, method: &str, params: Value) -> Result<(Value, f64), String> {
        let id = self.next;
        self.next += 1;
        let started = Instant::now();
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        loop {
            let left = STEP_LIMIT.checked_sub(started.elapsed()).ok_or_else(|| format!("{method} took over {} s", STEP_LIMIT.as_secs()))?;
            let line = match self.lines.recv_timeout(left) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => return Err(format!("{method} took over {} s", STEP_LIMIT.as_secs())),
                Err(RecvTimeoutError::Disconnected) => return Err("kelvin mcp closed its output".into()),
            };
            let reply: Value = serde_json::from_str(&line).map_err(|e| format!("kelvin mcp sent {line:?}: {e}"))?;
            if reply["id"] == json!(id) {
                return Ok((reply, started.elapsed().as_secs_f64() * 1000.0));
            }
        }
    }
}

fn png_size(base64: &str) -> Option<(u32, u32)> {
    let value = |byte: u8| match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let mut bytes = Vec::with_capacity(24);
    for group in base64.as_bytes().get(..32)?.chunks(4) {
        let n = group.iter().try_fold(0u32, |n, &byte| Some(n << 6 | u32::from(value(byte)?)))?;
        bytes.extend([(n >> 16) as u8, (n >> 8) as u8, n as u8]);
    }
    let word = |at: usize| u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    (&bytes[12..16] == b"IHDR").then(|| (word(16), word(20)))
}

fn measured(step: &Step, reply: &Value, wall_ms: f64) -> Measured {
    let content = reply["result"]["content"].as_array().cloned().unwrap_or_default();
    let mut text = String::new();
    let (mut png_bytes, mut png_tokens) = (0, 0);
    for item in &content {
        match item["type"].as_str() {
            Some("text") => text.push_str(item["text"].as_str().unwrap_or_default()),
            Some("image") => {
                let data = item["data"].as_str().unwrap_or_default();
                png_bytes += data.len() * 3 / 4;
                png_tokens += png_size(data).map_or(0, |(width, height)| (width as usize * height as usize).div_ceil(750));
            }
            _ => {}
        }
    }
    if let Some(error) = reply.get("error") {
        text = error.to_string();
    }
    Measured {
        name: step.name.clone(),
        tool: step.tool.clone(),
        wall_ms,
        text_bytes: text.len(),
        text_tokens: text.len().div_ceil(4),
        png_bytes,
        png_tokens,
        is_error: reply["result"]["isError"] == true || reply.get("error").is_some(),
        text,
    }
}

fn table(rows: &[Measured]) -> String {
    let mut out = String::from("| step | tool | ms | text bytes | text tokens | png bytes | png tokens | error |\n| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |\n");
    for row in rows {
        out.push_str(&format!("| {} | {} | {:.1} | {} | {} | {} | {} | {} |\n", row.name, row.tool, row.wall_ms, row.text_bytes, row.text_tokens, row.png_bytes, row.png_tokens, if row.is_error { "yes" } else { "" }));
    }
    out
}

fn execute(args: &[&str]) -> Result<(), String> {
    let flags = flags(args)?;
    let steps = scenario(&flags)?;
    let kelvin = match &flags.kelvin {
        Some(path) => path.clone(),
        None => std::env::current_exe().map_err(|e| e.to_string())?.with_file_name(format!("kelvin{}", std::env::consts::EXE_SUFFIX)),
    };
    if !kelvin.is_file() {
        return Err(format!("build kelvin and kelvin-app first (cargo build --locked --bin kelvin-app --bin kelvin); no {}", kelvin.display()));
    }
    let source = kicad_ref().join("demos").join(&flags.board);
    let run = std::path::absolute(std::env::temp_dir().join(format!("kelvin-bench-attach-{}-{}", flags.board, std::process::id()))).map_err(|e| e.to_string())?;
    let _ = fs::remove_dir_all(&run);
    for folder in ["work", "seed"] {
        copy_tree(&source, &run.join(folder)).map_err(|e| e.to_string())?;
    }
    fs::write(run.join("job.json"), json!({"family": "app", "name": flags.board, "mode": flags.mode, "expect": {"app": {"kind": {"Change": {}}}}}).to_string()).map_err(|e| e.to_string())?;
    let (host, endpoint) = Host::start(&run, &kelvin)?;
    let mut client = Client::start(&kelvin, &run, endpoint.port.get(), &endpoint.token)?;
    let sampler = Sampler::start(&[host.pid(), client.child.id()]);
    let started = Instant::now();
    let (init, init_ms) = client.request("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "bench-attach", "version": "0"}}))?;
    client.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
    let (listed, list_ms) = client.request("tools/list", json!({}))?;
    let startup = json!({"initialize_ms": init_ms, "tools_list_ms": list_ms, "instructions_bytes": init["result"]["instructions"].as_str().map_or(0, str::len), "tools_list_bytes": listed["result"].to_string().len()});
    let mut rows = Vec::new();
    for step in &steps {
        let (reply, wall_ms) = client.request("tools/call", json!({"name": step.tool, "arguments": step.args}))?;
        rows.push(measured(step, &reply, wall_ms));
    }
    let total_ms = started.elapsed().as_secs_f64() * 1000.0;
    let tree = sampler.finish();
    drop(client.stdin);
    let _ = client.child.wait();
    let stats = host.finish().unwrap_or_else(|e| json!({"error": e}));
    let board = fs::read(run.join("work").join(format!("{}.kicad_pcb", flags.board))).unwrap_or_default();
    let summary = json!({
        "label": flags.label,
        "board": flags.board,
        "mode": flags.mode,
        "debug_build": cfg!(debug_assertions),
        "startup": startup,
        "steps": rows.iter().map(|row| json!({"name": row.name, "tool": row.tool, "wall_ms": row.wall_ms, "text_bytes": row.text_bytes, "text_tokens": row.text_tokens, "png_bytes": row.png_bytes, "png_tokens": row.png_tokens, "is_error": row.is_error})).collect::<Vec<_>>(),
        "total": {"wall_ms": total_ms, "text_bytes": rows.iter().map(|row| row.text_bytes).sum::<usize>(), "tokens": rows.iter().map(|row| row.text_tokens + row.png_tokens).sum::<usize>()},
        "processes": tree.json(),
        "host": stats,
        "saved_board_sha256": sha256_hex(&board),
    });
    println!("{} on {} (mode {}, debug build {})\n{}", flags.label, flags.board, flags.mode, cfg!(debug_assertions), table(&rows));
    println!("total {:.0} ms, {} tokens; peak working set together {:.0} MiB, CPU {:.2} s; host {}; saved board sha256 {}", total_ms, rows.iter().map(|row| row.text_tokens + row.png_tokens).sum::<usize>(), tree.peak_together as f64 / 1_048_576.0, tree.cpu_seconds(), summary["host"], summary["saved_board_sha256"]);
    if let Some(out) = &flags.out {
        fs::write(out, serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?).map_err(|e| format!("write {}: {e}", out.display()))?;
        let replies: Vec<Value> = rows.iter().map(|row| json!({"step": row.name, "text": row.text})).collect();
        fs::write(out.with_extension("replies.json"), serde_json::to_string_pretty(&replies).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    }
    let _ = fs::remove_dir_all(&run);
    Ok(())
}

pub(crate) fn run(args: &[&str]) -> ExitCode {
    match execute(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("bench-attach: {message}");
            ExitCode::FAILURE
        }
    }
}
