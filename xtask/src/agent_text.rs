use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use kelvin_engine::project::backup::sha256_hex;
use serde_json::{Value, json};

const HINT_FILES: [&str; 17] = [
    "crates/ax/src/ax/diff.rs",
    "crates/ax/src/ax/mod.rs",
    "crates/ax/src/ax/picture.rs",
    "crates/ax/src/ax/reply.rs",
    "crates/ax/src/ax/search_names.rs",
    "crates/ax/src/cli/pcb.rs",
    "crates/ax/src/codemode.rs",
    "crates/ax/src/do_tool.rs",
    "crates/engine/src/ax/check.rs",
    "crates/engine/src/ax/diff.rs",
    "crates/engine/src/ax/edit.rs",
    "crates/engine/src/ax/error.rs",
    "crates/engine/src/ax/find.rs",
    "crates/engine/src/ax/names.rs",
    "crates/engine/src/ax/reference.rs",
    "crates/engine/src/ax/review/mod.rs",
    "crates/engine/src/ax/summary.rs",
];

#[derive(Clone, Debug)]
struct SourceText {
    name: String,
    text: String,
}

#[derive(Clone, Debug)]
struct Served {
    tools: Value,
    instructions: String,
}

#[derive(Clone, Debug)]
struct Pinned {
    sha256: String,
    tools_list_bytes: usize,
    instructions_bytes: usize,
    tools_list_ceiling_bytes: usize,
    always_on_ceiling_bytes: usize,
}

enum Surface { Default, Legacy, Full }

pub(crate) fn tool_counts(root: &Path) -> Result<(usize, usize), String> {
    let count = |surface| spawn_mcp(None, surface, root).map(|served| served.tools["tools"].as_array().expect("validated tools/list").len());
    Ok((count(Surface::Default)?, count(Surface::Full)?))
}

fn spawn_mcp(kelvin: Option<&Path>, surface: Surface, root: &Path) -> Result<Served, String> {
    let mut command = match kelvin {
        Some(binary) => {
            let mut command = Command::new(binary);
            command.arg("mcp");
            command
        }
        None => {
            let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
            let mut command = Command::new(cargo);
            command.args(["run", "-q", "--bin", "kelvin", "--", "mcp"]);
            command
        }
    };
    command.current_dir(root).env_remove("KELVIN_MCP_INSTRUCTIONS").env_remove("KELVIN_MCP_TOOLS");
    match surface {
        Surface::Default => {}
        Surface::Legacy => { command.env("KELVIN_MCP_TOOLS", "legacy"); }
        Surface::Full => { command.arg("--full-tools"); }
    }
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = command.spawn().map_err(|e| format!("start the kelvin MCP server: {e}"))?;
    let mut stdin = child.stdin.take().expect("the server stdin is piped");
    let initialize = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "agent-text", "version": "0" } } });
    let list = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} });
    writeln!(stdin, "{initialize}").map_err(|e| format!("write initialize to the kelvin server: {e}"))?;
    writeln!(stdin, "{list}").map_err(|e| format!("write tools/list to the kelvin server: {e}"))?;
    stdin.flush().map_err(|e| format!("flush to the kelvin server: {e}"))?;
    let mut reader = BufReader::new(child.stdout.take().expect("the server stdout is piped"));
    let read_reply = |reader: &mut BufReader<std::process::ChildStdout>| -> Result<Value, String> {
        let mut line = String::new();
        reader.read_line(&mut line).map_err(|e| format!("read the kelvin server reply: {e}"))?;
        if line.trim().is_empty() {
            return Err("the kelvin server closed its stdout without a reply".into());
        }
        serde_json::from_str(&line).map_err(|e| format!("the kelvin server replied with non-JSON {line:?}: {e}"))
    };
    let mut collect = || -> Result<Served, String> {
        let first = read_reply(&mut reader)?;
        let second = read_reply(&mut reader)?;
        let (init, listed) = if first["id"] == 1 { (first, second) } else { (second, first) };
        let instructions = init["result"]["instructions"].as_str().ok_or("the kelvin server sent no instructions in its initialize reply")?;
        let instructions = instructions.lines().filter(|line| !line.starts_with("The folder at the start")).collect::<Vec<_>>().join("\n");
        let mut tools = listed["result"].clone();
        let mut seen = std::collections::HashSet::new();
        let mut cursor = tools.as_object_mut().and_then(|object| object.remove("nextCursor"));
        let rows = tools["tools"].as_array_mut().ok_or("tools/list reply has no tools array")?;
        while let Some(next) = cursor {
            if !seen.insert(next.as_str().ok_or("invalid tools/list cursor")?.to_owned()) {
                return Err("tools/list repeated a cursor".into());
            }
            let request = json!({"jsonrpc":"2.0", "id":2 + seen.len(), "method":"tools/list", "params":{"cursor":next}});
            writeln!(stdin, "{request}").and_then(|_| stdin.flush()).map_err(|e| format!("request next tools/list page: {e}"))?;
            let mut page = read_reply(&mut reader)?;
            rows.append(page["result"]["tools"].as_array_mut().ok_or("tools/list page has no tools array")?);
            cursor = page["result"].as_object_mut().and_then(|object| object.remove("nextCursor"));
        }
        Ok(Served { tools, instructions })
    };
    let served = collect();
    let _ = child.kill();
    let _ = child.wait();
    served
}

fn sources(root: &Path, served: &Served, legacy: &Served) -> Result<Vec<SourceText>, String> {
    let mut out = vec![
        SourceText { name: "instructions".into(), text: served.instructions.clone() },
        SourceText { name: "instructions legacy".into(), text: legacy.instructions.clone() },
        SourceText { name: "instructions attached".into(), text: kelvin_ax::do_tool::instructions(true) },
        SourceText { name: "tools/list".into(), text: serde_json::to_string(&served.tools).map_err(|e| e.to_string())? },
        SourceText { name: "tools/list legacy".into(), text: serde_json::to_string(&legacy.tools).map_err(|e| e.to_string())? },
    ];
    for def in kelvin_ax::ax::TOOLS {
        out.push(SourceText { name: format!("tool {} description", def.name), text: def.description.to_string() });
        out.push(SourceText { name: format!("tool {} schema", def.name), text: serde_json::to_string(&(def.schema)()).map_err(|e| e.to_string())? });
    }
    out.push(SourceText { name: "tool execute description".into(), text: kelvin_ax::codemode::EXECUTE.to_string() });
    out.push(SourceText { name: "tool execute schema".into(), text: serde_json::to_string(&kelvin_ax::codemode::execute_schema()).map_err(|e| e.to_string())? });
    out.push(SourceText { name: "tool plugin description".into(), text: kelvin_ax::codemode::PLUGIN.to_string() });
    out.push(SourceText { name: "tool plugin schema".into(), text: serde_json::to_string(&kelvin_ax::codemode::plugin_schema()).map_err(|e| e.to_string())? });
    let mut search = String::new();
    for doc in kelvin_ax::codemode::docs() {
        search.push_str(&format!("{} {} {}\n", doc.name, doc.via, doc.about));
        for arg in &doc.args {
            search.push_str(&format!("{} {} {} {}\n", arg.name, arg.kind, arg.need, arg.about));
        }
    }
    out.push(SourceText { name: "search docs".into(), text: search });
    out.push(SourceText { name: "skill".into(), text: kelvin_ax::ax::shell::skill() });
    out.push(SourceText { name: "workflows".into(), text: kelvin_ax::ax::shell::workflows() });
    let types_path = root.join("crates/plugins/kelvin.d.ts");
    let types = fs::read_to_string(&types_path).map_err(|e| format!("read {}: {e}", types_path.display()))?;
    out.push(SourceText { name: "kelvin.d.ts".into(), text: types });
    let surface_path = root.join("crates/cli/src/surface.rs");
    let surface_text = fs::read_to_string(&surface_path).map_err(|e| format!("read {}: {e}", surface_path.display()))?;
    out.push(SourceText { name: "crates/cli/src/surface.rs (whole)".into(), text: surface_text });
    for relative in HINT_FILES {
        let path = root.join(relative);
        let text = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        out.push(SourceText { name: format!("{relative} (whole)"), text });
    }
    Ok(out)
}

fn served_info(served: &Served) -> Result<(String, usize, usize), String> {
    let tools_bytes = serde_json::to_vec(&served.tools).map_err(|e| format!("serializing tools/list: {e}"))?;
    let mut input = tools_bytes.clone();
    input.extend_from_slice(served.instructions.as_bytes());
    Ok((sha256_hex(&input), tools_bytes.len(), served.instructions.len()))
}

fn contains_token(line: &str, entry: &str) -> bool {
    let haystack: Vec<char> = line.to_lowercase().chars().collect();
    let needle: Vec<char> = entry.to_lowercase().chars().collect();
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    let boundary = |ch: char| !(ch.is_alphanumeric() || ch == '_');
    (0..=haystack.len() - needle.len()).any(|at| haystack[at..at + needle.len()] == needle[..] && (at == 0 || boundary(haystack[at - 1])) && (at + needle.len() == haystack.len() || boundary(haystack[at + needle.len()])))
}

fn deny_matches(sources: &[SourceText], denied: &[String]) -> Vec<String> {
    let mut problems = Vec::new();
    for source in sources {
        for (index, line) in source.text.lines().enumerate() {
            for entry in denied {
                if contains_token(line, entry) {
                    problems.push(format!("{}:{}: denied name {entry:?} in agent text", source.name, index + 1));
                }
            }
        }
    }
    problems
}

fn parse_deny(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect()
}

fn parse_pin(text: &str) -> Result<Pinned, String> {
    let mut fields: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let (key, value) = line.split_once('=').ok_or_else(|| format!("agent-text-hash.txt line {line:?} is not key=value"))?;
        fields.insert(key.trim().to_string(), value.trim().to_string());
    }
    let get = |key: &str| fields.get(key).cloned().ok_or_else(|| format!("agent-text-hash.txt has no {key} line"));
    let number = |key: &str| -> Result<usize, String> { get(key)?.parse().map_err(|_| format!("agent-text-hash.txt {key} is not a number")) };
    Ok(Pinned {
        sha256: get("sha256")?,
        tools_list_bytes: number("tools_list_bytes")?,
        instructions_bytes: number("instructions_bytes")?,
        tools_list_ceiling_bytes: number("tools_list_ceiling_bytes")?,
        always_on_ceiling_bytes: number("always_on_ceiling_bytes")?,
    })
}

fn ceil105(value: usize) -> usize {
    (value * 105 + 99) / 100
}

fn pin_text(sha256: &str, tools_bytes: usize, instructions_bytes: usize, existing: Option<&Pinned>) -> String {
    let tools_ceiling = existing.map_or_else(|| ceil105(tools_bytes), |pin| pin.tools_list_ceiling_bytes);
    let always_on_ceiling = existing.map_or_else(|| ceil105(tools_bytes + instructions_bytes), |pin| pin.always_on_ceiling_bytes);
    format!("sha256={sha256}\ntools_list_bytes={tools_bytes}\ninstructions_bytes={instructions_bytes}\ntools_list_ceiling_bytes={tools_ceiling}\nalways_on_ceiling_bytes={always_on_ceiling}\n")
}

fn evaluate_hash(sha256: &str, tools_bytes: usize, instructions_bytes: usize, pin: &Pinned, text_changes: &str) -> Vec<String> {
    let mut problems = Vec::new();
    if sha256 != pin.sha256 {
        problems.push(format!("agent text hash {sha256} does not match the pinned hash {} in xtask/checks/agent-text-hash.txt; run `cargo xtask agent-text --update` and add a one-line reason naming the new hash to docs/ax/text-changes.md", pin.sha256));
    }
    if tools_bytes != pin.tools_list_bytes || instructions_bytes != pin.instructions_bytes {
        problems.push(format!("agent text byte counts are tools/list {tools_bytes} B and instructions {instructions_bytes} B, pinned as {} B and {} B in xtask/checks/agent-text-hash.txt", pin.tools_list_bytes, pin.instructions_bytes));
    }
    if !text_changes.lines().any(|line| line.contains(&pin.sha256)) {
        problems.push(format!("no line in docs/ax/text-changes.md names the pinned hash {}; add the one-line reason for this text", pin.sha256));
    }
    if tools_bytes > pin.tools_list_ceiling_bytes {
        problems.push(format!("tools/list is {tools_bytes} B, over its ceiling of {} B in xtask/checks/agent-text-hash.txt", pin.tools_list_ceiling_bytes));
    }
    if tools_bytes + instructions_bytes > pin.always_on_ceiling_bytes {
        problems.push(format!("always-on text (tools/list plus instructions) is {} B, over the ceiling of {} B", tools_bytes + instructions_bytes, pin.always_on_ceiling_bytes));
    }
    problems
}

fn check_at(root: &Path, kelvin: Option<&Path>) -> Result<(Vec<String>, Served), String> {
    let mut problems = Vec::new();
    let denied_path = root.join("xtask/checks/agent-text-deny.txt");
    let denied_text = fs::read_to_string(&denied_path).map_err(|e| format!("read {}: {e}", denied_path.display()))?;
    let denied = parse_deny(&denied_text);
    let served = spawn_mcp(kelvin, Surface::Default, root)?;
    let legacy = spawn_mcp(kelvin, Surface::Legacy, root)?;
    problems.extend(deny_matches(&sources(root, &served, &legacy)?, &denied));
    let pin_path = root.join("xtask/checks/agent-text-hash.txt");
    let pin_text = fs::read_to_string(&pin_path).map_err(|e| format!("read {}: {e}", pin_path.display()))?;
    let pin = parse_pin(&pin_text)?;
    let changes_path = root.join("docs/ax/text-changes.md");
    let text_changes = fs::read_to_string(&changes_path).unwrap_or_default();
    let (sha256, tools_bytes, instructions_bytes) = served_info(&served)?;
    problems.extend(evaluate_hash(&sha256, tools_bytes, instructions_bytes, &pin, &text_changes));
    problems.extend(crate::bench_agent::scoreboard::check_file(root));
    Ok((problems, served))
}

fn update_at(root: &Path, kelvin: Option<&Path>) -> Result<(), String> {
    let served = spawn_mcp(kelvin, Surface::Default, root)?;
    let (sha256, tools_bytes, instructions_bytes) = served_info(&served)?;
    let pin_path = root.join("xtask/checks/agent-text-hash.txt");
    let existing = fs::read_to_string(&pin_path).ok().and_then(|text| parse_pin(&text).ok());
    let text = pin_text(&sha256, tools_bytes, instructions_bytes, existing.as_ref());
    fs::write(&pin_path, &text).map_err(|e| format!("write {}: {e}", pin_path.display()))?;
    println!("agent-text: pinned hash {sha256} (tools/list {tools_bytes} B, instructions {instructions_bytes} B); add a one-line reason naming this hash to docs/ax/text-changes.md");
    Ok(())
}

pub fn run(args: &[&str]) -> ExitCode {
    let root = match crate::bench_agent::repo_top() {
        Ok(root) => root,
        Err(error) => {
            eprintln!("agent-text: {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut update = false;
    let mut kelvin: Option<PathBuf> = None;
    let mut words = args.iter().copied();
    let parsed = loop {
        match words.next() {
            None => break Ok(()),
            Some("--update") => update = true,
            Some("--kelvin") => match words.next() {
                Some(binary) => kelvin = Some(PathBuf::from(binary)),
                None => break Err("usage: cargo xtask agent-text [--kelvin BIN] [--update]".to_string()),
            },
            Some(other) => break Err(format!("unexpected argument {other:?}; usage: cargo xtask agent-text [--kelvin BIN] [--update]")),
        }
    };
    if let Err(error) = parsed {
        eprintln!("agent-text: {error}");
        return ExitCode::FAILURE;
    }
    let outcome = if update {
        update_at(&root, kelvin.as_deref()).map(|()| ExitCode::SUCCESS)
    } else {
        match check_at(&root, kelvin.as_deref()) {
            Ok((problems, served)) => {
                for problem in &problems {
                    println!("{problem}");
                }
                if problems.is_empty() {
                    match served_info(&served) {
                        Ok((sha256, tools_bytes, instructions_bytes)) => println!("agent-text: ok, hash {sha256} (tools/list {tools_bytes} B, instructions {instructions_bytes} B), no denied names"),
                        Err(error) => println!("agent-text: {error}"),
                    }
                    Ok(ExitCode::SUCCESS)
                } else {
                    println!("agent-text: {} problems", problems.len());
                    Ok(ExitCode::FAILURE)
                }
            }
            Err(error) => Err(error),
        }
    };
    match outcome {
        Ok(code) => code,
        Err(error) => {
            eprintln!("agent-text: {error}");
            ExitCode::FAILURE
        }
    }
}
