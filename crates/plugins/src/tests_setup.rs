use kelvin_engine::core::{Call, Engine};
use serde_json::{Value, json};

use crate::Outcome;
use crate::tests_agent::{BOARD, go};

fn project(name: &str) -> Engine {
    let dir = crate::testing::scratch(name);
    std::fs::write(dir.join("t.kicad_pcb"), BOARD).unwrap();
    std::fs::write(dir.join("t.kicad_pro"), "{}\n").unwrap();
    let mut engine = Engine::open(&dir.join("t.kicad_pro")).unwrap();
    let call = |command: &str, args: Value| Call { command: command.to_owned(), args };
    engine
        .apply_batch(&[
            call("text_variables.set", json!({ "variables": { "KEEP": "1", "OLD": "2" } })),
            call("board.set_title_block", json!({ "title": "Amp", "company": "Acme" })),
            call("net_classes.set", json!({
                "classes": [{ "name": "Default", "clearance": 200_000, "track_width": 250_000 }, { "name": "Power", "track_width": 500_000, "line_style": 1 }],
                "patterns": [{ "pattern": "VCC", "netclass": "Power" }, { "pattern": "GND", "netclass": "Power" }],
            })),
        ])
        .unwrap();
    engine
}

fn returned(outcome: &Outcome) -> Value {
    match &outcome.result {
        Ok(value) => value.clone().unwrap_or(Value::Null),
        Err(failure) => panic!("{failure}"),
    }
}

fn page(engine: &Engine, page: &str) -> Value {
    engine.query("setup", &json!({ "page": page })).unwrap()
}

fn class<'a>(classes: &'a Value, name: &str) -> &'a Value {
    classes["classes"].as_array().unwrap().iter().find(|class| class["name"] == name).unwrap_or_else(|| panic!("no class {name}: {classes}"))
}

#[test]
fn enabling_artwork_layers_preserves_copper_and_refuses_an_invalid_batch() {
    let mut engine = project("setup-layers");
    let before = page(&engine, "board_layers");
    let invalid = r#"return kelvin.setup({title_block:{title:"Lost"},board_layers:{enable:["F.Mask","Imaginary"]}})"#;
    assert!(go(&mut engine, invalid).result.is_err());
    assert_eq!(page(&engine, "board_layers"), before);
    assert_eq!(page(&engine, "title_block")["title"], "Amp");
    let out = returned(&go(&mut engine, r#"return kelvin.setup({board_layers:{enable:["F.Mask","B.SilkS"]}})"#));
    let layers = out["board_layers"]["enable"].as_array().unwrap();
    for id in ["F.Mask","B.SilkS","F.Cu","B.Cu"] {
        assert!(layers.contains(&json!(id)), "{out}");
    }
    let again = returned(&go(&mut engine, r#"return kelvin.setup(kelvin.setup(["board_layers"]))"#));
    assert_eq!(again, out);
}

#[test]
fn a_setup_patch_changes_what_it_names_and_keeps_the_rest() {
    let mut engine = project("setup-patch");
    let out = returned(&go(
        &mut engine,
        r#"return kelvin.setup({
            text_variables: {OLD: null, NEW: "3", KEEP: undefined},
            title_block: {revision: "B", company: undefined},
            net_classes: {classes: [{name: "Power", clearance_mm: 0.3}, {name: "Signal", track_width: mm(0.15)}], patterns: [{pattern: "GND", netclass: "Signal"}]},
            board_stackup: {items: [{dielectric_id: 1, sublayers: [{thickness: mm(1.2)}]}]},
        })"#,
    ));
    assert_eq!(out["text_variables"], json!({ "KEEP": "1", "NEW": "3" }), "{out}");
    assert_eq!(out["title_block"], json!({ "title": "Amp", "company": "Acme", "revision": "B" }), "{out}");
    let classes = page(&engine, "net_classes");
    let power = class(&classes, "Power");
    assert_eq!((&power["clearance"], &power["track_width"], &power["line_style"]), (&json!(300_000), &json!(500_000), &json!(1)), "{classes}");
    assert_eq!(class(&classes, "Signal")["track_width"], json!(150_000), "{classes}");
    assert_eq!(class(&classes, "Default")["track_width"], json!(250_000), "{classes}");
    assert_eq!(classes["patterns"], json!([{ "pattern": "VCC", "netclass": "Power" }, { "pattern": "GND", "netclass": "Signal" }]));
    let core = out["board_stackup"]["items"].as_array().unwrap().iter().find(|item| item["dielectric_id"] == 1).unwrap_or_else(|| panic!("{out}"));
    assert_eq!(core["sublayers"][0]["thickness"], json!(1_200_000), "{out}");
    assert_eq!(page(&engine, "text_variables")["variables"], json!({ "KEEP": "1", "NEW": "3" }));
    assert_eq!(page(&engine, "title_block")["company"], json!("Acme"));
}

#[test]
fn the_setup_snapshot_written_back_changes_nothing() {
    let mut engine = project("setup-roundtrip");
    let outcome = go(&mut engine, "const now = kelvin.setup(); return [now, kelvin.setup(now)]");
    let out = returned(&outcome);
    assert_eq!(out[0]["constraints"]["min_clearance"], page(&engine, "constraints")["min_clearance"].as_i64().unwrap());
    assert!(out[0]["board_layers"]["enable"].as_array().unwrap().contains(&json!("F.Cu")));
    assert_eq!(out[0], out[1], "{out}");
    assert_eq!(out[0]["title_block"], json!({ "title": "Amp", "company": "Acme" }), "{out}");
    assert_eq!(out[0]["net_classes"]["patterns"].as_array().map(Vec::len), Some(2), "{out}");
    assert_eq!(out[0]["board_stackup"]["copper_layers"], json!(2), "{out}");
    assert!(outcome.diff.is_empty(), "{:?}", outcome.diff);
}

#[test]
fn a_refused_setup_patch_leaves_no_edit_when_the_script_catches_the_refusal() {
    let mut engine = project("setup-refused");
    let before = ["text_variables", "title_block", "net_classes", "board_stackup"].map(|name| page(&engine, name));
    let outcome = go(
        &mut engine,
        r#"const valid = {text_variables: {NEW: "3"}, title_block: {title: "Other"}};
        const refused = (patch) => { try { kelvin.setup(patch); return "applied"; } catch (error) { return error.message; } };
        return [
            refused({...valid, net_classes: {classes: [{name: "Power", track_width: mm(1)}]}, board_stackup: {copper_layers: 3}}),
            refused({...valid, net_classes: {patterns: [{pattern: "VCC", netclass: "Nope"}]}}),
            refused({...valid, net_classes: {replace: true, classes: [{name: "Default"}]}}),
            refused({...valid, net_classes: {replace: true, classes: [{name: "Signal"}], patterns: "all"}}),
        ];"#,
    );
    let out = returned(&outcome);
    assert!(out[0].as_str().unwrap().contains("calls[3] board_stackup.set"), "{out}");
    assert!(out[1].as_str().unwrap().contains("no net class is named \"Nope\""), "{out}");
    assert!(out[2].as_str().unwrap().contains("needs the removed class"), "{out}");
    assert!(out[3].as_str().unwrap().contains("net_classes takes classes and patterns lists"), "{out}");
    assert!(outcome.diff.is_empty(), "{:?}", outcome.diff);
    assert_eq!(["text_variables", "title_block", "net_classes", "board_stackup"].map(|name| page(&engine, name)), before);
}

#[test]
fn net_classes_set_with_preserve_keeps_the_classes_and_patterns_it_leaves_out() {
    let mut engine = project("setup-preserve-omitted");
    let call = |args: Value| Call { command: "net_classes.set".to_owned(), args };
    engine.apply_batch(&[call(json!({ "preserve": true, "classes": [{ "name": "Signal", "track_width": 150_000 }] }))]).unwrap();
    let classes = page(&engine, "net_classes");
    assert_eq!(classes["classes"].as_array().map(Vec::len), Some(3), "{classes}");
    assert_eq!(class(&classes, "Power")["track_width"], 500_000, "{classes}");
    assert_eq!(class(&classes, "Default")["clearance"], 200_000, "{classes}");
    assert_eq!(classes["patterns"].as_array().map(Vec::len), Some(2), "{classes}");
    engine.apply_batch(&[call(json!({ "preserve": true, "classes": [{ "name": "Signal" }], "patterns": [] }))]).unwrap();
    assert_eq!(page(&engine, "net_classes")["patterns"], json!([]));
    let refused = engine.apply_batch(&[call(json!({ "classes": [{ "name": "Signal" }] }))]).unwrap_err().to_string();
    assert!(refused.contains("net_classes.merge"), "{refused}");
}

#[test]
fn replacing_lists_removes_old_assignments_but_preserves_the_retained_class_width() {
    let mut engine = project("setup-replace");
    returned(&go(
        &mut engine,
        r#"return kelvin.setup({
            net_classes: {replace: true, classes: [{name: "Default"}, {name: "Clock", track_mm: 0.4}, {name: "Power"}], patterns: []},
            text_variables: {replace: true, variables: {SITE: "Lab"}},
        })"#,
    ));
    let classes = page(&engine, "net_classes");
    assert_eq!(classes["classes"].as_array().map(Vec::len), Some(3), "{classes}");
    let power = class(&classes, "Power");
    assert_eq!((&power["track_width"], &power["line_style"]), (&json!(500_000), &json!(1)), "{classes}");
    assert_eq!(class(&classes, "Default")["track_width"], 250_000, "{classes}");
    assert_eq!(class(&classes, "Clock")["track_width"], 400_000, "{classes}");
    assert_eq!(classes["patterns"], json!([]), "{classes}");
    assert_eq!(page(&engine, "text_variables")["variables"], json!({ "SITE": "Lab" }));
}

fn stackup(engine: &Engine) -> Vec<Value> {
    let page = page(engine, "board_stackup");
    page["items"].as_array().unwrap().iter().filter(|item| item["enabled"] == true).cloned().collect()
}

fn thicknesses(engine: &Engine) -> Vec<(String, Vec<i64>)> {
    stackup(engine)
        .iter()
        .map(|item| {
            let key = item["layer"].as_str().map_or_else(|| format!("D{}", item["dielectric_id"]), str::to_owned);
            (key, item["sublayers"].as_array().unwrap().iter().map(|one| one["thickness"].as_i64().unwrap()).collect())
        })
        .collect()
}

fn expected(rows: &[(&str, &[i64])]) -> Vec<(String, Vec<i64>)> {
    rows.iter().map(|(key, values)| ((*key).to_owned(), values.to_vec())).collect()
}

#[test]
fn an_invalid_or_mixed_compact_stackup_edits_no_page() {
    let mut engine = project("setup-compact-refused");
    let before = ["text_variables", "board_stackup"].map(|name| page(&engine, name));
    let cases = [
        ("{copper_mm: [0.035, 0.035, 0.035], dielectric_mm: [1, 1]}", "do not make a stackup"),
        ("{copper_mm: [0.035, 0.035], dielectric_mm: [1, 1]}", "do not make a stackup"),
        ("{copper_mm: [0.035, 0.035], dielectric_mm: [0]}", "above 0"),
        ("{copper_mm: [0.035, , 0.035, 0.035], dielectric_mm: [1, 1, 1]}", "above 0"),
        ("{copper_mm: [0.035, 0.035]}", "both lists"),
        ("{dielectric_mm: [1]}", "both lists"),
        ("{copper_mm: [0.035, 0.035], dielectric_mm: [1], items: []}", "do not mix with items"),
        ("{copper_mm: [0.035, 0.035], dielectric_mm: [1], copper_layers: 4}", "copper_layers is 4"),
    ];
    for (patch, cause) in cases {
        let outcome = go(
            &mut engine,
            &format!(r#"try {{ kelvin.setup({{text_variables: {{NEW: "3"}}, board_stackup: {patch}}}); return "applied"; }} catch (error) {{ return error.message; }}"#),
        );
        let out = returned(&outcome);
        assert!(out.as_str().unwrap().contains(cause), "{patch}: {out}");
        assert!(outcome.diff.is_empty(), "{patch}: {:?}", outcome.diff);
    }
    assert_eq!(["text_variables", "board_stackup"].map(|name| page(&engine, name)), before);
}

#[test]
fn a_compact_thickness_never_merges_the_sublayers_of_a_dielectric() {
    let mut engine = project("setup-compact-sublayers");
    returned(&go(&mut engine, "return kelvin.setup({board_stackup: {items: [{dielectric_id: 1, sublayers: [{thickness_mm: 0.5}, {thickness_mm: 0.7}]}]}})"));
    returned(&go(&mut engine, "return kelvin.setup({board_stackup: {copper_mm: [0.05, 0.05], dielectric_mm: [1.2]}})"));
    let kept = expected(&[("F.Cu", &[50_000]), ("D1", &[500_000, 700_000]), ("B.Cu", &[50_000])]);
    assert_eq!(thicknesses(&engine), kept);
    let out = returned(&go(
        &mut engine,
        r#"try { kelvin.setup({board_stackup: {copper_mm: [0.07, 0.07], dielectric_mm: [1.5]}}); return "applied"; } catch (error) { return error.message; }"#,
    ));
    assert!(out.as_str().unwrap().contains("dielectric 1 has 2 sublayers"), "{out}");
    assert_eq!(thicknesses(&engine), kept);
}

#[test]
fn synthesis_never_rewrites_a_profile_another_class_uses_or_erases_its_via_delays() {
    let mut engine = project("setup-impedance-shared");
    returned(&go(
        &mut engine,
        r#"return kelvin.setup({board_stackup: {preset: "jlcpcb-4-7628"}, net_classes: {classes: [{name: "Bus"}, {name: "Link"}]},
            impedance_targets: [{netclass: "Bus", ohms: 90, type: "differential", gap: mm(0.15)}]})"#,
    ));
    let names = ["net_classes", "tuning_profiles"];
    let before = names.map(|name| page(&engine, name));
    let out = returned(&go(
        &mut engine,
        r#"try { kelvin.setup({impedance_targets: [{netclass: "Link", ohms: 90, type: "differential", gap: mm(0.25)}]}); return "applied"; } catch (error) { return error.message; }"#,
    ));
    assert!(out.as_str().unwrap().contains("also used by Bus"), "{out}");
    assert_eq!(names.map(|name| page(&engine, name)), before);
    returned(&go(&mut engine, r#"return kelvin.setup({impedance_targets: [{netclass: "Link", ohms: 90, type: "differential", gap: mm(0.15)}]})"#));
    let classes = page(&engine, "net_classes");
    assert_eq!((&class(&classes, "Bus")["tuning_profile"], &class(&classes, "Link")["tuning_profile"]), (&json!("90 ohm differential"), &json!("90 ohm differential")), "{classes}");

    let mut profiles = page(&engine, "tuning_profiles")["profiles"].clone();
    profiles[0]["via_prop_delay"] = json!(5);
    engine.apply_batch(&[Call { command: "tuning_profiles.set".to_owned(), args: json!({ "profiles": profiles }) }]).unwrap();
    let before = names.map(|name| page(&engine, name));
    let out = returned(&go(
        &mut engine,
        r#"try { kelvin.setup({impedance_targets: [{netclass: "Bus", ohms: 90, type: "differential", gap: mm(0.15)}]}); return "applied"; } catch (error) { return error.message; }"#,
    ));
    assert!(out.as_str().unwrap().contains("holds via delays"), "{out}");
    assert_eq!(names.map(|name| page(&engine, name)), before);
}

#[test]
fn a_class_name_that_differs_only_in_case_never_reaches_or_copies_the_existing_class() {
    let mut engine = project("setup-case");
    let before = page(&engine, "net_classes");
    let outcome = go(
        &mut engine,
        r#"const refused = (classes) => { try { kelvin.setup({net_classes: {classes}}); return "applied"; } catch (error) { return error.message; } };
        return [refused([{name: "POWER", track_mm: 0.1}]), refused([{name: "Bus"}, {name: "BUS"}]), refused([{name: "default", track_mm: 0.1}])];"#,
    );
    let out = returned(&outcome);
    for (at, cause) in [(0, "\"Power\" exists, and \"POWER\" differs"), (1, "duplicate class BUS"), (2, "\"Default\" exists")] {
        assert!(out[at].as_str().unwrap().contains(cause), "{out}");
    }
    assert!(outcome.diff.is_empty(), "{:?}", outcome.diff);
    assert_eq!(page(&engine, "net_classes"), before);
}

#[test]
fn replacing_classes_can_keep_assignments_but_never_orphan_them() {
    let mut engine = project("setup-assignments");
    let before = page(&engine, "net_classes");
    let refused = go(&mut engine, r#"return kelvin.setup({net_classes:{replace:true,classes:[{name:"Default"}],patterns:"keep"}})"#);
    let error = refused.result.as_ref().err().unwrap().to_string();
    assert!(error.contains("Power") && error.contains("VCC"), "{error}");
    assert_eq!(page(&engine, "net_classes"), before);
    returned(&go(&mut engine, r#"return kelvin.setup({net_classes:{replace:true,classes:[{name:"Default"},{name:"POWER",track_mm:0.75}],patterns:"keep"}})"#));
    let after = page(&engine, "net_classes");
    assert_eq!(class(&after, "POWER")["track_width"], 750_000);
    assert_eq!(after["patterns"], json!([{"pattern":"VCC","netclass":"POWER"},{"pattern":"GND","netclass":"POWER"}]));
}
