use std::ops::Range;
use std::process::ExitCode;

use crate::source_tree::{rust_sources, worktree_root};

const PORT_LINE: &str = "// Port of ";
const FORCED_NOTE: &str = "// Forced by ";

pub fn run(args: &[&str]) -> ExitCode {
    let strip = match args {
        [] => false,
        ["strip"] => true,
        _ => {
            eprintln!("usage: cargo xtask comments [strip]");
            return ExitCode::FAILURE;
        }
    };
    let root = worktree_root();
    let (mut comments, mut lines, mut files) = (0, 0, 0);
    for (name, source) in rust_sources(&root) {
        let found = forbidden(&source);
        if found.is_empty() {
            continue;
        }
        comments += found.len();
        files += 1;
        if strip {
            let stripped = stripped(&source, &found);
            assert!(code_words(&source).eq(code_words(&stripped)), "{name}: the removal changed code");
            lines += source.lines().count() - stripped.lines().count();
            std::fs::write(root.join(&name), stripped).unwrap_or_else(|error| panic!("{name}: {error}"));
        } else {
            for comment in &found {
                let line = source[..comment.start].matches('\n').count() + 1;
                let text: String = source[comment.clone()].lines().next().unwrap_or_default().chars().take(100).collect();
                println!("{name}:{line}: {text}");
            }
        }
    }
    if strip {
        println!("comments: removed {comments} comments and {lines} lines in {files} files");
        return ExitCode::SUCCESS;
    }
    println!("comments: {comments} forbidden in {files} files");
    if comments == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn is_plain_line_comment(text: &str) -> bool {
    text.starts_with("//") && !text.starts_with("///") && !text.starts_with("//!")
}

fn header_end(source: &str) -> usize {
    if !source.starts_with(PORT_LINE) {
        return 0;
    }
    source.split_inclusive('\n').take_while(|line| is_plain_line_comment(line)).map(str::len).sum()
}

fn line_start(source: &str, at: usize) -> usize {
    source[..at].rfind('\n').map_or(0, |newline| newline + 1)
}

pub(crate) fn line_end(source: &str, at: usize) -> usize {
    source[at..].find('\n').map_or(source.len(), |newline| at + newline)
}

fn forbidden(source: &str) -> Vec<Range<usize>> {
    let header = header_end(source);
    let mut note_continues_at = None;
    comments(source)
        .into_iter()
        .filter(|comment| {
            if comment.end <= header {
                return false;
            }
            let text = &source[comment.clone()];
            let start = line_start(source, comment.start);
            let alone = source[start..comment.start].trim().is_empty();
            let permitted = text.starts_with(FORCED_NOTE) || (is_plain_line_comment(text) && alone && note_continues_at == Some(start));
            note_continues_at = permitted.then_some(comment.end + 1);
            !permitted
        })
        .collect()
}

fn comments(source: &str) -> Vec<Range<usize>> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let end = token_end(source, at);
        if bytes[at] == b'/' && end > at + 1 {
            found.push(at..end);
        }
        at = end;
    }
    found
}

pub(crate) fn token_end(source: &str, at: usize) -> usize {
    let bytes = source.as_bytes();
    match bytes[at] {
        b'/' if bytes.get(at + 1) == Some(&b'/') => line_end(source, at),
        b'/' if bytes.get(at + 1) == Some(&b'*') => block_comment_end(bytes, at),
        b'"' => string_end(bytes, at),
        b'\'' => quote_end(source, at),
        byte if byte.is_ascii_alphanumeric() || byte == b'_' => {
            let end = word_end(bytes, at);
            match &source[at..end] {
                "r" | "br" | "cr" => raw_string_end(bytes, end).unwrap_or(end),
                _ => end,
            }
        }
        _ => at + 1,
    }
}

pub(crate) fn word_end(bytes: &[u8], at: usize) -> usize {
    at + bytes[at..].iter().take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_').count()
}

pub(crate) fn block_comment_end(bytes: &[u8], start: usize) -> usize {
    let mut depth = 0;
    let mut at = start;
    while at < bytes.len() {
        match (bytes[at], bytes.get(at + 1)) {
            (b'/', Some(b'*')) => {
                depth += 1;
                at += 2;
            }
            (b'*', Some(b'/')) => {
                depth -= 1;
                at += 2;
                if depth == 0 {
                    return at;
                }
            }
            _ => at += 1,
        }
    }
    bytes.len()
}

pub(crate) fn string_end(bytes: &[u8], start: usize) -> usize {
    let mut at = start + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'"' => return at + 1,
            _ => at += 1,
        }
    }
    bytes.len()
}

pub(crate) fn raw_string_end(bytes: &[u8], after_prefix: usize) -> Option<usize> {
    let hashes = bytes[after_prefix..].iter().take_while(|byte| **byte == b'#').count();
    let open = after_prefix + hashes;
    if bytes.get(open) != Some(&b'"') {
        return None;
    }
    let mut at = open + 1;
    while at < bytes.len() {
        if bytes[at] == b'"' && bytes[at + 1..].iter().take(hashes).filter(|byte| **byte == b'#').count() == hashes {
            return Some(at + 1 + hashes);
        }
        at += 1;
    }
    Some(bytes.len())
}

pub(crate) fn quote_end(source: &str, start: usize) -> usize {
    let bytes = source.as_bytes();
    if bytes.get(start + 1) == Some(&b'\\') {
        return source[start + 3..].find('\'').map_or(source.len(), |close| start + 3 + close + 1);
    }
    let Some(inner) = source[start + 1..].chars().next() else { return source.len() };
    let close = start + 1 + inner.len_utf8();
    if bytes.get(close) == Some(&b'\'') { close + 1 } else { start + 1 }
}

fn stripped(source: &str, forbidden: &[Range<usize>]) -> String {
    let mut out = String::with_capacity(source.len());
    let mut cursor = 0;
    for comment in forbidden {
        let start = line_start(source, comment.start);
        let end = line_end(source, comment.end);
        let code_before = !source[start..comment.start].trim().is_empty();
        let code_after = !source[comment.end..end].trim().is_empty();
        if !code_before && !code_after {
            out.push_str(&source[cursor..start]);
            cursor = (end + 1).min(source.len());
            if out.is_empty() || out.ends_with("\n\n") {
                while cursor < source.len() && source[cursor..line_end(source, cursor)].trim().is_empty() {
                    cursor = (line_end(source, cursor) + 1).min(source.len());
                }
            }
            if cursor == source.len() {
                while out.ends_with("\n\n") {
                    out.pop();
                }
            }
        } else if !code_after {
            out.push_str(source[cursor..comment.start].trim_end_matches([' ', '\t']));
            cursor = end;
        } else {
            out.push_str(&source[cursor..comment.start]);
            let spaced = out.ends_with(char::is_whitespace) || source[comment.end..].starts_with(char::is_whitespace);
            if !spaced {
                out.push(' ');
            }
            cursor = comment.end;
        }
    }
    out.push_str(&source[cursor..]);
    out
}

fn code_words(source: &str) -> impl Iterator<Item = String> {
    let mut code = String::with_capacity(source.len());
    let mut cursor = 0;
    for comment in comments(source) {
        code.push_str(&source[cursor..comment.start]);
        code.push(' ');
        cursor = comment.end;
    }
    code.push_str(&source[cursor..]);
    code.split_whitespace().map(str::to_string).collect::<Vec<_>>().into_iter()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_removal_keeps_the_port_header_the_forced_notes_and_every_literal() {
        let source = concat!(
            "// Port of KiCad 10.0.8 common/x.cpp.\n",
            "// Second header line.\n",
            "//! Module text.\n",
            "\n",
            "/// Doc text.\n",
            "fn url<'a>(text: &'a str) -> (&'a str, char, char, &'static str) {\n",
            "    // Forced by KiCad: the writer keeps the slash.\n",
            "    // It is the second line of the note.\n",
            "    let raw = r#\"// in \"raw\" text\"#; // trailing\n",
            "    // plain\n",
            "\n",
            "    (\"http://x/* y */\", '\"', '\\'', raw) /* block */\n",
            "}\n",
            "\n",
            "// last\n",
        );
        let expected = concat!(
            "// Port of KiCad 10.0.8 common/x.cpp.\n",
            "// Second header line.\n",
            "\n",
            "fn url<'a>(text: &'a str) -> (&'a str, char, char, &'static str) {\n",
            "    // Forced by KiCad: the writer keeps the slash.\n",
            "    // It is the second line of the note.\n",
            "    let raw = r#\"// in \"raw\" text\"#;\n",
            "\n",
            "    (\"http://x/* y */\", '\"', '\\'', raw)\n",
            "}\n",
        );
        let found = forbidden(source);
        assert_eq!(found.len(), 6);
        assert_eq!(stripped(source, &found), expected);
        assert!(forbidden(expected).is_empty());
        assert!(code_words(source).eq(code_words(expected)));
    }
}
