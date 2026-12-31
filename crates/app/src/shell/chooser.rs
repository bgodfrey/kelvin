// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_chooser.cpp over the engine's library search: the dialog that
// the Place Symbols and Place Power Symbols tools open first.

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::library::part_query::{Availability, PartChoice, part_choices};
use kelvin_engine::library::search::{SearchHit, chooser_search};
use kelvin_engine::library::{LibraryKind, LibraryManager};
use kelvin_engine::sch::lib_symbol::str_num_cmp_ignore_case;
use kelvin_engine::sch::screen::SchItem;
use kelvin_render::library::{Preview, board_preview, footprint_preview, schematic_preview, symbol_preview};
use rune::TextEdit;
use serde_json::json;

use super::palette::form::sheet_of;
use super::{PREVIEW, PREVIEW_FOOTPRINT, State, View, feedback::Kind, tools};
use crate::theme::schematic::sheet_colors;

mod footer;
mod lookup;
pub(super) use lookup::filter as index_ready;
mod note;
mod panel;
pub use panel::view;

pub(super) fn panel_width(s: &State) -> Option<f32> {
    s.chooser.as_ref().filter(|chooser| chooser.docked()).map(|_| panel::DOCK_W)
}

mod scenes;
pub use scenes::{blocks_scene, browse_scene, make_blocks, place_scene, scene, tree_scene, units_scene};
const FILTER: &str = "chooser-filter";
const LIMIT: usize = 40;
const FOOTPRINT_HISTORY: usize = 7;
const PREVIEW_W: f32 = 250.0;
const PREVIEW_H: f32 = 200.0;
const FOOTPRINT_H: f32 = 140.0;

pub struct Chooser {
    pub filter: TextEdit,
    pub hits: Vec<SearchHit>,
    pub total: usize,
    pub cursor: usize,
    revealed: Option<usize>,
    resume_filter: bool,
    pub power: bool,
    pub unfold: Option<Unfold>,
    pub blocks: Option<Blocks>,
    pub footprint: String,
    pub drawn: bool,
    pub footprints: bool,
    pub for_field: Option<&'static str>,
    pub tab3d: bool,
    pub expanded: Vec<String>,
    pub columns_open: bool,
    pub keep: bool,
    pub all_units: bool,
    pub symbol_status: String,
    pub footprint_status: &'static str,
    pub footprint_drawn: bool,
    pub units_open: Vec<String>,
    pub online: super::chooser_online::Online,
    pub choices: Vec<PartChoice>,
    lookup: lookup::Lookup,
    previewed: Option<(String, i32, bool, bool)>,
    preview_at: Option<f64>,
}

pub struct Blocks {
    pub sheet: bool,
    pub pool: Vec<SearchHit>,
}

pub struct Unfold {
    pub bus: Kiid,
    pub at: V2,
    pub members: Vec<SearchHit>,
}

impl Chooser {
    fn new(power: bool) -> Chooser {
        let start = if power { "power " } else { "" };
        Chooser { filter: TextEdit::new(start), hits: Vec::new(), total: 0, cursor: 0, revealed: None, resume_filter: false, power, unfold: None, blocks: None, footprint: String::new(), drawn: false, footprints: false, for_field: None, tab3d: false, expanded: Vec::new(), columns_open: false, keep: false, all_units: true, symbol_status: String::new(), footprint_status: "", footprint_drawn: false, units_open: Vec::new(), online: Default::default(), choices: Vec::new(), lookup: lookup::Lookup::default(), previewed: None, preview_at: None }
    }

    pub fn hit(&self) -> Option<&SearchHit> {
        self.hits.get(self.cursor)
    }

    fn symbols(&self) -> bool {
        !self.footprints && self.blocks.is_none() && self.unfold.is_none()
    }

    fn grouped(&self) -> bool {
        self.symbols() && self.filter.text.trim().is_empty()
    }

    fn browsing(&self) -> bool {
        self.footprints && self.blocks.is_none() && self.unfold.is_none() && self.filter.text.trim().is_empty()
    }

    fn tree(&self) -> bool {
        self.grouped() || self.browsing()
    }

    pub fn docked(&self) -> bool {
        self.blocks.is_none() && self.unfold.is_none() && self.for_field.is_none()
    }

    fn choice(&self) -> Option<&PartChoice> {
        self.choices.get(self.cursor)
    }

    fn paired_preview(&self) -> bool {
        self.docked() && self.choice().is_some()
    }

    fn preview_size(&self, tall: bool) -> (u32, u32) {
        if !self.paired_preview() {
            (PREVIEW_W as u32, PREVIEW_H as u32)
        } else if tall {
            (300, if self.footprints { 222 } else { 148 })
        } else if self.footprints {
            (300, 112)
        } else {
            (124, 112)
        }
    }

    fn pad_size(&self, tall: bool) -> (u32, u32) {
        if !self.paired_preview() {
            (PREVIEW_W as u32, FOOTPRINT_H as u32)
        } else if tall {
            (300, 126)
        } else {
            (168, 112)
        }
    }

    fn show_units(&self, s: &State) -> bool {
        self.symbols() && self.choice().is_none() && self.hit().is_some_and(|hit| {
            s.engine.as_ref().is_some_and(|engine| units_of(engine.libraries(), hit) > 1)
        })
    }

    fn placeable(&self, choice: &PartChoice) -> bool {
        choice.availability == Availability::Ready
    }

    fn kind(&self) -> LibraryKind {
        if self.footprints { LibraryKind::Footprint } else { LibraryKind::Symbol }
    }
}

fn dock(s: &mut State, next: Option<Chooser>) {
    super::dock::keeping_still(s, |s| s.chooser = next.map(Box::new));
    super::workspace::split::settle(s);
}

pub fn open(s: &mut State, power: bool) {
    if s.ui.view != View::Schematic || s.engine.is_none() {
        return;
    }
    tools::selection_tool(s);
    dock(s, Some(Chooser { keep: s.tools.keep_copies, ..Chooser::new(power) }));
    check_libraries(s, LibraryKind::Symbol);
    search_again(s);
}

pub fn open_footprints(s: &mut State) {
    if s.ui.view != View::Board || s.engine.is_none() {
        return;
    }
    dock(s, Some(Chooser { footprints: true, keep: s.tools.keep_copies, ..Chooser::new(false) }));
    check_libraries(s, LibraryKind::Footprint);
    search_again(s);
}

pub fn open_for_field(s: &mut State, field: &'static str) {
    if s.engine.is_none() {
        return;
    }
    s.chooser = Some(Box::new(Chooser { footprints: true, for_field: Some(field), ..Chooser::new(false) }));
    check_libraries(s, LibraryKind::Footprint);
    search_again(s);
}

pub fn open_blocks(s: &mut State, sheet: bool) {
    let on_board = s.ui.view == View::Board;
    if !(on_board || s.ui.view == View::Schematic) || s.engine.is_none() {
        return;
    }
    let reply = s.engine.as_ref().and_then(|engine| engine.query("design_block.list", &json!({})).ok());
    let text = |entry: &serde_json::Value, key: &str| entry[key].as_str().unwrap_or_default().to_owned();
    let pool: Vec<SearchHit> = reply
        .iter()
        .flat_map(|reply| reply["blocks"].as_array().into_iter().flatten())
        .filter(|entry| entry[if on_board { "has_board" } else { "has_schematic" }] == true)
        .map(|entry| SearchHit {
            lib_id: text(entry, "id"),
            library: text(entry, "library"),
            name: text(entry, "name"),
            description: text(entry, "description"),
            keywords: text(entry, "keywords"),
            score: 0,
            exact: false, unit: 0,
            pins: 0,
        })
        .collect();
    tools::selection_tool(s);
    s.chooser = Some(Box::new(Chooser { blocks: Some(Blocks { sheet, pool }), ..Chooser::new(false) }));
    search_again(s);
}

pub fn open_unfold(s: &mut State) {
    if s.ui.view != View::Schematic || s.engine.is_none() {
        return;
    }
    let Some((bus, at)) = tools::find_bus(s) else {
        s.say(Kind::Refusal { near: None }, "No bus selected", "Select a bus, or point at one, then unfold.");
        return;
    };
    let reply = s.engine.as_ref().and_then(|engine| engine.query("bus.members", &json!({ "bus": bus.to_string(), "page": sheet_of(s).1 })).ok());
    let member = |entry: &serde_json::Value, group: &str| SearchHit {
        lib_id: entry["name"].as_str().unwrap_or_default().to_owned(),
        library: group.to_owned(),
        name: entry["ui"].as_str().unwrap_or_default().to_owned(),
        description: group.to_owned(),
        keywords: String::new(),
        score: 0,
        exact: false, unit: 0,
        pins: 0,
    };
    fn flatten(entries: &[serde_json::Value], path: &str, into: &mut Vec<SearchHit>, member: &dyn Fn(&serde_json::Value, &str) -> SearchHit) {
        for entry in entries {
            let inner = entry["members"].as_array().filter(|_| entry["submenu"] == true);
            match inner {
                Some(inner) => {
                    let here = if path.is_empty() { entry["ui"].as_str().unwrap_or_default().to_owned() } else { format!("{path} > {}", entry["ui"].as_str().unwrap_or_default()) };
                    flatten(inner, &here, into, member);
                }
                None => into.push(member(entry, path)),
            }
        }
    }
    let mut members = Vec::new();
    for entries in reply.iter().filter_map(|reply| reply["members"].as_array()) {
        flatten(entries, "", &mut members, &member);
    }
    if members.is_empty() {
        s.say(Kind::Refusal { near: None }, "Bus has no members", "Label the bus with a vector such as D[0..7], or a group, first.");
        return;
    }
    tools::selection_tool(s);
    s.chooser = Some(Box::new(Chooser { unfold: Some(Unfold { bus, at, members }), ..Chooser::new(false) }));
    search_again(s);
}

pub fn search_again(s: &mut State) {
    let searched = s.chooser.as_deref().filter(|chooser| chooser.blocks.is_none() && chooser.unfold.is_none() && !chooser.filter.text.trim().is_empty()).map(Chooser::kind);
    if let Some(kind) = searched {
        ensure_loading(s, kind);
    }
    let (Some(chooser), Some(engine)) = (s.chooser.as_mut(), s.engine.as_ref()) else { return };
    chooser.stop_search();
    let text = chooser.filter.text.trim().to_owned();
    if let Some(blocks) = &chooser.blocks {
        let wanted = text.to_lowercase();
        chooser.hits = blocks.pool.iter().filter(|hit| [&hit.name, &hit.description, &hit.keywords].iter().any(|field| field.to_lowercase().contains(&wanted))).cloned().collect();
        chooser.total = chooser.hits.len();
    } else if let Some(unfold) = &chooser.unfold {
        let wanted = text.to_lowercase();
        chooser.hits = unfold.members.iter().filter(|hit| hit.name.to_lowercase().contains(&wanted)).cloned().collect();
        chooser.total = chooser.hits.len();
    } else if text.is_empty() && chooser.footprints {
        chooser.hits = browse(engine.libraries(), &s.tools.footprint_history, &chooser.expanded);
        chooser.total = chooser.hits.len();
    } else if text.is_empty() {
        chooser.hits = grouped_hits(engine, &s.tools.symbol_history, chooser.power, &chooser.expanded);
        chooser.total = chooser.hits.len();
    } else {
        let result = chooser_search(engine.libraries(), chooser.kind(), &text, LIMIT);
        chooser.hits = result.hits;
        chooser.total = result.total;
    }
    if chooser.symbols() {
        chooser.hits = with_units(engine.libraries(), std::mem::take(&mut chooser.hits), &chooser.units_open);
    }
    chooser.cursor = chooser.hits.iter().position(|hit| !(hit.lib_id.is_empty() && hit.library.is_empty())).unwrap_or(0);
    chooser.resolve_parts(engine.libraries(), &text, s.waker.clone());
    put_choices_first(chooser, &text);
    chooser.revealed = None;
    super::chooser_online::follow_filter(s);
    if s.waker.is_none() {
        refresh_preview(s);
    } else if let Some(chooser) = s.chooser.as_mut() {
        chooser.preview_at = Some(s.ui.now);
    }
}

fn put_choices_first(chooser: &mut Chooser, text: &str) {
    if chooser.choices.is_empty() {
        return;
    }
    let footprints = chooser.footprints;
    let mut hits: Vec<SearchHit> = chooser
        .choices
        .iter()
        .map(|choice| {
            let lib_id = if footprints { &choice.footprint } else { &choice.symbol };
            let (library, _) = lib_id.split_once(':').unwrap_or(("", lib_id));
            SearchHit { lib_id: lib_id.clone(), ..hit(library, &choice.label, choice.kind.name().to_owned(), String::new(), 0) }
        })
        .collect();
    let mut literal = std::mem::take(&mut chooser.hits);
    if footprints {
        literal.retain(|found| !hits.iter().any(|choice| choice.lib_id == found.lib_id));
    }
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    let named = literal.iter().position(|hit| {
        let name = hit.name.to_lowercase();
        !hit.lib_id.is_empty() && words.iter().all(|word| name.contains(word.as_str()))
    });
    chooser.cursor = named.map_or(0, |at| hits.len() + at);
    hits.append(&mut literal);
    chooser.hits = hits;
}

pub fn take_preview(s: &mut State, tx: &mut rune::Tx) -> bool {
    let changed = lookup::take(s, tx);
    let Some(chooser) = s.chooser.as_ref() else { return changed };
    if let Some(due) = chooser.preview_at {
        if due > s.ui.now {
            tx.wake_at(due);
            return changed;
        }
    } else if !chooser.paired_preview() || chooser.previewed.as_ref().is_none_or(|p| p.3 == panel::tall(s)) {
        return changed;
    }
    refresh_preview(s);
    true
}

fn ensure_loading(s: &mut State, kind: LibraryKind) {
    let Some(engine) = s.engine.as_ref() else { return };
    if engine.libraries().all_listed(kind) {
        return;
    }
    if s.waker.is_none() {
        engine.libraries().load_all(kind);
    } else {
        super::library_load::start(s, super::library_load::Then::Search(kind));
    }
}

fn check_libraries(s: &mut State, kind: LibraryKind) {
    let Some(engine) = &s.engine else { return };
    let libraries = engine.libraries();
    if !libraries.all_listed(kind) {
        ensure_loading(s, kind);
    } else if let (Some(waker), Some(chooser)) = (s.waker.clone(), &mut s.chooser) {
        chooser.check_listings(libraries, waker);
    } else {
        libraries.list_all_reporting(kind, &|_| {});
    }
}

pub(crate) fn tables_changed(s: &mut State) {
    if let Some(chooser) = s.chooser.as_mut() {
        chooser.lookup = lookup::Lookup::default();
        chooser.previewed = None;
        lookup::filter(s);
    }
}

pub fn loading(s: &State) -> bool {
    s.chooser.as_ref().is_some_and(|chooser| chooser.searching() || (s.library_load.is_some() && s.engine.as_ref().is_some_and(|engine| !engine.libraries().all_listed(chooser.kind()))))
}

fn units_of(libraries: &LibraryManager, hit: &SearchHit) -> i32 {
    if hit.lib_id.is_empty() || hit.unit > 0 {
        return 0;
    }
    libraries.symbol_units(&hit.library, &hit.name)
}

fn with_units(libraries: &LibraryManager, hits: Vec<SearchHit>, open: &[String]) -> Vec<SearchHit> {
    let mut rows = Vec::with_capacity(hits.len());
    for hit in hits {
        let units = if open.contains(&hit.lib_id) { units_of(libraries, &hit) } else { 0 };
        let children: Vec<SearchHit> = (1..=units).filter(|_| units > 1).map(|unit| SearchHit { name: format!("Unit {}", char::from(b'A' + (unit - 1).clamp(0, 25) as u8)), unit, ..hit.clone() }).collect();
        rows.push(hit);
        rows.extend(children);
    }
    rows
}

pub fn toggle_units(s: &mut State, lib_id: &str) {
    let Some(chooser) = s.chooser.as_mut() else { return };
    match chooser.units_open.iter().position(|open| open == lib_id) {
        Some(at) => {
            chooser.units_open.remove(at);
        }
        None => chooser.units_open.push(lib_id.to_owned()),
    }
    let cursor = chooser.cursor;
    search_again(s);
    if let Some(chooser) = s.chooser.as_mut() {
        chooser.cursor = chooser.hits.iter().position(|hit| hit.lib_id == lib_id && hit.unit == 0).unwrap_or(cursor);
    }
    refresh_preview(s);
}

fn hit(library: &str, name: &str, description: String, keywords: String, pins: usize) -> SearchHit {
    SearchHit { lib_id: format!("{library}:{name}"), library: library.to_owned(), name: name.to_owned(), description, keywords, score: 0, exact: false, unit: 0, pins }
}

fn heading(library: &str, title: &str, open: bool) -> SearchHit {
    SearchHit { lib_id: String::new(), pins: usize::from(open), ..hit(library, title, String::new(), String::new(), 0) }
}

const RECENT: &str = "Recently Used";
const PLACED: &str = "Already Placed";

fn footprint_hit(libraries: &LibraryManager, lib_id: &str) -> Option<SearchHit> {
    let footprint = libraries.footprint(lib_id).ok()?;
    let (library, name) = lib_id.split_once(':')?;
    Some(hit(library, name, footprint.lib_description, footprint.keywords, footprint.pads.len()))
}

fn placed_ids(design: &kelvin_engine::core::Design) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for doc in design.documents() {
        if !matches!(doc, kelvin_engine::core::DocId::Screen(_)) {
            continue;
        }
        for item in &design.screen(doc).items {
            if let SchItem::Symbol(symbol) = item {
                let id = symbol.lib_id.format();
                if !found.contains(&id) {
                    found.push(id);
                }
            }
        }
    }
    found
}

fn grouped_hits(engine: &kelvin_engine::core::Engine, history: &[String], power: bool, expanded: &[String]) -> Vec<SearchHit> {
    let libraries = engine.libraries();
    let recent: Vec<SearchHit> = history.iter().filter_map(|id| libraries.symbol_hit(id, power)).collect();
    let mut placed: Vec<SearchHit> = placed_ids(engine.design()).iter().filter_map(|id| libraries.symbol_hit(id, power)).collect();
    placed.sort_by(|a, b| a.name.cmp(&b.name));
    let mut hits = Vec::new();
    for (title, members) in [(RECENT, recent), (PLACED, placed)] {
        if !members.is_empty() {
            hits.push(heading("", title, false));
            hits.extend(members);
        }
    }
    if !power {
        hits.extend(library_rows(libraries, LibraryKind::Symbol, expanded));
    }
    hits
}

fn library_rows(libraries: &LibraryManager, kind: LibraryKind, expanded: &[String]) -> Vec<SearchHit> {
    let mut nicknames: Vec<&String> = libraries.chooser_rows(kind).map(|library| &library.nickname).collect();
    nicknames.sort_by(|a, b| str_num_cmp_ignore_case(a, b));
    let mut rows = Vec::new();
    for nickname in nicknames {
        let loaded = if expanded.contains(nickname) { libraries.library_hits(kind, nickname).ok() } else { None };
        rows.push(heading(nickname, nickname, loaded.is_some()));
        rows.extend(loaded.into_iter().flatten());
    }
    rows
}

fn browse(libraries: &LibraryManager, history: &[String], expanded: &[String]) -> Vec<SearchHit> {
    let mut rows: Vec<SearchHit> = history.iter().filter_map(|id| footprint_hit(libraries, id)).collect();
    if !rows.is_empty() {
        rows.insert(0, heading("", RECENT, false));
    }
    rows.extend(library_rows(libraries, LibraryKind::Footprint, expanded));
    rows
}

pub fn expand_all(s: &mut State, expand: bool) -> bool {
    if !s.chooser.as_deref().is_some_and(Chooser::browsing) {
        return false;
    }
    if expand {
        super::library_load::start(s, super::library_load::Then::Chooser);
    } else if let Some(chooser) = s.chooser.as_mut() {
        chooser.expanded.clear();
        show_libraries(s);
    }
    true
}

pub(super) fn expanded_all(s: &mut State) {
    let (Some(chooser), Some(engine)) = (s.chooser.as_mut().filter(|chooser| chooser.browsing()), s.engine.as_ref()) else { return };
    let libraries = engine.libraries();
    chooser.expanded = libraries.chooser_rows(LibraryKind::Footprint).map(|library| library.nickname.clone()).filter(|nickname| libraries.footprint_library(nickname).is_ok()).collect();
    show_libraries(s);
}

fn show_libraries(s: &mut State) {
    let (Some(chooser), Some(engine)) = (s.chooser.as_mut(), s.engine.as_ref()) else { return };
    chooser.hits = browse(engine.libraries(), &s.tools.footprint_history, &chooser.expanded);
    chooser.total = chooser.hits.len();
    chooser.cursor = chooser.hits.iter().position(|hit| !(hit.lib_id.is_empty() && hit.library.is_empty())).unwrap_or(0);
    refresh_preview(s);
}

fn toggle_library(s: &mut State, nickname: &str) {
    let Some(chooser) = s.chooser.as_mut() else { return };
    match chooser.expanded.iter().position(|open| open == nickname) {
        Some(at) => {
            chooser.expanded.remove(at);
        }
        None => chooser.expanded.push(nickname.to_owned()),
    }
    let Some(engine) = s.engine.as_ref() else { return };
    chooser.hits = if chooser.footprints { browse(engine.libraries(), &s.tools.footprint_history, &chooser.expanded) } else { grouped_hits(engine, &s.tools.symbol_history, chooser.power, &chooser.expanded) };
    if chooser.symbols() {
        chooser.hits = with_units(engine.libraries(), std::mem::take(&mut chooser.hits), &chooser.units_open);
    }
    chooser.total = chooser.hits.len();
    chooser.cursor = chooser.hits.iter().position(|hit| hit.lib_id.is_empty() && hit.name == nickname).unwrap_or(0);
    refresh_preview(s);
}

fn show_preview(s: &mut State, canvas: usize, preview: Option<Preview>) -> bool {
    let Some(preview) = preview else { return false };
    let canvas = &mut s.canvases[canvas];
    canvas.scene = preview.scene;
    canvas.jump_to((preview.camera.center, preview.camera.pixels_per_nm));
    true
}

pub(super) fn draw_block_preview(s: &mut State, block: Option<String>) -> bool {
    let overriding = s.override_item_colors();
    let colors = sheet_colors(s.ui.layer_colors, &s.theme.c, s.ui.user_theme.as_deref());
    let appearance = &s.ui.eeschema;
    let on_board = s.ui.view == View::Board;
    let info = block.zip(s.engine.as_ref()).and_then(|(block, engine)| engine.query("design_block.info", &json!({ "block": block })).ok());
    let file = info.as_ref().and_then(|info| info[if on_board { "board_file" } else { "schematic_file" }].as_str().map(std::path::PathBuf::from));
    let size = (PREVIEW_W as u32, PREVIEW_H as u32);
    let shown = file.and_then(|file| {
        if on_board {
            return board_preview(&file, s.ui.layer_colors.board(s.theme.c.appearance), size);
        }
        schematic_preview(&file, size, |render| {
            render.apply_appearance(appearance);
            render.layer_colors = colors.into_iter().collect();
            render.override_item_colors = overriding;
        })
    });
    show_preview(s, PREVIEW, shown)
}

fn refresh_block_preview(s: &mut State, block: Option<String>) {
    let drawn = draw_block_preview(s, block);
    if let Some(chooser) = s.chooser.as_mut() {
        chooser.footprint.clear();
        chooser.drawn = drawn;
    }
}

fn pads(s: &State, mut footprint: Footprint, size: (u32, u32)) -> Option<Preview> {
    use kelvin_engine::pcb::{item::Drawing, text::FieldId};

    if !footprint.pads.is_empty() {
        footprint.drawings.retain(|drawing| !matches!(drawing, Drawing::Text(t) if matches!(t.base.text.as_str(), "${REFERENCE}" | "${VALUE}" | "%R" | "%V")));
        for field in &mut footprint.fields {
            if matches!(field.id, FieldId::Reference | FieldId::Value) {
                field.text.base.visible = false;
            }
        }
    }
    footprint_preview(&footprint, s.ui.layer_colors.board(s.theme.c.appearance), size)
}

pub(super) fn refresh_preview(s: &mut State) {
    let tall = panel::tall(s);
    let Some(chooser) = s.chooser.as_mut() else { return };
    chooser.preview_at = None;
    let lib_id = chooser.hit().map(|hit| hit.lib_id.clone()).filter(|id| !id.is_empty() && chooser.unfold.is_none());
    let unit = chooser.hit().map_or(1, |hit| hit.unit.max(1));
    if chooser.choice().is_some_and(|choice| choice.availability != Availability::Ready) {
        let c = chooser;
        c.previewed = None;
        c.drawn = false;
        c.footprint_drawn = false;
        c.footprint.clear();
        c.symbol_status.clear();
        c.footprint_status = "";
        return;
    }
    let fitted_choice = chooser.choice().map(|choice| choice.footprint.clone());
    let shown = lib_id.as_ref().map(|lib_id| (format!("{lib_id} {}", fitted_choice.as_deref().unwrap_or_default()), unit, chooser.tab3d, tall));
    if shown.is_some() && shown == chooser.previewed && chooser.blocks.is_none() {
        return;
    }
    let (blocks, footprints) = (chooser.blocks.is_some(), chooser.footprints);
    if let Some(lib_id) = lib_id.as_deref().filter(|_| !blocks)
        && super::library_load::for_preview(s, lib_id, footprints)
    {
        return;
    }
    let Some(chooser) = s.chooser.as_mut() else { return };
    chooser.previewed = shown;
    let chooser = &*chooser;
    let size = chooser.preview_size(tall);
    let pad_size = chooser.pad_size(tall);
    let simple = chooser.docked();
    if chooser.blocks.is_some() {
        refresh_block_preview(s, lib_id);
        return;
    }
    if chooser.footprints {
        if chooser.tab3d && let Some(lib_id) = &lib_id {
            s.start_footprint_3d(&lib_id);
        }
        let loaded = lib_id.zip(s.engine.as_ref()).and_then(|(lib_id, engine)| engine.libraries().footprint(&lib_id).ok());
        let shown = loaded.and_then(|footprint| pads(s, footprint, size));
        let drawn = shown.is_some();
        if let Some(shown) = shown {
            let canvas = &mut s.canvases[PREVIEW];
            canvas.scene = shown.scene;
            canvas.jump_to((shown.camera.center, shown.camera.pixels_per_nm));
        }
        if let Some(chooser) = s.chooser.as_mut() {
            chooser.footprint.clear();
            chooser.drawn = drawn;
            chooser.footprint_status = if chooser.hit().is_none_or(|hit| hit.lib_id.is_empty()) { "No footprint selected" } else { "" };
        }
        return;
    }
    let overriding = s.override_item_colors();
    let colors = sheet_colors(s.ui.layer_colors, &s.theme.c, s.ui.user_theme.as_deref());
    let appearance = &s.ui.eeschema;
    let found = lib_id.clone().zip(s.engine.as_ref()).map(|(lib_id, engine)| engine.libraries().symbol(&lib_id));
    let load_error = found.as_ref().and_then(|found| found.as_ref().err()).map_or_else(String::new, |error| format!(": {error}"));
    let loaded = found.and_then(Result::ok);
    let own = loaded.as_ref().and_then(|lib| lib.field_by_name("Footprint")).map(|field| field.text.text.clone()).unwrap_or_default();
    let footprint = fitted_choice.filter(|_| loaded.is_some()).unwrap_or(own);
    let symbol_status = match lib_id.as_deref().map(|lib_id| lib_id.split_once(':').unwrap_or(("", lib_id))) {
        None => "No symbol selected".to_owned(),
        Some((library, name)) if loaded.is_none() => format!("Could not load symbol {name} from library '{library}'{load_error}. Choose another symbol or library."),
        Some(_) => String::new(),
    };
    let footprint_status = match (&loaded, footprint.is_empty()) {
        (None, _) => "",
        (_, true) => "No footprint specified",
        _ if s.engine.as_ref().is_some_and(|engine| engine.libraries().footprint(&footprint).is_err()) => "Invalid footprint specified",
        _ => "",
    };
    let shown = loaded.and_then(|mut lib| {
        if simple {
            for field in &mut lib.fields {
                field.text.visible = false;
            }
        }
        symbol_preview(&lib, unit, 1, size, |render| {
            render.apply_appearance(appearance);
            render.layer_colors = colors.into_iter().collect();
            render.override_item_colors = overriding;
        })
    });
    let drawn = show_preview(s, PREVIEW, shown);
    let fitted = (s.ui.eeschema.appearance_footprint_preview && footprint_status.is_empty() && !footprint.is_empty())
        .then(|| s.engine.as_ref().and_then(|engine| engine.libraries().footprint(&footprint).ok()))
        .flatten()
        .and_then(|footprint| pads(s, footprint, pad_size));
    let footprint_drawn = show_preview(s, PREVIEW_FOOTPRINT, fitted);
    if let Some(chooser) = s.chooser.as_mut() {
        chooser.footprint = footprint;
        chooser.drawn = drawn;
        chooser.footprint_drawn = footprint_drawn;
        chooser.symbol_status = symbol_status;
        chooser.footprint_status = footprint_status;
    }
}

pub fn close(s: &mut State) {
    super::chooser_online::drop_job(s);
    if panel_width(s).is_some() {
        dock(s, None);
    } else {
        s.chooser = None;
    }
}

pub fn dismiss_dock(s: &mut State) {
    if s.chooser.as_deref().is_some_and(Chooser::docked) {
        close(s);
    }
}

pub fn escape_dock(s: &mut State) -> bool {
    if s.ui.palette_open || s.palette.menu.is_some() || !s.chooser.as_deref().is_some_and(Chooser::docked) {
        return false;
    }
    if !super::chooser_online::cancel(s) {
        close(s);
    }
    true
}

pub(super) fn select(s: &mut State, lib_id: &str) {
    if let Some(chooser) = s.chooser.as_mut()
        && let Some(at) = chooser.hits.iter().position(|hit| hit.lib_id == lib_id && hit.unit == 0)
    {
        chooser.cursor = at;
    }
    refresh_preview(s);
}

fn select_at(s: &mut State, at: usize) {
    if let Some(chooser) = s.chooser.as_mut() {
        chooser.highlight(at);
    }
    refresh_preview(s);
}

fn step(s: &mut State, by: i32) {
    if let Some(chooser) = s.chooser.as_mut() {
        let last = (chooser.hits.len() + chooser.online.rows()).saturating_sub(1) as i32;
        let heading = |at: i32| chooser.tree() && chooser.hits.get(at as usize).is_some_and(|hit| hit.lib_id.is_empty() && hit.library.is_empty());
        let mut at = (chooser.cursor as i32 + by).clamp(0, last);
        while heading(at) && (0..=last).contains(&(at + by.signum())) {
            at += by.signum();
        }
        if !heading(at) {
            chooser.highlight(at as usize);
        }
    }
    refresh_preview(s);
}

pub fn pick(s: &mut State, index: Option<usize>) {
    let Some(chooser) = s.chooser.as_mut() else { return };
    if let Some(index) = index {
        chooser.highlight(index);
    }
    if let Some(at) = super::chooser_online::selected(chooser) {
        super::chooser_online::activate(s, at);
        return;
    }
    let Some(lib_id) = chooser.hit().map(|hit| hit.lib_id.clone()) else {
        chooser.lookup.waiting = chooser.searching();
        return;
    };
    let choice = chooser.choice().cloned();
    if let Some(choice) = &choice && !chooser.placeable(choice) {
        chooser.lookup.chosen = true;
        chooser.lookup.waiting = choice.availability == Availability::Checking;
        return;
    }
    if lib_id.is_empty() && (chooser.footprints || chooser.grouped()) {
        let nickname = chooser.hit().map(|hit| hit.library.clone()).unwrap_or_default();
        if !nickname.is_empty() {
            toggle_library(s, &nickname);
        }
        return;
    }
    if chooser.footprints {
        s.tools.footprint_history.retain(|id| *id != lib_id);
        s.tools.footprint_history.insert(0, lib_id.clone());
        s.tools.footprint_history.truncate(FOOTPRINT_HISTORY);
    }
    let Some(chooser) = s.chooser.as_mut() else { return };
    if let Some(field) = chooser.for_field {
        s.chooser = None;
        if s.fields_table.is_some() {
            s.fields_table_footprint(&lib_id);
            return;
        }
        if let Some(form) = s.palette.form.as_mut() {
            form.fill(field, &lib_id);
        }
        crate::shell::palette::form::changed(s, field);
        return;
    }
    if chooser.footprints {
        let repeat = chooser.keep;
        close(s);
        tools::footprint_chosen(s, lib_id, choice, repeat);
        return;
    }
    let (power, unfold) = (chooser.power, chooser.unfold.as_ref().map(|unfold| (unfold.bus, unfold.at)));
    let block = chooser.blocks.as_ref().map(|blocks| blocks.sheet);
    let (keep, all_units) = (chooser.keep, chooser.all_units);
    let unit = chooser.hit().map(|hit| hit.unit).filter(|&unit| unit > 0);
    close(s);
    match (unfold, block) {
        (Some((bus, at)), _) => tools::start_unfold(s, bus, lib_id, at),
        (_, Some(_)) if s.ui.view == View::Board => tools::start_board_block(s, lib_id, false),
        (_, Some(sheet)) => tools::start_block(s, lib_id, sheet),
        _ => {
            s.tools.symbol_history.retain(|id| *id != lib_id);
            s.tools.symbol_history.insert(0, lib_id.clone());
            tools::start_symbol_place_chosen(s, lib_id, power, keep, all_units, unit, choice);
        }
    }
}

pub fn reveal(s: &mut State, tx: &mut rune::Tx) {
    let Some(chooser) = s.chooser.as_mut() else { return };
    if s.library_tables.is_none() && std::mem::take(&mut chooser.resume_filter) {
        tx.focus_when_shown(FILTER, false);
    }
    if chooser.revealed == Some(chooser.cursor) {
        return;
    }
    chooser.revealed = Some(chooser.cursor);
    if let Some(at) = super::chooser_online::selected(chooser) {
        tx.scroll_into_view(format!("chooser-online-{at}"));
    } else if chooser.cursor == 0 {
        tx.scroll_to_instant("chooser-list", 0.0, 0.0);
    } else {
        tx.scroll_into_view(format!("chooser-row-{}", chooser.cursor));
    }
}

pub fn flip(s: &mut State, keep: bool) {
    if let Some(chooser) = s.chooser.as_mut() {
        if keep {
            chooser.keep = !chooser.keep;
            s.tools.keep_copies = chooser.keep;
        } else {
            chooser.all_units = !chooser.all_units;
        }
    }
}

pub fn show_3d(s: &mut State, on: bool) {
    if let Some(chooser) = s.chooser.as_mut() {
        chooser.tab3d = on;
    }
    refresh_preview(s);
}
