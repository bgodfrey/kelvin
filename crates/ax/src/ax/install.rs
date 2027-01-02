use std::io::Read;
use std::ops::Range;
use std::path::{Path, PathBuf};

use kelvin_engine::ax::{AxError, Fault};
use serde_json::{Value, json};

use super::clients::{self, Client, Link, Machine};

#[derive(Clone, Copy)]
pub(super) struct Shape {
    pub servers: &'static str,
    pub stdio_type: bool,
    pub comments: bool,
    pub command_list: bool,
}

pub(super) const LEVEL_NOTE: &str = "project. For part downloads, Git writes, other programs or files outside the project, add \"--level\", \"all\" after \"mcp\" in the server's arguments";

pub(super) fn registration(exe: &str) -> String {
    let (command, servers, opencode) = if kelvin_engine::flatpak::running() {
        (
            kelvin_engine::flatpak::CLI.to_owned(),
            json!({ "mcpServers": { "kelvin": { "command": "flatpak", "args": ["run", "--command=kelvin", "dev.kelvin.Kelvin", "mcp"] } } }),
            json!({ "mcp": { "kelvin": { "type": "local", "command": ["flatpak", "run", "--command=kelvin", "dev.kelvin.Kelvin", "mcp"] } } }),
        )
    } else {
        (
            exe.to_owned(),
            json!({ "mcpServers": { "kelvin": { "command": exe, "args": ["mcp"] } } }),
            json!({ "mcp": { "kelvin": { "type": "local", "command": [exe, "mcp"] } } }),
        )
    };
    format!(
        "Claude Code (skill in ~/.claude/skills/kelvin/SKILL.md):\n  claude mcp add --scope user kelvin -- {command} mcp\n\nCodex (skill in ~/.agents/skills/kelvin/SKILL.md):\n  codex mcp add kelvin -- {command} mcp\n  Then in ~/.codex/config.toml under [mcp_servers.kelvin], so Codex shows the tools whole:\n  tool_timeout_sec = 600\n  tool_input_schema_max_bytes = 65536\n  omit_tools_from = [\"deferred\", \"code_mode\"]\n\nDroid (~/.factory/mcp.json, skill in ~/.factory/skills/kelvin/SKILL.md) and Cursor (~/.cursor/mcp.json):\n  {}\n\nOpenCode (~/.config/opencode/opencode.json, skill in ~/.config/opencode/skills/kelvin/SKILL.md):\n  {}\n\nLevel: {LEVEL_NOTE}\n",
        servers,
        opencode
    )
}

pub(super) const MCP_SERVERS: Shape = Shape { servers: "mcpServers", stdio_type: false, comments: false, command_list: false };

pub fn install(client: &str, exe: &str, skill: &str, force: bool) -> Result<Vec<String>, AxError> {
    let machine = Machine::here().ok_or_else(|| AxError::new(Fault::Refused, None, "HOME is not set", "set HOME and run again"))?;
    install_in(&machine, client, exe, skill, force)
}

pub(super) fn install_in(machine: &Machine, client: &str, exe: &str, skill: &str, force: bool) -> Result<Vec<String>, AxError> {
    let Some(client) = Client::named(client) else {
        return Err(AxError::argument("--install", format!("no client is named {client}"), format!("pass {}", clients::names())));
    };
    connect_in(machine, client, exe, skill, force, true)
}

pub fn connect(machine: &Machine, client: Client, exe: &str, skill: &str, replace: bool) -> Result<Vec<String>, AxError> {
    connect_in(machine, client, exe, skill, replace, false)
}

fn connect_in(machine: &Machine, client: Client, exe: &str, skill: &str, replace: bool, native: bool) -> Result<Vec<String>, AxError> {
    let config = client.config(machine);
    let link = client.entry_link(machine, exe);
    if let Link::Different(command) = &link
        && !replace
    {
        return Err(AxError::new(
            Fault::Refused,
            Some(&config.to_string_lossy()),
            format!("a different kelvin server is already there ({command}); nothing was installed"),
            "keep it, or run again with --force to replace it (the old file is kept beside it as a .bak file)",
        ));
    }
    let register_server = || match client {
        Client::ClaudeCode | Client::Codex if native => match (client.program(machine), &link) {
            (_, Link::Connected) if client == Client::Codex => write_change(preview(machine, client, exe, skill)?),
            (_, Link::Connected) => Ok(format!("kept {}, already current", config.display())),
            (Some(_), Link::Different(_)) if client == Client::ClaudeCode => mcp_file(&config, exe, client.shape()),
            (Some(program), _) => {
                if matches!(link, Link::Different(_)) {
                    let text = std::fs::read_to_string(&config).map_err(|error| io_error(&config, &error, "nothing was installed"))?;
                    backed_up(&config, &text)?;
                }
                let program = program.to_string_lossy().into_owned();
                let line: &[&str] = if client == Client::ClaudeCode { &["mcp", "add", "--scope", "user", "kelvin", "--", exe, "mcp"] } else { &["mcp", "add", "kelvin", "--", exe, "mcp"] };
                let command: Vec<&str> = std::iter::once(program.as_str()).chain(line.iter().copied()).collect();
                let ran = register(&command, &machine.programs)?;
                if client == Client::Codex {
                    let shown = preview(machine, client, exe, skill)?;
                    if shown.before != shown.after {
                        self::replace(&shown.file, &shown.after)?;
                    }
                }
                Ok(ran)
            }
            (None, _) if client == Client::ClaudeCode => mcp_file(&config, exe, client.shape()),
            (None, _) => Err(AxError::new(Fault::Refused, Some("codex"), "could not find the codex program; nothing was installed", format!("install Codex, or run `codex mcp add kelvin -- {exe} mcp` where it is"))),
        },
        _ => write_change(preview(machine, client, exe, skill)?),
    };
    match client.skill(machine) {
        Some(path) => with_skill(&path, skill, replace, register_server),
        None => Ok(vec![register_server()?]),
    }
}

enum Skill {
    Current,
    Absent,
    Earlier(String),
    Theirs(String),
}

fn with_skill(path: &Path, skill: &str, force: bool, register: impl FnOnce() -> Result<String, AxError>) -> Result<Vec<String>, AxError> {
    let held = match std::fs::read_to_string(path) {
        Ok(text) if text == skill => Skill::Current,
        Ok(text) if super::shell::EARLIER_SKILL_OPENINGS.iter().any(|opening| text.starts_with(opening)) => Skill::Earlier(text),
        Ok(text) => Skill::Theirs(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Skill::Absent,
        Err(error) => return Err(io_error(path, &error, "nothing was installed")),
    };
    if matches!(held, Skill::Theirs(_)) && !force {
        return Err(AxError::new(
            Fault::Refused,
            Some(&path.to_string_lossy()),
            "a different SKILL.md is already there; nothing was installed",
            "keep it, or run again with --force to replace it (the old file is kept beside it as SKILL.md.bak)",
        ));
    }
    let registered = register()?;
    let wrote = write_skill(path, skill, held).map_err(|error| AxError::new(Fault::Refused, Some(&path.to_string_lossy()), format!("kelvin is registered ({registered}), but the skill was not written: {}", error.cause), error.hint))?;
    Ok(vec![registered, wrote])
}

fn generated(path: &Path, prefix: &[u8]) -> bool {
    if !path.is_file() || path.is_symlink() { return false; }
    let Ok(mut file) = std::fs::File::open(path) else { return false };
    let mut start = vec![0; prefix.len()];
    file.read_exact(&mut start).is_ok() && start == prefix
}

fn write_skill(path: &Path, skill: &str, held: Skill) -> Result<String, AxError> {
    let current = matches!(held, Skill::Current);
    let upgrade = current || matches!(held, Skill::Earlier(_));
    let backup = match held {
        Skill::Current | Skill::Absent => None,
        Skill::Earlier(text) | Skill::Theirs(text) => Some(backed_up(path, &text)?),
    };
    let folder = path.parent().expect("a skill path has a folder");
    std::fs::create_dir_all(folder).map_err(|error| io_error(path, &error, "nothing was written"))?;
    let workflows = super::shell::workflows();
    let combined = folder.join("kelvin-workflows.md");
    if upgrade && generated(&combined, b"# Kelvin workflows") {
        write_beside(&combined, &workflows, "the workflows were not updated")?;
    }
    for (name, text) in super::shell::topics(&workflows) {
        write_beside(&folder.join(format!("kelvin-{name}.md")), &text, "the workflow example was not installed")?;
    }
    let api = folder.join("kelvin.d.ts");
    let operations = folder.join(kelvin_plugins::operation_types::FILE_NAME);
    if upgrade && (generated(&api, b"/**\n * The Kelvin script API")
        || generated(&operations, b"// Argument types of every Kelvin command and query"))
    {
        write_beside(&api, kelvin_plugins::reference::TYPES, "the API types were not updated")?;
        write_beside(&operations, &kelvin_plugins::operation_types::declarations(), "the operation types were not updated")?;
    }
    if current {
        return Ok(format!("kept {}, already current", path.display()));
    }
    replace(path, skill)?;
    Ok(match backup {
        Some(backup) => format!("wrote {}, the old one is {}", path.display(), backup.display()),
        None => format!("wrote {}", path.display()),
    })
}

fn write_beside(path: &Path, text: &str, outcome: &str) -> Result<(), AxError> {
    match std::fs::read_to_string(path) {
        Ok(existing) if existing == text => Ok(()),
        Ok(existing) => {
            backed_up(path, &existing)?;
            replace(path, text)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => replace(path, text),
        Err(error) => Err(io_error(path, &error, outcome)),
    }
}

fn free_name(path: &Path) -> PathBuf {
    let extension = path.extension().map_or_else(String::new, |extension| format!("{}.", extension.to_string_lossy()));
    let numbered = |k: u32| path.with_extension(if k == 1 { format!("{extension}bak") } else { format!("{extension}bak{k}") });
    (1..).map(numbered).find(|candidate| std::fs::symlink_metadata(candidate).is_err()).expect("some backup name is free")
}

fn target_of(path: &Path) -> std::io::Result<PathBuf> {
    match std::fs::canonicalize(path) {
        Ok(target) => Ok(target),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => match std::fs::read_link(path) {
            Ok(link) => Ok(path.parent().map_or(link.clone(), |folder| folder.join(link))),
            Err(_) => Ok(path.to_owned()),
        },
        Err(error) => Err(error),
    }
}

fn replace(path: &Path, text: &str) -> Result<(), AxError> {
    let failed = |error: std::io::Error| io_error(path, &error, "nothing was written");
    let target = target_of(path).map_err(failed)?;
    let original = std::fs::metadata(&target).ok();
    let name = target.file_name().map_or_else(|| "file".into(), |name| name.to_string_lossy().into_owned());
    let temporary = target.with_file_name(format!(".{name}.kelvin-tmp"));
    let written = write_like(&temporary, text, original.as_ref()).and_then(|()| std::fs::rename(&temporary, &target));
    written.map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        failed(error)
    })
}

fn write_like(temporary: &Path, text: &str, original: Option<&std::fs::Metadata>) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if original.is_some() {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    let mut file = options.open(temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    if let Some(original) = original {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let now = std::fs::metadata(temporary)?;
            if (now.uid(), now.gid()) != (original.uid(), original.gid()) {
                std::os::unix::fs::chown(temporary, Some(original.uid()), Some(original.gid()))?;
            }
        }
        std::fs::set_permissions(temporary, original.permissions())?;
    }
    Ok(())
}

fn backed_up(path: &Path, text: &str) -> Result<PathBuf, AxError> {
    let backup = free_name(path);
    let original = target_of(path).ok().and_then(|target| std::fs::metadata(target).ok());
    if original.as_ref().is_some_and(|meta| meta.permissions().readonly()) {
        return Err(AxError::new(Fault::Refused, Some(&path.to_string_lossy()), "the file is read-only; nothing was written", "make the file writable, or add the entry by hand"));
    }
    write_like(&backup, text, original.as_ref()).map_err(|error| {
        let _ = std::fs::remove_file(&backup);
        io_error(&backup, &error, "nothing was written")
    })?;
    Ok(backup)
}

fn io_error(path: &Path, error: &std::io::Error, outcome: &str) -> AxError {
    AxError::new(Fault::Refused, Some(&path.to_string_lossy()), format!("{error}; {outcome}"), "check that the folder can be written, then run again")
}

fn register(command: &[&str], programs: &[PathBuf]) -> Result<String, AxError> {
    let line = command.join(" ");
    let mut run = std::process::Command::new(command[0]);
    if let Ok(path) = std::env::join_paths(Path::new(command[0]).parent().map(Path::to_path_buf).into_iter().filter(|dir| !dir.as_os_str().is_empty()).chain(programs.iter().cloned())) {
        run.env("PATH", path);
    }
    match kelvin_engine::command_line::without_a_window(&mut run).args(&command[1..]).output() {
        Ok(output) if output.status.success() => Ok(format!("ran {line}")),
        Ok(output) => {
            let told = String::from_utf8_lossy(if output.stderr.is_empty() { &output.stdout } else { &output.stderr }).trim().to_owned();
            Err(AxError::new(Fault::Refused, Some(command[0]), format!("`{line}` ended with {}: {told}; nothing was installed", output.status), "fix what the client says, or run the line by hand"))
        }
        Err(error) => Err(AxError::new(Fault::Refused, Some(command[0]), format!("could not run {}: {error}; nothing was installed", command[0]), format!("install the client, or run `{line}` where it is"))),
    }
}

#[cfg(test)]
fn mcp_json(path: &Path, exe: &str) -> Result<String, AxError> {
    mcp_file(path, exe, MCP_SERVERS)
}

fn wanted_fields(exe: &str, shape: Shape) -> Vec<(&'static str, Value)> {
    if shape.command_list {
        return vec![("type", json!("local")), ("command", json!([exe, "mcp"]))];
    }
    let mut fields = Vec::new();
    if shape.stdio_type {
        fields.push(("type", json!("stdio")));
    }
    fields.push(("command", json!(exe)));
    fields.push(("args", json!(["mcp"])));
    fields
}

pub fn parse_jsonc(text: &str) -> Result<Value, serde_json::Error> {
    serde_json::from_str(&without_comments(text))
}

pub(super) fn parsed(text: &str, shape: Shape) -> Result<Value, serde_json::Error> {
    if shape.comments { parse_jsonc(text) } else { serde_json::from_str(text) }
}

fn without_comments(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let (mut at, mut in_string) = (0, false);
    while at < bytes.len() {
        let byte = bytes[at];
        if in_string {
            out.push(byte);
            if byte == b'\\' && at + 1 < bytes.len() {
                out.push(bytes[at + 1]);
                at += 1;
            } else if byte == b'"' {
                in_string = false;
            }
        } else if let Some(end) = comment_end(bytes, at) {
            out.push(b' ');
            at = end;
            continue;
        } else {
            if matches!(byte, b'}' | b']')
                && let Some(last) = out.iter().rposition(|byte| !byte.is_ascii_whitespace())
                && out[last] == b','
            {
                out[last] = b' ';
            }
            in_string = byte == b'"';
            out.push(byte);
        }
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn comment_end(bytes: &[u8], at: usize) -> Option<usize> {
    match bytes.get(at..at + 2)? {
        b"//" => Some(bytes[at..].iter().position(|byte| *byte == b'\n').map_or(bytes.len(), |end| at + end)),
        b"/*" => Some(bytes[at + 2..].windows(2).position(|pair| pair == b"*/").map_or(bytes.len(), |end| at + 2 + end + 2)),
        _ => None,
    }
}

pub struct Preview {
    pub file: PathBuf,
    pub before: String,
    pub after: String,
}

pub(super) fn incompatible(entry: &Value, shape: Shape) -> bool {
    let kind_wanted = if shape.command_list { "local" } else { "stdio" };
    entry.get("type").is_some_and(|kind| kind != kind_wanted) || entry.get("url").is_some() || entry["disabled"] == true || entry["enabled"] == false
}

fn codex_shows_tools() -> [(&'static str, toml_edit::Item); 4] {
    [
        ("startup_readiness", toml_edit::value("catalog")),
        ("tool_timeout_sec", toml_edit::value(600)),
        ("tool_input_schema_max_bytes", toml_edit::value(65_536)),
        ("omit_tools_from", toml_edit::value(["deferred", "code_mode"].into_iter().collect::<toml_edit::Array>())),
    ]
}

pub fn preview(machine: &Machine, client: Client, exe: &str, _skill: &str) -> Result<Preview, AxError> {
    let path = client.config(machine);
    if client != Client::Codex {
        return file_change(&path, exe, client.shape());
    }
    let before = current(&path)?;
    let ours = Some((exe.to_owned(), vec!["mcp".to_owned()]));
    let mut doc = before.parse::<toml_edit::Document>().map_err(|error| io_error(&path, &std::io::Error::other(error), "nothing was written"))?;
    let servers = doc.entry("mcp_servers").or_insert(toml_edit::Item::Table(toml_edit::Table::new())).as_table_like_mut()
        .ok_or_else(|| AxError::new(Fault::Refused, Some("codex"), "mcp_servers is not a table", "check config.toml"))?;
    if clients::codex_entry(&before) != ours {
        let mut entry = toml_edit::Table::new();
        entry["command"] = toml_edit::value(exe);
        entry["args"] = toml_edit::value(["mcp"].into_iter().collect::<toml_edit::Array>());
        servers.insert("kelvin", toml_edit::Item::Table(entry));
    }
    if let Some(entry) = servers.get_mut("kelvin").and_then(toml_edit::Item::as_table_like_mut) {
        for (key, value) in codex_shows_tools() {
            entry.entry(key).or_insert(value);
        }
    }
    let after = doc.to_string();
    if clients::codex_entry(&after) != ours {
        return Err(AxError::new(Fault::Refused, Some("codex"), "could not verify the edit", "check config.toml"));
    }
    Ok(Preview { file: path, before, after })
}

fn current(path: &Path) -> Result<String, AxError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(io_error(path, &error, "nothing was written")),
    }
}

fn file_change(path: &Path, exe: &str, shape: Shape) -> Result<Preview, AxError> {
    let failed = |cause: String| AxError::new(Fault::Refused, Some(&path.to_string_lossy()), format!("{cause}; nothing was written"), "fix or move the file, then run again");
    let before = current(path)?;
    let text = before.as_str();
    if text.trim().is_empty() {
        let after = format!("{{\n  {}: {{\n    \"kelvin\": {}\n  }}\n}}\n", json!(shape.servers), entry_text(exe, "    ", shape));
        return Ok(Preview { file: path.to_owned(), before, after });
    }
    let config = parsed(text, shape).map_err(|error| failed(format!("the file is not JSON: {error}")))?;
    let mut wanted = config.clone();
    let servers = wanted.as_object_mut().ok_or_else(|| failed("the file is not a JSON object".to_owned()))?.entry(shape.servers).or_insert_with(|| json!({}));
    let servers = servers.as_object_mut().ok_or_else(|| failed(format!("{} is not an object", shape.servers)))?;
    let kelvin = servers.entry("kelvin").or_insert_with(|| json!({}));
    let reset = incompatible(kelvin, shape);
    if reset {
        *kelvin = json!({});
    }
    let kelvin = kelvin.as_object_mut().ok_or_else(|| failed(format!("{}.kelvin is not an object", shape.servers)))?;
    for (key, value) in wanted_fields(exe, shape) {
        kelvin.insert(key.to_owned(), value);
    }
    if wanted == config {
        return Ok(Preview { file: path.to_owned(), after: before.clone(), before });
    }
    let patched = merged(text, exe, shape, reset).ok_or_else(|| failed("the file could not be read as one JSON object".to_owned()))?;
    if parsed(&patched, shape).ok().as_ref() != Some(&wanted) {
        return Err(failed("the merge would not give the expected configuration".to_owned()));
    }
    Ok(Preview { file: path.to_owned(), before, after: patched })
}

pub(super) fn mcp_file(path: &Path, exe: &str, shape: Shape) -> Result<String, AxError> {
    write_change(file_change(path, exe, shape)?)
}

fn write_change(change: Preview) -> Result<String, AxError> {
    let path = &change.file;
    if change.before == change.after {
        return Ok(format!("kept {}, already current", path.display()));
    }
    if current(path)? != change.before {
        return Err(AxError::new(Fault::Refused, Some(&path.to_string_lossy()), "the file changed before it could be saved", "look again and check the new entry"));
    }
    if !path.exists() {
        std::fs::create_dir_all(path.parent().expect("a config path has a folder")).map_err(|e| io_error(path, &e, "nothing was written"))?;
        replace(path, &change.after)?;
        return Ok(format!("wrote {}", path.display()));
    }
    let backup = backed_up(path, &change.before)?;
    replace(path, &change.after)?;
    Ok(format!("updated {}, the old one is {}", path.display(), backup.display()))
}

fn entry_text(exe: &str, indent: &str, shape: Shape) -> String {
    let fields: Vec<String> = wanted_fields(exe, shape).iter().map(|(key, value)| format!("{indent}  {}: {value}", json!(key))).collect();
    format!("{{\n{}\n{indent}}}", fields.join(",\n"))
}

pub fn disconnect(machine: &Machine, client: Client, exe: &str) -> Result<(), AxError> {
    let path = client.config(machine);
    let before = current(&path)?;
    let refused = || AxError::new(Fault::Refused, Some(&path.to_string_lossy()), "the Kelvin entry changed or could not be verified", "check the file before removing the entry");
    if client.entry_link(machine, exe) != Link::Connected {
        return Err(refused());
    }
    let after = if client == Client::Codex {
        let mut doc = before.parse::<toml_edit::Document>().map_err(|_| refused())?;
        doc.get_mut("mcp_servers").and_then(toml_edit::Item::as_table_like_mut).and_then(|servers| servers.remove("kelvin")).ok_or_else(refused)?;
        doc.to_string()
    } else {
        let shape = client.shape();
        let mut wanted = parsed(&before, shape).map_err(|_| refused())?;
        wanted.get_mut(shape.servers).and_then(Value::as_object_mut).and_then(|servers| servers.remove("kelvin")).ok_or_else(refused)?;
        let root = object_at(&before, skip_space(&before, 0, shape), shape).ok_or_else(refused)?;
        let field = root.members.iter().find(|member| member.key == shape.servers).ok_or_else(refused)?;
        let servers = object_at(&before, field.value.start, shape).ok_or_else(refused)?;
        let index = servers.members.iter().position(|member| member.key == "kelvin").ok_or_else(refused)?;
        let entry = &servers.members[index];
        let next = skip_space(&before, entry.value.end, shape);
        let mut output = before.clone();
        if before.as_bytes().get(next) == Some(&b',') {
            output.remove(next);
            output.replace_range(entry.start..entry.value.end, "");
        } else {
            output.replace_range(entry.start..entry.value.end, "");
            if index > 0 {
                let comma = skip_space(&before, servers.members[index - 1].value.end, shape);
                output.remove(comma);
            }
        }
        if parsed(&output, shape).ok().as_ref() != Some(&wanted) {
            return Err(refused());
        }
        output
    };
    write_change(Preview { file: path, before, after }).map(|_| ())
}

struct Member {
    start: usize,
    key: String,
    value: Range<usize>,
}

struct Object {
    open: usize,
    close: usize,
    members: Vec<Member>,
}

fn merged(text: &str, exe: &str, shape: Shape, reset: bool) -> Option<String> {
    let root = object_at(text, skip_space(text, 0, shape), shape)?;
    let Some(servers) = root.members.iter().find(|member| member.key == shape.servers) else {
        return Some(insert(text, &root, shape.servers, |indent| format!("{{\n{indent}  \"kelvin\": {}\n{indent}}}", entry_text(exe, &format!("{indent}  "), shape))));
    };
    let servers = object_at(text, servers.value.start, shape)?;
    let Some(kelvin) = servers.members.iter().find(|member| member.key == "kelvin") else {
        return Some(insert(text, &servers, "kelvin", |indent| entry_text(exe, indent, shape)));
    };
    if reset {
        let mut out = text.to_owned();
        out.replace_range(kelvin.value.clone(), &entry_text(exe, &line_indent(text, kelvin.value.start), shape));
        return Some(out);
    }
    let kelvin = object_at(text, kelvin.value.start, shape)?;
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut missing: Vec<(&str, Value)> = Vec::new();
    for (key, value) in wanted_fields(exe, shape) {
        match kelvin.members.iter().find(|member| member.key == key) {
            Some(member) => edits.push((member.value.clone(), value.to_string())),
            None => missing.push((key, value)),
        }
    }
    let mut out = text.to_owned();
    if !missing.is_empty() {
        let added: Vec<String> = missing.iter().map(|(key, value)| format!("{}: {value}", json!(key))).collect();
        match kelvin.members.last() {
            Some(last) => edits.push((last.value.end..last.value.end, format!(", {}", added.join(", ")))),
            None => edits.push((kelvin.close..kelvin.close, added.join(", "))),
        }
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    for (range, value) in edits {
        out.replace_range(range, &value);
    }
    Some(out)
}

fn insert(text: &str, object: &Object, key: &str, value: impl Fn(&str) -> String) -> String {
    let indent = object.members.first().map_or_else(|| "  ".to_owned(), |member| line_indent(text, member.value.start));
    let line_start = text[..object.close].rfind('\n').map_or(0, |at| at + 1);
    let closing_indent: String = text[line_start..object.close].chars().take_while(|c| c.is_whitespace()).collect();
    let body = format!("{}: {}", json!(key), value(&indent));
    let mut out = text.to_owned();
    match object.members.last() {
        Some(last) => out.insert_str(last.value.end, &format!(",\n{indent}{body}")),
        None if text[object.open + 1..object.close].trim().is_empty() => out.replace_range(object.open + 1..object.close, &format!("\n{indent}{body}\n{closing_indent}")),
        None => out.insert_str(object.close, &format!("{indent}{body}\n{closing_indent}")),
    }
    out
}

fn line_indent(text: &str, at: usize) -> String {
    let line_start = text[..at].rfind('\n').map_or(0, |at| at + 1);
    text[line_start..].chars().take_while(|c| c.is_whitespace()).collect()
}

fn skip_space(text: &str, mut at: usize, shape: Shape) -> usize {
    let bytes = text.as_bytes();
    loop {
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        match comment_end(bytes, at).filter(|_| shape.comments) {
            Some(end) => at = end,
            None => return at,
        }
    }
}

fn object_at(text: &str, open: usize, shape: Shape) -> Option<Object> {
    let bytes = text.as_bytes();
    if bytes.get(open) != Some(&b'{') {
        return None;
    }
    let mut members = Vec::new();
    let mut at = skip_space(text, open + 1, shape);
    if bytes.get(at) == Some(&b'}') {
        return Some(Object { open, close: at, members });
    }
    loop {
        let key_start = at;
        let key_end = value_end(text, at, shape)?;
        let key: String = serde_json::from_str(&text[at..key_end]).ok()?;
        at = skip_space(text, key_end, shape);
        if bytes.get(at) != Some(&b':') {
            return None;
        }
        let start = skip_space(text, at + 1, shape);
        let end = value_end(text, start, shape)?;
        members.push(Member { start: key_start, key, value: start..end });
        at = skip_space(text, end, shape);
        match bytes.get(at) {
            Some(b',') => {
                at = skip_space(text, at + 1, shape);
                if shape.comments && bytes.get(at) == Some(&b'}') {
                    return Some(Object { open, close: at, members });
                }
            }
            Some(b'}') => return Some(Object { open, close: at, members }),
            _ => return None,
        }
    }
}

fn value_end(text: &str, start: usize, shape: Shape) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut at = start;
    let mut in_string = false;
    while at < bytes.len() {
        let byte = bytes[at];
        if in_string {
            match byte {
                b'\\' => at += 1,
                b'"' => {
                    in_string = false;
                    if depth == 0 {
                        return Some(at + 1);
                    }
                }
                _ => {}
            }
        } else if let Some(end) = comment_end(bytes, at).filter(|_| shape.comments) {
            if depth == 0 {
                return Some(at);
            }
            at = end;
            continue;
        } else {
            match byte {
                b'"' => in_string = true,
                b'{' | b'[' => depth += 1,
                b'}' | b']' if depth == 0 => return Some(at),
                b'}' | b']' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(at + 1);
                    }
                }
                b',' if depth == 0 => return Some(at),
                byte if depth == 0 && byte.is_ascii_whitespace() => return Some(at),
                _ => {}
            }
        }
        at += 1;
    }
    (depth == 0 && !in_string).then_some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_keeps_the_users_keys_their_order_and_the_entrys_env() {
        let path = crate::ax::tests::scratch("cursor").join("mcp.json");
        let before = "{\n  \"zzTop\": 1,\n  \"mcpServers\": {\n    \"zeta\": { \"env\": { \"B\": \"1\", \"A\": \"2\" } },\n    \"kelvin\": { \"command\": \"/old/kelvin\", \"args\": [\"serve\"], \"env\": { \"KICAD_CLI\": \"/x/kicad-cli\" } }\n  },\n  \"big\": 12345678901234567890,\n  \"aFirst\": true\n}\n";
        std::fs::write(&path, before).unwrap();
        assert_eq!(mcp_json(&path, "/new/kelvin").unwrap(), format!("updated {}, the old one is {}", path.display(), path.with_extension("json.bak").display()));
        assert_eq!(std::fs::read_to_string(path.with_extension("json.bak")).unwrap(), before);
        let after = std::fs::read_to_string(&path).unwrap();
        assert_eq!(after, before.replace("\"/old/kelvin\"", "\"/new/kelvin\"").replace("[\"serve\"]", "[\"mcp\"]"));
        assert_eq!(mcp_json(&path, "/new/kelvin").unwrap(), format!("kept {}, already current", path.display()));
        let other = "{\n    \"mcpServers\": {\n        \"zeta\": {}\n    },\n    \"aFirst\": 1\n}";
        std::fs::write(&path, other).unwrap();
        mcp_json(&path, "/k").unwrap();
        let after = std::fs::read_to_string(&path).unwrap();
        assert_eq!(after, "{\n    \"mcpServers\": {\n        \"zeta\": {},\n        \"kelvin\": {\n          \"command\": \"/k\",\n          \"args\": [\"mcp\"]\n        }\n    },\n    \"aFirst\": 1\n}");
        let fresh = path.with_file_name("fresh.json");
        mcp_json(&fresh, "/k").unwrap();
        assert_eq!(std::fs::read_to_string(&fresh).unwrap(), "{\n  \"mcpServers\": {\n    \"kelvin\": {\n      \"command\": \"/k\",\n      \"args\": [\"mcp\"]\n    }\n  }\n}\n");
        std::fs::write(&path, "{\"theme\": \"dark\"}").unwrap();
        mcp_json(&path, "/k").unwrap();
        let after: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(after, json!({ "theme": "dark", "mcpServers": { "kelvin": { "command": "/k", "args": ["mcp"] } } }));
        std::fs::write(&path, "// comment\n{}").unwrap();
        assert!(mcp_json(&path, "/k").unwrap_err().cause.contains("nothing was written"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "// comment\n{}");
    }

    #[test]
    fn a_users_skill_is_kept_unless_forced_and_then_backed_up() {
        let dir = crate::ax::tests::scratch("skill");
        let path = dir.join("kelvin/SKILL.md");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "my own notes").unwrap();
        let refused = with_skill(&path, "generated", false, || register(&["kelvin-no-such-client"], &[])).unwrap_err();
        assert!(refused.cause.contains("nothing was installed"), "{}", refused.cause);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "my own notes");
        let unregistered = with_skill(&path, "generated", true, || register(&["kelvin-no-such-client"], &[])).unwrap_err();
        assert!(unregistered.cause.contains("could not run kelvin-no-such-client") && unregistered.cause.contains("nothing was installed"), "{}", unregistered.cause);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "my own notes");
        assert!(!path.with_extension("md.bak").exists());
        let wrote = write_skill(&path, "generated", Skill::Theirs("my own notes".to_owned())).unwrap();
        assert!(wrote.contains("SKILL.md.bak"), "{wrote}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "generated");
        assert_eq!(std::fs::read_to_string(path.with_extension("md.bak")).unwrap(), "my own notes");
        write_skill(&path, "newer", Skill::Theirs("generated".to_owned())).unwrap();
        assert_eq!(std::fs::read_to_string(path.with_extension("md.bak")).unwrap(), "my own notes");
        assert_eq!(std::fs::read_to_string(path.with_extension("md.bak2")).unwrap(), "generated");
        assert_eq!(write_skill(&path, "newer", Skill::Current).unwrap(), format!("kept {}, already current", path.display()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_earlier_kelvin_skill_is_replaced_without_force_and_kept_as_a_backup() {
        let dir = crate::ax::tests::scratch("skill-earlier");
        let path = dir.join("kelvin/SKILL.md");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let skill = super::super::shell::skill();
        let shipped = [
            "Read, check, picture, compare and edit KiCad designs with the kelvin CLI. Use for any task on a .kicad_pro file.",
            "Use for any task on a KiCad design (.kicad_pro, .kicad_pcb, .kicad_sch, .kicad_sym, .kicad_mod): reading or editing a board.",
            "KiCad designs through the kelvin shell commands, for when the kelvin MCP tools (open, do, render, search) are not connected.",
        ];
        for (at, description) in shipped.iter().enumerate() {
            let earlier = format!("---\nname: kelvin\ndescription: {description}\n---\n\n# Kelvin\nold tools and a line its user added\n");
            std::fs::write(&path, &earlier).unwrap();
            let done = with_skill(&path, &skill, false, || Ok("registered".to_owned())).unwrap();
            let backup = path.with_extension(if at == 0 { "md.bak".to_owned() } else { format!("md.bak{}", at + 1) });
            assert_eq!(done[1], format!("wrote {}, the old one is {}", path.display(), backup.display()));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), skill);
            assert_eq!(std::fs::read_to_string(&backup).unwrap(), earlier);
        }
        let api = path.with_file_name("kelvin.d.ts");
        assert!(!api.exists());
        for (name, heading) in [("design", "New design"), ("settings", "Project setup"), ("routing", "Routing and repair"), ("delivery", "Deliver")] {
            let file = format!("kelvin-{name}.md");
            assert!(skill.contains(&file));
            let text = std::fs::read_to_string(path.with_file_name(file)).unwrap();
            assert!(text.contains(&format!("## {heading}\n")));
            assert!(!text.contains("## Simulation\n"));
        }
        std::fs::write(&api, "/**\n * The Kelvin script API\n */\n// outdated").unwrap();
        with_skill(&path, &skill, false, || Ok("registered".to_owned())).unwrap();
        assert_eq!(std::fs::read_to_string(&api).unwrap(), kelvin_plugins::reference::TYPES);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_users_edit_to_an_installed_type_file_is_kept_as_a_backup() {
        let dir = crate::ax::tests::scratch("skill-types");
        let path = dir.join("kelvin/SKILL.md");
        write_skill(&path, "generated", Skill::Absent).unwrap();
        let combined = path.with_file_name("kelvin-workflows.md");
        std::fs::write(&combined, "# Kelvin workflows\nold workflows").unwrap();
        std::fs::write(path.with_file_name("kelvin.d.ts"), kelvin_plugins::reference::TYPES).unwrap();
        write_skill(&path, "generated", Skill::Current).unwrap();
        assert_eq!(std::fs::read_to_string(combined).unwrap(), super::super::shell::workflows());
        for name in ["kelvin.d.ts", kelvin_plugins::operation_types::FILE_NAME] {
            let installed = path.with_file_name(name);
            let shipped = std::fs::read_to_string(&installed).unwrap();
            std::fs::write(&installed, "my own types").unwrap();
            write_skill(&path, "generated", Skill::Current).unwrap();
            assert_eq!(std::fs::read_to_string(&installed).unwrap(), shipped);
            assert_eq!(std::fs::read_to_string(path.with_file_name(format!("{name}.bak"))).unwrap(), "my own types");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_private_config_keeps_its_link_its_mode_and_a_backup() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::ax::tests::scratch("linked");
        let dotfiles = dir.join("dotfiles/mcp.json");
        let link = dir.join(".cursor/mcp.json");
        std::fs::create_dir_all(dotfiles.parent().unwrap()).unwrap();
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        let before = "{\n  \"mcpServers\": {\n    \"other\": { \"env\": { \"API_KEY\": \"secret\" } }\n  }\n}\n";
        std::fs::write(&dotfiles, before).unwrap();
        std::fs::set_permissions(&dotfiles, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink("../dotfiles/mcp.json", &link).unwrap();
        let told = mcp_json(&link, "/k").unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "{told}");
        let after: Value = serde_json::from_str(&std::fs::read_to_string(&dotfiles).unwrap()).unwrap();
        assert_eq!(after["mcpServers"]["kelvin"], json!({ "command": "/k", "args": ["mcp"] }));
        assert_eq!(after["mcpServers"]["other"]["env"]["API_KEY"], "secret");
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dotfiles), 0o600);
        let backup = link.with_extension("json.bak");
        assert!(told.ends_with(&format!("the old one is {}", backup.display())), "{told}");
        assert_eq!((std::fs::read_to_string(&backup).unwrap().as_str(), mode(&backup)), (before, 0o600));
        let left: Vec<_> = std::fs::read_dir(dotfiles.parent().unwrap()).unwrap().flatten().map(|entry| entry.file_name()).collect();
        assert_eq!(left, [std::ffi::OsString::from("mcp.json")]);
        let skill = dir.join("skills/kelvin/SKILL.md");
        std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
        std::fs::write(dir.join("dotfiles/SKILL.md"), "mine").unwrap();
        std::os::unix::fs::symlink("../../dotfiles/SKILL.md", &skill).unwrap();
        write_skill(&skill, "generated", Skill::Theirs("mine".to_owned())).unwrap();
        assert!(std::fs::symlink_metadata(&skill).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_to_string(dir.join("dotfiles/SKILL.md")).unwrap(), "generated");
        std::fs::write(&dotfiles, before).unwrap();
        std::fs::set_permissions(&dotfiles, std::fs::Permissions::from_mode(0o400)).unwrap();
        let refused = mcp_json(&link, "/k").unwrap_err();
        assert!(refused.cause.contains("read-only"), "{}", refused.cause);
        assert_eq!((std::fs::read_to_string(&dotfiles).unwrap().as_str(), mode(&dotfiles)), (before, 0o400));
        assert!(!link.with_extension("json.bak2").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

}
