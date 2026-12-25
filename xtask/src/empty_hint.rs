use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use crate::source_tree::{allowed_counts, is_test_file, report, rust_sources, worktree_root};

const ROOTS: [&str; 3] = ["crates/plugins/src/", "crates/ax/src/", "crates/cli/src/"];

pub fn run() -> ExitCode {
    let root = worktree_root();
    let (allowed, broken) = allowed_counts(&root, "empty-hint.txt", "count");
    let allowed: BTreeMap<String, usize> = allowed.into_iter().collect();
    let found = empty_sites(&root);
    let mut problems = broken;
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for (file, line) in &found {
        *counts.entry(file.as_str()).or_default() += 1;
        let kept = allowed.get(file.as_str()).copied().unwrap_or(0);
        if counts[file.as_str()] > kept {
            problems.push(format!("{file}:{line}: a Failure::new with an empty hint is not in xtask/checks/empty-hint.txt"));
        }
    }
    for (file, kept) in &allowed {
        let actual = counts.get(file.as_str()).copied().unwrap_or(0);
        if actual < *kept {
            problems.push(format!("{file}: the empty-hint allow list keeps {kept} but only {actual} empty hint(s) remain"));
        }
    }
    report("empty-hint", &problems, "")
}

fn empty_sites(root: &Path) -> Vec<(String, usize)> {
    let mut found = Vec::new();
    for (name, text) in rust_sources(root) {
        if ROOTS.iter().any(|root| name.starts_with(root)) && !is_test_file(&name) {
            found.extend(lines_of(&text).into_iter().map(|line| (name.clone(), line)));
        }
    }
    found.sort();
    found
}

fn lines_of(text: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let skipped = test_spans(text);
    let mut lines = Vec::new();
    let mut at = 0;
    while let Some(found) = text[at..].find("Failure::new(") {
        let start = at + found;
        at = start + "Failure::new(".len();
        if skipped.iter().any(|(from, to)| start >= *from && start < *to) {
            continue;
        }
        if fourth_is_empty(bytes, start + "Failure::new".len()) {
            lines.push(1 + text[..start].bytes().filter(|byte| *byte == b'\n').count());
        }
    }
    lines
}

fn test_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut at = 0;
    while let Some(found) = text[at..].find("#[cfg(test)]") {
        let mark = at + found;
        at = mark + "#[cfg(test)]".len();
        let Some(open) = text[mark..].find('{') else { continue };
        let from = mark + open;
        let mut depth = 0i32;
        let mut in_string = false;
        let mut escaped = false;
        for (index, ch) in text[from..].char_indices() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_string = false;
                }
                continue;
            }
            match ch {
                '"' => in_string = true,
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        spans.push((mark, from + index + ch.len_utf8()));
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    spans
}

fn fourth_is_empty(bytes: &[u8], open: usize) -> bool {
    let mut parens = 0i32;
    let mut brackets = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    let mut commas = 0;
    let mut arg_from = open + 1;
    let mut index = open;
    while index < bytes.len() {
        let ch = bytes[index] as char;
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        match ch {
            '"' => in_string = true,
            '(' => parens += 1,
            ')' => {
                parens -= 1;
                if parens == 0 {
                    break;
                }
            }
            '{' | '[' => brackets += 1,
            '}' | ']' => brackets -= 1,
            ',' if parens == 1 && brackets == 0 => {
                commas += 1;
                arg_from = index + 1;
            }
            _ => {}
        }
        index += 1;
    }
    parens == 0 && commas >= 3 && std::str::from_utf8(&bytes[arg_from..index]).unwrap_or_default().trim() == "\"\""
}
