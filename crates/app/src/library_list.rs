use kelvin_engine::core::Engine;
use kelvin_engine::library::LibraryKind;
use kelvin_engine::library::pattern::{CombinedMatcher, SearchTerm};
use kelvin_engine::sch::lib_symbol::str_num_cmp_ignore_case;
use rune::{Color, Cursor, El, KeyEvent, Tx, col, row, text};

use crate::shell::State;
use crate::shell::chrome::{Cut, group_label, scrolled};
use crate::symbol_viewer::atoi;
use crate::theme::{Colors, radius, text as ty};

pub const ROW_H: f32 = 28.0;

pub struct LibraryEntry {
    pub name: String,
    pub pinned: bool,
}

fn terms(filter: &str) -> impl Iterator<Item = String> + '_ {
    filter.split([' ', '\t', '\r', '\n']).filter(|term| !term.is_empty()).map(str::to_lowercase)
}

pub fn nicknames(engine: &Engine, kind: LibraryKind) -> Vec<String> {
    let mut nicknames: Vec<String> = engine.libraries().chooser_rows(kind).map(|row| row.nickname.clone()).collect();
    nicknames.sort_by(|a, b| str_num_cmp_ignore_case(a, b));
    nicknames
}

pub fn matching(nicknames: &[String], pinned: &[String], filter: &str) -> Vec<LibraryEntry> {
    let mut matches: Vec<&String> = Vec::new();
    if filter.is_empty() {
        matches.extend(nicknames.iter());
    } else {
        for term in terms(filter) {
            let matcher = CombinedMatcher::new(&term);
            matches.extend(nicknames.iter().filter(|nickname| matcher.find(&nickname.to_lowercase()).is_some()));
        }
    }
    let (pinned_matches, other_matches): (Vec<&String>, Vec<&String>) = matches.into_iter().partition(|nickname| pinned.contains(nickname));
    let entry = |pinned| move |name: &String| LibraryEntry { name: name.clone(), pinned };
    pinned_matches.into_iter().map(entry(true)).chain(other_matches.into_iter().map(entry(false))).collect()
}

pub fn matchers(filter: &str) -> Vec<(String, CombinedMatcher)> {
    terms(filter).map(|term| (term.clone(), CombinedMatcher::new(&term))).collect()
}

pub fn found(matchers: &[(String, CombinedMatcher)], search_terms: &[SearchTerm], count: usize) -> bool {
    matchers.iter().all(|(term, matcher)| matcher.score_terms(search_terms).0 != 0 || term.parse::<f64>().is_ok() && atoi(term) == count as i64)
}

pub struct Line<'a> {
    pub name: &'a str,
    pub label: String,
    pub on: bool,
    pub wash: Color,
    pub keys: fn(&mut State, &KeyEvent, &mut Tx) -> bool,
}

pub fn line(c: &Colors, line: Line) -> El {
    row().h(ROW_H)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if line.on { line.wash } else { Color::TRANSPARENT })
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .role("row")
        .checked(line.on)
        .label(line.label)
        .focusable(true)
        .on_key(line.keys)
        .child(Cut::Middle.text(line.name.to_owned()).font(if line.on { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink).min_w(0.0).grow(1.0))
}

pub fn pane(c: &Colors, title: &'static str, width: f32, filter: El, rows: El, empty: Option<&str>) -> El {
    let empty = empty.map(|words| col().px(12.0).py(4.0).child(text(words.to_owned()).font(ty::LABEL).color(c.ink_muted).wrap()));
    col().w(width)
        .shrink()
        .border_sides([0.0, 0.0, 0.0, 0.5], c.rule)
        .child(group_label(c, title))
        .child(filter)
        .child(scrolled(col().grow(1.0).min_h(0.0).px(4.0)).child(rows).children(empty))
}
