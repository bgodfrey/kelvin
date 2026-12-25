use std::collections::BTreeMap;

use serde::Serialize;

#[derive(Serialize)]
pub(super) struct Bucket {
    pub template: String,
    pub count: usize,
    pub example: String,
}

fn is_uuid(word: &str) -> bool {
    word.len() == 36 && word.bytes().enumerate().all(|(at, byte)| if matches!(at, 8 | 13 | 18 | 23) { byte == b'-' } else { byte.is_ascii_hexdigit() })
}

fn is_pad(word: &str) -> bool {
    let Some((reference, pad)) = word.split_once('.') else { return false };
    let letters = reference.chars().take_while(char::is_ascii_alphabetic).count();
    letters > 0
        && letters < reference.len()
        && reference[letters..].bytes().all(|byte| byte.is_ascii_digit())
        && !pad.is_empty()
        && pad.bytes().all(|byte| byte.is_ascii_alphanumeric())
        && pad.bytes().any(|byte| byte.is_ascii_digit())
}

fn numbers(word: &str) -> String {
    let mut out = String::new();
    let mut chars = word.chars().peekable();
    while let Some(c) = chars.next() {
        let starts = c.is_ascii_digit() || (c == '-' && chars.peek().is_some_and(char::is_ascii_digit) && !out.ends_with(|last: char| last.is_alphanumeric()));
        if !starts {
            out.push(c);
            continue;
        }
        while chars.peek().is_some_and(|next| next.is_ascii_digit() || *next == '.') {
            chars.next();
        }
        out.push('#');
    }
    out
}

pub(super) fn template(reason: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut names_a_net = false;
    for word in reason.split_whitespace() {
        let core = word.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | ';' | ':' | '"'));
        let lead = &word[..word.len() - word.trim_start_matches(['(', '"']).len()];
        let tail = &word[word.trim_end_matches([')', ',', ';', ':', '"']).len()..];
        let shaped = if core.is_empty() {
            word.to_string()
        } else if is_uuid(core) {
            format!("{lead}<uuid>{tail}")
        } else if names_a_net && !core.starts_with(|c: char| c.is_ascii_digit()) {
            format!("{lead}<net>{tail}")
        } else if is_pad(core) {
            format!("{lead}<pad>{tail}")
        } else {
            numbers(word)
        };
        names_a_net = matches!(core, "by" | "of");
        out.push(shaped);
    }
    out.join(" ")
}

pub(super) fn histogram<'a>(reasons: impl Iterator<Item = &'a str>) -> Vec<Bucket> {
    let mut found: BTreeMap<String, (usize, &str)> = BTreeMap::new();
    for reason in reasons {
        found.entry(template(reason)).or_insert((0, reason)).0 += 1;
    }
    let mut buckets: Vec<Bucket> = found.into_iter().map(|(template, (count, example))| Bucket { template, count, example: example.to_string() }).collect();
    buckets.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.template.cmp(&b.template)));
    buckets
}
