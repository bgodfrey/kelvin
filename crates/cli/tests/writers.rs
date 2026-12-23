use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kelvin-writers-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn kelvin(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_kelvin"))
        .current_dir(dir)
        .args(args)
        .env("KELVIN_OFFLINE", "1")
        .env("KELVIN_PARTS_CACHE", dir.join("cache"))
        .env("KICAD_CONFIG_HOME", dir.join("config"))
        .env_remove("KELVIN_LEVEL")
        .output()
        .unwrap();
    (output.status.code().unwrap_or(-1), String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap())
}

fn two_nets() -> String {
    let pads: String = [(1, "A", 105, 105), (2, "A", 125, 105), (3, "B", 105, 120), (4, "B", 125, 120)]
        .iter()
        .map(|(n, net, x, y)| {
            let code = if *net == "A" { 1 } else { 2 };
            format!(
                "(footprint \"P\" (layer \"F.Cu\") (uuid \"22222222-0000-4000-8000-00000000000{n}\") (at {x} {y}) (property \"Reference\" \"U{n}\" (at 0 0 0) (layer \"F.SilkS\") (uuid \"33333333-0000-4000-8000-00000000000{n}\")) (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net {code} \"{net}\") (uuid \"44444444-0000-4000-8000-00000000000{n}\")))\n"
            )
        })
        .collect();
    format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (net 1 \"A\") (net 2 \"B\")\n(gr_rect (start 100 96) (end 140 130) (stroke (width 0.05) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"11111111-1111-1111-1111-111111111401\"))\n{pads})\n"
    )
}

fn track_plugin(dir: &Path, id: &str, end: [i64; 2]) {
    let (code, out, err) = kelvin(dir, &["plugin", "scaffold", id, "--dir", "."]);
    assert_eq!(code, 0, "{out}{err}");
    let script = format!("kelvin.apply(\"board.add_track\", {{layer: \"F.Cu\", start: [105000000, 105000000], end: {end:?}, width: 250000}});\nreturn {{}};\n");
    std::fs::write(dir.join(id).join("index.js"), script).unwrap();
    let (code, out, err) = kelvin(dir, &["plugin", "trust", id]);
    assert_eq!(code, 0, "{out}{err}");
}

#[test]
fn contract_plugin_test_exits_three_on_new_errors_and_run_if_clean_does_not_save_them() {
    let dir = folder("plugin");
    let board = dir.join("b.kicad_pcb");
    let before = two_nets();
    std::fs::write(&board, &before).unwrap();
    track_plugin(&dir, "bridge", [125_000_000, 120_000_000]);
    track_plugin(&dir, "link", [125_000_000, 105_000_000]);

    let (code, out, err) = kelvin(&dir, &["plugin", "test", "bridge", "--board", "b.kicad_pcb", "--png", "strip.png"]);
    assert_eq!(code, 3, "{out}{err}");
    assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["passed"], json!(true), "{out}");

    for last in ["--if-clean", "--json"] {
        let args = ["plugin", "run", "bridge", "--board", "b.kicad_pcb", last];
        let (code, out, err) = kelvin(&dir, &args);
        assert_eq!(code, 3, "{out}{err}");
        let report: Value = serde_json::from_str(&out).unwrap();
        assert!(report.get("saved").is_none(), "{out}");
        let summary = report["not_saved"].as_str().unwrap();
        assert!(summary.starts_with("new_error: ") && !summary.contains('\n'), "{out}");
        let block = &report["gate"]["blocks"][0];
        assert_eq!(block["no"], json!("new_error"), "{out}");
        assert!(block["differs"][0].as_str().is_some_and(|row| summary.contains(row)), "{out}");
        assert!(block.get("accept").is_none(), "plugin run has no accept flag: {out}");
        assert!(report["gate"]["verify"]["drc"]["worse"][0]["rule"].is_string(), "{out}");
        assert_eq!(std::fs::read_to_string(&board).unwrap(), before, "the board is byte-identical");
    }

    let (code, out, err) = kelvin(&dir, &["plugin", "run", "link", "--board", "b.kicad_pcb", "--if-clean"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(std::fs::read_to_string(&board).unwrap().contains("(segment"), "{out}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn contract_pcb_place_output_holds_the_text_of_the_json_and_never_replaces_a_design() {
    let dir = folder("place");
    let board = two_nets().replacen(r#"(footprint "P" (layer "F.Cu")"#, r#"(footprint "P" (layer "B.Cu")"#, 1);
    std::fs::write(dir.join("b.kicad_pcb"), &board).unwrap();
    let (code, out, err) = kelvin(&dir, &["pcb", "place", "--csv", "b.kicad_pcb"]);
    assert_eq!(code, 0, "{out}{err}");
    let text = serde_json::from_str::<Value>(&out).unwrap()["text"].as_str().unwrap().to_string();
    assert!(text.contains("U1") && text.contains("U4"), "{text}");
    for (side, count, included, excluded) in [("--top", 3, "U4", "U1"), ("--bottom", 1, "U1", "U4")] {
        let (code, out, err) = kelvin(&dir, &["pcb", "place", side, "--csv", "b.kicad_pcb"]);
        assert_eq!(code, 0, "{out}{err}");
        let report = serde_json::from_str::<Value>(&out).unwrap();
        assert_eq!(report["count"], count, "{out}");
        assert!(out.contains(included) && !out.contains(excluded), "{out}");
    }
    let (code, out, err) = kelvin(&dir, &["pcb", "place", "--csv", "b.kicad_pcb", "-o", "pos.csv"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(std::fs::read_to_string(dir.join("pos.csv")).unwrap(), text);
    let (code, out, err) = kelvin(&dir, &["pcb", "place", "--csv", "b.kicad_pcb", "--output", "b.kicad_pcb"]);
    assert_ne!(code, 0, "{out}{err}");
    assert_eq!(std::fs::read_to_string(dir.join("b.kicad_pcb")).unwrap(), board);
    std::fs::remove_dir_all(dir).unwrap();
}
