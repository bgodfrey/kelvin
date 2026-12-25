use std::fs;
use std::process::ExitCode;

use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::drc::rule_editor::dialog_rules::{load_existing_rules, rules_to_save};
use kelvin_engine::pcb::drc::rule_editor::enums::Mode;
use kelvin_engine::pcb::drc::rule_editor::rule_loader::DrcRuleLoader;
use kelvin_engine::pcb::drc::rule_editor::rule_saver::DrcRuleSaver;
use kelvin_engine::pcb::drc::rule_editor::rule_tree::RuleTree;
use kelvin_engine::pcb::drc::rule_editor::{Rule, parse_rules_text};

fn rule_key(rule: &Rule) -> String {
    let mut constraints: Vec<String> = rule
        .constraints
        .iter()
        .map(|c| {
            format!(
                "{:?} {:?} disallow={} zone={:?} options={} test={:?}",
                c.ty,
                c.value,
                c.disallow_flags,
                c.zone_connection,
                c.options(),
                c.test.as_ref().map(kelvin_engine::libeval::drc_rule::DrcRuleCondition::expression)
            )
        })
        .collect();
    constraints.sort();
    format!(
        "rule {:?} severity={:?} layer={:?}/{:#x} condition={:?} [{}]",
        rule.name,
        rule.severity,
        rule.layer_source,
        rule.layer_condition.0,
        rule.condition.as_ref().map(kelvin_engine::libeval::drc_rule::DrcRuleCondition::expression),
        constraints.join("; ")
    )
}

fn parse_keys(text: &str) -> Result<Vec<String>, String> {
    let mut source = text.to_string();
    if !source.contains("(version") {
        source.insert_str(0, "(version 1)\n");
    }
    parse_rules_text(&source, "rule-editor gate").map(|rules| rules.iter().map(rule_key).collect()).map_err(|e| e.to_string())
}

fn dialog_save(loader: &DrcRuleLoader, text: &str, edited: bool) -> String {
    let mut nodes = load_existing_rules(loader.load_from_string(text));
    if edited {
        for node in &mut nodes {
            node.data.base.was_edited = true;
        }
    }
    DrcRuleSaver::new().generate_rules_text(&rules_to_save(&nodes), Some(&Board::default()))
}

fn kelvin_save(loader: &DrcRuleLoader, text: &str) -> String {
    RuleTree::load(loader.load_with(text, Mode::Kelvin), Mode::Kelvin).text(Some(&Board::default()))
}

fn describe(original: &[String], saved: &[String]) -> String {
    let removed: Vec<&String> = original.iter().filter(|k| !saved.contains(k)).collect();
    let added: Vec<&String> = saved.iter().filter(|k| !original.contains(k)).collect();
    let mut lines = Vec::new();
    for key in removed {
        lines.push(format!("      - {key}"));
    }
    for key in added {
        lines.push(format!("      + {key}"));
    }
    if lines.is_empty() {
        lines.push("      (same rules, other order)".to_string());
    }
    lines.join("\n")
}

pub fn gate() -> ExitCode {
    let loader = DrcRuleLoader::new();
    let files = super::corpus(&["kicad_dru"]);
    let (mut loaded, mut parse_errors) = (0, 0);
    let mut same = [0usize; 3];
    let mut differ: [Vec<String>; 3] = [Vec::new(), Vec::new(), Vec::new()];

    for path in &files {
        let name = path.to_string_lossy().replace('\\', "/");
        let Ok(text) = fs::read_to_string(path) else {
            println!("unreadable {name}");
            parse_errors += 1;
            continue;
        };
        let original = match parse_keys(&text) {
            Ok(keys) => keys,
            Err(error) => {
                println!("parse error {name}: {error}");
                parse_errors += 1;
                continue;
            }
        };
        if loader.load_from_string(&text).is_empty() && !original.is_empty() {
            println!("not loaded {name}");
            continue;
        }
        loaded += 1;

        for pass in 0..3 {
            let saved_text = if pass == 2 { kelvin_save(&loader, &text) } else { dialog_save(&loader, &text, pass == 1) };
            match parse_keys(&saved_text) {
                Ok(saved) if saved == original => same[pass] += 1,
                Ok(saved) => differ[pass].push(format!("  {name}\n{}", describe(&original, &saved))),
                Err(error) => differ[pass].push(format!("  {name}\n      saved text does not parse: {error}\n{saved_text}")),
            }
        }
    }

    for (pass, label) in ["as loaded", "every rule edited", "Kelvin, as loaded"].iter().enumerate() {
        println!("\n{label}: same meaning {}, different {}", same[pass], differ[pass].len());
        for line in &differ[pass] {
            println!("{line}");
        }
    }
    println!("\nfiles {}, loaded {loaded}, parse errors {parse_errors}", files.len());
    println!(
        "as loaded: same {}, different {}; every rule edited: same {}, different {}; Kelvin, as loaded: same {}, different {}",
        same[0],
        differ[0].len(),
        same[1],
        differ[1].len(),
        same[2],
        differ[2].len()
    );
    ExitCode::SUCCESS
}
