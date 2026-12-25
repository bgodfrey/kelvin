use std::collections::HashMap;
use std::process::ExitCode;

use crate::source_tree::{allowed_counts, is_test_file, report, rust_sources, worktree_root};

const CALLS: [&str; 9] = ["fs::write", "fs::copy", "fs::rename", "create_dir", "atomic_file::write", "save", "spawn", "engine_apply", "engine_call"];

pub fn run() -> ExitCode {
    let root = worktree_root();
    let files = rust_sources(&root);
    let (entries, broken) = allowed_counts(&root, "swallow.txt", "count");
    let mut problems = evaluate(&files, &entries);
    problems.extend(broken);
    report("swallow", &problems, "")
}

fn evaluate(files: &[(String, String)], entries: &[(String, usize)]) -> Vec<String> {
    let by_key: HashMap<&str, usize> = entries.iter().map(|(key, count)| (key.as_str(), *count)).collect();
    let mut problems = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (path, source) in files {
        let cleaned = blank_literals(source);
        ratchet(&mut problems, &mut seen, &by_key, path, silencer_count(&cleaned), "silencer");
        if !is_test_file(path) && !is_scene_file(path) {
            ratchet(&mut problems, &mut seen, &by_key, path, dropped_call_count(&cleaned), "dropped call");
        }
    }
    for (key, _) in entries {
        if !seen.contains(key) {
            problems.push(format!("{key}: remove the stale entry"));
        }
    }
    problems
}

fn ratchet(problems: &mut Vec<String>, seen: &mut Vec<String>, by_key: &HashMap<&str, usize>, path: &str, present: usize, kind: &str) {
    let key = if kind == "silencer" { format!("{path}::silencer") } else { path.to_string() };
    let Some(listed) = by_key.get(key.as_str()) else {
        if present > 0 {
            problems.push(format!("{path}: {present} {kind}s, not listed in xtask/checks/swallow.txt"));
        }
        return;
    };
    seen.push(key.clone());
    if present > *listed {
        problems.push(format!("{path}: {present} {kind}s, only {listed} listed in xtask/checks/swallow.txt"));
    } else if present < *listed {
        if present == 0 {
            problems.push(format!("{key}: remove the stale entry"));
        } else {
            problems.push(format!("{path}: {present} {kind}s now, lower the entry to {present}"));
        }
    }
}

fn is_scene_file(path: &str) -> bool {
    path.rsplit('/').next().unwrap_or(path).contains("scene")
}

fn silencer_count(cleaned: &str) -> usize {
    let mut total = 0;
    let mut from = 0;
    while let Some(at) = find_word(cleaned, from, "let") {
        if is_silencer(cleaned, at) {
            total += 1;
        }
        from = at + 3;
    }
    total
}

fn find_word(text: &str, from: usize, word: &str) -> Option<usize> {
    let mut cursor = from;
    while let Some(at) = text[cursor..].find(word).map(|offset| cursor + offset) {
        let before_ok = at == 0 || !word_byte(text.as_bytes()[at - 1]);
        let after_ok = text[at + word.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric() && c != '_');
        if before_ok && after_ok {
            return Some(at);
        }
        cursor = at + word.len();
    }
    None
}

fn word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn skip_spaces(text: &str, mut at: usize) -> usize {
    while text[at..].starts_with([' ', '\t']) {
        at += 1;
    }
    at
}

fn is_silencer(text: &str, let_at: usize) -> bool {
    let bytes = text.as_bytes();
    let mut at = skip_spaces(text, let_at + 3);
    if bytes.get(at) != Some(&b'_') {
        return false;
    }
    at = skip_spaces(text, at + 1);
    if bytes.get(at) != Some(&b'=') || bytes.get(at + 1) == Some(&b'=') {
        return false;
    }
    at = skip_spaces(text, at + 1);
    if bytes.get(at) == Some(&b'(') {
        let Some(close) = text[at..].find(')').map(|offset| at + offset) else { return false };
        let inner = &text[at + 1..close];
        let parts: Vec<&str> = inner.split(',').map(str::trim).filter(|part| !part.is_empty()).collect();
        if parts.is_empty() || !parts.iter().all(|part| is_ident(part)) {
            return false;
        }
        at = skip_spaces(text, close + 1);
        return bytes.get(at) == Some(&b';');
    }
    let Some(end) = ident_path_end(text, at) else { return false };
    bytes.get(skip_spaces(text, end)) == Some(&b';')
}

fn is_ident(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_alphanumeric() || c == '_') && !text.chars().next().is_some_and(|c| c.is_ascii_digit())
}

fn ident_path_end(text: &str, start: usize) -> Option<usize> {
    let mut at = start;
    loop {
        let end = at + text[at..].bytes().take_while(|byte| word_byte(*byte)).count();
        if end == at || text[at..].starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        at = end;
        if text[at..].starts_with("::") && is_ident_start(text.as_bytes().get(at + 2).copied()) {
            at += 2;
        } else {
            return Some(at);
        }
    }
}

fn is_ident_start(byte: Option<u8>) -> bool {
    byte.is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
}

fn dropped_call_count(cleaned: &str) -> usize {
    let mut total = 0;
    for line in outside_test_lines(cleaned) {
        let squeezed: String = line.chars().filter(|c| *c != ' ' && *c != '\t').collect();
        if (squeezed.contains("let_=") || line.contains(".ok();")) && CALLS.iter().any(|call| calls_word(line, call)) {
            total += 1;
        }
    }
    total
}

fn calls_word(line: &str, call: &str) -> bool {
    let bytes = line.as_bytes();
    let mut from = 0;
    while let Some(at) = line[from..].find(call).map(|offset| from + offset) {
        let before_ok = at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_');
        let after = line[at + call.len()..].trim_start_matches([' ', '\t']);
        if before_ok && after.starts_with('(') {
            return true;
        }
        from = at + call.len();
    }
    false
}

fn outside_test_lines(text: &str) -> Vec<&str> {
    let all: Vec<&str> = text.lines().collect();
    let mut kept = Vec::new();
    let mut index = 0;
    while index < all.len() {
        let line = all[index];
        let trimmed = line.trim_start();
        let opens_test = trimmed.starts_with("#[cfg(test)]") || trimmed.starts_with("#[test]");
        if !opens_test {
            kept.push(line);
            index += 1;
            continue;
        }
        let mut scan = index + 1;
        let mut depth = 0_i32;
        let mut opened = false;
        while scan < all.len() && scan <= index + 4 {
            depth += all[scan].matches('{').count() as i32 - all[scan].matches('}').count() as i32;
            if all[scan].contains('{') {
                opened = true;
                scan += 1;
                break;
            }
            if all[scan].trim_end().ends_with(';') {
                break;
            }
            scan += 1;
        }
        if opened {
            while depth > 0 && scan < all.len() {
                depth += all[scan].matches('{').count() as i32 - all[scan].matches('}').count() as i32;
                scan += 1;
            }
        }
        index = scan;
    }
    kept
}

fn blank_literals(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let (mut at, mut mode) = (0, 0_u8);
    let mut depth = 0_u32;
    let mut hashes = 0_usize;
    while at < bytes.len() {
        let byte = bytes[at];
        match mode {
            1 => {
                if byte == b'\n' {
                    mode = 0;
                    out.push(byte);
                } else {
                    out.push(b' ');
                }
                at += 1;
            }
            2 => {
                if byte == b'*' && bytes.get(at + 1) == Some(&b'/') {
                    depth -= 1;
                    out.extend(b"  ");
                    at += 2;
                    if depth == 0 {
                        mode = 0;
                    }
                } else if byte == b'/' && bytes.get(at + 1) == Some(&b'*') {
                    depth += 1;
                    out.extend(b"  ");
                    at += 2;
                } else {
                    out.push(if byte == b'\n' { b'\n' } else { b' ' });
                    at += 1;
                }
            }
            3 => match byte {
                b'\\' => {
                    out.extend(b"  ");
                    at += 2;
                }
                b'"' => {
                    out.push(b' ');
                    at += 1;
                    mode = 0;
                }
                b'\n' => {
                    out.push(b'\n');
                    at += 1;
                    mode = 0;
                }
                _ => {
                    out.push(b' ');
                    at += 1;
                }
            },
            4 => {
                if byte == b'"' && bytes[at + 1..].iter().take(hashes).all(|next| *next == b'#') {
                    for _ in 0..=hashes {
                        out.push(b' ');
                    }
                    at += 1 + hashes;
                    mode = 0;
                } else {
                    out.push(if byte == b'\n' { b'\n' } else { b' ' });
                    at += 1;
                }
            }
            _ => {
                if byte == b'/' && bytes.get(at + 1) == Some(&b'/') {
                    mode = 1;
                    out.extend(b"  ");
                    at += 2;
                } else if byte == b'/' && bytes.get(at + 1) == Some(&b'*') {
                    mode = 2;
                    depth = 1;
                    out.extend(b"  ");
                    at += 2;
                } else if byte == b'"' {
                    mode = 3;
                    out.push(b' ');
                    at += 1;
                } else if byte == b'\'' && looks_like_char(bytes, at) {
                    out.extend(b"   ");
                    at += 3;
                } else if raw_string_start(bytes, at).is_some_and(|found| {
                    hashes = found;
                    true
                }) {
                    mode = 4;
                    let word_end = at + bytes[at..].iter().take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_').count();
                    for _ in at..word_end + hashes {
                        out.push(b' ');
                    }
                    at = word_end + hashes + 1;
                } else {
                    out.push(byte);
                    at += 1;
                }
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn looks_like_char(bytes: &[u8], at: usize) -> bool {
    bytes.get(at + 1) == Some(&b'\\') || bytes.get(at + 2) == Some(&b'\'')
}

fn raw_string_start(bytes: &[u8], at: usize) -> Option<usize> {
    if at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_') {
        return None;
    }
    let mut end = at;
    while bytes.get(end).is_some_and(|byte| byte.is_ascii_alphabetic()) {
        end += 1;
    }
    if !matches!(&bytes[at..end], b"r" | b"br" | b"cr") {
        return None;
    }
    let hashes = bytes[end..].iter().take_while(|byte| **byte == b'#').count();
    if bytes.get(end + hashes) == Some(&b'"') { Some(hashes) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problems_for(source: &str) -> Vec<String> {
        evaluate(&[("fixture.rs".to_string(), source.to_string())], &[])
    }

    #[test]
    fn a_silencer_fails() {
        let problems = problems_for("fn f(value: i32) { let _ = value; }\n");
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("1 silencers"));
        let tuple = problems_for("fn f(a: i32, b: i32) { let _ = (a, b); }\n");
        assert_eq!(tuple.len(), 1);
    }

    #[test]
    fn a_listed_silencer_at_its_count_passes_and_growth_fails() {
        let files = vec![("fixture.rs".to_string(), "fn f(value: i32) { let _ = value; }\n".to_string())];
        let entries = vec![("fixture.rs::silencer".to_string(), 1)];
        assert!(evaluate(&files, &entries).is_empty());
        let grown = vec![("fixture.rs".to_string(), "fn f(a: i32, b: i32) { let _ = a; let _ = b; }\n".to_string())];
        assert_eq!(evaluate(&grown, &entries).len(), 1);
    }

    #[test]
    fn a_dropped_write_fails() {
        let problems = problems_for("fn f() { let _ = std::fs::write(\"x\", \"y\"); }\n");
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("dropped calls"));
        let ok_form = problems_for("fn f() { std::fs::copy(\"x\", \"y\").ok(); }\n");
        assert_eq!(ok_form.len(), 1);
    }

    #[test]
    fn a_lower_count_fails_until_the_entry_is_lowered() {
        let files = vec![("fixture.rs".to_string(), "fn f() { let _ = std::fs::write(\"x\", \"y\"); }\n".to_string())];
        let entries = vec![("fixture.rs".to_string(), 2)];
        let problems = evaluate(&files, &entries);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("lower the entry to 1"));
    }

    #[test]
    fn a_stale_entry_fails() {
        let entries = vec![("gone.rs".to_string(), 1)];
        let problems = evaluate(&[], &entries);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("remove the stale entry"));
    }
}
