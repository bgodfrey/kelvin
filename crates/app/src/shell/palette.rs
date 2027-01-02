pub(in crate::shell) mod enable;
pub mod about;
pub mod report;
pub mod form;
pub(in crate::shell) mod form_footer;
pub mod form_apply;
pub mod form_export;
pub mod form_job;
pub mod form_many;
pub mod form_import;
pub mod form_table;
pub mod form_alternates;
pub mod form_report;
pub mod form_rebase;
mod form_names;
mod form_zone;
pub mod hotkeys;
pub mod menu;
pub mod menubar;
mod kicad_words;
mod aliases;
mod mode;
mod fab_report;

use crate::shell::chrome::Cut;
use kelvin_engine::core::{COMMANDS, CommandDef};
use rune::{Cursor, El, Icon, Key, Span, TextEdit, Tx, col, el, icon, rich, row, spacer, text, text_input};

use super::classified::classified;
use super::keymap::{Action, Binding, Preset, Scope, command_scope, kicad_caps};
use super::model::{ComponentEntry, Place};
use super::{List, State, View, checks, chrome::caps, icons};
use crate::dialogs::Dialog;
use crate::theme::{Colors, motion, radius, space, text as ty};

pub use form_apply::open_form;
pub(crate) use form_rebase::{change_form, dirty, docked_form, panel_width};
pub use enable::{disabled, reason_for_action};

pub(super) const WIDTH: f32 = 600.0;
const ITEM_H: f32 = space::CONTROL;
const GROUP_H: f32 = space::ROW_H;
const RECENT: usize = 5;
const ENGINE_META: &str = "Agent";
const ENGINE_RANK: i32 = 10_000;
const KEYWORD_BONUS: i32 = 20;
const SUGGESTED: [Action; 8] = [
    Action::ZoomFit,
    Action::ZoomSelection,
    Action::ViewSchematic,
    Action::ViewBoard,
    Action::SheetBack,
    Action::CycleLayerColors,
    Action::ToggleUnits,
    Action::SwitchKeymap,
];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Command(Action),
    Engine(&'static str),
    Menu(&'static str),
    Language(usize),
    Plugin(usize),
    Native(String),
    Part(usize),
    Violation(u32),
    Net(i32),
    Layout(super::layouts::Choose),
    Lcsc(String),
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub target: Target,
    pub label: String,
    pub matched: Vec<usize>,
    pub meta: String,
    pub score: i32,
    pub disabled: Option<&'static str>,
}

classified! {
#[derive(Default)]
pub struct Session {
    Tab pub form: Option<form::Form>,
    Tab pub form_from_list: bool,
    Window pub recent: Vec<Target>,
    Window pub saw_kicad_keys: bool,
    Window pub spare: TextEdit,
    Window pub list_orders: std::collections::HashMap<&'static str, Vec<String>>,
    Window pub recent_lengths: std::collections::HashMap<&'static str, Vec<i32>>,
    Window pub hotkeys: Option<super::keymap::editor::Editor>,
    Window pub about: Option<about::About>,
    Window pub report: Option<Box<report::Report>>,
    Window pub report_drafts: std::collections::HashMap<Option<super::feedback::DocId>, report::Saved>,
    Window pub more: bool,
    Window pub menu: Option<menu::Menu>, Window pub text_menu: Option<rune::TextMenu>,
    Window pub action_search: Option<menu::part::Search>,
    Window pub alt_down: Option<i64>,
    Window pub dialogs: Option<std::collections::HashMap<String, crate::dialogs::Values>>,
    Tab pub import_layers: Option<ImportLayers>,
    Tab pub import_step: Option<crate::shell::import::ImportStep>,
    Window pub exports: Vec<form::Running>,
    Window pub exports_started: u64,
    Window pub printers: super::print_board::Printers,
}
}

pub struct ImportLayers {
    pub file: std::path::PathBuf,
    pub layers: Vec<serde_json::Value>,
    pub chosen: Option<(serde_json::Value, bool)>,
}

impl Session {
    pub fn remember(&mut self, target: Target) {
        self.recent.retain(|t| *t != target);
        self.recent.insert(0, target);
        self.recent.truncate(RECENT);
    }
}

#[derive(Clone)]
pub(super) struct Runnable {
    pub(super) target: Target,
    pub(super) label: String,
    name: Option<&'static str>,
    aliases: Vec<&'static str>,
    meta: String,
}

fn command_label<'a>(s: &'a State, name: &'a str) -> String {
    super::chrome::ellipsis(s.tr(if name == "Select item(s)" { "Select Items" } else { name }))
}

pub(super) fn runnables(s: &State, in_view: impl Fn(Scope) -> bool) -> Vec<Runnable> {
    let binds = &s.keymap.binds;
    let own = |b: &Binding| b.scope != Scope::Everywhere && in_view(b.scope);
    let replaced = |b: &Binding| b.scope == Scope::Everywhere && binds.iter().any(|o| own(o) && o.name == b.name);
    let board_visible = super::workspace::split::shows(s, View::Board);
    let actions = binds.iter().filter(|b| (in_view(b.scope) || (board_visible && b.action == Action::RouteAutoroute)) && !replaced(b) && crate::ai_switch::visible(s, b.action)).map(|b| {
        let size = super::gerbview::page_size_of(b.action);
        let label = match size {
            Some(size) => format!("Page size: {}", super::gerbview::page_label(size)),
            None => command_label(s, &b.name),
        };
        Runnable {
            target: Target::Command(b.action), label, name: None,
            aliases: aliases::words(s, &Target::Command(b.action)),
            meta: if size.is_some() { String::new() } else { b.group.to_owned() },
        }
    });
    let commands = COMMANDS.iter().filter(|def| def.name != "board.inject_marker" && in_view(command_scope(def)) && (def.name == "board.test_points" || Dialog::of_command(def.name).is_none())).map(|def: &'static CommandDef| Runnable {
        target: Target::Engine(def.name),
        label: def.title.to_owned(),
        name: Some(def.name),
        aliases: aliases::words(s, &Target::Engine(def.name)),
        meta: ENGINE_META.to_owned(),
    });
    let mut all: Vec<Runnable> = actions.chain(commands).chain(plugin_commands(s)).chain(super::layouts::palette_rows(s).into_iter().map(|(choice, label)| Runnable { target: Target::Layout(choice), label, name: None, aliases: Vec::new(), meta: "Layouts".to_owned() })).collect();
    all.retain(|r| (s.tour.is_none() || super::tour::search::allows(s, &r.target)) && (s.product.is_none() || disabled(s, &r.target) != Some(super::assembly::NOT_HERE)));
    all
}

fn plugin_commands(s: &State) -> Vec<Runnable> {
    if !matches!(s.ui.view, View::Board | View::Schematic) {
        return Vec::new();
    }
    let listed = s.native.listed().filter(|plugin| s.ui.view != View::Board || !s.keymap.opens_panel(plugin)).map(|plugin| {
        let meta = match plugin.scope {
            kelvin_plugins::Scope::Project => "Project plugin",
            kelvin_plugins::Scope::User => "Plugin",
            kelvin_plugins::Scope::BuiltIn => "Built-in",
        };
        Runnable { target: Target::Native(plugin.manifest.id.clone()), label: plugin.manifest.name.clone(), name: None, aliases: Vec::new(), meta: meta.to_owned() }
    });
    let broken = s.native.broken().iter().map(|broken| Runnable { target: Target::Native(broken.id.clone()), label: broken.id.clone(), name: None, aliases: Vec::new(), meta: "Plugin with an error".to_owned() });
    let external = s.plugins.entries.iter().filter(|_| s.ui.view == View::Board).map(|entry| Runnable {
        target: Target::Plugin(entry.index),
        label: entry.name.clone(),
        name: None,
        aliases: Vec::new(),
        meta: entry.description.clone(),
    });
    listed.chain(broken).chain(external).collect()
}

#[cfg(test)]
pub(crate) fn listed(s: &State) -> Vec<Target> {
    runnables(s, |scope| scope.applies(s.area())).into_iter().map(|r| r.target).collect()
}

fn recency(s: &State, target: &Target) -> i32 {
    s.palette.recent.iter().position(|t| t == target).map_or(0, |p| 24 - 4 * p as i32)
}

fn hit(s: &State, r: Runnable, score: i32, matched: Vec<usize>) -> Hit {
    with_reason(s, Hit { target: r.target, label: r.label, matched, meta: r.meta, score, disabled: None })
}

fn with_reason(s: &State, mut hit: Hit) -> Hit {
    if s.tour.is_some() && hit.target == Target::Engine("board.optimize_tracks") {
        hit.meta = "R1 → D1".into();
    }
    hit.disabled = disabled(s, &hit.target);
    if let Some(reason) = hit.disabled {
        hit.meta = reason.to_owned();
    }
    hit
}

pub struct Group {
    pub title: String,
    pub hits: Vec<Hit>,
}

fn word_start(prev: Option<char>, ch: char) -> bool {
    prev.is_none_or(|p| !p.is_alphanumeric() || (p.is_lowercase() && ch.is_uppercase()))
}

#[derive(Default)]
struct Scratch {
    chars: Vec<(usize, char)>,
    lower: Vec<char>,
}

thread_local! {
    static SCRATCH: std::cell::RefCell<Scratch> = std::cell::RefCell::new(Scratch::default());
}

fn lowered(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn contains_in_order(q: &[char], candidate: &str) -> bool {
    let mut wanted = q.iter();
    let mut next = wanted.next();
    for c in candidate.chars() {
        match next {
            None => return true,
            Some(&w) if lowered(c) == w => next = wanted.next(),
            Some(_) => {}
        }
    }
    next.is_none()
}

struct Query {
    chars: Vec<char>,
    ascii: Option<Vec<u8>>,
}

fn prepared(query: &str) -> Query {
    let chars: Vec<char> = query.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect();
    let ascii = chars.iter().all(char::is_ascii).then(|| chars.iter().map(|&c| c as u8).collect());
    Query { chars, ascii }
}

fn fuzzy_ascii(q: &[u8], candidate: &str, mut matched: Option<&mut Vec<usize>>) -> Option<i32> {
    let text = candidate.as_bytes();
    let mut wanted = q.iter();
    let mut next = wanted.next();
    for b in text {
        match next {
            None => break,
            Some(&w) if b.to_ascii_lowercase() == w => next = wanted.next(),
            Some(_) => {}
        }
    }
    if next.is_some() {
        return None;
    }
    let at = |i: usize| -> Option<char> { i.checked_sub(1).map(|j| text[j] as char) };
    let mut best: Option<(i32, usize)> = None;
    if let Some(last) = text.len().checked_sub(q.len()) {
        for i in 0..=last {
            if !text[i..i + q.len()].iter().zip(q).all(|(b, &w)| b.to_ascii_lowercase() == w) {
                continue;
            }
            let start = word_start(at(i), text[i] as char);
            let score = 100 + if start { 50 } else { 0 } - (i as i32).min(40) / 4 - text.len() as i32 / 12;
            if best.is_none_or(|(top, _)| score >= top) {
                best = Some((score, i));
            }
        }
    }
    if let Some((score, i)) = best {
        if let Some(out) = matched.as_mut() {
            out.clear();
            out.extend(i..i + q.len());
        }
        return Some(score);
    }
    if let Some(out) = matched.as_mut() {
        out.clear();
    }
    let (mut qi, mut score) = (0, 0);
    let (mut prev_hit, mut prev_char): (Option<usize>, Option<char>) = (None, None);
    for (ci, &b) in text.iter().enumerate() {
        let ch = b as char;
        let start = word_start(prev_char, ch);
        let follows = prev_hit.is_some_and(|p| p + 1 == ci);
        if qi < q.len() && (start || follows) && b.to_ascii_lowercase() == q[qi] {
            score += 1 + if start { 8 } else { 0 };
            score += match prev_hit {
                Some(_) if follows => 6,
                Some(p) => -((ci - p - 1).min(4) as i32),
                None => -(ci.min(6) as i32),
            };
            if let Some(out) = matched.as_mut() {
                out.push(ci);
            }
            prev_hit = Some(ci);
            qi += 1;
        }
        prev_char = Some(ch);
    }
    (qi == q.len()).then(|| score - text.len() as i32 / 12)
}

fn fuzzy_with(query: &Query, candidate: &str, mut matched: Option<&mut Vec<usize>>) -> Option<i32> {
    let q = &query.chars[..];
    if q.is_empty() {
        return Some(0);
    }
    if let (Some(ascii), true) = (&query.ascii, candidate.is_ascii()) {
        return fuzzy_ascii(ascii, candidate, matched);
    }
    SCRATCH.with_borrow_mut(|scratch| {
        let Scratch { chars, lower } = scratch;
        if !contains_in_order(q, candidate) {
            return None;
        }
        chars.clear();
        chars.extend(candidate.char_indices());
        lower.clear();
        lower.extend(chars.iter().map(|&(_, c)| lowered(c)));
        let mut best: Option<(i32, usize)> = None;
        if let Some(last) = lower.len().checked_sub(q.len()) {
            for i in 0..=last {
                if lower[i..i + q.len()] != *q {
                    continue;
                }
                let start = word_start(i.checked_sub(1).map(|j| chars[j].1), chars[i].1);
                let score = 100 + if start { 50 } else { 0 } - (i as i32).min(40) / 4 - candidate.len() as i32 / 12;
                if best.is_none_or(|(top, _)| score >= top) {
                    best = Some((score, i));
                }
            }
        }
        if let Some((score, at)) = best {
            if let Some(out) = matched.as_mut() {
                out.clear();
                out.extend(chars[at..at + q.len()].iter().map(|&(b, _)| b));
            }
            return Some(score);
        }
        let (mut qi, mut score) = (0, 0);
        let (mut prev_hit, mut prev_char): (Option<usize>, Option<char>) = (None, None);
        if let Some(out) = matched.as_mut() {
            out.clear();
        }
        for (ci, &(byte, ch)) in chars.iter().enumerate() {
            let start = word_start(prev_char, ch);
            let follows = prev_hit.is_some_and(|p| p + 1 == ci);
            if qi < q.len() && (start || follows) && lower[ci] == q[qi] {
                score += 1 + if start { 8 } else { 0 };
                score += match prev_hit {
                    Some(_) if follows => 6,
                    Some(p) => -((ci - p - 1).min(4) as i32),
                    None => -(ci.min(6) as i32),
                };
                if let Some(out) = matched.as_mut() {
                    out.push(byte);
                }
                prev_hit = Some(ci);
                qi += 1;
            }
            prev_char = Some(ch);
        }
        (qi == q.len()).then(|| score - candidate.len() as i32 / 12)
    })
}

pub fn fuzzy(query: &str, candidate: &str) -> Option<(i32, Vec<usize>)> {
    let mut matched = Vec::new();
    fuzzy_with(&prepared(query), candidate, Some(&mut matched)).map(|score| (score, matched))
}

fn fuzzy_score(q: &Query, candidate: &str) -> Option<i32> {
    fuzzy_with(q, candidate, None)
}

fn fuzzy_matched(q: &Query, candidate: &str) -> Vec<usize> {
    let mut matched = Vec::new();
    fuzzy_with(q, candidate, Some(&mut matched));
    matched
}

fn scope(s: &State) -> (Option<char>, &str) {
    match scope_of(&s.ui.query.text) {
        (Some(p @ ('@' | '#' | '>')), q) => (Some(p), q),
        _ if s.tour.is_some() => (None, s.ui.query.text.trim()),
        scoped => scoped,
    }
}

fn scope_of(query: &str) -> (Option<char>, &str) {
    match query.chars().next() {
        Some(p @ ('>' | '/' | '#' | '@' | '!')) =>(Some(p), query[1..].trim_start()),
        _ => (None, query.trim()),
    }
}

fn ranked(mut hits: Vec<Hit>, limit: usize) -> Vec<Hit> {
    hits.sort_by(|a, b| b.score.cmp(&a.score).then(a.label.len().cmp(&b.label.len())));
    hits.truncate(limit);
    hits
}

fn best<T>(mut found: Vec<(i32, usize, T)>, limit: usize) -> Vec<(i32, T)> {
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    found.truncate(limit);
    found.into_iter().map(|(score, _, item)| (score, item)).collect()
}

pub fn search(s: &State) -> Vec<Group> {
    let (prefix, q) = scope(s);
    if prefix == Some('/') {
        let mut groups = menubar::groups(s, q);
        for group in &mut groups {
            group.hits.retain(|hit| !matches!(hit.target, Target::Menu(_)) && hit.disabled != Some(super::assembly::NOT_HERE));
        }
        groups.retain(|g| !g.hits.is_empty());
        return groups;
    }
    let wants = |p: char| prefix.is_none_or(|x| x == p);
    let schematic = s.ui.view == View::Schematic;
    let area = s.area();
    let in_view = |scope: Scope| scope.applies(area);
    let mut groups: Vec<Group> = super::chooser_online::palette_group(s, prefix, q).into_iter().collect();
    let pq = prepared(q);
    let all = if q.is_empty() || wants('>') { runnables(s, in_view) } else { Vec::new() };
    if wants('>') && !s.ui.ai && s.tour.is_none() && (q.eq_ignore_ascii_case("agent") || q.eq_ignore_ascii_case("ai")) {
        let hits = all.into_iter().filter(|r| r.target == Target::Command(Action::TurnAiOn)).map(|r| hit(s, r, 0, Vec::new())).collect();
        return vec![Group { title: "Commands".to_owned(), hits }];
    }
    if q.is_empty() && prefix.is_none() {
        let pick = |targets: &[Target]| -> Vec<Hit> {
            targets.iter().filter_map(|t| all.iter().find(|r| r.target == *t)).map(|r| hit(s, r.clone(), 0, Vec::new())).collect()
        };
        if s.tour.is_some() {
            if !super::tour::search::cleanup(s) {
                return Vec::new();
            }
            let hits = pick(&[Target::Engine("board.optimize_tracks"), Target::Command(Action::RunDrc), Target::Command(Action::ViewSchematic)]);
            return vec![Group { title: "Suggested".into(), hits }];
        }
        let recent: Vec<Target> = s.palette.recent.iter().filter(|t| !matches!(t, Target::Engine(_))).cloned().collect();
        groups.push(Group { title: "Recent".to_owned(), hits: pick(&recent) });
        let coming = (s.keymap.preset == Preset::Kelvin && !s.palette.saw_kicad_keys).then_some(Action::ComingFromKicad);
        let suggested: Vec<Target> = (if s.product.is_some() { super::assembly::SUGGESTED } else { SUGGESTED }).into_iter().chain(coming).map(Target::Command).filter(|t| !s.palette.recent.contains(t)).collect();
        groups.push(Group { title: "Suggested".to_owned(), hits: pick(&suggested) });
        let plugins: Vec<Target> = all.iter().filter(|r| matches!(r.target, Target::Native(_) | Target::Plugin(_))).map(|r| r.target.clone()).filter(|t| !s.palette.recent.contains(t)).take(RECENT).collect();
        groups.push(Group { title: "Plugins".to_owned(), hits: pick(&plugins) });
        groups.retain(|g| !g.hits.is_empty());
        return groups;
    }
    if wants('>') {
        let limit = if prefix.is_some() { 12 } else { 4 };
        groups.push(Group { title: "Commands".to_owned(), hits: aliases::command_hits(s, all, &pq, q, limit) });
    }
    if wants('@') {
        let mut found = Vec::new();
        let mut label = String::new();
        for (index, p) in s.doc.components.iter().enumerate().filter(|(_, p)| !schematic || !p.symbols.is_empty()) {
            label.clear();
            label.push_str(&p.reference);
            label.push(' ');
            label.push_str(&p.value);
            if let Some(score) = fuzzy_score(&pq, &label) {
                found.push((score, label.len(), index));
            }
        }
        let hits = best(found, if prefix.is_some() { 12 } else { 5 })
            .into_iter()
            .map(|(score, index)| {
                let p = &s.doc.components[index];
                let label = format!("{} {}", p.reference, p.value);
                let matched = fuzzy_matched(&pq, &label);
                Hit { target: Target::Part(index), meta: part_meta(s, p), label, matched, score, disabled: None }
            })
            .collect();
        groups.push(Group { title: "Parts".to_owned(), hits });
    }
    if wants('#') && nets_reachable(s) && (prefix.is_some() || !q.is_empty()) {
        let mut found = Vec::new();
        for (at, n) in s.doc.nets.iter().enumerate().filter(|(_, n)| n.code > 0) {
            let label = if n.name.contains('{') { std::borrow::Cow::Owned(n.label()) } else { std::borrow::Cow::Borrowed(n.name.as_str()) };
            if let Some(score) = fuzzy_score(&pq, &label) {
                found.push((score, label.len(), at));
            }
        }
        let hits = best(found, if prefix.is_some() { 12 } else { 4 })
            .into_iter()
            .map(|(score, at)| {
                let n = &s.doc.nets[at];
                let label = n.label();
                let matched = fuzzy_matched(&pq, &label);
                Hit { target: Target::Net(n.code), label, matched, meta: format!("{} pads \u{b7} {}", n.pads, n.class), score, disabled: None }
            })
            .collect();
        groups.push(Group { title: "Nets".to_owned(), hits });
    }
    if wants('!') && s.tour.is_none() {
        let hits = s
            .doc
            .violations
            .iter()
            .filter_map(|v| {
                let label = v.items.first().unwrap_or(&v.rule);
                fuzzy(q, label).map(|(score, matched)| Hit { target: Target::Violation(v.id), label: label.clone(), matched, meta: v.rule.clone(), score, disabled: None })
            })
            .collect();
        groups.push(Group { title: "Checks".to_owned(), hits: ranked(hits, if prefix.is_some() { 9 } else { 3 }) });
    }
    groups.retain(|g| !g.hits.is_empty());
    groups
}

impl State {
    fn step_palette(&mut self, delta: isize) {
        let n = hits(self).len() as isize;
        if n > 0 {
            self.ui.palette_index = (self.ui.palette_index as isize + delta).rem_euclid(n) as usize;
        }
    }
}

pub fn hits(s: &State) -> Vec<Hit> {
    search(s).into_iter().flat_map(|g| g.hits).collect()
}

fn part_meta(s: &State, p: &ComponentEntry) -> String {
    let footprint = p.footprint.split(':').next_back().unwrap_or_default();
    match (s.ui.view, p.symbols.first(), &s.sheets) {
        (View::Schematic, Some(symbol), Some(sheets)) => format!("Page {}", sheets.entries[symbol.sheet].page),
        _ => footprint.to_owned(),
    }
}

pub(super) fn verb(s: &State, hit: &Hit) -> String {
    match &hit.target {
        Target::Command(Action::RunDrc) if s.tour.is_some() => "Run DRC".into(),
        Target::Command(a) => s.keymap.binding(*a).name.clone(),
        Target::Engine("board.optimize_tracks") if s.tour.is_some() => "Preview on this net".into(),
        Target::Engine(_) => "Fill in the arguments".into(),
        Target::Menu(_) => String::new(),
        Target::Language(_) => "Set the language".into(),
        Target::Plugin(_) => "Run the plugin".into(),
        Target::Native(_) => "Open the plugin".into(),
        Target::Layout(_) | Target::Lcsc(_) => "Run".into(),
        Target::Part(index) => format!("Select {}", s.doc.components[*index].reference),
        Target::Violation(id) => match s.doc.violations.iter().find(|v| v.id == *id).map(|v| &v.place) {
            Some(Place::Board { .. }) => "Show on the board".into(),
            _ => "Show on the schematic".into(),
        },
        Target::Net(_) if s.tour.is_some() => "Select pads on this net".into(),
        Target::Net(_) if s.ui.view == View::Schematic => "Highlight on the sheet".into(),
        Target::Net(_) => "Highlight on the board".into(),
    }
}

fn glyph_for(s: &State, target: &Target) -> &'static Icon {
    match target {
        Target::Engine("board.optimize_tracks") if s.tour.is_some() => &icons::ROUTE,
        Target::Command(Action::RunDrc) if s.tour.is_some() => &icons::CHECKS,
        Target::Command(Action::ViewSchematic) if s.tour.is_some() => &icons::SHEETS,
        Target::Command(a) if super::gerbview::page_size_of(*a) == Some(s.gerbview.page_size) => &rune_kit::glyphs::CHECK_SMALL,
        Target::Command(a) => match s.keymap.binding(*a).group {
            "Layers" => &icons::LAYERS,
            "Sheets" => &icons::SHEETS,
            _ => &icons::COMMAND,
        },
        Target::Engine(_) | Target::Menu(_) | Target::Language(_) | Target::Plugin(_) | Target::Native(_) | Target::Layout(_) | Target::Lcsc(_) => &icons::COMMAND,
        Target::Part(_) => &icons::PART,
        Target::Violation(_) => &icons::CHECKS,
        Target::Net(_) => &icons::NET,
    }
}

fn label(hit: &Hit, c: &Colors) -> El {
    let mut spans = Vec::new();
    let path = hit.label.rfind(menubar::STEP).map_or(0, |i| i + menubar::STEP.len());
    if hit.matched.is_empty() && path > 0 {
        spans.push(Span { start: 0, end: path as u32, color: Some(c.ink_muted), ..Span::default() });
    }
    let ink = if hit.disabled.is_some() { c.ink_muted } else { c.ink };
    for &b in &hit.matched {
        let len = hit.label[b..].chars().next().map_or(1, char::len_utf8);
        spans.push(Span { start: b as u32, end: (b + len) as u32, color: Some(ink), ..Span::default() }.bold());
    }
    crate::shell::chrome::cut(rich(&hit.label, spans).font(ty::BODY).color(if hit.matched.is_empty() { ink } else { c.ink_muted }).max_lines(1), &hit.label, Cut::Tail)
}

fn state_of(s: &State, hit: &Hit) -> Option<bool> {
    if hit.disabled.is_some() {
        return None;
    }
    match &hit.target {
        Target::Command(a) => s.checked(*a),
        Target::Language(index) => super::language::languages().nth(*index).map(|(_, label)| s.is_selected_language(label)),
        _ => None,
    }
}

fn item(s: &State, hit: &Hit, index: usize, c: &Colors) -> El {
    let guided = super::tour::search::highlight(s, &hit.target);
    let keys = match &hit.target {
        Target::Command(a @ Action::V3dViewportSwitcher) => {
            let chords = s.keymap.binding(*a).keys.chords();
            Some(row().items_center().gap(space::ROW_PAD).children(chords.iter().enumerate().flat_map(|(i, chord)| {
                let or = (i > 0).then(|| text("or").font(ty::LABEL).color(c.ink_muted));
                or.into_iter().chain([caps(c, &chord.keycaps_on(rune::KeyPlatform::current()))])
            })))
        }
        Target::Command(a) => {
            let keys = s.keymap.caps(*a);
            (s.tour.is_none() || !keys.is_empty()).then(|| caps(c, &keys))
        }
        Target::Menu(name) if s.keymap.preset == Preset::KiCad => Some(caps(c, &kicad_caps(name))),
        _ => None,
    };
    let off = hit.disabled.is_some();
    let grid = match hit.target {
        Target::Command(action) if super::viewer3d::grid_type_of(action).is_some() => s.viewer3d_checked(action),
        _ => None,
    };
    let mark = match grid {
        Some(active) => icon(&rune_kit::glyphs::CHECK_SMALL, 16.0).color(c.ink).opacity(if active { 1.0 } else { 0.0 }),
        None => icon(glyph_for(s, &hit.target), 16.0).color(if guided { c.accent } else { c.ink_muted }),
    };
    let chip = state_of(s, hit).filter(|_| grid.is_none()).map(|on| {
        el().h(18.0)
            .px(crate::theme::step::S1H)
            .center()
            .radius(radius::KEYCAP)
            .fill(c.hover)
            .child(text(if on { "On" } else { "Off" }).font(ty::MICRO).color(c.ink_muted))
    });
    let hide_group = matches!(hit.target, Target::Plugin(_)) || (s.tour.is_some() && matches!(hit.target, Target::Command(_)));
    let line = row().key(format!("hit{index}"))
        .label(&hit.label)
        .h(ITEM_H)
        .px(12.0)
        .gap(12.0)
        .items_center()
        .cursor(if off { Cursor::Default } else { Cursor::Pointer })
        .disabled(off)
        .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            s.ui.palette_index = index;
            activate(s, tx);
        })
        .children(guided.then(|| super::tour::search::outline(s)))
        .child(mark)
        .child(el().grow(1.0).min_w(0.0).child(label(hit, c)))
        .children((off || (grid.is_none() && !hide_group)).then(|| {
            let meta = text(&hit.meta).font(ty::LABEL).color(c.ink_muted).max_w(if off { 260.0 } else { 320.0 });
            if off && hit.target == Target::Command(Action::PageSettings) { meta.wrap() } else { super::chrome::cut(meta, &hit.meta, super::chrome::Cut::Tail) }
        }))
        .children(chip)
        .children(keys.map(|k| if s.tour.is_some() { k } else { row().min_w(84.0).justify_end().child(k) }));
    match grid {
        Some(active) => line.role("radio").label(&hit.label).checked(active),
        None => line,
    }
}

pub fn activate(s: &mut State, tx: &mut Tx) {
    let Some(hit) = hits(s).into_iter().nth(s.ui.palette_index) else { return };
    if hit.disabled.is_some() || (s.tour.is_some() && !super::tour::search::allows(s, &hit.target) && s.tour_closed()) {
        return;
    }
    if let Target::Engine(name) = hit.target {
        if s.tour.is_some() {
            super::tour::search::optimize(s, tx);
            return;
        }
        open_form(s, name);
        s.palette.form_from_list = true;
        if let Some(key) = s.palette.form.as_ref().and_then(form::Form::first_focus) {
            tx.focus_when_shown(key, false);
        }
        return;
    }
    super::bots::leave_for(s, &hit.target);
    match hit.target {
        Target::Command(a) => {
            s.palette.remember(hit.target);
            super::dock::run_by_key(s, tx.by_keys(), a);
        }
        Target::Language(index) => s.select_language(index),
        Target::Plugin(index) => s.run_plugin(index),
        Target::Native(ref id) => {
            let id = id.clone();
            s.palette.remember(hit.target);
            s.open_plugin(&id, tx);
        }
        Target::Engine(_) | Target::Menu(_) => {}
        Target::Layout(ref choice) => super::layouts::choose(s, choice),
        Target::Lcsc(ref number) => super::chooser_online::from_palette(s, number),
        Target::Part(index) if s.tour.is_some() => s.tour_inspect_part(index),
        Target::Net(code) if s.tour.is_some() => s.tour_inspect_net(code),
        Target::Part(index) => s.travel_to_component(index, true),
        Target::Violation(id) => {
            s.travel_to_violation(id);
            tx.scroll_into_view(checks::row_key(id));
        }
        Target::Net(code) => go_to_net(s, code),
    }
}

fn footer(s: &State, selected: Option<&Hit>, c: &Colors) -> El {
    let hint = |keys: &[&str], words: String| {
        row().gap(crate::theme::step::S1H).items_center().child(caps(c, &keys.iter().map(|k| (*k).to_owned()).collect::<Vec<_>>())).child(Cut::Tail.text(words).font(ty::LABEL).color(c.ink_muted))
    };
    let reason = selected.and_then(|h| h.disabled).filter(|_| scope(s).0 == Some('/'));
    let selected = selected.filter(|h| h.disabled.is_none());
    let nets = if nets_reachable(s) { "   # nets" } else { "" };
    let checks = if s.doc.violations.is_empty() { "" } else { "   ! checks" };
    let scopes = (s.ui.query.text.is_empty() && s.tour.is_none()).then(|| text(format!("> commands   / menus   @ parts{nets}{checks}")).font(ty::MONO).color(c.ink_muted.alpha(0.8)));
    row().h(ITEM_H)
        .px(12.0)
        .gap(16.0)
        .items_center()
        .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
        .children(selected.map(|h| hint(&["Enter"], verb(s, h))))
        .children(s.tour.is_some().then(spacer))
        .child(hint(&["\u{2191}", "\u{2193}"], if s.tour.is_some() { "Navigate".into() } else { "Move".into() }))
        .children(reason.map(|r| Cut::Tail.text(r).font(ty::LABEL).color(c.ink_muted)))
        .children(s.tour.is_none().then(spacer))
        .children(scopes)
}

enum Line {
    Title(String),
    Hit(Hit, usize),
}

fn tree(s: &State, groups: Vec<Group>, index: usize, window_h: f32) -> (El, Option<Hit>) {
    let mut lines = Vec::new();
    let mut n = 0;
    for g in groups {
        lines.push(Line::Title(g.title.clone()));
        for hit in g.hits {
            lines.push(Line::Hit(hit, n));
            n += 1;
        }
    }
    let selected = lines.iter().find_map(|l| match l {
        Line::Hit(hit, i) if *i == index => Some(hit.clone()),
        _ => None,
    });
    let version = (&s.ui.query.text, index, s.keymap.preset, lines.iter().map(|l| matches!(l, Line::Hit(h, _) if h.disabled.is_some())).collect::<Vec<_>>());
    let room = (window_h * 0.5).min(lines.len() as f32 * ITEM_H);
    let count = lines.len();
    let lines = std::rc::Rc::new(lines);
    let keys = lines.clone();
    let rows = col()
        .key("palette-tree-rows")
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            count,
            ITEM_H,
            move |_: &State, i| match &keys[i] {
                Line::Title(title) => format!("menu-{title}").into(),
                Line::Hit(_, n) => format!("hit{n}").into(),
            },
            move |s: &State, i| {
                let c = &s.theme.c;
                match &lines[i] {
                    Line::Title(title) => row().h(GROUP_H).px(12.0).items_end().pb(4.0).child(text(title.clone()).font(ty::MICRO).color(c.ink_muted)),
                    Line::Hit(hit, n) => item(s, hit, *n, c).radius(radius::SHEET_ROW).fill(if *n == index { c.active } else { rune::Color::TRANSPARENT }).hover(c.hover).press(c.pressed),
                }
            },
        )
        .virtual_rows_version(version);
    (crate::shell::chrome::scrolled(col().key("palette-tree").w_full().h(room)).child(rows), selected)
}

fn list(s: &State, window_h: f32) -> El {
    let c = &s.theme.c;
    let groups = search(s);
    let total: usize = groups.iter().map(|g| g.hits.len()).sum();
    let index = s.ui.palette_index.min(total.saturating_sub(1));
    if scope(s).0 == Some('/') {
        let (results, selected) = tree(s, groups, index, window_h);
        let results = if s.partly_translated() {
            col().w_full().child(results).child(row().px(12.0).pb(8.0).child(text(super::language::PARTLY_TRANSLATED).font(ty::LABEL).color(c.ink_muted)))
        } else {
            results
        };
        return frame(s, results.py(crate::theme::step::HALF), (total == 0).then(|| empty(s)), selected.as_ref());
    }
    let mut rows = Vec::new();
    let mut slots: Vec<(f32, f32, usize)> = Vec::new();
    let (mut y, mut n) = (0.0, 0);
    let mut selected = None;
    let mut highlight_y = 0.0;
    for g in &groups {
        if s.tour.is_none() || groups.len() > 1 {
            rows.push(row().h(GROUP_H).px(12.0).items_center().child(text(&g.title).font(ty::MICRO).color(c.ink_muted)));
            y += GROUP_H;
        }
        for hit in &g.hits {
            if n == index {
                selected = Some(hit);
                highlight_y = y;
            }
            slots.push((y, y + ITEM_H, n));
            rows.push(item(s, hit, n, c));
            y += ITEM_H;
            n += 1;
        }
    }
    let highlight = selected.map(|_| {
        el().key("palette-glide")
            .pin(Some(0.0), Some(highlight_y), Some(0.0), None)
            .h(ITEM_H)
            .radius(radius::SHEET_ROW)
            .fill(if selected.is_some_and(|hit| super::tour::search::highlight(s, &hit.target)) { c.accent_wash } else { c.active })
            .motion(motion::AT_ONCE)
    });
    let results = el()
        .key("palette-results")
        .children(highlight)
        .child(col().w_full().instant_changes().children(rows))
        .on_pointer_move_local(move |s: &mut State, ev, tx| match slots.iter().find(|(a, b, _)| ev.y >= *a && ev.y < *b) {
            Some(&(_, _, i)) if s.ui.palette_index != i => {
                s.ui.palette_index = i;
                s.ui.hover = Some((List::Palette, i));
            }
            _ => tx.live_only(),
        });
    let results = crate::shell::chrome::scrolled(col().key("palette-tree").w_full().max_h(window_h * 0.5)).child(results);
    frame(s, results.py(crate::theme::step::HALF), (total == 0).then(|| empty(s)), selected)
}

fn empty(s: &State) -> El {
    if let Some(row) = super::tour::search::empty(s) {
        return row;
    }
    let view = if s.product.is_some() { "assembly" } else { s.ui.view.name() };
    let hint = match scope(s) {
        (Some('>'), q) => format!("No command of the {view} view matches \u{201c}{q}\u{201d}."),
        (Some('/'), q) => format!("No item of the {view} editor\u{2019}s menus matches \u{201c}{q}\u{201d}."),
        (None, _) if !s.doc.components.is_empty() => "No matches. Type a reference such as R1, or > for commands.".to_owned(),
        _ => "No matches.".to_owned(),
    };
    row().h(ITEM_H * 2.0).px(12.0).items_center().child(text(hint).font(ty::BODY).color(s.theme.c.ink_muted))
}

fn frame(s: &State, results: El, empty: Option<El>, selected: Option<&Hit>) -> El {
    let c = &s.theme.c;
    let query = text_input(&s.ui.query, ty::QUERY).color(c.ink)
        .key("query")
        .label("Search")
        .single_line()
        .autofocus()
        .grow(1.0)
        .placeholder(if s.tour.is_some() { "Search commands, parts and nets" } else if s.product.is_some() { "Search commands" } else { "Search commands and parts" }, c.ink_muted)
        .caret(c.accent, c.text_selection)
        .on_edit(|s: &mut State| &mut s.ui.query)
        .on_input_change(|s: &mut State, tx| {
            s.ui.palette_index = 0;
            tx.scroll_into_view_in("palette-tree", "hit0");
        })
        .on_input_key(|s: &mut State, ev, tx| match ev.key {
            Key::Down | Key::Up => {
                s.step_palette(if ev.key == Key::Down { 1 } else { -1 });
                tx.scroll_into_view_in("palette-tree", format!("hit{}", s.ui.palette_index));
                true
            }
            Key::Enter => {
                tx.instant();
                activate(s, tx);
                true
            }
            _ => false,
        });
    col().key("palette-list")
        .w_full()
        .child(row().h(44.0).px(12.0).gap(12.0).items_center().child(icon(&rune_kit::glyphs::SEARCH, 16.0).color(c.ink_muted)).children(s.tour.is_none().then(|| mode::mode_pill(s, c))).child(query).child(caps(c, &["Esc".into()])))
        .child(el().h(0.5).fill(c.rule).my(crate::theme::step::HALF))
        .children(super::tour::search::help(s))
        .child(results)
        .children(empty)
        .children((s.tour.is_none() || selected.is_some()).then(|| footer(s, selected, c).mt(if s.tour.is_some() { space::ROW_PAD } else { crate::theme::step::HALF })))
}

pub const DIALOG_TOP: f32 = 0.08;

fn canvas_form_open(s: &State) -> bool { s.palette.form.as_ref().is_some_and(|form| form.dialog.is_some_and(|dialog| dialog.modeless || dialog.beside)) }

pub(super) fn blocks_canvas_keys(s: &State, tx: &Tx) -> bool { s.ui.palette_open && !(canvas_form_open(s) && tx.focused().is_none_or(|key| key.starts_with("canvas"))) }

pub(super) fn dismiss(s: &mut State) {
    if let Some(editor) = s.palette.hotkeys.as_mut().filter(|e| e.conflict.is_some() || e.capture.is_some()) {
        editor.reject_conflict();
        editor.capture = None;
        return;
    }
    s.palette.more = false;
    if s.palette.report.is_some() {
        report::escape(s);
    } else if s.palette.about.take().is_some() {
        s.ui.palette_open = false;
    } else if s.palette.hotkeys.take().is_some() {
        s.ui.palette_open = false;
    } else if s.palette.form.is_some() {
        if s.escape_form_syntax_pane() || super::import::step_back(s) { return; }
        form::close(s);
    } else {
        s.ui.palette_open = false;
    }
}

pub fn view(s: &State, window_h: f32) -> El {
    let c = &s.theme.c;
    let window = [rune::memo::layout_size("shell").map_or(1440.0, |[w, _]| w), window_h];
    let top = (window_h * 0.12).max(window_h * 0.5 - 220.0);
    if let Some(about) = &s.palette.about {
        return about::view(s, about, window);
    }
    if let Some(report) = &s.palette.report {
        return report::view(s, report, window);
    }
    if let Some(editor) = &s.palette.hotkeys {
        return hotkeys::view(s, editor, window);
    }
    if let Some(form) = &s.palette.form {
        let top = (form.dialog.is_none() && form.export.is_none()).then_some(top);
        return form::view(s, form, window, top);
    }
    let sheet = col()
        .key("palette")
        .w(if s.tour.is_some() { 500.0 } else { WIDTH })
        .max_w(window[0] - 2.0 * space::EDGE)
        .max_h(window_h - 2.0 * space::EDGE)
        .padding(radius::SHEET_INSET)
        .fill(c.raised)
        .radius(radius::SHEET)
        .border(0.5, c.edge)
        .shadow(24.0, 64.0, c.shadow)
        .clip_rounded(radius::SHEET)
        .role("dialog")
        .label("Command palette")
        .transition(motion::at_once())
        .child(list(s, window_h));
    el().key("palette-scrim")
        .transition(motion::at_once())
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(c.scrim.alpha(0.55))
        .modal_tx(true, |s: &mut State, tx| {
            tx.instant();
            dismiss(s);
        })
        .child(el().w_full().pt(top).justify_center().items_start().child(sheet))
}

pub mod scenes;
#[cfg(test)]
mod palette_parity_tests;

#[cfg(test)]
mod tests;

pub(super) fn nets_reachable(s: &State) -> bool {
    match s.ui.view {
        View::Schematic => s.sheets.is_some() && s.doc.nets.iter().any(|net| net.code > 0),
        _ => s.board_drawn(),
    }
}

pub(super) fn go_to_net(s: &mut State, code: i32) {
    s.set_selection(Default::default());
    let name = s.doc.nets.iter().find(|net| net.code == code).map(|net| net.name.clone());
    match (s.ui.view, name) {
        (View::Schematic, Some(name)) if s.sheets.is_some() => super::sch_highlight::set_connection(s, name),
        _ => s.travel_to_net(code),
    }
}
