use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSpan {
    pub name: String,
    pub range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Token {
    text: String,
    start: usize,
    end: usize,
    open: bool,
    close: bool,
}

fn space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | 0x0b | 0x0c)
}

fn tokens(text: &str) -> Vec<Token> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    let mut line_start = true;
    while at < bytes.len() {
        let byte = bytes[at];
        if space(byte) {
            if byte == b'\n' {
                line_start = true;
            }
            at += 1;
            continue;
        }
        if byte == b'#' && line_start {
            let end = bytes[at..].iter().position(|&b| b == b'\n').map_or(bytes.len(), |n| at + n);
            at = end;
            continue;
        }
        line_start = false;
        if byte == b'(' || byte == b')' {
            out.push(Token { text: (byte as char).to_string(), start: at, end: at + 1, open: byte == b'(', close: byte == b')' });
            at += 1;
            continue;
        }
        if byte == b'"' {
            let start = at;
            at += 1;
            let mut value = Vec::new();
            while at < bytes.len() {
                match bytes[at] {
                    b'\\' if at + 1 < bytes.len() => {
                        value.push(bytes[at + 1]);
                        at += 2;
                    }
                    b'"' => {
                        at += 1;
                        break;
                    }
                    b => {
                        value.push(b);
                        at += 1;
                    }
                }
            }
            out.push(Token { text: String::from_utf8_lossy(&value).into_owned(), start, end: at, open: false, close: false });
            continue;
        }
        let start = at;
        while at < bytes.len() && !space(bytes[at]) && !matches!(bytes[at], b'(' | b')' | b'|') {
            at += 1;
        }
        out.push(Token { text: text[start..at].to_string(), start, end: at, open: false, close: false });
    }
    out
}

pub fn rules(text: &str) -> Vec<RuleSpan> {
    let tokens = tokens(text);
    let mut out = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        if !tokens[at].open {
            at += 1;
            continue;
        }
        let start = tokens[at].start;
        let is_rule = tokens.get(at + 1).is_some_and(|token| token.text == "rule");
        let name = tokens.get(at + 2).map(|token| token.text.clone());
        let mut depth = 0;
        let mut end = None;
        let mut consumed = 0;
        for (n, token) in tokens[at..].iter().enumerate() {
            if token.open {
                depth += 1;
            } else if token.close {
                depth -= 1;
                if depth == 0 {
                    end = Some(token.end);
                    consumed = n + 1;
                    break;
                }
            }
        }
        let Some(end) = end else { break };
        if is_rule {
            if let Some(name) = name {
                out.push(RuleSpan { name, range: start..end });
            }
        }
        at += consumed.max(1);
    }
    out
}

pub fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
}

pub fn put(text: &str, name: &str, rule: &str) -> String {
    let mut text = if text.trim().is_empty() { "(version 1)\n".to_string() } else { text.to_string() };
    let all = rules(&text);
    let found = all.iter().rposition(|span| span.name == name).map(|at| (at, all[at].clone()));
    if let Some((at, span)) = found {
        if at + 1 == all.len() {
            text.replace_range(span.range, rule);
            return text;
        }
        let mut range = span.range.clone();
        if text.as_bytes().get(range.end) == Some(&b'\n') {
            range.end += 1;
        }
        text.replace_range(range, "");
    }
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(rule);
    text.push('\n');
    text
}

pub fn remove(text: &str, names: &[String]) -> String {
    let mut spans = rules(text);
    spans.retain(|span| names.contains(&span.name));
    let mut out = text.to_string();
    for span in spans.into_iter().rev() {
        let mut range = span.range;
        if out.as_bytes().get(range.end) == Some(&b'\n') {
            range.end += 1;
        }
        out.replace_range(range, "");
    }
    out
}

fn value_end(tokens: &[Token], at: usize) -> Option<usize> {
    let token = tokens.get(at)?;
    if !token.open {
        return Some(token.end);
    }
    let mut depth = 0;
    for token in &tokens[at..] {
        if token.open {
            depth += 1;
        } else if token.close {
            depth -= 1;
            if depth == 0 {
                return Some(token.end);
            }
        }
    }
    None
}

pub fn set_value(text: &str, index: usize, constraint: &str, field: &str, value_mm_text: &str) -> Option<String> {
    let span = rules(text).get(index)?.clone();
    let inside = &text[span.range.clone()];
    let offset = span.range.start;
    let tokens = tokens(inside);
    let mut constraints = tokens.windows(3).enumerate().filter(|(_, part)| part[0].open && part[1].text == "constraint" && part[2].text == constraint);
    let (start, _) = constraints.next()?;
    if constraints.next().is_some() { return None; }
    let end = value_end(&tokens, start)?;
    let mut fields = tokens.windows(2).enumerate().skip(start + 3)
        .take_while(|(_, part)| part[0].start < end)
        .filter(|(_, part)| part[0].open && part[1].text == field);
    let (at, _) = fields.next()?;
    if fields.next().is_some() { return None; }
    let first = tokens.get(at + 2)?;
    if first.close { return None; }
    let last = value_end(&tokens, at + 2)?;
    if last >= end { return None; }
    let mut out = text.to_owned();
    out.replace_range(first.start + offset..last + offset, value_mm_text);
    Some(out)
}
