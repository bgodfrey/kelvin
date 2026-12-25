// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_find.cpp (DIALOG_FIND::search: Find Next and Find Previous over the hit list of the command `board.find`, the wrap, the status text and the selection of the hit) and of the Find part of eeschema/dialogs/dialog_sch_find.cpp as a bar over the canvas, so that the hit stays in view.

use std::collections::HashSet;
use std::rc::Rc;

use kelvin_engine::core::{Call, Stamp};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::geom::V2;
use rune::{Cursor, El, Key, TextEdit, edit_access, el, icon, row, text, text_input};
use rune_kit::glyphs;
use serde_json::{Value, json};

use super::chrome::{caps, surface};
use super::{State, View};
use crate::dialogs::sch::find;
use crate::theme::{Colors, motion, radius, text as ty};
use crate::shell::feedback::Kind;

const WIDTH: f32 = 620.0;
const BUTTON: f32 = 28.0;

#[derive(Clone, Copy, PartialEq)]
pub enum Status {
    Idle,
    Found { index: usize, total: usize },
    NotFound,
    End,
    Replaced(usize),
}

#[derive(Clone, Copy)]
pub struct Options {
    pub match_case: bool,
    pub whole_word: bool,
    pub wildcards: bool,
    pub regex: bool,
    pub wrap: bool,
    pub references: bool,
    pub values: bool,
    pub nets: bool,
    pub texts: bool,
    pub hidden: bool,
    pub pins: bool,
    pub sheet_only: bool,
    pub selected_only: bool,
    pub net_names: bool,
    pub markers: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options { match_case: false, whole_word: false, wildcards: false, regex: false, wrap: true, references: true, values: true, nets: true, texts: true, hidden: false, pins: false, sheet_only: false, selected_only: false, net_names: false, markers: true }
    }
}

pub struct FindBar {
    pub edit: TextEdit,
    pub options: Options,
    pub more: bool,
    pub status: Status,
    pub replace: TextEdit,
    pub replacing: bool,
    pub recall: [Option<usize>; 2],
    ring: Option<(V2, V2)>,
    hits: Option<KeptHits>,
    pending: Option<Pending>,
}

struct Pending {
    signature: String,
    board: (Stamp, usize, usize),
    forward: bool,
    results: std::sync::mpsc::Receiver<Vec<Value>>,
}

struct KeptHits {
    signature: String,
    board: (Stamp, usize, usize),
    list: Rc<Vec<Value>>,
}

impl FindBar {
    pub(in crate::shell) fn forget_results(&mut self) {
        self.ring = None;
        self.hits = None;
        self.pending = None;
    }

    pub fn text(&self) -> &str {
        &self.edit.text
    }

    pub(super) fn args(&self) -> Value {
        let o = &self.options;
        let mode = if o.whole_word {
            "whole_word"
        } else if o.wildcards {
            "wildcard"
        } else if o.regex {
            "regex"
        } else {
            "plain"
        };
        json!({ "find": self.edit.text, "mode": mode, "match_case": o.match_case, "search_all_fields": o.hidden, "references": o.references, "values": o.values, "nets": o.nets, "texts": o.texts, "markers": o.markers })
    }
}

fn schematic(s: &State) -> bool {
    s.ui.view == View::Schematic
}

fn preload(s: &State) -> Option<String> {
    let [id] = s.selected.iter().copied().collect::<Vec<_>>()[..] else { return None };
    let board = s.board()?;
    let first_line = |text: &str| kelvin_engine::font::strings::unescape_string(text.lines().next().unwrap_or_default());
    if let Some(footprint) = board.footprints.iter().find(|footprint| footprint.uuid == id) {
        return Some(kelvin_engine::font::strings::unescape_string(footprint.value()));
    }
    let field = board.footprints.iter().flat_map(|footprint| &footprint.fields).find(|field| field.text.uuid == id).map(|field| &field.text);
    let text = field.or_else(|| {
        board.drawings.iter().find_map(|drawing| match drawing {
            kelvin_engine::pcb::item::Drawing::Text(text) if text.uuid == id => Some(&**text),
            _ => None,
        })
    });
    text.map(|text| first_line(&text.base.text))
}

pub fn open(s: &mut State) {
    if !schematic(s) {
        let preloaded = preload(s).filter(|text| !text.is_empty());
        if let (Some(text), Some(bar)) = (preloaded, s.find_bar.as_mut()) {
            bar.edit = TextEdit::new(&text);
        }
    }
    if let Some(bar) = s.find_bar.as_mut() {
        bar.edit.focused = true;
        return;
    }
    let mut options = Options::default();
    let text = if schematic(s) {
        let kept = find::bar_settings(s);
        options = Options { match_case: kept.match_case, whole_word: kept.whole_word, wildcards: kept.wildcards, regex: kept.regex, hidden: kept.hidden, pins: kept.pins, sheet_only: kept.sheet_only, selected_only: kept.selected_only, net_names: kept.net_names, references: kept.references, ..options };
        kept.find
    } else {
        preload(s).filter(|text| !text.is_empty()).unwrap_or_else(|| s.find.pcb.text.clone())
    };
    s.find_bar = Some(Box::new(FindBar { edit: TextEdit::new(&text), options, more: false, status: Status::Idle, replace: TextEdit::new(&s.ui.eeschema.base.params.find_replace_replace_string), replacing: false, recall: [None; 2], ring: None, hits: None, pending: None }));
}

pub fn open_replacing(s: &mut State) {
    open(s);
    if let Some(bar) = s.find_bar.as_mut() {
        bar.replacing = true;
    }
}

pub fn close(s: &mut State) {
    if let Some(bar) = s.find_bar.take() {
        s.find.pcb.text = bar.edit.text.clone();
        if schematic(s) {
            find::bar_closed(s);
        }
    }
}

fn schematic_query(bar: &FindBar) -> find::Bar {
    let o = bar.options;
    find::Bar { find: bar.text().to_owned(), match_case: o.match_case, whole_word: o.whole_word, wildcards: o.wildcards, regex: o.regex, hidden: o.hidden, pins: o.pins, sheet_only: o.sheet_only, selected_only: o.selected_only, net_names: o.net_names, references: o.references }
}

pub fn replace(s: &mut State, all: bool) {
    let Some(bar) = s.find_bar.as_ref().filter(|bar| !bar.text().is_empty()) else { return };
    let (replacement, query) = (bar.replace.text.clone(), schematic_query(bar));
    find::bar_store(s, &query);
    let counted = find::bar_replace(s, &replacement, all);
    let status = match (counted, find::position(s)) {
        (Some(count), _) => Status::Replaced(count),
        (None, Some((index, total))) => Status::Found { index, total },
        (None, None) => Status::NotFound,
    };
    let ring = s.selection_bounds();
    if let Some(bar) = s.find_bar.as_mut() {
        bar.ring = ring;
        bar.status = status;
    }
}

fn search_schematic(s: &mut State, forward: bool) {
    let Some(bar) = s.find_bar.as_ref() else { return };
    let query = schematic_query(bar);
    let status = match find::bar_search(s, &query, !forward) {
        Some((index, total)) => Status::Found { index, total },
        None => Status::NotFound,
    };
    let ring = s.selection_bounds();
    if let Some(bar) = s.find_bar.as_mut() {
        bar.ring = ring;
        bar.status = status;
    }
}

pub fn step(s: &mut State, forward: bool) {
    open(s);
    if s.find_bar.as_ref().is_some_and(|bar| !bar.text().is_empty()) {
        search(s, forward);
    }
}

pub fn search(s: &mut State, forward: bool) {
    let Some(bar) = s.find_bar.as_ref() else { return };
    if bar.text().is_empty() {
        return;
    }
    if schematic(s) {
        return search_schematic(s, forward);
    }
    let (args, wrap, find) = (bar.args(), bar.options.wrap, bar.text().to_owned());
    remember(&mut s.find.pcb.history, &find);
    let signature = args.to_string();
    let hits = match kept_hits(s, &signature) {
        Some(hits) => hits,
        None if beside_the_frame(s) => return start_beside_the_frame(s, signature, args, forward),
        None => {
            if let Err(error) = s.engine_apply(Call { command: "board.find".into(), args }) {
                s.say(Kind::Refusal { near: None }, "Find", error);
                return;
            }
            let hits = Rc::new(s.last_output["hits"].as_array().cloned().unwrap_or_default());
            keep(s, &signature, &hits);
            hits
        }
    };
    walk(s, &hits, signature, find, wrap, forward);
}

fn keep(s: &mut State, signature: &str, hits: &Rc<Vec<Value>>) {
    if let (Some(board), Some(bar)) = (board_state(s), s.find_bar.as_mut()) {
        bar.hits = Some(KeptHits { signature: signature.to_owned(), board, list: hits.clone() });
    }
}

fn beside_the_frame(s: &State) -> bool {
    s.waker.is_some() && !rune::is_headless() && s.engine.is_some()
}

fn start_beside_the_frame(s: &mut State, signature: String, args: Value, forward: bool) {
    let (Some(board), Some(engine)) = (board_state(s), s.engine.as_ref()) else { return };
    let mut aside = engine.aside();
    let (send, results) = std::sync::mpsc::channel();
    let waker = s.waker.clone();
    kelvin_engine::threads::run_on_thread_or_here("kelvin-find", move || {
        let hits = aside.apply_batch(&[Call { command: "board.find".into(), args }]).ok().and_then(|applied| applied.output.first().and_then(|output| output["hits"].as_array().cloned())).unwrap_or_default();
        let _ = send.send(hits);
        if let Some(waker) = waker {
            waker();
        }
    });
    if let Some(bar) = s.find_bar.as_mut() {
        bar.pending = Some(Pending { signature, board, forward, results });
    }
}

pub fn poll(s: &mut State) -> bool {
    if s.engine.is_none() {
        return false;
    }
    let Some(pending) = s.find_bar.as_mut().and_then(|bar| bar.pending.as_ref()) else { return false };
    let hits = match pending.results.try_recv() {
        Ok(hits) => hits,
        Err(std::sync::mpsc::TryRecvError::Empty) => return false,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            if let Some(bar) = s.find_bar.as_mut() {
                bar.pending = None;
            }
            return false;
        }
    };
    let Some(Pending { signature, board, forward, .. }) = s.find_bar.as_mut().and_then(|bar| bar.pending.take()) else { return false };
    let Some(bar) = s.find_bar.as_ref() else { return false };
    if bar.args().to_string() != signature || board_state(s) != Some(board) {
        return false;
    }
    let (wrap, find) = (bar.options.wrap, bar.text().to_owned());
    let hits = Rc::new(hits);
    keep(s, &signature, &hits);
    walk(s, &hits, signature, find, wrap, forward);
    true
}

fn walk(s: &mut State, hits: &Rc<Vec<Value>>, signature: String, find: String, wrap: bool, forward: bool) {
    let remembered = s.find.pcb.hit.take().filter(|(kept, _)| *kept == signature).map(|(_, id)| id);
    let current = remembered.and_then(|id| hits.iter().position(|hit| hit["id"].as_str() == Some(id.as_str())));
    let target = match (forward, current) {
        _ if hits.is_empty() => None,
        (true, None) => Some(0),
        (true, Some(index)) if index + 1 < hits.len() => Some(index + 1),
        (true, Some(_)) => wrap.then_some(0),
        (false, None) => Some(hits.len() - 1),
        (false, Some(index)) if index > 0 => Some(index - 1),
        (false, Some(_)) => wrap.then_some(hits.len() - 1),
    };
    let mut ring = None;
    let status = match target {
        _ if hits.is_empty() => Status::NotFound,
        None => Status::End,
        Some(index) => {
            ring = select(s, &hits[index]);
            Status::Found { index: index + 1, total: hits.len() }
        }
    };
    let kept = target.or(current).map(|index| hits[index]["id"].as_str().unwrap_or_default().to_owned()).unwrap_or_default();
    s.find.pcb.hit = Some((signature, kept));
    s.find.pcb.text = find;
    if let Some(bar) = s.find_bar.as_mut() {
        bar.ring = ring;
        bar.status = status;
    }
}

fn board_state(s: &State) -> Option<(Stamp, usize, usize)> {
    let engine = s.engine.as_ref()?;
    let (_, board) = engine.design().board.as_ref()?;
    Some((engine.stamp(), std::sync::Arc::as_ptr(board) as usize, board.markers.len()))
}

fn kept_hits(s: &State, signature: &str) -> Option<Rc<Vec<Value>>> {
    let kept = s.find_bar.as_ref()?.hits.as_ref()?;
    (kept.signature == signature && Some(&kept.board) == board_state(s).as_ref()).then(|| kept.list.clone())
}

fn remember(history: &mut Vec<String>, find: &str) {
    history.retain(|entry| entry != find);
    history.insert(0, find.to_owned());
    history.truncate(find::PCB_HISTORY);
}

pub fn restart(s: &mut State) {
    s.find.pcb.hit = None;
    search(s, true);
}

fn select(s: &mut State, hit: &Value) -> Option<(V2, V2)> {
    let id = hit["id"].as_str().unwrap_or_default();
    s.set_net(None);
    if hit["kind"] == "net" {
        s.set_selection(HashSet::new());
        let (lo, hi) = s.pcb.as_ref()?.net_bounds(&s.canvases[super::BOARD].scene, id.parse().ok()?)?;
        s.go_to(lo, hi, true);
        return Some((lo, hi));
    }
    if hit["kind"] == "marker" {
        let at = [hit["position"][0].as_i64()?, hit["position"][1].as_i64()?];
        s.go_to_marker(at, &[]);
        let point = V2::new(at[0] as i32, at[1] as i32);
        return Some((point, point));
    }
    s.set_selection(HashSet::from([Kiid::parse(id)?]));
    s.focus_on_selection();
    s.selection_bounds()
}

pub(super) fn match_ring(s: &State) -> Option<El> {
    let bar = s.find_bar.as_ref()?;
    if !matches!(s.ui.view, View::Board | View::Schematic) || !matches!(bar.status, Status::Found { .. }) { return None }
    let (lo, hi) = bar.ring?;
    let [x, y, w, h] = super::tools::screen_bounds(s, lo, hi);
    let gap = crate::theme::step::S2H;
    Some(el().key("find-match").pin(Some(x - gap), Some(y - gap), None, None)
        .size(w + gap * 2.0, h + gap * 2.0)
        .radius(gap).border(2.0, s.theme.c.accent).inert())
}

fn status_words(status: Status, find: &str) -> String {
    match status {
        Status::Idle => String::new(),
        Status::Found { index, total } => format!("{index} of {total}"),
        Status::NotFound => format!("'{find}' not found"),
        Status::End => "No more items".to_owned(),
        Status::Replaced(count) => format!("{count} replaced"),
    }
}

fn icon_button(key: &'static str, label: &'static str, glyph: &'static rune::Icon, c: &Colors) -> El {
    row().key(key)
        .size(BUTTON, BUTTON)
        .center()
        .radius(radius::ROW)
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("button")
        .label(label).help(label)
        .child(icon(glyph, 16.0).color(c.ink_muted))
}

fn text_button(key: &'static str, label: &'static str, c: &Colors) -> El {
    row().key(key)
        .h(24.0)
        .px(8.0)
        .items_center()
        .radius(radius::ROW)
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("button")
        .label(label)
        .child(text(label).font(ty::LABEL).color(c.ink_muted))
}

fn chip(key: &'static str, label: &'static str, on: bool, c: &Colors, flip: fn(&mut Options)) -> El {
    let symbol = match key {
        "find-case" => Some("Aa"),
        "find-word" => Some("|w|"),
        "find-wild" => Some("*?"),
        "find-regex" => Some(".*"),
        _ => None,
    };
    let button = row().key(key).h(BUTTON).items_center();
    let button = if let Some(symbol) = symbol {
        button.w(BUTTON).center().help(label)
            .child(text(symbol).font(ty::LABEL_STRONG).color(if on { c.accent } else { c.ink_muted }))
    } else {
        button.px(8.0).gap(8.0)
            .child(el().size(14.0, 14.0).center().radius(radius::MARK).border(1.0, if on { c.accent } else { c.edge })
                .children(on.then(|| icon(&glyphs::CHECK_SMALL, 12.0).color(c.accent))))
            .child(text(label).font(ty::LABEL).color(c.ink))
    };
    button
        .radius(radius::ROW)
        .fill(if on { c.accent_wash } else { rune::Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("checkbox")
        .checked(on)
        .label(label)
        .motion(motion::FAST)
        .on_press(move |s: &mut State| {
            if let Some(bar) = s.find_bar.as_mut() {
                flip(&mut bar.options);
                bar.status = Status::Idle;
            }
        })
}

pub(super) fn recall(s: &mut State, replace_row: bool, older: bool) -> bool {
    let sheet = schematic(s);
    if !sheet && replace_row {
        return false;
    }
    let params = &s.ui.eeschema.base.params;
    let history = if !sheet {
        &s.find.pcb.history
    } else if replace_row {
        &params.find_replace_replace_history
    } else {
        &params.find_replace_find_history
    };
    let Some(bar) = s.find_bar.as_mut() else { return false };
    let slot = usize::from(replace_row);
    let next = match (bar.recall[slot], older) {
        (None, true) => (!history.is_empty()).then_some(0),
        (Some(at), true) => Some((at + 1).min(history.len().saturating_sub(1))),
        (Some(at), false) => at.checked_sub(1),
        (None, false) => return true,
    };
    bar.recall[slot] = next;
    if let Some(entry) = next.and_then(|at| history.get(at)) {
        let edit = TextEdit::new(entry);
        if replace_row {
            bar.replace = edit;
        } else {
            bar.edit = edit;
            bar.status = Status::Idle;
        }
    }
    true
}

fn on_key(s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    match ev.key {
        Key::Up | Key::Down => {
            tx.instant();
            recall(s, false, ev.key == Key::Up)
        }
        Key::Enter => {
            tx.instant();
            search(s, !ev.mods.shift);
            true
        }
        Key::Escape => {
            tx.instant();
            if let Some(bar) = s.find_bar.as_mut().filter(|bar| bar.more) { bar.more = false } else { close(s) }
            true
        }
        _ => false,
    }
}

pub fn view(s: &State, frame: &super::frame::Frame) -> Option<El> {
    let bar = s.find_bar.as_deref().filter(|_| matches!(s.ui.view, View::Board | View::Schematic))?;
    let sheet = s.ui.view == View::Schematic;
    let c = &s.theme.c;
    let o = bar.options;
    let width = WIDTH.min(frame.focus_rect(s)[2] - 2.0 * crate::theme::space::EDGE);
    let compact = width < WIDTH;
    let input = text_input(&bar.edit, ty::BODY).color(c.ink)
        .key("find-input")
        .label("Find")
        .single_line()
        .autofocus()
        .grow(1.0)
        .min_w(if compact { width - 2.0 * BUTTON } else { 0.0 })
        .placeholder(if sheet { " Find in the schematic" } else { " Find on the board" }, c.ink_muted)
        .caret(c.accent, c.accent_wash)
        .on_edit(edit_access(|s: &mut State| match s.find_bar.as_mut().map(|bar| &mut bar.edit) {
            Some(edit) => edit,
            None => &mut s.palette.spare,
        }))
        .on_input_change(|s: &mut State, _| {
            if let Some(bar) = s.find_bar.as_mut() {
                bar.status = Status::Idle;
            }
        })
        .on_input_key(on_key);
    let replaced = matches!(bar.status, Status::Replaced(_));
    let words = if replaced && sheet && bar.replacing { String::new() } else { status_words(bar.status, bar.text()) };
    let failed = matches!(bar.status, Status::NotFound | Status::End);
    let head = if compact { row().flex_wrap().py(crate::theme::step::S2) } else { row().h(44.0) };
    let head = head
        .px(crate::theme::step::S2H)
        .gap(crate::theme::step::S1H)
        .items_center()
        .child(icon(&glyphs::SEARCH, 16.0).color(c.ink_muted))
        .child(input)
        .child(super::chrome::cut(text(words.clone()).font(ty::LABEL).color(if failed { c.warning } else { c.ink_muted }).key("find-status").shrink(), &words, super::chrome::Cut::Tail))
        .children((!compact).then(|| caps(c, &["Enter".into()])))
        .child(icon_button("find-previous", "Find previous", &glyphs::CHEVRON_UP, c).on_press(|s: &mut State| search(s, false)))
        .child(icon_button("find-next", "Find next", &glyphs::CHEVRON_DOWN, c).on_press(|s: &mut State| search(s, true)));
    let close_button = icon_button("find-close", "Close find", &glyphs::CLOSE, c).on_press(close);
    let modes = row().items_center().gap(crate::theme::step::HALF)
        .child(chip("find-case", "Match case", o.match_case, c, |o| o.match_case = !o.match_case))
        .child(chip("find-word", "Whole word", o.whole_word, c, |o| {
            o.whole_word = !o.whole_word;
            o.wildcards &= !o.whole_word;
            o.regex &= !o.whole_word;
        }))
        .child(chip("find-wild", "Wildcards", o.wildcards, c, |o| {
            o.wildcards = !o.wildcards;
            o.whole_word &= !o.wildcards;
            o.regex &= !o.wildcards;
        }))
        .children(sheet.then(|| {
            chip("find-regex", "Regular expression", o.regex, c, |o| {
                o.regex = !o.regex;
                o.whole_word &= !o.regex;
                o.wildcards &= !o.regex;
            })
        }))
        .child(
            row().key("find-more")
                .h(24.0)
                .px(8.0)
                .items_center()
                .radius(radius::ROW)
                .fill(if bar.more { c.accent_wash } else { rune::Color::TRANSPARENT })
                .hover(c.hover).press(c.pressed)
                .cursor(Cursor::Pointer)
                .focusable(true)
                .role("button")
                .label("Search scope").checked(bar.more)
                .child(text("Scope").font(ty::LABEL).color(c.ink_muted))
                .on_press(|s: &mut State| {
                    if let Some(bar) = s.find_bar.as_mut() {
                        bar.more = !bar.more;
                    }
                }),
        );
    let head = if compact {
        rune::col().child(head.child(close_button)).child(modes.px(8.0).pb(8.0))
    } else {
        row().items_center().child(head.grow(1.0).min_w(0.0)).child(modes).child(close_button).pr(8.0)
    };
    let options = bar.more.then(|| {
        let board = [
            chip("find-wrap", "Wrap", o.wrap, c, |o| o.wrap = !o.wrap),
            chip("find-references", "Reference designators", o.references, c, |o| o.references = !o.references),
            chip("find-values", "Values", o.values, c, |o| o.values = !o.values),
            chip("find-nets", "Net names", o.nets, c, |o| o.nets = !o.nets),
            chip("find-texts", "Other text", o.texts, c, |o| o.texts = !o.texts),
            chip("find-markers", "DRC markers", o.markers, c, |o| o.markers = !o.markers),
        ];
        let schematic_only = [
            chip("find-pins", "Pin names and numbers", o.pins, c, |o| o.pins = !o.pins),
            chip("find-net-names", "Net names", o.net_names, c, |o| o.net_names = !o.net_names),
            chip("find-sheet", "Current sheet only", o.sheet_only, c, |o| o.sheet_only = !o.sheet_only),
            chip("find-selection", "Search the current selection only", o.selected_only, c, |o| o.selected_only = !o.selected_only),
            chip("find-replace-references", "Replace in references", o.references, c, |o| o.references = !o.references),
        ];
        surface(c).key("find-options").w(288.0).px(8.0).py(8.0)
            .anchored_fit("find-more", rune::Side::Bottom, rune::Align::End, 6.0)
            .modal_tx(true, |s: &mut State, _| {
                if let Some(bar) = s.find_bar.as_mut() { bar.more = false; }
            })
            .child(text("Search scope").font(ty::LABEL_STRONG).color(c.ink).px(8.0))
            .children(if sheet { Vec::new() } else { board.into() })
            .child(chip("find-hidden", "Hidden fields", o.hidden, c, |o| o.hidden = !o.hidden))
            .children(if sheet { schematic_only.into() } else { Vec::new() })
            .children(sheet.then(|| {
                row().key("find-replacing")
                    .h(24.0)
                    .px(8.0)
                    .items_center()
                    .radius(radius::ROW)
                    .fill(if bar.replacing { c.accent_wash } else { rune::Color::TRANSPARENT })
                    .hover(c.hover).press(c.pressed)
                    .cursor(Cursor::Pointer)
                    .focusable(true)
                    .role("checkbox")
                    .checked(bar.replacing)
                    .label("Show the replace row")
                    .child(icon(&glyphs::CHECK_SMALL, 12.0).color(c.accent).opacity(if bar.replacing { 1.0 } else { 0.0 }))
                    .child(text("Show replace").font(ty::LABEL).color(c.ink_muted))
                    .on_press(|s: &mut State| {
                        if let Some(bar) = s.find_bar.as_mut() {
                            bar.replacing = !bar.replacing;
                        }
                    })
            }))
            .children((!sheet).then(|| text_button("find-restart", "Restart search", c).on_press(restart)))
            .child(text_button("find-search-panel", "Show search panel", c).on_press(|s: &mut State| s.run(super::keymap::Action::ToggleSearch)))
            .child(row().key("find-key-hint").gap(4.0).items_center().px(8.0)
                .child(caps(c, &["Enter".into()]))
                .child(text("next").font(ty::LABEL).color(c.ink_muted))
                .child(caps(c, &["Shift".into(), "Enter".into()]))
                .child(text("previous").font(ty::LABEL).color(c.ink_muted)))
    });
    let replacing = (sheet && bar.replacing).then(|| {
        let input = text_input(&bar.replace, ty::BODY).color(c.ink)
            .key("find-replace-input")
            .label("Replace with")
            .single_line()
            .grow(1.0)
            .min_w(120.0)
            .placeholder(" Replace with", c.ink_muted)
            .caret(c.accent, c.accent_wash)
            .on_edit(edit_access(|s: &mut State| match s.find_bar.as_mut().map(|bar| &mut bar.replace) {
                Some(edit) => edit,
                None => &mut s.palette.spare,
            }))
            .on_input_key(|s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx| match ev.key {
                Key::Up | Key::Down => {
                    tx.instant();
                    recall(s, true, ev.key == Key::Up)
                }
                Key::Enter => {
                    tx.instant();
                    replace(s, false);
                    true
                }
                Key::Escape => {
                    tx.instant();
                    close(s);
                    true
                }
                _ => false,
            });
        let button = |key: &'static str, label: &'static str| {
            row().key(key).h(24.0).px(crate::theme::step::S2H).items_center().radius(radius::ROW).border(0.5, c.rule).hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).focusable(true).role("button").label(label).child(text(label).font(ty::LABEL).color(c.ink))
        };
        row().key("find-replace-row")
            .px(crate::theme::step::S2H)
            .pb(crate::theme::step::S2H)
            .gap(crate::theme::step::S1H)
            .items_center()
            .flex_wrap()
            .child(icon(&glyphs::ARROW_RIGHT, 16.0).color(c.ink_muted))
            .child(input)
            .child(button("find-replace-one", "Replace").on_press(|s: &mut State| replace(s, false)))
            .child(button("find-replace-all", "Replace all").on_press(|s: &mut State| replace(s, true)))
            .child(text(if replaced { status_words(bar.status, bar.text()) } else { String::new() }).font(ty::LABEL).color(c.ink_muted).key("find-replace-status"))
    });
    let card = surface(c).key("find-bar").w(width).child(head).children(replacing).children(options).on_key(on_key);
    Some(card)
}
