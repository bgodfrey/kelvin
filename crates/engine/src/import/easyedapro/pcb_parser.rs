// Port of KiCad 10.0.8 pcbnew/pcb_io/easyedapro/pcb_io_easyedapro_parser.cpp: the shape, contour, pad and
// footprint readers. `ParseBoard` is in pcb_board.rs.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::font::fontconfig::find_font_report;
use crate::font::strings::{escape_string, EscapeContext};
use crate::font::KICAD_FONT_NAME;
use crate::geom::convert_basic_shapes_to_polygon::{transform_circle_to_line_chain, transform_round_chamfered_rect_to_polygon};
use crate::geom::eda_angle::EdaAngle as GeomAngle;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::trigo::rotate_point_d_around;
use crate::geom::util::ki_round;
use crate::geom::vector2d::V2D;
use crate::geom::V2;
use crate::import::easyeda::common::{line_chain, set_poly_shape};
use crate::import::easyeda::pcb_parser::{add_courtyard_and_reference, add_hidden_user_field, smd_mask};
use crate::import::easyeda::IoError;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::{Footprint, Model3d};
use crate::pcb::group::Group;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::{DrillShape, PadShape, Primitive};
use crate::pcb::shape::{FillType, Shape, ShapeType, ARC_HIGH_DEF};
use crate::pcb::text::{EdaText, Field, FieldId, HAlign, VAlign};
use crate::pcb::trigo::{EdaAngle, ANGLE_90};
use crate::pcb::units::{format_g, mm_to_iu};
use crate::pcb::zone::Zone;

use super::json::{at, double, double_at, int, int_at, size, string, string_at};
use super::parser::{devices_map, PcbAttr};

const QUERY_MODEL_UUID_KEY: &str = "JLC_3DModel_Q";
const MODEL_SIZE_KEY: &str = "JLC_3D_Size";

pub fn scale_size(value: f64) -> f64 {
    f64::from(ki_round(value * 25400.0 / 500.0)) * 500.0
}

pub fn scale_size_v(value: V2D) -> V2D {
    V2D::new(scale_size(value.x), scale_size(value.y))
}

pub fn scale_pos(value: V2D) -> V2D {
    V2D::new(scale_size(value.x), -scale_size(value.y))
}

pub fn convert(value: &str) -> Result<f64, IoError> {
    crate::import::easyeda::base::to_c_double(value).ok_or_else(|| IoError(format!("Failed to parse value: '{value}'")))
}

use crate::ctext::user_layer;

pub fn layer_to_ki(layer: i32) -> PcbLayerId {
    match layer {
        1 => F_CU,
        2 => B_CU,
        3 => F_SILKS,
        4 => B_SILKS,
        5 => F_MASK,
        6 => B_MASK,
        7 => F_PASTE,
        8 => B_PASTE,
        9 => F_FAB,
        10 => B_FAB,
        11 | 12 => EDGE_CUTS,
        13 => DWGS_USER,
        14 => ECO2_USER,
        id @ 15..=44 => PcbLayerId(IN1_CU.0 + 2 * (id - 15)),
        48 | 49 => F_FAB,
        53 => user_layer(4),
        54 => user_layer(5),
        55 => user_layer(6),
        56 => user_layer(7),
        _ => USER_1,
    }
}

pub fn align_text(text: &mut EdaText, align: i32) {
    let (v, h) = match align {
        1 => (VAlign::Top, HAlign::Left),
        2 => (VAlign::Center, HAlign::Left),
        3 => (VAlign::Bottom, HAlign::Left),
        4 => (VAlign::Top, HAlign::Center),
        5 => (VAlign::Center, HAlign::Center),
        6 => (VAlign::Bottom, HAlign::Center),
        7 => (VAlign::Top, HAlign::Right),
        8 => (VAlign::Center, HAlign::Right),
        9 => (VAlign::Bottom, HAlign::Right),
        _ => return,
    };
    text.v_align = v;
    text.h_align = h;
}

pub fn to_v2(value: V2D) -> V2 {
    value.to_v2()
}

pub fn new_shape(kind: ShapeType) -> Shape {
    Shape::new(kind)
}

pub fn set_filled(shape: &mut Shape, filled: bool) {
    shape.base.fill = if filled { FillType::FilledShape } else { FillType::NoFill };
}

pub fn new_group() -> Group {
    Group { name: String::new(), uuid: Kiid::random(), locked: false, lib_id: None, members: Vec::new() }
}

pub fn set_zone_layer(zone: &mut Zone, layer: PcbLayerId) {
    zone.set_layer_set(Lset::of(&[layer]));
}

pub fn append_zone_outline(zone: &mut Zone, set: &ShapePolySet) {
    for polygon in set.cpolygons() {
        zone.outline.extend(polygon.iter().map(line_chain));
    }
}

pub fn set_filled_polys(zone: &mut Zone, layer: PcbLayerId, fill: &ShapePolySet) {
    let entry = zone.fills.entry(layer).or_default();
    entry.outlines = (0..fill.outline_count()).map(|index| line_chain(fill.coutline(index))).collect();
    entry.islands.clear();
}

pub fn rule_area(flags: &BTreeSet<i32>, layer: PcbLayerId) -> Zone {
    let mut zone = Zone::new();
    zone.net = 0;
    zone.is_rule_area = true;
    zone.do_not_allow_footprints = flags.contains(&2);
    zone.do_not_allow_zone_fills = flags.contains(&7) || flags.contains(&6) || flags.contains(&8);
    zone.do_not_allow_pads = flags.contains(&7);
    zone.do_not_allow_tracks = flags.contains(&7) || flags.contains(&5);
    zone.do_not_allow_vias = flags.contains(&7);
    set_zone_layer(&mut zone, layer);
    zone
}

pub fn int_set(json: &Value) -> Result<BTreeSet<i32>, IoError> {
    match json {
        Value::Array(items) => items.iter().map(int).collect(),
        other => Err(IoError(format!("[json.exception.type_error.302] type must be array, but is {}", super::json::type_name(other)))),
    }
}

fn arc_center(start: V2D, end: V2D, angle: f64) -> V2D {
    let delta = end - start;
    let mid = start + V2D::new(delta.x / 2.0, delta.y / 2.0);
    let ha = angle / 2.0;
    let hd = delta.euclidean_norm() / 2.0;
    let cdist = hd / ha.to_radians().tan();
    mid + delta.perpendicular().resize(cdist)
}

fn point(poly_data: &Value, i: &mut usize) -> Result<V2D, IoError> {
    *i += 1;
    let x = double_at(poly_data, *i)?;
    *i += 1;
    let y = double_at(poly_data, *i)?;
    Ok(V2D::new(x, y))
}

fn next_double(poly_data: &Value, i: &mut usize) -> Result<f64, IoError> {
    *i += 1;
    double_at(poly_data, *i)
}

fn rotate_shape(shape: &mut Shape, centre: V2D, angle: f64) {
    shape.base.rotate(to_v2(centre), EdaAngle(angle), ARC_HIGH_DEF);
}

pub fn parse_poly(poly_data: &Value, closed: bool, in_fill: bool) -> Result<Vec<Shape>, IoError> {
    let mut results = Vec::new();
    let mut prev_pt = V2D::new(0.0, 0.0);
    let count = size(poly_data);
    let mut i = 0;
    while i < count {
        let val = at(poly_data, i)?;
        if let Value::String(command) = val {
            match command.as_str() {
                "CIRCLE" => {
                    let center = point(poly_data, &mut i)?;
                    let r = next_double(poly_data, &mut i)?;
                    let mut shape = new_shape(ShapeType::Circle);
                    shape.base.start = to_v2(scale_pos(center));
                    shape.base.end = to_v2(scale_pos(center + V2D::new(r, 0.0)));
                    set_filled(&mut shape, closed);
                    results.push(shape);
                }
                "R" => {
                    let start = point(poly_data, &mut i)?;
                    let size_x = next_double(poly_data, &mut i)?;
                    let size_y = -next_double(poly_data, &mut i)?;
                    let size = V2D::new(size_x, size_y);
                    let angle = next_double(poly_data, &mut i)?;
                    let cr = if i + 1 < count { next_double(poly_data, &mut i)? } else { 0.0 };
                    if cr == 0.0 {
                        let mut shape = new_shape(ShapeType::Rectangle);
                        shape.base.start = to_v2(scale_pos(start));
                        shape.base.end = to_v2(scale_pos(start + size));
                        set_filled(&mut shape, closed);
                        rotate_shape(&mut shape, scale_pos(start), angle);
                        results.push(shape);
                    } else {
                        let end = start + size;
                        let mut add_segment = |a: V2D, b: V2D| {
                            let mut shape = new_shape(ShapeType::Segment);
                            shape.base.start = to_v2(scale_pos(a));
                            shape.base.end = to_v2(scale_pos(b));
                            set_filled(&mut shape, closed);
                            rotate_shape(&mut shape, scale_pos(start), angle);
                            results.push(shape);
                        };
                        add_segment(V2D::new(start.x + cr, start.y), V2D::new(end.x - cr, start.y));
                        add_segment(V2D::new(end.x, start.y - cr), V2D::new(end.x, end.y + cr));
                        add_segment(V2D::new(start.x + cr, end.y), V2D::new(end.x - cr, end.y));
                        add_segment(V2D::new(start.x, start.y - cr), V2D::new(start.x, end.y + cr));
                        let mut add_arc = |a: V2D, b: V2D, center: V2D| {
                            let mut shape = new_shape(ShapeType::Arc);
                            shape.base.start = to_v2(scale_pos(a));
                            shape.base.end = to_v2(scale_pos(b));
                            shape.base.arc_center = to_v2(scale_pos(center));
                            set_filled(&mut shape, closed);
                            rotate_shape(&mut shape, scale_pos(start), angle);
                            results.push(shape);
                        };
                        add_arc(V2D::new(end.x - cr, start.y), V2D::new(end.x, start.y - cr), V2D::new(end.x - cr, start.y - cr));
                        add_arc(V2D::new(end.x, end.y + cr), V2D::new(end.x - cr, end.y), V2D::new(end.x - cr, end.y + cr));
                        add_arc(V2D::new(start.x + cr, end.y), V2D::new(start.x, end.y + cr), V2D::new(start.x + cr, end.y + cr));
                        add_arc(V2D::new(start.x, start.y - cr), V2D::new(start.x + cr, start.y), V2D::new(start.x + cr, start.y - cr));
                    }
                }
                "ARC" | "CARC" => {
                    let angle = next_double(poly_data, &mut i)? / if in_fill { 10.0 } else { 1.0 };
                    let end = point(poly_data, &mut i)?;
                    let mut shape = new_shape(ShapeType::Arc);
                    if angle < 0.0 {
                        shape.base.start = to_v2(scale_pos(prev_pt));
                        shape.base.end = to_v2(scale_pos(end));
                    } else {
                        shape.base.start = to_v2(scale_pos(end));
                        shape.base.end = to_v2(scale_pos(prev_pt));
                    }
                    shape.base.arc_center = to_v2(scale_pos(arc_center(prev_pt, end, angle)));
                    set_filled(&mut shape, closed);
                    results.push(shape);
                    prev_pt = end;
                }
                "L" => {
                    let mut chain = ShapeLineChain::new();
                    chain.append(to_v2(scale_pos(prev_pt)), false);
                    while i + 2 < count && at(poly_data, i + 1)?.is_number() {
                        let pt = point(poly_data, &mut i)?;
                        chain.append(to_v2(scale_pos(pt)), false);
                        prev_pt = pt;
                    }
                    if closed {
                        if chain.point_count() > 2 {
                            chain.set_closed(true);
                            let mut shape = new_shape(ShapeType::Poly);
                            set_filled(&mut shape, true);
                            set_poly_shape(&mut shape.base, &ShapePolySet::from_outline(&chain));
                            results.push(shape);
                        }
                    } else {
                        for s in 0..chain.segment_count() {
                            let seg = chain.segment(s);
                            let mut shape = new_shape(ShapeType::Segment);
                            shape.base.start = seg.a;
                            shape.base.end = seg.b;
                            results.push(shape);
                        }
                    }
                }
                _ => {}
            }
        } else if val.is_number() {
            prev_pt.x = double(at(poly_data, i)?)?;
            i += 1;
            prev_pt.y = double(at(poly_data, i)?)?;
        }
        i += 1;
    }
    Ok(results)
}

pub fn parse_contour(poly_data: &Value, in_fill: bool, max_error: i32) -> Result<ShapeLineChain, IoError> {
    let mut result = ShapeLineChain::new();
    let mut prev_pt = V2D::new(0.0, 0.0);
    let count = size(poly_data);
    let mut i = 0;
    while i < count {
        let val = at(poly_data, i)?;
        if let Value::String(command) = val {
            match command.as_str() {
                "CIRCLE" => {
                    let center = point(poly_data, &mut i)?;
                    let r = next_double(poly_data, &mut i)?;
                    transform_circle_to_line_chain(&mut result, to_v2(scale_pos(center)), scale_size(r) as i32, max_error, ErrorLoc::Inside, 0);
                }
                "R" => {
                    let start = point(poly_data, &mut i)?;
                    let size = V2D::new(next_double(poly_data, &mut i)?, next_double(poly_data, &mut i)?);
                    let angle = next_double(poly_data, &mut i)?;
                    let cr = if i + 1 < count { next_double(poly_data, &mut i)? } else { 0.0 };
                    let kstart = scale_pos(start);
                    let ksize = scale_size_v(size);
                    let mut kcenter = kstart + V2D::new(ksize.x / 2.0, ksize.y / 2.0);
                    rotate_point_d_around(&mut kcenter, kstart, GeomAngle::degrees(angle));
                    let mut poly = ShapePolySet::new();
                    transform_round_chamfered_rect_to_polygon(
                        &mut poly,
                        to_v2(kcenter),
                        to_v2(ksize),
                        GeomAngle::degrees(angle),
                        scale_size(cr) as i32,
                        0.0,
                        0,
                        0,
                        max_error,
                        ErrorLoc::Inside,
                    );
                    result.append_chain(poly.coutline(0));
                }
                "ARC" | "CARC" => {
                    let mut angle = next_double(poly_data, &mut i)?;
                    if in_fill {
                        angle /= 10.0;
                    }
                    let end = point(poly_data, &mut i)?;
                    let center = arc_center(prev_pt, end, angle);
                    let mut sarc = ShapeArc::default();
                    sarc.construct_from_start_end_center(
                        to_v2(scale_pos(prev_pt)),
                        to_v2(scale_pos(end)),
                        to_v2(scale_pos(center)),
                        angle >= 0.0,
                        0.0,
                    );
                    result.append_arc_with_error(&sarc, max_error);
                    prev_pt = end;
                }
                "C" => {
                    let pt1 = point(poly_data, &mut i)?;
                    let pt2 = point(poly_data, &mut i)?;
                    let pt3 = point(poly_data, &mut i)?;
                    let control = [prev_pt, pt1, pt2, pt3]
                        .iter()
                        .map(|p| {
                            let p = to_v2(scale_pos(*p));
                            crate::font::geometry::V2D::new(f64::from(p.x), f64::from(p.y))
                        })
                        .collect();
                    for p in crate::font::bezier::flatten(control, f64::from(max_error)) {
                        result.append(V2::new(ki_round(p.x), ki_round(p.y)), false);
                    }
                    prev_pt = pt3;
                }
                "L" => {
                    result.append(to_v2(scale_pos(prev_pt)), false);
                    while i + 2 < count && at(poly_data, i + 1)?.is_number() {
                        let pt = point(poly_data, &mut i)?;
                        result.append(to_v2(scale_pos(pt)), false);
                        prev_pt = pt;
                    }
                }
                _ => {}
            }
        } else if val.is_number() {
            prev_pt.x = double(at(poly_data, i)?)?;
            i += 1;
            prev_pt.y = double(at(poly_data, i)?)?;
        }
        i += 1;
    }
    Ok(result)
}

pub fn parse_contour_default(poly_data: &Value, in_fill: bool) -> Result<ShapeLineChain, IoError> {
    parse_contour(poly_data, in_fill, ShapeArc::default_accuracy_for_pcb())
}

#[derive(Debug, Default)]
pub struct FontLog {
    pub loaded: Vec<String>,
    pub load_info: Vec<String>,
}

impl FontLog {
    pub fn get_font(&mut self, name: &str) {
        if name.is_empty() || name.starts_with(KICAD_FONT_NAME) || self.loaded.iter().any(|loaded| loaded == name) {
            return;
        }
        self.loaded.push(name.to_string());
        self.load_info.extend(find_font_report(name, false, false));
    }
}

pub fn create_pad(fp_pos: V2, copper_layers: i32, line: &Value) -> Result<Pad, IoError> {
    string_at(line, 1)?;
    let klayer = layer_to_ki(int_at(line, 4)?);
    let pad_number = string_at(line, 5)?;
    let center = V2D::new(double_at(line, 6)?, double_at(line, 7)?);
    let orientation = double_at(line, 8)?;
    let pad_hole = at(line, 9)?;
    let pad_shape = at(line, 10)?;

    let mut pad = Pad::new(fp_pos, copper_layers);
    pad.number = pad_number;
    pad.pos = to_v2(scale_pos(center));
    pad.set_orientation(EdaAngle(orientation));

    let mut has_hole = false;
    if !pad_hole.is_null() && size(pad_hole) > 0 {
        let hole_shape = string(at(pad_hole, 0)?)?;
        if hole_shape == "ROUND" || hole_shape == "SLOT" {
            let mut drill = V2D::new(double_at(pad_hole, 1)?, double_at(pad_hole, 2)?);
            if drill.x > 0.0 || drill.y > 0.0 {
                has_hole = true;
                let mut drill_dir = 0.0;
                if at(line, 14)?.is_number() {
                    drill_dir = double_at(line, 14)?;
                }
                let deg = GeomAngle::degrees(drill_dir).normalized90().as_degrees();
                if deg.abs() >= 45.0 {
                    std::mem::swap(&mut drill.x, &mut drill.y);
                }
                if hole_shape == "SLOT" {
                    pad.padstack.drill.shape = DrillShape::Oblong;
                }
                pad.padstack.drill.size = to_v2(scale_size_v(drill));
                pad.padstack.layer_set = Pad::pth_mask();
                pad.set_attribute(PadAttrib::Pth);
            }
        }
    }
    if !has_hole {
        if klayer == F_CU {
            pad.padstack.layer_set = smd_mask();
        } else if klayer == B_CU {
            pad.padstack.layer_set = Lset::of(&[B_CU, B_PASTE, B_MASK]);
        }
        pad.set_attribute(PadAttrib::Smd);
    }

    let pad_sh = string(at(pad_shape, 0)?)?;
    let shape_size = || -> Result<V2, IoError> { Ok(to_v2(scale_size_v(V2D::new(double_at(pad_shape, 1)?, double_at(pad_shape, 2)?)))) };
    match pad_sh.as_str() {
        "RECT" => {
            let size = shape_size()?;
            let cr_p = if size_of(pad_shape) > 3 { double_at(pad_shape, 3)? } else { 0.0 };
            pad.padstack.set_size(size, F_CU);
            let shape = &mut pad.padstack.copper_layer_mut(F_CU).shape;
            if cr_p == 0.0 {
                shape.shape = PadShape::Rectangle;
            } else {
                shape.shape = PadShape::RoundRect;
                shape.round_rect_radius_ratio = (cr_p / 100.0).clamp(0.0, 0.5);
            }
        }
        "ELLIPSE" => {
            let size = shape_size()?;
            pad.padstack.set_size(size, F_CU);
            pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Circle;
        }
        "OVAL" => {
            let size = shape_size()?;
            pad.padstack.set_size(size, F_CU);
            pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Oval;
        }
        "POLY" | "POLYGON" => {
            {
                let shape = &mut pad.padstack.copper_layer_mut(F_CU).shape;
                shape.shape = PadShape::Custom;
                shape.anchor_shape = PadShape::Circle;
            }
            pad.padstack.set_size(V2::new(1, 1), F_CU);
            let mut contour = parse_contour_default(at(pad_shape, 1)?, false)?;
            if contour.point_count() > 2 {
                contour.set_closed(true);
                let mut shape = new_shape(ShapeType::Poly);
                set_filled(&mut shape, true);
                set_poly_shape(&mut shape.base, &ShapePolySet::from_outline(&contour));
                shape.set_layer(klayer);
                shape.base.stroke.width = 0;
                shape.base.move_by(-pad.pos);
                pad.padstack.copper_layer_mut(F_CU).custom_shapes.push(Primitive { shape, proxy: false });
            }
        }
        _ => {}
    }
    pad.padstack.set_thermal_spoke_angle(ANGLE_90, F_CU);
    Ok(pad)
}

fn size_of(json: &Value) -> usize {
    size(json)
}

fn has_field(footprint: &Footprint, name: &str) -> bool {
    footprint.fields.iter().any(|field| field.id == FieldId::User && field.name == name)
}

fn iu_to_mm(value: f64) -> f64 {
    value / 1_000_000.0
}

pub fn fill_footprint_model_info(footprint: &mut Footprint, model_uuid: &str, model_title: &str, model_transform: &str) -> Result<(), IoError> {
    let kicad_model_prefix = "${KIPRJMOD}/EASYEDA_MODELS/";
    let mut offset = [0.0f64; 3];
    let mut rotation = [0.0f64; 3];
    if !model_uuid.is_empty() && !has_field(footprint, QUERY_MODEL_UUID_KEY) {
        add_hidden_user_field(footprint, QUERY_MODEL_UUID_KEY, model_uuid);
    }
    if !model_transform.is_empty() && !has_field(footprint, MODEL_SIZE_KEY) {
        let arr = crate::import::easyeda::base::wx_split(model_transform, ',');
        let get = |index: usize| -> Result<f64, IoError> {
            let value = arr.get(index).ok_or_else(|| IoError(format!("Failed to parse value: '{}'", "")))?;
            convert(value)
        };
        let fit_x = iu_to_mm(scale_size(get(0)?));
        let fit_y = iu_to_mm(scale_size(get(1)?));
        if fit_x > 0.0 && fit_y > 0.0 {
            add_hidden_user_field(footprint, MODEL_SIZE_KEY, &format!("{} {}", format_g(fit_x, 6), format_g(fit_y, 6)));
        }
        rotation[2] = -get(3)?;
        rotation[0] = -get(4)?;
        rotation[1] = -get(5)?;
        offset[0] = iu_to_mm(scale_size(get(6)?));
        offset[1] = iu_to_mm(scale_size(get(7)?));
        offset[2] = iu_to_mm(scale_size(get(8)?));
    }
    if !model_title.is_empty() && footprint.models.is_empty() {
        footprint.models.push(Model3d {
            filename: format!("{kicad_model_prefix}{}.step", escape_string(model_title, EscapeContext::Filename)),
            offset,
            scale: [1.0; 3],
            rotation,
            opacity: 1.0,
            show: true,
        });
    }
    Ok(())
}

fn get_def<'a>(map: &'a std::collections::BTreeMap<String, String>, key: &str, default: &'a str) -> &'a str {
    map.get(key).map(String::as_str).unwrap_or(default)
}

pub fn fill_shapes(poly_data_list: &Value, layer: PcbLayerId, in_fill: bool) -> Result<(Vec<Shape>, Option<Group>), IoError> {
    let wrapped;
    let list = if at(poly_data_list, 0)?.is_array() {
        poly_data_list
    } else {
        wrapped = Value::Array(vec![poly_data_list.clone()]);
        &wrapped
    };
    let mut poly_set = ShapePolySet::new();
    for poly_data in list.as_array().into_iter().flatten() {
        let mut contour = parse_contour_default(poly_data, in_fill)?;
        contour.set_closed(true);
        poly_set.add_outline(&contour);
    }
    poly_set.rebuild_holes_from_contours();
    let mut group = if poly_set.outline_count() > 1 { Some(new_group()) } else { None };
    let mut shapes = Vec::new();
    for polygon in poly_set.cpolygons() {
        let mut shape = new_shape(ShapeType::Poly);
        set_filled(&mut shape, true);
        set_poly_shape(&mut shape.base, &ShapePolySet::from_polygon(polygon));
        shape.set_layer(layer);
        shape.base.stroke.width = 0;
        if let Some(group) = &mut group {
            group.members.push(shape.uuid);
        }
        shapes.push(shape);
    }
    Ok((shapes, group))
}

pub fn parse_footprint(project: &Value, fp_uuid: &str, lines: &[Value]) -> Result<Footprint, IoError> {
    let mut footprint = Footprint::new();
    let copper_layers = 32;
    for field in &mut footprint.fields {
        field.text.base.set_text_size(V2::new(mm_to_iu(1.0), mm_to_iu(1.0)));
        field.text.base.stroke_width = mm_to_iu(0.15);
    }

    for line in lines {
        if size(line) == 0 {
            continue;
        }
        let line_type = string_at(line, 0)?;
        match line_type.as_str() {
            "POLY" | "PAD" | "FILL" | "ATTR" => {
                string_at(line, 1)?;
                string_at(line, 3)?;
                let klayer = layer_to_ki(int_at(line, 4)?);
                match line_type.as_str() {
                    "POLY" => {
                        let thickness = double_at(line, 5)?;
                        for mut shape in parse_poly(at(line, 6)?, false, false)? {
                            shape.set_layer(klayer);
                            shape.base.stroke.width = scale_size(thickness) as i32;
                            footprint.drawings.push(Drawing::Shape(shape));
                        }
                    }
                    "PAD" => {
                        let pad = create_pad(footprint.pos, copper_layers, line)?;
                        footprint.pads.push(pad);
                    }
                    "FILL" => {
                        let poly_data_list = at(line, 7)?;
                        if !poly_data_list.is_null() && size(poly_data_list) > 0 {
                            let (shapes, group) = fill_shapes(poly_data_list, klayer, false)?;
                            footprint.drawings.extend(shapes.into_iter().map(Drawing::Shape));
                            footprint.groups.extend(group);
                        }
                    }
                    _ => {
                        let attr = PcbAttr::from_json(line)?;
                        if attr.key == "Designator" {
                            reference_field(&mut footprint).text.base.text = attr.value;
                        }
                    }
                }
            }
            "REGION" => {
                string_at(line, 1)?;
                let klayer = layer_to_ki(int_at(line, 3)?);
                let flags = int_set(at(line, 5)?)?;
                for poly_data in at(line, 6)?.as_array().into_iter().flatten() {
                    let mut poly_set = ShapePolySet::new();
                    for mut shape in parse_poly(poly_data, true, false)? {
                        set_filled(&mut shape, true);
                        crate::pcb::item_polygons::shape_to_polygon(&shape.base, &mut poly_set, 0, ARC_HIGH_DEF, ErrorLoc::Inside, false);
                    }
                    poly_set.simplify();
                    let mut zone = rule_area(&flags, klayer);
                    append_zone_outline(&mut zone, &poly_set);
                    footprint.zones.push(zone);
                }
            }
            _ => {}
        }
    }

    if let Value::Object(map) = project
        && map.contains_key("devices")
    {
        let devices = devices_map(&map["devices"])?;
        let comp_attrs = devices
            .values()
            .find(|device| device.attributes.get("Footprint").is_some_and(|fp| fp == fp_uuid))
            .map(|device| device.attributes.clone())
            .unwrap_or_default();
        let model_uuid = get_def(&comp_attrs, "3D Model", "").to_string();
        let model_title = get_def(&comp_attrs, "3D Model Title", &model_uuid).to_string();
        let model_transform = get_def(&comp_attrs, "3D Model Transform", "").to_string();
        fill_footprint_model_info(&mut footprint, &model_uuid, &model_title, &model_transform)?;
    }

    let board = Board::default();
    add_courtyard_and_reference(&mut footprint, &board, board.design.max_error);
    Ok(footprint)
}

pub fn reference_field(footprint: &mut Footprint) -> &mut Field {
    footprint.fields.iter_mut().find(|f| f.id == FieldId::Reference).expect("mandatory fields exist")
}

pub fn value_field(footprint: &mut Footprint) -> &mut Field {
    footprint.fields.iter_mut().find(|f| f.id == FieldId::Value).expect("mandatory fields exist")
}
