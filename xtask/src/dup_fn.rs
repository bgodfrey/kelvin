use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::ExitCode;

use crate::comments::{block_comment_end, line_end, quote_end, raw_string_end, string_end};
use crate::source_tree::{SourceTree, is_test_file, report};

const MIN_BODY_LINES: usize = 6;

pub fn run(tree: &SourceTree) -> ExitCode {
    let files = tree.rust();
    let entries = listed_keys(&tree.root);
    let problems = evaluate(files, &entries);
    report("dup-fn", &problems, "")
}

fn listed_keys(root: &Path) -> Vec<String> {
    let path = root.join("xtask/checks/dup-fn.txt");
    let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
    text.lines()
        .filter(|line| !line.is_empty())
        .map(|line| line.split('\t').next().unwrap_or(line).to_string())
        .collect()
}

fn evaluate(files: &[(String, String)], entries: &[String]) -> Vec<String> {
    let mut by_body: HashMap<String, Vec<String>> = HashMap::new();
    for (path, source) in files {
        if is_test_file(path) {
            continue;
        }
        let excluded = test_lines(source);
        for function in functions_of(source) {
            if function.body.lines().filter(|line| !line.trim().is_empty()).nth(MIN_BODY_LINES - 1).is_none() {
                continue;
            }
            if !excluded.is_empty() && excluded.contains(&(source[..function.at].matches('\n').count() + 1)) {
                continue;
            }
            let normalised = normalised_body(function.body, &param_names(function.params));
            by_body.entry(normalised).or_default().push(format!("{path}::{}", function.name));
        }
    }
    let mut pairs: Vec<String> = Vec::new();
    for owners in by_body.values_mut().filter(|owners| owners.len() > 1) {
        owners.sort();
        owners.dedup();
        for (index, first) in owners.iter().enumerate() {
            for second in &owners[index + 1..] {
                pairs.push(format!("{first}|{second}"));
            }
        }
    }
    pairs.sort();
    pairs.dedup();
    let mut problems = Vec::new();
    for pair in &pairs {
        if !entries.contains(pair) {
            problems.push(format!("{pair}: two functions with one body, not in xtask/checks/dup-fn.txt"));
        }
    }
    for key in entries {
        if !pairs.contains(key) {
            problems.push(format!("{key}: remove the stale entry"));
        }
    }
    problems
}

fn test_lines(source: &str) -> HashSet<usize> {
    if !source.contains("#[cfg(") {
        return HashSet::new();
    }
    let lines: Vec<&str> = source.lines().collect();
    let mut excluded = HashSet::new();
    let mut index = 0;
    while index < lines.len() {
        let trimmed = lines[index].trim_start();
        if trimmed.starts_with("#[cfg(") && trimmed.chars().filter(|c| !c.is_whitespace()).collect::<String>().contains("test)") && index + 1 < lines.len() {
            let mut scan = index + 1;
            let mut depth = 0_i32;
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
                while scan < lines.len() {
                    depth += lines[scan].matches('{').count() as i32 - lines[scan].matches('}').count() as i32;
                    excluded.insert(scan + 1);
                    scan += 1;
                    if depth <= 0 {
                        break;
                    }
                }
                index = scan;
                continue;
            }
        }
        index += 1;
    }
    excluded
}

struct Function<'a> {
    name: &'a str,
    at: usize,
    params: &'a str,
    body: &'a str,
}

fn functions_of(source: &str) -> Vec<Function<'_>> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if let Some(skip) = past_literal(source, at) {
            at = skip;
            continue;
        }
        if word_at(source, at, "fn") {
            if let Some(function) = function_at(source, at) {
                at = function.0;
                found.push(function.1);
                continue;
            }
        }
        at += source[at..].chars().next().map_or(1, char::len_utf8);
    }
    found
}

fn function_at(source: &str, fn_at: usize) -> Option<(usize, Function<'_>)> {
    let name_at = skip_spaces_and_comments(source, fn_at + 2);
    let (name, name_end) = following_word(source, name_at)?;
    let params_open = source[name_end..].find('(').map(|offset| name_end + offset)?;
    let params_close = matching_delimiter(source, params_open, '(', ')')?;
    let params = &source[params_open + 1..params_close];
    let mut cursor = skip_spaces_and_comments(source, params_close + 1);
    loop {
        match source[cursor..].chars().next()? {
            ';' => return None,
            '{' => break,
            c => cursor = skip_spaces_and_comments(source, cursor + c.len_utf8()),
        }
    }
    let body_close = matching_delimiter(source, cursor, '{', '}')?;
    let body = &source[cursor + 1..body_close];
    Some((body_close + 1, Function { name, at: fn_at, params, body }))
}

fn param_names(params: &str) -> Vec<String> {
    let mut names = Vec::new();
    let (mut depth, mut start) = (0_i32, 0_usize);
    let mut segments: Vec<&str> = Vec::new();
    for (index, c) in params.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                segments.push(&params[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    segments.push(&params[start..]);
    for segment in segments {
        let mut pattern = segment.trim();
        while let Some(stripped) = pattern.strip_prefix("mut ") {
            pattern = stripped.trim_start();
        }
        if pattern.contains("self") && !pattern.contains(':') {
            names.push("self".to_string());
            continue;
        }
        let head = pattern.split(':').next().unwrap_or("").trim();
        if head != "_" && !head.is_empty() && head.chars().all(|c| c.is_alphanumeric() || c == '_') && !head.starts_with(|c: char| c.is_ascii_digit()) {
            names.push(head.to_string());
        }
    }
    names
}

fn normalised_body(body: &str, params: &[String]) -> String {
    let mut renamed = String::with_capacity(body.len());
    let bytes = body.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let word_end = at + bytes[at..].iter().take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_').count();
        if word_end > at && body[at..].starts_with(|c: char| c.is_alphabetic() || c == '_') {
            let word = &body[at..word_end];
            match params.iter().position(|name| name == word) {
                Some(index) => renamed.push_str(&format!("${index}")),
                None => renamed.push_str(word),
            }
            at = word_end;
        } else {
            let c = body[at..].chars().next().unwrap_or(' ');
            renamed.push(c);
            at += c.len_utf8();
        }
    }
    renamed.chars().filter(|c| !c.is_whitespace()).collect()
}

fn word_at(source: &str, at: usize, word: &str) -> bool {
    if !source[at..].starts_with(word) {
        return false;
    }
    let before_ok = at == 0 || !(source.as_bytes()[at - 1].is_ascii_alphanumeric() || source.as_bytes()[at - 1] == b'_');
    let after_ok = source[at + word.len()..].chars().next().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
    before_ok && after_ok
}

fn following_word(source: &str, at: usize) -> Option<(&str, usize)> {
    let start = source[at..].find(|c: char| c.is_alphabetic() || c == '_').map(|offset| at + offset)?;
    let end = source[start..].find(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(source.len(), |offset| start + offset);
    Some((&source[start..end], end))
}

fn skip_spaces_and_comments(source: &str, mut at: usize) -> usize {
    loop {
        while source.get(at..).is_some_and(|rest| rest.starts_with(char::is_whitespace)) {
            at += source[at..].chars().next().map_or(1, char::len_utf8);
        }
        if source[at..].starts_with("//") {
            at = source[at..].find('\n').map_or(source.len(), |offset| at + offset);
        } else if source[at..].starts_with("/*") {
            at = source[at + 2..].find("*/").map_or(source.len(), |offset| at + 2 + offset + 2);
        } else {
            return at;
        }
    }
}

fn matching_delimiter(source: &str, open: usize, opening: char, closing: char) -> Option<usize> {
    let bytes = source.as_bytes();
    let (mut depth, mut at) = (0_i32, open);
    while at < bytes.len() {
        if let Some(skip) = past_literal(source, at) {
            at = skip;
            continue;
        }
        match bytes[at] as char {
            c if c == opening => depth += 1,
            c if c == closing => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
        at += source[at..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

pub(crate) fn past_literal(source: &str, at: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    match bytes[at] {
        b'"' => Some(string_end(bytes, at)),
        b'\'' => Some(quote_end(source, at)).filter(|end| *end > at + 1),
        b'/' if bytes.get(at + 1) == Some(&b'/') => Some(line_end(source, at)),
        b'/' if bytes.get(at + 1) == Some(&b'*') => Some(block_comment_end(bytes, at)),
        byte if byte.is_ascii_alphabetic() || byte == b'_' => {
            let end = crate::comments::word_end(bytes, at);
            matches!(&source[at..end], "r" | "br" | "cr").then(|| raw_string_end(bytes, end)).flatten()
        }
        _ => None,
    }
}
