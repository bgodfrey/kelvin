use std::collections::{HashMap, HashSet};

use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Value, json};

use crate::core::Engine;
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_bbox::zone_bbox;
use crate::pcb::drc::describe::track_length;
use crate::pcb::expr::item::ItemId;
use crate::pcb::footprint::Footprint;
use crate::pcb::footprint_courtyard::courtyard;
use crate::pcb::item_bbox::{pad_bbox, track_bbox};
use crate::pcb::layer::{B_CRTYD, B_CU, F_CRTYD, F_CU, PcbLayerId};
use crate::pcb::track::BoardTrack;

use super::error::{AxError, Fault};
use super::geometry::{point_box_distance, track_box_distance};
use super::names::{Names, id_of, layer, natural, pad_label, shown_net};
use super::{Hint, mm, nm};

mod holes;
mod shapes;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Part,
    Symbol,
    Power,
    Pad,
    Net,
    Track,
    Via,
    Hole,
    #[serde(alias = "rule_area", alias = "keepout")]
    Zone,
    #[serde(alias = "graphic")]
    Shape,
    Pin,
    Label,
    Sheet,
    Field,
    Text,
    Wire,
}

impl Kind {
    pub fn plural(self) -> &'static str {
        match self {
            Kind::Part => "parts",
            Kind::Symbol => "symbols",
            Kind::Power => "powers",
            Kind::Pad => "pads",
            Kind::Net => "nets",
            Kind::Track => "tracks",
            Kind::Via => "vias",
            Kind::Hole => "holes",
            Kind::Zone => "zones",
            Kind::Shape => "shapes",
            Kind::Pin => "pins",
            Kind::Label => "labels",
            Kind::Sheet => "sheets",
            Kind::Field => "fields",
            Kind::Text => "texts",
            Kind::Wire => "wires",
        }
    }

    pub fn singular(self) -> &'static str {
        self.plural().trim_end_matches('s')
    }

    pub fn fields(self) -> (&'static [&'static str], &'static [&'static str]) {
        match self {
            Kind::Part => (&["ref", "value", "x", "y", "side"], &["footprint", "angle", "rot", "pads", "dnp", "id", "x1", "y1", "x2", "y2", "sheet_path", "models", "courtyard", "locked"]),
            Kind::Power => (&["ref", "value", "sheet", "x", "y", "id"], &["lib", "unit", "dnp", "footprint"]),
            Kind::Symbol => (&["ref", "value", "sheet", "x", "y"], &["lib", "unit", "dnp", "id", "footprint"]),
            Kind::Pad => (&["pad", "net", "x", "y"], &["ref", "side", "type", "layers", "id", "w", "h", "shape", "drill"]),
            Kind::Net => (&["net", "pads", "unrouted"], &["class", "tracks", "vias", "length"]),
            Kind::Track => (&["id", "net", "layer", "width", "x1", "y1", "x2", "y2", "xm", "ym"], &["length"]),
            Kind::Via => (&["id", "net", "x", "y", "size", "drill"], &["layers"]),
            Kind::Hole => (
                &["id", "type", "pad", "net", "x", "y", "drill", "shape"],
                &["source", "ref", "plated", "side", "length", "slot", "from", "to", "layers", "copper_at", "part_id", "footprint", "filled", "capped", "backdrill", "post_machining"],
            ),
            Kind::Zone => (&["id", "net", "layers", "priority"], &["name", "keepout", "teardrop", "x1", "y1", "x2", "y2"]),
            Kind::Shape => (&["id", "layer", "shape", "width", "loose", "gap"], &["x1", "y1", "x2", "y2", "points", "points_more", "closed", "filled", "name", "ends"]),
            Kind::Pin => (&["pin", "name", "net", "type"], &["x", "y", "sheet", "id", "unit", "ref", "number"]),
            Kind::Label => (&["text", "scope", "sheet"], &["x", "y", "net", "id"]),
            Kind::Sheet => (&["sheet", "page", "file", "parts", "labels"], &["id"]),
            Kind::Field => (&["on", "ref", "field", "text", "sheet", "shown"], &["x", "y", "id", "layer"]),
            Kind::Text => (&["id", "text", "layer", "x", "y"], &["shown"]),
            Kind::Wire => (&["id", "sheet", "x1", "y1", "x2", "y2"], &["net", "length"]),
        }
    }

    fn filters(self) -> &'static [&'static str] {
        match self {
            Kind::Part | Kind::Pad | Kind::Hole => &["ref", "value", "net", "layer", "near", "box"],
            Kind::Net | Kind::Track | Kind::Via => &["ref", "net", "layer", "near", "box"],
            Kind::Zone => &["net", "layer", "near", "box"],
            Kind::Shape => &["layer", "near", "box"],
            Kind::Symbol | Kind::Power => &["ref", "value", "near", "box"],
            Kind::Pin => &["ref", "net", "name", "near", "box"],
            Kind::Label | Kind::Wire => &["net", "near", "box"],
            Kind::Sheet => &[],
            Kind::Field => &["ref", "text", "field"],
            Kind::Text => &["text", "layer"],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Place {
    Name(String),
    Point([f64; 2]),
}

impl Place {
    pub fn json(&self) -> Value {
        match self {
            Place::Name(name) => Value::from(name.as_str()),
            Place::Point(point) => json!(point),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    #[serde(default, deserialize_with = "kind_or_guidance", skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<Place>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    #[serde(default, rename = "box", skip_serializing_if = "Option::is_none")]
    pub area: Option<[f64; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<usize>,
}

fn kind_or_guidance<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Kind>, D::Error> {
    let Some(value) = Option::<Value>::deserialize(deserializer)? else { return Ok(None) };
    if matches!(value.as_str(), Some("ratsnest" | "ratsnests")) {
        return Err(serde::de::Error::custom("ratsnest is not a kind of row; the open connections of a net come from the board.ratsnest query, kelvin.board.opens({net: \"GND\"}) in code mode, which lists each open connection with both ends"));
    }
    Kind::deserialize(value).map(Some).map_err(serde::de::Error::custom)
}

pub const DEFAULT_LIMIT: usize = 50;
pub const DEFAULT_RADIUS_MM: f64 = 5.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Text(String),
    Number(f64),
    Count(usize),
    Flag(bool),
    Numbers(Vec<f64>),
    Empty,
}

impl Serialize for Cell {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Cell::Text(text) => serializer.serialize_str(text),
            Cell::Number(number) => serializer.serialize_f64(*number),
            Cell::Count(count) => serializer.serialize_u64(*count as u64),
            Cell::Flag(flag) => serializer.serialize_bool(*flag),
            Cell::Numbers(numbers) => {
                let mut seq = serializer.serialize_seq(Some(numbers.len()))?;
                for number in numbers {
                    seq.serialize_element(number)?;
                }
                seq.end()
            }
            Cell::Empty => serializer.serialize_none(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row(pub Vec<(&'static str, Cell)>);

impl Row {
    pub fn text(&self, field: &str) -> Option<&str> {
        text_of(&self.0, field)
    }
}

impl Serialize for Row {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (key, value) in &self.0 {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub kind: Kind,
    pub matches: usize,
    pub next_from: Option<usize>,
    pub rows: Vec<Row>,
    pub next: Vec<Hint>,
}

impl Serialize for Found {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("kind", &self.kind)?;
        map.serialize_entry("matches", &self.matches)?;
        if self.rows.len() < self.matches {
            map.serialize_entry("showing", &format!("{} of {}", self.rows.len(), self.matches))?;
        }
        if let Some(next_from) = self.next_from {
            map.serialize_entry("next_from", &next_from)?;
        }
        map.serialize_entry(self.kind.plural(), &self.rows)?;
        map.end()
    }
}

pub(super) struct Candidate {
    pub(super) distance: Option<i64>,
    pub(super) uuid: Kiid,
    pub(super) part: Option<usize>,
    pub(super) net: Option<i32>,
    pub(super) row: Vec<(&'static str, Cell)>,
}

pub(super) struct Target {
    pub(super) boxes: Vec<Box2I>,
    pub(super) own_part: Option<usize>,
    pub(super) own_net: Option<i32>,
    pub(super) own_items: HashSet<Kiid>,
}

impl Target {
    pub fn hull(&self) -> Box2I {
        let mut hull = self.boxes[0];
        for bbox in &self.boxes[1..] {
            hull.merge(bbox);
        }
        hull
    }

    fn distance(&self, measure: impl Fn(&Box2I) -> i64) -> i64 {
        self.boxes.iter().map(measure).min().unwrap_or(i64::MAX)
    }

    fn owns(&self, candidate: &Candidate) -> bool {
        self.own_items.contains(&candidate.uuid) || (self.own_part.is_some() && candidate.part == self.own_part) || (self.own_net.is_some() && candidate.net == self.own_net)
    }
}

pub(super) struct Filter<'a> {
    pub(super) reference: Option<Glob<'a>>,
    pub(super) value: Option<Glob<'a>>,
    pub(super) net: Option<Glob<'a>>,
    pub(super) layer: Option<PcbLayerId>,
    pub(super) area: Option<Box2I>,
    pub(super) near: Option<(Target, i64)>,
}

impl Filter<'_> {
    pub(super) fn keep(&self, bbox: &Box2I, distance: impl Fn(&Box2I) -> i64) -> Option<Option<i64>> {
        if self.area.is_some_and(|area| !area.intersects(bbox)) {
            return None;
        }
        match &self.near {
            Some((target, radius)) => {
                let distance = target.distance(distance);
                (distance <= *radius).then_some(Some(distance))
            }
            None => Some(None),
        }
    }

    pub(super) fn keeps_area(&self, distance_to: impl Fn(&Box2I) -> i64) -> bool {
        self.area.is_none_or(|area| distance_to(&area) == 0)
    }
}

pub fn target(engine: &Engine, board: &Board, names: &Names, place: &Place) -> Result<Target, AxError> {
    let max_error = board.design.max_error;
    let one = |bbox: Box2I| Target { boxes: vec![bbox], own_part: None, own_net: None, own_items: HashSet::new() };
    let dotted;
    let name = match place {
        Place::Point([x, y]) => return Ok(one(Box2I::by_corners(V2::new(nm(*x), nm(*y)), V2::new(nm(*x), nm(*y))))),
        Place::Name(name) => {
            dotted = names.dotted(name);
            &*dotted
        }
    };
    if names.is_part(name) {
        let index = names.part(name)? as usize;
        return Ok(Target { own_part: Some(index), ..one(names.part_boxes(board)[index]) });
    }
    if let Some(uuid) = super::handles::lookup(engine, name)?.or_else(|| id_of(name)) {
        let item = engine.board_item(&uuid).ok_or_else(|| AxError::new(Fault::NotFound, Some(name), "no item of the board has this id", "find with fields [id] lists ids"))?;
        let bbox = match item {
            ItemId::Zone(index) => Some(zone_bbox(&board.zones[index as usize])),
            item => names.item_box(board, item),
        };
        let bbox = bbox.ok_or_else(|| AxError::argument("near", "the item has no place on the board", "pass a part, pad, net, track, via or zone"))?;
        return Ok(Target { own_items: HashSet::from([uuid]), ..one(bbox) });
    }
    if names.is_net(name) {
        let code = names.net(name)?;
        let mut boxes: Vec<Box2I> = board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.net == code).map(|pad| pad_bbox(pad, max_error)).collect();
        boxes.extend(board.tracks.iter().filter(|track| net_of(track) == code).map(|track| track_bbox(board, track)));
        if boxes.is_empty() {
            return Err(AxError::new(Fault::NotFound, Some(name), "the net has no pad and no track", "its summary shows what the net holds").then(Hint::new("summary", "what the net holds").arg("of", name)));
        }
        return Ok(Target { boxes, own_part: None, own_net: Some(code), own_items: HashSet::new() });
    }
    if name.contains('.') && name.rsplit_once('.').is_some_and(|(reference, _)| names.is_part(reference)) {
        let (footprint, pads) = names.pads(board, name)?;
        let footprint = &board.footprints[footprint as usize];
        let boxes = pads.iter().map(|&pad| pad_bbox(&footprint.pads[pad as usize], max_error)).collect();
        return Ok(Target { boxes, own_part: None, own_net: None, own_items: pads.iter().map(|&pad| footprint.pads[pad as usize].uuid).collect() });
    }
    Err(names.unknown(name))
}

pub fn net_box(board: &Board, names: &Names, net: &str) -> Result<Box2I, AxError> {
    let code = names.net(net)?;
    let mut bbox: Option<Box2I> = None;
    let mut grow = |item: Box2I| match bbox.as_mut() {
        Some(bbox) => {
            bbox.merge(&item);
        }
        None => bbox = Some(item),
    };
    for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.net == code) {
        grow(pad_bbox(pad, board.design.max_error));
    }
    for track in board.tracks.iter().filter(|track| net_of(track) == code) {
        grow(track_bbox(board, track));
    }
    bbox.ok_or_else(|| AxError::new(Fault::NotFound, Some(net), "the net has no pad and no track", "its summary shows what the net holds").then(Hint::new("summary", "what the net holds").arg("of", net)))
}

pub fn find(engine: &Engine, names: &Names, query: &Query) -> Result<Found, AxError> {
    let kind = query.kind.unwrap_or_default();
    let (defaults, extras) = kind.fields();
    let fields: Vec<&str> = query
        .fields
        .iter()
        .flat_map(|field| match field.as_str() {
            "*" => defaults.iter().chain(extras).copied().filter(|name| !matches!(*name, "angle" | "courtyard")).collect(),
            "at" => vec!["x", "y"],
            field => vec![field],
        })
        .collect();
    let unknown: Vec<_> = fields.iter().copied().filter(|field| !defaults.contains(field) && !extras.contains(field) && *field != "dist").collect();
    if !unknown.is_empty() {
        let all: Vec<&str> = defaults.iter().chain(extras).copied().collect();
        let problem = match unknown.as_slice() {
            [field] => format!("{field:?} is not a field of a {} row", kind.singular()),
            _ => format!("{unknown:?} are not fields of a {} row", kind.singular()),
        };
        return Err(AxError::argument("fields", problem, format!("the fields are {}", all.join(", "))));
    }
    if query.limit == Some(0) {
        return Err(AxError::argument("limit", "the limit is 1 or more", format!("leave it out for {DEFAULT_LIMIT}")));
    }
    let limit = query.limit.unwrap_or(if kind == Kind::Sheet { 40 } else { DEFAULT_LIMIT });
    let from = query.from.unwrap_or(0);
    let mut candidates = candidates(engine, names, query, kind)?;
    let matches = candidates.len();
    let wanted: Vec<&str> = if fields.is_empty() { defaults.to_vec() } else { fields };
    let shown = &mut candidates[from.min(matches)..from.saturating_add(limit).min(matches)];
    if kind == Kind::Net && !shown.is_empty() {
        let board = &engine.design().board.as_ref().ok_or_else(AxError::no_board)?.1;
        let stats = super::summary::NetStats::new(engine, board, &wanted);
        for candidate in shown.iter_mut() {
            let code = candidate.net.expect("net candidate") as usize;
            stats.append(board, code, &mut candidate.row);
        }
    }
    let arcs = shown.iter().any(|candidate| candidate.row.iter().any(|(name, cell)| *name == "xm" && *cell != Cell::Empty));
    let loose = shown.iter().any(|candidate| candidate.row.iter().any(|(name, cell)| *name == "loose" && *cell != Cell::Empty));
    let shared: Vec<bool> = shown.iter().map(|candidate| shares_reference(names, kind, &candidate.row)).collect();
    let selectors = shared.contains(&true);
    let rows: Vec<Row> = shown
        .into_iter()
        .zip(shared)
        .map(|(candidate, shared)| {
            let mut row: Vec<(&'static str, Cell)> = Vec::new();
            for field in &wanted {
                if query.fields.is_empty() && (!arcs && matches!(*field, "xm" | "ym") || !loose && matches!(*field, "loose" | "gap")) {
                    continue;
                }
                if let Some((name, value)) = candidate.row.iter().find(|(name, _)| name == field) {
                    row.push((name, value.clone()));
                }
            }
            if let Some(distance) = candidate.distance.filter(|_| !wanted.contains(&"dist")) {
                row.push(("dist", Cell::Number(mm(distance))));
            } else if wanted.contains(&"dist") {
                row.push(("dist", candidate.distance.map_or(Cell::Empty, |distance| Cell::Number(mm(distance)))));
            }
            if selectors {
                row.push(("selector", if shared { Cell::Text(format!("id:{}", candidate.uuid)) } else { Cell::Empty }));
            }
            Row(row)
        })
        .collect();
    let shown_count = rows.len();
    let next_from = (from + shown_count < matches).then_some(from + shown_count);
    let mut next = Vec::new();
    if matches == 0 {
        next.extend(relaxed(engine, names, query, kind));
    } else if let Some(next_from) = next_from {
        next.push(Hint::new("find", "the next rows").args_of(&Query { from: Some(next_from), limit: Some(limit), kind: Some(kind), ..query.clone() }));
    }
    Ok(Found { kind, matches, next_from, rows, next })
}

fn shares_reference(names: &Names, kind: Kind, row: &[(&'static str, Cell)]) -> bool {
    let reference = text_of(row, "ref");
    match kind {
        Kind::Part => reference.is_some_and(|reference| names.is_duplicate(reference)),
        Kind::Pad | Kind::Hole => text_of(row, "pad").and_then(|pad| pad.rsplit_once('.')).is_some_and(|(reference, _)| names.is_duplicate(reference)),
        Kind::Symbol | Kind::Power | Kind::Pin => reference.is_some_and(|reference| names.is_doubled_symbol(reference)),
        Kind::Field => reference.is_some_and(|reference| {
            reference.is_empty() || if text_of(row, "on") == Some("board") { names.is_duplicate(reference) } else { names.is_doubled_symbol(reference) }
        }),
        _ => false,
    }
}

fn relaxed(engine: &Engine, names: &Names, query: &Query, kind: Kind) -> Vec<Hint> {
    let count = |trial: &Query| candidates(engine, names, trial, kind).map_or(0, |found| found.len());
    let mut trials: Vec<(&'static str, Query)> = Vec::new();
    if query.near.is_some() {
        let radius = query.radius.unwrap_or(DEFAULT_RADIUS_MM);
        trials.push(("a radius of 4 times as much", Query { radius: Some((radius * 4.0).max(1.0)), ..query.clone() }));
        trials.push(("near left out", Query { near: None, radius: None, ..query.clone() }));
    }
    for (why, trial) in [
        ("box left out", Query { area: None, ..query.clone() }),
        ("layer left out", Query { layer: None, ..query.clone() }),
        ("net left out", Query { net: None, ..query.clone() }),
        ("value left out", Query { value: None, ..query.clone() }),
        ("ref left out", Query { reference: None, ..query.clone() }),
        ("name left out", Query { name: None, ..query.clone() }),
        ("text left out", Query { text: None, ..query.clone() }),
        ("field left out", Query { field: None, ..query.clone() }),
    ] {
        if trial != *query {
            trials.push((why, trial));
        }
    }
    for (why, trial) in trials {
        let found = count(&trial);
        if found > 0 {
            let note = match why {
                "a radius of 4 times as much" => "0 matched; a wider radius matches",
                "near left out" => "0 matched; without near some match",
                "box left out" => "0 matched; without box some match",
                "layer left out" => "0 matched; without layer some match",
                "net left out" => "0 matched; without net some match",
                "value left out" => "0 matched; without value some match",
                "name left out" => "0 matched; without name some match",
                "text left out" => "0 matched; without text some match",
                "field left out" => "0 matched; without field some match",
                _ => "0 matched; without ref some match",
            };
            return vec![Hint::new("find", note).args_of(&Query { from: None, kind: Some(kind), limit: None, ..trial })];
        }
    }
    Vec::new()
}

fn candidates(engine: &Engine, names: &Names, query: &Query, kind: Kind) -> Result<Vec<Candidate>, AxError> {
    for (filter, given) in [
        ("ref", query.reference.is_some()),
        ("value", query.value.is_some()),
        ("net", query.net.is_some()),
        ("layer", query.layer.is_some()),
        ("near", query.near.is_some()),
        ("box", query.area.is_some()),
        ("name", query.name.is_some()),
        ("text", query.text.is_some()),
        ("field", query.field.is_some()),
    ] {
        if given && !kind.filters().contains(&filter) {
            return Err(AxError::argument(filter, format!("{filter} does not apply to a {}", kind.singular()), format!("a {} takes {}", kind.singular(), kind.filters().join(", "))));
        }
    }
    let mut candidates = match kind {
        Kind::Symbol | Kind::Power => super::find_sch::symbols(engine, names, query, kind == Kind::Power)?,
        Kind::Pin => super::find_sch::pins(engine, names, query)?,
        Kind::Label => super::find_sch::labels(engine, names, query)?,
        Kind::Sheet => super::find_sch::sheets(engine, names, query)?,
        Kind::Field | Kind::Text => super::find_sch::field_rows(engine, names, query)?,
        Kind::Wire => super::find_sch::wires(engine, names, query)?,
        kind => {
            let board = engine.design().board.as_ref().map(|(_, board)| &**board).ok_or_else(AxError::no_board)?;
            let filter = filter(engine, board, names, query, kind)?;
            let mut found = match kind {
                Kind::Part => parts(board, names, &filter, query.fields.iter().any(|field| field == "courtyard")),
                Kind::Pad => pads(board, &filter),
                Kind::Hole => holes::holes(board, &filter),
                Kind::Net => nets(board, &filter),
                Kind::Track | Kind::Via => tracks(board, &filter, kind),
                Kind::Zone => zones(board, &filter),
                Kind::Shape => shapes::shapes(board, &filter),
                _ => unreachable!("schematic kinds are listed above"),
            };
            if let Some((target, _)) = &filter.near {
                found.retain(|candidate| !target.owns(candidate));
            }
            found
        }
    };
    if query.near.is_some() {
        candidates.sort_by_key(|candidate| candidate.distance.unwrap_or(i64::MAX));
    }
    Ok(candidates)
}

impl Hint {
    pub fn args_of(mut self, query: &Query) -> Hint {
        if let Ok(Value::Object(map)) = serde_json::to_value(query) {
            for name in ["kind", "ref", "value", "net", "layer", "near", "radius", "box", "name", "text", "field", "fields", "limit", "from"] {
                if let Some(value) = map.get(name) {
                    self.args.push((name, value.clone()));
                }
            }
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Around {
    pub near: Place,
    pub radius_mm: f64,
    pub found: Vec<Found>,
    pub next: Vec<Hint>,
}

impl Serialize for Around {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("near", &self.near)?;
        map.serialize_entry("radius_mm", &self.radius_mm)?;
        map.serialize_entry("matches", &self.found.iter().map(|found| found.matches).sum::<usize>())?;
        for found in &self.found {
            if found.rows.len() < found.matches {
                map.serialize_entry(&format!("{}_showing", found.kind.plural()), &format!("{} of {}", found.rows.len(), found.matches))?;
            }
            map.serialize_entry(found.kind.plural(), &found.rows)?;
        }
        map.end()
    }
}

pub fn near(engine: &Engine, names: &Names, place: &Place, radius_mm: f64, limit: usize) -> Result<Around, AxError> {
    let mut found = Vec::new();
    for kind in [Kind::Part, Kind::Pad, Kind::Track, Kind::Via, Kind::Zone] {
        let query = Query { kind: Some(kind), near: Some(place.clone()), radius: Some(radius_mm), limit: Some(limit.max(1)), ..Query::default() };
        let mut all = find(engine, names, &query)?;
        all.next.clear();
        found.push(all);
    }
    let mut next = vec![Hint::new("check", "DRC in this neighbourhood").arg("near", place.json()).arg("radius", radius_mm)];
    if let Place::Name(name) = place {
        next.push(Hint::new("render", "see the neighbourhood").arg("focus", name.as_str()));
    }
    Ok(Around { near: place.clone(), radius_mm, found, next })
}

fn filter<'a>(engine: &Engine, board: &Board, names: &Names, query: &'a Query, kind: Kind) -> Result<Filter<'a>, AxError> {
    let area = query.area.map(|[x1, y1, x2, y2]| Box2I::by_corners(V2::new(nm(x1.min(x2)), nm(y1.min(y2))), V2::new(nm(x1.max(x2)), nm(y1.max(y2)))));
    let near = match &query.near {
        Some(place) => {
            let radius = query.radius.unwrap_or(DEFAULT_RADIUS_MM);
            if !(radius >= 0.0) {
                return Err(AxError::argument("radius", "the radius is a distance in mm, 0 or more", "pass radius: 5 for 5 mm"));
            }
            Some((target(engine, board, names, place)?, i64::from(nm(radius))))
        }
        None if query.radius.is_some() => return Err(AxError::argument("radius", "radius needs near", "pass near: \"U1\" or near: [x, y] with it")),
        None => None,
    };
    let layer = query.layer.as_deref().map(|name| layer(board, name)).transpose()?;
    if kind == Kind::Part && layer.is_some_and(|layer| layer != F_CU && layer != B_CU) {
        return Err(AxError::argument("layer", "a part sits on F.Cu or B.Cu", "pass layer: F.Cu or layer: B.Cu"));
    }
    if kind == Kind::Hole && layer.is_some_and(|layer| !layer.is_copper()) {
        return Err(AxError::argument("layer", "a hole is drilled through copper layers", "pass a copper layer such as F.Cu, In1.Cu or B.Cu"));
    }
    Ok(Filter { reference: query.reference.as_deref().map(Glob), value: query.value.as_deref().map(Glob), net: query.net.as_deref().map(Glob), layer, area, near })
}

fn courtyard_cell(footprint: &Footprint) -> Cell {
    let polygon = courtyard(footprint, if footprint.layer == B_CU { B_CRTYD } else { F_CRTYD });
    if polygon.is_empty() {
        return Cell::Empty;
    }
    let bbox = polygon.bbox(0);
    Cell::Text([bbox.left(), bbox.top(), bbox.right(), bbox.bottom()].map(|value| mm(value.into()).to_string()).join(","))
}

fn parts(board: &Board, names: &Names, filter: &Filter, with_courtyard: bool) -> Vec<Candidate> {
    let boxes = names.part_boxes(board);
    board
        .footprints
        .iter()
        .enumerate()
        .filter(|(_, footprint)| filter.reference.as_ref().is_none_or(|glob| glob.matches(footprint.reference())))
        .filter(|(_, footprint)| filter.value.as_ref().is_none_or(|glob| glob.matches(footprint.value())))
        .filter(|(_, footprint)| filter.layer.is_none_or(|layer| footprint.layer == layer))
        .filter(|(_, footprint)| filter.net.as_ref().is_none_or(|glob| footprint.pads.iter().any(|pad| net_matches(glob, board.net_name(pad.net)))))
        .filter_map(|(index, footprint)| {
            let bbox = boxes[index];
            let distance = filter.keep(&bbox, |target| target.distance_box(&bbox))?;
            let mut row = vec![
                ("ref", Cell::Text(footprint.reference().to_owned())),
                ("value", Cell::Text(footprint.value().to_owned())),
                ("x", Cell::Number(mm(footprint.pos.x.into()))),
                ("y", Cell::Number(mm(footprint.pos.y.into()))),
                ("side", Cell::Text(if footprint.layer == B_CU { "back" } else { "front" }.to_owned())),
                ("footprint", Cell::Text(footprint.fpid.format())),
                ("angle", Cell::Number(footprint.orient.degrees())),
                ("rot", Cell::Number(footprint.orient.degrees())),
                ("pads", Cell::Count(footprint.pads.len())),
                ("dnp", Cell::Flag(footprint.is_dnp())),
                ("locked", Cell::Flag(footprint.locked)),
                ("id", Cell::Text(footprint.uuid.to_string())),
                ("x1", Cell::Number(mm(bbox.left().into()))),
                ("y1", Cell::Number(mm(bbox.top().into()))),
                ("x2", Cell::Number(mm(bbox.right().into()))),
                ("y2", Cell::Number(mm(bbox.bottom().into()))),
                ("sheet_path", Cell::Text(footprint.sheetname.clone())),
                ("models", Cell::Text(footprint.models.iter().map(|model| model.filename.as_str()).collect::<Vec<_>>().join(", "))),
            ];
            if with_courtyard {
                row.push(("courtyard", courtyard_cell(footprint)));
            }
            Some(Candidate { distance, uuid: footprint.uuid, part: Some(index), net: None, row })
        })
        .collect()
}

pub fn copper_layers(board: &Board, layers: impl IntoIterator<Item = PcbLayerId>) -> Vec<String> {
    layers.into_iter().filter(|layer| layer.is_copper() && board.is_layer_enabled(*layer)).map(|layer| layer.standard_name()).collect()
}

fn pads(board: &Board, filter: &Filter) -> Vec<Candidate> {
    let mut found = Vec::new();
    let max_error = board.design.max_error;
    for (f, footprint) in board.footprints.iter().enumerate() {
        if filter.value.as_ref().is_some_and(|glob| !glob.matches(footprint.value())) {
            continue;
        }
        for (index, pad) in footprint.pads.iter().enumerate() {
            let name = pad_label(footprint, index);
            let referenced = filter.reference.as_ref().is_none_or(|glob| if glob.0.contains('.') { glob.matches(&name) } else { glob.matches(footprint.reference()) });
            let net = board.net_name(pad.net);
            if !referenced || filter.net.as_ref().is_some_and(|glob| !net_matches(glob, net)) || filter.layer.is_some_and(|layer| !pad.is_on_layer(layer)) {
                continue;
            }
            let bbox = pad_bbox(pad, max_error);
            let Some(distance) = filter.keep(&bbox, |target| target.distance_box(&bbox)) else { continue };
            let row = vec![
                ("pad", Cell::Text(name)),
                ("ref", Cell::Text(footprint.reference().to_owned())),
                ("net", Cell::Text(shown_net(net).into_owned())),
                ("x", Cell::Number(mm(pad.pos.x.into()))),
                ("y", Cell::Number(mm(pad.pos.y.into()))),
                ("side", Cell::Text(if footprint.layer == B_CU { "back" } else { "front" }.to_owned())),
                ("type", Cell::Text(format!("{:?}", pad.attribute).to_lowercase())),
                ("layers", Cell::Text(copper_layers(board, pad.padstack.layer_set.seq()).join(" "))),
                ("id", Cell::Text(pad.uuid.to_string())),
                ("w", Cell::Number(mm(bbox.width().into()))),
                ("h", Cell::Number(mm(bbox.height().into()))),
                ("shape", Cell::Text(format!("{:?}", pad.shape(if footprint.layer == B_CU { B_CU } else { F_CU })).to_lowercase())),
                ("drill", if pad.padstack.drill.size.x > 0 { Cell::Number(mm(pad.padstack.drill.size.x.into())) } else { Cell::Empty }),
            ];
            found.push(Candidate { distance, uuid: pad.uuid, part: Some(f), net: Some(pad.net), row });
        }
    }
    found
}

pub(super) fn net_matches(glob: &Glob, raw: &str) -> bool {
    glob.matches(raw) || glob.matches(&shown_net(raw))
}

fn part_nets(board: &Board, glob: &Glob) -> HashSet<i32> {
    board.footprints.iter().filter(|footprint| glob.matches(footprint.reference())).flat_map(|footprint| footprint.pads.iter().map(|pad| pad.net)).filter(|&net| net > 0).collect()
}

fn nets(board: &Board, filter: &Filter) -> Vec<Candidate> {
    let count = board.nets.len();
    let mut on_layer = vec![filter.layer.is_none(); count];
    let mut nearest: Vec<Option<i64>> = vec![None; count];
    let mut placed = vec![filter.near.is_none() && filter.area.is_none(); count];
    let slot = |net: i32| usize::try_from(net).ok().filter(|&code| code < count);
    if filter.layer.is_some() || filter.near.is_some() || filter.area.is_some() {
        let mut offer = |net: i32, layered: bool, distance: &dyn Fn(&Box2I) -> i64| {
            let Some(code) = slot(net) else { return };
            on_layer[code] |= layered;
            if (filter.near.is_some() || filter.area.is_some()) && filter.keeps_area(distance) {
                match &filter.near {
                    Some((target, radius)) => {
                        let gap = target.distance(distance);
                        if gap <= *radius {
                            placed[code] = true;
                            nearest[code] = Some(nearest[code].map_or(gap, |held| held.min(gap)));
                        }
                    }
                    None => placed[code] = true,
                }
            }
        };
        for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads) {
            offer(pad.net, filter.layer.is_some_and(|layer| pad.is_on_layer(layer)), &|target: &Box2I| target.distance_box(&pad_bbox(pad, board.design.max_error)));
        }
        for track in board.tracks.iter() {
            match track {
                BoardTrack::Track(segment) => offer(segment.net, filter.layer == Some(segment.layer), &|target: &Box2I| track_box_distance(segment, target)),
                BoardTrack::Via(via) => {
                    let radius = i64::from(via.width(F_CU) / 2);
                    offer(via.net, filter.layer.is_some_and(|layer| via.is_on_layer(layer, board)), &|target: &Box2I| (point_box_distance(via.pos, target) - radius).max(0))
                }
            }
        }
        for zone in board.zones.iter() {
            if let (Some(code), Some(layer)) = (slot(zone.net), filter.layer) {
                on_layer[code] |= zone.layers.contains(layer);
            }
        }
    }
    let reached = filter.reference.as_ref().map(|glob| part_nets(board, glob));
    let mut found: Vec<Candidate> = board
        .nets
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(code, name)| !name.is_empty() && on_layer[*code] && placed[*code] && filter.net.as_ref().is_none_or(|glob| net_matches(glob, name)))
        .filter(|(code, _)| reached.as_ref().is_none_or(|reached| reached.contains(&(*code as i32))))
        .map(|(code, name)| Candidate {
            distance: nearest[code],
            uuid: Kiid::default(),
            part: None,
            net: Some(code as i32),
            row: vec![("net", Cell::Text(shown_net(name).into_owned()))],
        })
        .collect();
    found.sort_by(|a, b| text_of(&a.row, "net").map(natural).cmp(&text_of(&b.row, "net").map(natural)));
    found
}

fn text_of<'a>(row: &'a [(&'static str, Cell)], field: &str) -> Option<&'a str> {
    row.iter().find(|(name, _)| *name == field).and_then(|(_, cell)| match cell {
        Cell::Text(text) => Some(text.as_str()),
        _ => None,
    })
}

fn attached(board: &Board, glob: &Glob) -> HashMap<i32, Vec<Box2I>> {
    let mut pads: HashMap<i32, Vec<Box2I>> = HashMap::new();
    for footprint in board.footprints.iter().filter(|footprint| glob.matches(footprint.reference())) {
        for pad in footprint.pads.iter().filter(|pad| pad.net > 0) {
            pads.entry(pad.net).or_default().push(pad_bbox(pad, board.design.max_error));
        }
    }
    pads
}

fn tracks(board: &Board, filter: &Filter, kind: Kind) -> Vec<Candidate> {
    let ends = filter.reference.as_ref().map(|glob| attached(board, glob));
    let on_pad = |net: i32, points: &[V2]| ends.as_ref().is_none_or(|ends| ends.get(&net).is_some_and(|boxes| boxes.iter().any(|bbox| points.iter().any(|&p| bbox.contains(p)))));
    board
        .tracks
        .iter()
        .filter(|track| matches!((kind, track), (Kind::Track, BoardTrack::Track(_)) | (Kind::Via, BoardTrack::Via(_))))
        .filter(|track| filter.net.as_ref().is_none_or(|glob| net_matches(glob, board.net_name(net_of(track)))))
        .filter_map(|track| {
            let bbox = track_bbox(board, track);
            match track {
                BoardTrack::Track(segment) => {
                    if filter.layer.is_some_and(|layer| segment.layer != layer) || !on_pad(segment.net, &[segment.start, segment.end]) || !filter.keeps_area(|area| track_box_distance(segment, area)) {
                        return None;
                    }
                    let distance = filter.keep(&bbox, |target| track_box_distance(segment, target))?;
                    let mid = |pick: fn(V2) -> i32| segment.mid.map_or(Cell::Empty, |mid| Cell::Number(mm(pick(mid).into())));
                    let row = vec![
                        ("id", Cell::Text(segment.uuid.to_string())),
                        ("net", Cell::Text(shown_net(board.net_name(segment.net)).into_owned())),
                        ("layer", Cell::Text(segment.layer.standard_name())),
                        ("width", Cell::Number(mm(segment.width.into()))),
                        ("x1", Cell::Number(mm(segment.start.x.into()))),
                        ("y1", Cell::Number(mm(segment.start.y.into()))),
                        ("x2", Cell::Number(mm(segment.end.x.into()))),
                        ("y2", Cell::Number(mm(segment.end.y.into()))),
                        ("xm", mid(|p| p.x)),
                        ("ym", mid(|p| p.y)),
                        ("length", Cell::Number(mm(track_length(segment).round() as i64))),
                    ];
                    Some(Candidate { distance, uuid: segment.uuid, part: None, net: Some(segment.net), row })
                }
                BoardTrack::Via(via) => {
                    if filter.layer.is_some_and(|layer| !via.is_on_layer(layer, board)) || !on_pad(via.net, &[via.pos]) {
                        return None;
                    }
                    let size = via.width(F_CU);
                    let distance = filter.keep(&bbox, |target| (point_box_distance(via.pos, target) - i64::from(size / 2)).max(0))?;
                    let layers = crate::pcb::layer::Lset::all_cu().cu_stack().into_iter().filter(|&layer| via.is_on_layer(layer, board));
                    let row = vec![
                        ("id", Cell::Text(via.uuid.to_string())),
                        ("net", Cell::Text(shown_net(board.net_name(via.net)).into_owned())),
                        ("x", Cell::Number(mm(via.pos.x.into()))),
                        ("y", Cell::Number(mm(via.pos.y.into()))),
                        ("size", Cell::Number(mm(size.into()))),
                        ("drill", Cell::Number(mm(via.padstack.drill.size.x.into()))),
                        ("layers", Cell::Text(copper_layers(board, layers).join(" "))),
                    ];
                    Some(Candidate { distance, uuid: via.uuid, part: None, net: Some(via.net), row })
                }
            }
        })
        .collect()
}

pub fn row_of(engine: &Engine, names: &Names, uuid: Kiid) -> Result<Option<(Kind, Row)>, AxError> {
    let Some(item) = engine.design().board.as_ref().and_then(|_| engine.board_item(&uuid)) else { return Ok(None) };
    let board = &engine.design().board.as_ref().expect("the item is on the board").1;
    let kind = match item {
        ItemId::Footprint(_) => Kind::Part,
        ItemId::Pad { .. } => Kind::Pad,
        ItemId::Zone(_) => Kind::Zone,
        ItemId::Drawing(_) => Kind::Shape,
        ItemId::Track(index) => match &board.tracks[index as usize] {
            BoardTrack::Via(_) => Kind::Via,
            BoardTrack::Track(_) => Kind::Track,
        },
        _ => return Ok(None),
    };
    let row = candidates(engine, names, &Query { kind: Some(kind), ..Query::default() }, kind)?.into_iter().find(|candidate| candidate.uuid == uuid).map(|candidate| Row(candidate.row));
    Ok(row.map(|row| (kind, row)))
}

pub fn net_of(track: &BoardTrack) -> i32 {
    match track {
        BoardTrack::Track(segment) => segment.net,
        BoardTrack::Via(via) => via.net,
    }
}

fn zones(board: &Board, filter: &Filter) -> Vec<Candidate> {
    board
        .zones
        .iter()
        .filter(|zone| filter.net.as_ref().is_none_or(|glob| net_matches(glob, board.net_name(zone.net))))
        .filter(|zone| filter.layer.is_none_or(|layer| zone.layers.contains(layer)))
        .filter_map(|zone| {
            let bbox = zone_bbox(zone);
            let distance = filter.keep(&bbox, |target| target.distance_box(&bbox))?;
            let row = vec![
                ("id", Cell::Text(zone.uuid.to_string())),
                ("net", Cell::Text(shown_net(board.net_name(zone.net)).into_owned())),
                ("layers", Cell::Text(zone.layers.seq().into_iter().map(|layer| layer.standard_name()).collect::<Vec<_>>().join(" "))),
                ("priority", Cell::Count(zone.priority as usize)),
                ("name", Cell::Text(zone.name.clone())),
                ("keepout", Cell::Flag(zone.is_rule_area)),
                ("teardrop", Cell::Flag(zone.is_teardrop_area())),
                ("x1", Cell::Number(mm(bbox.left().into()))),
                ("y1", Cell::Number(mm(bbox.top().into()))),
                ("x2", Cell::Number(mm(bbox.right().into()))),
                ("y2", Cell::Number(mm(bbox.bottom().into()))),
            ];
            Some(Candidate { distance, uuid: zone.uuid, part: None, net: Some(zone.net), row })
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
pub struct Glob<'a>(pub &'a str);

impl Glob<'_> {
    pub fn matches(&self, text: &str) -> bool {
        let pattern: Vec<char> = self.0.to_lowercase().chars().collect();
        let text: Vec<char> = text.to_lowercase().chars().collect();
        let (mut p, mut t, mut star, mut mark) = (0, 0, None, 0);
        while t < text.len() {
            if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
                p += 1;
                t += 1;
            } else if p < pattern.len() && pattern[p] == '*' {
                star = Some(p);
                mark = t;
                p += 1;
            } else if let Some(s) = star {
                p = s + 1;
                mark += 1;
                t = mark;
            } else {
                return false;
            }
        }
        pattern[p..].iter().all(|&c| c == '*')
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind_of(name: &str) -> Result<Option<Kind>, String> {
        serde_json::from_value::<Query>(json!({ "kind": name })).map(|query| query.kind).map_err(|error| error.to_string())
    }

    #[test]
    fn graphic_asks_for_the_board_shapes() {
        assert_eq!(kind_of("graphic"), Ok(Some(Kind::Shape)));
        assert_eq!(kind_of("shape"), Ok(Some(Kind::Shape)));
        assert_eq!(kind_of("keepout"), Ok(Some(Kind::Zone)));
    }

    #[test]
    fn ratsnest_points_to_the_opens_and_other_unknown_kinds_keep_the_variant_list() {
        let ratsnest = kind_of("ratsnest").unwrap_err();
        assert!(ratsnest.contains("kelvin.board.opens") && !ratsnest.contains("expected one of"), "{ratsnest}");
        let unknown = kind_of("gizmo").unwrap_err();
        assert!(unknown.contains("unknown variant `gizmo`") && unknown.contains("`part`"), "{unknown}");
    }
}
