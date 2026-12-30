use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use kelvin_engine::project::pcm::package_plugin_folder;
use serde_json::Value;

use super::{Spawned, python_environments_path, setup_log_path};

const PROBE: &str = r"import importlib.util, site, sys
sys.path.append(site.getusersitepackages())
try:
    import wx, wx.adv, wx.grid
    ready = True
except Exception:
    ready = False
try:
    if not sys.argv[1]: raise ImportError
    sys.path.insert(0, sys.argv[1])
    import pcbnew._runner, pynng
    bridge = True
except Exception:
    bridge = False
print(*sys.version_info[:3], file=sys.stderr)
print(int(ready), file=sys.stderr)
print(int(bridge), file=sys.stderr)
print(int(importlib.util.find_spec('kikit') is not None), file=sys.stderr)";
const PROBE_LIMIT: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probe {
    pub interpreter: PathBuf,
    pub python: Option<(u32, u32, u32)>,
    pub wx: bool,
    pub bridge: bool,
    pub kikit: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Installed {
    pub folder: PathBuf,
    pub ipc_identifier: Option<String>,
    pub min_python: Option<String>,
    pub requirements: Vec<String>,
    pub problem: Option<String>,
    pub programs: Vec<(String, bool)>,
    pub setup: Option<Result<(), String>>,
}

fn start_program(path: &Path, args: &[&std::ffi::OsStr]) -> std::io::Result<Spawned> {
    let mut command = Command::new(path);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    kelvin_engine::command_line::without_a_window(&mut command).spawn().map(Spawned::from_child)
}

fn check_program(path: &Path, args: &[&str]) -> Option<String> {
    let args = args.iter().map(std::ffi::OsStr::new).collect::<Vec<_>>();
    let result = start_program(path, &args).ok()?.finish_timeout(PROBE_LIMIT);
    (result.code == 0).then_some(result.error)
}

pub fn probe(interpreter: &Path, package: Option<&Path>) -> Probe {
    let package = package.and_then(Path::to_str).unwrap_or_default();
    let text = check_program(interpreter, &["-I", "-B", "-c", PROBE, package]).unwrap_or_default();
    let mut lines = text.lines().rev();
    let kikit = lines.next() == Some("1");
    let bridge = lines.next() == Some("1");
    let wx = lines.next() == Some("1");
    let python = lines.next().and_then(parse_version);
    Probe { interpreter: interpreter.to_path_buf(), python, wx, bridge, kikit }
}

pub fn java_major_version() -> Option<u32> {
    let mut paths = vec![PathBuf::from("java")];
    if let Some(home) = std::env::var_os("JAVA_HOME") {
        paths.push(PathBuf::from(home).join("bin").join(if cfg!(windows) { "java.exe" } else { "java" }));
    }
    if cfg!(target_os = "macos") {
        paths.push(PathBuf::from("/opt/homebrew/opt/openjdk/bin/java"));
    }
    paths.into_iter().filter_map(|exe| {
        let out = check_program(&exe, &["-version"])?;
        let version = out.lines().find_map(|line| line.split_once("version \""))?.1;
        version.split(['.', '"', '-']).next()?.parse::<u32>().ok()
    }).max()
}

pub fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    let mut parts = text.split(['.', ' ']).map(str::parse);
    Some((parts.next()?.ok()?, parts.next().and_then(Result::ok).unwrap_or(0), parts.next().and_then(Result::ok).unwrap_or(0)))
}

pub fn scan(third_party: &Path, identifier: &str) -> Option<Installed> {
    let folder = package_plugin_folder(third_party, identifier);
    if !folder.is_dir() {
        return None;
    }
    let mut installed = Installed { folder: folder.clone(), ..Installed::default() };
    if let Err(message) = inspect(&mut installed) {
        installed.problem = Some(message);
    }
    Some(installed)
}

fn inspect(installed: &mut Installed) -> Result<(), String> {
    let folder = &installed.folder;
    let text = match std::fs::read_to_string(folder.join("plugin.json")) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        result => result.map_err(|error| format!("Could not read plugin.json. {error}"))?,
    };
    let manifest: Value = serde_json::from_str(&text).map_err(|error| format!("Invalid plugin.json. {error}"))?;
    let entries = manifest["actions"].as_array().filter(|actions| !actions.is_empty()).ok_or("No actions in plugin.json")?;
    let python = match manifest["runtime"]["type"].as_str() {
        Some("python") => true,
        Some("exec") => false,
        _ => return Err("Unknown plugin runtime".into()),
    };
    for action in entries {
        let entry = action["entrypoint"].as_str().ok_or("Missing action entry point")?;
        if python {
            if !folder.join(entry).is_file() {
                return Err(format!("Missing {entry}"));
            }
        } else {
            installed.programs.push((entry.to_owned(), super::is_file_executable(&folder.join(entry))));
        }
    }
    if python {
        let identifier = manifest["identifier"].as_str().ok_or("Missing plugin identifier")?;
        installed.ipc_identifier = Some(identifier.to_owned());
        installed.min_python = manifest["runtime"]["min_version"].as_str().map(str::to_owned);
        installed.setup = python_environments_path().and_then(|environments| read_log(&setup_log_path(&environments, identifier)));
        match std::fs::read_to_string(folder.join("requirements.txt")) {
            Ok(text) => installed.requirements = text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')).map(str::to_owned).collect(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("Could not read requirements.txt. {error}")),
        }
    }
    Ok(())
}

pub(super) fn read_log(path: &Path) -> Option<Result<(), String>> {
    let text = std::fs::read_to_string(path).ok()?;
    let (first, rest) = text.split_once('\n')?;
    Some(if first == "ok" { Ok(()) } else { Err(rest.trim().to_owned()) })
}
