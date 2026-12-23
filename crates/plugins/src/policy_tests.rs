use kelvin_engine::core::Effect;

use crate::policy::{self, Operation};

const GATE: &str = include_str!("policy_gate.txt");

fn line(op: &Operation) -> String {
    let reads = if op.command { "-" } else { op.reads().map_or("any", |permission| permission.name()) };
    let refusal = match op.refusal() {
        None => "-",
        Some(reason) if reason.contains("simulator") => "simulator",
        Some(reason) if reason.contains("Git") => "git",
        Some(reason) if reason.contains("downloads") => "download",
        Some(_) => "file",
    };
    let alone = op.command && crate::outside::runs_alone(&[kelvin_engine::core::Call { command: op.name.to_string(), args: serde_json::json!({}) }]);
    let effects: Vec<String> = op.effects.iter().map(|effect| format!("{effect:?}")).collect();
    let files: Vec<String> = op.args.iter().filter_map(|def| def.file.map(|role| format!("{}:{role:?}", def.name))).collect();
    let level = policy::level_for(op, &serde_json::json!({})).name();
    format!("{} | reads {reads} | refused {refusal} | alone {alone} | {} | {} | {level}", op.name, effects.join(","), files.join(","))
}

#[test]
fn every_operation_with_a_file_program_or_network_capability_is_listed_with_its_gate() {
    let mut actual: Vec<String> = policy::operations().filter(|op| !op.effects.is_empty() || op.args.iter().any(|def| def.file.is_some())).map(|op| line(&op)).collect();
    actual.sort();
    if let Ok(path) = std::env::var("KELVIN_GATE_OUT") {
        std::fs::write(path, actual.join("\n") + "\n").unwrap();
    }
    let expected: Vec<&str> = GATE.lines().collect();
    let missing: Vec<&&str> = expected.iter().filter(|line| !actual.iter().any(|known| known == **line)).collect();
    let added: Vec<&String> = actual.iter().filter(|line| !expected.contains(&line.as_str())).collect();
    assert!(missing.is_empty() && added.is_empty(), "src/policy_gate.txt differs from the definitions\nonly in the file: {missing:#?}\nonly in the definitions: {added:#?}");
}

#[test]
fn every_operation_that_starts_the_simulator_needs_level_all() {
    for op in policy::operations().into_iter().filter(|op| op.effects.contains(&Effect::RunsSimulator)) {
        assert_eq!(policy::level_for(&op, &serde_json::json!({})), policy::Level::All, "{}: SPICE text can run programs", op.name);
    }
}
