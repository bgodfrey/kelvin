use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use kelvin_engine::core::Engine;
use kelvin_engine::pcb::board_matches_after_reload;
use kelvin_engine::pcb::export::archive;
use serde_json::Value;

use super::super::delivery;
use super::super::fab::rebuild;
use super::{MAX_FILE_BYTES, problem};

const REPORTS: [&str; 4] = ["-report.json", "-preflight.png", "-top.png", "-bottom.png"];
const SHOWN: usize = 4;

pub(in super::super) struct Proof {
    pub(in super::super) status: &'static str,
    pub(in super::super) preflight: Vec<Value>,
    pub(in super::super) differing: Vec<String>,
    check: &'static str,
    pub(in super::super) why: String,
}

impl Proof {
    fn unchecked(check: &'static str, why: String) -> Self {
        Self { status: "unchecked", preflight: Vec::new(), differing: Vec::new(), check, why }
    }

    pub(super) fn problem(&self) -> Option<Value> {
        let fix = match self.check {
            "board_preflight" => "fix the failed preflight rows, save, then deliver to a new folder",
            "preflight_incomplete" => "make every preflight check able to run, then deliver to a new folder",
            _ => "deliver to a new folder from the saved design",
        };
        (self.status != "passed").then(|| problem(self.check, self.why.clone(), fix.to_owned()))
    }

    pub(super) fn drc_run(&self) -> Option<bool> {
        self.preflight.iter().find(|row| row["check"] == "drc").map(|row| !not_run(row))
    }
}

fn not_run(row: &Value) -> bool {
    row["detail"].as_str().is_some_and(|detail| detail.starts_with("not checked"))
}

fn listed<'a>(names: impl Iterator<Item = &'a String>) -> String {
    names.take(SHOWN).map(String::as_str).collect::<Vec<_>>().join(", ")
}

fn undated(bytes: &[u8]) -> Vec<u8> {
    let mut plain = bytes.to_vec();
    for line in plain.split_mut(|&byte| byte == b'\n') {
        let start = line.trim_ascii_start();
        let date = if start.starts_with(b"G04 Created by KiCad ") || start.starts_with(b"; DRILL file KiCad ") {
            start.windows(6).position(|part| part == b" date ").map(|i| &start[i + 6..])
        } else {
            [b"%TF.CreationDate,".as_slice(), b"G04 #@! TF.CreationDate,", b"; #@! TF.CreationDate,", br#""CreationDate": "#]
                .into_iter().find_map(|prefix| start.strip_prefix(prefix)).map(|rest| rest.strip_prefix(b"\"").unwrap_or(rest))
        };
        let Some(date) = date else { continue };
        let offset = line.len() - date.len();
        if date.len() >= 19 && date[4] == b'-' && date[7] == b'-' && matches!(date[10], b'T' | b' ') && date[13] == b':' && date[16] == b':' {
            let zone = date.len() >= 25 && matches!(date[19], b'+' | b'-') && date[22] == b':'
                && date[20..22].iter().chain(&date[23..25]).all(u8::is_ascii_digit);
            if zone {
                line[offset + 19] = b'+';
            }
            let length = if zone { 25 } else { 19 };
            for byte in &mut line[offset..offset + length] {
                if byte.is_ascii_digit() {
                    *byte = b'0';
                }
            }
        }
    }
    plain
}

fn comparable(files: BTreeMap<String, Vec<u8>>) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    for (name, bytes) in files {
        match name.ends_with(".zip").then(|| archive::unzip(&bytes)).flatten() {
            Some(members) => {
                for (member, data) in members {
                    let key = format!("{name}/{member}");
                    if found.insert(key.clone(), undated(&data)).is_some() {
                        found.insert(format!("{key} (twice)"), Vec::new());
                    }
                }
            }
            None => {
                found.insert(name, undated(&bytes));
            }
        }
    }
    found
}

fn delivered(folder: &Path, house: bool) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut files = BTreeMap::new();
    for name in delivery::package(folder).map_err(|failure| failure.cause)?.into_keys() {
        let hidden = name.rsplit('/').next().is_some_and(|file| file.starts_with('.'));
        if hidden || house && !name.contains('/') && REPORTS.iter().any(|end| name.ends_with(end)) {
            continue;
        }
        let mut bytes = Vec::new();
        std::fs::File::open(folder.join(&name)).and_then(|file| file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)).map_err(|error| format!("{name}: {error}"))?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(format!("{name} is over the size limit"));
        }
        files.insert(name, bytes);
    }
    Ok(files)
}

pub(in super::super) fn prove(engine: &Engine, folder: &Path) -> Option<Proof> {
    let args = match delivery::recorded_args(folder)? {
        Ok(args) => args,
        Err(why) => return Some(Proof::unchecked("receipt_unreadable", format!("{} cannot be read: {why}", delivery::MANIFEST))),
    };
    let rebuilt = match rebuild(engine, &args) {
        Ok(rebuilt) => rebuilt,
        Err(failure) => return Some(Proof::unchecked("preflight_incomplete", format!("the saved design could not be exported again to compare: {}", failure.cause))),
    };
    let house = rebuilt.files.keys().any(|name| name.starts_with("gerbers/"));
    let found = match delivered(folder, house) {
        Ok(found) => comparable(found),
        Err(why) => return Some(Proof::unchecked("delivery_differs", why)),
    };
    let wanted = comparable(rebuilt.files);
    let mut differing: Vec<String> = wanted.iter().filter(|(name, bytes)| found.get(*name) != Some(*bytes)).map(|(name, _)| name.clone()).collect();
    differing.extend(found.keys().filter(|name| !wanted.contains_key(*name)).cloned());
    let failing: Vec<&Value> = rebuilt.preflight.iter().filter(|row| row["status"] == "FAIL").collect();
    let rows = failing.iter().map(|row| format!("{}: {}", row["check"].as_str().unwrap_or_default(), row["detail"].as_str().unwrap_or_default())).collect::<Vec<_>>();
    let (status, check, why) = if !differing.is_empty() {
        ("unchecked", "delivery_differs", format!("files that differ from a new export of the saved design: {} ({} in all)", listed(differing.iter()), differing.len()))
    } else if failing.is_empty() {
        ("passed", "", String::new())
    } else if failing.iter().all(|row| not_run(row)) {
        ("unchecked", "preflight_incomplete", listed(rows.iter()))
    } else {
        ("failed", "board_preflight", listed(rows.iter()))
    };
    Some(Proof { status, preflight: rebuilt.preflight, differing, check, why })
}

fn matches_saved(engine: &Engine, board_path: &Path) -> bool {
    let Ok(saved) = Engine::open(board_path) else { return false };
    let (open, read) = (engine.design(), saved.design());
    saved.load_errors().is_empty()
        && saved.modified().is_empty()
        && read.board.as_ref().is_some_and(|(_, board)| board.current_variant == open.pcb().current_variant && board_matches_after_reload(open.pcb(), board))
        && read.drc_rules == open.drc_rules
        && saved.project.as_ref().map(|project| &project.file) == engine.project.as_ref().map(|project| &project.file)
}

pub(super) fn unsaved_problem(engine: &Engine, board_path: &Path, sources: &[std::path::PathBuf]) -> Option<Value> {
    if matches_saved(engine, board_path) {
        return None;
    }
    let pending = engine.modified().contains(&kelvin_engine::core::DocId::Board) || engine.settings_modified();
    let changed = !pending || engine.disk_changes().iter().any(|path| sources.contains(path));
    Some(if changed {
        problem("changed_on_disk", "the board, project or rules file on disk changed and differs from the open design".to_string(), "open the project again, then run the fab export again".to_string())
    } else {
        problem("unsaved_design", "the open board or its settings have unsaved changes; the package was compared with the design in memory".to_string(), "save the design, then run the fab export again".to_string())
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::{Map, json};

    use crate::Mode;
    use crate::policy::Level;
    use crate::tests::{go, value};

    use super::super::super::delivery::publish_package;
    use super::*;

    #[test]
    fn dates_can_change_but_a_coordinate_or_bom_value_on_a_line_with_a_date_marker_cannot() {
        let original = b"%TF.CreationDate,2026-12-16T19:12:30+01:00*%X001300Y010002D03*\n";
        let later = b"%TF.CreationDate,2026-12-16T19:13:45+01:00*%X001300Y010002D03*\n";
        let shifted = b"%TF.CreationDate,2026-12-16T19:13:45+01:00*%X001301Y010002D03*\n";
        assert_eq!(undated(original), undated(later));
        assert_ne!(undated(original), undated(shifted));
        assert_ne!(undated(b"R1,CreationDate,10k"), undated(b"R1,CreationDate,20k"));
    }

    const BOARD: &str = r#"(kicad_pcb (version 20260206) (generator "pcbnew") (generator_version "10.0") (general (thickness 1.6)) (paper "A4") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user)) (gr_rect (start 100 100) (end 140 130) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts") (uuid "11111111-1111-1111-1111-111111111111")) (via (at 120 115) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (uuid "33333333-3333-3333-3333-333333333333")))"#;
    const TRACK: &str = r#" (segment (start 101 101) (end 110 101) (width 0.4) (layer "F.Cu") (uuid "44444444-4444-4444-4444-444444444444")))"#;
    const SHORT: &str = r#"
    (footprint "X" (layer "F.Cu")  (uuid "77777777-0000-4000-8000-000000000011") (at 105 110) (property "Reference" "U1" (at 0 0 0) (layer "F.SilkS") (uuid "77777777-0000-4000-8000-000000000012")) (pad "1" smd rect (at 0 0) (size 0.3 0.3) (layers "F.Cu") (net "A") (uuid "77777777-0000-4000-8000-000000000013")))
    (footprint "X" (layer "F.Cu")  (uuid "77777777-0000-4000-8000-000000000021") (at 120 110.3) (property "Reference" "U2" (at 0 0 0) (layer "F.SilkS") (uuid "77777777-0000-4000-8000-000000000022")) (pad "1" smd rect (at 0 0) (size 0.3 0.3) (layers "F.Cu") (net "B") (uuid "77777777-0000-4000-8000-000000000023")))
    (segment (start 105 110) (end 120 110) (width 0.5) (layer "F.Cu") (net "A") (uuid "55555555-5555-5555-5555-555555555555")) (segment (start 105 110.3) (end 120 110.3) (width 0.5) (layer "F.Cu") (net "B") (uuid "66666666-6666-6666-6666-666666666666")))"#;
    const SCHEMATIC: &str = r#"(kicad_sch (version 20260306) (generator "eeschema") (generator_version "10.0") (uuid "22222222-2222-2222-2222-222222222222") (paper "A4") (lib_symbols) (sheet_instances (path "/" (page "1"))))"#;

    fn with(extra: &str) -> String {
        format!("{}{extra}", &BOARD[..BOARD.len() - 1])
    }

    fn project(name: &str, board: &str, schematic: bool) -> (Engine, PathBuf) {
        let dir = crate::testing::scratch(name);
        let file = dir.join("t.kicad_pcb");
        std::fs::write(&file, board).unwrap();
        std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
        if schematic {
            std::fs::write(dir.join("t.kicad_sch"), SCHEMATIC).unwrap();
        }
        let engine = Engine::open(&file).unwrap();
        let root = engine.design().dir.clone();
        (engine, root)
    }

    fn deliver(engine: &Engine, house: &str) -> Result<Value, crate::error::Failure> {
        let args: Map<String, Value> = [("folder", json!("fab")), ("view3d", json!(false)), ("house", json!(house))].into_iter().map(|(key, value)| (key.to_owned(), value)).collect();
        publish_package(engine, Level::Project, &args, "test-source", || Ok(()))
    }

    fn checked(engine: &mut Engine) -> Value {
        value(go(engine, "return kelvin.fab.check({folder: 'fab'})", Mode::Apply))
    }

    fn found(reply: &Value) -> Vec<&str> {
        reply["problems"].as_array().expect("problems").iter().filter_map(|one| one["check"].as_str()).collect()
    }

    fn recorded(folder: &Path) {
        std::fs::write(folder.join("delivery.json"), json!({ "options": ["kicad", false, true, false, []] }).to_string()).unwrap();
    }

    #[test]
    fn a_delivery_from_before_a_copper_edit_no_longer_passes() {
        for house in ["kicad", "jlcpcb"] {
            let (engine, dir) = project(&format!("receipt-stale-{house}"), BOARD, true);
            deliver(&engine, house).unwrap();
            std::fs::write(dir.join("t.kicad_pcb"), with(TRACK)).unwrap();
            let reply = checked(&mut Engine::open(&dir.join("t.kicad_pcb")).unwrap());
            assert_eq!(reply["ok"], false, "{house}: {reply:#}");
            assert_ne!(reply["board_preflight"], "passed", "{house}: {reply:#}");
            assert!(found(&reply).contains(&"delivery_differs"), "{house}: {reply:#}");
        }
    }

    #[test]
    fn a_rewritten_report_cannot_claim_a_passed_preflight() {
        let (mut engine, dir) = project("receipt-report", &with(SHORT), true);
        value(go(&mut engine, "return kelvin.fab({folder: 'fab', house: 'jlcpcb', refill: false, view3d: false})", Mode::Apply));
        let report = dir.join("fab/t-jlcpcb-report.json");
        let mut claimed: Value = serde_json::from_slice(&std::fs::read(&report).unwrap()).unwrap();
        claimed["board_preflight"] = json!("passed");
        claimed["counts"] = json!({ "fail": 0 });
        claimed["checks"] = json!([]);
        std::fs::write(&report, claimed.to_string()).unwrap();
        assert_eq!(checked(&mut engine)["board_preflight"], "unchecked");
    }

    #[test]
    fn a_rewritten_file_and_record_are_neither_passed_nor_reused() {
        let (mut engine, dir) = project("receipt-rewritten", BOARD, true);
        let first = deliver(&engine, "kicad").unwrap();
        let folder = dir.join(first["export"]["folder"].as_str().unwrap());
        let copper = folder.join("t-F_Cu.gtl");
        let text = std::fs::read_to_string(&copper).unwrap().replace("M02*", "%ADD19C,0.500000*%\nD19*\nX101000000Y-101000000D03*\nM02*");
        std::fs::write(&copper, &text).unwrap();
        let record = folder.join("delivery.json");
        let mut manifest: Value = serde_json::from_slice(&std::fs::read(&record).unwrap()).unwrap();
        manifest["files"]["t-F_Cu.gtl"] = json!(kelvin_engine::project::backup::sha256_hex(text.as_bytes()));
        std::fs::write(&record, manifest.to_string()).unwrap();
        let reply = checked(&mut engine);
        assert_eq!((&reply["ok"], &reply["board_preflight"]), (&json!(false), &json!("unchecked")), "{reply:#}");
        assert_eq!(found(&reply), ["delivery_differs"], "{reply:#}");
        let refused = deliver(&engine, "kicad").expect_err("a rewritten package is not reused").to_string();
        assert!(refused.contains("no longer verifies"), "{refused}");
    }

    #[test]
    fn a_record_beside_a_failing_or_unverifiable_design_is_not_an_approval() {
        for (name, board, schematic, status, check) in [
            ("receipt-short", with(SHORT), true, "failed", "board_preflight"),
            ("receipt-board-only", BOARD.to_owned(), false, "unchecked", "preflight_incomplete"),
        ] {
            let (mut engine, dir) = project(name, &board, schematic);
            value(go(&mut engine, "return kelvin.fab({folder: 'fab', refill: false})", Mode::Apply));
            recorded(&dir.join("fab"));
            let reply = checked(&mut engine);
            assert_eq!((&reply["ok"], &reply["board_preflight"]), (&json!(false), &json!(status)), "{name}: {reply:#}");
            assert_eq!(found(&reply), [check], "{name}: {reply:#}");
        }
    }

}
