use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use kelvin_engine::core::Engine;
use kelvin_engine::sch::items::base64_encode;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::Failure;
use crate::outputs::{self, Outputs, Reach};

const OP: &str = "kelvin.blender.open";
const RIG: &str = include_str!("blender_rig.py");
const RENDER_LIMIT: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum Look {
    #[default]
    Porcelain,
    Dark,
    Warm,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BlenderArgs {
    model: String,
    #[serde(default)]
    look: Look,
    #[serde(default)]
    open: bool,
    #[serde(default)]
    render: bool,
    #[serde(default = "samples")]
    samples: u32,
    #[serde(default = "resolution")]
    resolution: [u32; 2],
    #[serde(default = "elevation")]
    elevation: f64,
    #[serde(default = "azimuth")]
    azimuth: f64,
}

fn samples() -> u32 {
    32
}

fn resolution() -> [u32; 2] {
    [1600, 1000]
}

fn elevation() -> f64 {
    38.0
}

fn azimuth() -> f64 {
    -24.0
}

fn installed() -> Option<PathBuf> {
    if let Some(chosen) = std::env::var_os("KELVIN_BLENDER") {
        return Some(PathBuf::from(chosen)).filter(|path| path.is_file());
    }
    let mut places = Vec::new();
    if cfg!(target_os = "macos") {
        let inside = "Blender.app/Contents/MacOS/Blender";
        places.push(Path::new("/Applications").join(inside));
        places.extend(std::env::var_os("HOME").map(|home| Path::new(&home).join("Applications").join(inside)));
    }
    if cfg!(windows) {
        let root = std::env::var_os("ProgramFiles").map_or_else(|| PathBuf::from("C:/Program Files"), PathBuf::from).join("Blender Foundation");
        let mut versions: Vec<PathBuf> = std::fs::read_dir(root).into_iter().flatten().flatten().map(|entry| entry.path().join("blender.exe")).collect();
        versions.sort();
        places.extend(versions.into_iter().rev());
    }
    let name = if cfg!(windows) { "blender.exe" } else { "blender" };
    places.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths).map(|dir| dir.join(name)));
    places.into_iter().find(|path| path.is_file())
}

fn script(model: &Path, args: &BlenderArgs) -> String {
    let look = match args.look {
        Look::Porcelain => "porcelain",
        Look::Dark => "dark",
        Look::Warm => "warm",
    };
    let config = json!({
        "model": model.display().to_string(),
        "look": look,
        "samples": args.samples,
        "resolution": args.resolution,
        "elevation": args.elevation,
        "azimuth": args.azimuth,
    });
    RIG.replace("__CONFIG_B64__", &base64_encode(config.to_string().as_bytes()))
}

fn render(blender: &Path, script: &Path, picture: &Path, factory: bool) -> Result<String, Failure> {
    let failed = |cause: String| Failure::new("Blender could not render", OP, cause, "run the script in Blender to see its messages");
    let log = picture.with_extension("log");
    let out = std::fs::File::create(&log).map_err(|error| failed(error.to_string()))?;
    let err = out.try_clone().map_err(|error| failed(error.to_string()))?;
    let _ = std::fs::remove_file(picture);
    let mut child = kelvin_engine::command_line::without_a_window(&mut Command::new(blender))
        .args(factory.then_some("--factory-startup"))
        .args(["--background", "--python-exit-code", "7", "--python"])
        .arg(script)
        .arg("--")
        .arg("--render")
        .arg(picture)
        .args(factory.then_some("--cpu"))
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .spawn()
        .map_err(|error| failed(format!("{}: {error}", blender.display())))?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| failed(error.to_string()))? {
            break status;
        }
        if started.elapsed() > RENDER_LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(failed(format!("the render took longer than {} s and was stopped", RENDER_LIMIT.as_secs())));
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let said = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = std::fs::remove_file(&log);
    let done = said.lines().find(|line| line.starts_with("KELVIN_RENDERED"));
    match done {
        Some(line) if status.success() && picture.is_file() => Ok(line.trim_start_matches("KELVIN_RENDERED").trim().to_owned()),
        _ => {
            let tail: Vec<&str> = said.lines().filter(|line| !line.trim().is_empty()).rev().take(6).collect();
            Err(failed(tail.into_iter().rev().collect::<Vec<_>>().join("\n")))
        }
    }
}

fn launch(blender: &Path, script: &Path) -> Result<(), Failure> {
    let bundle = blender.ancestors().find(|path| path.extension().is_some_and(|extension| extension == "app"));
    let mut command = match bundle {
        Some(app) => {
            let mut command = Command::new("open");
            command.arg("-n").arg("-a").arg(app).arg("--args");
            command
        }
        None => Command::new(blender),
    };
    command.arg("--python").arg(script).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.spawn().map_err(|error| Failure::new("cannot open Blender", OP, format!("{}: {error}", blender.display()), "set KELVIN_BLENDER to the Blender program"))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

pub(crate) fn blender(engine: &Engine, reach: &Reach, may_start: bool, written: &mut Outputs, args: BlenderArgs) -> Result<Value, Failure> {
    let root = outputs::project_dir(engine, OP)?;
    let model = outputs::inside(engine, OP, &args.model)?;
    if !(16..=7680).contains(&args.resolution[0]) || !(16..=4320).contains(&args.resolution[1]) || !(1..=4096).contains(&args.samples) {
        return Err(Failure::example("bad arguments", OP, "resolution is 16x16 to 7680x4320 and samples 1 to 4096", "pass a resolution and samples in those ranges", format!("kelvin.blender.open({{model: {:?}, resolution: [1280, 720], samples: 16}})", args.model)));
    }
    if reach.dry {
        return Ok(json!({ "would_open": args.model }));
    }
    if !may_start && (args.render || (args.open && reach.external)) {
        return Err(Failure::new(
            "not allowed for an attached agent",
            OP,
            "it starts a program on the user's computer",
            "leave render and open out, or write the model file with kelvin.export.model({format: \"pcb3d\"}) and ask the user to open it in Blender",
        ));
    }
    if !model.is_file() {
        return Err(Failure::new("no such model", OP, format!("{} does not exist", args.model), "write it first with kelvin.export.model"));
    }
    let rig = model.with_file_name(format!("{}-blender.py", outputs::stem(&model)));
    let picture = model.with_file_name(format!("{}-blender.png", outputs::stem(&model)));
    for (file, writes) in [(&rig, "py"), (&picture, "png"), (&picture.with_extension("log"), "log")] {
        outputs::confined(engine, OP, file)?;
        outputs::replaceable(engine, OP, file, writes)?;
    }
    written.write(OP, &rig, script(&model, &args).as_bytes())?;
    let found = installed();
    let mut reply = json!({ "script": super::shown(&root, &rig), "blender": found.as_ref().map(|path| path.display().to_string()) });
    let Some(program) = found else {
        reply["note"] = json!("Blender was not found: open the script in Blender yourself (Scripting, Open, Run), or set KELVIN_BLENDER");
        return Ok(reply);
    };
    if args.render {
        let gltf = model.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("glb"));
        written.provisional(OP, &picture)?;
        written.provisional(OP, &picture.with_extension("log"))?;
        let device = render(&program, &rig, &picture, gltf)?;
        written.record(&picture);
        written.picture = std::fs::read(&picture).ok();
        reply["picture"] = json!(super::shown(&root, &picture));
        reply["rendered"] = json!(device);
    }
    if args.open {
        if reach.external {
            launch(&program, &rig)?;
            reply["opened"] = json!(true);
        } else {
            reply["opened"] = json!(false);
            reply["note"] = json!("Blender was not opened: an MCP run opens it only with open: true, and tests and headless runs never do");
        }
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kelvin_engine::sch::items::base64_decode;

    #[test]
    fn a_hostile_model_path_reaches_the_rig_as_data_only() {
        let args: BlenderArgs = serde_json::from_value(json!({ "model": "x" })).unwrap();
        let hostile = "a\"\"\" + __import__('os').system('x') + r\"\"\"\\\"'b\n__CONFIG_B64__\\";
        let made = script(Path::new(hostile), &args);
        let (before, after) = RIG.split_once("__CONFIG_B64__").unwrap();
        assert!(before.ends_with("\nCONFIG = json.loads(base64.b64decode(\"") && after.starts_with("\").decode(\"utf-8\"))"));
        let encoded = made.strip_prefix(before).and_then(|rest| rest.strip_suffix(after)).unwrap();
        assert!(encoded.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"+/=".contains(&byte)), "{encoded}");
        let config: Value = serde_json::from_slice(&base64_decode(encoded).unwrap()).unwrap();
        assert_eq!(config["model"], hostile);
    }
}
