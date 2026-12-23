use std::path::PathBuf;

use super::*;

fn read(name: &str, function: &str) -> ReadFile {
    let text = format!("%TF.FileFunction,{function}*%\n%FSLAX46Y46*%\n%MOMM*%\nM02*\n");
    let image = read_gerber(text.as_bytes());
    assert!(image.file_function.is_some(), "{function} is not read as a file function");
    ReadFile { name: name.to_owned(), kind: "gerber", bytes: text.len() as u64, skipped: false, ended: true, image: Some(image), messages: Vec::new(), job_files: None }
}

fn found(files: &[(&str, &str)], copper_layers: usize) -> Vec<(&'static str, String, Vec<String>)> {
    let reads: Vec<ReadFile> = files.iter().map(|(name, function)| read(name, function)).collect();
    identity_mismatches(&reads, &Flags::new(), copper_layers).into_iter().map(|one| (one.check, one.detail, one.files)).collect()
}

fn names(found: &[(&'static str, String, Vec<String>)]) -> Vec<&'static str> {
    found.iter().map(|one| one.0).collect()
}

#[test]
fn a_name_that_contradicts_its_file_function_is_named_by_the_class_of_the_contradiction() {
    let cases = [
        ("board.gbs", "Soldermask,Top", "layer_side_differs"),
        ("Gerber_TopSolderMaskLayer.GTS", "Soldermask,Bot", "layer_side_differs"),
        ("job-B_Silkscreen.gbr", "Legend,Top", "layer_side_differs"),
        ("proj_bottom_paste.gbr", "Paste,Top", "layer_side_differs"),
        ("board.gbl", "Copper,L2,Top", "layer_side_differs"),
        ("board-F_Cu.gbr", "Copper,L1,Inr", "layer_side_differs"),
        ("board.gto", "Copper,L1,Top", "file_function_differs"),
        ("board.gbl", "Soldermask,Bot", "file_function_differs"),
        ("board-Edge_Cuts.gbr", "Copper,L1,Top", "file_function_differs"),
        ("board-In1_Cu.gbr", "Copper,L3,Inr", "copper_position_differs"),
    ];
    for (name, function, check) in cases {
        let one = found(&[(name, function)], 4);
        assert_eq!(names(&one), [check], "{name} declaring {function}: {one:?}");
        assert_eq!(one[0].2, [name]);
        assert!(one[0].1.contains(name) && one[0].1.contains(function), "{}", one[0].1);
    }
}

#[test]
fn swapped_files_are_one_problem_naming_both_with_their_evidence() {
    let masks = found(&[("t-F_Mask.gts", "Soldermask,Bot"), ("t-B_Mask.gbs", "Soldermask,Top")], 2);
    assert_eq!(names(&masks), ["layer_side_differs"], "{masks:?}");
    assert_eq!(masks[0].2, ["t-F_Mask.gts", "t-B_Mask.gbs"]);
    for part in ["swapped: ", "t-F_Mask.gts is named for the front solder mask (.gts, F_Mask), its file function says Soldermask,Bot", "t-B_Mask.gbs is named for the back solder mask (.gbs, B_Mask), its file function says Soldermask,Top"] {
        assert!(masks[0].1.contains(part), "{part:?} missing from {}", masks[0].1);
    }
    let inner = found(&[("x-In1_Cu.gbr", "Copper,L3,Inr"), ("x-In2_Cu.gbr", "Copper,L2,Inr")], 4);
    assert_eq!(names(&inner), ["copper_position_differs"], "{inner:?}");
    assert!(inner[0].1.contains("swapped: ") && inner[0].1.contains("x-In1_Cu.gbr") && inner[0].1.contains("x-In2_Cu.gbr"), "{}", inner[0].1);
    let one_way = found(&[("x-In1_Cu.gbr", "Copper,L3,Inr"), ("x-In2_Cu.gbr", "Copper,L3,Inr")], 4);
    assert_eq!(names(&one_way), ["copper_position_differs"], "{one_way:?}");
    assert!(!one_way[0].1.contains("swapped"), "{}", one_way[0].1);
    assert_eq!(one_way[0].2, ["x-In1_Cu.gbr"]);
}

#[test]
fn unrelated_vendor_names_and_ambiguous_names_are_never_read_as_a_layer() {
    let cases = [
        ("rev_b_mask.gbr", "Soldermask,Top"),
        ("front_view_mask.gbr", "Soldermask,Bot"),
        ("top_bottom_mask.gbr", "Soldermask,Top"),
        ("mask_top_copper.gbr", "Soldermask,Bot"),
        ("topography-mask.gbr", "Soldermask,Bot"),
        ("backplane_top.gbr", "Copper,L2,Bot"),
        ("bottom.gbr", "Soldermask,Top"),
        ("silkscreen.gbr", "Copper,L1,Top"),
        ("layer-1.gbr", "Copper,L1,Top"),
        ("board.gbr", "Legend,Bot"),
        ("t-F_Mask.gbs", "Soldermask,Bot"),
        ("t-F_Cu.gbl", "Copper,L1,Top"),
        ("board.gbs", "Glue,Bot"),
        ("board.gbs", "Other,Note"),
        ("board.gtl", "Plated,1,2,PTH"),
        ("board.gm1", "Copper,L1,Top"),
        ("board-F_Fab.gbr", "Soldermask,Bot"),
    ];
    for (name, function) in cases {
        let one = found(&[(name, function)], 4);
        assert!(one.is_empty(), "{name} declaring {function}: {one:?}");
    }
}

const MASKED: [(&str, &str); 2] = [(r#"(25 "Edge.Cuts" user)"#, r#"(5 "F.SilkS" user "F.Silkscreen") (1 "F.Mask" user) (3 "B.Mask" user) (25 "Edge.Cuts" user)"#), (r#"(layers "F.Cu" "B.Cu") (net 1 "A")"#, r#"(layers "F.Cu" "B.Cu" "F.Mask" "B.Mask") (net 1 "A")"#)];

fn loose(test: &str) -> (Engine, PathBuf) {
    let file = crate::testing::scratch(test).join("t.kicad_pcb");
    let board = MASKED.iter().fold(DRILLED.to_owned(), |board, (from, to)| board.replace(from, to));
    std::fs::write(&file, board).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    value(go(&mut engine, "return kelvin.fab({folder: 'fab', drc: false, refill: false})", Mode::Apply));
    let dir = engine.design().dir.clone();
    let job = std::fs::read_dir(dir.join("fab")).unwrap().map(|entry| entry.unwrap().path()).find(|path| path.extension().is_some_and(|extension| extension == "gbrjob")).expect("a job file");
    std::fs::remove_file(job).unwrap();
    let reply = check(&mut engine);
    assert_eq!(reply["ok"], true, "{reply:#}");
    (engine, dir)
}

fn check(engine: &mut Engine) -> Value {
    value(go(engine, "return kelvin.fab.check({folder: 'fab', compact: true})", Mode::Apply))
}

fn declare(dir: &Path, name: &str, from: &str, to: &str) {
    let path = dir.join("fab").join(name);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(from), "{name} has no {from}");
    std::fs::write(&path, text.replace(from, to)).unwrap();
}

fn flagged(reply: &Value) -> Vec<(String, Value)> {
    reply["files"].as_array().expect("files").iter().map(|one| (one["file"].as_str().expect("a name").to_string(), one["checks"].clone())).collect()
}

#[test]
fn a_loose_package_whose_mask_files_declare_each_others_side_is_not_clean() {
    let (mut engine, dir) = loose("fab-identity-masks");
    declare(&dir, "t-F_Mask.gts", "Soldermask,Top", "Soldermask,Bot");
    declare(&dir, "t-B_Mask.gbs", "Soldermask,Bot", "Soldermask,Top");
    let reply = check(&mut engine);
    assert_eq!(checks(&reply), ["layer_side_differs"], "{reply:#}");
    assert_eq!(flagged(&reply), [("t-B_Mask.gbs".to_string(), json!(["layer_side_differs"])), ("t-F_Mask.gts".to_string(), json!(["layer_side_differs"]))], "{reply:#}");
    let detail = reply["problems"][0]["detail"].as_str().unwrap();
    assert!(detail.contains("swapped: ") && detail.contains("t-B_Mask.gbs is named for the back solder mask (.gbs, B_Mask), its file function says Soldermask,Top"), "{detail}");
}

#[test]
fn a_loose_package_whose_copper_files_declare_each_others_side_is_not_clean() {
    let (mut engine, dir) = loose("fab-identity-copper");
    declare(&dir, "t-F_Cu.gtl", "Copper,L1,Top", "Copper,L2,Bot");
    declare(&dir, "t-B_Cu.gbl", "Copper,L2,Bot", "Copper,L1,Top");
    let reply = check(&mut engine);
    assert_eq!(checks(&reply), ["layer_side_differs"], "{reply:#}");
    assert_eq!(flagged(&reply), [("t-B_Cu.gbl".to_string(), json!(["layer_side_differs"])), ("t-F_Cu.gtl".to_string(), json!(["layer_side_differs"]))], "{reply:#}");
}

#[test]
fn a_loose_package_whose_silkscreen_and_mask_declare_each_others_function_is_not_clean() {
    let (mut engine, dir) = loose("fab-identity-kinds");
    declare(&dir, "t-F_Silkscreen.gto", "Legend,Top", "Soldermask,Top");
    declare(&dir, "t-F_Mask.gts", "Soldermask,Top", "Legend,Top");
    let reply = check(&mut engine);
    assert_eq!(checks(&reply), ["file_function_differs"], "{reply:#}");
    assert_eq!(flagged(&reply), [("t-F_Mask.gts".to_string(), json!(["file_function_differs"])), ("t-F_Silkscreen.gto".to_string(), json!(["file_function_differs"]))], "{reply:#}");
}
