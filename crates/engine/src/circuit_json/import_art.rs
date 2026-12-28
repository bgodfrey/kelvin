use std::collections::{BTreeMap, HashMap};

use crate::geom::V2;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::padstack::Padstack;
use crate::pcb::polyline::LineChain;
use crate::pcb::shape::{FillType, LineStyle, Shape, ShapeType, Stroke};
use crate::pcb::text::{HAlign, Text, VAlign};
use crate::pcb::track::{BoardTrack, Track, Via, ViaType};
use crate::pcb::trigo::{EdaAngle, rotate_point};
use crate::pcb::units::mm_to_iu;
use crate::pcb::zone::{Zone, ZoneFill};

use super::import::{Import, point};
use super::import_pads::{position, size_of};
use super::reader::Element;

const EDGE_WIDTH: i32 = 100_000;
const THIN: i32 = 50_000;
const CIRCLE_SEGMENTS: i32 = 72;
const SAME_PLACE: i32 = 1000;

struct Hop {
    pos: V2,
    outer: i32,
    drill: i32,
    layers: Vec<PcbLayerId>,
    net: i32,
    tented: (Option<bool>, Option<bool>),
}

pub(super) fn segment_shape(layer: PcbLayerId, a: V2, b: V2, width: i32) -> Shape {
    let mut shape = Shape::new(ShapeType::Segment);
    shape.layer = layer;
    shape.base.start = a;
    shape.base.end = b;
    shape.base.stroke = Stroke::new(width, LineStyle::Solid);
    shape
}

pub(super) fn circle_shape(layer: PcbLayerId, centre: V2, radius: i32, width: i32) -> Shape {
    let mut shape = segment_shape(layer, centre, centre + V2 { x: radius, y: 0 }, width);
    shape.base.shape = ShapeType::Circle;
    shape
}

fn chain_of(points: &[V2]) -> LineChain {
    let mut chain = LineChain::default();
    points.iter().for_each(|p| chain.append(*p));
    chain.set_closed(true);
    chain
}

pub(super) fn poly_shape(layer: PcbLayerId, points: &[V2], width: i32) -> Shape {
    let mut shape = segment_shape(layer, V2::default(), V2::default(), width);
    shape.base.shape = ShapeType::Poly;
    shape.base.fill = FillType::FilledShape;
    shape.base.poly = vec![vec![chain_of(points)]];
    shape
}

pub(super) fn rectangle_corners(centre: V2, size: V2, angle: f64) -> [V2; 4] {
    let (x, y) = (size.x / 2, size.y / 2);
    [(-x, -y), (size.x - x, -y), (size.x - x, size.y - y), (-x, size.y - y)].map(|(x, y)| centre + rotate_point(V2 { x, y }, EdaAngle(angle)))
}

fn circle_points(centre: V2, radius: i32) -> Vec<V2> {
    (0..CIRCLE_SEGMENTS).map(|i| centre + rotate_point(V2 { x: radius, y: 0 }, EdaAngle(f64::from(i * 360 / CIRCLE_SEGMENTS)))).collect()
}

fn closed_lines(layer: PcbLayerId, points: &[V2], width: i32) -> Vec<Shape> {
    (0..points.len()).map(|i| (points[i], points[(i + 1) % points.len()])).filter(|(a, b)| a != b).map(|(a, b)| segment_shape(layer, a, b, width)).collect()
}

impl Import {
    pub fn draw(&mut self, component: Option<usize>, shape: Shape) {
        match component {
            Some(index) => self.footprints[index].drawings.push(Drawing::Shape(shape)),
            None => self.board.drawings.push(Drawing::Shape(shape)),
        }
    }

    fn mapped_points(&mut self, element: &mut Element, key: &str) -> Vec<V2> {
        element.points(key, &mut self.report).unwrap_or_default().into_iter().map(|(x, y)| point(x, y)).collect()
    }

    fn mapped_point(&mut self, element: &mut Element, key: &str) -> Option<V2> {
        element.point(key, &mut self.report).map(|(x, y)| point(x, y))
    }

    fn outline_rect(&mut self, element: &mut Element, angle_key: &str) -> Option<[V2; 4]> {
        let centre = self.mapped_point(element, "center");
        let size = size_of(element, "width", "height");
        Some(rectangle_corners(centre?, size?, element.degrees(angle_key).unwrap_or(0.0)))
    }

    pub fn board_outline(&mut self) {
        let boards = self.all("pcb_board");
        if boards.is_empty() {
            self.report.changed("no pcb_board: the board has no edge", "");
        }
        if boards.len() > 1 {
            self.report.changed("several pcb_board elements share one KiCad board", "");
        }
        let mut layers = self.copper;
        for mut board in boards {
            let id = board.id.clone();
            let declared = board.integer("num_layers").unwrap_or(4).clamp(1, 32) as i32;
            layers = layers.max(declared + declared % 2);
            if declared % 2 == 1 {
                self.report.changed(format!("{declared} copper layers became {}: KiCad boards have an even count", declared + 1), id.clone());
            }
            if let Some(thickness) = board.mm("thickness") {
                self.board.design.board_thickness = mm_to_iu(thickness);
            }
            if board.text("material").is_some_and(|material| material != "fr4") {
                self.report.changed("pcb_board.material other than fr4 is not stored", id.clone());
            }
            let outline = self.mapped_points(&mut board, "outline");
            let centre = self.mapped_point(&mut board, "center");
            let size = size_of(&mut board, "width", "height");
            board.text("shape");
            let corners = match (outline.len() > 2, centre, size) {
                (true, ..) => outline,
                (false, Some(centre), Some(size)) => rectangle_corners(centre, size, 0.0).to_vec(),
                _ => {
                    self.report.dropped("pcb_board: neither an outline nor a size", id);
                    Vec::new()
                }
            };
            for shape in closed_lines(EDGE_CUTS, &corners, EDGE_WIDTH) {
                self.draw(None, shape);
            }
            board.finish(&mut self.report);
        }
        self.copper = layers.max(2);
        self.board.set_copper_layer_count(self.copper);
    }

    fn cutout(&mut self, mut element: Element) {
        let shape = element.text("shape").unwrap_or_default();
        let component = element.text("pcb_component_id").and_then(|c| self.components.get(&c).copied());
        let shapes = match shape.as_str() {
            "rect" => {
                if element.mm("corner_radius").is_some_and(|r| r > 0.0) {
                    self.report.changed("cutout corner radius: the corners are sharp", element.id.clone());
                }
                self.outline_rect(&mut element, "rotation").map(|corners| closed_lines(EDGE_CUTS, &corners, EDGE_WIDTH))
            }
            "circle" => self.mapped_point(&mut element, "center").zip(element.mm("radius")).map(|(c, r)| vec![circle_shape(EDGE_CUTS, c, mm_to_iu(r), EDGE_WIDTH)]),
            "polygon" => Some(closed_lines(EDGE_CUTS, &self.mapped_points(&mut element, "points"), EDGE_WIDTH)),
            _ => None,
        };
        let Some(shapes) = shapes.filter(|shapes| !shapes.is_empty()) else { return self.skip(&element, "unsupported shape") };
        for shape in shapes {
            self.draw(component, shape);
        }
        element.finish(&mut self.report);
    }

    fn art_layer(&mut self, element: &mut Element, family: &str) -> PcbLayerId {
        let name = element.layer("layer");
        let back = name.as_deref() == Some("bottom");
        if !back && name.as_deref().is_some_and(|name| name != "top") {
            self.report.changed(format!("{} on an inner layer was drawn on the front", element.kind), element.id.clone());
        }
        match (family, back) {
            ("silkscreen", false) => F_SILKS,
            ("silkscreen", true) => B_SILKS,
            ("fabrication_note", false) => F_FAB,
            ("fabrication_note", true) => B_FAB,
            ("courtyard", false) => F_CRTYD,
            ("courtyard", true) => B_CRTYD,
            _ => CMTS_USER,
        }
    }

    fn drawing(&mut self, mut element: Element, family: &str, form: &str) {
        let layer = self.art_layer(&mut element, family);
        let component = element.text("pcb_component_id").and_then(|c| self.components.get(&c).copied());
        let width = element.mm("stroke_width").map(mm_to_iu).unwrap_or(THIN);
        let filled = element.flag("is_filled").unwrap_or(false);
        let shapes: Vec<Shape> = match form {
            "path" | "line" => {
                let points = if form == "line" && !element.keys().iter().any(|k| k == "route") {
                    let ends = (element.mm("x1"), element.mm("y1"), element.mm("x2"), element.mm("y2"));
                    match ends {
                        (Some(x1), Some(y1), Some(x2), Some(y2)) => vec![point(x1, y1), point(x2, y2)],
                        _ => Vec::new(),
                    }
                } else {
                    self.mapped_points(&mut element, "route")
                };
                let dot = points.len() > 1 && points.iter().all(|p| *p == points[0]);
                points.windows(2).filter(|p| dot || p[0] != p[1]).take(if dot { 1 } else { usize::MAX }).map(|p| segment_shape(layer, p[0], p[1], width)).collect()
            }
            "rect" => self.outline_rect(&mut element, "ccw_rotation").map_or_else(Vec::new, |corners| {
                if filled { vec![poly_shape(layer, &corners, width)] } else { closed_lines(layer, &corners, width) }
            }),
            "circle" => self.mapped_point(&mut element, "center").zip(element.mm("radius")).map_or_else(Vec::new, |(c, r)| {
                let mut circle = circle_shape(layer, c, mm_to_iu(r), width);
                if filled {
                    circle.base.fill = FillType::FilledShape;
                }
                vec![circle]
            }),
            "outline" => closed_lines(layer, &self.mapped_points(&mut element, "outline"), width),
            "polygon" => {
                let points = self.mapped_points(&mut element, "points");
                if filled && points.len() > 2 { vec![poly_shape(layer, &points, width)] } else { closed_lines(layer, &points, width) }
            }
            _ => Vec::new(),
        };
        if element.flag("has_stroke") == Some(false) || element.flag("is_stroke_dashed") == Some(true) {
            self.report.changed(format!("{}: drawn with a solid stroke", element.kind), element.id.clone());
        }
        if shapes.is_empty() {
            return self.skip(&element, "unusable geometry");
        }
        for shape in shapes {
            self.draw(component, shape);
        }
        element.finish(&mut self.report);
    }

    fn lettering(&mut self, mut element: Element, family: &str) {
        let layer = self.art_layer(&mut element, family);
        let component = element.text("pcb_component_id").and_then(|c| self.components.get(&c).copied());
        let content = element.text("text");
        let anchor = self.mapped_point(&mut element, "anchor_position");
        let (Some(content), Some(at)) = (content, anchor) else { return self.skip(&element, "no text or position") };
        let size = mm_to_iu(element.mm("font_size").unwrap_or(0.2));
        let mut text = Text::new_on_board();
        text.layer = layer;
        text.base.text = content;
        text.base.pos = at;
        text.base.size = V2 { x: size, y: size };
        text.base.stroke_width = size / 8;
        text.base.set_text_angle(EdaAngle(element.degrees("ccw_rotation").unwrap_or(0.0)).normalized());
        text.base.mirrored = element.flag("is_mirrored").unwrap_or(false) || layer.is_back();
        text.knockout = element.flag("is_knockout").unwrap_or(false);
        let alignment = element.text("anchor_alignment").unwrap_or_else(|| "center".to_owned());
        text.base.v_align = if alignment.starts_with("top") {
            VAlign::Top
        } else if alignment.starts_with("bottom") {
            VAlign::Bottom
        } else {
            VAlign::Center
        };
        text.base.h_align = if alignment.ends_with("left") {
            HAlign::Left
        } else if alignment.ends_with("right") {
            HAlign::Right
        } else {
            HAlign::Center
        };
        if element.text("font").is_some() {
            self.report.changed("text uses KiCad's stroke font", element.id.clone());
        }
        match component {
            Some(index) => self.footprints[index].drawings.push(Drawing::Text(Box::new(text))),
            None => self.board.drawings.push(Drawing::Text(Box::new(text))),
        }
        element.finish(&mut self.report);
    }

    pub fn graphics(&mut self) {
        for element in self.all("pcb_cutout") {
            self.cutout(element);
        }
        for family in ["silkscreen", "fabrication_note", "courtyard", "note"] {
            for form in ["path", "line", "rect", "circle", "outline", "polygon"] {
                for element in self.all(&format!("pcb_{family}_{form}")) {
                    self.drawing(element, family, form);
                }
            }
            for element in self.all(&format!("pcb_{family}_text")) {
                self.lettering(element, family);
            }
        }
    }

    fn connection(&self, element: &mut Element) -> Option<i32> {
        let by_net = self.nets.code("n", element.text("source_net_id").as_deref());
        let by_trace = self.nets.code("t", element.text("source_trace_id").as_deref());
        let by_key = self.nets.code("k", element.text("subcircuit_connectivity_map_key").as_deref());
        let name = element.text("connection_name");
        let by_name = || name.iter().flat_map(|name| name.split("__")).find_map(|part| self.nets.code("n", Some(part)).or_else(|| self.nets.code("t", Some(part))));
        by_net.or(by_trace).or(by_key).or_else(by_name)
    }

    fn via(&mut self, hop: &Hop) {
        let mut via = Via::new();
        via.pos = hop.pos;
        via.net = hop.net;
        let rank = |layer: &PcbLayerId| if *layer == B_CU { i32::MAX } else { layer.0 };
        let top = hop.layers.iter().copied().min_by_key(rank).unwrap_or(F_CU);
        let bottom = hop.layers.iter().copied().max_by_key(rank).unwrap_or(B_CU);
        via.via_type = match (top == F_CU, bottom == B_CU) {
            (true, true) => ViaType::Through,
            (false, false) => ViaType::Buried,
            _ => ViaType::Blind,
        };
        let padstack: &mut Padstack = &mut via.padstack;
        padstack.drill.size = V2 { x: hop.drill, y: hop.drill };
        padstack.drill.start = top;
        padstack.drill.end = bottom;
        padstack.copper_layer_mut(F_CU).shape.size = V2 { x: hop.outer, y: hop.outer };
        padstack.front_mask = hop.tented.0;
        padstack.back_mask = hop.tented.1;
        self.board.tracks.push(BoardTrack::Via(via));
    }

    fn vias(&mut self, traces: &HashMap<String, i32>) -> Vec<V2> {
        let mut placed = Vec::new();
        for mut element in self.all("pcb_via") {
            let Some(pos) = position(&mut element) else {
                self.skip(&element, "no position");
                continue;
            };
            let outer = mm_to_iu(element.mm("outer_diameter").unwrap_or(0.6));
            let drill = mm_to_iu(element.mm("hole_diameter").unwrap_or(0.25));
            let mut names = element.layers("layers").unwrap_or_default();
            for key in ["from_layer", "to_layer", "topmost_drill_layer", "bottommost_drill_layer"] {
                names.extend(element.layer(key));
            }
            let layers: Vec<PcbLayerId> = names.iter().filter_map(|name| self.copper_layer(name)).collect();
            if layers.len() < names.len() {
                self.report.changed("via names a layer the board does not have", element.id.clone());
            }
            let trace = element.text("pcb_trace_id");
            let net = self.connection(&mut element).or_else(|| traces.get(&trace?).copied()).unwrap_or(0);
            if net == 0 {
                self.report.changed("via without a net", element.id.clone());
            }
            element.flag("through_hole");
            let tented = element.flag("is_tented");
            let front = element.flag("tented_on_top").or(tented);
            let back = element.flag("tented_on_bottom").or(tented);
            self.via(&Hop { pos, outer, drill, layers, net, tented: (front, back) });
            placed.push(pos);
            element.finish(&mut self.report);
        }
        placed
    }

    fn route(&mut self, mut trace: Element, nets: &mut HashMap<String, i32>, hops: &mut Vec<Hop>) {
        let id = trace.id.clone();
        let mut net = self.connection(&mut trace);
        let Some(points) = trace.objects("route") else { return self.skip(&trace, "no route") };
        struct Step {
            at: Option<V2>,
            end: Option<V2>,
            enter: Option<PcbLayerId>,
            leave: Option<PcbLayerId>,
            width: Option<i32>,
            via: Option<(i32, i32, Option<bool>, Option<bool>)>,
        }
        let mut steps = Vec::new();
        for mut step in points {
            let kind = step.text("route_type").unwrap_or_else(|| "wire".to_owned());
            let width = step.mm("width").map(mm_to_iu);
            let ports = [step.text("start_pcb_port_id"), step.text("end_pcb_port_id")];
            for port in ports.into_iter().flatten() {
                let source = self.ports.get(&port).map(|p| p.source_id.clone());
                net = net.or_else(|| self.nets.code("p", source.as_deref()));
            }
            steps.push(match kind.as_str() {
                "through_pad" => {
                    let at = self.mapped_point(&mut step, "start");
                    let end = self.mapped_point(&mut step, "end");
                    let enter = step.layer("start_layer").and_then(|l| self.copper_layer(&l));
                    let leave = step.layer("end_layer").and_then(|l| self.copper_layer(&l));
                    self.report.changed("route through a pad: no track is drawn inside the pad", id.clone());
                    step.text("pcb_smtpad_id");
                    step.text("pcb_plated_hole_id");
                    Step { at, end, enter, leave, width, via: None }
                }
                "via" => {
                    let at = position(&mut step);
                    let enter = step.layer("from_layer").and_then(|l| self.copper_layer(&l));
                    let leave = step.layer("to_layer").and_then(|l| self.copper_layer(&l));
                    let outer = step.mm("outer_diameter").or_else(|| step.mm("via_diameter")).unwrap_or(0.6);
                    let drill = step.mm("hole_diameter").or_else(|| step.mm("via_hole_diameter")).unwrap_or(0.25);
                    let size = (mm_to_iu(outer), mm_to_iu(drill), step.flag("tented_on_top"), step.flag("tented_on_bottom"));
                    Step { at, end: at, enter, leave, width, via: Some(size) }
                }
                _ => {
                    let at = position(&mut step);
                    let layer = step.layer("layer").and_then(|l| self.copper_layer(&l));
                    Step { at, end: at, enter: layer, leave: layer, width, via: None }
                }
            });
            step.finish(&mut self.report);
        }
        let net = net.unwrap_or(0);
        nets.insert(id.clone(), net);
        if net == 0 {
            self.report.changed("trace without a net", id.clone());
        }
        let mut last: Option<(V2, Option<PcbLayerId>, Option<i32>)> = None;
        for step in steps {
            let (Some(at), Some(end)) = (step.at, step.end) else {
                self.report.dropped("pcb_trace.route: point without a position", id.clone());
                last = None;
                continue;
            };
            if let Some((from, layer, width)) = last
                && from != at
            {
                let layer = layer.or(step.enter);
                match (layer, width.or(step.width)) {
                    (Some(layer), Some(width)) if step.enter.is_none_or(|enter| enter == layer) && width > 0 => {
                        self.board.tracks.push(BoardTrack::Track(Track { start: from, mid: None, end: at, width, layer, has_solder_mask: false, local_solder_mask_margin: None, net, locked: false, uuid: crate::kiid::Kiid::random() }));
                    }
                    _ => self.report.dropped("pcb_trace.route: segment without one known layer and width", id.clone()),
                }
            }
            if let Some((outer, drill, front, back)) = step.via {
                let layers = step.enter.into_iter().chain(step.leave).collect();
                hops.push(Hop { pos: at, outer, drill, layers, net, tented: (front, back) });
            }
            last = Some((end, step.leave.or(last.and_then(|l| l.1)), step.width.or(last.and_then(|l| l.2))));
        }
        trace.finish(&mut self.report);
    }

    fn zone(&mut self, outlines: Vec<LineChain>, layers: Lset) -> Zone {
        let mut zone = Zone::new();
        zone.layers = layers;
        zone.outline = outlines;
        zone
    }

    fn pour(&mut self, mut element: Element) {
        let shape = element.text("shape").unwrap_or_default();
        let Some(layer) = element.layer("layer").and_then(|l| self.copper_layer(&l)) else { return self.skip(&element, "layer is missing or not on this board") };
        let mut rings: Vec<Vec<V2>> = Vec::new();
        match shape.as_str() {
            "rect" => rings.extend(self.outline_rect(&mut element, "rotation").map(|c| c.to_vec())),
            "polygon" => rings.push(self.mapped_points(&mut element, "points")),
            "brep" => {
                if let Some(mut brep) = element.object("brep_shape") {
                    let mut found = Vec::new();
                    found.extend(brep.object("outer_ring"));
                    found.extend(brep.objects("inner_rings").unwrap_or_default());
                    for mut ring in found {
                        let vertices = ring.objects("vertices").unwrap_or_default();
                        let mut points = Vec::new();
                        for mut vertex in vertices {
                            points.extend(position(&mut vertex));
                            if vertex.mm("bulge").is_some_and(|b| b != 0.0) {
                                self.report.changed("copper pour arc drawn as a straight edge", element.id.clone());
                            }
                        }
                        rings.push(points);
                    }
                    brep.finish(&mut self.report);
                }
            }
            _ => {}
        }
        if rings.first().is_none_or(|ring| ring.len() < 3) {
            return self.skip(&element, "unusable outline");
        }
        rings.retain(|ring| ring.len() > 2);
        let mut set = ShapePolySet::new();
        for (index, ring) in rings.iter().enumerate() {
            let mut chain = ShapeLineChain::new();
            ring.iter().for_each(|p| chain.append(*p, false));
            chain.set_closed(true);
            if index == 0 {
                set.add_outline(&chain);
            } else {
                set.add_hole(&chain, 0);
            }
        }
        set.fracture(true);
        let fills: Vec<LineChain> = (0..set.outline_count()).map(|i| chain_of(set.coutline(i).cpoints())).collect();
        let outlines = rings.iter().map(|ring| chain_of(ring)).collect();
        let mut zone = self.zone(outlines, Lset::of(&[layer]));
        zone.net = self.connection(&mut element).unwrap_or(0);
        zone.min_thickness = mm_to_iu(0.1);
        zone.is_filled = true;
        zone.fills = BTreeMap::from([(layer, ZoneFill { outlines: fills, islands: Default::default() })]);
        if element.flag("covered_with_solder_mask") == Some(false) {
            self.report.changed("exposed copper pour: no solder mask opening was drawn", element.id.clone());
        }
        self.report.changed("copper pour kept as a filled zone; a refill in KiCad recomputes it with zone rules", element.id.clone());
        self.board.zones.push(zone.into());
        element.finish(&mut self.report);
    }

    fn keepout(&mut self, mut element: Element) {
        let shape = element.text("shape").unwrap_or_default();
        let outline = match shape.as_str() {
            "rect" => self.outline_rect(&mut element, "rotation").map(|c| c.to_vec()),
            "circle" => self.mapped_point(&mut element, "center").zip(element.mm("radius")).map(|(c, r)| circle_points(c, mm_to_iu(r))),
            "outline" => Some(self.mapped_points(&mut element, "outline")),
            _ => None,
        };
        let names = element.strings("layers").unwrap_or_default();
        let layers: Vec<PcbLayerId> = names.iter().filter_map(|name| self.copper_layer(name)).collect();
        if layers.len() < names.len() {
            self.report.changed("keepout names a layer the board does not have", element.id.clone());
        }
        let Some(outline) = outline.filter(|o| o.len() > 2 && !layers.is_empty()) else { return self.skip(&element, "unusable outline or layers") };
        if shape == "circle" {
            self.report.changed("round keepout became a polygon", element.id.clone());
        }
        if shape == "outline" && element.mm("stroke_width").is_some() {
            self.report.changed("outline keepout covers the whole enclosed area", element.id.clone());
        }
        let mut zone = self.zone(vec![chain_of(&outline)], Lset::of(&layers));
        zone.is_rule_area = true;
        let traces = element.flag("allow_traces").unwrap_or(false);
        let placements = element.flag("allow_placements").unwrap_or(false);
        zone.do_not_allow_tracks = !traces;
        zone.do_not_allow_vias = !traces;
        zone.do_not_allow_pads = !placements;
        zone.do_not_allow_footprints = !placements;
        zone.do_not_allow_zone_fills = true;
        self.board.zones.push(zone.into());
        element.finish(&mut self.report);
    }

    pub fn copper_items(&mut self) {
        let mut nets = HashMap::new();
        let mut hops = Vec::new();
        for trace in self.all("pcb_trace") {
            self.route(trace, &mut nets, &mut hops);
        }
        let mut placed = self.vias(&nets);
        for hop in hops {
            if !placed.iter().any(|v| (v.x - hop.pos.x).abs() <= SAME_PLACE && (v.y - hop.pos.y).abs() <= SAME_PLACE) {
                self.via(&hop);
                placed.push(hop.pos);
            }
        }
        for element in self.all("pcb_copper_pour") {
            self.pour(element);
        }
        for element in self.all("pcb_keepout") {
            self.keepout(element);
        }
    }
}
