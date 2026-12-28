use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::geom::V2;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::pcb::board::Board;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::shape::ShapeType;
use crate::pcb::track::{BoardTrack, Track, Via};

use super::audit::audit;
use super::report::Report;
use super::report::Category;
use super::{Error, ORIGIN};

const INNER_LAYERS: usize = 8;

const ARC_ERROR: i32 = 5000;

pub(super) struct Export<'a> {
    pub board: &'a Board,
    pub report: Report,
    pub elements: Vec<Value>,
    counters: BTreeMap<&'static str, usize>,
    pub net_ports: BTreeMap<i32, Vec<String>>,
}

pub(super) fn mm(value: i32) -> f64 {
    f64::from(value) / 1e6
}

pub(super) fn net_id(code: i32) -> Option<String> {
    (code > 0).then(|| format!("source_net_{code}"))
}

pub(super) fn trace_id(code: i32) -> Option<String> {
    (code > 0).then(|| format!("source_trace_{code}"))
}

impl Export<'_> {
    pub fn xy(&self, p: V2) -> (f64, f64) {
        (f64::from(p.x - ORIGIN.x) / 1e6, f64::from(ORIGIN.y - p.y) / 1e6)
    }

    pub fn point(&self, p: V2) -> Value {
        let (x, y) = self.xy(p);
        json!({ "x": x, "y": y })
    }

    pub fn points(&self, points: &[V2]) -> Value {
        Value::Array(points.iter().map(|p| self.point(*p)).collect())
    }

    pub fn next_id(&mut self, kind: &'static str) -> String {
        let next = self.counters.entry(kind).or_default();
        let id = format!("{kind}_{next}");
        *next += 1;
        id
    }

    pub fn push(&mut self, kind: &'static str, fields: Value) -> String {
        let id = self.next_id(kind);
        let mut element = Map::new();
        element.insert("type".to_owned(), json!(kind));
        element.insert(format!("{kind}_id"), json!(id));
        if let Value::Object(fields) = fields {
            element.extend(fields.into_iter().filter(|(_, value)| !value.is_null()));
        }
        self.elements.push(Value::Object(element));
        id
    }

    pub fn copper_name(&self, layer: PcbLayerId) -> Option<String> {
        let stack = self.board.enabled_layers.cu_stack();
        let at = stack.iter().position(|l| *l == layer)?;
        match layer {
            F_CU => Some("top".to_owned()),
            B_CU => Some("bottom".to_owned()),
            _ => (at <= INNER_LAYERS).then(|| format!("inner{at}")),
        }
    }

    fn outline(&mut self) {
        let (closed, set) = board_polygon_outlines(self.board, false);
        let edges = self.board.drawings.iter().chain(self.board.footprints.iter().flat_map(|f| f.drawings.iter())).filter_map(|d| match d {
            Drawing::Shape(shape) if shape.layer == EDGE_CUTS => Some(shape),
            _ => None,
        });
        let curved: Vec<String> = edges.filter(|s| !matches!(s.base.shape, ShapeType::Segment | ShapeType::Rectangle | ShapeType::Poly)).map(|s| s.uuid.to_string()).collect();
        for id in curved {
            self.report.changed("curved board edge exported as straight segments", id);
        }
        let points = |chain: &ShapeLineChain| chain.cpoints().to_vec();
        let mut outlines = if closed { (0..set.outline_count()).map(|i| (points(set.coutline(i)), (0..set.hole_count(i)).map(|h| points(set.chole(i, h))).collect::<Vec<_>>())).collect() } else { Vec::new() }.into_iter();
        let first: Option<(Vec<V2>, Vec<Vec<V2>>)> = outlines.next();
        if first.is_none() {
            self.report.dropped("board outline: Edge.Cuts is not a closed shape", "");
        }
        for _ in outlines {
            self.report.dropped("board outline: only the first of several boards is exported", "");
        }
        let (outline, holes) = first.unwrap_or_default();
        let low = outline.iter().fold(None, |a: Option<V2>, p| Some(a.map_or(*p, |a| V2 { x: a.x.min(p.x), y: a.y.min(p.y) })));
        let high = outline.iter().fold(None, |a: Option<V2>, p| Some(a.map_or(*p, |a| V2 { x: a.x.max(p.x), y: a.y.max(p.y) })));
        let size = low.zip(high);
        let centre = size.map_or(ORIGIN, |(a, b)| V2 { x: a.x + (b.x - a.x) / 2, y: a.y + (b.y - a.y) / 2 });
        let fields = json!({
            "center": self.point(centre),
            "width": size.map(|(a, b)| mm(b.x - a.x)),
            "height": size.map(|(a, b)| mm(b.y - a.y)),
            "outline": (!outline.is_empty()).then(|| self.points(&outline)),
            "num_layers": self.board.copper_layer_count,
            "thickness": mm(self.board.design.board_thickness),
            "material": "fr4",
        });
        self.push("pcb_board", fields);
        for hole in holes {
            let fields = json!({ "shape": "polygon", "points": self.points(&hole) });
            self.push("pcb_cutout", fields);
        }
    }

    fn via(&mut self, via: &Via) {
        let stack = self.board.enabled_layers.cu_stack();
        let at = |layer| stack.iter().position(|l| *l == layer);
        let (start, end) = (at(via.padstack.drill.start).unwrap_or(0), at(via.padstack.drill.end).unwrap_or(stack.len() - 1));
        let span: Vec<String> = stack[start.min(end)..=start.max(end)].iter().filter_map(|l| self.copper_name(*l)).collect();
        if [start, end].iter().any(|l| self.copper_name(stack[*l]).is_none()) {
            return self.report.dropped("via ending on a copper layer Circuit JSON cannot name", via.uuid.to_string());
        }
        let (x, y) = self.xy(via.pos);
        let fields = json!({
            "x": x,
            "y": y,
            "outer_diameter": mm(via.padstack.copper_layer(F_CU).shape.size.x),
            "hole_diameter": mm(via.drill_value(&self.board.legacy, self.board.net_name(via.net))),
            "layers": span,
            "from_layer": span.first(),
            "to_layer": span.last(),
            "source_net_id": net_id(via.net),
            "source_trace_id": trace_id(via.net),
            "tented_on_top": via.padstack.front_mask,
            "tented_on_bottom": via.padstack.back_mask,
        });
        self.push("pcb_via", fields);
    }

    fn track(&mut self, track: &Track) {
        let Some(layer) = self.copper_name(track.layer) else {
            return self.report.dropped("track on a copper layer that is not enabled or that Circuit JSON cannot name", track.uuid.to_string());
        };
        if track.start == track.end && track.mid.is_none() {
            return self.report.dropped("zero-length track", track.uuid.to_string());
        }
        let points = match track.mid {
            Some(mid) => {
                self.report.changed("arc track exported as straight segments", track.uuid.to_string());
                crate::pcb::polyline::ShapeArc::new(track.start, mid, track.end).convert_to_polyline(ARC_ERROR)
            }
            None => vec![track.start, track.end],
        };
        let route: Vec<Value> = points
            .iter()
            .map(|p| {
                let (x, y) = self.xy(*p);
                json!({ "route_type": "wire", "x": x, "y": y, "width": mm(track.width), "layer": layer })
            })
            .collect();
        self.push("pcb_trace", json!({ "route": route, "source_trace_id": trace_id(track.net) }));
    }

    fn netlist(&mut self) {
        for code in 1..self.board.nets.len() as i32 {
            let net = format!("source_net_{code}");
            let name = self.board.net_name(code);
            self.elements.push(json!({ "type": "source_net", "source_net_id": net, "name": name, "member_source_group_ids": [] }));
            let ports = self.net_ports.remove(&code).unwrap_or_default();
            self.elements.push(json!({ "type": "source_trace", "source_trace_id": format!("source_trace_{code}"), "connected_source_port_ids": ports, "connected_source_net_ids": [net] }));
        }
    }
}

pub fn export(source: &str) -> Result<(Value, Report), Error> {
    let board = crate::pcb::parse_board(source).map_err(|error| Error::Board(error.to_string()))?;
    let mut report = Report::default();
    audit(source, &mut report)?;
    let mut export = Export { board: &board, report, elements: Vec::new(), counters: BTreeMap::new(), net_ports: BTreeMap::new() };
    let origin = board.design.aux_origin;
    if origin != V2::default() {
        export.report.add(Category::Field, format!("board file: drill/place origin ({}, {}) mm", mm(origin.x), mm(origin.y)), "");
    }
    for layer in board.enabled_layers.cu_stack() {
        if export.copper_name(layer).is_none() {
            export.report.dropped("copper layer beyond inner8, which Circuit JSON cannot name: nothing on it is exported", board.layer_name(layer));
        }
    }
    export.outline();
    for footprint in &board.footprints {
        export.footprint(footprint);
    }
    export.netlist();
    for track in board.tracks.iter() {
        match track {
            BoardTrack::Track(track) => export.track(track),
            BoardTrack::Via(via) => export.via(via),
        }
    }
    for zone in &board.zones {
        export.zone(zone);
    }
    for drawing in board.drawings.iter() {
        export.drawing(drawing, None);
    }
    Ok((Value::Array(export.elements), export.report))
}
