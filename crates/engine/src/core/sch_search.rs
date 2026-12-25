// Port of KiCad 10.0.8 eeschema/widgets/search_handlers.cpp (SYMBOL_SEARCH_HANDLER, POWER_SEARCH_HANDLER, TEXT_SEARCH_HANDLER, LABEL_SEARCH_HANDLER, GROUP_SEARCH_HANDLER: Search and getResultCell) as the query schematic.search.

use crate::core::ReadScope;
use serde_json::{Value as Json, json};

use crate::kiid::Kiid;
use crate::libeval::units::{EdaDataType, EdaUnits, SCH_IU_SCALE};
use crate::library::pattern::CombinedMatcher;
use crate::properties::units::message_text_from_value;
use crate::sch::common::unescape_string;
use crate::sch::connectivity::design::Design as Resolver;
use crate::sch::field::FieldId;
use crate::sch::hierarchy::SheetPath;
use crate::sch::label::LabelKind;
use crate::sch::lib_symbol::{LibItem, LibSymbol, PowerKind};
use crate::sch::netlist::{Netlist, with_loaded};
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;

use super::args::{ArgDef, ArgKind, Args};
use super::design::{Design, DocId};
use super::queries::QueryDef;
use super::sch_cvpcb::loaded_schematic;
use super::sch_edit::Work;
use super::sch_find::{Candidate, Search, match_texts};
use super::{CommandError, Engine};

pub(super) const SEARCH: QueryDef = QueryDef {
    name: "schematic.search",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Search pane",
    description: "Returns one tab of the search pane of the schematic editor: the column names and one row for each hit on \
                  every sheet path. The tab is symbols, power, text, labels or groups. The query matches as the pane does (a \
                  substring, a wildcard pattern with * and ?, a regular expression between slashes, or a relation such as \
                  w>1mm), ignoring case; an empty query lists every item. A symbol matches by the text of any of its \
                  fields; hidden fields only with search_hidden_fields; with search_metadata also by its library link, \
                  description, keywords and the texts of its library symbol. A row has the id of the item, the sheet path \
                  and its cells, written in the units (mm, mil or in).",
    args: &[
        ArgDef::new("tab", ArgKind::Text, "Which result list: symbols, power symbols, texts, labels or groups.").values(&["symbols", "power", "text", "labels", "groups"]).default("\"symbols\""),
        ArgDef::new("query", ArgKind::Text, "Substring, * and ? pattern, /regular expression/ or relation such as w>1mm, ignoring case. Omitted or empty: every item."),
        ArgDef::new("units", ArgKind::Text, "The units of the coordinates.").values(&["mm", "mil", "in"]).default("\"mm\""),
        ArgDef::new("search_hidden_fields", ArgKind::Bool, "Also match text in hidden symbol fields. Omitted: false."),
        ArgDef::new("search_metadata", ArgKind::Bool, "Also search the library link, description, keywords and library symbol texts. Omitted: false."),
    ],
    run: search,
};

struct Pane<'a> {
    matcher: Option<CombinedMatcher>,
    units: EdaUnits,
    all_fields: bool,
    metadata: bool,
    design: &'a Design,
    resolver: Resolver<'a>,
}

#[derive(Clone, Copy)]
struct Placed<'a> {
    screen: usize,
    sheet: usize,
    entry: &'a SheetPath,
}

impl Pane<'_> {
    fn matches(&self, text: &str) -> bool {
        match &self.matcher {
            None => true,
            Some(matcher) => matcher.find(&text.to_uppercase()).is_some(),
        }
    }

    fn coordinate(&self, value: i32) -> String {
        message_text_from_value(&SCH_IU_SCALE, self.units, f64::from(value), true, EdaDataType::Distance)
    }

    fn at(&self, at: crate::geom::V2) -> [String; 2] {
        [self.coordinate(at.x), self.coordinate(at.y)]
    }

    fn places(&self) -> Vec<Placed<'_>> {
        let schematic = self.design.schematic();
        (0..schematic.screens.len())
            .flat_map(|screen| schematic.hierarchy.iter().enumerate().filter(move |(_, entry)| entry.screen == screen).map(move |(sheet, entry)| Placed { screen, sheet, entry }))
            .collect()
    }

    fn items(&self, place: &Placed) -> &[SchItem] {
        &self.design.screen(DocId::Screen(place.screen)).items
    }

    fn shown(&self, text: &str, place: &Placed) -> String {
        self.resolver.field_shown_text(&unescape_string(text), place.sheet)
    }

    fn row(&self, id: Kiid, place: &Placed, cells: Vec<String>) -> Json {
        json!({ "id": id, "sheet": place.entry.path.as_string(), "cells": cells })
    }

    fn has_symbol_overrides(&self) -> bool {
        self.design.schematic().screens.iter().flat_map(|screen| &screen.screen.items).any(|item| {
            matches!(item, SchItem::RuleArea(area) if area.excluded_from_sim || area.excluded_from_bom || area.excluded_from_board || area.dnp)
        })
    }

    fn metadata_matches(&self, symbol: &Symbol, lib: Option<&LibSymbol>, place: &Placed) -> bool {
        if self.matches(&symbol.sch_symbol_library_name()) {
            return true;
        }
        let Some(lib) = lib else { return false };
        let description = lib.fields.iter().find(|field| field.id == FieldId::Description).map_or(String::new(), |field| self.resolver.lib_text_shown(lib, &field.text.text, place.sheet));
        self.matches(&description)
            || self.matches(&self.resolver.lib_text_shown(lib, &lib.keywords, place.sheet))
            || lib.items.iter().any(|item| match item {
                LibItem::Text(text) => self.matches(&text.text.text),
                LibItem::TextBox(text_box) => self.matches(&text_box.text.text),
                _ => false,
            })
    }

    fn symbol_matches(&self, place: &Placed, symbol: &Symbol, lib: Option<&LibSymbol>) -> bool {
        if self.matcher.is_none() {
            return true;
        }
        let search = Search::for_pane(self.all_fields);
        let items = self.items(place);
        symbol.fields.iter().enumerate().any(|(index, field)| {
            if !field.text.visible && !self.all_fields {
                return false;
            }
            if field.id == FieldId::Reference && self.metadata && self.metadata_matches(symbol, lib, place) {
                return true;
            }
            let candidate = Candidate::Field { owner: symbol.uuid, index };
            match_texts(self.design, DocId::Screen(place.screen), items, &candidate, &place.entry.path, &search).iter().any(|text| self.matches(text))
        })
    }

    fn symbols_of(&self, power: bool) -> Vec<(Placed<'_>, usize, &Symbol)> {
        let mut hits = Vec::new();
        for place in self.places() {
            let screen = self.design.screen(DocId::Screen(place.screen));
            for (index, item) in screen.items.iter().enumerate() {
                let SchItem::Symbol(symbol) = item else { continue };
                let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name());
                if lib.is_some_and(|lib| lib.power != PowerKind::Normal) != power {
                    continue;
                }
                if self.symbol_matches(&place, symbol, lib) {
                    hits.push((place, index, symbol));
                }
            }
        }
        hits
    }

    fn field_text(&self, place: &Placed, symbol: &Symbol, id: FieldId) -> String {
        symbol.fields.iter().find(|field| field.id == id).map_or(String::new(), |field| self.resolver.symbol_field_text(place.screen, symbol, field, place.sheet))
    }
}

fn mark(on: bool) -> String {
    if on { "X" } else { " " }.to_string()
}

fn symbols(pane: &Pane, netlist: Option<&Netlist>) -> (Vec<&'static str>, Vec<Json>) {
    let variant = pane.design.schematic().variants.get_current_variant();
    let rows = pane
        .symbols_of(false)
        .into_iter()
        .map(|(place, index, symbol)| {
            let lib = pane.design.screen(DocId::Screen(place.screen)).lib_symbols.get(&symbol.sch_symbol_library_name());
            let description = lib.and_then(|lib| lib.fields.iter().find(|field| field.id == FieldId::Description).map(|field| pane.resolver.lib_text_shown(lib, &field.text.text, place.sheet)));
            let dnp_of_variant = if variant.is_empty() { symbol.dnp } else { symbol.instance(&place.entry.path).and_then(|instance| instance.variants.get(variant)).map_or(symbol.dnp, |found| found.dnp) };
            let (sim, bom, board, dnp) = if let Some(netlist) = netlist {
                let SchItem::Symbol(owner) = &netlist.loaded.schematic.screens[place.screen].screen.items[index] else { unreachable!("a hit is a symbol") };
                let at = (place.screen, index, owner);
                (
                    netlist.resolve_excluded_from_sim(place.screen, owner, place.sheet),
                    netlist.resolve_excluded_from_bom(at, place.sheet),
                    netlist.resolve_excluded_from_board(at, place.sheet),
                    dnp_of_variant || netlist.rule_area_flag(at, place.sheet, |area| area.dnp),
                )
            } else {
                (symbol.excluded_from_sim, symbol.excluded_from_bom, symbol.excluded_from_board, dnp_of_variant)
            };
            let [x, y] = pane.at(symbol.position);
            let cells = vec![
                pane.resolver.symbol_ref(place.screen, symbol, place.sheet, true),
                pane.field_text(&place, symbol, FieldId::Value),
                pane.field_text(&place, symbol, FieldId::Footprint),
                place.entry.page_number.clone(),
                x,
                y,
                mark(sim),
                mark(bom),
                mark(board),
                mark(symbol.excluded_from_pos_files),
                mark(dnp),
                symbol.lib_id.format(),
                description.unwrap_or_default(),
            ];
            pane.row(symbol.uuid, &place, cells)
        })
        .collect();
    (vec!["Reference", "Value", "Footprint", "Page", "X", "Y", "Excl. Sim", "Excl. BOM", "Excl. Board", "Excl. Pos Files", "DNP", "Library Link", "Library Description"], rows)
}

fn powers(pane: &Pane) -> (Vec<&'static str>, Vec<Json>) {
    let rows = pane
        .symbols_of(true)
        .into_iter()
        .map(|(place, _, symbol)| {
            let [x, y] = pane.at(symbol.position);
            let cells = vec![pane.resolver.symbol_ref(place.screen, symbol, place.sheet, true), pane.field_text(&place, symbol, FieldId::Value), place.entry.page_number.clone(), x, y];
            pane.row(symbol.uuid, &place, cells)
        })
        .collect();
    (vec!["Reference", "Value", "Page", "X", "Y"], rows)
}

fn texts(pane: &Pane) -> (Vec<&'static str>, Vec<Json>) {
    let mut rows = Vec::new();
    for place in pane.places() {
        for item in pane.items(&place) {
            let (kind, text, at) = match item {
                SchItem::Text(text) => ("Text", &text.text.text, text.text.pos),
                SchItem::TextBox(text_box) => ("Text Box", &text_box.text.text, text_box.start),
                _ => continue,
            };
            if pane.matches(text) {
                let [x, y] = pane.at(at);
                rows.push(pane.row(item.uuid(), &place, vec![kind.to_string(), pane.shown(text, &place), place.entry.page_number.clone(), x, y]));
            }
        }
    }
    (vec!["Type", "Text", "Page", "X", "Y"], rows)
}

fn labels(pane: &Pane) -> (Vec<&'static str>, Vec<Json>) {
    let mut rows = Vec::new();
    for place in pane.places() {
        for item in pane.items(&place) {
            let SchItem::Label(label) = item else { continue };
            if pane.matches(&unescape_string(&label.text.text)) {
                let kind = match label.kind {
                    LabelKind::Local => "Local",
                    LabelKind::Global => "Global",
                    LabelKind::Hierarchical => "Hierarchical",
                    LabelKind::Directive => "Directive",
                };
                let [x, y] = pane.at(label.text.pos);
                rows.push(pane.row(item.uuid(), &place, vec![kind.to_string(), pane.shown(&label.text.text, &place), place.entry.page_number.clone(), x, y]));
            }
        }
    }
    (vec!["Type", "Name", "Page", "X", "Y"], rows)
}

fn groups(pane: &Pane) -> (Vec<&'static str>, Vec<Json>) {
    let mut rows = Vec::new();
    for place in pane.places() {
        let work = Work::on_sheet(pane.design, place.sheet);
        for item in pane.items(&place) {
            let SchItem::Group(group) = item else { continue };
            if pane.matches(&unescape_string(&group.name)) {
                let [x, y] = pane.at(work.bbox(item).centre());
                rows.push(pane.row(group.uuid, &place, vec![unescape_string(&group.name), place.entry.page_number.clone(), x, y]));
            }
        }
    }
    (vec!["Name", "Page", "X", "Y"], rows)
}

pub(super) fn units_of(args: &Args) -> EdaUnits {
    match args.opt_text("units").unwrap_or("mm") {
        "mil" => EdaUnits::Mils,
        "in" => EdaUnits::Inch,
        _ => EdaUnits::Mm,
    }
}

fn search(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let design = engine.design();
    if design.schematic.is_none() {
        return Err(CommandError::Refused("the design has no schematic".to_string()));
    }
    let query = args.opt_text("query").unwrap_or_default();
    let units = units_of(args);
    let pane = Pane {
        matcher: (!query.is_empty()).then(|| CombinedMatcher::new(&query.to_uppercase())),
        units,
        all_fields: args.opt_bool("search_hidden_fields").unwrap_or(false),
        metadata: args.opt_bool("search_metadata").unwrap_or(false),
        design,
        resolver: Resolver::new(design.schematic(), Vec::new(), design.text_vars.clone()),
    };
    let (columns, rows) = match args.opt_text("tab").unwrap_or("symbols") {
        "power" => powers(&pane),
        "text" => texts(&pane),
        "labels" => labels(&pane),
        "groups" => groups(&pane),
        _ if !pane.has_symbol_overrides() => symbols(&pane, None),
        _ => {
            let loaded = loaded_schematic(design, engine.project.as_ref())?;
            with_loaded(&loaded, |netlist| Ok(symbols(&pane, Some(netlist)))).map_err(CommandError::from)?
        }
    };
    Ok(json!({ "columns": columns, "rows": rows }))
}

#[cfg(test)]
mod tests;
