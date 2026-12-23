use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

const SYMBOL: &str = r#"(kicad_symbol_lib (version 20251024) (generator "test")
  (symbol "Probe" (property "Reference" "J" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (property "Footprint" "Lib:Probe" (at 0 0 0) (effects (font (size 1.27 1.27))))
    (symbol "Probe_1_1" (pin passive line (at -5.08 0 0) (length 2.54)
      (name "S" (effects (font (size 1.27 1.27))))
      (number "1" (effects (font (size 1.27 1.27))))))))"#;
const FOOTPRINT: &str = r#"(footprint "Probe" (layer "F.Cu") (attr smd)
  (fp_rect (start -2 -2) (end 2 2) (stroke (width 0.05) (type default)) (fill no) (layer "F.CrtYd"))
  (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste")))"#;

fn check(dir: &Path, args: &[&str], code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_kelvin"))
        .current_dir(dir)
        .args(["parts", "check", "--json"])
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn pair(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("kelvin-check-pair-{name}-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("Lib.kicad_sym"), SYMBOL).unwrap();
    std::fs::write(dir.join("Probe.kicad_mod"), FOOTPRINT).unwrap();
    dir
}

#[test]
fn a_bad_courtyard_or_pad_layer_cannot_pass_on_the_rescue_layer() {
    let dir = pair("typo");
    let args = ["Probe.kicad_mod"];
    let file = dir.join(args[0]);
    let single = check(&dir, &args, 0);
    assert_eq!(single["compared_numbers"], false);
    assert_eq!(single["checks"]["pads"], 1);
    for (valid, typo, hint) in [
        ("F.CrtYd", "F.CrdYd", "F.CrtYd"),
        ("F.Mask", "F.Msk", "pad \"1\""),
    ] {
        let broken = FOOTPRINT.replace(valid, typo);
        std::fs::write(&file, &broken).unwrap();
        let refused = check(&dir, &args, 3);
        assert_eq!(refused["ok"], false);
        assert!(
            refused["error"].as_str().unwrap().contains(hint),
            "{refused}"
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_pair_must_match_both_the_numbering_and_the_assigned_footprint() {
    let dir = pair("numbers");
    let args = ["Lib.kicad_sym", "Probe.kicad_mod"];
    let valid = check(&dir, &args, 0);
    assert_eq!(valid["ok"], true);
    assert_eq!(valid["link"], "Lib:Probe");
    assert_eq!(valid["compared_numbers"], true);
    let extra = FOOTPRINT.replace("pad \"1\"", "pad \"2\"");
    std::fs::write(dir.join(args[1]), &extra).unwrap();
    let missing = check(&dir, &args, 5);
    assert_eq!(missing["checks"]["pins_without_pad"], json!(["1"]));
    assert_eq!(missing["checks"]["pads_without_pin"], json!(["2"]));
    std::fs::write(dir.join("Other.kicad_mod"), FOOTPRINT).unwrap();
    let wrong = check(&dir, &[args[0], "Other.kicad_mod"], 5);
    assert_eq!(wrong["ok"], false);
    assert_eq!(
        wrong["checks"]["symbol_messages"],
        json!(["the symbol specifies \"Lib:Probe\", the supplied footprint is \"Other\""])
    );
    assert_eq!(std::fs::read_to_string(dir.join(args[0])).unwrap(), SYMBOL);
    assert_eq!(std::fs::read_to_string(dir.join(args[1])).unwrap(), extra);
    std::fs::remove_dir_all(dir).unwrap();
}
