use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kelvin_engine::core::{DocId, Engine};
use kelvin_engine::kiid::Kiid;
use kelvin_plugins::{Caller, FILE_NAME, Failure, Invocation, Mode, Plugin, Registry, Runner, Runtime, Scope, Test, listing, outcome, scope_of};
use serde_json::{Map, Value, json};

use crate::strip::Camera;

const USAGE: &str = "usage: kelvin plugin <command>
  list [--project DIR]                      the installed plugins
  scaffold ID [--project DIR|--dir DIR]     a new plugin (default: the user's plugin folder)
      [--name NAME] [--description TEXT] [--python]
  test PLUGIN --board FILE                  run on a copy: errors, DRC delta, before/after PNG
      [--param NAME=VALUE]... [--select R1,C*] [--png OUT.png]
      exit code 3: the script ran and the change adds DRC or ERC errors
  run PLUGIN --board FILE                   run on a design and save it
      [--param NAME=VALUE]... [--select R1,C*] [--preview] [--if-clean]
      Saves only after the design checks pass. Exit 3 means no design save. --if-clean is still accepted.
  preview PLUGIN --board FILE               the live preview of a plugin that has one, drawn over the board
      [--param NAME=VALUE]... [--png OUT.png]
  trust DIR                                 let a plugin of a project run
  untrust DIR                               take that trust back
  api [--operations]                        script API types or generated operation declarations
      --manifest                            every field of kelvin-plugin.toml
      --params PLUGIN                       the params.d.ts of a plugin, from its manifest
      --python [NAME]                       the pcbnew Python package: all of it, a function, class or Class.method
PLUGIN is a plugin folder or the id of an installed or built-in plugin.";

const ADDS_ERRORS: i32 = 3;
const SCAN: &str = include_str!("plugin_scan.py");
const CALLABLES: &str = include_str!("ax/ipc_docs/pcbnew_index.tsv");
const RAISES: &str = include_str!("plugin_raises.tsv");

pub struct Tested {
    pub report: Value,
    pub png: Option<Vec<u8>>,
    pub passed: bool,
    pub new_errors: bool,
}

pub fn test(runner: &Runner, plugin: &Plugin, board: &Path, params: &Map<String, Value>, selection: &[String]) -> Result<Tested, Failure> {
    let mut before = None;
    let mut previewed = None;
    let run = kelvin_plugins::test(runner, plugin, board, params, selection, |engine| {
        before = Camera::of(engine).and_then(|camera| camera.picture(engine).map(|picture| (camera, picture, crate::strip::boxes(engine))));
    })?;
    if plugin.preview.is_some() {
        let mut engine = open(board)?;
        let shown = runner.preview(&mut engine, plugin, params, selection)?;
        previewed = Some((crate::strip::preview(&engine, &shown), shown));
    }
    let Test { plugin, engine, outcome: ran, drc, erc, .. } = &run;
    let changed: Vec<Kiid> = ran.diff.added.iter().chain(&ran.diff.modified).filter_map(|change| Kiid::parse(&change.id)).collect();
    let schematic_sheet = ran.diff.added.iter().chain(&ran.diff.modified).chain(&ran.diff.removed).find_map(|change| {
        let design = engine.design();
        design.documents().into_iter().find(|doc| matches!(doc, DocId::Screen(_)) && design.name(*doc) == change.document)
    });
    let pair = match (schematic_sheet, ran.result.is_ok() && !ran.diff.is_empty()) {
        (_, false) => None,
        (Some(sheet), true) => crate::strip::sheet_pair(&open(board)?, engine, sheet, &changed),
        (None, true) => before.as_ref().and_then(|(camera, picture, old)| camera.picture(engine).map(|after| camera.compare(picture.clone(), after, old, &crate::strip::boxes(engine), &ran.diff))),
    };
    let overlay = previewed.as_ref().and_then(|(png, _)| png.clone());
    let png = crate::strip::compose(
        pair,
        &[("Preview, before the run", overlay), ("What the run produced", ran.outputs.picture.clone())],
    )?;
    let new_errors = [drc, erc].into_iter().flatten().any(|delta| delta.rules.iter().any(|rule| rule.severity == "error" && rule.after > rule.before));
    let passed = ran.result.is_ok();
    let mut report = outcome(ran);
    report["plugin"] = json!(format!("{} {}", plugin.manifest.id, plugin.manifest.version));
    if plugin.manifest.runtime == Runtime::Python
        && let Some(line) = kelvin_plugins::footprint_wizard(&plugin.dir)
    {
        report["footprint_wizard"] = json!(line);
    }
    if plugin.manifest.runtime == Runtime::Python {
        match raising_calls(&plugin.dir) {
            Ok(calls) if calls.is_empty() => {}
            Ok(calls) => report["pcbnew_warnings"] = json!({ "note": "these calls raise when reached: replace or guard them; kelvin plugin api --python NAME describes one", "calls": calls }),
            Err(why) => report["pcbnew_unchecked"] = json!(why),
        }
    }
    report["passed"] = json!(passed);
    if passed && new_errors {
        report["note"] = json!("the plugin ran; the change adds DRC or ERC errors, listed below");
    }
    if let Some((_, shown)) = &previewed {
        report["preview"] = json!({ "shapes": shown.shapes.len(), "facts": shown.facts, "problems": shown.problems });
    }
    for (name, delta) in [("drc", drc), ("erc", erc)] {
        if let Some(delta) = delta {
            let rules: Vec<Value> = delta.rules.iter().map(|rule| json!(rule)).collect();
            let mut value = json!({ "new": delta.new_total, "fixed": delta.fixed_total, "rules": rules });
            if !delta.new.is_empty() {
                value["new_violations"] = json!(delta.new);
            }
            report[name] = value;
        }
    }
    if let Some(stale) = kelvin_plugins::stale_params_types(&plugin.dir, &plugin.manifest) {
        report["params_types"] = json!(format!("{0} is older than the manifest and test does not write it: kelvin plugin api --params {1} > {0}", stale.display(), plugin.dir.display()));
    }
    Ok(Tested { report, png, passed, new_errors })
}

fn python_scan(argument: &[&std::ffi::OsStr], input: &[&str]) -> Result<Vec<u8>, String> {
    let mut command = Command::new(kelvin_plugins::python_program());
    kelvin_engine::offline::tell_child(&mut command);
    let mut child = command
        .args(["-I", "-B", "-c", SCAN])
        .args(argument)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let mut stdin = child.stdin.take().expect("the input is piped");
    let sent = input.iter().try_for_each(|part| stdin.write_all(part.as_bytes()));
    drop(stdin);
    let output = child.wait_with_output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    sent.map_err(|error| error.to_string())?;
    Ok(output.stdout)
}

fn raising_calls(dir: &Path) -> Result<Vec<String>, String> {
    let found = python_scan(&[dir.as_os_str()], &[CALLABLES, RAISES])?;
    serde_json::from_slice(&found).map_err(|error| error.to_string())
}

fn open(board: &Path) -> Result<Engine, Failure> {
    Engine::open(board).map_err(|error| Failure::new("cannot open the design", board.display().to_string(), error.to_string(), "give the path of a .kicad_pcb, .kicad_sch or .kicad_pro file that exists"))
}

pub fn find(argument: &str, project: Option<&Path>) -> Result<Plugin, Failure> {
    let path = Path::new(argument);
    if path.join(FILE_NAME).is_file() {
        return Plugin::load(path, scope_of(path));
    }
    Ok(Registry::new(project).get(argument)?.clone())
}

fn allowed_here(plugin: &Plugin) -> Result<(), String> {
    match plugin.manifest.runtime {
        Runtime::Python => crate::access::shell_allows_programs(&plugin.manifest.id),
        Runtime::Js => Ok(()),
    }
}

#[derive(Default)]
struct Options {
    positional: Vec<String>,
    project: Option<PathBuf>,
    dir: Option<PathBuf>,
    board: Option<PathBuf>,
    name: Option<String>,
    description: String,
    python: bool,
    preview: bool,
    json: bool,
    png: Option<PathBuf>,
    select: Vec<String>,
    params: Map<String, Value>,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let mut value = || words.next().cloned().ok_or_else(|| format!("{word} needs a value"));
        match word.as_str() {
            "--project" => options.project = Some(PathBuf::from(value()?)),
            "--dir" => options.dir = Some(PathBuf::from(value()?)),
            "--board" => options.board = Some(PathBuf::from(value()?)),
            "--name" => options.name = Some(value()?),
            "--description" => options.description = value()?,
            "--png" => options.png = Some(PathBuf::from(value()?)),
            "--python" => options.python = true,
            "--preview" => options.preview = true,
            "--if-clean" => {},
            "--json" => options.json = true,
            "--select" => options.select = value()?.split([',', ' ']).filter(|part| !part.is_empty()).map(str::to_string).collect(),
            "--param" => {
                let text = value()?;
                let (name, value) = text.split_once('=').ok_or_else(|| format!("--param needs NAME=VALUE, found {text:?}"))?;
                options.params.insert(name.to_string(), json!(value));
            }
            flag if flag.starts_with('-') => return Err(format!("unknown option {flag}")),
            _ => options.positional.push(word.clone()),
        }
    }
    Ok(options)
}

fn text(value: &Value) -> String {
    serde_json::to_string(value).expect("a JSON value serializes") + "\n"
}

struct Ran {
    stdout: String,
    code: i32,
}

fn ok(stdout: String) -> Result<Ran, String> {
    Ok(Ran { stdout, code: 0 })
}

fn command(args: &[String]) -> Result<Ran, String> {
    let Some((name, rest)) = args.split_first() else { return Err(USAGE.to_string()) };
    if name == "api" && rest == ["--operations"] {
        return ok(kelvin_plugins::operation_types::declarations());
    }
    if name == "api" && rest == ["--manifest"] {
        return ok(kelvin_plugins::MANIFEST_REFERENCE.to_string());
    }
    if name == "api"
        && let [flag, argument] = rest
        && flag == "--params"
    {
        let plugin = find(argument, std::env::current_dir().ok().as_deref()).map_err(|failure| failure.to_string())?;
        if plugin.manifest.runtime != Runtime::Js {
            return Err(format!("{argument} is a Python plugin: {} types a JavaScript plugin", kelvin_plugins::PARAMS_FILE));
        }
        return ok(kelvin_plugins::params_types(&plugin.manifest));
    }
    if name == "api"
        && let [flag, wanted @ ..] = rest
        && flag == "--python"
        && wanted.len() <= 1
    {
        return ok(crate::ax::ipc_docs::python::api(wanted.first().map(String::as_str))?);
    }
    let options = parse(rest).map_err(|message| format!("{message}\n{USAGE}"))?;
    let argument = || options.positional.first().cloned().ok_or_else(|| format!("{name} needs a plugin\n{USAGE}"));
    let board = || options.board.clone().ok_or_else(|| format!("{name} needs --board FILE\n{USAGE}"));
    let said = |failure: Failure| failure.to_string();
    match name.as_str() {
        "list" => {
            let project = options.project.clone().or_else(|| std::env::current_dir().ok());
            ok(text(&listing(&Registry::new(project.as_deref()))))
        }
        "api" => ok(kelvin_plugins::reference::TYPES.to_string()),
        "scaffold" => {
            let root = options.dir.clone().unwrap_or_else(|| options.project.as_deref().map_or_else(kelvin_plugins::user_plugins, kelvin_plugins::project_plugins));
            let runtime = if options.python { Runtime::Python } else { Runtime::Js };
            let made = kelvin_plugins::scaffold(&root, &argument()?, options.name.as_deref(), &options.description, runtime).map_err(said)?;
            ok(format!("created {}\nfiles: {}\nnext: kelvin plugin test {} --board <board.kicad_pcb> --param refs=R*\n", made.dir.display(), made.files.join(", "), made.dir.display()))
        }
        "trust" => {
            let dir = PathBuf::from(argument()?);
            let plugin = Plugin::load(&dir, Scope::Project).map_err(said)?;
            allowed_here(&plugin)?;
            kelvin_plugins::trust(&dir).map_err(said)?;
            ok(format!("trusted {} at {}\n", plugin.manifest.id, dir.display()))
        }
        "untrust" => {
            let dir = PathBuf::from(argument()?);
            let known = kelvin_plugins::untrust(&dir).map_err(said)?;
            ok(format!("{} {}\n", if known { "no longer trusted:" } else { "was not trusted:" }, dir.display()))
        }
        "test" => {
            let board = board()?;
            let plugin = find(&argument()?, options.project.as_deref().or_else(|| board.parent())).map_err(said)?;
            allowed_here(&plugin)?;
            let mut tested = test(&Runner::new(Caller::User), &plugin, &board, &options.params, &options.select).map_err(said)?;
            if let Some(png) = &tested.png {
                let id = tested.report["plugin"].as_str().unwrap_or("plugin").split(' ').next().unwrap_or("plugin").to_string();
                let path = options.png.clone().unwrap_or_else(|| std::env::temp_dir().join(format!("kelvin-plugin-{id}.png")));
                std::fs::write(&path, png).map_err(|error| format!("{}: {error}", path.display()))?;
                tested.report["strip"] = json!(path.display().to_string());
            }
            let code = match (tested.passed, tested.new_errors) {
                (false, _) => 1,
                (true, true) => ADDS_ERRORS,
                (true, false) => 0,
            };
            Ok(Ran { stdout: text(&tested.report), code })
        }
        "run" => {
            let board = board()?;
            let plugin = find(&argument()?, options.project.as_deref().or_else(|| board.parent())).map_err(said)?;
            allowed_here(&plugin)?;
            let _claim = (!options.preview).then(|| crate::claim::take(&board)).transpose()?;
            let mut engine = open(&board).map_err(said)?;
            let mode = if options.preview { Mode::Preview } else { Mode::Apply };
            let invocation = Invocation { params: &options.params, selection: &options.select, callable: Vec::new(), mode, limits: None, external: true };
            let ran = Runner::new(Caller::User).run(&mut engine, &plugin, invocation).map_err(said)?;
            let mut report = outcome(&ran);
            let mut code = i32::from(ran.result.is_err());
            let save = ran.result.is_ok() && !options.preview && !ran.diff.is_empty();
            let held = save.then(|| crate::cli::gate::refusal(&mut engine)).flatten();
            if let Some(refusal) = held {
                report["not_saved"] = json!(refusal.summary);
                report["gate"] = refusal.fields;
                code = ADDS_ERRORS;
            } else if save {
                let written = engine.save().map_err(|error| error.to_string())?;
                report["saved"] = json!(written.iter().map(|path| path.display().to_string()).collect::<Vec<_>>());
                if !engine.kept_sheets().is_empty() {
                    report["not_written"] = json!(engine.kept_sheets());
                }
            }
            Ok(Ran { stdout: text(&report), code })
        }
        "preview" => {
            let board = board()?;
            let plugin = find(&argument()?, options.project.as_deref().or_else(|| board.parent())).map_err(said)?;
            let mut engine = open(&board).map_err(said)?;
            let shown = Runner::new(Caller::User).preview(&mut engine, &plugin, &options.params, &options.select).map_err(said)?;
            let mut report = json!({ "shapes": shown.shapes.len(), "facts": shown.facts, "problems": shown.problems });
            if let Some(png) = crate::strip::preview(&engine, &shown) {
                let path = options.png.clone().unwrap_or_else(|| std::env::temp_dir().join(format!("kelvin-plugin-{}-preview.png", plugin.manifest.id)));
                std::fs::write(&path, png).map_err(|error| format!("{}: {error}", path.display()))?;
                report["picture"] = json!(path.display().to_string());
            }
            ok(text(&report))
        }
        _ => Err(format!("unknown command {name}\n{USAGE}")),
    }
}

pub fn run(args: &[String]) -> crate::cli::Outcome {
    match command(args) {
        Ok(ran) => crate::cli::Outcome { code: ran.code, stdout: ran.stdout, ..Default::default() },
        Err(message) => crate::cli::Outcome { code: 2, stderr: format!("{message}\n"), ..Default::default() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contract_the_compiled_list_of_raising_pcbnew_calls_matches_the_package() {
        let package = concat!(env!("CARGO_MANIFEST_DIR"), "/../api/python/pcbnew");
        let listed = python_scan(&["--list".as_ref(), package.as_ref()], &[]).unwrap();
        assert_eq!(String::from_utf8(listed).unwrap(), RAISES, "python -I -B -c \"$(cat crates/ax/src/plugin_scan.py)\" --list crates/api/python/pcbnew > crates/ax/src/plugin_raises.tsv");
    }

    #[test]
    fn contract_plugin_test_warns_of_a_raising_call_only_on_a_known_pcbnew_receiver() {
        let dir = std::env::temp_dir().join(format!("kelvin-plugin-scan-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("p.py"),
            "import pcbnew\n\nclass Mine:\n    def Autosize(self):\n        pass\n\ndef run(other):\n    Mine().Autosize()\n    other.Autosize()\n    table = pcbnew.PCB_TABLE(None)\n    table.Autosize()\n",
        )
        .unwrap();
        let found = raising_calls(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found.unwrap(), ["p.py:11: pcbnew.PCB_TABLE.Autosize raises NotImplementedError: PCB_TABLE.Autosize needs the text polygons of each cell: not provided"]);
    }
}
