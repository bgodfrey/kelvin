use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::process::ExitCode;

use crate::comments::{line_end, string_end, token_end, word_end};
use crate::source_tree::{report, rust_sources, worktree_root};

pub fn run() -> ExitCode {
    let root = worktree_root();
    let files = rust_sources(&root);
    let entries = allow_entries(&root, "test-bar.txt");
    let mut problems = evaluate(&files, &entries);
    problems.extend(off_budget(&files, &allow_entries(&root, "test-count.txt")));
    report("test-bar", &problems, "")
}

fn allow_entries(root: &Path, file: &str) -> Vec<(String, String)> {
    let path = root.join("xtask/checks").join(file);
    let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
    let mut entries = Vec::new();
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        let (key, rest) = line.split_once('\t').unwrap_or((line, ""));
        entries.push((key.to_string(), rest.to_string()));
    }
    entries
}

fn off_budget(files: &[(String, String)], budget: &[(String, String)]) -> Vec<String> {
    let mut counts: BTreeMap<String, usize> = budget.iter().map(|(area, _)| (area.clone(), 0)).collect();
    for (path, source) in files {
        let tests = tests_of(source).len();
        if tests > 0 {
            let area = path.split('/').take(if path.starts_with("crates/") { 2 } else { 1 }).collect::<Vec<_>>().join("/");
            *counts.entry(area).or_default() += tests;
        }
    }
    let allowed = |area: &str| budget.iter().find(|(key, _)| key == area).and_then(|(_, count)| count.parse::<usize>().ok()).unwrap_or(0);
    counts
        .iter()
        .filter_map(|(area, &count)| match count.cmp(&allowed(area)) {
            std::cmp::Ordering::Greater => Some(format!("{area}: {count} tests, {} allowed: delete a weaker test or do not add the new one (AGENTS.md, Verification)", allowed(area))),
            std::cmp::Ordering::Less => Some(format!("{area}: {count} tests, {} allowed: lower its line in xtask/checks/test-count.txt to {count}", allowed(area))),
            std::cmp::Ordering::Equal => None,
        })
        .collect()
}

struct Fault {
    key: String,
    kind: &'static str,
}

fn evaluate(files: &[(String, String)], entries: &[(String, String)]) -> Vec<String> {
    let faults = faults_of(files);
    let mut problems = Vec::new();
    let mut matched: HashSet<usize> = HashSet::new();
    for fault in &faults {
        let mut hit = None;
        for (index, (key, _)) in entries.iter().enumerate() {
            if *key == fault.key || fault.key.starts_with(&format!("{key}::")) {
                hit = Some(index);
                break;
            }
        }
        match hit {
            Some(index) => {
                matched.insert(index);
            }
            None => problems.push(format!("{}: {}: {}", fault.key, fault.kind, "not in xtask/checks/test-bar.txt")),
        }
    }
    for (index, (key, _)) in entries.iter().enumerate() {
        if !matched.contains(&index) {
            problems.push(format!("{key}: remove the stale entry"));
        }
    }
    problems
}

fn faults_of(files: &[(String, String)]) -> Vec<Fault> {
    let mut faults = Vec::new();
    for (path, source) in files {
        let assertive = assertive_functions(source);
        for test in tests_of(source) {
            let key = format!("{path}::{}", test.name);
            if !test.should_panic && !body_proves(&test.body, &assertive) {
                faults.push(Fault { key: key.clone(), kind: "a test with no assert, panic, unwrap, expect or asserting helper" });
            }
            if test.body.contains("println!") || test.body.contains("eprintln!") || test.body.contains("dbg!") {
                faults.push(Fault { key: key.clone(), kind: "a test that prints" });
            }
            if sleeps_long(&test.body) {
                faults.push(Fault { key: key.clone(), kind: "a test that sleeps a literal of 1 s or more" });
            }
            let squeezed: String = test.body.chars().filter(|c| !c.is_whitespace()).collect();
            if (test.body.contains("env::var") || test.body.contains("Replay::on")) && squeezed.contains("else{return") {
                faults.push(Fault { key: key.clone(), kind: "a test that returns early when an environment variable is unset" });
            }
            if test.bare_ignore {
                faults.push(Fault { key: key.clone(), kind: "#[ignore] without a reason string" });
            }
            if drive_literal(&test.body) {
                faults.push(Fault { key, kind: "a test with a string literal that starts with a drive letter path" });
            }
        }
    }
    faults
}

struct TestCase {
    name: String,
    body: String,
    should_panic: bool,
    bare_ignore: bool,
}

fn tests_of(source: &str) -> Vec<TestCase> {
    let mut found = Vec::new();
    let mut cursor = 0;
    while let Some(at) = test_attr_at(source, cursor) {
        let Some((name, attrs, body)) = function_after(source, at) else { break };
        let above = attribute_lines_above(source, at);
        let compact: String = format!("{above}{attrs}").chars().filter(|c| !c.is_whitespace()).collect();
        let should_panic = compact.contains("#[should_panic]") || compact.contains("#[should_panic(");
        found.push(TestCase { name, body, should_panic, bare_ignore: compact.contains("#[ignore]") });
        cursor = at + 6;
    }
    found
}

fn attribute_lines_above(source: &str, at: usize) -> String {
    let mut start = at;
    loop {
        let line_start = source[..start].rfind('\n').map_or(0, |newline| newline + 1);
        if line_start == 0 {
            return source[start..at].to_string();
        }
        let previous_end = line_start - 1;
        let previous_start = source[..previous_end].rfind('\n').map_or(0, |newline| newline + 1);
        if !source[previous_start..previous_end].trim_start().starts_with("#[") {
            return source[start..at].to_string();
        }
        start = previous_start;
    }
}

fn test_attr_at(source: &str, from: usize) -> Option<usize> {
    let mut at = from;
    while at < source.len() {
        if source.as_bytes()[at..].starts_with(b"#[test]") {
            return Some(at);
        }
        at = token_end(source, at);
    }
    None
}

fn function_after(source: &str, at: usize) -> Option<(String, String, String)> {
    let mut cursor = at;
    loop {
        let word = next_word(source, cursor)?;
        if &source[word.0..word.1] == "fn" {
            let name_at = word.1;
            let name = word_text(source, name_at)?;
            let open = body_open(source, name_at)?;
            let close = matching_brace(source, open)?;
            return Some((name.0.to_string(), source[at..word.0].to_string(), source[open + 1..close].to_string()));
        }
        cursor = word.1;
        if cursor >= source.len() {
            return None;
        }
    }
}

fn word_text(source: &str, at: usize) -> Option<(String, usize)> {
    let start = source[at..].find(|c: char| c.is_alphabetic() || c == '_').map(|offset| at + offset)?;
    let end = source[start..].find(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(source.len(), |offset| start + offset);
    Some((source[start..end].to_string(), end))
}

fn next_word(source: &str, mut at: usize) -> Option<(usize, usize)> {
    let bytes = source.as_bytes();
    while at < bytes.len() {
        match bytes[at] {
            b'/' if bytes.get(at + 1) == Some(&b'/') => {
                at = line_end(source, at);
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                at = source[at..].find("*/").map_or(source.len(), |offset| at + offset + 2);
            }
            b'"' => {
                at = string_end(bytes, at);
            }
            byte if byte.is_ascii_alphabetic() || byte == b'_' => {
                return Some((at, word_end(bytes, at)));
            }
            _ => at += 1,
        }
    }
    None
}

fn body_open(source: &str, from: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let (mut brackets, mut at) = (0, from);
    while at < bytes.len() {
        match bytes[at] {
            b'"' => {
                at = string_end(bytes, at);
                continue;
            }
            b'[' => brackets += 1,
            b']' => brackets -= 1,
            b';' if brackets == 0 => return None,
            b'{' => return Some(at),
            _ => {}
        }
        at += 1;
    }
    None
}

fn matching_brace(source: &str, open: usize) -> Option<usize> {
    let (mut depth, mut at) = (0, open);
    while at < source.len() {
        match source.as_bytes()[at] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
        at = token_end(source, at);
    }
    None
}

fn all_functions(source: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut cursor = 0;
    while let Some((start, after_fn)) = next_word(source, cursor) {
        cursor = after_fn;
        if &source[start..after_fn] != "fn" {
            continue;
        }
        if let Some((name, name_end)) = word_text(source, after_fn) {
            if let Some(open) = body_open(source, name_end) {
                if let Some(close) = matching_brace(source, open) {
                    found.push((name, source[open + 1..close].to_string()));
                }
            }
        }
    }
    found
}

fn has_proof_token(body: &str) -> bool {
    body.contains("assert") || body.contains("panic!") || body.contains("unreachable!") || body.contains(".unwrap()") || body.contains(".expect(") || body.contains("expect_err")
}

fn calls(body: &str, name: &str) -> bool {
    let mut from = 0;
    while let Some(at) = body[from..].find(name).map(|offset| from + offset) {
        let before_ok = at == 0 || !body.as_bytes()[at - 1].is_ascii_alphanumeric() && body.as_bytes()[at - 1] != b'_';
        let after = body[at + name.len()..].trim_start();
        if before_ok && after.starts_with('(') {
            return true;
        }
        from = at + name.len();
    }
    false
}

fn assertive_functions(source: &str) -> HashSet<String> {
    let functions = all_functions(source);
    let mut assertive: HashSet<String> = functions.iter().filter(|(_, body)| has_proof_token(body)).map(|(name, _)| name.clone()).collect();
    loop {
        let mut grown = false;
        for (name, body) in &functions {
            if !assertive.contains(name) && functions.iter().any(|(helper, _)| assertive.contains(helper) && calls(body, helper)) {
                assertive.insert(name.clone());
                grown = true;
            }
        }
        if !grown {
            return assertive;
        }
    }
}

fn body_proves(body: &str, assertive: &HashSet<String>) -> bool {
    has_proof_token(body) || assertive.iter().any(|name| calls(body, name))
}

fn sleeps_long(body: &str) -> bool {
    for (literal, limit) in [("from_secs(", 1.0), ("from_millis(", 1000.0), ("from_secs_f64(", 1.0)] {
        let mut from = 0;
        while let Some(at) = body[from..].find(literal).map(|offset| from + offset) {
            let rest = &body[at + literal.len()..];
            let number: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '_').collect();
            let cleaned: String = number.chars().filter(|c| *c != '_').collect();
            if cleaned.parse::<f64>().is_ok_and(|value| value >= limit) && sleep_before(body, at) {
                return true;
            }
            from = at + literal.len();
        }
    }
    false
}

fn sleep_before(body: &str, at: usize) -> bool {
    let window_start = body[..at].rfind(';').map_or(0, |semi| semi + 1);
    body[window_start..at].contains("sleep")
}

fn drive_literal(body: &str) -> bool {
    let bytes = body.as_bytes();
    bytes.windows(4).any(|window| window[0] == b'"' && window[1].is_ascii_uppercase() && window[2] == b':' && window[3] == b'/')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_one(source: &str) -> Vec<Fault> {
        faults_of(&[("fixture.rs".to_string(), source.to_string())])
    }

    #[test]
    fn a_test_with_no_assert_fails() {
        let faults = check_one("#[test]\nfn empty() { let _value = 1; }\n");
        assert_eq!(faults.len(), 1);
        assert!(faults[0].kind.contains("no assert"));
        assert!(check_one("fn proves(pair: [i32; 2]) { assert_eq!(pair, [1, 2]); }\n#[test]\nfn helped() { proves([1, 2]); }\n").is_empty());
    }

    #[test]
    fn a_test_that_prints_fails() {
        let faults = check_one("#[test]\nfn loud() { println!(\"x\"); assert!(true); }\n");
        assert_eq!(faults.len(), 1);
        assert!(faults[0].kind.contains("prints"));
    }

    #[test]
    fn a_test_that_sleeps_a_second_or_more_fails() {
        let faults = check_one("#[test]\nfn slow() { std::thread::sleep(std::time::Duration::from_secs(2)); assert!(true); }\n");
        assert_eq!(faults.len(), 1);
        assert!(faults[0].kind.contains("sleeps"));
        assert!(check_one("#[test]\nfn quick() { std::thread::sleep(std::time::Duration::from_millis(5)); assert!(true); }\n").is_empty());
    }

    #[test]
    fn a_test_that_returns_early_without_an_environment_variable_fails() {
        let faults = check_one("#[test]\nfn gated() { if std::env::var(\"X\").is_ok() { assert!(true); } else { return; } }\n");
        assert_eq!(faults.len(), 1);
        assert!(faults[0].kind.contains("returns early"));
    }

    #[test]
    fn a_bare_ignore_fails() {
        let faults = check_one("#[test]\n#[ignore]\nfn skipped() { assert!(true); }\n");
        assert_eq!(faults.len(), 1);
        assert!(faults[0].kind.contains("#[ignore]"));
        assert!(check_one("#[test]\n#[ignore = \"slow\"]\nfn skipped() { assert!(true); }\n").is_empty());
    }

    #[test]
    fn a_bare_ignore_above_the_test_attribute_fails() {
        let faults = check_one("#[ignore]\n#[test]\nfn skipped() { assert!(true); }\n");
        assert_eq!(faults.len(), 1);
        assert!(faults[0].kind.contains("#[ignore]"));
    }

    #[test]
    fn a_drive_letter_literal_fails() {
        let faults = check_one("#[test]\nfn pathed() { let _path = \"C:/kelvin/x\"; assert!(true); }\n");
        assert_eq!(faults.len(), 1);
        assert!(faults[0].kind.contains("drive letter"));
    }

    #[test]
    fn a_stale_allow_entry_fails() {
        let files = vec![("fixture.rs".to_string(), "#[test]\nfn direct() { assert!(true); }\n".to_string())];
        let entries = vec![("fixture.rs::gone".to_string(), "reason".to_string())];
        let problems = evaluate(&files, &entries);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("remove the stale entry"));
        let listed = vec![("fixture.rs::direct".to_string(), "reason".to_string())];
        let source = "#[test]\nfn direct() { println!(\"x\"); assert!(true); }\n".to_string();
        assert!(evaluate(&[("fixture.rs".to_string(), source)], &listed).is_empty());
    }
}
