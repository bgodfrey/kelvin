// Port of KiCad 10.0.8 common/string_utils.cpp (EscapeString, UnescapeString, PrintableCharCount, EscapeHTML) and common/common.cpp (ExpandTextVars, ResolveTextVars).
const MAX_RESOLVE_DEPTH: i32 = 6;
pub(crate) const ESCAPED_DOLLAR: &str = "<<<ESC_DOLLAR:";
const ESCAPED_AT: &str = "<<<ESC_AT:";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscapeContext {
    NetName,
    LibId,
    LegacyLibId,
    Ipc,
    QuotedStr,
    JsStr,
    Line,
    Filename,
    NoSpace,
    Csv,
}

pub fn escape_string(source: &str, context: EscapeContext) -> String {
    use EscapeContext::*;
    let mut converted = String::with_capacity(source.len());
    for c in source.chars() {
        match (context, c) {
            (NetName, '/') => converted.push_str("{slash}"),
            (NetName, '\n' | '\r') => {}
            (LegacyLibId, '/') => converted.push_str("{slash}"),
            (LibId | LegacyLibId, '\\') => converted.push_str("{backslash}"),
            (LibId | LegacyLibId, '<') => converted.push_str("{lt}"),
            (LibId | LegacyLibId, '>') => converted.push_str("{gt}"),
            (LibId | LegacyLibId, ':') => converted.push_str("{colon}"),
            (LibId | LegacyLibId, '"') => converted.push_str("{dblquote}"),
            (LibId | LegacyLibId, '\n' | '\r') => {}
            (Ipc, '/') => converted.push_str("{slash}"),
            (Ipc, ',') => converted.push_str("{comma}"),
            (Ipc, '"') => converted.push_str("{dblquote}"),
            (QuotedStr, '"') => converted.push_str("{dblquote}"),
            (JsStr, c) if c as u32 >= 0x7F || matches!(c, '\'' | '"' | '\\' | '(' | ')') => converted.push_str(&format!("\\u{:04X}", c as u32)),
            (Line, '\n' | '\r') => converted.push_str("{return}"),
            (Filename, '/') => converted.push_str("{slash}"),
            (Filename, '\\') => converted.push_str("{backslash}"),
            (Filename, '"') => converted.push_str("{dblquote}"),
            (Filename, '<') => converted.push_str("{lt}"),
            (Filename, '>') => converted.push_str("{gt}"),
            (Filename, '|') => converted.push_str("{bar}"),
            (Filename, ':') => converted.push_str("{colon}"),
            (Filename, '\t') => converted.push_str("{tab}"),
            (Filename, '\n' | '\r') => converted.push_str("{return}"),
            (NoSpace, ' ') => converted.push_str("{space}"),
            (Csv, ',') => converted.push_str("{comma}"),
            (Csv, '\n' | '\r') => converted.push_str("{return}"),
            (_, c) => converted.push(c),
        }
    }
    converted
}

pub fn unescape_string(source: &str) -> String {
    if !source.contains('{') {
        return source.to_string();
    }
    let chars: Vec<char> = source.chars().collect();
    let source_len = chars.len();
    if source_len <= 2 {
        return source.to_string();
    }
    let mut newbuf = String::with_capacity(source.len());
    let mut prev;
    let mut ch = '\0';
    let mut i = 0;
    while i < source_len {
        prev = ch;
        ch = chars[i];
        if ch == '{' {
            let mut token = String::new();
            let mut depth = 1;
            let mut terminated = false;
            i += 1;
            while i < source_len {
                ch = chars[i];
                if ch == '{' {
                    depth += 1;
                } else if ch == '}' {
                    depth -= 1;
                }
                if depth <= 0 {
                    terminated = true;
                    break;
                }
                token.push(ch);
                i += 1;
            }
            if !terminated {
                newbuf.push('{');
                newbuf.push_str(&unescape_string(&token));
            } else if matches!(prev, '$' | '~' | '^' | '_') {
                newbuf.push('{');
                newbuf.push_str(&unescape_string(&token));
                newbuf.push('}');
            } else {
                match token.as_str() {
                    "dblquote" => newbuf.push('"'),
                    "quote" => newbuf.push('\''),
                    "lt" => newbuf.push('<'),
                    "gt" => newbuf.push('>'),
                    "backslash" => newbuf.push('\\'),
                    "slash" => newbuf.push('/'),
                    "bar" => newbuf.push('|'),
                    "comma" => newbuf.push(','),
                    "colon" => newbuf.push(':'),
                    "space" => newbuf.push(' '),
                    "dollar" => newbuf.push('$'),
                    "tab" => newbuf.push('\t'),
                    "return" => newbuf.push('\n'),
                    "brace" => newbuf.push('{'),
                    _ => {
                        newbuf.push('{');
                        newbuf.push_str(&unescape_string(&token));
                        newbuf.push('}');
                    }
                }
            }
        } else {
            newbuf.push(ch);
        }
        i += 1;
    }
    newbuf
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ExpandFlags {
    pub for_uri: bool,
    pub for_erc_drc: bool,
}

pub type Resolver<'a> = &'a dyn Fn(&mut String) -> bool;

fn starts_at(chars: &[char], position: usize, marker: &str) -> bool {
    let length = marker.chars().count();
    position + length <= chars.len() && chars[position..position + length].iter().copied().eq(marker.chars())
}

fn copy_marker_body(chars: &[char], i: &mut usize, target: &mut String) {
    let mut brace_count = 1;
    while *i < chars.len() && brace_count > 0 {
        if chars[*i] == '{' {
            brace_count += 1;
        } else if chars[*i] == '}' {
            brace_count -= 1;
        }
        target.push(chars[*i]);
        *i += 1;
    }
}

pub fn expand_text_vars(source: &str, resolver: Option<Resolver>, flags: ExpandFlags, depth: i32) -> String {
    let chars: Vec<char> = source.chars().collect();
    let source_len = chars.len();
    let mut newbuf = String::with_capacity(source.len());
    let mut i = 0;
    while i < source_len {
        let marker = [ESCAPED_DOLLAR, ESCAPED_AT].into_iter().find(|marker| starts_at(&chars, i, marker));
        if let Some(marker) = marker {
            newbuf.push_str(marker);
            i += marker.chars().count();
            copy_marker_body(&chars, &mut i, &mut newbuf);
            continue;
        }
        if chars[i] == '\\' && i + 1 < source_len && !flags.for_uri && matches!(chars[i + 1], '$' | '@') && i + 2 < source_len && chars[i + 2] == '{' {
            newbuf.push_str(if chars[i + 1] == '$' { ESCAPED_DOLLAR } else { ESCAPED_AT });
            i += 3;
            copy_marker_body(&chars, &mut i, &mut newbuf);
            continue;
        }
        if matches!(chars[i], '$' | '@') && i + 1 < source_len && chars[i + 1] == '{' {
            let is_math_expr = chars[i] == '@';
            let mut token = String::new();
            let mut brace_depth = 1;
            i += 2;
            while i < source_len {
                let marker = [ESCAPED_DOLLAR, ESCAPED_AT].into_iter().find(|marker| starts_at(&chars, i, marker));
                if let Some(marker) = marker {
                    token.push_str(marker);
                    i += marker.chars().count();
                    copy_marker_body(&chars, &mut i, &mut token);
                    continue;
                }
                if chars[i] == '{' {
                    brace_depth += 1;
                    token.push('{');
                } else if chars[i] == '}' {
                    brace_depth -= 1;
                    if brace_depth == 0 {
                        break;
                    }
                    token.push('}');
                } else {
                    token.push(chars[i]);
                }
                i += 1;
            }
            if token.is_empty() {
                i += 1;
                continue;
            }
            let has_nested = token.contains("${") || token.contains("@{");
            if is_math_expr {
                if has_nested && depth < MAX_RESOLVE_DEPTH {
                    token = expand_text_vars(&token, resolver, flags, depth + 1);
                }
                newbuf.push_str(&format!("@{{{token}}}"));
            } else {
                if has_nested && depth < MAX_RESOLVE_DEPTH {
                    token = expand_text_vars(&token, resolver, flags, depth + 1);
                }
                let diagnostic = ["ERC_WARNING", "ERC_ERROR", "DRC_WARNING", "DRC_ERROR"].iter().any(|prefix| token.starts_with(prefix));
                if !flags.for_erc_drc && diagnostic {
                } else if resolver.is_some_and(|resolve| resolve(&mut token)) {
                    newbuf.push_str(&token);
                } else {
                    newbuf.push_str(&format!("${{{token}}}"));
                }
            }
        } else {
            newbuf.push(chars[i]);
        }
        i += 1;
    }
    newbuf
}

pub fn resolve_text_vars(source: &str, resolver: Option<Resolver>, depth: &mut i32) -> String {
    let mut text = source.to_string();
    while (text.contains("${") || text.contains("@{")) && {
        *depth += 1;
        *depth <= MAX_RESOLVE_DEPTH
    } {
        text = expand_text_vars(&text, resolver, ExpandFlags::default(), 0);
        if text.contains("@{") {
            text = crate::text_eval::evaluate(&text);
        }
    }
    text
}

pub fn restore_escaped_markers(text: &str) -> String {
    text.replace(ESCAPED_DOLLAR, "${").replace(ESCAPED_AT, "@{")
}

pub fn printable_char_count(text: &str) -> i32 {
    let chars: Vec<char> = text.chars().collect();
    let mut char_count = 0;
    let mut overbar_depth = -1;
    let mut super_sub_depth = -1;
    let mut brace_nesting = 0;
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        let opens_brace = chars.get(i + 1) == Some(&'{');
        if ch == '\t' {
            i += 1;
            continue;
        } else if (ch == '^' || ch == '_') && super_sub_depth == -1 {
            if opens_brace {
                i += 2;
                super_sub_depth = brace_nesting;
                brace_nesting += 1;
                continue;
            }
        } else if ch == '~' && overbar_depth == -1 {
            if opens_brace {
                i += 2;
                overbar_depth = brace_nesting;
                brace_nesting += 1;
                continue;
            }
        } else if ch == '{' {
            brace_nesting += 1;
        } else if ch == '}' {
            if brace_nesting > 0 {
                brace_nesting -= 1;
            }
            if brace_nesting == super_sub_depth {
                super_sub_depth = -1;
                i += 1;
                continue;
            }
            if brace_nesting == overbar_depth {
                overbar_depth = -1;
                i += 1;
                continue;
            }
        }
        char_count += 1;
        i += 1;
    }
    char_count
}

pub fn escape_html(text: &str) -> String {
    let mut converted = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => converted.push_str("&quot;"),
            '\'' => converted.push_str("&apos;"),
            '&' => converted.push_str("&amp;"),
            '<' => converted.push_str("&lt;"),
            '>' => converted.push_str("&gt;"),
            _ => converted.push(c),
        }
    }
    converted
}
