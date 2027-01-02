use std::collections::BTreeSet;

pub enum Program {
    Pspice,
    Ltspice,
}

impl Program {
    pub fn name(self) -> &'static str {
        match self {
            Program::Pspice => "PSpice",
            Program::Ltspice => "LTspice",
        }
    }
}

fn after_space_and_bom(bytes: &[u8]) -> &[u8] {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut at = 0;
    while bytes.get(at).is_some_and(|byte| byte.is_ascii_whitespace()) {
        at += 1;
    }
    &bytes[at..]
}

fn starts_ignore_ascii_case(bytes: &[u8], prefix: &[u8]) -> bool {
    bytes.len() >= prefix.len() && bytes[..prefix.len()].eq_ignore_ascii_case(prefix)
}

pub fn unreadable(bytes: &[u8]) -> Option<String> {
    if bytes.starts_with(b"PK\x03\x04") {
        return Some("a ZIP archive, not a SPICE model. Extract it and choose the .lib file inside.".to_string());
    }
    if bytes.starts_with(b"%PDF") {
        return Some("a PDF document, not a SPICE model. Choose the maker's .lib file.".to_string());
    }
    if bytes.starts_with(b"OBSS") {
        return Some("a TINA file, not a SPICE model. Choose the maker's PSpice model.".to_string());
    }
    if bytes.starts_with(b"\xd0\xcf\x11\xe0") {
        return Some("an OrCAD file, not a SPICE model. Choose the .lib file beside it.".to_string());
    }
    let web = after_space_and_bom(bytes);
    if starts_ignore_ascii_case(web, b"<!doctype html") || starts_ignore_ascii_case(web, b"<html") {
        return Some("a web page, not a SPICE model. Open the maker's page in a browser and download the model again.".to_string());
    }
    let without_bom = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let first = without_bom.split(|byte| *byte == b'\n').next().unwrap_or_default();
    if first.trim_ascii_end() == b"* LTspice Encrypted File" {
        return Some(format!(
            "locked to {}. Its maker encrypted it, and no other simulator can read it. Look on the maker's page for an unencrypted version.",
            Program::Ltspice.name()
        ));
    }
    None
}

fn starts_with_word(line: &str, word: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.len() >= word.len() && trimmed[..word.len()].eq_ignore_ascii_case(word)
}

fn subckt_name(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    if !starts_with_word(trimmed, ".subckt") {
        return None;
    }
    trimmed[7..].split_whitespace().next().map(str::to_lowercase)
}

pub fn without_locked_blocks(text: &str) -> Option<(String, Vec<String>)> {
    if !text.lines().any(|line| starts_with_word(line, "$cdnencstart")) {
        return None;
    }
    let mut locked = BTreeSet::new();
    let mut subckt = None;
    let mut encrypted = false;
    let mut out = Vec::new();
    for line in text.split('\n') {
        if let Some(name) = subckt_name(line) {
            subckt = Some(name);
        }
        if starts_with_word(line, "$cdnencstart") {
            encrypted = true;
            if let Some(name) = &subckt {
                locked.insert(name.clone());
            }
            out.push("");
            continue;
        }
        if encrypted {
            if starts_with_word(line, "$cdnencfinish") {
                encrypted = false;
                out.push("");
            } else if starts_with_word(line, ".ends") {
                encrypted = false;
                subckt = None;
                out.push(line);
            } else {
                out.push("");
            }
            continue;
        }
        if starts_with_word(line, ".ends") {
            subckt = None;
        }
        out.push(line);
    }
    Some((out.join("\n"), locked.into_iter().collect()))
}
