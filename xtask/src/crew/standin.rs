use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

struct Server {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    calls: u64,
}

impl Server {
    fn start(command: &str, args: &[String], env: &Value) -> Result<Server, String> {
        let mut command = Command::new(command);
        command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
        for (key, value) in env.as_object().into_iter().flatten() {
            command.env(key, value.as_str().unwrap_or_default());
        }
        let mut child = command.spawn().map_err(|error| error.to_string())?;
        let input = child.stdin.take().ok_or("no stdin")?;
        let output = BufReader::new(child.stdout.take().ok_or("no stdout")?);
        let mut server = Server { child, input, output, calls: 0 };
        server.request("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "stand-in", "version": "1"}}))?;
        Ok(server)
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.calls += 1;
        let id = self.calls;
        writeln!(self.input, "{}", json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).map_err(|error| error.to_string())?;
        loop {
            let mut line = String::new();
            if self.output.read_line(&mut line).map_err(|error| error.to_string())? == 0 {
                return Err("the server closed".to_owned());
            }
            let reply: Value = serde_json::from_str(&line).map_err(|error| error.to_string())?;
            if reply["id"] == id {
                return Ok(reply);
            }
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<(bool, String), String> {
        let reply = self.request("tools/call", json!({"name": tool, "arguments": args}))?;
        let text = reply["result"]["content"][0]["text"].as_str().map_or_else(|| reply["error"].to_string(), str::to_owned);
        Ok((reply["result"]["isError"] != true && reply.get("error").is_none(), text))
    }
}

struct Agent {
    root: PathBuf,
    name: String,
    server: Server,
    mcp: (String, Vec<String>, Value),
    asked: BTreeSet<u64>,
}

fn note(root: &Path, file: &str, line: &str) {
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(root.join(file)) {
        file.write_all(format!("{line}\n").as_bytes()).expect("record the crew observation");
    }
}

fn pid_file(root: &Path, pid: u32, role: &str) -> Result<(), String> {
    std::fs::write(root.join("pids").join(pid.to_string()), role).map_err(|error| error.to_string())
}

fn changes(root: &Path) -> usize {
    let crews = std::fs::read_dir(root.join("work").join("crews"));
    let read_marks = |line: &&str| !line.contains("\"events\":[{\"read\"") || line.matches("\":{").count() > 2;
    crews.into_iter().flatten().flatten().map(|entry| std::fs::read_to_string(entry.path().join("journal")).map_or(0, |text| text.lines().filter(read_marks).count())).sum()
}

fn questions(text: &str, found: &mut BTreeSet<u64>) {
    for line in text.lines() {
        if let Some(number) = line.strip_prefix('m').and_then(|rest| rest.split_once(" from ")).filter(|(_, rest)| rest.contains("(asks)")).and_then(|(number, _)| number.parse().ok()) {
            found.insert(number);
        }
        if let Some(news) = line.strip_prefix("crew: ").and_then(|news| serde_json::from_str::<Value>(news).ok()) {
            asked_in(&news, found);
        } else if let Ok(reply) = serde_json::from_str::<Value>(line) {
            asked_in(&reply, found);
        }
    }
}

fn asked_in(reply: &Value, found: &mut BTreeSet<u64>) {
    for message in reply["new"].as_array().into_iter().flatten() {
        if message["asks"] == true && let Some(number) = message["number"].as_u64() {
            found.insert(number);
        }
    }
}

impl Agent {
    fn call(&mut self, tool: &str, args: Value) -> Result<(bool, String), String> {
        let (ok, text) = self.server.call(tool, args)?;
        questions(&text, &mut self.asked);
        note(&self.root, "calls.log", &format!("{} {tool} {ok} {}", self.name, text.replace('\n', " ")));
        Ok((ok, text))
    }

    fn refused(&mut self, step: &Value) -> Result<(), String> {
        let before = changes(&self.root);
        let (tool, args, expect) = (step["tool"].as_str().unwrap_or("crew"), step["args"].clone(), step["expect"].as_str().unwrap_or_default());
        let (ok, text) = match step["as"].as_str() {
            Some(name) => {
                let crewed = self.mcp.1.iter().position(|word| word == "--crew").ok_or("no --crew")?;
                let mut words: Vec<String> = ["mcp", "--level", "read"].into_iter().map(str::to_owned).chain(self.mcp.1[crewed..].iter().cloned()).collect();
                for (flag, value) in [("--as", name.to_owned()), ("--attempt", step["attempt"].to_string())] {
                    if let Some(at) = words.iter().position(|word| word == flag) {
                        words[at + 1] = value;
                    }
                }
                let mut other = Server::start(&self.mcp.0, &words, &self.mcp.2)?;
                let reply = other.call(tool, args)?;
                let _ = other.child.kill();
                let _ = other.child.wait();
                reply
            }
            None => self.server.call(tool, args)?,
        };
        let after = changes(&self.root);
        let held = !ok && text.contains(expect) && before == after;
        note(&self.root, "refused.log", &format!("{held} {expect} {before}>{after} {}", text.replace('\n', " ")));
        Ok(())
    }

    fn run(&mut self, step: &Value) -> Result<Option<String>, String> {
        if let Some(args) = step.get("crew") {
            let (ok, text) = self.call("crew", args.clone())?;
            if !ok {
                note(&self.root, "errors.log", &format!("{} {text}", self.name));
            }
        } else if let Some(text) = step["edit"].as_str() {
            let at = 105 + text.bytes().map(u64::from).sum::<u64>() % 10;
            let code = format!("kelvin.add({{kind:\"text\",text:\"{text}\",x:{at},y:{at},layer:\"F.SilkS\"}}); return 1");
            let (ok, reply) = self.call("do", json!({"code": code, "save": true, "why": format!("Added {text}")}))?;
            if !ok {
                note(&self.root, "errors.log", &format!("{} edit {reply}", self.name));
            }
        } else if let Some(code) = step["do"].as_str() {
            let (ok, reply) = self.call("do", json!({"code": code, "save": true, "why": "Mended the board"}))?;
            if !ok {
                note(&self.root, "errors.log", &format!("{} do {reply}", self.name));
            }
        } else if step["setup"].is_object() {
            let (ok, reply) = self.call("do", json!({"setup": step["setup"], "save": true, "why": "Set the rules"}))?;
            if !ok || !reply.contains("persisted: true") {
                note(&self.root, "errors.log", &format!("{} setup {reply}", self.name));
            }
        } else if let Some(on) = step.get("wait") {
            let (ok, text) = self.call("crew", json!({"wait": on}))?;
            if !ok {
                note(&self.root, "errors.log", &format!("{} {text}", self.name));
            } else if text.contains("Read the new message") {
                return self.run(step);
            } else if text.contains("Still working") {
                return Ok(Some("Waiting.".to_owned()));
            }
        } else if step.get("answer").is_some() {
            let limit = Instant::now() + Duration::from_secs(20);
            while self.asked.is_empty() && Instant::now() < limit {
                std::thread::sleep(Duration::from_millis(100));
                self.call("crew", json!({"see": "crew"}))?;
            }
            for number in std::mem::take(&mut self.asked) {
                self.call("crew", json!({"answer": [{"to": number, "text": step["answer"]}]}))?;
            }
        } else if let Some(step) = step.get("refused") {
            self.refused(step)?;
        } else if let Some(times) = step["flood"].as_u64() {
            for count in 0..times {
                let (ok, _) = self.call("crew", json!({"say": [{"to": "lead", "text": format!("flood {count}")}]}))?;
                note(&self.root, "flood.log", if ok { "sent" } else { "refused" });
            }
        } else if let Some(pause) = step["sleep"].as_u64() {
            std::thread::sleep(Duration::from_millis(pause));
        } else if step.get("hang").is_some() {
            std::thread::sleep(Duration::from_secs(600));
        }
        Ok(None)
    }
}

fn say(value: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{value}");
    let _ = out.flush();
}

fn counted(root: &Path) -> Result<(), String> {
    let running = root.join("running");
    std::fs::write(running.join(std::process::id().to_string()), "").map_err(|error| error.to_string())?;
    let listed: Vec<u32> = std::fs::read_dir(&running).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().to_str()?.parse().ok()).collect();
    let alive = super::processes(&listed).len();
    note(root, "peak.log", &alive.to_string());
    Ok(())
}

fn play(root: PathBuf, args: &[String]) -> Result<(), String> {
    let config = args.iter().position(|word| word == "--mcp-config").and_then(|at| args.get(at + 1)).ok_or("no --mcp-config")?;
    let config: Value = serde_json::from_str(config).map_err(|error| error.to_string())?;
    let server = &config["mcpServers"]["kelvin"];
    let words: Vec<String> = server["args"].as_array().into_iter().flatten().filter_map(|word| word.as_str().map(str::to_owned)).collect();
    let name = words.iter().position(|word| word == "--as").and_then(|at| words.get(at + 1)).ok_or("no --as")?.clone();
    let mut first = String::new();
    std::io::stdin().lock().read_line(&mut first).map_err(|error| error.to_string())?;
    let prompt: Value = serde_json::from_str(&first).map_err(|error| error.to_string())?;
    let prompt = prompt["message"]["content"].as_str().unwrap_or_default().to_owned();
    say(json!({"type": "system", "subtype": "init", "session_id": format!("s-{name}")}));
    note(&root, &format!("prompts-{name}.log"), &format!("----\n{prompt}"));
    pid_file(&root, std::process::id(), "agent")?;
    counted(&root)?;
    let command = server["command"].as_str().ok_or("no command")?.to_owned();
    let env = server["env"].clone();
    let server = Server::start(&command, &words, &env)?;
    pid_file(&root, server.child.id(), "server")?;
    let mut agent = Agent { root: root.clone(), name: name.clone(), server, mcp: (command, words, env), asked: BTreeSet::new() };
    questions(&prompt, &mut agent.asked);
    let script: Value = serde_json::from_slice(&std::fs::read(root.join("scripts").join(format!("{name}.json"))).map_err(|error| format!("{name}: {error}"))?).map_err(|error| error.to_string())?;
    let place = root.join("state").join(&name);
    let resumed = args.iter().any(|word| word == "--resume");
    let mut at = if resumed {
        match std::fs::read_to_string(&place) {
            Ok(text) => text.parse::<usize>().map_err(|error| format!("{name} checkpoint: {error}"))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
            Err(error) => return Err(error.to_string()),
        }
    } else { 0 };
    let mut ending = "Done.".to_owned();
    while let Some(step) = script.get(at) {
        if let Some(text) = step["end"].as_str() {
            ending = text.to_owned();
            break;
        }
        if let Some(text) = step["turn"].as_str() {
            ending = text.to_owned();
            kelvin_engine::atomic_file::write_text(&place, &(at + 1).to_string()).map_err(|error| error.to_string())?;
            break;
        }
        if let Some(early) = agent.run(step)? {
            ending = early;
            break;
        }
        at += 1;
        kelvin_engine::atomic_file::write_text(&place, &at.to_string()).map_err(|error| error.to_string())?;
    }
    say(json!({"type": "result", "subtype": "success", "result": ending, "usage": {"input_tokens": 100, "output_tokens": 20}}));
    let mut rest = String::new();
    while std::io::stdin().lock().read_line(&mut rest).is_ok_and(|read| read > 0) {
        rest.clear();
    }
    let _ = agent.server.child.kill();
    let _ = agent.server.child.wait();
    let _ = std::fs::remove_file(root.join("running").join(std::process::id().to_string()));
    Ok(())
}

pub(crate) fn main(root: PathBuf, args: &[String]) -> ExitCode {
    match play(root, args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("stand-in: {error}");
            ExitCode::FAILURE
        }
    }
}
