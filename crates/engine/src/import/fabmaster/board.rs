// Port of KiCad 10.0.8 pcbnew/pcb_io/fabmaster/import_fabmaster.cpp: isRuleAreaClass, loadZones, setupText,
// createComponentsFromOrphanPins, loadLayers, loadVias, loadNets, loadEtch, loadShapePolySet, traceIsOpen,
// createBoardItems, loadPolygon, loadZone, loadOutline, loadGraphics, orderZones and LoadBoard.

use std::collections::{BTreeMap, HashMap};

use crate::core::pcb_transform::{FlipContext, Opposites};
use crate::geom::eda_angle::EdaAngle as GeomAngle;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::shape_utils::{add_hole_if_valid, make_cross_segments};
use crate::geom::V2;
use crate::import::common::board::{line_thickness, set_layer_name};
use crate::import::common::chain::line_chain;
use crate::import::common::wx_log::WxLog;
use crate::import::easyeda::common::set_poly_shape;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::group::Group;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::shape::{FillType, LineStyle, Shape, ShapeType, Stroke};
use crate::pcb::text::{clamp_text_size, Text, VAlign};
use crate::pcb::track::{BoardTrack, Track, Via, ViaType};
use crate::pcb::trigo::{EdaAngle, ANGLE_180, ANGLE_90};
use crate::pcb::units::mm_to_iu;
use crate::pcb::zone::{Zone, ZoneConnection};
use crate::pcb::zone_utils::auto_assign_zone_priorities;

use super::model::{wx, Component, FabmasterLayer, Fabmaster, GraphicElement, GraphicItem, GraphicShape, GraphicText, Trace};

pub type NetsByName = HashMap<String, i32>;

pub fn is_pcb_layer(layer: PcbLayerId) -> bool {
    layer.0 >= F_CU.0 && layer.0 < PCB_LAYER_ID_COUNT
}

fn is_silk(layer: PcbLayerId) -> bool {
    layer == F_SILKS || layer == B_SILKS
}

fn is_rule_area_class(class: &[u8]) -> bool {
    matches!(class, b"ROUTE KEEPOUT" | b"VIA KEEPOUT" | b"PACKAGE KEEPOUT" | b"ROUTE KEEPIN" | b"PACKAGE KEEPIN" | b"CONSTRAINT REGION")
}

fn tech_and_user_mask() -> Lset {
    Lset::of(&[
        F_ADHES, B_ADHES, F_PASTE, B_PASTE, F_SILKS, B_SILKS, F_MASK, B_MASK, F_CRTYD, B_CRTYD, F_FAB, B_FAB, DWGS_USER, CMTS_USER,
        ECO1_USER, ECO2_USER, EDGE_CUTS, MARGIN,
    ])
}

fn zone_layer(zone: &Zone) -> PcbLayerId {
    if zone.layers.count() == 1 { zone.first_layer() } else { UNDEFINED_LAYER }
}

fn format_point(point: V2) -> String {
    format!("( xy {} {} )", point.x, point.y)
}

fn shape_stroke(width: i32, layer: PcbLayerId) -> Stroke {
    if width.max(0) == 0 { Stroke::new(line_thickness(layer), LineStyle::Default) } else { Stroke::new(width, LineStyle::Solid) }
}

pub fn setup_text(item: &GraphicItem, gtext: &GraphicText, layer: PcbLayerId, text: &mut Text, opposites: &Opposites, mirror_point: Option<V2>) {
    let base = &mut text.base;
    base.h_align = gtext.orient;
    base.keep_upright = false;
    let mut angle = EdaAngle(gtext.rotation);
    angle.normalize180();
    if let Some(mirror_point) = mirror_point {
        text.layer = opposites.flip(layer);
        base.pos = V2::new(item.start_x, 2 * mirror_point.y - (item.start_y - gtext.height / 2));
        base.mirrored = !gtext.mirror;
        base.set_text_angle(-angle + ANGLE_180);
    } else {
        text.layer = layer;
        base.pos = V2::new(item.start_x, item.start_y - gtext.height / 2);
        base.mirrored = gtext.mirror;
        base.set_text_angle(angle);
    }
    if angle.0.abs() >= ANGLE_90.0 {
        base.v_align = VAlign::Bottom;
    }
    base.text = wx(&gtext.text);
    base.italic = gtext.ital;
    base.stroke_width = gtext.thickness;
    base.size.y = clamp_text_size(gtext.height);
    base.size.x = clamp_text_size(item.width);
}

pub fn load_shape_poly_set(element: &GraphicElement) -> ShapePolySet {
    let mut poly = ShapePolySet::new();
    let mut hole = -1;
    poly.new_outline();
    for seg in element.iter() {
        if seg.subseq != 0 {
            hole = poly.add_hole(&ShapeLineChain::new(), -1);
        }
        match &seg.shape {
            GraphicShape::Line { end_x, end_y } => {
                if poly.vertex_count(0, hole) == 0 {
                    poly.append_xy(seg.start_x, seg.start_y, 0, hole, false);
                }
                poly.append_xy(*end_x, *end_y, 0, hole, false);
            }
            GraphicShape::Arc(arc) | GraphicShape::Circle(arc) => {
                poly.append_arc(&arc.result, 0, hole, None);
            }
            _ => {}
        }
    }
    poly
}

fn trace_is_open(line: &Trace) -> bool {
    let mut items = line.segment.iter();
    let Some(first) = items.next() else { return true };
    let mut last = None;
    let mut have_multiple_subseqs = false;
    for item in items {
        if item.subseq == first.subseq {
            last = Some(item);
        } else {
            have_multiple_subseqs = true;
            break;
        }
    }
    let Some(last) = last else {
        return !(matches!(first.shape, GraphicShape::Circle(_)) && have_multiple_subseqs);
    };
    let end = match &last.shape {
        GraphicShape::Line { end_x, end_y } => Some(V2::new(*end_x, *end_y)),
        GraphicShape::Arc(arc) => Some(V2::new(arc.end_x, arc.end_y)),
        _ => None,
    };
    end != Some(V2::new(first.start_x, first.start_y))
}

fn create_board_items(layer: PcbLayerId, graphic: &GraphicItem, opposites: &Opposites, max_error: i32) -> Vec<Drawing> {
    let shape = |kind: ShapeType| {
        let mut shape = Shape::new(kind);
        shape.base.stroke = shape_stroke(graphic.width, layer);
        shape
    };
    let mut items = Vec::new();
    match &graphic.shape {
        GraphicShape::Text(src) => {
            let mut text = Text::new_on_board();
            setup_text(graphic, src, layer, &mut text, opposites, None);
            items.push(Drawing::Text(Box::new(text)));
        }
        GraphicShape::Cross { size_x, size_y } => {
            let centre = V2::new(graphic.start_x, graphic.start_y);
            for seg in make_cross_segments(centre, V2::new(*size_x, *size_y), GeomAngle::degrees(0.0)) {
                let mut line = shape(ShapeType::Segment);
                line.base.start = seg.a;
                line.base.end = seg.b;
                items.push(Drawing::Shape(line));
            }
        }
        GraphicShape::Line { end_x, end_y } => {
            let mut line = shape(ShapeType::Segment);
            line.base.start = V2::new(graphic.start_x, graphic.start_y);
            line.base.end = V2::new(*end_x, *end_y);
            items.push(Drawing::Shape(line));
        }
        GraphicShape::Arc(src) => {
            let mut arc = shape(ShapeType::Arc);
            arc.base.set_arc_geometry(src.result.p0(), src.result.arc_mid(), src.result.p1());
            items.push(Drawing::Shape(arc));
        }
        GraphicShape::Circle(src) => {
            let mut circle = shape(ShapeType::Circle);
            circle.base.start = V2::new(src.center_x, src.center_y);
            circle.base.end = circle.base.start + V2::new(src.radius, 0);
            items.push(Drawing::Shape(circle));
        }
        GraphicShape::Rectangle { end_x, end_y, fill } => {
            let mut rect = shape(ShapeType::Rectangle);
            rect.base.start = V2::new(graphic.start_x, graphic.start_y);
            rect.base.end = V2::new(*end_x, *end_y);
            rect.base.fill = if *fill { FillType::FilledShape } else { FillType::NoFill };
            items.push(Drawing::Shape(rect));
        }
        GraphicShape::Polygon { pts } => {
            let mut polygon = shape(ShapeType::Poly);
            let mut points = ShapePolySet::new();
            points.new_outline();
            for p in pts {
                points.append(*p, -1, -1);
            }
            set_poly_shape(&mut polygon.base, &points);
            items.push(Drawing::Shape(polygon));
        }
        GraphicShape::Oblong { oblong_x, size_x, size_y } => {
            let centre = V2::new(graphic.start_x, graphic.start_y);
            let (width, start) = if *oblong_x {
                (*size_y, centre - V2::new((size_x - size_y) / 2, 0))
            } else {
                (*size_x, centre - V2::new(0, (size_y - size_x) / 2))
            };
            let mut poly = ShapePolySet::new();
            ShapeSegment::new(start, centre - (start - centre), width).transform_to_polygon(&mut poly, max_error, ErrorLoc::Inside);
            let mut oblong = shape(ShapeType::Poly);
            set_poly_shape(&mut oblong.base, &poly);
            items.push(Drawing::Shape(oblong));
        }
    }
    for item in &mut items {
        match item {
            Drawing::Shape(shape) => shape.set_layer(layer),
            Drawing::Text(text) => text.layer = layer,
            _ => unreachable!("a graphic makes shapes and texts"),
        }
    }
    items
}

fn add_board_items(board: &mut Board, items: Vec<Drawing>) {
    if items.len() > 1 {
        let members = items.iter().map(Drawing::uuid).collect();
        board.groups.push(Group { name: String::new(), uuid: Kiid::random(), locked: false, lib_id: None, members });
    }
    board.drawings.extend(items);
}

fn set_zone_net_code(zone: &mut Zone, net: i32) {
    zone.net = if zone.is_on_copper_layer() { net } else { 0 };
}

fn board_poly(layer: PcbLayerId, poly: &ShapePolySet, stroke: Stroke) -> Shape {
    let mut shape = Shape::new(ShapeType::Poly);
    shape.set_layer(layer);
    set_poly_shape(&mut shape.base, poly);
    shape.base.stroke = stroke;
    if is_silk(layer) {
        shape.base.fill = FillType::FilledShape;
    }
    shape
}

impl Fabmaster {
    fn load_nets(&self, board: &mut Board) -> NetsByName {
        let mut nets: NetsByName = board.nets.iter().enumerate().map(|(code, name)| (name.clone(), code as i32)).collect();
        for net in &self.netnames {
            let name = wx(net);
            if !nets.contains_key(&name) {
                nets.insert(name.clone(), board.nets.len() as i32);
                board.nets.push(name);
            }
        }
        nets
    }

    fn load_layers(&self, board: &mut Board) {
        let mut layer_set = tech_and_user_mask();
        for layer in self.layers.values() {
            if layer.layerid >= F_CU.0 {
                layer_set.set(PcbLayerId(layer.layerid));
            }
        }
        board.set_enabled_layers(layer_set);
        for layer in self.layers.values().filter(|layer| layer.conductive) {
            set_layer_name(board, PcbLayerId(layer.layerid), &wx(&layer.name));
        }
    }

    fn load_vias(&self, board: &mut Board, nets: &NetsByName) {
        let mut conductive: Vec<&FabmasterLayer> = self.layers.values().filter(|layer| layer.conductive).collect();
        conductive.sort_by_key(|layer| layer.id);
        for via in &self.vias {
            let mut new_via = Via::new();
            new_via.net = 0;
            new_via.pos = V2::new(via.x, via.y);
            if let Some(&code) = nets.get(&wx(&via.net)) {
                new_via.net = code;
            }
            match self.pads.get(&via.padstack) {
                None => {
                    let size = mm_to_iu(0.5);
                    new_via.padstack.set_size(V2::new(size, size), F_CU);
                }
                Some(padstack) => {
                    new_via.padstack.drill.size = V2::new(padstack.drill_size_x, padstack.drill_size_x);
                    new_via.padstack.set_size(V2::new(padstack.width, padstack.width), F_CU);
                    if padstack.copper_layers.len() >= 2 {
                        let mut spanned = conductive.iter().filter(|layer| padstack.copper_layers.contains(&layer.name));
                        let top = spanned.next();
                        let bottom = spanned.next_back().or(top);
                        if let (Some(top), Some(bottom)) = (top, bottom)
                            && !std::ptr::eq(*top, *bottom)
                        {
                            let (top, bottom) = (PcbLayerId(top.layerid), PcbLayerId(bottom.layerid));
                            if !(top == F_CU && bottom == B_CU) {
                                new_via.via_type = if top == F_CU || bottom == B_CU { ViaType::Blind } else { ViaType::Buried };
                                new_via.padstack.drill.start = top;
                                new_via.padstack.drill.end = bottom;
                                new_via.sanitize_layers(board.copper_layer_count);
                            }
                        }
                    }
                }
            }
            board.tracks.push(BoardTrack::Via(new_via));
        }
    }

    fn load_etch(&mut self, board: &mut Board, line: &Trace, nets: &NetsByName, opposites: &Opposites) {
        let net = nets.get(&wx(&line.netname)).copied().unwrap_or(0);
        for seg in line.segment.iter() {
            let layer = self.get_layer(&seg.layer);
            if !layer.is_copper() {
                let message = format!("Expecting etch data to be on copper layer. Row found on layer '{}'", wx(&seg.layer));
                self.log.error(&message);
                continue;
            }
            let track = |start: V2, mid: Option<V2>, end: V2| Track {
                start,
                mid,
                end,
                width: seg.width,
                layer,
                has_solder_mask: false,
                local_solder_mask_margin: None,
                net,
                locked: false,
                uuid: Kiid::random(),
            };
            match &seg.shape {
                GraphicShape::Line { end_x, end_y } => {
                    board.tracks.push(BoardTrack::Track(track(V2::new(seg.start_x, seg.start_y), None, V2::new(*end_x, *end_y))));
                }
                GraphicShape::Arc(arc) => {
                    let arc = &arc.result;
                    board.tracks.push(BoardTrack::Track(track(arc.p0(), Some(arc.arc_mid()), arc.p1())));
                }
                _ => add_board_items(board, create_board_items(layer, seg, opposites, board.design.max_error)),
            }
        }
    }

    fn load_polygon(&self, board: &mut Board, line: &Trace, opposites: &Opposites) {
        let Some(first) = line.segment.first() else { return };
        let new_layer = self.get_layer(&line.layer);
        let layer = if is_pcb_layer(new_layer) { new_layer } else { CMTS_USER };
        if trace_is_open(line) {
            for seg in line.segment.iter() {
                add_board_items(board, create_board_items(layer, seg, opposites, board.design.max_error));
            }
            return;
        }
        let mut poly = load_shape_poly_set(&line.segment);
        poly.fracture(true);
        if poly.outline_count() < 1 || poly.coutline(0).point_count() < 3 {
            return;
        }
        let stroke = if is_silk(layer) { Stroke::new(0, LineStyle::Default) } else { shape_stroke(first.width, layer) };
        board.drawings.push(Drawing::Shape(board_poly(layer, &poly, stroke)));
    }

    fn load_zone(&mut self, board: &mut Board, line: &Trace, nets: &NetsByName, outlines: &mut Vec<ShapeLineChain>) {
        if line.segment.len() < 3 {
            return;
        }
        let new_layer = self.get_layer(&line.layer);
        let layer = if is_pcb_layer(new_layer) { new_layer } else { CMTS_USER };
        let mut zone = Zone::new();
        zone.net = nets.get(&wx(&line.netname)).copied().unwrap_or(0);
        let enabled = board.enabled_layers;
        match line.layer.as_slice() {
            b"ALL" => zone.set_layer_set(enabled.and(Lset::all_cu())),
            b"OUTER_LAYERS" => zone.set_layer_set(enabled.and(Lset::of(&[F_CU, B_CU]))),
            b"INNER_PLANE_LAYERS" | b"INNER_SIGNAL_LAYERS" => zone.set_layer_set(enabled.and(Lset::internal_cu())),
            _ => zone.set_layer_set(Lset::of(&[layer])),
        }
        zone.is_rule_area = false;
        zone.do_not_allow_tracks = false;
        zone.do_not_allow_vias = false;
        zone.do_not_allow_pads = false;
        zone.do_not_allow_footprints = false;
        zone.do_not_allow_zone_fills = false;
        match line.lclass.as_slice() {
            b"ROUTE KEEPOUT" => {
                zone.is_rule_area = true;
                zone.do_not_allow_tracks = true;
                zone.do_not_allow_vias = true;
                zone.do_not_allow_pads = true;
                zone.do_not_allow_zone_fills = true;
            }
            b"VIA KEEPOUT" => {
                zone.is_rule_area = true;
                zone.do_not_allow_vias = true;
            }
            b"PACKAGE KEEPOUT" => {
                zone.is_rule_area = true;
                zone.do_not_allow_footprints = true;
            }
            b"ROUTE KEEPIN" | b"PACKAGE KEEPIN" | b"CONSTRAINT REGION" => {
                zone.is_rule_area = true;
                zone.name = wx(&line.lclass);
            }
            _ => zone.priority = 50,
        }
        zone.clearance = 0;
        zone.pad_connection = ZoneConnection::Full;
        let zone_layer_name = board.layer_name(F_CU);
        let zone_net_name = board.net_name(zone.net).to_string();
        let mut outline = ShapePolySet::new();
        outline.new_outline();
        let mut pending_hole: Option<ShapeLineChain> = None;
        let finish_hole = |outline: &mut ShapePolySet, pending_hole: &mut Option<ShapeLineChain>, log: &mut WxLog| {
            if let Some(mut hole) = pending_hole.take() {
                hole.set_closed(true);
                let points = hole.point_count();
                if !add_hole_if_valid(outline, hole) {
                    log.message(&format!("Invalid hole with {points} points in zone on layer {zone_layer_name} with net {zone_net_name}"));
                }
            }
        };
        let mut last_subseq = 0;
        for seg in line.segment.iter() {
            if seg.subseq > 0 && seg.subseq != last_subseq {
                if line.lclass == b"BOUNDARY" {
                    break;
                }
                finish_hole(&mut outline, &mut pending_hole, &mut self.log);
                pending_hole = Some(ShapeLineChain::new());
                last_subseq = seg.subseq;
            }
            let chain = match pending_hole.as_mut() {
                Some(hole) => hole,
                None => outline.outline_mut(0),
            };
            match &seg.shape {
                GraphicShape::Line { end_x, end_y } => {
                    let start = V2::new(seg.start_x, seg.start_y);
                    if chain.point_count() == 0 {
                        chain.append(start, false);
                    } else {
                        let last = chain.clast_point();
                        if last != start {
                            let message = format!(
                                "Outline seems discontinuous: last point was {}, start point of next segment is {}",
                                format_point(last),
                                format_point(start)
                            );
                            self.log.error(&message);
                        }
                    }
                    chain.append(V2::new(*end_x, *end_y), false);
                }
                GraphicShape::Arc(arc) | GraphicShape::Circle(arc) => chain.append_arc(&arc.result),
                _ => self.log.error(&format!("Invalid shape type {} in zone outline", seg.shape_number())),
            }
        }
        finish_hole(&mut outline, &mut pending_hole, &mut self.log);
        if outline.coutline(0).point_count() >= 3 {
            zone.outline = outline.cpolygons()[0].iter().map(line_chain).collect();
            outlines.push(outline.coutline(0).clone());
            board.zones.push(zone.into());
        }
    }

    fn load_outline(&self, board: &mut Board, line: &Trace, opposites: &Opposites) {
        let layer = if line.lclass == b"BOARD GEOMETRY" && line.layer != b"DIMENSION" {
            EDGE_CUTS
        } else if line.lclass == b"DRAWING FORMAT" {
            DWGS_USER
        } else {
            CMTS_USER
        };
        for seg in line.segment.iter() {
            add_board_items(board, create_board_items(layer, seg, opposites, board.design.max_error));
        }
    }

    fn load_zones(&mut self, board: &mut Board, nets: &NetsByName, opposites: &Opposites) {
        let zones = std::mem::take(&mut self.zones);
        let mut outlines = Vec::new();
        for zone in zones.values() {
            if is_rule_area_class(&zone.lclass) || self.get_layer(&zone.layer).is_copper() || zone.layer == b"ALL" {
                self.load_zone(board, zone, nets, &mut outlines);
            } else if zone.layer == b"OUTLINE" || zone.layer == b"DESIGN_OUTLINE" {
                self.load_outline(board, zone, opposites);
            } else {
                self.load_polygon(board, zone, opposites);
            }
        }
        self.zones = zones;
        let count = board.zones.len();
        let to_delete: Vec<bool> = board.zones.iter().map(|zone| zone.net > 0).collect();
        let mut matched_fills = vec![false; count];
        for i in 0..count {
            if board.zones[i].net > 0 || board.zones[i].is_rule_area {
                continue;
            }
            let outline1 = &outlines[i];
            let mut overlaps = vec![0usize; board.nets.len() + 1];
            let mut net_to_fills: BTreeMap<i32, Vec<usize>> = BTreeMap::new();
            for j in 0..count {
                let zone2 = &board.zones[j];
                if zone2.net <= 0 || zone_layer(&board.zones[i]) != zone_layer(zone2) {
                    continue;
                }
                let outline2 = &outlines[j];
                if !outline1.bbox(0).intersects(&outline2.bbox(0)) {
                    continue;
                }
                let on_edge = |points: &ShapeLineChain, edges: &ShapeLineChain| points.cpoints().iter().filter(|&&p| edges.point_on_edge(p, 1)).count();
                let match_count = on_edge(outline1, outline2) + on_edge(outline2, outline1);
                if match_count > 0 {
                    overlaps[zone2.net as usize] += match_count;
                    net_to_fills.entry(zone2.net).or_default().push(j);
                }
            }
            let (mut max_net, mut max_net_id) = (0, 0);
            for (net, &hits) in overlaps.iter().enumerate().skip(1) {
                if hits > max_net {
                    max_net = hits;
                    max_net_id = net;
                }
            }
            if max_net > 0 {
                set_zone_net_code(&mut board.zones[i], max_net_id as i32);
                for &fill in &net_to_fills[&(max_net_id as i32)] {
                    matched_fills[fill] = true;
                }
            }
        }
        let mut index = 0;
        board.zones.retain(|_| {
            let keep = !(to_delete[index] && matched_fills[index]);
            index += 1;
            keep
        });
    }

    fn load_graphics(&self, board: &mut Board, opposites: &Opposites) {
        for geom in &self.board_graphics {
            if geom.subclass == b"PIN_NUMBER" {
                continue;
            }
            let mut layer = self.get_layer(&geom.subclass);
            if !is_pcb_layer(layer) {
                layer = CMTS_USER;
            }
            if geom.elements.first().is_some_and(|first| first.width == 0) {
                let mut poly = load_shape_poly_set(&geom.elements);
                poly.fracture(true);
                if poly.outline_count() < 1 || poly.coutline(0).point_count() < 3 {
                    continue;
                }
                board.drawings.push(Drawing::Shape(board_poly(layer, &poly, Stroke::new(0, LineStyle::Default))));
            }
            for seg in geom.elements.iter() {
                add_board_items(board, create_board_items(layer, seg, opposites, board.design.max_error));
            }
        }
    }

    fn create_components_from_orphan_pins(&mut self) {
        for (key, pins) in &self.pins {
            let Some(first) = pins.values().next() else { continue };
            if self.components.contains_key(key) {
                continue;
            }
            let xs = pins.values().map(|pin| pin.pin_x);
            let ys = pins.values().map(|pin| pin.pin_y);
            let (min_x, max_x) = (xs.clone().min().unwrap_or(0), xs.max().unwrap_or(0));
            let (min_y, max_y) = (ys.clone().min().unwrap_or(0), ys.max().unwrap_or(0));
            let component = Component {
                refdes: key.clone(),
                name: first.name.clone(),
                mirror: first.mirror,
                rotate: 0.0,
                x: ((i64::from(min_x) + i64::from(max_x)) / 2) as i32,
                y: ((i64::from(min_y) + i64::from(max_y)) / 2) as i32,
                value: Vec::new(),
            };
            self.components.insert(key.clone(), vec![component]);
        }
    }

    pub fn load_board(&mut self, board: &mut Board) {
        let nets = self.load_nets(board);
        self.load_layers(board);
        self.load_vias(board, &nets);
        self.create_components_from_orphan_pins();
        let context = FlipContext::new(board);
        self.load_footprints(board, &nets, &context);
        self.load_zones(board, &nets, &context.opposites);
        self.load_graphics(board, &context.opposites);
        let traces = std::mem::take(&mut self.traces);
        for track in traces.values() {
            if track.lclass == b"ETCH" {
                self.load_etch(board, track, &nets, &context.opposites);
            } else if track.layer == b"OUTLINE" || track.layer == b"DIMENSION" {
                self.load_outline(board, track, &context.opposites);
            } else {
                self.load_polygon(board, track, &context.opposites);
            }
        }
        self.traces = traces;
        auto_assign_zone_priorities(board);
    }
}
