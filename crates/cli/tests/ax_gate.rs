use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

const OUTLINE: &str = r#"(gr_rect (start 90 90) (end 150 140) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts") (uuid "aaaaaaaa-0000-4000-8000-0000000000e1"))"#;

const TRACK: &str = r#"(segment (start 100 100) (end 140 100) (width 0.25) (layer "F.Cu") (net 1) (uuid "aaaaaaaa-0000-4000-8000-0000000000b1"))"#;

const SOURCE: &str = r#"(footprint "Connector:Source" (layer "F.Cu") (at 100 110) (uuid "aaaaaaaa-0000-4000-8000-0000000000f1")
	(property "Reference" "J1" (at 0 -3) (layer "F.SilkS"))
	(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net "VCC") (pintype "power_out") (uuid "aaaaaaaa-0000-4000-8000-0000000000a1")))"#;

const SUPPLY: &str = r#"(footprint "Connector:Supply" (layer "F.Cu") (at 100 110) (uuid "aaaaaaaa-0000-4000-8000-0000000000f2")
	(property "Reference" "J1" (at 0 -3) (layer "F.SilkS"))
	(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net "VCC") (pintype "power_out") (uuid "aaaaaaaa-0000-4000-8000-0000000000a2"))
	(pad "2" smd rect (at 0 3) (size 1 1) (layers "F.Cu") (net "GND") (pintype "power_out") (uuid "aaaaaaaa-0000-4000-8000-0000000000a3")))
(footprint "Package_Test:Chip" (layer "F.Cu") (at 120 110) (uuid "aaaaaaaa-0000-4000-8000-0000000000f3")
	(property "Reference" "U1" (at 0 -3) (layer "F.SilkS"))
	(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net "VCC") (pintype "power_in") (uuid "aaaaaaaa-0000-4000-8000-0000000000a4"))
	(pad "2" smd rect (at 0 3) (size 1 1) (layers "F.Cu") (net "GND") (pintype "power_in") (uuid "aaaaaaaa-0000-4000-8000-0000000000a5")))"#;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kelvin-ax-gate-{name}-{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn board(dir: &Path, name: &str, items: &str) {
    let text = format!(
        "(kicad_pcb\n\t(version 20260206)\n\t(generator \"pcbnew\")\n\t(generator_version \"10.0\")\n\t(general (thickness 1.6))\n\t(paper \"A4\")\n\t(layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))\n\t(net 0 \"\")\n\t(net 1 \"A\")\n\t{OUTLINE}\n\t{items}\n)\n"
    );
    std::fs::write(dir.join(name), text).unwrap();
}

fn kelvin(dir: &Path, args: &str) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_kelvin"))
        .current_dir(dir)
        .arg("ax")
        .args(args.split_whitespace())
        .env("KELVIN_OFFLINE", "1")
        .env_remove("KELVIN_LEVEL")
        .output()
        .unwrap();
    (output.status.code().unwrap_or(-1), String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap())
}

fn json(dir: &Path, args: &str, code: i32) -> Value {
    let (exit, out, err) = kelvin(dir, &format!("{args} --json"));
    assert_eq!(exit, code, "{args}: {out}{err}");
    serde_json::from_str(&out).unwrap_or_else(|error| panic!("{args}: {error}: {out}{err}"))
}

#[test]
fn contract_check_fail_on_exits_three_when_the_drc_did_not_run() {
    let dir = folder("unread");
    board(&dir, "b.kicad_pcb", "");
    std::fs::write(dir.join("b.kicad_dru"), "(version 1)\n(rule broken (constraint no_such_constraint))\n").unwrap();
    for scope in ["", " --box 80,80,160,150"] {
        for mode in ["error", "warning"] {
            let args = format!("check --project b.kicad_pcb --fail-on {mode}{scope}");
            let (code, out, err) = kelvin(&dir, &args);
            assert_eq!(code, 3, "{args}: {out}{err}");
            assert!(err.contains("not checked: DRC incomplete"), "{args}: {err}");
            assert!(out.contains("unread:"), "{args}: {out}");
        }
        let reply = json(&dir, &format!("check --project b.kicad_pcb --fail-on error{scope}"), 3);
        assert!(reply["unread"].as_str().is_some_and(|why| why.starts_with("DRC incomplete")), "{reply}");
    }
    for ungated in ["check --project b.kicad_pcb", "check --project b.kicad_pcb --fail-on never"] {
        let (code, out, err) = kelvin(&dir, ungated);
        assert_eq!((code, err.as_str()), (0, ""), "{ungated}: {out}");
    }
    std::fs::remove_file(dir.join("b.kicad_dru")).unwrap();
    let (code, out, err) = kelvin(&dir, "check --project b.kicad_pcb --fail-on warning");
    assert_eq!((code, err.as_str()), (0, ""), "a board that was checked and is clean passes: {out}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn contract_review_fail_on_gates_on_the_severity_of_the_findings() {
    let dir = folder("review");
    board(&dir, "warning.kicad_pcb", SUPPLY);
    board(&dir, "advisory.kicad_pcb", SOURCE);
    board(&dir, "clean.kicad_pcb", "");
    for (name, warnings, advisories) in [("warning", 1, 0), ("advisory", 0, 1), ("clean", 0, 0)] {
        let reply = json(&dir, &format!("review --project {name}.kicad_pcb"), 0);
        assert_eq!((&reply["warnings"], &reply["advisories"]), (&Value::from(warnings), &Value::from(advisories)), "{name}: {reply}");
    }
    for (name, mode, expected) in [
        ("warning", "never", 0),
        ("warning", "error", 1),
        ("warning", "warning", 1),
        ("advisory", "error", 0),
        ("advisory", "warning", 1),
        ("clean", "error", 0),
        ("clean", "warning", 0),
    ] {
        for format in ["", " --json"] {
            let args = format!("review --project {name}.kicad_pcb --fail-on {mode}{format}");
            let (code, out, err) = kelvin(&dir, &args);
            assert_eq!(code, expected, "{args}: {out}{err}");
        }
    }
    let (code, _, err) = kelvin(&dir, "review --project clean.kicad_pcb --fail-on loud");
    assert_eq!(code, 2, "{err}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn contract_render_without_out_never_replaces_a_picture() {
    let dir = folder("render");
    board(&dir, "b.kicad_pcb", TRACK);
    std::fs::write(dir.join("kelvin-render.png"), "the user's own file").unwrap();
    for expected in ["kelvin-render-2.png", "kelvin-render-3.png"] {
        let reply = json(&dir, "render --project b.kicad_pcb --size 200", 0);
        assert_eq!(reply["png"], expected, "{reply}");
        assert!(std::fs::read(dir.join(expected)).unwrap().starts_with(b"\x89PNG"), "{expected}");
    }
    assert_eq!(std::fs::read_to_string(dir.join("kelvin-render.png")).unwrap(), "the user's own file");
    let reply = json(&dir, "render --project b.kicad_pcb --size 200 --out kelvin-render.png", 0);
    assert_eq!(reply["png"], "kelvin-render.png", "{reply}");
    assert!(std::fs::read(dir.join("kelvin-render.png")).unwrap().starts_with(b"\x89PNG"), "a named --out is replaced");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn contract_diff_without_out_never_replaces_a_picture() {
    let dir = folder("diff");
    board(&dir, "before.kicad_pcb", "");
    board(&dir, "after.kicad_pcb", TRACK);
    std::fs::write(dir.join("kelvin-diff.png"), "the user's own file").unwrap();
    for expected in ["kelvin-diff-2.png", "kelvin-diff-3.png"] {
        let reply = json(&dir, "diff before.kicad_pcb after.kicad_pcb", 0);
        assert_eq!(reply["pictures"][0]["png"], expected, "{reply}");
        assert!(std::fs::read(dir.join(expected)).unwrap().starts_with(b"\x89PNG"), "{expected}");
    }
    assert_eq!(std::fs::read_to_string(dir.join("kelvin-diff.png")).unwrap(), "the user's own file");
    let reply = json(&dir, "diff before.kicad_pcb after.kicad_pcb --out kelvin-diff.png", 0);
    assert_eq!(reply["pictures"][0]["png"], "kelvin-diff.png", "{reply}");
    assert!(std::fs::read(dir.join("kelvin-diff.png")).unwrap().starts_with(b"\x89PNG"), "a named --out is replaced");
    std::fs::remove_dir_all(dir).unwrap();
}
