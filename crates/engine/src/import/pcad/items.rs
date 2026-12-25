// Port of KiCad 10.0.8 pcbnew/pcb_io/pcad/pcad_pcb_component.cpp, pcad_line.cpp, pcad_arc.cpp, pcad_text.cpp,
// pcad_polygon.cpp, pcad_copper_pour.cpp, pcad_cutout.cpp, pcad_plane.cpp and pcad_keepout.cpp.

use std::collections::BTreeMap;

use crate::io_error::IoError;
use crate::geom::{V2, V2D};
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::footprint_flip::flip_layer;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::polyline::LineChain;
use crate::pcb::shape::{LineStyle, Shape, ShapeType, Stroke, ARC_HIGH_DEF};
use crate::pcb::text::Text;
use crate::pcb::track::{BoardTrack, Track};
use crate::pcb::trigo::{EdaAngle, ANGLE_0, ANGLE_360};
use crate::pcb::units::{ki_round, mm_to_iu};
use crate::pcb::zone::{HatchStyle, Zone};
use crate::kiid::Kiid;

use super::common::*;
use super::nets::PcadNet;
use super::pad::PcadPad;
use super::footprint::PcadFootprint;
use super::xnode::XDoc;

pub type R<T> = Result<T, IoError>;

const ZONE_BORDER_HATCH_DIST_MM: f64 = 0.5;
const ZONE_BORDER_HATCH_MINDIST_MM: f64 = 0.1;
const ZONE_BORDER_HATCH_MAXDIST_MM: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PcadLayerType {
    Signal,
    NonSignal,
    Plane,
}

#[derive(Debug, Clone)]
pub struct Layer {
    pub kicad_layer: PcbLayerId,
    pub layer_type: PcadLayerType,
    pub net_name_ref: String,
    pub has_content: bool,
}

pub struct Callbacks<'a> {
    pub layers: &'a BTreeMap<i64, Layer>,
    pub nets: &'a [PcadNet],
}

impl Callbacks<'_> {
    fn layer(&self, pcad_layer: i32) -> R<&Layer> {
        self.layers.get(&i64::from(pcad_layer)).ok_or_else(|| IoError::new(format!("Unknown PCad layer {}", pcad_layer as u32)))
    }

    pub fn kicad_layer(&self, pcad_layer: i32) -> R<PcbLayerId> {
        Ok(self.layer(pcad_layer)?.kicad_layer)
    }

    pub fn layer_type(&self, pcad_layer: i32) -> R<PcadLayerType> {
        Ok(self.layer(pcad_layer)?.layer_type)
    }

    pub fn layer_net_name_ref(&self, pcad_layer: i32) -> R<String> {
        Ok(self.layer(pcad_layer)?.net_name_ref.clone())
    }

    pub fn net_code(&self, name: &str) -> i32 {
        self.nets.iter().find(|net| net.name == name).map_or(0, |net| net.net_code)
    }
}

pub struct Ctx<'a> {
    pub doc: &'a XDoc,
    pub cb: Callbacks<'a>,
    pub units: &'a str,
}

impl Ctx<'_> {
    pub fn position(&self, node: usize, x: &mut i32, y: &mut i32) {
        set_position(&self.doc.content(node), self.units, x, y, PCB);
    }

    pub fn width(&self, node: usize, width: &mut i32) {
        set_width(&self.doc.content(node), self.units, width, PCB);
    }

    pub fn net_name_ref(&self, node: usize, base: &mut Base) {
        if let Some(net) = self.doc.find(node, "netNameRef") {
            let mut value = String::new();
            self.doc.attribute(net, &mut value);
            base.net = trim(&value);
            base.net_code = self.cb.net_code(&base.net);
        }
    }
}

#[derive(Debug, Clone)]
pub struct Base {
    pub obj_type: char,
    pub pcad_layer: i32,
    pub kicad_layer: PcbLayerId,
    pub position_x: i32,
    pub position_y: i32,
    pub rotation: EdaAngle,
    pub name: TextValue,
    pub net: String,
    pub net_code: i32,
}

impl Base {
    pub fn new(obj_type: char) -> Base {
        Base {
            obj_type,
            pcad_layer: 0,
            kicad_layer: F_CU,
            position_x: 0,
            position_y: 0,
            rotation: ANGLE_0,
            name: TextValue::default(),
            net: String::new(),
            net_code: 0,
        }
    }

    pub fn set_pos_offset(&mut self, x: i32, y: i32) {
        self.position_x += x;
        self.position_y += y;
    }

    pub fn flip(&mut self) {
        self.position_x = -self.position_x;
    }
}

#[derive(Debug, Clone)]
pub struct PcadLine {
    pub base: Base,
    pub width: i32,
    pub to_x: i32,
    pub to_y: i32,
}

impl PcadLine {
    pub fn new() -> PcadLine {
        PcadLine { base: Base::new('L'), width: 0, to_x: 0, to_y: 0 }
    }

    pub fn parse(ctx: &Ctx, node: usize, layer: i32) -> R<PcadLine> {
        let mut line = PcadLine::new();
        line.base.pcad_layer = layer;
        line.base.kicad_layer = ctx.cb.kicad_layer(layer)?;
        let doc = ctx.doc;
        let mut pt = doc.find(node, "pt");
        if let Some(at) = pt {
            ctx.position(at, &mut line.base.position_x, &mut line.base.position_y);
            pt = doc.next(at);
        }
        if let Some(at) = pt {
            ctx.position(at, &mut line.to_x, &mut line.to_y);
        }
        if let Some(width) = doc.find(node, "width") {
            ctx.width(width, &mut line.width);
        }
        ctx.net_name_ref(node, &mut line.base);
        Ok(line)
    }

    fn set_pos_offset(&mut self, x: i32, y: i32) {
        self.base.set_pos_offset(x, y);
        self.to_x += x;
        self.to_y += y;
    }

    fn flip(&mut self, board: &Board) {
        self.base.flip();
        self.to_x = -self.to_x;
        self.base.kicad_layer = flip_layer(board, self.base.kicad_layer);
    }

    fn add_to_board(&self, board: &mut Board, footprint: Option<&Footprint>) {
        let b = &self.base;
        if b.kicad_layer.is_copper() && footprint.is_none() {
            let track = Track {
                start: V2::new(b.position_x, b.position_y),
                mid: None,
                end: V2::new(self.to_x, self.to_y),
                width: self.width,
                layer: b.kicad_layer,
                has_solder_mask: false,
                local_solder_mask_margin: None,
                net: connected_net(board, b.net_code, true),
                locked: false,
                uuid: Kiid::random(),
            };
            board.tracks.insert(0, BoardTrack::Track(track));
        } else {
            let mut segment = Shape::new(ShapeType::Segment);
            segment.set_layer(b.kicad_layer);
            segment.base.start = V2::new(b.position_x, b.position_y);
            segment.base.end = V2::new(self.to_x, self.to_y);
            segment.base.stroke = Stroke::new(self.width, LineStyle::Solid);
            if let Some(footprint) = footprint {
                segment.base.rotate(V2::default(), footprint.orient, ARC_HIGH_DEF);
                segment.base.move_by(footprint.pos);
            }
            board.drawings.push(Drawing::Shape(segment));
        }
    }
}

#[derive(Debug, Clone)]
pub struct PcadArc {
    pub base: Base,
    pub start_x: i32,
    pub start_y: i32,
    pub angle: EdaAngle,
    pub width: i32,
}

impl PcadArc {
    pub fn parse(ctx: &Ctx, node: usize, layer: i32) -> R<PcadArc> {
        let mut arc = PcadArc { base: Base::new('A'), start_x: 0, start_y: 0, angle: ANGLE_0, width: 0 };
        arc.base.pcad_layer = layer;
        arc.base.kicad_layer = ctx.cb.kicad_layer(layer)?;
        let doc = ctx.doc;
        if let Some(width) = doc.find(node, "width") {
            ctx.width(width, &mut arc.width);
        }
        if doc.name(node) == "triplePointArc" {
            let mut end = V2::default();
            let mut pt = doc.find(node, "pt");
            if let Some(at) = pt {
                ctx.position(at, &mut arc.base.position_x, &mut arc.base.position_y);
                pt = doc.next(at);
            }
            if let Some(at) = pt {
                ctx.position(at, &mut arc.start_x, &mut arc.start_y);
                pt = doc.next(at);
            }
            if let Some(at) = pt {
                ctx.position(at, &mut end.x, &mut end.y);
            }
            let position = V2::new(arc.base.position_x, arc.base.position_y);
            let start = V2::new(arc.start_x, arc.start_y);
            if start == end {
                arc.angle = ANGLE_360;
            } else {
                let alpha1 = EdaAngle::from_vector(f64::from((start - position).x), f64::from((start - position).y));
                let alpha2 = EdaAngle::from_vector(f64::from((end - position).x), f64::from((end - position).y));
                arc.angle = alpha1 - alpha2;
                arc.angle.normalize();
            }
        } else if doc.name(node) == "arc" {
            let mut r = 0;
            if let Some(pt) = doc.find(node, "pt") {
                ctx.position(pt, &mut arc.base.position_x, &mut arc.base.position_y);
            }
            if let Some(radius) = doc.find(node, "radius") {
                ctx.width(radius, &mut r);
            }
            let a = doc.find(node, "startAngle").map_or(ANGLE_0, |at| tenths_angle(&doc.content(at)));
            if let Some(sweep) = doc.find(node, "sweepAngle") {
                arc.angle = tenths_angle(&doc.content(sweep));
            }
            arc.start_x = arc.base.position_x + ki_round(f64::from(r) * a.cos());
            arc.start_y = arc.base.position_y - ki_round(f64::from(r) * a.sin());
        }
        Ok(arc)
    }

    fn set_pos_offset(&mut self, x: i32, y: i32) {
        self.base.set_pos_offset(x, y);
        self.start_x += x;
        self.start_y += y;
    }

    fn flip(&mut self, board: &Board) {
        self.base.flip();
        self.start_x = -self.start_x;
        self.angle = -self.angle;
        self.base.kicad_layer = flip_layer(board, self.base.kicad_layer);
    }

    fn add_to_board(&self, board: &mut Board, footprint: Option<&mut Footprint>) {
        let is_circle = self.angle == ANGLE_360;
        let mut arc = Shape::new(if is_circle { ShapeType::Circle } else { ShapeType::Arc });
        let center = V2::new(self.base.position_x, self.base.position_y);
        if is_circle {
            arc.base.start = center;
        } else {
            arc.base.arc_center = center;
        }
        arc.base.start = V2::new(self.start_x, self.start_y);
        arc.base.set_arc_angle_and_end(-self.angle, true);
        arc.base.stroke = Stroke::new(self.width, LineStyle::Solid);
        arc.set_layer(self.base.kicad_layer);
        match footprint {
            Some(footprint) => {
                arc.base.rotate(V2::default(), footprint.orient, ARC_HIGH_DEF);
                arc.base.move_by(footprint.pos);
                footprint.drawings.push(Drawing::Shape(arc));
            }
            None => board.drawings.insert(0, Drawing::Shape(arc)),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PcadText {
    pub base: Base,
}

impl PcadText {
    pub fn parse(ctx: &Ctx, node: usize, layer: i32) -> R<PcadText> {
        let doc = ctx.doc;
        let mut base = Base::new('T');
        base.pcad_layer = layer;
        base.kicad_layer = ctx.cb.kicad_layer(layer)?;
        if let Some(pt) = doc.find(node, "pt") {
            ctx.position(pt, &mut base.position_x, &mut base.position_y);
        }
        if let Some(rotation) = doc.find(node, "rotation") {
            base.rotation = tenths_angle(&trim_left(&doc.content(rotation)));
        }
        doc.attribute(node, &mut base.name.text);
        base.name.text = base.name.text.replace('\r', "");
        base.name.justify = get_justify_identificator(&find_node_get_content(doc, node, "justify"));
        base.name.mirror = find_node_get_content(doc, node, "isFlipped").eq_ignore_ascii_case("True");
        if let Some(style) = doc.find(node, "textStyleRef") {
            set_font_property(doc, style, &mut base.name, ctx.units, PCB);
        }
        Ok(PcadText { base })
    }

    fn add_to_board(&self, board: &mut Board) {
        let name = &self.base.name;
        let mut text = Text::new_on_board();
        text.base.text = name.text.clone();
        set_text_size(&mut text.base, name);
        text.base.italic = name.is_italic;
        text.base.stroke_width = name.textstroke_width;
        set_text_justify(&mut text.base, name.justify);
        text.base.pos = V2::new(self.base.position_x, self.base.position_y);
        text.base.mirrored = name.mirror;
        let rotation = self.base.rotation;
        text.base.set_text_angle(if name.mirror { ANGLE_360 - rotation } else { rotation });
        text.layer = self.base.kicad_layer;
        board.drawings.push(Drawing::Text(Box::new(text)));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolygonKind {
    Polygon,
    CopperPour,
    Cutout,
    Plane,
    Keepout,
}

#[derive(Debug, Clone)]
pub struct PcadPolygon {
    pub base: Base,
    pub width: i32,
    pub priority: u32,
    pub outline: Vec<(f64, f64)>,
}

impl PcadPolygon {
    pub fn new(kind: PolygonKind, cb: &Callbacks, pcad_layer: i32) -> R<PcadPolygon> {
        let obj_type = match kind {
            PolygonKind::Cutout => 'C',
            PolygonKind::Keepout => 'K',
            _ => 'Z',
        };
        let mut base = Base::new(obj_type);
        base.pcad_layer = pcad_layer;
        base.kicad_layer = cb.kicad_layer(pcad_layer)?;
        Ok(PcadPolygon { base, width: 0, priority: if kind == PolygonKind::Plane { 1 } else { 100_000 }, outline: Vec::new() })
    }

    pub fn assign_net(&mut self, cb: &Callbacks, name: &str) {
        self.base.net = name.to_string();
        self.base.net_code = cb.net_code(name);
    }

    pub fn set_outline(&mut self, outline: &[(f64, f64)]) {
        self.outline = outline.to_vec();
        if let Some(&(x, y)) = self.outline.first() {
            self.base.position_x = x as i32;
            self.base.position_y = y as i32;
        }
    }

    pub fn form_polygon(ctx: &Ctx, node: usize, polygon: &mut Vec<(f64, f64)>) {
        let doc = ctx.doc;
        let mut at = doc.find(node, "pt");
        while let Some(index) = at {
            if doc.name(index) == "pt" {
                polygon.push(set_double_precision_position(&doc.content(index), ctx.units, PCB));
            }
            at = doc.next(index);
        }
    }

    fn set_first_position(&mut self) {
        if let Some(&(x, y)) = self.outline.first() {
            self.base.position_x = x as i32;
            self.base.position_y = y as i32;
        }
    }

    pub fn parse(&mut self, ctx: &Ctx, node: usize, kind: PolygonKind) -> bool {
        let doc = ctx.doc;
        match kind {
            PolygonKind::Polygon => {
                ctx.net_name_ref(node, &mut self.base);
                PcadPolygon::form_polygon(ctx, node, &mut self.outline);
                self.set_first_position();
                true
            }
            PolygonKind::CopperPour | PolygonKind::Plane => {
                ctx.net_name_ref(node, &mut self.base);
                if let Some(width) = doc.find(node, "width") {
                    ctx.width(width, &mut self.width);
                }
                let outline_tag = if kind == PolygonKind::Plane { "planeOutline" } else { "pourOutline" };
                let Some(outline) = doc.find(node, "pcbPoly").or_else(|| doc.find(node, outline_tag)) else { return false };
                PcadPolygon::form_polygon(ctx, outline, &mut self.outline);
                if kind == PolygonKind::CopperPour && self.outline.is_empty() {
                    return false;
                }
                self.set_first_position();
                true
            }
            PolygonKind::Cutout | PolygonKind::Keepout => {
                let Some(outline) = doc.find(node, "pcbPoly") else { return false };
                PcadPolygon::form_polygon(ctx, outline, &mut self.outline);
                self.set_first_position();
                true
            }
        }
    }

    fn set_pos_offset(&mut self, x: i32, y: i32) {
        self.base.set_pos_offset(x, y);
        for point in &mut self.outline {
            point.0 += f64::from(x);
            point.1 += f64::from(y);
        }
    }

    fn flip(&mut self, board: &Board) {
        self.base.flip();
        self.base.kicad_layer = flip_layer(board, self.base.kicad_layer);
    }

    fn add_to_board(&self, board: &mut Board, footprint: Option<&mut Footprint>) {
        if self.outline.is_empty() {
            return;
        }
        match footprint {
            Some(footprint) => {
                let mut dwg = Shape::new(ShapeType::Poly);
                dwg.base.stroke = Stroke::new(0, LineStyle::Default);
                dwg.set_layer(self.base.kicad_layer);
                let points: Vec<V2> = self.outline.iter().map(|&(x, y)| V2D::new(x, y).to_v2()).collect();
                let mut chain = LineChain { closed: true, ..LineChain::default() };
                for point in &points {
                    chain.append(*point);
                }
                dwg.base.poly = vec![vec![chain]];
                dwg.base.start = points[0];
                dwg.base.end = points[points.len() - 1];
                dwg.base.rotate(V2::default(), footprint.orient, ARC_HIGH_DEF);
                dwg.base.move_by(footprint.pos);
                footprint.drawings.push(Drawing::Shape(dwg));
            }
            None => {
                let mut zone = Zone::new();
                zone.set_layer_set(Lset::of(&[self.base.kicad_layer]));
                zone.net = connected_net(board, self.base.net_code, zone.is_on_copper_layer());
                let mut chain = LineChain { closed: true, ..LineChain::default() };
                for &(x, y) in &self.outline {
                    chain.append(V2::new(ki_round(x), ki_round(y)));
                }
                zone.outline = vec![chain];
                zone.clearance = self.width;
                zone.priority = self.priority;
                zone.hatch_style = HatchStyle::DiagonalEdge;
                zone.hatch_pitch = mm_to_iu(ZONE_BORDER_HATCH_DIST_MM)
                    .clamp(mm_to_iu(ZONE_BORDER_HATCH_MINDIST_MM), mm_to_iu(ZONE_BORDER_HATCH_MAXDIST_MM));
                match self.base.obj_type {
                    'K' => {
                        zone.is_rule_area = true;
                        zone.do_not_allow_tracks = true;
                        zone.do_not_allow_vias = true;
                        zone.do_not_allow_pads = true;
                        zone.do_not_allow_zone_fills = true;
                        zone.do_not_allow_footprints = false;
                    }
                    'C' => {
                        zone.is_rule_area = true;
                        zone.do_not_allow_zone_fills = true;
                        zone.do_not_allow_tracks = false;
                        zone.do_not_allow_vias = false;
                        zone.do_not_allow_pads = false;
                        zone.do_not_allow_footprints = false;
                    }
                    _ => {}
                }
                board.zones.push(zone.into());
            }
        }
    }
}

pub fn connected_net(board: &Board, code: i32, on_copper: bool) -> i32 {
    let code = if on_copper { code } else { 0 };
    if code >= 0 && (code as usize) < board.nets.len() { code } else { -1 }
}

#[derive(Debug, Clone)]
pub enum Component {
    Footprint(Box<PcadFootprint>),
    Pad(PcadPad),
    Line(PcadLine),
    Arc(PcadArc),
    Text(PcadText),
    Polygon(PcadPolygon),
}

impl Component {
    pub fn base(&self) -> &Base {
        match self {
            Component::Footprint(fp) => &fp.base,
            Component::Pad(pad) => &pad.base,
            Component::Line(line) => &line.base,
            Component::Arc(arc) => &arc.base,
            Component::Text(text) => &text.base,
            Component::Polygon(polygon) => &polygon.base,
        }
    }

    pub fn set_pos_offset(&mut self, x: i32, y: i32) {
        match self {
            Component::Line(line) => line.set_pos_offset(x, y),
            Component::Arc(arc) => arc.set_pos_offset(x, y),
            Component::Polygon(polygon) => polygon.set_pos_offset(x, y),
            Component::Footprint(fp) => fp.base.set_pos_offset(x, y),
            Component::Pad(pad) => pad.base.set_pos_offset(x, y),
            Component::Text(text) => text.base.set_pos_offset(x, y),
        }
    }

    pub fn flip(&mut self, board: &Board) {
        match self {
            Component::Line(line) => line.flip(board),
            Component::Arc(arc) => arc.flip(board),
            Component::Polygon(polygon) => polygon.flip(board),
            Component::Pad(pad) => pad.flip(board),
            Component::Footprint(fp) => fp.flip(board),
            Component::Text(text) => text.base.flip(),
        }
    }

    pub fn add_to_board(&mut self, board: &mut Board, footprint: Option<&mut Footprint>) {
        match self {
            Component::Line(line) => line.add_to_board(board, footprint.as_deref()),
            Component::Arc(arc) => arc.add_to_board(board, footprint),
            Component::Text(text) => text.add_to_board(board),
            Component::Polygon(polygon) => polygon.add_to_board(board, footprint),
            Component::Pad(pad) => pad.add_to_board(board, footprint),
            Component::Footprint(fp) => fp.add_to_board(board),
        }
    }
}
