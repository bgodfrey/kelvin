// Port of KiCad 10.0.8 common/widgets/search_pane.cpp, search_pane_tab.cpp, pcbnew/widgets/search_handlers.cpp and eeschema/widgets/sch_search_pane.cpp, search_handlers.cpp (the pane: a tab for each handler, the search text, the sort of a column, the row that selects its item, on its sheet in the schematic, and pans or zooms to it) over the engine queries board.search and schematic.search.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::HashSet;

use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::lib_symbol::str_num_cmp_ignore_case;
use rune::{Cursor, El, GrowthSpec, Key, KeyEvent, TextEdit, Tx, col, el, row, text};
use kelvin_engine::settings::app_settings_params::AppSettingsParams;
use rune_kit::TextInput;
use serde_json::{Value, json};

use super::chrome::{Cut, Weight, button, face, panel};
use super::keymap::Action;
use super::{State, View};
use crate::theme::Colors;
use crate::theme::{motion, radius, space, text as ty};

const ROW_H: f32 = space::ROW_H;
const FIELD: &str = "search-pane-text";
const LIBRARY_NAMES: [&str; 2] = ["Footprint", "Library Link"];

const ZOOM_NONE: i32 = 0;
const ZOOM_PAN: i32 = 1;
const ZOOM_ZOOM: i32 = 2;

const BOARD_TABS: [(&str, &str); 7] = [("Footprints", "footprints"), ("Zones", "zones"), ("Nets", "nets"), ("Ratsnest", "ratsnest"), ("Text", "text"), ("Groups", "groups"), ("Drills", "drills")];
const SHEET_TABS: [(&str, &str); 5] = [("Symbols", "symbols"), ("Power", "power"), ("Text", "text"), ("Labels", "labels"), ("Groups", "groups")];

pub fn tabs_of(view: View) -> &'static [(&'static str, &'static str)] {
    if view == View::Schematic { &SHEET_TABS } else { &BOARD_TABS }
}

fn params(s: &State) -> &AppSettingsParams {
    if s.ui.view == View::Schematic { &s.ui.eeschema.base.params } else { &s.ui.pcbnew.base.params }
}

fn params_mut(s: &mut State) -> &mut AppSettingsParams {
    if s.ui.view == View::Schematic { &mut s.ui.eeschema.base.params } else { &mut s.ui.pcbnew.base.params }
}

pub fn shown(s: &State, view: View) -> bool {
    s.search_pane.as_ref().is_some_and(|pane| pane.view == view)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hit {
    pub id: String,
    pub sheet: String,
    pub members: Vec<String>,
    pub cells: Vec<String>,
    pub keys: Vec<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Replace,
    Toggle,
    Range,
}

pub struct SearchPane {
    pub view: View,
    pub tab: usize,
    pub query: TextEdit,
    pub columns: Vec<String>,
    pub shown: Vec<usize>,
    pub rows: Vec<Hit>,
    pub sort: Option<usize>,
    pub ascending: bool,
    pub selected: Vec<usize>,
    pub anchor: Option<usize>,
}

impl Default for SearchPane {
    fn default() -> SearchPane {
        SearchPane { view: View::Board, tab: 0, query: TextEdit::default(), columns: Vec::new(), shown: Vec::new(), rows: Vec::new(), sort: None, ascending: true, selected: Vec::new(), anchor: None }
    }
}

fn width(view: View, tab: usize, column: usize) -> Option<f32> {
    let widths: &[Option<f32>] = match (view, tab) {
        (View::Schematic, 0) => &[Some(64.0), None, None, Some(40.0), Some(76.0), Some(76.0), Some(64.0), Some(68.0), Some(76.0), Some(92.0), Some(34.0), None, None],
        (View::Schematic, 1) => &[Some(84.0), None, Some(40.0), Some(76.0), Some(76.0)],
        (View::Schematic, 2) => &[Some(80.0), None, Some(40.0), Some(76.0), Some(76.0)],
        (View::Schematic, 3) => &[Some(100.0), None, Some(40.0), Some(76.0), Some(76.0)],
        (View::Schematic, _) => &[None, Some(40.0), Some(76.0), Some(76.0)],
        (_, 0) => &[Some(84.0), None, Some(84.0), Some(96.0), Some(96.0), None, None],
        (_, 1) => &[None, None, Some(84.0), Some(56.0), Some(96.0), Some(96.0), Some(112.0)],
        (_, 2 | 3) => &[None, None],
        (_, 5) => &[Some(72.0), None, Some(96.0), Some(96.0)],
        (_, 6) => &[Some(48.0), Some(52.0), Some(80.0), Some(80.0), Some(52.0), Some(56.0), Some(80.0), Some(80.0)],
        _ => &[Some(72.0), None, Some(84.0), Some(96.0), Some(96.0)],
    };
    widths.get(column).copied().flatten()
}

fn slot(view: View, tab: usize, column: usize) -> El {
    match width(view, tab, column) {
        Some(points) => el().w(points).min_w(0.0),
        None => el().grow(1.0).min_w(0.0),
    }
}

fn sort_rows(pane: &mut SearchPane) {
    let column = pane.sort.unwrap_or(0);
    let ascending = pane.ascending;
    let cell = |hit: &Hit| hit.cells.get(column).cloned().unwrap_or_default();
    pane.rows.sort_by(|a, b| {
        if let (Some(left), Some(right)) = (a.keys.get(column), b.keys.get(column)) {
            return if ascending { left.cmp(right) } else { right.cmp(left) };
        }
        let ordering: Ordering = if ascending { str_num_cmp_ignore_case(&cell(a), &cell(b)) } else { str_num_cmp_ignore_case(&cell(b), &cell(a)) };
        ordering
    });
}

fn read(reply: &Value) -> (Vec<String>, Vec<Hit>) {
    let columns = reply["columns"].as_array().into_iter().flatten().filter_map(|name| name.as_str().map(str::to_owned)).collect();
    let rows = reply["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|hit| Hit {
            id: hit["id"].as_str().unwrap_or_default().to_owned(),
            sheet: hit["sheet"].as_str().unwrap_or_default().to_owned(),
            members: hit["members"].as_array().into_iter().flatten().filter_map(|id| id.as_str().map(str::to_owned)).collect(),
            cells: hit["cells"].as_array().into_iter().flatten().map(|cell| cell.as_str().unwrap_or_default().to_owned()).collect(),
            keys: hit["keys"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect(),
        })
        .collect();
    (columns, rows)
}

fn filled_columns(pane: &SearchPane) -> Vec<usize> {
    let filled = |column: &usize| *column == 0 || pane.rows.is_empty() || pane.rows.iter().any(|hit| hit.cells.get(*column).is_some_and(|cell| !cell.is_empty()));
    (0..pane.columns.len()).filter(filled).collect()
}

pub fn refresh(s: &mut State) {
    let Some(pane) = s.search_pane.as_ref().filter(|pane| pane.view == s.ui.view) else { return };
    let Some(engine) = s.engine.as_ref() else { return };
    let params = params(s);
    let mut args = json!({
        "tab": tabs_of(pane.view)[pane.tab].1,
        "query": pane.query.text.trim(),
        "units": s.doc.cursor.units.short_name(),
        "search_hidden_fields": params.search_pane_search_hidden_fields,
        "search_metadata": params.search_pane_search_metadata,
    });
    if pane.view == View::Board {
        let shown = s.display_origin_transforms();
        args["origin"] = json!([shown.origin.x, shown.origin.y]);
        args["invert_x"] = json!(shown.invert_x);
        args["invert_y"] = json!(shown.invert_y);
    }
    let Ok(reply) = engine.query(if pane.view == View::Schematic { "schematic.search" } else { "board.search" }, &args) else { return };
    let (columns, rows) = read(&reply);
    if let Some(pane) = s.search_pane.as_mut() {
        let kept: Vec<String> = pane.selected.iter().filter_map(|at| pane.rows.get(*at)).map(|hit| hit.id.clone()).collect();
        pane.columns = columns;
        pane.rows = rows;
        sort_rows(pane);
        pane.selected = pane.rows.iter().enumerate().filter(|(_, hit)| kept.contains(&hit.id)).map(|(at, _)| at).collect();
        pane.anchor = pane.selected.first().copied();
        pane.shown = filled_columns(pane);
    }
}

fn clear_query(s: &mut State) {
    if let Some(pane) = s.search_pane.as_mut() {
        pane.query = TextEdit::default();
    }
    refresh(s);
}

pub fn toggle(s: &mut State) {
    if s.search_pane.take().is_some_and(|pane| pane.view == s.ui.view) {
        if super::dock::bottom_tab(s) == super::dock::BottomTab::Search {
            let via = super::dock::via_of(s);
            super::dock::toggle(s, super::dock::Side::Bottom, via);
        }
        return;
    }
    let has = |engine: &kelvin_engine::core::Engine| if s.ui.view == View::Schematic { engine.design().schematic.is_some() } else { engine.design().board.is_some() };
    if !matches!(s.ui.view, View::Board | View::Schematic) || s.engine.as_ref().is_none_or(|engine| !has(engine)) {
        return;
    }
    s.search_pane = Some(Box::new(SearchPane { view: s.ui.view, ..SearchPane::default() }));
    refresh(s);
    let via = super::dock::via_of(s);
    super::dock::open_tab(s, super::dock::BottomTab::Search, via);
}

fn change(s: &mut State, edit: impl FnOnce(&mut SearchPane)) {
    if let Some(pane) = s.search_pane.as_mut() {
        edit(pane);
    }
    refresh(s);
}

pub fn set_tab(s: &mut State, tab: usize) {
    change(s, |pane| {
        pane.tab = tab;
        pane.sort = None;
        pane.ascending = true;
    });
}

pub fn sort_by(s: &mut State, column: usize) {
    let Some(pane) = s.search_pane.as_mut() else { return };
    if pane.sort == Some(column) {
        pane.ascending = !pane.ascending;
    } else {
        pane.sort = Some(column);
        pane.ascending = true;
    }
    let kept: Vec<String> = pane.selected.iter().filter_map(|at| pane.rows.get(*at)).map(|hit| hit.id.clone()).collect();
    sort_rows(pane);
    pane.selected = pane.rows.iter().enumerate().filter(|(_, hit)| kept.contains(&hit.id)).map(|(at, _)| at).collect();
    pane.anchor = pane.selected.first().copied();
}

pub fn click(s: &mut State, at: usize, how: Click) {
    let Some(pane) = s.search_pane.as_mut() else { return };
    if at >= pane.rows.len() {
        return;
    }
    match how {
        Click::Replace => {
            pane.selected = vec![at];
            pane.anchor = Some(at);
        }
        Click::Toggle => {
            match pane.selected.iter().position(|row| *row == at) {
                Some(index) => {
                    pane.selected.remove(index);
                }
                None => pane.selected.push(at),
            }
            pane.anchor = Some(at);
        }
        Click::Range => {
            let from = pane.anchor.unwrap_or(at);
            pane.selected = (from.min(at)..=from.max(at)).collect();
        }
    }
    pane.selected.sort_unstable();
    select_rows(s);
}

pub fn select_all(s: &mut State) {
    let Some(pane) = s.search_pane.as_mut() else { return };
    pane.selected = (0..pane.rows.len()).collect();
    select_rows(s);
}

fn step(s: &mut State, down: bool, extend: bool) {
    let Some(pane) = s.search_pane.as_ref().filter(|pane| !pane.rows.is_empty()) else { return };
    let focused = pane.selected.last().copied().unwrap_or(0);
    let to = if down { (focused + 1).min(pane.rows.len() - 1) } else { focused.saturating_sub(1) };
    click(s, to, if extend { Click::Range } else { Click::Replace });
}

pub fn activate(s: &mut State, at: usize) {
    click(s, at, Click::Replace);
    let Some(pane) = s.search_pane.as_ref() else { return };
    if pane.view == View::Board && matches!(tabs_of(pane.view)[pane.tab].1, "nets" | "ratsnest") {
        s.open_setup(crate::setup::Kind::Board);
        if let Some(dialog) = s.setup.as_mut() {
            dialog.current = dialog.pages.iter().position(|page| matches!(page.body, crate::setup::Body::NetClasses(_))).unwrap_or(dialog.current);
        }
        return;
    }
    s.run(Action::Properties);
}

pub fn copied_rows(s: &State) -> String {
    let Some(pane) = s.search_pane.as_ref() else { return String::new() };
    pane.selected.iter().filter_map(|at| pane.rows.get(*at)).map(|hit| format!("{}\n", hit.cells.join("\t"))).collect()
}

fn copy_rows(s: &State, tx: &mut Tx) {
    let rows = copied_rows(s);
    if !rows.is_empty() {
        tx.copy(rows);
    }
}

fn list_keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match &ev.key {
        Key::Command('a') => select_all(s),
        Key::Command('c') => copy_rows(s, tx),
        Key::Enter => {
            let Some(at) = s.search_pane.as_ref().and_then(|pane| pane.selected.last().copied()) else { return false };
            activate(s, at);
        }
        Key::Up => step(s, false, ev.mods.shift),
        Key::Down => step(s, true, ev.mods.shift),
        _ => return false,
    }
    true
}

fn select_rows(s: &mut State) {
    let Some(pane) = s.search_pane.as_ref() else { return };
    let (view, tab) = (pane.view, tabs_of(pane.view)[pane.tab].1);
    let hits: Vec<Hit> = pane.selected.iter().filter_map(|at| pane.rows.get(*at).cloned()).collect();
    if view == View::Board && matches!(tab, "nets" | "ratsnest") {
        let nets: Vec<i32> = hits.iter().filter_map(|hit| hit.id.parse().ok()).collect();
        s.set_net(nets.first().copied());
        s.also_nets = nets.iter().copied().skip(1).collect();
        if nets.len() > 1 {
            s.emphasize();
        }
        return;
    }
    let sheet = hits.first().map(|hit| hit.sheet.clone());
    let ids: HashSet<Kiid> = hits
        .iter()
        .filter(|hit| Some(&hit.sheet) == sheet.as_ref())
        .flat_map(|hit| if hit.members.is_empty() { vec![hit.id.clone()] } else { hit.members.clone() })
        .filter_map(|id| Kiid::parse(&id))
        .collect();
    if view == View::Schematic {
        let at = s.sheets.as_ref().and_then(|sheets| sheets.entries.iter().position(|entry| Some(&entry.path) == sheet.as_ref()));
        if let Some(index) = at {
            s.go_to_sheet(index);
        }
    }
    if ids.is_empty() {
        s.set_selection(HashSet::new());
        return;
    }
    s.set_selection(ids);
    let Some((lo, hi)) = s.selection_bounds() else { return };
    match params(s).search_pane_selection_zoom {
        ZOOM_ZOOM => s.zoom_to_area(lo, hi),
        ZOOM_PAN if view == View::Schematic => s.focus_on_selection(),
        ZOOM_PAN => {
            let canvas = &mut s.canvases[super::BOARD];
            canvas.jump_to(([(f64::from(lo.x) + f64::from(hi.x)) / 2.0, (f64::from(lo.y) + f64::from(hi.y)) / 2.0], canvas.points_per_nm));
        }
        _ => {}
    }
}

fn set_zoom(s: &mut State, mode: i32) {
    let params = params_mut(s);
    params.search_pane_selection_zoom = if params.search_pane_selection_zoom == mode { ZOOM_NONE } else { mode };
}

fn cell(s: &State, pane: &SearchPane, hit: &Hit, column: usize, selected: bool) -> El {
    let c = &s.theme.c;
    let words = hit.cells.get(column).cloned().unwrap_or_default();
    let ink = if selected || column == 0 { c.ink } else { c.ink_muted };
    let face = match pane.columns.get(column).map(String::as_str) {
        Some("X" | "Y") => ty::MONO,
        Some("Area" | "Priority") => ty::FIGURE,
        _ if selected => ty::LABEL_STRONG,
        _ => ty::LABEL,
    };
    let label = text(words.clone()).font(face).color(ink);
    let mode = if pane.columns.get(column).is_some_and(|name| LIBRARY_NAMES.contains(&name.as_str())) { Cut::Middle } else { Cut::Tail };
    slot(pane.view, pane.tab, column).child(crate::shell::chrome::cut(label, words, mode))
}

fn line(s: &State, position: usize) -> El {
    let c = &s.theme.c;
    let Some(pane) = s.search_pane.as_ref() else { return el() };
    let Some(hit) = pane.rows.get(position) else { return el() };
    let selected = pane.selected.contains(&position);
    let mut line = row()
        .key(format!("search-pane-row-{position}"))
        .h(ROW_H)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if selected { c.accent_wash } else { rune::Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .checked(selected)
        .label(hit.cells.iter().filter(|cell| !cell.is_empty()).cloned().collect::<Vec<_>>().join(", "))
        .on_press_tx(move |s: &mut State, tx| {
            let mods = tx.mods();
            click(s, position, if mods.shift { Click::Range } else if mods.ctrl || mods.cmd { Click::Toggle } else { Click::Replace });
        })
        .on_double_press(move |s: &mut State| activate(s, position));
    for &column in &pane.shown {
        line = line.child(cell(s, pane, hit, column, selected));
    }
    line
}

fn line_key(s: &State, position: usize) -> Cow<'_, str> {
    Cow::Owned(format!("search-pane-row-{position}-{}", s.search_pane.as_ref().map_or(0, |pane| pane.rows.len())))
}

pub(super) fn chip(key: String, label: &'static str, on: bool, c: &Colors) -> El {
    row().key(key)
        .h(24.0)
        .px(8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if on { c.accent_wash } else { rune::Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("checkbox")
        .checked(on)
        .label(label)
        .motion(motion::FAST)
        .child(text(label).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(if on { c.ink } else { c.ink_muted }))
}

fn tabs(s: &State, pane: &SearchPane) -> El {
    let c = &s.theme.c;
    let mut line = row().min_h(28.0).px(8.0).gap(4.0).items_center().flex_wrap();
    for (index, (label, _)) in tabs_of(pane.view).iter().enumerate() {
        line = line.child(chip(format!("search-pane-tab-{index}"), label, pane.tab == index, c).on_press(move |s: &mut State| set_tab(s, index)));
    }
    let picked = pane.selected.len();
    let selection = (picked > 0).then(|| text(format!("{picked} of {} selected", pane.rows.len())).key("search-pane-count").font(ty::FIGURE).color(c.ink_muted).role("status"));
    line.child(el().grow(1.0)).children(selection)
}

fn options(s: &State, pane: &SearchPane) -> El {
    let c = &s.theme.c;
    let params = params(s);
    let input = TextInput::new(&pane.query)
        .width(None)
        .label("Search")
        .placeholder("Search")
        .text_style(ty::LABEL)
        .height(28.0)
        .on_edit(|s: &mut State| &mut s.search_pane.as_mut().expect("the pane is open while its input shows").query)
        .on_change(|s: &mut State, _| refresh(s))
        .build(&crate::theme::kit(c))
        .key(FIELD);
    let field = row().grow(1.0).min_w(180.0).child(input);
    row()
        .min_h(space::CONTROL + 4.0)
        .px(8.0)
        .py(crate::theme::step::HALF)
        .gap(crate::theme::step::S1H)
        .items_center()
        .flex_wrap()
        .child(field)
        .child(chip("search-pane-zoom".into(), "Zoom to Selection", params.search_pane_selection_zoom == ZOOM_ZOOM, c).on_press(|s: &mut State| set_zoom(s, ZOOM_ZOOM)))
        .child(chip("search-pane-pan".into(), "Pan to Selection", params.search_pane_selection_zoom == ZOOM_PAN, c).on_press(|s: &mut State| set_zoom(s, ZOOM_PAN)))
        .child(chip("search-pane-hidden".into(), "Hidden Fields", params.search_pane_search_hidden_fields, c).on_press(|s: &mut State| {
            let params = params_mut(s);
            params.search_pane_search_hidden_fields = !params.search_pane_search_hidden_fields;
            refresh(s);
        }))
        .child(chip("search-pane-metadata".into(), "Metadata", params.search_pane_search_metadata, c).on_press(|s: &mut State| {
            let params = params_mut(s);
            params.search_pane_search_metadata = !params.search_pane_search_metadata;
            refresh(s);
        }))
}

fn columns(s: &State, pane: &SearchPane) -> El {
    let c = &s.theme.c;
    let mut line = row().h(ROW_H).px(8.0).pr(16.0).gap(8.0).items_center();
    for (index, name) in pane.shown.iter().map(|&index| (index, &pane.columns[index])) {
        let sorted = pane.sort == Some(index);
        let label = row().gap(crate::theme::step::HALF).items_center().min_w(0.0).child(Cut::Middle.text(name.clone()).font(ty::LABEL_STRONG).color(if sorted { c.ink } else { c.ink_muted }).min_w(0.0)).children(sorted.then(|| super::chrome::sort_mark(c, pane.ascending)));
        line = line.child(slot(pane.view, pane.tab, index).key(format!("search-pane-sort-{index}")).cursor(Cursor::Pointer).on_press(move |s: &mut State| sort_by(s, index)).child(label));
    }
    line
}

fn empty(s: &State, pane: &SearchPane) -> El {
    let c = &s.theme.c;
    let kind = tabs_of(pane.view)[pane.tab].0.to_lowercase();
    let query = pane.query.text.trim();
    if query.is_empty() {
        return row().key("search-pane-empty").h(ROW_H * 2.0).px(12.0).items_center().role("status").child(text(format!("This design has no {kind}.")).font(ty::LABEL).color(c.ink_muted));
    }
    row().key("search-pane-empty")
        .h(ROW_H * 2.0)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .role("status")
        .child(Cut::Middle.text(format!("No {kind} match \u{201c}{query}\u{201d}.")).font(ty::LABEL).color(c.ink_muted).min_w(0.0).shrink())
        .child(button(&s.theme.kit, "search-pane-clear", "Clear search", Weight::Secondary).on_press(clear_query))
}

pub fn view(s: &State) -> Option<El> {
    let pane = s.search_pane.as_ref().filter(|pane| pane.view == s.ui.view)?;
    let c = &s.theme.c;
    let rows = col().key("search-pane-rows").growth(GrowthSpec::default()).virtual_rows(pane.rows.len(), ROW_H, line_key, line);
    let list = if pane.rows.is_empty() {
        empty(s, pane)
    } else {
        crate::shell::chrome::scrolled(col().key("search-pane-list").w_full().grow(1.0).min_h(0.0).focusable(true).on_key(list_keys)).child(rows)
    };
    Some(
        panel(c)
            .key("search-pane")
            .w_full()
            .h_full()
            .child(face(col().h_full().min_h(0.0), "search-pane-face").child(tabs(s, pane)).child(options(s, pane)).child(columns(s, pane)).child(list).pb(4.0)),
    )
}

pub fn scene(s: &mut State, view: View, tab: usize) {
    s.set_view(view);
    toggle(s);
    super::dock::open_tab(s, super::dock::BottomTab::Search, super::dock::Via::Key);
    if tab > 0 {
        set_tab(s, tab);
    }
}
