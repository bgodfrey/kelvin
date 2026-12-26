// Port of KiCad 11.0.0-rc1 pcbnew/pcb_3d_body.h, 3d-viewer/3d_rendering/3d_placeholder_utils.cpp and the extruded body parts of pcb_io_kicad_sexpr*.cpp.
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::convert_basic_shapes_to_polygon::transform_circle_to_polygon;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::trigo::rotate_point;
use crate::geom::util::ki_round;
use crate::kiid::Kiid;

use super::board::Board;
use super::board_outline::convert_outline_reporting;
use super::footprint::Footprint;
use super::footprint_bbox::{BoardVisibility, footprint_bbox};
use super::footprint_courtyard::courtyard;
use super::footprint_hull::transform_hole_to_polygon;
use super::item::Drawing;
use super::item_bbox::drawing_bbox;
use super::layer::{B_CRTYD, B_CU, B_FAB, B_SILKS, F_CRTYD, F_FAB, F_SILKS, PcbLayerId};
use super::pad::{Pad, PadAttrib};
use super::shape::{EdaShape, ShapeType};
use super::lexer::{Result, Tok};
use super::out::{Out, iu};
use super::parser::Parser;
use super::units::format_double2str;

const ARC_HIGH_DEF: i32 = 5000;
const CHAINING_EPSILON: i32 = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExtrusionLayer {
    #[default]
    Auto,
    PadBox,
    Layer(PcbLayerId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExtrusionMaterial {
    #[default]
    Plastic,
    Matte,
    Metal,
    Copper,
}

impl ExtrusionMaterial {
    fn token(self) -> &'static str {
        match self {
            ExtrusionMaterial::Plastic => "plastic",
            ExtrusionMaterial::Matte => "matte",
            ExtrusionMaterial::Metal => "metal",
            ExtrusionMaterial::Copper => "copper",
        }
    }

    pub fn surface(self) -> (f32, f32) {
        match self {
            ExtrusionMaterial::Plastic => (0.0, 0.6),
            ExtrusionMaterial::Matte => (0.0, 0.9),
            ExtrusionMaterial::Metal => (0.8, 0.3),
            ExtrusionMaterial::Copper => (1.0, 0.4),
        }
    }

    fn default_color(self) -> [f64; 4] {
        match self {
            ExtrusionMaterial::Plastic => [0.2, 0.2, 0.2, 1.0],
            ExtrusionMaterial::Matte => [0.4, 0.4, 0.4, 1.0],
            ExtrusionMaterial::Metal => [0.7, 0.7, 0.7, 1.0],
            ExtrusionMaterial::Copper => [0.72, 0.45, 0.2, 1.0],
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExtrudedBody {
    pub uuid: Kiid,
    pub height: i32,
    pub standoff: i32,
    pub layer: ExtrusionLayer,
    pub color: Option<[f64; 4]>,
    pub material: ExtrusionMaterial,
    pub show: bool,
    pub scale: [f64; 3],
    pub rotation: [f64; 3],
    pub offset: [f64; 3],
}

impl Default for ExtrudedBody {
    fn default() -> Self {
        ExtrudedBody {
            uuid: Kiid::random(),
            height: 0,
            standoff: 0,
            layer: ExtrusionLayer::Auto,
            color: None,
            material: ExtrusionMaterial::Plastic,
            show: true,
            scale: [1.0; 3],
            rotation: [0.0; 3],
            offset: [0.0; 3],
        }
    }
}

impl ExtrudedBody {
    pub fn rgba(&self) -> [f64; 4] {
        self.color.unwrap_or_else(|| self.material.default_color())
    }

    pub fn z_range(&self) -> (f64, f64) {
        let standoff = f64::from(self.standoff) / 1e6 + self.offset[2];
        let thickness = f64::from(self.height - self.standoff) / 1e6 * self.scale[2];
        (standoff, standoff + thickness)
    }

    fn transform(&self, outline: &mut ShapePolySet, position: V2) {
        if self.rotation[2] != 0.0 {
            outline.rotate(EdaAngle::degrees(self.rotation[2]), position);
        }
        if self.scale[0] != 1.0 || self.scale[1] != 1.0 {
            outline.scale(self.scale[0], self.scale[1], position);
        }
        if self.offset[0] != 0.0 || self.offset[1] != 0.0 {
            outline.move_by(V2::new(ki_round(self.offset[0] * 1e6), ki_round(self.offset[1] * 1e6)));
        }
    }
}

fn placeholder_box(board: &Board, footprint: &Footprint) -> Option<Box2I> {
    let mut found: Option<Box2I> = None;
    let mut merge = |other: Box2I| match &mut found {
        Some(all) => {
            all.merge(&other);
        }
        None => found = Some(other),
    };
    let relative = |point: V2| {
        let mut local = point - footprint.pos;
        rotate_point(&mut local, -EdaAngle::degrees(footprint.orient.degrees()));
        local
    };
    for pad in &footprint.pads {
        let position = relative(pad.pos);
        for layer in pad.padstack.unique_layers() {
            let size = pad.size(layer);
            let mut bbox = Box2I::default();
            let origin = position - V2::new(size.x / 2, size.y / 2);
            bbox.set_origin(origin);
            bbox.set_end(origin + size);
            merge(bbox);
        }
    }
    if footprint.pads.is_empty() {
        let layers = [F_FAB, B_FAB, F_CRTYD, B_CRTYD, F_SILKS, B_SILKS];
        for drawing in footprint.drawings.iter().filter(|drawing| layers.contains(&drawing.layer())) {
            let Some(item) = drawing_bbox(board, Some(footprint), drawing) else { continue };
            let corners = [item.origin(), V2::new(item.end().x, item.origin().y), item.end(), V2::new(item.origin().x, item.end().y)].map(relative);
            let mut bbox = Box2I::default();
            bbox.set_origin(corners[0]);
            bbox.set_end(corners[0]);
            corners.iter().for_each(|&corner| {
                bbox.merge_point(corner);
            });
            merge(bbox);
        }
    }
    found.or_else(|| {
        let whole = footprint_bbox(board, &BoardVisibility::default(), footprint, false);
        let size = i32::try_from(whole.width().min(whole.height())).ok()?;
        let mut bbox = Box2I::default();
        bbox.set_origin(V2::new(-size / 2, -size / 2));
        bbox.set_end(V2::new(-size / 2 + size, -size / 2 + size));
        Some(bbox)
    })
}

fn pad_box_outline(board: &Board, footprint: &Footprint, outline: &mut ShapePolySet) -> bool {
    let Some(local) = placeholder_box(board, footprint).filter(|bbox| bbox.width() > 0 && bbox.height() > 0) else { return false };
    outline.new_outline();
    let (origin, end) = (local.origin(), local.end());
    for mut corner in [origin, V2::new(end.x, origin.y), end, V2::new(origin.x, end.y)] {
        rotate_point(&mut corner, EdaAngle::degrees(footprint.orient.degrees()));
        outline.append(corner + footprint.pos, -1, -1);
    }
    true
}

fn shapes_outline(footprint: &Footprint, layer: PcbLayerId, outline: &mut ShapePolySet) -> bool {
    let mut closed: Vec<&EdaShape> = Vec::new();
    let mut open: Vec<&EdaShape> = Vec::new();
    for drawing in &footprint.drawings {
        let Drawing::Shape(shape) = drawing else { continue };
        if drawing.layer() != layer {
            continue;
        }
        match shape.base.shape {
            ShapeType::Circle | ShapeType::Rectangle | ShapeType::Poly => closed.push(&shape.base),
            _ => open.push(&shape.base),
        }
    }
    if closed.is_empty() && open.is_empty() {
        return false;
    }
    if !open.is_empty() {
        if convert_outline_reporting(&open, outline, ARC_HIGH_DEF, ARC_HIGH_DEF, CHAINING_EPSILON, true, None) && outline.outline_count() > 0 {
            outline.simplify();
        } else {
            outline.remove_all_contours();
            let mut strokes = ShapePolySet::new();
            for shape in &open {
                shape.transform_shape_to_polygon(&mut strokes, 0, ARC_HIGH_DEF, ErrorLoc::Inside, false);
            }
            if strokes.outline_count() > 0 {
                strokes.simplify();
                outline.append_set(&strokes);
            }
        }
    }
    for shape in closed {
        match shape.shape {
            ShapeType::Circle => transform_circle_to_polygon(outline, shape.start, shape.radius(), ARC_HIGH_DEF, ErrorLoc::Inside),
            ShapeType::Rectangle => {
                outline.new_outline();
                for corner in [shape.start, V2::new(shape.end.x, shape.start.y), shape.end, V2::new(shape.start.x, shape.end.y)] {
                    outline.append(corner, -1, -1);
                }
            }
            _ => {
                for chain in shape.poly.iter().flatten().take(1) {
                    outline.new_outline();
                    chain.points.iter().for_each(|&point| outline.append(point, -1, -1));
                }
            }
        }
    }
    if outline.outline_count() == 0 {
        return false;
    }
    outline.simplify();
    true
}

fn courtyard_outline(footprint: &Footprint, layer: PcbLayerId, outline: &mut ShapePolySet) -> bool {
    let found = courtyard(footprint, layer);
    if found.outline_count() == 0 {
        return false;
    }
    outline.append_set(&found);
    outline.simplify();
    true
}

fn untransformed_outline(board: &Board, footprint: &Footprint, chosen: ExtrusionLayer, outline: &mut ShapePolySet) -> bool {
    let back = footprint.layer == B_CU;
    match chosen {
        ExtrusionLayer::PadBox => pad_box_outline(board, footprint, outline),
        ExtrusionLayer::Layer(mut layer) => {
            let other_side: [PcbLayerId; 3] = if back { [F_CRTYD, F_FAB, F_SILKS] } else { [B_CRTYD, B_FAB, B_SILKS] };
            if other_side.contains(&layer) {
                layer = super::footprint_flip::flip_layer(board, layer);
            }
            if layer == F_CRTYD || layer == B_CRTYD {
                courtyard_outline(footprint, layer, outline)
            } else if [F_FAB, B_FAB, F_SILKS, B_SILKS].contains(&layer) || layer.name().starts_with("User.") {
                shapes_outline(footprint, layer, outline)
            } else {
                false
            }
        }
        ExtrusionLayer::Auto => {
            let (courtyard_layer, fab, silk) = if back { (B_CRTYD, B_FAB, B_SILKS) } else { (F_CRTYD, F_FAB, F_SILKS) };
            courtyard_outline(footprint, courtyard_layer, outline)
                || shapes_outline(footprint, fab, outline)
                || shapes_outline(footprint, silk, outline)
                || pad_box_outline(board, footprint, outline)
        }
    }
}

pub fn extrusion_outline(board: &Board, footprint: &Footprint, body: &ExtrudedBody) -> Option<ShapePolySet> {
    let mut outline = ShapePolySet::new();
    if !untransformed_outline(board, footprint, body.layer, &mut outline) || outline.outline_count() == 0 {
        return None;
    }
    body.transform(&mut outline, footprint.pos);
    Some(outline)
}

pub fn extrusion_pin_outlines(footprint: &Footprint, body: &ExtrudedBody) -> (ShapePolySet, ShapePolySet) {
    let (mut pins, mut pegs) = (ShapePolySet::new(), ShapePolySet::new());
    let drilled = |pad: &&Pad| pad.padstack.drill.size.x > 0;
    for pad in footprint.pads.iter().filter(drilled) {
        let shrink = -pad.padstack.drill.size.x / 20;
        let target = if pad.attribute == PadAttrib::Npth { &mut pegs } else { &mut pins };
        transform_hole_to_polygon(pad, target, shrink, ARC_HIGH_DEF, ErrorLoc::Inside);
    }
    for set in [&mut pins, &mut pegs] {
        set.simplify();
        body.transform(set, footprint.pos);
    }
    (pins, pegs)
}

impl Parser<'_> {
    pub(super) fn parse_extruded_body(&mut self) -> Result<ExtrudedBody> {
        self.next()?;
        if !self.is("type") {
            return Err(self.lx.expecting("type"));
        }
        self.next()?;
        if !self.is("extruded") {
            return Err(self.lx.expecting("extruded"));
        }
        self.need_right()?;
        let mut body = ExtrudedBody::default();
        while self.next_list()? {
            if self.is("hide") {
                body.show = !self.parse_maybe_absent_bool(true)?;
            } else if self.is("uuid") {
                self.next()?;
                body.uuid = Kiid::parse(self.lx.text()).unwrap_or(body.uuid);
                self.need_right()?;
            } else if self.is("overall_height") {
                body.height = self.parse_board_units("overall height")?;
                self.need_right()?;
            } else if self.is("body_pcb_gap") {
                body.standoff = self.parse_board_units("body pcb gap")?;
                self.need_right()?;
            } else if self.is("layer") {
                self.lx.need_symbol_or_number()?;
                body.layer = match self.lx.text() {
                    "auto" => ExtrusionLayer::Auto,
                    "pad_bbox" => ExtrusionLayer::PadBox,
                    name => PcbLayerId::name_to_layer(name).map_or(body.layer, ExtrusionLayer::Layer),
                };
                self.need_right()?;
            } else if self.is("material") {
                self.lx.need_symbol_or_number()?;
                body.material = match self.lx.text() {
                    "matte" => ExtrusionMaterial::Matte,
                    "metal" => ExtrusionMaterial::Metal,
                    "copper" => ExtrusionMaterial::Copper,
                    _ => ExtrusionMaterial::Plastic,
                };
                self.need_right()?;
            } else if self.is("color") {
                self.next()?;
                if !self.is("unspecified") {
                    let red = self.lx.parse_double_cur()?;
                    body.color = Some([red, self.parse_double("green")?, self.parse_double("blue")?, self.parse_double("alpha")?]);
                }
                self.need_right()?;
            } else if self.is("offset") || self.is("scale") || self.is("rotate") {
                let name = self.lx.text().to_owned();
                self.need_left()?;
                self.next()?;
                if !self.is("xyz") {
                    return Err(self.lx.expecting("xyz"));
                }
                let value = [self.parse_double("x value")?, self.parse_double("y value")?, self.parse_double("z value")?];
                match name.as_str() {
                    "offset" => body.offset = value,
                    "scale" => body.scale = value,
                    _ => body.rotation = value,
                }
                self.need_right()?;
                self.need_right()?;
            } else {
                return Err(self.lx.expecting("hide, uuid, overall_height, body_pcb_gap, layer, material, color, offset, scale, or rotate"));
            }
        }
        debug_assert_eq!(self.lx.cur_tok(), Tok::Right);
        Ok(body)
    }
}

impl Out<'_> {
    pub(super) fn format_extruded_body(&mut self, body: &ExtrudedBody) {
        if body.height <= 0 {
            return;
        }
        self.print("(model");
        self.print("(type extruded)");
        self.print(&format!("(uuid \"{}\")", body.uuid));
        self.format_bool("hide", !body.show);
        self.print(&format!("(overall_height {})", iu(body.height)));
        self.print(&format!("(body_pcb_gap {})", iu(body.standoff)));
        match body.layer {
            ExtrusionLayer::PadBox => self.print("(layer pad_bbox)"),
            ExtrusionLayer::Layer(layer) => self.print(&format!("(layer \"{}\")", layer.name())),
            ExtrusionLayer::Auto => self.print("(layer auto)"),
        }
        self.print(&format!("(material {})", body.material.token()));
        match body.color {
            Some(color) => self.print(&format!("(color {})", color.map(format_double2str).join(" "))),
            None => self.print("(color unspecified)"),
        }
        for (name, v) in [("offset", body.offset), ("scale", body.scale), ("rotate", body.rotation)] {
            self.print(&format!("({name} (xyz {}))", v.map(format_double2str).join(" ")));
        }
        self.print(")");
    }
}
