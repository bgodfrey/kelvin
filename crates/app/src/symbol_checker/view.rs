// Port of KiCad 10.0.8 common/html_message_box.cpp (HTML_MESSAGE_BOX: the text of the messages and the Close button) in Kelvin's look.

use kelvin_engine::kiid::Kiid;
use rune::{Cursor, El, col, el, row, text};

use super::{NO_ISSUES, SymbolChecker};
use crate::shell::State;
use crate::shell::checks::severity_mark;
use crate::shell::dialog_shell::{Body, Footer, Primary, Spec, Width, dialog};
use crate::shell::model::Severity;
use crate::theme::{Colors, radius, space, text as ty};

const WIDTH: f32 = 640.0;
const HEIGHT: f32 = 420.0;
const LINE_H: f32 = 20.0;

pub fn view(s: &State, p: &SymbolChecker, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let clean = p.plain() == [NO_ISSUES];
    let title_text = "Symbol Checker";
    let entries = entries(p, s);
    let rows: Vec<El> = if clean {
        vec![row().key("symbol-checker-line-0").min_h(LINE_H).px(12.0).items_center().child(text(NO_ISSUES).font(ty::BODY).color(c.ink_muted))]
    } else {
        entries.iter().enumerate().map(|(at, entry)| entry_row(entry, at, c)).collect()
    };
    let counts = (!clean).then(|| counts_row(&entries, c));
    let well = col().grow(1.0).min_h(0.0).radius(radius::ROW).fill(c.well).border(0.5, c.edge).py(6.0).role("log").label(title_text).child(crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0)).children(rows));
    let body = col().grow(1.0).min_h(0.0).mx(12.0).my(12.0).gap(8.0).children(counts).child(well);
    let spec = Spec {
        key: "symbol-checker",
        scrim: "symbol-checker-scrim",
        content: "symbol-checker-content",
        width: Width::Fixed(WIDTH),
        height_hint: Some((if clean { 180.0 } else { HEIGHT }) - space::HEADER_H - space::DIALOG_FOOTER_H),
        ..crate::dialogs::sheet_spec(title_text, State::close_symbol_checker)
    };
    let footer = Footer::Actions {
        summary: None,
        error: false,
        extra: Vec::new(),
        cancel: None,
        primary: Primary::Ready { key: "symbol-checker-close".to_owned(), label: "Close".to_owned(), press: State::close_symbol_checker },
    };
    dialog(s, window, spec, Body::Fill(body), footer)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Error,
    Warning,
    Info,
}

struct Entry {
    plain: String,
    runs: Vec<(String, bool)>,
    mark: Mark,
    pin: Option<Kiid>,
}

fn classify(plain: &str) -> Mark {
    if plain.starts_with("Warning:") {
        Mark::Warning
    } else if plain.starts_with("Info:") {
        Mark::Info
    } else {
        Mark::Error
    }
}

fn pin_mention(plain: &str) -> Option<(String, Option<String>)> {
    let lower = plain.to_ascii_lowercase();
    let at = lower.find(" pin ")?;
    let rest = &plain[at + 5..];
    let token_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let token = &rest[..token_end];
    let number = token.split('(').next().unwrap_or(token);
    if number.is_empty() || !number.chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let trimmed = rest[token_end..].trim_start();
    let name = trimmed.strip_prefix('\'').and_then(|quoted| quoted.find('\'')).map(|end| trimmed[1..1 + end].to_owned());
    Some((number.to_owned(), name))
}

fn pin_target(plain: &str, s: &State) -> Option<Kiid> {
    let (number, name) = pin_mention(plain)?;
    let pins = &s.symbol_editor.pin_rows;
    let hits: Vec<_> = pins.iter().filter(|pin| pin.number == number && name.as_ref().is_none_or(|wanted| &pin.name == wanted)).collect();
    if hits.len() == 1 {
        return Some(hits[0].id);
    }
    if name.is_some() {
        let by_number: Vec<_> = pins.iter().filter(|pin| pin.number == number).collect();
        if by_number.len() == 1 {
            return Some(by_number[0].id);
        }
    }
    None
}

fn entries(p: &SymbolChecker, s: &State) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    let mut runs: Vec<(String, bool)> = Vec::new();
    for line in &p.lines {
        let plain: String = line.iter().map(|(text, _)| text.as_str()).collect();
        if plain.trim().is_empty() {
            if !runs.is_empty() {
                out.push(Entry::from_runs(std::mem::take(&mut runs), s));
            }
            continue;
        }
        if !runs.is_empty() {
            runs.push((" ".to_owned(), false));
        }
        runs.extend(line.iter().cloned());
    }
    if !runs.is_empty() {
        out.push(Entry::from_runs(runs, s));
    }
    out
}

impl Entry {
    fn from_runs(runs: Vec<(String, bool)>, s: &State) -> Entry {
        let plain: String = runs.iter().map(|(text, _)| text.as_str()).collect();
        let mark = classify(&plain);
        let pin = pin_target(&plain, s);
        Entry { plain, runs, mark, pin }
    }
}

fn mark_el(mark: Mark, c: &Colors) -> El {
    match mark {
        Mark::Error => severity_mark(Severity::Error, c),
        Mark::Warning => severity_mark(Severity::Warning, c),
        Mark::Info => el().size(4.0, 4.0).radius(radius::FULL).fill(c.ink_muted),
    }
}

fn counts_row(entries: &[Entry], c: &Colors) -> El {
    let mut errors = 0usize;
    let mut warnings = 0usize;
    let mut infos = 0usize;
    for entry in entries {
        match entry.mark {
            Mark::Error => errors += 1,
            Mark::Warning => warnings += 1,
            Mark::Info => infos += 1,
        }
    }
    let mut segments: Vec<El> = Vec::new();
    let mut segment = |mark: Mark, count: usize, word: &str| {
        if count == 0 {
            return;
        }
        let label = if count == 1 { format!("1 {word}") } else { format!("{count} {word}s") };
        segments.push(row().gap(crate::theme::step::S1H).items_center().child(mark_el(mark, c)).child(text(label).font(ty::LABEL).color(c.ink_muted)));
    };
    segment(Mark::Error, errors, "error");
    segment(Mark::Warning, warnings, "warning");
    segment(Mark::Info, infos, "info");
    row().key("symbol-checker-counts").px(12.0).gap(16.0).items_center().children(segments)
}

fn entry_row(entry: &Entry, at: usize, c: &Colors) -> El {
    let mut words: Vec<(String, bool, bool)> = Vec::new();
    let mut spaced = false;
    for (run, bold) in &entry.runs {
        for (index, word) in run.split(' ').enumerate() {
            spaced |= index > 0;
            if word.is_empty() {
                continue;
            }
            words.push((word.to_owned(), *bold, spaced && !words.is_empty()));
            spaced = false;
        }
        spaced |= run.ends_with(' ');
    }
    let followed: Vec<bool> = words.iter().skip(1).map(|word| word.2).chain([false]).collect();
    let words = words.into_iter().zip(followed).map(|((word, bold, _), space_after)| {
        let label = text(word).font(if bold { ty::BODY_STRONG } else { ty::BODY }).color(c.ink);
        if space_after { label.mr(4.0) } else { label }
    });
    let mark_cell = row().w(16.0).shrink().justify_center().items_center().child(mark_el(entry.mark, c));
    let message = row().grow(1.0).min_w(0.0).flex_wrap().items_center().children(words);
    let base = row().key(format!("symbol-checker-line-{at}")).min_h(LINE_H).px(12.0).gap(8.0).items_center().child(mark_cell).child(message);
    match entry.pin {
        Some(pin) => {
            let plain = entry.plain.clone();
            base.radius(radius::ROW).hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).role("button").label(format!("Select the pin and close: {plain}")).on_press(move |s: &mut State| {
                s.set_selection([pin].into_iter().collect());
                s.close_symbol_checker();
            })
        }
        None => base,
    }
}
