// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/backplane_merge.cpp (RuleName, SplitRules, EditRules).

const BLANK: [char; 3] = [' ', '\t', '\n'];

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Part {
    pub key: String,
    text: String,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Insert<'a> {
    Last,
    First,
    Before(&'a str),
}

pub(super) fn rule_key(name: &str) -> String {
    format!("rule {name}")
}

pub(super) fn rule_name(form: &str) -> String {
    let Some(rest) = form.find('(').and_then(|open| form[open + 1..].trim_start().strip_prefix("rule")).filter(|rest| rest.starts_with(|c: char| c.is_ascii_whitespace())) else {
        return String::new();
    };
    let rest = rest.trim_start();
    let Some(quoted) = rest.strip_prefix('"') else {
        return rest.chars().take_while(|c| !c.is_ascii_whitespace() && *c != '(' && *c != ')').collect();
    };
    let mut name = String::new();
    let mut chars = quoted.chars();
    while let Some(c) = chars.next().filter(|c| *c != '"') {
        name.push(if c == '\\' { chars.next().unwrap_or(c) } else { c });
    }
    name
}

fn line_end(text: &str, from: usize) -> usize {
    text[from..].find('\n').map_or(text.len(), |at| from + at + 1)
}

fn form_end(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let (mut at, mut depth) = (start, 0);
    while at < bytes.len() {
        match bytes[at] {
            b'"' => {
                at += 1;
                while at < bytes.len() && bytes[at] != b'"' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
            }
            b'#' => at = line_end(text, at) - 1,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    at += 1;
                    break;
                }
            }
            _ => {}
        }
        at += 1;
    }
    at = at.min(bytes.len());
    while at < bytes.len() && bytes[at] != b'\n' && bytes[at].is_ascii_whitespace() {
        at += 1;
    }
    if bytes.get(at) == Some(&b'\n') { at + 1 } else { at }
}

pub(super) fn split_rules(text: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut pending = String::new();
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        if c == '#' {
            let end = line_end(text, at);
            pending += &text[at..end];
            at = end;
        } else if c != '(' {
            pending.push(c);
            at += c.len_utf8();
        } else {
            let end = form_end(text, at);
            let form = &text[at..end];
            let name = rule_name(form);
            let key = if !name.is_empty() {
                rule_key(&name)
            } else if form.starts_with("(version") {
                "version".to_string()
            } else {
                format!("form {form}")
            };
            parts.push(Part { key, text: format!("{}{form}", pending.trim_start_matches(BLANK)) });
            pending.clear();
            at = end;
        }
    }
    let trailing = pending.trim_start_matches(BLANK);
    if !trailing.is_empty() {
        parts.push(Part { key: "trailing".to_string(), text: trailing.to_string() });
    }
    parts
}

fn join(parts: &[Part]) -> String {
    let texts: Vec<String> = parts.iter().map(|part| if part.text.is_empty() || part.text.ends_with('\n') { part.text.clone() } else { format!("{}\n", part.text) }).collect();
    texts.join("\n")
}

fn take_header(part: &mut Part) -> String {
    let (mut at, mut last_blank) = (0, None);
    while at < part.text.len() {
        let end = line_end(&part.text, at);
        let line = part.text[at..end].trim_start();
        if line.is_empty() {
            last_blank = Some(end);
        } else if !line.starts_with('#') {
            break;
        }
        at = end;
    }
    let Some(blank) = last_blank else { return String::new() };
    let rest = part.text.split_off(blank);
    std::mem::replace(&mut part.text, rest).trim_end().to_string()
}

pub(super) fn edit_rules(text: &str, upserts: &[String], removes: &[String], insert: Insert) -> String {
    let removed: Vec<String> = removes.iter().map(|name| rule_key(name)).collect();
    let mut parts = split_rules(text);
    parts.retain(|part| !removed.contains(&part.key));
    if parts.first().is_none_or(|part| part.key != "version") {
        parts.insert(0, Part { key: "version".to_string(), text: "(version 2)\n".to_string() });
    }
    let end = if parts.last().is_some_and(|part| part.key == "trailing") { parts.len() - 1 } else { parts.len() };
    let mut at = match insert {
        Insert::First => 1,
        Insert::Last => end,
        Insert::Before(name) => parts.iter().position(|part| part.key == rule_key(name)).unwrap_or(end),
    };
    let mut header_taken = false;
    for text in upserts {
        let key = rule_key(&rule_name(text));
        if let Some(part) = parts.iter_mut().find(|part| part.key == key) {
            let comments = part.text.find('(').map_or("", |form| &part.text[..form]);
            part.text = format!("{comments}{text}");
            continue;
        }
        if insert == Insert::First && !header_taken && parts.len() > 1 {
            let header = take_header(&mut parts[1]);
            if !header.is_empty() {
                parts[0].text = format!("{}\n\n{header}\n", parts[0].text.trim_end());
            }
        }
        header_taken = true;
        parts.insert(at, Part { key, text: text.clone() });
        at += 1;
    }
    join(&parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "(version 1)\n\n# Header\n\n# near one\n(rule one\n\t(constraint clearance (min 1mm)) # (\n)\n(rule \"t (w) o\" (constraint track_width (min 2mm)))\n\n# tail\n";
    const NEW: &str = "(rule \"new\"\n\t(constraint clearance (min 3mm))\n)\n";

    #[test]
    fn parts_keep_their_comments_and_names() {
        let keys: Vec<String> = split_rules(FILE).into_iter().map(|part| part.key).collect();
        assert_eq!(keys, ["version", "rule one", "rule t (w) o", "trailing"]);
    }

    #[test]
    fn a_new_rule_goes_before_the_trailing_comment() {
        let edited = edit_rules(FILE, &[NEW.to_string()], &["one".to_string()], Insert::Last);
        assert_eq!(edited, format!("(version 1)\n\n(rule \"t (w) o\" (constraint track_width (min 2mm)))\n\n{NEW}\n# tail\n"));
    }

    #[test]
    fn a_rule_put_first_leaves_the_header_on_top() {
        let edited = edit_rules(FILE, &[NEW.to_string()], &[], Insert::First);
        assert!(edited.starts_with(&format!("(version 1)\n\n# Header\n\n{NEW}\n# near one\n(rule one\n")), "{edited}");
    }

    #[test]
    fn a_replaced_rule_keeps_its_place_and_comments() {
        let edited = edit_rules(FILE, &["(rule \"one\"\n)\n".to_string()], &[], Insert::Last);
        assert!(edited.contains("# near one\n(rule \"one\"\n)\n\n(rule \"t (w) o\""), "{edited}");
    }
}
