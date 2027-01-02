use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::install::{self, MCP_SERVERS, Shape};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Mac,
    Windows,
    Linux,
}

impl Os {
    pub fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        }
    }
}

#[derive(Clone, Debug)]
pub struct Machine {
    pub os: Os,
    pub home: PathBuf,
    pub app_data: PathBuf,
    pub claude_config: Option<PathBuf>,
    pub codex_home: Option<PathBuf>,
    pub xdg_config: Option<PathBuf>,
    pub programs: Vec<PathBuf>,
    pub applications: Option<PathBuf>,
}

fn app_data_of(os: Os, home: &Path) -> PathBuf {
    match os {
        Os::Mac => home.join("Library/Application Support"),
        Os::Windows => home.join("AppData/Roaming"),
        Os::Linux => home.join(".config"),
    }
}

impl Machine {
    pub fn at(home: &Path) -> Machine {
        let os = Os::current();
        Machine { os, home: home.to_path_buf(), app_data: app_data_of(os, home), claude_config: None, codex_home: None, xdg_config: None, programs: Vec::new(), applications: None }
    }

    pub fn here() -> Option<Machine> {
        let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        let home = var("HOME").or_else(|| var("USERPROFILE"))?;
        let mut machine = Machine::at(&home);
        match machine.os {
            Os::Windows => machine.app_data = var("APPDATA").unwrap_or(machine.app_data),
            Os::Linux => machine.app_data = var("XDG_CONFIG_HOME").unwrap_or(machine.app_data),
            Os::Mac => {}
        }
        machine.claude_config = var("CLAUDE_CONFIG_DIR");
        machine.codex_home = var("CODEX_HOME");
        machine.xdg_config = var("XDG_CONFIG_HOME");
        machine.programs = search_dirs(std::env::var_os("PATH").as_deref(), Some(&home));
        machine.applications = (machine.os == Os::Mac).then(|| PathBuf::from("/Applications"));
        Some(machine)
    }

    fn opencode_folder(&self) -> PathBuf {
        self.xdg_config.clone().unwrap_or_else(|| self.home.join(".config")).join("opencode")
    }

    pub fn shown(&self, path: &Path) -> String {
        match path.strip_prefix(&self.home) {
            Ok(rest) => format!("~/{}", rest.display()).replace('\\', "/"),
            Err(_) => path.display().to_string(),
        }
    }
}

fn executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata().is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

fn names_of(program: &str) -> Vec<String> {
    if cfg!(windows) { ["exe", "cmd", "bat"].iter().map(|ext| format!("{program}.{ext}")).collect() } else { vec![program.to_owned()] }
}

pub fn search_dirs(path: Option<&OsStr>, home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = path.map(|path| std::env::split_paths(path).collect()).unwrap_or_default();
    if let Some(home) = home {
        dirs.extend([".opencode/bin", ".local/bin", ".claude/local", ".npm-global/bin", ".bun/bin", ".factory/bin"].iter().map(|dir| home.join(dir)));
    }
    if cfg!(unix) {
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].iter().map(PathBuf::from));
    }
    dirs
}

pub fn find_program(program: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    if program.contains(std::path::MAIN_SEPARATOR) || program.contains('/') {
        let path = PathBuf::from(program);
        return executable(&path).then_some(path);
    }
    dirs.iter().flat_map(|dir| names_of(program).into_iter().map(move |name| dir.join(name))).find(|candidate| executable(candidate))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Client {
    ClaudeCode,
    Codex,
    Droid,
    OpenCode,
    Cursor,
    ClaudeDesktop,
    VsCode,
    Windsurf,
    Gemini,
    Zed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    Absent,
    Connected,
    Different(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub client: Client,
    pub found: bool,
    pub link: Link,
    pub writes: Vec<PathBuf>,
}

impl Client {
    pub const ALL: [Client; 10] = [Client::ClaudeCode, Client::Codex, Client::Droid, Client::OpenCode, Client::Cursor, Client::ClaudeDesktop, Client::VsCode, Client::Windsurf, Client::Gemini, Client::Zed];

    pub fn id(self) -> &'static str {
        match self {
            Client::ClaudeCode => "claude-code",
            Client::Codex => "codex",
            Client::Droid => "droid",
            Client::OpenCode => "opencode",
            Client::Cursor => "cursor",
            Client::ClaudeDesktop => "claude-desktop",
            Client::VsCode => "vscode",
            Client::Windsurf => "windsurf",
            Client::Gemini => "gemini",
            Client::Zed => "zed",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Client::ClaudeCode => "Claude Code",
            Client::Codex => "Codex",
            Client::Droid => "Droid",
            Client::OpenCode => "OpenCode",
            Client::Cursor => "Cursor",
            Client::ClaudeDesktop => "Claude Desktop",
            Client::VsCode => "VS Code",
            Client::Windsurf => "Windsurf",
            Client::Gemini => "Gemini CLI",
            Client::Zed => "Zed",
        }
    }

    pub fn named(id: &str) -> Option<Client> {
        Client::ALL.into_iter().find(|client| client.id() == id)
    }

    fn command(self) -> Option<&'static str> {
        match self {
            Client::ClaudeCode => Some("claude"),
            Client::Codex => Some("codex"),
            Client::Droid => Some("droid"),
            Client::OpenCode => Some("opencode"),
            Client::Cursor => Some("cursor"),
            Client::ClaudeDesktop => None,
            Client::VsCode => Some("code"),
            Client::Windsurf => Some("windsurf"),
            Client::Gemini => Some("gemini"),
            Client::Zed => Some("zed"),
        }
    }

    fn application(self) -> Option<&'static str> {
        match self {
            Client::Cursor => Some("Cursor.app"),
            Client::ClaudeDesktop => Some("Claude.app"),
            Client::VsCode => Some("Visual Studio Code.app"),
            Client::Windsurf => Some("Windsurf.app"),
            Client::Zed => Some("Zed.app"),
            Client::ClaudeCode | Client::Codex | Client::Droid | Client::OpenCode | Client::Gemini => None,
        }
    }

    pub fn program(self, machine: &Machine) -> Option<PathBuf> {
        find_program(self.command()?, &machine.programs)
    }

    pub fn config(self, machine: &Machine) -> PathBuf {
        let home = &machine.home;
        match self {
            Client::ClaudeCode => machine.claude_config.as_ref().unwrap_or(home).join(".claude.json"),
            Client::Codex => machine.codex_home.clone().unwrap_or_else(|| home.join(".codex")).join("config.toml"),
            Client::Droid => home.join(".factory/mcp.json"),
            Client::OpenCode => {
                let folder = machine.opencode_folder();
                let commented = folder.join("opencode.jsonc");
                if commented.is_file() { commented } else { folder.join("opencode.json") }
            }
            Client::Cursor => home.join(".cursor/mcp.json"),
            Client::ClaudeDesktop => machine.app_data.join("Claude/claude_desktop_config.json"),
            Client::VsCode => machine.app_data.join("Code/User/mcp.json"),
            Client::Windsurf => home.join(".codeium/windsurf/mcp_config.json"),
            Client::Gemini => home.join(".gemini/settings.json"),
            Client::Zed => match machine.os {
                Os::Windows => machine.app_data.join("Zed/settings.json"),
                Os::Mac | Os::Linux => home.join(".config/zed/settings.json"),
            },
        }
    }

    pub fn skill(self, machine: &Machine) -> Option<PathBuf> {
        let home = &machine.home;
        Some(match self {
            Client::ClaudeCode => match &machine.claude_config {
                Some(folder) => folder.join("skills/kelvin/SKILL.md"),
                None => home.join(".claude/skills/kelvin/SKILL.md"),
            },
            Client::Codex => home.join(".agents/skills/kelvin/SKILL.md"),
            Client::Droid => home.join(".factory/skills/kelvin/SKILL.md"),
            Client::OpenCode => machine.opencode_folder().join("skills/kelvin/SKILL.md"),
            _ => return None,
        })
    }

    fn folder(self, machine: &Machine) -> PathBuf {
        match self {
            Client::ClaudeCode => machine.claude_config.clone().unwrap_or_else(|| machine.home.join(".claude")),
            _ => self.config(machine).parent().map(Path::to_path_buf).unwrap_or_default(),
        }
    }

    pub(super) fn shape(self) -> Shape {
        match self {
            Client::VsCode => Shape { servers: "servers", stdio_type: true, comments: true, command_list: false },
            Client::Zed => Shape { servers: "context_servers", stdio_type: false, comments: true, command_list: false },
            Client::OpenCode => Shape { servers: "mcp", stdio_type: false, comments: true, command_list: true },
            _ => MCP_SERVERS,
        }
    }

    pub fn found(self, machine: &Machine) -> bool {
        self.program(machine).is_some()
            || self.folder(machine).is_dir()
            || self.application().zip(machine.applications.as_ref()).is_some_and(|(name, applications)| applications.join(name).exists())
    }

    pub fn entry_link(self, machine: &Machine, exe: &str) -> Link {
        let Ok(text) = std::fs::read_to_string(self.config(machine)) else { return Link::Absent };
        let entry = match self {
            Client::Codex => codex_entry(&text),
            _ => {
                let shape = self.shape();
                install::parsed(&text, shape).ok().and_then(|config| {
                    let entry = config.get(shape.servers)?.get("kelvin")?;
                    if install::incompatible(entry, shape) {
                        let description = if entry["disabled"] == true { "disabled entry" } else { "non-stdio entry" };
                        return Some((description.to_owned(), Vec::new()));
                    }
                    let words = |key: &str| entry.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>();
                    if shape.command_list {
                        let mut command = words("command").into_iter();
                        return Some((command.next().unwrap_or_default(), command.collect()));
                    }
                    let command = entry.get("command").and_then(Value::as_str).unwrap_or_default().to_owned();
                    Some((command, words("args")))
                })
            }
        };
        match entry {
            None => Link::Absent,
            Some((command, args)) if command == exe && args == ["mcp"] => Link::Connected,
            Some((command, args)) => Link::Different(std::iter::once(command).chain(args).collect::<Vec<_>>().join(" ")),
        }
    }

    pub fn see(self, machine: &Machine, exe: &str, skill: &str) -> Seen {
        let entry = self.entry_link(machine, exe);
        let theirs = self.skill(machine).filter(|path| std::fs::read_to_string(path).is_ok_and(|held| held != skill));
        let link = match (entry, theirs) {
            (Link::Absent, Some(path)) => Link::Different(format!("your own {}", machine.shown(&path))),
            (entry, _) => entry,
        };
        let mut writes = vec![self.config(machine)];
        writes.extend(self.skill(machine));
        Seen { client: self, found: self.found(machine), link, writes }
    }
}

pub(super) fn codex_entry(text: &str) -> Option<(String, Vec<String>)> {
    let doc = text.parse::<toml_edit::Document>().ok()?;
    let entry = doc.get("mcp_servers")?.get("kelvin")?;
    if entry.get("enabled").and_then(toml_edit::Item::as_bool) == Some(false) || entry.get("url").is_some() {
        return Some(("disabled or remote entry".to_owned(), Vec::new()));
    }
    let command = entry.get("command").and_then(toml_edit::Item::as_str).unwrap_or_default();
    let args = entry.get("args").and_then(toml_edit::Item::as_array).map(|args| args.iter().map(|arg| arg.as_str().unwrap_or_default().to_owned()).collect()).unwrap_or_default();
    Some((command.to_owned(), args))
}

pub fn names() -> String {
    let ids: Vec<&str> = Client::ALL.into_iter().map(Client::id).collect();
    let (last, rest) = ids.split_last().expect("there are clients");
    format!("{} or {last}", rest.join(", "))
}

pub fn survey(machine: &Machine, exe: &str, skill: &str) -> Vec<Seen> {
    Client::ALL.into_iter().map(|client| client.see(machine, exe, skill)).collect()
}

#[cfg(test)]
mod tests {
    

    use super::*;
    use crate::ax::install::{connect, disconnect};

    const EXE: &str = "/Applications/Kelvin.app/Contents/MacOS/kelvin";

    fn home(name: &str) -> Machine {
        let dir = crate::ax::tests::scratch(&format!("clients-{name}"));
        Machine::at(&dir)
    }

    fn put(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn removal_keeps_unrelated_entries_comments_and_edits_made_after_confirmation() {
        let machine = home("remove");
        for client in [Client::Cursor, Client::VsCode, Client::Codex] {
            let file = client.config(&machine);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            let old = match client {
                Client::VsCode => "{\"servers\": { /* my entry */ \"other\": {}, \"kelvin\": {\"command\":\"kelvin\",\"args\":[\"mcp\"]}, }}",
                Client::Codex => "# my entry\n[mcp_servers.other]\ncommand = 'other'\n[mcp_servers.kelvin]\ncommand = 'kelvin'\nargs = ['mcp']\n",
                _ => "{\"mcpServers\": {\"kelvin\": {\"command\":\"kelvin\",\"args\":[\"mcp\"]}, \"other\": {}}}",
            };
            std::fs::write(&file, old).unwrap();
            disconnect(&machine, client, "kelvin").unwrap();
            let after = std::fs::read_to_string(&file).unwrap();
            assert_eq!(client.entry_link(&machine, "kelvin"), Link::Absent);
            assert_eq!(std::fs::read_to_string(format!("{}.bak", file.display())).unwrap(), old);
            assert!(after.contains("other") && (client == Client::Cursor || after.contains("my entry")));
            let changed = old.replace("mcp\"", "user\"").replace("'mcp'", "'user'");
            std::fs::write(&file, &changed).unwrap();
            assert!(disconnect(&machine, client, "kelvin").is_err());
            assert_eq!(std::fs::read_to_string(file).unwrap(), changed);
        }
    }

    #[test]
    fn preview_shows_the_text_that_connect_writes() {
        let machine = home("preview");
        for client in Client::ALL {
            let file = client.config(&machine);
            let before = if client == Client::Codex { "# keep\n[other]\nname = 'keep'\n" } else { r#"{"other": {"name": "keep"}}"# };
            put(&file, before);
            let change = install::preview(&machine, client, EXE, "skill").unwrap();
            assert_eq!(change.file, file);
            assert_eq!(change.before, before);
            assert_eq!(read(&file), before);
            connect(&machine, client, EXE, "skill", false).unwrap();
            assert_eq!(change.after, read(&file));
            assert_eq!(client.entry_link(&machine, EXE), Link::Connected);
        }
        let file = Client::Codex.config(&machine);
        put(&file, &format!("[mcp_servers.kelvin]\ncommand = '{EXE}'\nargs = ['mcp']\ntool_timeout_sec = 900\n"));
        connect(&machine, Client::Codex, EXE, "skill", false).unwrap();
        let after = read(&file);
        assert!(after.contains("tool_input_schema_max_bytes = 65536") && after.contains("omit_tools_from") && after.contains("tool_timeout_sec = 900"), "an earlier Codex entry shows the tools whole and keeps the user's own limit: {after}");
    }

    #[test]
    fn zed_settings_keep_their_comments_and_trailing_commas() {
        let machine = home("zed-comments");
        let config = Client::Zed.config(&machine);
        let before = "// Zed settings\n{\n  /* the { look } */\n  \"theme\": \"One\", // mine\n  \"context_servers\": {\n    \"other\": { \"command\": \"x\", },\n  },\n}\n";
        put(&config, before);
        connect(&machine, Client::Zed, EXE, "skill", false).unwrap();
        let after = read(&config);
        for kept in ["// Zed settings", "/* the { look } */", "// mine", "\"other\": { \"command\": \"x\", },"] {
            assert!(after.contains(kept), "{kept} in {after}");
        }
        assert_eq!(Client::Zed.entry_link(&machine, EXE), Link::Connected, "{after}");
        assert_eq!(read(&config.with_extension("json.bak")), before);
        put(&config, "{\n  // nothing yet\n}\n");
        connect(&machine, Client::Zed, EXE, "skill", false).unwrap();
        assert!(read(&config).contains("// nothing yet"));
        assert_eq!(Client::Zed.entry_link(&machine, EXE), Link::Connected);
    }

}
