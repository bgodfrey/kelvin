// Port of KiCad 10.0.8 thirdparty/nanosvg/nanosvg.cpp (nsvg__parseContent, nsvg__parseElement, nsvg__parseXML).

use super::scalar::{is_space, skip_space};

const MAX_ATTRIBS: usize = 256;

pub(super) enum Event<'a> {
    Start { name: &'a [u8], attrs: Vec<(&'a [u8], &'a [u8])> },
    End { name: &'a [u8] },
    Content(&'a [u8]),
}

fn split_after(s: &[u8], stop: impl Fn(u8) -> bool) -> (&[u8], &[u8]) {
    let end = s.iter().position(|&c| stop(c)).unwrap_or(s.len());
    let (before, rest) = s.split_at(end);
    (before, rest.get(1..).unwrap_or_default())
}

fn element<'a>(s: &'a [u8], events: &mut Vec<Event<'a>>) {
    let s = skip_space(s);
    let (start, s) = s.strip_prefix(b"/").map_or((true, s), |s| (false, s));
    if matches!(s, [] | [b'?' | b'!', ..]) {
        return;
    }
    let (name, mut s) = split_after(s, is_space);
    if !start {
        events.push(Event::End { name });
        return;
    }
    let mut end = false;
    let mut attrs = Vec::new();
    while 2 * attrs.len() < MAX_ATTRIBS - 3 {
        s = skip_space(s);
        end = s.starts_with(b"/");
        if end || s.is_empty() {
            break;
        }
        let (attr_name, rest) = split_after(s, |c| is_space(c) || c == b'=');
        let Some(at) = rest.iter().position(|c| matches!(c, b'"' | b'\'')) else { break };
        let quote = rest[at];
        let (value, rest) = split_after(&rest[at + 1..], |c| c == quote);
        attrs.push((attr_name, value));
        s = rest;
    }
    events.push(Event::Start { name, attrs });
    if end {
        events.push(Event::End { name });
    }
}

pub(super) fn parse_xml(input: &[u8]) -> Vec<Event<'_>> {
    let mut events = Vec::new();
    let mut rest = input;
    while let Some(tag) = rest.iter().position(|&c| c == b'<') {
        let content = skip_space(&rest[..tag]);
        if !content.is_empty() {
            events.push(Event::Content(content));
        }
        rest = &rest[tag + 1..];
        let Some(close) = rest.iter().position(|&c| c == b'>') else { break };
        element(&rest[..close], &mut events);
        rest = &rest[close + 1..];
    }
    events
}
