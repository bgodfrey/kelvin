use std::path::PathBuf;

use super::*;

fn gerber(dir: &Path, part: &str) -> PathBuf {
    std::fs::read_dir(dir.join("fab"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.file_name().unwrap().to_string_lossy().contains(part))
        .unwrap_or_else(|| panic!("no {part} file"))
}

fn check(engine: &mut Engine, compact: bool) -> Value {
    value(go(engine, &format!("return kelvin.fab.check({{folder: 'fab', compact: {compact}}})"), Mode::Apply))
}

fn flagged(reply: &Value) -> Vec<(String, Value)> {
    reply["files"].as_array().expect("files").iter().map(|one| (one["file"].as_str().expect("a name").to_string(), one["checks"].clone())).collect()
}

fn name(path: &Path) -> String {
    path.file_name().unwrap().to_string_lossy().into_owned()
}

fn layered(test: &str, board: &str) -> (Engine, PathBuf) {
    let file = crate::testing::scratch(test).join("t.kicad_pcb");
    let board = board
        .replace(r#"(25 "Edge.Cuts" user)"#, r#"(5 "F.SilkS" user "F.Silkscreen") (1 "F.Mask" user) (25 "Edge.Cuts" user)"#)
        .replace(r#"(layers "F.Cu" "B.Cu") (net 1 "A")"#, r#"(layers "F.Cu" "B.Cu" "F.Mask") (net 1 "A")"#);
    std::fs::write(&file, board).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    value(go(&mut engine, "return kelvin.fab({folder: 'fab', drc: false, refill: false})", Mode::Apply));
    let dir = engine.design().dir.clone();
    (engine, dir)
}

#[test]
fn a_truncated_gerber_is_never_clean_and_is_the_only_file_of_the_compact_reply() {
    let (mut engine, dir) = packaged("fab-check-truncated");
    let copper = gerber(&dir, "F_Cu");
    let text = std::fs::read_to_string(&copper).unwrap();
    std::fs::write(&copper, text.replace("M02*", "")).unwrap();
    let reply = check(&mut engine, true);
    assert_eq!(checks(&reply), ["file_truncated"], "{reply:#}");
    assert_eq!(flagged(&reply), [(name(&copper), json!(["file_truncated"]))], "{reply:#}");
}

#[test]
fn a_gerber_the_reader_complains_about_is_not_clean() {
    let (mut engine, dir) = packaged("fab-check-errors");
    let copper = gerber(&dir, "F_Cu");
    let text = std::fs::read_to_string(&copper).unwrap();
    std::fs::write(&copper, text.replace("M02*", "?*\nM02*")).unwrap();
    let reply = check(&mut engine, true);
    assert_eq!(checks(&reply), ["file_errors"], "{reply:#}");
    assert_eq!(flagged(&reply), [(name(&copper), json!(["file_errors"]))], "{reply:#}");
}

#[test]
fn a_file_over_the_size_limit_is_not_clean() {
    let (mut engine, dir) = packaged("fab-check-oversized");
    let extra = std::fs::File::create(dir.join("fab/extra.gbr")).unwrap();
    extra.set_len(MAX_FILE_BYTES + 1).unwrap();
    let reply = check(&mut engine, true);
    assert_eq!(checks(&reply), ["file_skipped"], "{reply:#}");
    assert_eq!(flagged(&reply), [("extra.gbr".to_string(), json!(["file_skipped"]))], "{reply:#}");
}

#[test]
fn a_drill_of_the_wrong_size_is_named_though_the_count_matches() {
    let (mut engine, dir) = packaged("fab-check-drill-size");
    let mut changed = 0;
    for entry in std::fs::read_dir(dir.join("fab")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "drl") {
            let text = std::fs::read_to_string(&path).unwrap();
            changed += usize::from(text.contains("C0.800"));
            std::fs::write(&path, text.replace("C0.800", "C0.900")).unwrap();
        }
    }
    assert_eq!(changed, 1, "one drill file holds the 0.8 mm tool");
    let reply = check(&mut engine, false);
    assert_eq!(checks(&reply), ["drill_size_differs"], "{reply:#}");
}

#[test]
fn a_deleted_silkscreen_is_a_missing_layer() {
    let (mut engine, dir) = layered("fab-check-no-silk", DRILLED);
    assert_eq!(check(&mut engine, false)["problems"], json!([]));
    std::fs::remove_file(gerber(&dir, "F_Silk")).unwrap();
    let reply = check(&mut engine, false);
    assert_eq!(checks(&reply), ["layer_missing", "job_files_differ"], "{reply:#}");
}

#[test]
fn an_emptied_mask_is_an_empty_layer() {
    let (mut engine, dir) = layered("fab-check-empty-mask", DRILLED);
    let mask = gerber(&dir, "F_Mask");
    let header: String = std::fs::read_to_string(&mask).unwrap().lines().filter(|line| line.starts_with("%TF") || line.starts_with("%FS") || line.starts_with("%MO") || line.starts_with("G04")).map(|line| format!("{line}\n")).collect();
    std::fs::write(&mask, format!("{header}M02*\n")).unwrap();
    let reply = check(&mut engine, true);
    assert_eq!(checks(&reply), ["layer_empty"], "{reply:#}");
    assert_eq!(flagged(&reply), [(name(&mask), json!(["layer_empty"]))], "{reply:#}");
}

#[test]
fn a_silkscreen_with_only_hidden_text_is_not_called_empty() {
    let hidden = DRILLED.replace(r#"(at 0 0 0) (layer "F.SilkS")"#, r#"(at 0 0 0) (layer "F.SilkS") (hide yes)"#);
    let (mut engine, _dir) = layered("fab-check-hidden-silk", &hidden);
    let reply = check(&mut engine, false);
    assert_eq!(reply["problems"], json!([]), "{reply:#}");
}

#[test]
fn a_deleted_outline_is_named() {
    let (mut engine, dir) = packaged("fab-check-no-outline");
    std::fs::remove_file(gerber(&dir, "Edge_Cuts")).unwrap();
    let reply = check(&mut engine, false);
    assert_eq!(checks(&reply), ["outline_missing", "job_files_differ"], "{reply:#}");
}

#[test]
fn a_third_copper_layer_in_a_two_layer_package_names_the_unexpected_file() {
    let (mut engine, dir) = layered("fab-unexpected-copper", DRILLED);
    let top = std::fs::read_to_string(gerber(&dir, "F_Cu")).unwrap();
    std::fs::write(dir.join("fab/extra.gbr"), top.replace("Copper,L1,Top", "Copper,L3,Inr")).unwrap();
    let reply = check(&mut engine, true);
    assert_eq!(reply["ok"], false, "{reply:#}");
    assert_eq!(checks(&reply), ["copper_layer_unexpected"], "{reply:#}");
    assert_eq!(flagged(&reply), [("extra.gbr".to_string(), json!(["copper_layer_unexpected"]))]);
}

#[test]
fn conflicting_gerbers_name_both_files_even_when_the_artwork_matches() {
    let (mut engine, dir) = layered("fab-ambiguous-layers", DRILLED);
    for layer in ["Edge_Cuts", "F_Silk", "F_Mask", "F_Cu"] {
        let original = gerber(&dir, layer);
        let extra = dir.join("fab/old.gbr");
        std::fs::copy(&original, &extra).unwrap();
        let reply = check(&mut engine, true);
        let issue = if layer == "F_Cu" { "copper_layer_duplicate" } else { "layer_duplicate" };
        assert_eq!(reply["ok"], false, "{reply:#}");
        assert_eq!(checks(&reply), [issue], "{reply:#}");
        let mut expected = [name(&original), name(&extra)];
        expected.sort();
        assert_eq!(flagged(&reply), expected.map(|file| (file, json!([issue]))), "{reply:#}");
    }
}

#[test]
fn the_copper_side_must_match_the_stack_position_even_without_a_job_file() {
    let (mut engine, dir) = layered("fab-side-conflict", DRILLED);
    std::fs::remove_file(gerber(&dir, ".gbrjob")).unwrap();
    let front = gerber(&dir, "F_Cu");
    let top = std::fs::read_to_string(&front).unwrap();
    assert_eq!(check(&mut engine, true)["ok"], true);
    for side in ["Bot", "Inr"] {
        std::fs::write(&front, top.replace("Copper,L1,Top", &format!("Copper,L1,{side}"))).unwrap();
        let reply = check(&mut engine, true);
        assert_eq!(checks(&reply), ["copper_side_differs"], "{reply:#}");
        assert_eq!(flagged(&reply), [(name(&front), json!(["copper_side_differs"]))]);
    }
}
