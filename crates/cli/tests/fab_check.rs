use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

const BOARD: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(generator_version "10.0")
	(general (thickness 1.6))
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(net 0 "")
	(net 1 "A")
	(gr_rect (start 100 100) (end 140 130) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts") (uuid "11111111-1111-1111-1111-111111111111"))
	(segment (start 107.46 110) (end 120 115) (width 0.25) (layer "F.Cu") (net 1) (uuid "22222222-2222-2222-2222-222222222222"))
	(via (at 120 115) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "33333333-3333-3333-3333-333333333333"))
	(footprint "R" (layer "F.Cu") (uuid "44444444-4444-4444-4444-444444444444") (at 110 110)
		(property "Reference" "R1" (at 0 0 0) (layer "F.SilkS") (uuid "55555555-5555-5555-5555-555555555555") (effects (font (size 1 1))))
		(property "Value" "10k" (at 0 1 0) (layer "F.Fab") (uuid "66666666-6666-6666-6666-666666666666") (effects (font (size 1 1))))
		(pad "1" thru_hole circle (at -2.54 0) (size 1.8 1.8) (drill 0.8) (layers "F.Cu" "B.Cu") (net 1 "A") (uuid "77777777-7777-7777-7777-777777777777"))
		(pad "2" thru_hole circle (at 2.54 0) (size 1.8 1.8) (drill 0.8) (layers "F.Cu" "B.Cu") (net 1 "A") (uuid "88888888-8888-8888-8888-888888888888"))
	)
)
"#;

fn kelvin(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kelvin")).current_dir(dir).args(args).env_remove("KELVIN_LEVEL").output().expect("kelvin starts")
}

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kelvin-fab-check-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.kicad_pcb"), BOARD).unwrap();
    std::fs::write(dir.join("t.kicad_pro"), "{}\n").unwrap();
    dir
}

fn exported(name: &str) -> PathBuf {
    let dir = project(name);
    export_files(&dir);
    dir
}

fn export_files(dir: &Path) {
    for command in [["pcb", "export", "gerbers", "-o", "fab/", "t.kicad_pcb"], ["pcb", "export", "drill", "-o", "fab/", "t.kicad_pcb"]] {
        let made = kelvin(dir, &command);
        assert!(made.status.success(), "{command:?}: {}{}", String::from_utf8_lossy(&made.stdout), String::from_utf8_lossy(&made.stderr));
    }
}

fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.insert(path.clone(), std::fs::read(path).unwrap());
            }
        }
    }
    files
}

fn gerber(dir: &Path, part: &str) -> PathBuf {
    std::fs::read_dir(dir.join("fab")).unwrap().map(|entry| entry.unwrap().path()).find(|path| path.file_name().unwrap().to_string_lossy().contains(part)).unwrap_or_else(|| panic!("no {part} file in fab"))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn bare_board_allows_only_a_complete_omission_of_stencils_and_keeps_job_and_copper_checks() {
    let dir = project("bare-board");
    let board = BOARD
        .replace("(25 \"Edge.Cuts\"", "(13 \"F.Paste\" user) (15 \"B.Paste\" user) (25 \"Edge.Cuts\"")
        .replace("(layers \"F.Cu\" \"B.Cu\") (net 1 \"A\")", "(layers \"F.Cu\" \"B.Cu\" \"F.Paste\" \"B.Paste\") (net 1 \"A\")");
    std::fs::write(dir.join("t.kicad_pcb"), board).unwrap();
    export_files(&dir);
    let check = |code, checks: &[&str]| {
        let result = kelvin(&dir, &["fab", "check", ".", "fab", "--bare-board", "--json"]);
        assert_eq!(result.status.code(), Some(code), "{}", text(&result.stderr));
        let report: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["bare_board"], true);
        assert_eq!(report["ok"], code == 0);
        let found: Vec<_> = report["problems"].as_array().unwrap().iter().map(|p| p["check"].as_str().unwrap()).collect();
        assert_eq!(found, checks, "{report}");
    };
    std::fs::remove_file(gerber(&dir, ".gtp")).unwrap();
    check(5, &["layer_missing", "job_files_differ"]);
    std::fs::remove_file(gerber(&dir, ".gbp")).unwrap();
    check(5, &["job_files_differ"]);
    std::fs::remove_file(gerber(&dir, ".gbrjob")).unwrap();
    check(0, &[]);
    let strict = kelvin(&dir, &["fab", "check", ".", "fab", "--json"]);
    assert_eq!(strict.status.code(), Some(5));
    let strict: Value = serde_json::from_slice(&strict.stdout).unwrap();
    assert_eq!(strict["problems"].as_array().unwrap().len(), 2, "{strict}");
    std::fs::remove_file(gerber(&dir, "F_Cu")).unwrap();
    check(5, &["copper_layer_missing"]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn contract_a_clean_package_passes_and_the_check_writes_nothing() {
    let dir = exported("clean");
    let before = snapshot(&dir);
    let checked = kelvin(&dir, &["fab", "check", ".", "fab"]);
    let (shown, error) = (text(&checked.stdout), text(&checked.stderr));
    assert_eq!(checked.status.code(), Some(0), "{shown}{error}");
    assert!(shown.starts_with("fab check PASS") && error.is_empty(), "{shown}{error}");
    let json: Value = serde_json::from_str(&text(&kelvin(&dir, &["fab", "check", ".", "fab", "--json"]).stdout)).expect("--json prints one JSON object");
    assert_eq!((&json["ok"], &json["problems"]), (&Value::Bool(true), &serde_json::json!([])), "{json:#}");
    assert_eq!(snapshot(&dir), before, "a check wrote into the project");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn contract_defects_fail_with_exit_5_and_name_the_offending_files() {
    let dir = exported("defects");
    let copper = gerber(&dir, "F_Cu");
    let copper_name = copper.file_name().unwrap().to_string_lossy().into_owned();
    std::fs::write(&copper, std::fs::read_to_string(&copper).unwrap().replace("M02*", "")).unwrap();
    std::fs::remove_file(gerber(&dir, "B_Cu")).unwrap();
    let before = snapshot(&dir);
    let checked = kelvin(&dir, &["fab", "check", ".", "fab"]);
    let shown = text(&checked.stdout);
    assert_eq!(checked.status.code(), Some(5), "{shown}{}", text(&checked.stderr));
    assert!(shown.starts_with("fab check FAIL"), "{shown}");
    assert!(shown.contains("copper_layer_missing") && shown.contains("file_truncated"), "{shown}");
    assert!(shown.lines().any(|line| line.starts_with("- file_truncated") && line.contains(&copper_name)), "the truncated file is named: {shown}");
    let json: Value = serde_json::from_str(&text(&kelvin(&dir, &["fab", "check", ".", "fab", "--json"]).stdout)).unwrap();
    let checks: Vec<&str> = json["problems"].as_array().unwrap().iter().filter_map(|problem| problem["check"].as_str()).collect();
    assert_eq!((json["ok"].clone(), checks), (Value::Bool(false), vec!["copper_layer_missing", "file_truncated", "job_files_differ"]), "{json:#}");
    assert_eq!(snapshot(&dir), before, "a failing check wrote into the project");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn contract_a_folder_outside_the_project_or_with_shell_and_script_characters_is_refused_without_effects() {
    let dir = exported("refused");
    let outside = project("outside");
    std::fs::create_dir(outside.join("fab")).unwrap();
    let before = snapshot(&dir);
    let absolute = outside.join("fab").to_string_lossy().into_owned();
    let hostile = "fab\"); process.exit(9); (\"";
    for folder in ["../outside", absolute.as_str(), hostile, "fab/../../x", "$(touch pwned)", "`touch pwned`"] {
        let checked = kelvin(&dir, &["fab", "check", ".", folder]);
        assert_eq!(checked.status.code(), Some(3), "{folder}: {}{}", text(&checked.stdout), text(&checked.stderr));
        assert!(checked.stdout.is_empty() && !text(&checked.stderr).is_empty(), "{folder}: {}", text(&checked.stderr));
    }
    assert_eq!(snapshot(&dir), before, "a refused check wrote into the project");
    assert!(!dir.join("pwned").exists() && !Path::new("pwned").exists());
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(outside).unwrap();
}

#[test]
fn contract_a_folder_outside_the_project_is_refused_with_a_next_step_that_works() {
    let dir = project("next-step");
    let outside = exported("next-step-outside");
    let absolute = outside.join("fab").to_string_lossy().into_owned();
    for folder in ["../elsewhere", absolute.as_str(), "fab/../../x"] {
        let checked = kelvin(&dir, &["fab", "check", ".", folder]);
        let shown = text(&checked.stderr);
        assert_eq!(checked.status.code(), Some(3), "{folder}: {shown}");
        assert!(checked.stdout.is_empty(), "{folder}");
        assert!(shown.contains("FOLDER must be inside the project folder") && shown.contains("kelvin fab check . vendor-gerbers"), "{folder}: {shown}");
        assert!(!shown.contains("bad output path") && !shown.contains(&outside.to_string_lossy().into_owned()), "{folder}: {shown}");
    }
    let target = dir.join("vendor-gerbers");
    std::fs::create_dir(&target).unwrap();
    for entry in std::fs::read_dir(outside.join("fab")).unwrap() {
        let path = entry.unwrap().path();
        std::fs::copy(&path, target.join(path.file_name().unwrap())).unwrap();
    }
    let followed = kelvin(&dir, &["fab", "check", ".", "vendor-gerbers"]);
    assert_eq!(followed.status.code(), Some(0), "{}{}", text(&followed.stdout), text(&followed.stderr));
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(outside).unwrap();
}

#[test]
fn a_matching_zip_cannot_clear_a_failed_export_preflight() {
    let dir = project("preflight");
    let made = kelvin(&dir, &["pcb", "fab", "t.kicad_pcb", "--preset", "jlcpcb", "--no-drc", "--no-refill", "-o", "pkg"]);
    assert_eq!(made.status.code(), Some(5), "{}{}", text(&made.stdout), text(&made.stderr));
    let before = snapshot(&dir);
    let result = kelvin(&dir, &["fab", "check", ".", "pkg", "--json"]);
    let report: Value = serde_json::from_slice(&result.stdout).expect("a report");
    assert_eq!(report["zip_check"], "passed");
    assert_eq!(report["folder_check"], "passed");
    assert_eq!(report["board_preflight"], "failed");
    assert_eq!(result.status.code(), Some(5), "{report}");
    assert_eq!(report["ok"], false);
    assert_eq!(report["export_drc_run"], false);
    assert_eq!(report["problems"][0]["check"], "export_preflight");
    assert!(report["problems"][0]["detail"].as_str().unwrap().contains("Silkscreen line width"));
    assert_eq!(snapshot(&dir), before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_moved_hole_or_swapped_drill_tools_fail_even_when_counts_and_diameters_match() {
    let dir = exported("locations");
    let path = gerber(&dir, ".drl");
    let original = std::fs::read_to_string(&path).unwrap();
    let pad = "X107.46Y-110.0";
    let via = "X120.0Y-115.0";
    assert!(original.contains(pad) && original.contains(via));
    for changed in [
        original.replace(pad, "X108.46Y-110.0"),
        original.replace(pad, "TEMP").replace(via, pad).replace("TEMP", via),
        original.replace(pad, "X112.54Y-110.0"),
    ] {
        std::fs::write(&path, changed).unwrap();
        let output = kelvin(&dir, &["fab", "check", ".", "fab", "--json"]);
        let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.status.code(), Some(5), "{reply}");
        assert_eq!(reply["problems"][0]["check"], "drill_geometry_differs");
        assert_eq!(reply["files"][0]["file"], "t.drl");
        assert!(reply["problems"][0]["detail"].as_str().unwrap().contains("107.46"), "{reply}");
    }
    std::fs::write(path, original.replace(pad, "X107.461Y-110.0")).unwrap();
    let rounded = kelvin(&dir, &["fab", "check", ".", "fab"]);
    assert!(rounded.status.success(), "{}", text(&rounded.stdout));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn swapped_copper_job_paths_name_both_the_expected_and_actual_layer() {
    let dir = exported("swapped");
    let path = gerber(&dir, ".gbrjob");
    let original = std::fs::read_to_string(&path).unwrap();
    let swapped = original.replace("t-F_Cu.gtl", "swap").replace("t-B_Cu.gbl", "t-F_Cu.gtl").replace("swap", "t-B_Cu.gbl");
    std::fs::write(path, swapped).unwrap();
    let before = snapshot(&dir);
    let output = kelvin(&dir, &["fab", "check", ".", "fab", "--json"]);
    assert_eq!(output.status.code(), Some(5), "{}", text(&output.stdout));
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    let problem = &reply["problems"][0];
    assert_eq!(problem["check"], "job_files_differ");
    let detail = problem["detail"].as_str().unwrap();
    assert!(detail.contains(r#""t-B_Cu.gbl" (job declares "Copper,L1,Top", file declares "Copper,L2,Bot")"#), "{detail}");
    assert!(detail.contains(r#""t-F_Cu.gtl" (job declares "Copper,L2,Bot", file declares "Copper,L1,Top")"#), "{detail}");
    assert_eq!(snapshot(&dir), before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_stale_job_file_cannot_pass_with_an_otherwise_complete_layer_set() {
    let dir = exported("job");
    let path = gerber(&dir, ".gbrjob");
    let original = std::fs::read_to_string(&path).unwrap();
    for wrong in ["old.gtl", "t-B_Cu.gbl", "../t.kicad_pro"] {
        std::fs::write(&path, original.replace("t-F_Cu.gtl", wrong)).unwrap();
        let output = kelvin(&dir, &["fab", "check", ".", "fab", "--json"]);
        let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.status.code(), Some(5), "{reply}");
        assert_eq!(reply["problems"][0]["check"], "job_files_differ");
        assert_eq!(reply["files"][0]["file"], "t-job.gbrjob");
        assert!(reply["problems"][0]["detail"].as_str().unwrap().contains(wrong), "{reply}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_slot_with_one_wrong_endpoint_fails_but_reversing_the_cut_is_equivalent() {
    let dir = project("slot");
    std::fs::write(dir.join("t.kicad_pcb"), BOARD.replacen("(drill 0.8)", "(drill oval 0.8 1.4)", 1)).unwrap();
    export_files(&dir);
    let path = gerber(&dir, ".drl");
    let original = std::fs::read_to_string(&path).unwrap();
    let forward = "X107.46Y-109.7G85X107.46Y-110.3";
    let reversed = "X107.46Y-110.3G85X107.46Y-109.7";
    assert!(original.contains(forward));
    std::fs::write(&path, original.replace(forward, reversed)).unwrap();
    let check = || kelvin(&dir, &["fab", "check", ".", "fab"]);
    let good = check();
    assert!(good.status.success(), "{}", text(&good.stdout));
    std::fs::write(path, original.replace("Y-110.3", "Y-110.4")).unwrap();
    let bad = check();
    assert_eq!(bad.status.code(), Some(5), "{}", text(&bad.stdout));
    assert!(text(&bad.stdout).contains("slot from (107.46, 109.7) to (107.46, 110.3) mm"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fab_check_detects_a_missing_side_even_when_the_extents_and_end_marker_survive() {
    let dir = exported("open-profile");
    let edge = gerber(&dir, "Edge_Cuts");
    let data = std::fs::read_to_string(&edge).unwrap();
    std::fs::write(&edge, data.replacen("D01*", "D02*", 1)).unwrap();
    let result = kelvin(&dir, &["fab", "check", ".", "fab", "--json"]);
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(result.status.code(), Some(5), "{report}");
    let problems = report["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{report}");
    assert_eq!(problems[0]["check"], "outline_open", "{report}");
    assert!(problems[0].to_string().contains("2 unmatched") && problems[0].to_string().contains("Edge_Cuts"), "{report}");
    std::fs::remove_dir_all(dir).unwrap();
}
