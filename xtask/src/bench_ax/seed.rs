use std::fs;
use std::ops::Range;
use std::path::Path;

use kelvin_engine::sexpr::{self, List};

use super::board::{property, text_of};

pub fn edit_file(path: &Path, edit: impl FnOnce(&str) -> Result<String, String>) -> Result<(), String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let edited = edit(&text)?;
    fs::write(path, edited).map_err(|e| format!("write {}: {e}", path.display()))
}

pub fn splice(text: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    let mut out = text.to_string();
    for (span, replacement) in edits {
        out.replace_range(span, &replacement);
    }
    out
}

pub fn without_items(text: &str, mut drop: impl FnMut(&List) -> bool) -> Result<(String, usize), String> {
    let root = sexpr::parse(text).map_err(|e| e.to_string())?;
    let spans: Vec<Range<usize>> = root.children().filter(|item| drop(item)).map(|item| line_span(text, item.span.clone())).collect();
    let count = spans.len();
    Ok((splice(text, spans.into_iter().map(|span| (span, String::new())).collect()), count))
}

fn line_span(text: &str, span: Range<usize>) -> Range<usize> {
    let start = text[..span.start].rfind('\n').map_or(0, |i| i + 1);
    let end = text[span.end..].find('\n').map_or(text.len(), |i| span.end + i + 1);
    start..end
}


pub fn footprint<'a>(root: &'a List<'a>, reference: &str) -> Result<&'a List<'a>, String> {
    root.children()
        .find(|item| item.name() == "footprint" && property(item, "Reference").is_some_and(|p| text_of(p, 1) == reference))
        .ok_or_else(|| format!("no footprint {reference}"))
}

pub fn replace_once(text: &str, find: &str, replacement: &str) -> Result<String, String> {
    match text.matches(find).count() {
        1 => Ok(text.replacen(find, replacement, 1)),
        n => Err(format!("{find:?} occurs {n} times, expected once")),
    }
}

pub fn pad_net(text: &str, reference: &str, pad: &str, net: &str) -> Result<String, String> {
    let root = sexpr::parse(text).map_err(|e| e.to_string())?;
    let part = footprint(&root, reference)?;
    let pad = part.children().find(|p| p.name() == "pad" && text_of(p, 0) == pad).ok_or_else(|| format!("no pad {reference}.{pad}"))?;
    let net_list = pad.child("net").ok_or_else(|| format!("pad {reference} has no net"))?;
    Ok(splice(text, vec![(net_list.span.clone(), format!("(net \"{net}\")"))]))
}
