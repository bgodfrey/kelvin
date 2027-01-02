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
use crate::pcb::expr::item::ItemId;
use crate::pcb::footprint::Footprint;
use crate::pcb::footprint_courtyard::courtyard;
use crate::pcb::item_bbox::{pad_bbox, track_bbox};
use crate::pcb::layer::{B_CRTYD, B_CU, B_MASK, B_PASTE, F_CRTYD, F_CU, F_MASK, F_PASTE, PcbLayerId};
use crate::pcb::pad::Pad;
use crate::pcb::track::BoardTrack;

use super::error::{AxError, Fault};
use super::geometry::point_box_distance;
use super::names::{Names, id_of, layer, pad_label, shown_net};
use super::{Hint, mm, nm};

mod glob;
mod holes;
mod nets;
mod shapes;
mod track_targets;
mod tracks;

pub use glob::Glob;
use tracks::tracks;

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
    Junction,
    SheetPin,
    Group,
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
            Kind::Junction => "junctions",
            Kind::SheetPin => "sheet_pins",
            Kind::Group => "groups",
        }
    }

    pub fn singular(self) -> &'static str {
        self.plural().trim_end_matches('s')
    }

    pub fn fields(self) -> (&'static [&'static str], &'static [&'static str]) {
        match self {
            Kind::Part => (&["ref", "value", "x", "y", "side"], &["footprint", "angle", "rot", "pads", "dnp", "id", "x1", "y1", "x2", "y2", "sheet_path", "models", "courtyard", "locked"]),
            Kind::Power => (&["ref", "value", "sheet", "x", "y", "id"], &["lib", "unit", "dnp", "footprint", "angle", "rot"]),
            Kind::Symbol => (&["ref", "value", "sheet", "x", "y"], &["lib", "unit", "dnp", "id", "footprint", "angle", "rot"]),
            Kind::Pad => (&["pad", "net", "x", "y"], &["ref", "side", "type", "layers", "id", "w", "h", "shape", "drill", "mask", "paste", "mask_mm", "paste_mm", "tech"]),
            Kind::Net => (&["net", "pads", "unrouted"], &["class", "tracks", "vias", "length"]),
            Kind::Track => (&["id", "net", "layer", "width", "x1", "y1", "x2", "y2", "xm", "ym"], &["length", "locked"]),
            Kind::Via => (&["id", "net", "x", "y", "size", "drill"], &["layers", "locked"]),
            Kind::Hole => (
                &["id", "type", "pad", "net", "x", "y", "drill", "shape"],
                &["source", "ref", "plated", "side", "length", "slot", "from", "to", "layers", "copper_at", "part_id", "footprint", "filled", "capped", "backdrill", "post_machining"],
            ),
            Kind::Zone => (&["id", "net", "layers", "priority"], &["name", "keepout", "teardrop", "area_mm2", "x1", "y1", "x2", "y2", "points", "locked"]),
            Kind::Shape => (&["ref", "id", "layer", "shape", "width", "x1", "y1", "x2", "y2", "cx", "cy", "d", "loose", "gap"], &["points", "points_more", "closed", "filled", "name", "ends", "locked"]),
            Kind::Pin => (&["pin", "name", "net", "type"], &["x", "y", "sheet", "id", "unit", "ref", "number"]),
            Kind::Label => (&["text", "scope", "sheet"], &["x", "y", "net", "id", "size", "angle"]),
            Kind::Sheet => (&["sheet", "page", "file", "parts", "labels"], &["id", "x", "y", "w", "h"]),
            Kind::Field => (&["on", "ref", "field", "text", "sheet", "shown", "x", "y"], &["id", "part_id", "layer", "size", "angle", "thickness", "bold", "italic"]),
            Kind::Text => (&["id", "text", "layer", "x", "y"], &["shown", "size", "angle", "thickness", "bold", "italic", "locked", "on", "sheet"]),
            Kind::Wire => (&["id", "sheet", "x1", "y1", "x2", "y2"], &["net", "length"]),
            Kind::Junction => (&["id", "sheet", "x", "y"], &[]),
            Kind::SheetPin => (&["id", "sheet", "text", "shape", "x", "y"], &[]),
            Kind::Group => (&["id", "name", "members", "on"], &["locked", "sheet"]),
        }
    }

    fn filters(self) -> &'static [&'static str] {
        match self {
            Kind::Part | Kind::Pad | Kind::Hole => &["ref", "value", "net", "layer", "near", "box"],
            Kind::Net | Kind::Track | Kind::Via => &["ref", "net", "layer", "near", "box"],
            Kind::Zone => &["net", "layer", "near", "box"],
            Kind::Shape => &["ref", "layer", "near", "box"],
            Kind::Symbol | Kind::Power => &["ref", "value", "near", "box"],
            Kind::Pin => &["ref", "net", "name", "near", "box"],
            Kind::Label | Kind::Wire => &["net", "near", "box"],
            Kind::Sheet => &[],
            Kind::Field => &["ref", "text", "field", "near", "box"],
            Kind::Text => &["text", "layer", "near", "box"],
            Kind::Junction => &["near", "box"],
            Kind::SheetPin => &["text", "near", "box"],
            Kind::Group => &["name"],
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
    pub(super) fn hull(&self) -> Box2I {
        hull(self.boxes.iter().copied()).expect("a target has a box")
    }

    fn distance(&self, measure: impl Fn(&Box2I) -> i64) -> i64 {
        let mut nearest = i64::MAX;
        for bbox in &self.boxes {
            nearest = nearest.min(measure(bbox));
            if nearest == 0 {
                break;
            }
        }
        nearest
    }

    pub(super) fn owns_item(&self, uuid: Kiid, part: Option<usize>, net: Option<i32>) -> bool {
        (self.own_part.is_some() && part == self.own_part)
            || (self.own_net.is_some() && net == self.own_net)
            || (!self.own_items.is_empty() && self.own_items.contains(&uuid))
    }

    fn owns(&self, candidate: &Candidate) -> bool {
        self.owns_item(candidate.uuid, candidate.part, candidate.net)
    }
}

#[derive(Default)]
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
        let boxes: Vec<Box2I> = net_boxes(board, code).collect();
        if boxes.is_empty() {
            return Err(empty_net(name));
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

pub(super) fn hull(boxes: impl Iterator<Item = Box2I>) -> Option<Box2I> {
    boxes.reduce(|mut hull, bbox| *hull.merge(&bbox))
}

fn net_boxes(board: &Board, code: i32) -> impl Iterator<Item = Box2I> {
    let pads = board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(move |pad| pad.net == code).map(|pad| pad_bbox(pad, board.design.max_error));
    pads.chain(board.tracks.iter().filter(move |track| net_of(track) == code).map(|track| track_bbox(board, track)))
}

fn empty_net(net: &str) -> AxError {
    AxError::new(Fault::NotFound, Some(net), "the net has no pad and no track", "its summary shows what the net holds").then(Hint::new("summary", "what the net holds").arg("of", net))
}

pub fn net_box(board: &Board, names: &Names, net: &str) -> Result<Box2I, AxError> {
    let code = names.net(net)?;
    hull(net_boxes(board, code)).ok_or_else(|| empty_net(net))
}

pub fn find(engine: &Engine, names: &Names, query: &Query) -> Result<Found, AxError> {
    let kind = query.kind.unwrap_or_default();
    let (defaults, extras) = kind.fields();
    let fields: Vec<&str> = query
        .fields
        .iter()
        .flat_map(|field| match field.as_str() {
            "*" => defaults.iter().chain(extras).copied().filter(|name| *name != "courtyard" && (*name != "angle" || !extras.contains(&"rot"))).collect(),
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
    let page = from..from.saturating_add(limit);
    let mut matches = 0;
    let mut candidates = collect_candidates(engine, names, query, kind, || {
        let show = page.contains(&matches);
        matches += 1;
        show
    })?;
    let wanted: Vec<&str> = if fields.is_empty() { defaults.to_vec() } else { fields };
    let shown = if matches == 0 {
        matches = candidates.len();
        &mut candidates[page.start.min(matches)..page.end.min(matches)]
    } else {
        candidates.as_mut_slice()
    };
    if kind == Kind::Net && !shown.is_empty()
        && let Some((_, board)) = &engine.design().board
    {
        let stats = super::summary::NetStats::new(engine, names, board, &wanted);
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
        .iter_mut()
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

fn relaxed(engine: &Engine, names: &Names, query: &Query, kind: Kind) -> Option<Hint> {
    let mut trials: Vec<(&'static str, Query)> = Vec::new();
    if query.near.is_some() {
        let radius = query.radius.unwrap_or(DEFAULT_RADIUS_MM);
        trials.push(("0 matched; a wider radius matches", Query { radius: Some((radius * 4.0).max(1.0)), ..query.clone() }));
        trials.push(("0 matched; without near some match", Query { near: None, radius: None, ..query.clone() }));
    }
    trials.extend([
        ("0 matched; without box some match", Query { area: None, ..query.clone() }),
        ("0 matched; without layer some match", Query { layer: None, ..query.clone() }),
        ("0 matched; without net some match", Query { net: None, ..query.clone() }),
        ("0 matched; without value some match", Query { value: None, ..query.clone() }),
        ("0 matched; without ref some match", Query { reference: None, ..query.clone() }),
        ("0 matched; without name some match", Query { name: None, ..query.clone() }),
        ("0 matched; without text some match", Query { text: None, ..query.clone() }),
        ("0 matched; without field some match", Query { field: None, ..query.clone() }),
    ].into_iter().filter(|(_, trial)| trial != query));
    trials
        .into_iter()
        .find(|(_, trial)| {
            if let Some((_, board)) = &engine.design().board
                && trial.near.is_none() && trial.radius.is_none() && trial.area.is_none() && trial.layer.is_none()
                && trial.net.is_none() && trial.value.is_none() && trial.reference.is_none() {
                match kind {
                    Kind::Part => return !board.footprints.is_empty(),
                    Kind::Pad => return board.footprints.iter().any(|part| !part.pads.is_empty()),
                    Kind::Track => return board.tracks.iter().any(|track| matches!(track, BoardTrack::Track(_))),
                    Kind::Via => return board.tracks.iter().any(|track| matches!(track, BoardTrack::Via(_))),
                    Kind::Zone => return !board.zones.is_empty(),
                    _ => {}
                }
            }
            candidates(engine, names, trial, kind).is_ok_and(|found| !found.is_empty())
        })
        .map(|(note, trial)| Hint::new("find", note).args_of(&Query { from: None, kind: Some(kind), limit: None, ..trial }))
}

fn candidates(engine: &Engine, names: &Names, query: &Query, kind: Kind) -> Result<Vec<Candidate>, AxError> {
    collect_candidates(engine, names, query, kind, || true)
}

fn collect_candidates(engine: &Engine, names: &Names, query: &Query, kind: Kind, include: impl FnMut() -> bool) -> Result<Vec<Candidate>, AxError> {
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
        Kind::Junction => super::find_sch::junctions(engine, names, query)?,
        Kind::SheetPin => super::find_sch::sheet_pins(engine, names, query)?,
        Kind::Group => super::find_sch::groups(engine, names, query)?,
        Kind::Net if engine.design().board.is_none() => super::find_sch::nets(engine, names, query)?,
        kind => {
            let board = engine.design().board.as_ref().map(|(_, board)| &**board).ok_or_else(AxError::no_board)?;
            let filter = filter(engine, board, names, query, kind)?;
            let targets = track_targets::targets(&filter);
            let mut found = match kind {
                Kind::Part => parts(board, names, &filter, targets.as_ref(), query.fields.iter().any(|field| field == "courtyard"), None, include),
                Kind::Pad => pads(board, &filter, targets.as_ref(), None, include),
                Kind::Hole => holes::holes(board, &filter, targets.as_ref(), include),
                Kind::Net => nets::nets(board, &filter, targets.as_ref()),
                Kind::Track | Kind::Via => tracks(board, &filter, targets.as_ref(), kind, &board.tracks, include),
                Kind::Zone => zones(board, &filter, targets.as_ref(), include),
                Kind::Shape => shapes::shapes(board, &filter, targets.as_ref(), include),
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

impl Query {
    pub(super) fn reach(&self) -> Result<Option<(&Place, f64)>, AxError> {
        let Some(place) = &self.near else {
            return match self.radius {
                Some(_) => Err(AxError::argument("radius", "radius needs near", "pass near: \"U1\" or near: [x, y] with it")),
                None => Ok(None),
            };
        };
        let radius = self.radius.unwrap_or(DEFAULT_RADIUS_MM);
        if !(radius >= 0.0) {
            return Err(AxError::argument("radius", "the radius is a distance in mm, 0 or more", "pass radius: 5 for 5 mm"));
        }
        Ok(Some((place, radius)))
    }
}

pub(super) fn filter<'a>(engine: &Engine, board: &Board, names: &Names, query: &'a Query, kind: Kind) -> Result<Filter<'a>, AxError> {
    let area = query.area.map(|[x1, y1, x2, y2]| Box2I::by_corners(V2::new(nm(x1.min(x2)), nm(y1.min(y2))), V2::new(nm(x1.max(x2)), nm(y1.max(y2)))));
    let near = query.reach()?.map(|(place, radius)| Ok((target(engine, board, names, place)?, i64::from(nm(radius))))).transpose()?;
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

fn indexed<T>(items: &[T], only: Option<usize>) -> impl Iterator<Item = (usize, &T)> {
    let range = only.map_or(0..items.len(), |i| i..i + 1);
    range.map(move |i| (i, &items[i]))
}

fn parts(board: &Board, names: &Names, filter: &Filter, targets: Option<&track_targets::Targets<'_>>, with_courtyard: bool, only: Option<usize>, mut include: impl FnMut() -> bool) -> Vec<Candidate> {
    let spatial = filter.area.is_some() || targets.is_some();
    let boxes = (only.is_none() && spatial).then(|| names.part_boxes(board));
    indexed(&board.footprints, only)
        .filter(|(index, footprint)| !filter.near.as_ref().is_some_and(|(target, _)| target.owns_item(footprint.uuid, Some(*index), None)))
        .filter(|(_, footprint)| filter.reference.as_ref().is_none_or(|glob| glob.matches(footprint.reference())))
        .filter(|(_, footprint)| filter.value.as_ref().is_none_or(|glob| glob.matches(footprint.value())))
        .filter(|(_, footprint)| filter.layer.is_none_or(|layer| footprint.layer == layer))
        .filter(|(_, footprint)| filter.net.as_ref().is_none_or(|glob| footprint.pads.iter().any(|pad| net_matches(glob, board.net_name(pad.net)))))
        .filter_map(|(index, footprint)| {
            let (bbox, distance) = if !spatial {
                if !include() {
                    return None;
                }
                (super::names::part_box(board, footprint), None)
            } else {
                let bbox = boxes.map_or_else(|| super::names::part_box(board, footprint), |boxes| boxes[index]);
                let distance = track_targets::keep_box(filter, targets, &bbox)?;
                if filter.near.is_none() && !include() {
                    return None;
                }
                (bbox, distance)
            };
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

fn open_sides(pad: &Pad, front: PcbLayerId, back: PcbLayerId) -> &'static str {
    match (pad.padstack.layer_set.contains(front), pad.padstack.layer_set.contains(back)) {
        (true, true) => "both",
        (true, false) => "front",
        (false, true) => "back",
        (false, false) => "none",
    }
}

fn pads(board: &Board, filter: &Filter, targets: Option<&track_targets::Targets<'_>>, only: Option<(usize, usize)>, mut include: impl FnMut() -> bool) -> Vec<Candidate> {
    let mut found = Vec::new();
    let max_error = board.design.max_error;
    let spatial = filter.area.is_some() || targets.is_some();
    for (f, footprint) in indexed(&board.footprints, only.map(|(f, _)| f)) {
        if filter.near.as_ref().is_some_and(|(target, _)| target.own_part == Some(f))
            || filter.value.as_ref().is_some_and(|glob| !glob.matches(footprint.value()))
        {
            continue;
        }
        for (index, pad) in indexed(&footprint.pads, only.map(|(_, p)| p)) {
            if filter.near.as_ref().is_some_and(|(target, _)| target.owns_item(pad.uuid, Some(f), Some(pad.net))) {
                continue;
            }
            let net = board.net_name(pad.net);
            if filter.net.as_ref().is_some_and(|glob| !net_matches(glob, net)) || filter.layer.is_some_and(|layer| !pad.is_on_layer(layer)) {
                continue;
            }
            let mut label = None;
            if let Some(glob) = &filter.reference {
                let name = pad_label(footprint, index);
                if !glob.names_pad(footprint, &name) {
                    continue;
                }
                label = Some(name);
            }
            let (bbox, distance) = if !spatial {
                if !include() {
                    continue;
                }
                (pad_bbox(pad, max_error), None)
            } else {
                let bbox = pad_bbox(pad, max_error);
                let Some(distance) = track_targets::keep_box(filter, targets, &bbox) else { continue };
                if filter.near.is_none() && !include() {
                    continue;
                }
                (bbox, distance)
            };
            let name = label.unwrap_or_else(|| pad_label(footprint, index));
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
                ("w", Cell::Number(mm(bbox.width()))),
                ("h", Cell::Number(mm(bbox.height()))),
                ("shape", Cell::Text(format!("{:?}", pad.shape(if footprint.layer == B_CU { B_CU } else { F_CU })).to_lowercase())),
                ("drill", if pad.padstack.drill.size.x > 0 { Cell::Number(mm(pad.padstack.drill.size.x.into())) } else { Cell::Empty }),
                ("mask", Cell::Text(open_sides(pad, F_MASK, B_MASK).to_owned())),
                ("paste", Cell::Text(open_sides(pad, F_PASTE, B_PASTE).to_owned())),
                ("mask_mm", pad.padstack.solder_mask_margin.map_or(Cell::Empty, |margin| Cell::Number(mm(margin.into())))),
                ("paste_mm", pad.padstack.solder_paste_margin.map_or(Cell::Empty, |margin| Cell::Number(mm(margin.into())))),
                ("tech", Cell::Text(pad.padstack.layer_set.seq().into_iter().filter(|layer| !layer.is_copper()).map(|layer| layer.standard_name()).collect::<Vec<_>>().join(" "))),
            ];
            found.push(Candidate { distance, uuid: pad.uuid, part: Some(f), net: Some(pad.net), row });
        }
    }
    found
}

pub(super) fn net_matches(glob: &Glob, raw: &str) -> bool {
    glob.matches(raw) || raw.contains('{') && glob.matches(&shown_net(raw))
}

pub(super) fn text_of<'a>(row: &'a [(&'static str, Cell)], field: &str) -> Option<&'a str> {
    row.iter().find(|(name, _)| *name == field).and_then(|(_, cell)| match cell {
        Cell::Text(text) => Some(text.as_str()),
        _ => None,
    })
}

pub fn row_of(engine: &Engine, names: &Names, uuid: Kiid) -> Result<Option<(Kind, Row)>, AxError> {
    let Some(item) = engine.design().board.as_ref().and_then(|_| engine.board_item(&uuid)) else { return Ok(None) };
    let board = &engine.design().board.as_ref().expect("the item is on the board").1;
    let filter = Filter::default();
    let first = |kind, rows: Vec<Candidate>| Ok(rows.into_iter().next().map(|candidate| (kind, Row(candidate.row))));
    let kind = match item {
        ItemId::Footprint(index) => return first(Kind::Part, parts(board, names, &filter, None, false, Some(index as usize), || true)),
        ItemId::Pad { footprint, pad } => return first(Kind::Pad, pads(board, &filter, None, Some((footprint as usize, pad as usize)), || true)),
        ItemId::Track(index) => {
            let track = &board.tracks[index as usize];
            let kind = match track {
                BoardTrack::Via(_) => Kind::Via,
                BoardTrack::Track(_) => Kind::Track,
            };
            return first(kind, tracks(board, &filter, None, kind, std::slice::from_ref(track), || true));
        }
        ItemId::Zone(_) => Kind::Zone,
        ItemId::Drawing(_) => Kind::Shape,
        ItemId::FpDrawing { footprint, .. } => {
            let owned = Filter { reference: Some(Glob(board.footprints[footprint as usize].reference())), ..Filter::default() };
            return first(Kind::Shape, shapes::shapes(board, &owned, None, || true).into_iter().filter(|candidate| candidate.uuid == uuid).collect());
        }
        _ => return Ok(None),
    };
    for kind in [kind].into_iter().chain((kind == Kind::Shape).then_some(Kind::Text)) {
        let row = candidates(engine, names, &Query { kind: Some(kind), ..Query::default() }, kind)?.into_iter().find(|candidate| candidate.uuid == uuid);
        if let Some(candidate) = row {
            return Ok(Some((kind, Row(candidate.row))));
        }
    }
    Ok(None)
}

pub fn net_of(track: &BoardTrack) -> i32 {
    match track {
        BoardTrack::Track(segment) => segment.net,
        BoardTrack::Via(via) => via.net,
    }
}

fn zones(board: &Board, filter: &Filter, targets: Option<&track_targets::Targets<'_>>, mut include: impl FnMut() -> bool) -> Vec<Candidate> {
    let spatial = filter.area.is_some() || targets.is_some();
    board
        .zones
        .iter()
        .filter(|zone| !filter.near.as_ref().is_some_and(|(target, _)| target.owns_item(zone.uuid, None, Some(zone.net))))
        .filter(|zone| filter.net.as_ref().is_none_or(|glob| net_matches(glob, board.net_name(zone.net))))
        .filter(|zone| filter.layer.is_none_or(|layer| zone.layers.contains(layer)))
        .filter_map(|zone| {
            let (bbox, distance) = if !spatial {
                if !include() {
                    return None;
                }
                (zone_bbox(zone), None)
            } else {
                let bbox = zone_bbox(zone);
                let distance = track_targets::keep_box(filter, targets, &bbox)?;
                if filter.near.is_none() && !include() {
                    return None;
                }
                (bbox, distance)
            };
            let row = vec![
                ("id", Cell::Text(zone.uuid.to_string())),
                ("net", Cell::Text(shown_net(board.net_name(zone.net)).into_owned())),
                ("layers", Cell::Text(zone.layers.seq().map(|layer| layer.standard_name()).collect::<Vec<_>>().join(" "))),
                ("priority", Cell::Count(zone.priority as usize)),
                ("name", Cell::Text(zone.name.clone())),
                ("keepout", Cell::Flag(zone.is_rule_area)),
                ("teardrop", Cell::Flag(zone.is_teardrop_area())),
                ("area_mm2", Cell::Number(zone.outline.iter().enumerate().map(|(index, chain)| {
                    let area = crate::pcb::shape_geom::geom_chain(chain).area(true) / 1e12;
                    if index == 0 { area } else { -area }
                }).sum())),
                ("x1", Cell::Number(mm(bbox.left().into()))),
                ("y1", Cell::Number(mm(bbox.top().into()))),
                ("x2", Cell::Number(mm(bbox.right().into()))),
                ("y2", Cell::Number(mm(bbox.bottom().into()))),
                ("points", Cell::Numbers(zone.outline.first().map_or_else(Vec::new, |chain| chain.points.iter().flat_map(|point| [mm(point.x.into()), mm(point.y.into())]).collect()))),
                ("locked", Cell::Flag(zone.locked)),
            ];
            Some(Candidate { distance, uuid: zone.uuid, part: None, net: Some(zone.net), row })
        })
        .collect()
}
