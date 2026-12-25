use std::collections::HashMap;
use std::path::Path;
use std::process::ExitCode;

use crate::source_tree::{report, rust_sources, worktree_root};

pub fn run() -> ExitCode {
    let root = worktree_root();
    let files = rust_sources(&root);
    let entries = listed_keys(&root);
    let problems = evaluate(&files, &entries);
    report("dead-pub", &problems, "; two items with one name hide each other")
}

fn listed_keys(root: &Path) -> Vec<(String, Option<usize>)> {
    let path = root.join("xtask/checks/dead-pub.txt");
    let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
    let mut entries = Vec::new();
    for line in text.lines().filter(|line| !line.is_empty()) {
        let mut fields = line.split('\t');
        let key = fields.next().unwrap_or(line).to_string();
        let count = fields.next().and_then(|field| field.parse::<usize>().ok());
        entries.push((key, count));
    }
    entries
}

fn evaluate(files: &[(String, String)], entries: &[(String, Option<usize>)]) -> Vec<String> {
    let mut words: HashMap<String, usize> = HashMap::new();
    let mut stripped: Vec<(&String, String)> = Vec::new();
    for (path, source) in files {
        if is_test_file(path) {
            continue;
        }
        let kept = without_test_code(source);
        for word in split_words(&kept) {
            *words.entry(word.to_string()).or_default() += 1;
        }
        stripped.push((path, kept));
    }
    let mut faults: Vec<String> = Vec::new();
    for (path, text) in &stripped {
        for (name, definition_line) in pub_items(text) {
            let on_definition = split_words(definition_line).filter(|word| *word == name).count();
            let uses = words.get(&name).copied().unwrap_or(0).saturating_sub(on_definition);
            if uses == 0 {
                faults.push(format!("{path}::{name}"));
            }
        }
    }
    let dead_allow = ["allow(dead", "_code"].concat();
    let unused_allow = ["#![allow(un", "used"].concat();
    let mut allow_counts: HashMap<String, usize> = HashMap::new();
    for (path, source) in files {
        for line in source.lines() {
            if line.contains(&dead_allow) {
                *allow_counts.entry(format!("{path}::allow_dead_code")).or_default() += 1;
            }
            if line.contains(&unused_allow) {
                *allow_counts.entry(format!("{path}::allow_unused")).or_default() += 1;
            }
        }
    }
    faults.sort();
    faults.dedup();
    let mut problems = Vec::new();
    let mut matched = vec![false; entries.len()];
    for fault in &faults {
        match entries.iter().position(|(key, _)| key == fault || fault.starts_with(&format!("{key}::"))) {
            Some(index) => matched[index] = true,
            None => problems.push(format!("{fault}: a pub item with no use outside test code, not in xtask/checks/dead-pub.txt")),
        }
    }
    for (key, present) in &allow_counts {
        match entries.iter().position(|(entry, _)| entry == key) {
            Some(index) => {
                matched[index] = true;
                let listed = entries[index].1;
                if listed != Some(*present) {
                    problems.push(format!("{key}: {present} allow attributes in the file but the entry covers {}; an entry covers exactly the number listed for its file", listed.map_or("none".to_string(), |count| count.to_string())));
                }
            }
            None => problems.push(format!("{key}: {present} allow attributes in the file, not listed in xtask/checks/dead-pub.txt; an entry covers exactly the number listed for its file")),
        }
    }
    for (index, (key, _)) in entries.iter().enumerate() {
        if !matched[index] {
            problems.push(format!("{key}: remove the stale entry"));
        }
    }
    problems
}

fn is_test_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    crate::source_tree::is_test_file(path) || name.contains("test_ref") || name.contains("test_support")
}

fn split_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|word| !word.is_empty())
}

fn without_test_code(source: &str) -> String {
    let lines: Vec<&str> = source.lines().collect();
    let mut kept: Vec<&str> = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        if is_test_attr(lines[index]) {
            let mut scan = index + 1;
            let mut opened = false;
            while scan < lines.len() && scan <= index + 4 {
                if lines[scan].contains('{') {
                    opened = true;
                    break;
                }
                if lines[scan].trim_end().ends_with(';') {
                    break;
                }
                scan += 1;
            }
            if opened {
                let mut depth = 0_i32;
                while scan < lines.len() {
                    depth += brace_delta(lines[scan]);
                    scan += 1;
                    if depth <= 0 {
                        break;
                    }
                }
                index = scan;
                continue;
            }
        }
        kept.push(lines[index]);
        index += 1;
    }
    kept.join("\n")
}

fn is_test_attr(line: &str) -> bool {
    let trimmed = line.trim_start();
    if !trimmed.starts_with("#[cfg(") {
        return false;
    }
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    (compact.contains("test)") || compact.contains("test,")) && !compact.contains("not(test")
}

fn brace_delta(line: &str) -> i32 {
    let mut delta = 0;
    let mut quoted = false;
    let mut escaped = false;
    for c in line.chars() {
        if quoted {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                quoted = false;
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            '{' => delta += 1,
            '}' => delta -= 1,
            _ => {}
        }
    }
    delta
}

fn pub_items(text: &str) -> Vec<(String, &str)> {
    let mut found = Vec::new();
    for line in text.lines() {
        if let Some(name) = pub_item_name(line) {
            found.push((name, line));
        }
    }
    found
}

fn pub_item_name(line: &str) -> Option<String> {
    let mut rest = line.trim_start();
    if !rest.starts_with("pub") {
        return None;
    }
    rest = &rest[3..];
    if let Some(after) = rest.strip_prefix('(') {
        rest = after.split_once(')')?.1;
    }
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    loop {
        let (word, tail) = next_token(rest.trim_start())?;
        match word {
            "const" | "async" | "unsafe" | "default" => {
                if word == "const" && !tail.trim_start().starts_with("fn") {
                    rest = tail;
                    break;
                }
                rest = tail;
            }
            "extern" => {
                let tail = tail.trim_start();
                rest = if let Some(stripped) = tail.strip_prefix('"') {
                    stripped.split_once('"').map_or(tail, |(_, after)| after)
                } else {
                    tail
                };
            }
            _ => {
                if !matches!(word, "fn" | "struct" | "enum" | "const" | "static" | "trait" | "type" | "union") {
                    return None;
                }
                if word == "const" {
                    return next_token(tail.trim_start()).map(|(name, _)| name.to_string());
                }
                rest = tail;
                break;
            }
        }
    }
    let (name, _) = next_token(rest.trim_start())?;
    Some(name.to_string())
}

fn next_token(text: &str) -> Option<(&str, &str)> {
    let end = text.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
    if end == 0 {
        return None;
    }
    Some((&text[..end], &text[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evaluate_one(source: &str) -> Vec<String> {
        evaluate(&[("fixture.rs".to_string(), source.to_string())], &[])
    }

    #[test]
    fn an_unused_pub_item_fails() {
        let problems = evaluate_one("pub fn orphan() {}\npub(crate) struct Hidden;\n");
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("fixture.rs::"));
    }

    #[test]
    fn a_pub_item_used_only_in_tests_fails() {
        let problems = evaluate_one("pub fn test_only() {}\n#[cfg(test)]\nmod tests {\n    fn t() { super::test_only(); }\n}\n");
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("test_only"));
    }

    #[test]
    fn an_allow_attribute_fails_without_an_entry() {
        let source = concat!("#[allow(dead", "_code)]\nfn f() {}\n");
        let problems = evaluate_one(source);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("allow_dead_code"));
        assert!(problems[0].contains("covers exactly"));
        let entries = vec![("fixture.rs::allow_dead_code".to_string(), Some(1))];
        assert!(evaluate(&[("fixture.rs".to_string(), source.to_string())], &entries).is_empty());
        let wrong_count = vec![("fixture.rs::allow_dead_code".to_string(), Some(2))];
        let problems = evaluate(&[("fixture.rs".to_string(), source.to_string())], &wrong_count);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("covers exactly"));
    }

    #[test]
    fn a_stale_entry_fails() {
        let entries = vec![("fixture.rs::gone".to_string(), None)];
        let problems = evaluate(&[("fixture.rs".to_string(), "fn f() {}\n".to_string())], &entries);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("remove the stale entry"));
    }
}
