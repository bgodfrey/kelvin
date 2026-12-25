use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::fs_util::copy_tree;
use crate::bench_agent::arms::{ArmSpec, Host, Instructions, McpServer};

pub const MODEL: &str = "claude-sonnet-5-5";
pub(crate) const DEFAULT_BUDGET_USD: f64 = 6.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Arm {
    Kelvin,
    Kicad,
}

impl Arm {
    pub fn parse(word: &str) -> Result<Arm, String> {
        match word {
            "kelvin" => Ok(Arm::Kelvin),
            "kicad" => Ok(Arm::Kicad),
            other => Err(format!("arm {other:?} is not kelvin or kicad")),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Arm::Kelvin => "kelvin",
            Arm::Kicad => "kicad",
        }
    }

    pub fn tools_note(self) -> String {
        crate::bench_agent::arms::by_name(self.name()).expect("the bench-ax arms are in the arm list").note
    }
}

pub fn mcp_tools() -> &'static str {
    if std::env::var("KELVIN_MCP_TOOLS").is_ok_and(|word| word == "legacy") { "legacy" } else { "default" }
}

fn install_kelvin(client: &Path, kelvin: &Path) -> Result<Value, String> {
    let claude = client.join(".claude");
    fs::create_dir_all(&claude).map_err(|e| e.to_string())?;
    let done = Command::new(kelvin).args(["ax", "setup", "--install", "claude-code"]).env("CLAUDE_CONFIG_DIR", &claude).output().map_err(|e| format!("run {}: {e}", kelvin.display()))?;
    if !done.status.success() {
        return Err(format!("kelvin ax setup failed: {}{}", String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr)));
    }
    let written = claude.join(".claude.json");
    let text = fs::read_to_string(&written).map_err(|e| format!("read {}: {e}", written.display()))?;
    let registered: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", written.display()))?;
    Ok(json!({"mcpServers": registered["mcpServers"]}))
}

fn tool_path(spec: &ArmSpec, run_dir: &Path, kelvin: Option<&Path>) -> Result<PathBuf, String> {
    let bin = run_dir.join("bin");
    fs::create_dir_all(&bin).map_err(|e| e.to_string())?;
    for (name, script) in &spec.path_tools {
        if name == "kelvin" && script.is_empty() {
            let kelvin = kelvin.ok_or("this arm needs the kelvin binary (--kelvin BIN)")?;
            write_script(&bin.join(name), &format!("#!/bin/sh\nexec \"{}\" \"$@\"\n", kelvin.display()))?;
        } else {
            write_script(&bin.join(name), script)?;
        }
    }
    Ok(bin)
}

fn copy_skill(skill: &Path, client: &Path) -> Result<(), String> {
    let folder = skill.file_name().ok_or_else(|| format!("{} has no folder name", skill.display()))?;
    let dest = client.join(".claude/skills").join(folder);
    copy_tree(skill, &dest).map_err(|e| format!("copy skill {}: {e}", skill.display()))
}

fn budget_text(budget_usd: f64) -> String {
    if budget_usd.fract() == 0.0 { format!("{}", budget_usd as i64) } else { format!("{budget_usd}") }
}

fn kicad_version() -> String {
    let mut command = crate::kicad_cli::command();
    command.arg("version");
    match command.output() {
        Ok(out) => String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or_default().trim().to_string(),
        Err(_) => String::new(),
    }
}

fn write_script(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|e| format!("write {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn command(spec: &ArmSpec, run_dir: &Path, kelvin: Option<&Path>, model: &str, budget_usd: f64) -> Result<Command, String> {
    let work = run_dir.join("work");
    let config = run_dir.join("mcp.json");
    let client = run_dir.join("client");
    let mut servers = json!({"mcpServers": {}});
    for server in &spec.mcp {
        match server {
            McpServer::Kelvin | McpServer::KelvinSkill => {
                let kelvin = kelvin.ok_or("this arm needs the kelvin binary (--kelvin BIN)")?;
                let installed = install_kelvin(&client, kelvin)?;
                if matches!(server, McpServer::Kelvin) {
                    servers = installed;
                }
            }
            McpServer::External { name, command: exe, args, env, pin } => {
                if !exe.is_file() {
                    return Err(format!("the kicad-mcp server {} at {} is not installed at {}; install it as docs/ax/bench-agent.md describes", pin.name, pin.sha, exe.display()));
                }
                let args: Vec<String> = args.iter().map(|arg| arg.replace("{work}", &work.display().to_string())).collect();
                let env: serde_json::Map<String, Value> = env.iter().map(|(key, value)| (key.clone(), json!(value))).collect();
                servers["mcpServers"][name] = json!({"command": exe.display().to_string(), "args": args, "env": env});
            }
        }
    }
    if spec.mcp.iter().any(|server| matches!(server, McpServer::Kelvin)) && spec.instructions == Instructions::None {
        if let Some(entries) = servers["mcpServers"].as_object_mut() {
            for entry in entries.values_mut() {
                entry["env"]["KELVIN_MCP_INSTRUCTIONS"] = json!("none");
            }
        }
        let installed_skill = client.join(".claude/skills/kelvin");
        if installed_skill.exists() {
            fs::remove_dir_all(&installed_skill).map_err(|e| format!("remove the installed kelvin skill for the bare arm: {e}"))?;
        }
    }
    for skill in &spec.skill {
        copy_skill(skill, &client)?;
    }
    crate::bench_ax::write_json(&config, &servers)?;
    let bin = tool_path(spec, run_dir, kelvin)?;
    let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())))
        .map_err(|e| e.to_string())?;
    let mut command = Command::new(claude_program());
    command
        .current_dir(&work)
        .args(["-p", "--model", model, "--output-format", "stream-json", "--verbose"])
        .args(["--strict-mcp-config", "--mcp-config"])
        .arg(&config)
        .args(["--permission-mode", "bypassPermissions", "--no-session-persistence", "--max-budget-usd", &budget_text(budget_usd)])
        .args(&spec.claude_flags)
        .args(["--tools", &spec.tool_list()])
        .env("PATH", path)
        .env("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1");
    if spec.has_skill_tool() {
        command.arg("--add-dir").arg(&client);
        command.env("CLAUDE_CODE_DISABLE_BUNDLED_SKILLS", "1");
    }
    if spec.uses_kicad_wrappers() {
        command.envs(crate::kicad_cli::private_environment());
    }
    Ok(command)
}

fn ipc_launcher(run_dir: &Path) -> Result<(), String> {
    let text = "kicad-ipc is manual. On the Mac mini, in a GUI session:\n1. Start the KiCad board editor and enable its IPC API server in KiCad's settings (the API server must be on).\n2. Open the .kicad_pcb file in this run's work folder.\n3. Check the connection from this folder with kipython: import kipy; kipy.KiCad() must connect to the open editor.\n4. Run the claude command that bench-agent run --dry prints, from this run's work folder, with prompt.txt on stdin.\nThe agent edits the open board through kipy; save the board in place when it finishes.\n";
    fs::write(run_dir.join("ipc-launch.txt"), text).map_err(|e| format!("write {}: {e}", run_dir.join("ipc-launch.txt").display()))
}

pub fn run(spec: &ArmSpec, run_dir: &Path, kelvin: Option<&Path>, model: &str, budget_usd: f64, limit: Duration) -> Result<Value, String> {
    if spec.host == Host::Mini {
        ipc_launcher(run_dir)?;
        return Err("kicad-ipc runs manually on the Mac mini: follow ipc-launch.txt in the run folder and run the command that --dry prints".into());
    }
    let command = command(spec, run_dir, kelvin, model, budget_usd)?;
    finish(spec, run_dir, command, model, limit)
}

pub(crate) fn finish(spec: &ArmSpec, run_dir: &Path, mut command: Command, model: &str, limit: Duration) -> Result<Value, String> {
    let transcript = run_dir.join("transcript.jsonl");
    command
        .stdin(File::open(run_dir.join("prompt.txt")).map_err(|e| e.to_string())?)
        .stdout(File::create(&transcript).map_err(|e| e.to_string())?)
        .stderr(File::create(run_dir.join("stderr.txt")).map_err(|e| e.to_string())?);
    let started_at = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let started = Instant::now();
    let ended = crate::oracle_run::run_child(&mut command, limit);
    let wall_s = started.elapsed().as_secs_f64();
    let text = fs::read_to_string(&transcript).map_err(|e| e.to_string())?;
    let mut record = summarize(&text);
    record["arm"] = json!(spec.name);
    record["model_requested"] = json!(model);
    record["kicad_version"] = json!(kicad_version());
    if spec.mcp.iter().any(|server| matches!(server, McpServer::Kelvin)) {
        record["mcp_tools"] = json!(mcp_tools());
        record["mcp_instructions"] = json!(if spec.instructions == Instructions::Full { "full" } else { "none" });
    }
    if let Some(pin) = spec.pin() {
        record["kicad_mcp"] = json!({"name": pin.name, "sha": pin.sha, "profile": pin.profile, "tools": pin.tools, "tools_list_bytes": pin.tools_list_bytes});
    }
    record["wall_s"] = json!((wall_s * 10.0).round() / 10.0);
    record["started_unix"] = json!(started_at);
    record["host"] = json!(if cfg!(windows) { "windows-pc" } else { "macbook" });
    record["exit"] = match ended {
        Ok(code) => json!(code),
        Err(reason) => json!(reason),
    };
    Ok(record)
}

fn claude_program() -> PathBuf {
    std::env::var_os("BENCH_AX_CLAUDE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("claude"))
}

pub fn summarize(transcript: &str) -> Value {
    let mut tools: BTreeMap<String, u64> = BTreeMap::new();
    let mut result_bytes = 0usize;
    let mut image_bytes = 0usize;
    let mut errors = 0u64;
    let mut shell_calls = 0u64;
    let mut shell_into_install = 0u64;
    let mut turns_usage: Vec<(String, Value)> = Vec::new();
    let mut init = Value::Null;
    let mut result = Value::Null;
    for line in transcript.lines() {
        let Ok(event) = serde_json::from_str::<Value>(line) else { continue };
        match event["type"].as_str() {
            Some("system") if event["subtype"] == "init" => init = event,
            Some("assistant") => {
                let id = event["message"]["id"].as_str().unwrap_or_default().to_string();
                let usage = &event["message"]["usage"];
                if usage.is_object() && !turns_usage.iter().any(|(known, _)| *known == id) {
                    turns_usage.push((id, json!({"input": usage["input_tokens"], "cache_write": usage["cache_creation_input_tokens"], "cache_read": usage["cache_read_input_tokens"], "output": usage["output_tokens"]})));
                }
                for block in event["message"]["content"].as_array().into_iter().flatten() {
                    if block["type"] == "tool_use" {
                        let name = block["name"].as_str().unwrap_or("?");
                        *tools.entry(name.to_string()).or_default() += 1;
                        if matches!(name, "Bash" | "mcp__trial__Bash") {
                            shell_calls += 1;
                            shell_into_install += u64::from(reaches_into_install(block["input"]["command"].as_str().unwrap_or_default()));
                        }
                    }
                }
            }
            Some("user") => {
                for block in event["message"]["content"].as_array().into_iter().flatten() {
                    if block["type"] == "tool_result" {
                        result_bytes += tool_result_bytes(&block["content"], &mut image_bytes);
                        errors += u64::from(block["is_error"] == true);
                    }
                }
            }
            Some("result") => result = event,
            _ => {}
        }
    }
    let mut input = 0u64;
    let mut cache_read = 0u64;
    let mut cache_write = 0u64;
    let mut output = 0u64;
    let mut cost = 0f64;
    let mut models = Vec::new();
    for (model, usage) in result["modelUsage"].as_object().into_iter().flatten() {
        input += usage["inputTokens"].as_u64().unwrap_or(0);
        cache_read += usage["cacheReadInputTokens"].as_u64().unwrap_or(0);
        cache_write += usage["cacheCreationInputTokens"].as_u64().unwrap_or(0);
        output += usage["outputTokens"].as_u64().unwrap_or(0);
        cost += usage["costUSD"].as_f64().unwrap_or(0.0);
        models.push(model.clone());
    }
    let mut cost_estimated = false;
    if result["modelUsage"].as_object().is_none() {
        cost_estimated = true;
        for (_, usage) in &turns_usage {
            input += usage["input"].as_u64().unwrap_or(0);
            cache_write += usage["cache_write"].as_u64().unwrap_or(0);
            cache_read += usage["cache_read"].as_u64().unwrap_or(0);
            output += usage["output"].as_u64().unwrap_or(0);
            cost += (usage["input"].as_f64().unwrap_or(0.0) + usage["cache_write"].as_f64().unwrap_or(0.0) * 1.25 + usage["cache_read"].as_f64().unwrap_or(0.0) * 0.1 + usage["output"].as_f64().unwrap_or(0.0) * 5.0) * 2.0e-6;
        }
    }
    let calls: u64 = tools.values().sum();
    let mcp_calls: u64 = tools.iter().filter(|(name, _)| name.starts_with("mcp__")).map(|(_, n)| n).sum();
    json!({
        "model": init["model"],
        "models_billed": models,
        "claude_code": init["claude_code_version"],
        "tools_offered": init["tools"].as_array().map(|list| list.len()).unwrap_or(0),
        "mcp_servers": init["mcp_servers"],
        "tokens": {
            "input": input,
            "cache_read": cache_read,
            "cache_write": cache_write,
            "output": output,
            "excluding_cache_reads": input + cache_write + output,
            "total": input + cache_read + cache_write + output,
        },
        "cost_usd": (cost * 10000.0).round() / 10000.0,
        "cost_estimated": cost_estimated,
        "turns": result["num_turns"],
        "tool_calls": {"total": calls, "mcp": mcp_calls, "by_tool": tools},
        "tool_result_bytes": result_bytes,
        "tool_text_bytes": result_bytes - image_bytes,
        "tool_image_base64_bytes": image_bytes,
        "model_responses": turns_usage.len(),
        "peak_input_tokens": turns_usage.iter().map(|(_, usage)| {
            ["input", "cache_write", "cache_read"].iter().filter_map(|key| usage[*key].as_u64()).sum::<u64>()
        }).max(),
        "errors": errors,
        "shell_calls": shell_calls,
        "shell_into_install": shell_into_install,
        "turns_usage": turns_usage.into_iter().map(|(_, usage)| usage).collect::<Vec<_>>(),
        "stop": result["subtype"],
        "is_error": result["is_error"],
        "final": result["result"],
    })
}

fn reaches_into_install(command: &str) -> bool {
    ["SharedSupport", ".kicad_sym", ".kicad_mod", "kicad-cli", "/Applications/KiCad", "KiCad/share"].iter().any(|word| command.contains(word))
}

fn tool_result_bytes(content: &Value, image_bytes: &mut usize) -> usize {
    match content {
        Value::String(text) => text.len(),
        Value::Array(blocks) => blocks
            .iter()
            .map(|block| match block["type"].as_str() {
                Some("text") => block["text"].as_str().map_or(0, str::len),
                Some("image") => {
                    let bytes = block["source"]["data"].as_str().map_or(0, str::len);
                    *image_bytes += bytes;
                    bytes
                }
                _ => 0,
            })
            .sum(),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::summarize;

    #[test]
    fn a_transcript_gives_tokens_calls_and_tool_output() {
        let transcript = [
            r#"{"type":"system","subtype":"init","model":"claude-sonnet-5-5","claude_code_version":"2.1.336","tools":["Bash","mcp__kelvin__find"],"mcp_servers":[]}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"x"},{"type":"tool_use","name":"mcp__kelvin__find","input":{}}]}}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","content":[{"type":"text","text":"12345"},{"type":"image","source":{"data":"QUJD"}}]}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"grep SCL /usr/share/kicad/symbols/Sensor.kicad_sym"}}]}}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"abc","is_error":true}]}}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"num_turns":3,"result":"done","modelUsage":{"claude-sonnet-5-5":{"inputTokens":10,"outputTokens":5,"cacheReadInputTokens":100,"cacheCreationInputTokens":20,"costUSD":0.5},"claude-haiku-5-5":{"inputTokens":7,"outputTokens":1,"cacheReadInputTokens":0,"cacheCreationInputTokens":0,"costUSD":0.01}}}"#,
        ]
        .join("\n");
        let record = summarize(&transcript);
        assert_eq!(record["tokens"]["total"], 143);
        assert_eq!(record["tool_calls"]["total"], 2);
        assert_eq!(record["tool_calls"]["mcp"], 1);
        assert_eq!(record["tool_result_bytes"], 12);
        assert_eq!(record["tool_text_bytes"], 8);
        assert_eq!(record["tool_image_base64_bytes"], 4);
        assert_eq!(record["tokens"]["excluding_cache_reads"], 43);
        assert_eq!(record["turns"], 3);
        assert_eq!((record["errors"].as_u64(), record["shell_calls"].as_u64(), record["shell_into_install"].as_u64()), (Some(1), Some(1), Some(1)));
        assert_eq!(record["cost_estimated"], false);
    }
}
