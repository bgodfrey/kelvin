use std::path::Path;

use serde_json::Value;

use super::wizard;

fn without_uuids(text: &str) -> String {
    let mut out = String::new();
    for line in text.replace("\r\n", "\n").lines() {
        match line.find("(uuid \"") {
            Some(at) => out.push_str(&format!("{}(uuid \"-\")\n", &line[..at])),
            None => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

fn first_difference(ours: &str, expected: &str) -> String {
    let (ours, expected): (Vec<&str>, Vec<&str>) = (ours.lines().collect(), expected.lines().collect());
    for index in 0..ours.len().max(expected.len()) {
        if ours.get(index) != expected.get(index) {
            let around = |lines: &[&str]| lines[index.saturating_sub(6)..(index + 3).min(lines.len())].join("\n");
            return format!("line {}:\nours:\n{}\nexpected:\n{}", index + 1, around(&ours), around(&expected));
        }
    }
    "no difference".to_string()
}

#[test]
#[ignore = "release: needs the output of KiCad's Python wizards in KELVIN_ORACLE/wizards"]
fn each_wizard_builds_what_kicads_python_wizard_builds() {
    let dir = Path::new(&std::env::var_os("KELVIN_ORACLE").expect("KELVIN_ORACLE names the oracle folder")).join("wizards");
    let cases = std::fs::read_to_string(dir.join("cases.json")).expect("the oracle holds cases.json");
    let cases: Vec<Value> = serde_json::from_str(&cases).unwrap();
    let mut failures = Vec::new();
    for case in &cases {
        let (name, variant) = (case["wizard"].as_str().unwrap(), case["variant"].as_str().unwrap());
        let Some(wizard) = wizard(name) else { continue };
        let stem = format!("{name}__{variant}");
        let mut params = wizard.params();
        for (key, value) in case["values"].as_object().unwrap() {
            let (page, param) = key.split_once('/').unwrap();
            params.list.iter_mut().find(|p| p.page == page && p.name == param).unwrap().set_value(value.as_str().unwrap());
        }
        let built = wizard.build_footprint(&mut params);
        let expected_messages = std::fs::read_to_string(dir.join(format!("{stem}.msg"))).unwrap();
        if built.messages != expected_messages {
            failures.push(format!("{stem}: messages differ:\n{}", first_difference(&built.messages, &expected_messages)));
        }
        let expected = std::fs::read_to_string(dir.join(format!("{stem}.kicad_mod"))).ok();
        match (built.footprint, expected) {
            (Some(footprint), Some(expected)) => {
                let ours = without_uuids(&crate::pcb::write_footprint(&footprint));
                let expected = without_uuids(&expected);
                if ours != expected {
                    failures.push(format!("{stem}: footprint differs at {}", first_difference(&ours, &expected)));
                }
            }
            (None, None) => {}
            (built, expected) => failures.push(format!("{stem}: built {} but the oracle has {}", built.is_some(), expected.is_some())),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
