// Port of KiCad 10.0.8 pcbnew/widgets/search_handlers.cpp (FOOTPRINT_SEARCH_HANDLER, ZONE_SEARCH_HANDLER, NETS_SEARCH_HANDLER, TEXT_SEARCH_HANDLER, GROUP_SEARCH_HANDLER, RATSNEST_SEARCH_HANDLER, DRILL_SEARCH_HANDLER: Search and getResultCell) as the query board.search.

use crate::core::ReadScope;
use std::collections::BTreeSet;

use serde_json::{Value as Json, json};

use crate::font::strings::unescape_string;
use crate::libeval::units::{EdaDataType, EdaUnits, PCB_IU_SCALE};
use crate::library::pattern::CombinedMatcher;
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::net_settings::NetSettings;
use crate::pcb::text::{Field, FieldId};
use crate::pcb::zone::Zone;
use crate::properties::units::message_text_from_value;
use crate::geom::V2;

use super::sch_search::units_of;
use super::args::{ArgDef, ArgKind, Args};
use super::pcb_select;
use crate::pcb::export::board_statistics_report::{DrillLineItem, collect_drill_rows};
use crate::pcb::layer::{PcbLayerId, UNDEFINED_LAYER};
use crate::pcb::padstack::DrillShape;
use crate::kiid::Kiid;
use super::queries::QueryDef;
use super::{CommandError, Engine};

pub(super) const SEARCH: QueryDef = QueryDef {
    name: "board.search",
    effects: &[],
    scope: ReadScope::Board,
    title: "Search pane",
    description: "Searches one kind of board item and returns the column names and one row for each hit. The \
                  tab is footprints, zones, nets, text, groups, ratsnest (the nets with unrouted connections) or drills (one row for each kind of hole, with its count). The query matches as the pane does (a substring, a wildcard \
                  pattern with * and ?, a regular expression between slashes, or a relation such as w>1mm), ignoring \
                  case; an empty query lists every item. A footprint matches by the text of any of its fields; hidden \
                  fields only with search_hidden_fields; with search_metadata also by its library link, description and \
                  keywords. A row has the id of the item (net: the net code) and its cells, written in the units \
                  (mm, mil or in).",
    args: &[
        ArgDef::new("tab", ArgKind::Text, "Which kind of result to list: footprints, zones, nets, text, groups, ratsnest (nets with unrouted connections) or drills (one row for each kind of hole).").values(&["footprints", "zones", "nets", "text", "groups", "ratsnest", "drills"]).default("\"footprints\""),
        ArgDef::new("query", ArgKind::Text, "Text to match, case ignored: a substring, a wildcard with * and ?, a /regular expression/ or a relation such as w>1mm. Omit, or give empty text, to list every item."),
        ArgDef::new("units", ArgKind::Text, "The units of the coordinates and areas.").values(&["mm", "mil", "in"]).default("\"mm\""),
        ArgDef::new("origin", ArgKind::Point, "Origin [x, y] in nanometres that the X and Y columns are measured from. Omit for [0, 0]."),
        ArgDef::new("invert_x", ArgKind::Bool, "Count X to the left. Omit for false."),
        ArgDef::new("invert_y", ArgKind::Bool, "Count Y upwards. Omit for false."),
        ArgDef::new("search_hidden_fields", ArgKind::Bool, "Also search hidden footprint fields. Omit for false."),
        ArgDef::new("search_metadata", ArgKind::Bool, "Also search the library link, description and keywords of footprints. Omit for false."),
    ],
    run: search,
};

struct Pane<'a> {
    matcher: Option<CombinedMatcher>,
    query: String,
    origin: V2,
    invert: (bool, bool),
    units: EdaUnits,
    board: &'a Board,
}

impl Pane<'_> {
    fn matches(&self, text: &str) -> bool {
        match &self.matcher {
            None => true,
            Some(matcher) => matcher.find(&text.to_uppercase()).is_some(),
        }
    }

    fn coordinate(&self, value: i32) -> String {
        message_text_from_value(&PCB_IU_SCALE, self.units, f64::from(value), true, EdaDataType::Distance)
    }

    fn at(&self, at: V2) -> [String; 2] {
        let shown = |value: i32, origin: i32, invert: bool| {
            let shifted = value - origin;
            self.coordinate(if invert { -shifted } else { shifted })
        };
        [shown(at.x, self.origin.x, self.invert.0), shown(at.y, self.origin.y, self.invert.1)]
    }

    fn field_matches(&self, field: &Field, all_fields: bool) -> bool {
        (field.text.base.visible || all_fields) && self.matches(&unescape_string(&field.text.base.text))
    }
}

fn row(id: String, cells: Vec<String>) -> Json {
    json!({ "id": id, "cells": cells })
}

fn footprints(pane: &Pane, all_fields: bool, metadata: bool) -> (Vec<&'static str>, Vec<Json>) {
    let rows = pane
        .board
        .footprints
        .iter()
        .filter(|footprint| {
            pane.matcher.is_none()
                || (metadata && [footprint.fpid.format(), footprint.lib_description.clone(), footprint.keywords.clone()].iter().any(|text| pane.matches(text)))
                || footprint.fields.iter().any(|field| pane.field_matches(field, all_fields))
        })
        .map(|footprint| {
            let [x, y] = pane.at(footprint.pos);
            let value = footprint.fields.iter().find(|field| field.id == FieldId::Value).map_or(String::new(), |field| unescape_string(&field.text.base.text));
            row(
                footprint.uuid.to_string(),
                vec![footprint.reference().to_string(), value, pane.board.layer_name(footprint.layer), x, y, footprint.fpid.format(), footprint.lib_description.clone()],
            )
        })
        .collect();
    (vec!["Reference", "Value", "Layer", "X", "Y", "Library Link", "Library Description"], rows)
}

fn zone_layers(pane: &Pane, zone: &Zone) -> String {
    zone.layers.ui_order().into_iter().filter(|layer| pane.board.is_layer_enabled(*layer)).map(|layer| pane.board.layer_name(layer)).collect::<Vec<_>>().join(",")
}

fn zone_area(zone: &Zone) -> f64 {
    if zone.is_rule_area {
        return crate::pcb::drc::geometry::zone_outline_poly_set(zone).area();
    }
    zone.layers.seq().into_iter().map(|layer| zone.fill_poly_set(layer).area()).sum()
}

fn zones(pane: &Pane) -> (Vec<&'static str>, Vec<Json>) {
    let rows = pane
        .board
        .zones
        .iter()
        .filter(|zone| pane.matches(&zone.name))
        .map(|zone| {
            let at = zone.outline.first().and_then(|chain| chain.points.first().copied()).unwrap_or_default();
            let [x, y] = pane.at(at);
            let area = message_text_from_value(&PCB_IU_SCALE, pane.units, zone_area(zone), true, EdaDataType::Area);
            let net = unescape_string(pane.board.net_name(zone.net));
            row(zone.uuid.to_string(), vec![zone.name.clone(), net, zone_layers(pane, zone), zone.priority.to_string(), x, y, area])
        })
        .collect();
    (vec!["Name", "Net", "Layer", "Priority", "X", "Y", "Area"], rows)
}

fn nets(pane: &Pane, engine: &Engine, only: Option<&BTreeSet<i32>>) -> (Vec<&'static str>, Vec<Json>) {
    let project = engine.project.as_ref().map(|project| &project.file);
    let settings = NetSettings::load(project, &pane.board.legacy);
    let rows = (0..pane.board.net_count() as i32)
        .filter(|code| pane.matcher.is_none() || pane.matches(pane.board.net_name(*code)))
        .filter(|code| only.is_none_or(|only| only.contains(code)))
        .map(|code| {
            let name = pane.board.net_name(code);
            let cells = if code == 0 { vec!["No Net".to_string(), String::new()] } else { vec![unescape_string(name), settings.effective_net_class(name).name().to_string()] };
            row(code.to_string(), cells)
        })
        .collect();
    (vec!["Name", "Class"], rows)
}

fn ratsnest(pane: &Pane, engine: &Engine) -> (Vec<&'static str>, Vec<Json>) {
    let with_edges: BTreeSet<i32> = engine.design().connectivity().map(|data| data.unconnected_edges().iter().map(|edge| edge.net).collect()).unwrap_or_default();
    nets(pane, engine, Some(&with_edges))
}

fn groups(pane: &Pane, engine: &Engine) -> (Vec<&'static str>, Vec<Json>) {
    let design = engine.design();
    let lookup = |member: Kiid| design.board_items().find(|(_, item)| item.uuid() == member).map(|(_, item)| item);
    let rows = pane
        .board
        .groups
        .iter()
        .filter(|group| pane.matches(&unescape_string(&group.name)))
        .map(|group| {
            let centre = pcb_select::group_bbox(pane.board, &lookup, &group.members).map(|bbox| bbox.centre()).unwrap_or_default();
            let [x, y] = pane.at(centre);
            row(group.uuid.to_string(), vec!["Group".to_string(), unescape_string(&group.name), x, y])
        })
        .collect();
    (vec!["Type", "Name", "X", "Y"], rows)
}

fn drill_cells(pane: &Pane, item: &DrillLineItem) -> Vec<String> {
    let layer = |layer: PcbLayerId| if layer == UNDEFINED_LAYER { "N/A".to_string() } else { pane.board.layer_name(layer) };
    vec![
        item.qty.to_string(),
        if item.shape == DrillShape::Circle { "Round" } else { "Slot" }.to_string(),
        pane.coordinate(item.x_size),
        pane.coordinate(item.y_size),
        if item.is_plated { "PTH" } else { "NPTH" }.to_string(),
        if item.is_pad { "Pad" } else { "Via" }.to_string(),
        layer(item.start_layer),
        layer(item.stop_layer),
    ]
}

fn drill_keys(item: &DrillLineItem) -> [i64; 8] {
    let shape = match item.shape {
        DrillShape::Undefined => 0,
        DrillShape::Circle => 1,
        DrillShape::Oblong => 2,
    };
    [i64::from(item.qty), shape, i64::from(item.x_size), i64::from(item.y_size), i64::from(item.is_plated), i64::from(item.is_pad), i64::from(item.start_layer.0), i64::from(item.stop_layer.0)]
}

fn drills(pane: &Pane) -> (Vec<&'static str>, Vec<Json>) {
    let mut collected = collect_drill_rows(pane.board);
    collected.sort_by(|(a, _), (b, _)| b.qty.cmp(&a.qty));
    let query = pane.query.to_lowercase();
    let rows = collected
        .iter()
        .filter(|(item, _)| query.is_empty() || drill_cells(pane, item).iter().any(|cell| cell.to_lowercase().contains(&query)))
        .map(|(item, members)| json!({ "id": members[0].to_string(), "members": members.iter().map(ToString::to_string).collect::<Vec<_>>(), "cells": drill_cells(pane, item), "keys": drill_keys(item) }))
        .collect();
    (vec!["Count", "Shape", "X Size", "Y Size", "Plated", "Via/Pad", "Start Layer", "Stop Layer"], rows)
}

fn texts(pane: &Pane) -> (Vec<&'static str>, Vec<Json>) {
    let rows = pane
        .board
        .drawings
        .iter()
        .filter_map(|drawing| {
            let (kind, text, layer, at, id) = match drawing {
                Drawing::Text(text) => ("Text", &text.base.text, text.layer, text.base.pos, text.uuid),
                Drawing::TextBox(text_box) => ("Textbox", &text_box.text.text, text_box.layer, super::pcb_item::shape_position(&text_box.shape)?, text_box.uuid),
                Drawing::Dimension(dimension) => ("Dimension", &dimension.text.base.text, dimension.text.layer, dimension.start, dimension.text.uuid),
                _ => return None,
            };
            let shown = unescape_string(text);
            pane.matches(&shown).then(|| {
                let [x, y] = pane.at(at);
                row(id.to_string(), vec![kind.to_string(), shown, pane.board.layer_name(layer), x, y])
            })
        })
        .collect();
    (vec!["Type", "Text", "Layer", "X", "Y"], rows)
}

fn search(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let design = engine.design();
    design.open_board()?;
    let query = args.opt_text("query").unwrap_or_default();
    let units = units_of(args);
    let origin = args.opt_v2("origin").unwrap_or(V2::ZERO);
    let pane = Pane { query: query.to_string(), origin, invert: (args.opt_bool("invert_x").unwrap_or(false), args.opt_bool("invert_y").unwrap_or(false)), matcher: (!query.is_empty()).then(|| CombinedMatcher::new(&query.to_uppercase())), units, board: design.pcb() };
    let (hidden, metadata) = (args.opt_bool("search_hidden_fields").unwrap_or(false), args.opt_bool("search_metadata").unwrap_or(false));
    let (columns, rows) = match args.opt_text("tab").unwrap_or("footprints") {
        "zones" => zones(&pane),
        "nets" => nets(&pane, engine, None),
        "ratsnest" => ratsnest(&pane, engine),
        "groups" => groups(&pane, engine),
        "drills" => drills(&pane),
        "text" => texts(&pane),
        _ => footprints(&pane, hidden, metadata),
    };
    Ok(json!({ "columns": columns, "rows": rows }))
}
