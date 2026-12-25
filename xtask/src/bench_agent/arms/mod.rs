use std::path::{Path, PathBuf};

pub(crate) const BUILT_IN_TOOLS: &str = "Bash,Read,Write,Edit,Glob,Grep";

const KICAD_MCP_SHA: &str = "1266eb8eb33e68a60c88262eae9b1a3d3495de61";
const KICAD_MCP_TOOLS: u64 = 18;
const KICAD_MCP_TOOLS_LIST_BYTES: usize = 30_111;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Instructions {
    Full,
    None,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Host {
    Any,
    Mini,
}

impl Host {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Host::Any => "any",
            Host::Mini => "mac-mini (manual, needs a GUI session)",
        }
    }
}

pub(crate) struct McpPin {
    pub(crate) name: &'static str,
    pub(crate) sha: &'static str,
    pub(crate) profile: &'static str,
    pub(crate) tools: u64,
    pub(crate) tools_list_bytes: usize,
}

pub(crate) enum McpServer {
    Kelvin,
    KelvinSkill,
    External { name: &'static str, command: PathBuf, args: Vec<String>, env: Vec<(String, String)>, pin: McpPin },
}

pub(crate) struct ArmSpec {
    pub(crate) name: &'static str,
    pub(crate) mcp: Vec<McpServer>,
    pub(crate) path_tools: Vec<(String, String)>,
    pub(crate) skill: Vec<PathBuf>,
    pub(crate) instructions: Instructions,
    pub(crate) note: String,
    pub(crate) claude_flags: Vec<String>,
    pub(crate) host: Host,
}

impl ArmSpec {
    pub(crate) fn needs_kelvin(&self) -> bool {
        self.mcp.iter().any(|server| matches!(server, McpServer::Kelvin | McpServer::KelvinSkill)) || self.path_tools.iter().any(|(name, script)| name == "kelvin" && script.is_empty())
    }

    pub(crate) fn has_skill_tool(&self) -> bool {
        if self.mcp.iter().any(|server| matches!(server, McpServer::KelvinSkill)) {
            return true;
        }
        if self.mcp.iter().any(|server| matches!(server, McpServer::Kelvin)) {
            return self.instructions == Instructions::Full;
        }
        !self.skill.is_empty()
    }

    pub(crate) fn uses_kicad_wrappers(&self) -> bool {
        self.path_tools.iter().any(|(name, _)| name == "kicad-cli" || name == "kipython")
    }

    pub(crate) fn tool_list(&self) -> String {
        if self.has_skill_tool() {
            format!("{BUILT_IN_TOOLS},Skill")
        } else {
            BUILT_IN_TOOLS.to_string()
        }
    }

    pub(crate) fn mcp_names(&self) -> Vec<String> {
        self.mcp
            .iter()
            .map(|server| match server {
                McpServer::Kelvin => "kelvin (installed by kelvin ax setup)".to_string(),
                McpServer::KelvinSkill => "none (the kelvin skill is installed, no MCP server)".to_string(),
                McpServer::External { pin, .. } => format!("{} at {} (profile {}, {} tools)", pin.name, pin.sha, pin.profile, pin.tools),
            })
            .collect()
    }

    pub(crate) fn pin(&self) -> Option<&McpPin> {
        self.mcp.iter().find_map(|server| match server {
            McpServer::External { pin, .. } => Some(pin),
            _ => None,
        })
    }
}

fn stock_sentence(stock: &str) -> String {
    format!("KiCad's stock libraries are in {stock} (footprints, symbols, 3dmodels).")
}

fn kelvin_stock() -> String {
    kelvin_engine::project::env_vars::stock_data_dir().map(|path| path.display().to_string()).unwrap_or_else(|| "not installed".into())
}

fn kicad_stock() -> String {
    crate::kicad_cli::stock().display().to_string()
}

fn guided(note: String) -> String {
    format!("{note} Your tool guide is installed as a project skill.")
}

fn kelvin_note() -> String {
    format!("Your tools: Kelvin, a design engine that reads and writes KiCad 10 files: the kelvin MCP tools (open, do, render, search), and the kelvin shell command on PATH. Do not use KiCad's own programs (kicad-cli, pcbnew), even if you find them. {}", stock_sentence(&kelvin_stock()))
}

fn kelvin_cli_note() -> String {
    format!("Your tools: the kelvin shell commands on PATH (kelvin ax, kelvin pcb and kelvin sch) for reading, checking and exporting a KiCad 10 project, plus reading and editing the project files directly. Do not use KiCad's own programs, even if you find them. {}", stock_sentence(&kelvin_stock()))
}

fn kicad_note(what: &str) -> String {
    format!("Your tools: {what}. Do not use Kelvin, even if you find it. {}", stock_sentence(&kicad_stock()))
}

fn kicad_tools() -> Vec<(String, String)> {
    crate::kicad_cli::agent_wrappers().into_iter().map(|(name, script)| (name.to_string(), script)).collect()
}

fn kelvin_tools() -> Vec<(String, String)> {
    vec![("kelvin".to_string(), String::new())]
}

fn skill_dir(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/bench_agent/arms").join(name)
}

fn flags(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| word.to_string()).collect()
}

fn kicad_mcp_exe() -> PathBuf {
    let root = std::env::var_os("KELVIN_KICAD_MCP_HOME").map(PathBuf::from).unwrap_or_else(|| {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default();
        home.join("kelvin-build/tmp-seat-mac/kicad-mcp").join(KICAD_MCP_SHA)
    });
    if cfg!(windows) {
        root.join("Scripts").join("kicad-mcp-pro.exe")
    } else {
        root.join("bin").join("kicad-mcp-pro")
    }
}

fn kicad_mcp_server() -> McpServer {
    let env: Vec<(String, String)> = crate::kicad_cli::private_environment().into_iter().map(|(name, value)| (name.to_string(), value.display().to_string())).collect();
    let mut env = env;
    env.push(("KICAD_MCP_OPERATING_MODE".to_string(), "write".to_string()));
    McpServer::External {
        name: "kicad-mcp-pro",
        command: kicad_mcp_exe(),
        args: flags(&["--transport", "stdio", "--profile", "build", "--project-dir", "{work}"]),
        env,
        pin: McpPin { name: "oaslananka/kicad-mcp-pro", sha: KICAD_MCP_SHA, profile: "build", tools: KICAD_MCP_TOOLS, tools_list_bytes: KICAD_MCP_TOOLS_LIST_BYTES },
    }
}

pub(crate) fn arms() -> Vec<ArmSpec> {
    let bare_what = "KiCad 10 without its GUI: the kicad-cli program and KiCad's Python with the pcbnew module (kipython script.py), both on PATH, plus reading and editing the project files directly";
    vec![
        ArmSpec { name: "kelvin", mcp: vec![McpServer::Kelvin], path_tools: kelvin_tools(), skill: Vec::new(), instructions: Instructions::Full, note: guided(kelvin_note()), claude_flags: flags(&["--setting-sources", "project"]), host: Host::Any },
        ArmSpec { name: "kelvin-bare", mcp: vec![McpServer::Kelvin], path_tools: kelvin_tools(), skill: Vec::new(), instructions: Instructions::None, note: kelvin_note(), claude_flags: flags(&["--setting-sources", "project"]), host: Host::Any },
        ArmSpec { name: "kelvin-cli", mcp: vec![McpServer::KelvinSkill], path_tools: kelvin_tools(), skill: Vec::new(), instructions: Instructions::None, note: kelvin_cli_note(), claude_flags: flags(&["--setting-sources", "project"]), host: Host::Any },
        ArmSpec { name: "kicad-bare", mcp: Vec::new(), path_tools: kicad_tools(), skill: Vec::new(), instructions: Instructions::None, note: kicad_note(bare_what), claude_flags: flags(&["--setting-sources", "", "--disable-slash-commands"]), host: Host::Any },
        ArmSpec { name: "kicad-skill", mcp: Vec::new(), path_tools: kicad_tools(), skill: vec![skill_dir("kicad-skill")], instructions: Instructions::None, note: guided(kicad_note(bare_what)), claude_flags: flags(&["--setting-sources", "project"]), host: Host::Any },
        ArmSpec { name: "kicad-mcp", mcp: vec![kicad_mcp_server()], path_tools: kicad_tools(), skill: Vec::new(), instructions: Instructions::None, note: kicad_note("KiCad 10 through a connected KiCad MCP server (a public server, pinned for this run), plus the kicad-cli program and KiCad's Python (kipython) on PATH, plus reading and editing the project files directly"), claude_flags: flags(&["--setting-sources", "", "--disable-slash-commands"]), host: Host::Any },
        ArmSpec { name: "kicad-ipc", mcp: Vec::new(), path_tools: kicad_tools(), skill: vec![skill_dir("kicad-skill"), skill_dir("kicad-ipc")], instructions: Instructions::None, note: kicad_note("a running KiCad 10 board editor reached through its IPC API (the kipy Python package), plus the kicad-cli program and KiCad's Python (kipython) on PATH, plus reading and editing the project files directly"), claude_flags: flags(&["--setting-sources", "project"]), host: Host::Mini },
    ]
}

pub(crate) fn names() -> String {
    "kelvin, kelvin-bare, kelvin-cli, kicad-bare, kicad-skill, kicad-mcp, kicad-ipc (kicad is an alias of kicad-bare)".to_string()
}

pub(crate) fn by_name(word: &str) -> Result<ArmSpec, String> {
    let wanted = if word == "kicad" { "kicad-bare" } else { word };
    arms().into_iter().find(|spec| spec.name == wanted).ok_or_else(|| format!("arm {word:?} is not one of {}", names()))
}
