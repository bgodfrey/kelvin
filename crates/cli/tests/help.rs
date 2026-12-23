use std::path::Path;
use std::process::Command;

use serde_json::Value;

fn run(dir: &Path, args: &str, code: i32) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_kelvin")).current_dir(dir).args(args.split_whitespace()).output().unwrap();
    assert_eq!(output.status.code(), Some(code), "{args}: {output:?}");
    let (reply, other) = if code == 0 { (output.stdout, output.stderr) } else { (output.stderr, output.stdout) };
    assert!(other.is_empty(), "{args}: {other:?}");
    String::from_utf8(reply).unwrap()
}

fn kelvin(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_kelvin"))
        .current_dir(dir)
        .args(args)
        .env("KELVIN_OFFLINE", "1")
        .env_remove("KELVIN_LEVEL")
        .output()
        .unwrap();
    (output.status.code().unwrap_or(-1), String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap())
}

fn empty_folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("kelvin-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir(&dir).unwrap();
    dir
}

const KICAD_PATHS: &str = "version
fp; fp export; fp export svg; fp upgrade
jobset; jobset run
pcb; pcb drc; pcb import; pcb render; pcb upgrade; pcb export
pcb export 3dpdf; pcb export brep; pcb export drill; pcb export dxf; pcb export gencad; pcb export gerbers; pcb export glb
pcb export hpgl; pcb export ipc2581; pcb export ipcd356; pcb export odb; pcb export pdf; pcb export ply; pcb export pos
pcb export ps; pcb export stats; pcb export step; pcb export stl; pcb export stpz; pcb export svg; pcb export u3d
pcb export vrml; pcb export xao
sch; sch erc; sch upgrade; sch export; sch export bom; sch export dxf; sch export hpgl; sch export netlist; sch export pdf
sch export ps; sch export python-bom; sch export svg
sym; sym export; sym export svg; sym upgrade";

const KELVIN_PATHS: &str = "api; api serve; do; render; mcp; mcp --attach
parts; parts import; parts search; parts create-part; parts check; lib; lib import; lib search; lib create-part; lib check
plugin; plugin list; plugin scaffold; plugin test; plugin run; plugin preview; plugin trust; plugin untrust; plugin api
ax search; ax query; ax summary; ax inspect; ax find; ax check; ax review; ax render; ax diff; ax xray; ax setup
fab; fab check; sim; sim netlist; sch sim; sch diff
pcb fab; pcb ibom; pcb stitch; pcb optimize-tracks; pcb autoroute; pcb update; pcb diff; pcb xray; pcb place; pcb plot; pcb models; pcb stackup
pcb vrml; pcb jobfile; pcb drill; pcb export pcb3d; pcb export glb --studio; pcb render --studio";

fn paths(list: &str) -> impl Iterator<Item = &str> {
    list.split([';', '\n']).map(str::trim).filter(|path| !path.is_empty())
}

#[test]
fn contract_every_command_path_answers_help_under_its_own_name_and_writes_nothing() {
    let dir = empty_folder("help");
    for path in paths(KICAD_PATHS).chain(paths(KELVIN_PATHS)) {
        for flag in ["--help", "-h"] {
            let mut args: Vec<&str> = path.split_whitespace().collect();
            args.push(flag);
            let (code, out, err) = kelvin(&dir, &args);
            assert_eq!((code, err.as_str()), (0, ""), "{path} {flag}: {out}");
            let first = out.lines().next().unwrap_or_default().to_lowercase();
            assert!(first.starts_with("usage: ") && first.contains(&format!("kelvin {path}")), "{path} {flag}: {out}");
            assert!(!out.contains("kicad-cli"), "{path} {flag}: {out}");
            if matches!(path, "sym" | "fp") {
                assert!(out.contains("kelvin parts check [LIBRARY.kicad_sym] [FOOTPRINT.kicad_mod] [--symbol NAME] [--json]"), "{out}");
            }
        }
    }
    for args in [
        "ax --help",
        "--help",
        "lib import C1 --help",
        "lib create-part --spec part.json --help",
        "pcb plot --output plot.pdf --layers F.Cu none.kicad_pcb --help",
        "pcb place none.kicad_pcb --help",
        "pcb jobfile --output job.gbrjob none.kicad_pcb --help",
        "pcb vrml --scale 1 --origin 0,0 none.kicad_pcb --help",
        "pcb update none.kicad_pcb --help",
        "pcb export pcb3d -o out.pcb3d none.kicad_pcb --help",
        "plugin scaffold made --dir . --help",
        "mcp none.kicad_pro --help",
        "mcp --attach 1 --help",
    ] {
        let (code, out, err) = kelvin(&dir, &args.split_whitespace().collect::<Vec<_>>());
        assert_eq!((code, err.as_str()), (0, ""), "{args}: {out}");
        assert!(out.contains("kelvin "), "{args}: {out}");
    }
    std::fs::remove_dir(dir).expect("help wrote nothing");
}

#[test]
fn contract_group_and_wrapper_help_names_the_kelvin_options_and_commands() {
    let dir = empty_folder("help-groups");
    assert!(kelvin(&dir, &["--help"]).1.starts_with("Usage: kelvin [--version] [--help]"));
    for (args, needs) in [
        ("--help", &["kelvin sch sim", "kelvin pcb export pcb3d", "kelvin pcb render --studio", "kelvin pcb autoroute"][..]),
        ("pcb --help", &["kelvin pcb autoroute", "kelvin pcb fab", "kelvin pcb export glb --studio"]),
        ("pcb export --help", &["kelvin pcb export pcb3d", "kelvin pcb export glb --studio"]),
        ("pcb export glb --help", &["kelvin pcb export glb --studio"]),
        ("pcb render --help", &["kelvin pcb render --studio"]),
        ("sch --help", &["kelvin sch sim", "kelvin sch diff"]),
        ("fab --help", &["kelvin fab check PROJECT FOLDER"]),
        ("pcb render --studio --help", &["--turntable N", "--bench N", "--width"]),
        ("pcb drill --help", &["--drill-offset X,Y", "--gerber-format-unset", "--excellon-zeros-format"]),
        ("lib create-part --help", &["kelvin lib create-part --spec", "type is one of"]),
        ("plugin --help", &["api [--operations]"]),
        ("plugin api --help", &["kelvin plugin api [--operations]"]),
        ("plugin test --help", &["--param NAME=VALUE", "--png OUT.png"]),
        ("mcp --help", &["--full-tools", "nextCursor", "--attach"]),
        ("mcp --attach=47913 --help", &["[PORT]", "KELVIN_ATTACH_PORT"]),
        ("mcp --attach --help", &["[PORT]", "47913", "KELVIN_ATTACH_PORT"]),
    ] {
        let (code, out, err) = kelvin(&dir, &args.split_whitespace().collect::<Vec<_>>());
        assert_eq!((code, err.as_str()), (0, ""), "{args}: {out}");
        for need in needs {
            assert!(out.contains(need), "{args} does not name {need}: {out}");
        }
    }
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn contract_a_refused_command_line_prints_the_usage_of_the_kelvin_path() {
    let dir = empty_folder("help-refused");
    for (args, usage) in [
        ("pcb drc --nonsense none.kicad_pcb", "Usage: kelvin pcb drc ["),
        ("pcb export gerbers --nonsense none.kicad_pcb", "Usage: kelvin pcb export gerbers ["),
        ("pcb drill --nonsense none.kicad_pcb", "Usage: kelvin pcb drill ["),
        ("pcb vrml --scale 1 --origin 0,0 --nonsense none.kicad_pcb", "Usage: kelvin pcb vrml ["),
        ("pcb drcc", "Usage: kelvin pcb ["),
    ] {
        let (code, out, _) = kelvin(&dir, &args.split_whitespace().collect::<Vec<_>>());
        assert_eq!(code, 1, "{args}: {out}");
        assert!(out.lines().any(|line| line.starts_with(usage)), "{args}: {out}");
    }
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn contract_shell_search_finds_the_commands_that_only_kelvin_has() {
    let dir = empty_folder("help-search");
    for command in ["kelvin pcb fab", "kelvin pcb autoroute", "kelvin pcb export pcb3d", "kelvin pcb export glb --studio", "kelvin sch sim", "kelvin lib", "kelvin plugin"] {
        let (code, out, err) = kelvin(&dir, &["ax", "search", command, "--limit", "1"]);
        assert_eq!(code, 0, "{command}: {err}");
        assert!(out.contains(command) && out.contains("shell"), "{command}: {out}");
    }
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn json_find_accepts_both_positions_and_distinguishes_bad_flags_from_missing_parts() {
    let dir = std::env::temp_dir().join(format!("kelvin-find-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let source = std::path::PathBuf::from(std::env::var_os("KELVIN_REF").unwrap()).join("kicad/demos/stickhub");
    for ext in ["kicad_pro", "kicad_pcb", "kicad_sch"] {
        let file = format!("StickHub.{ext}");
        std::fs::copy(source.join(&file), dir.join(file)).unwrap();
    }
    let json = |args, code| serde_json::from_str::<Value>(&run(&dir, args, code)).unwrap();
    let part = json("ax --json find --kind part --ref U1", 0);
    assert_eq!(part["parts"][0]["ref"], "U1");
    assert_eq!(part, json("ax find --kind part --ref U1 --json", 0));
    let flag = json("ax find --refr U1 --json", 2);
    assert_eq!(flag["error"], "bad_argument");
    assert!(flag["hint"].as_str().unwrap().starts_with("use --ref instead of --refr"));
    let missing = json("ax inspect U999 --json", 1);
    assert_eq!(missing["error"], "not_found");
    assert_eq!(missing["target"], "U999");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn contract_bad_attach_ports_extra_projects_and_repeated_levels_are_refused_without_opening_a_file() {
    let dir = empty_folder("mcp-options");
    for args in ["mcp --attach=0", "mcp --attach=65536", "mcp --attach bad", "mcp --attach 42 other", "mcp a b", "mcp --level read --level=all"] {
        let (code, out, err) = kelvin(&dir, &args.split_whitespace().collect::<Vec<_>>());
        assert_eq!((code, out.as_str()), (2, ""), "{args}: {err}");
        assert!(err.contains("port") || err.contains("usage: kelvin mcp") || err.contains("--level is given twice"), "{args}: {err}");
    }
    std::fs::remove_dir(dir).unwrap();
}
