// Port of KiCad 10.0.8 pcbnew/exporters/export_gencad_writer.cpp.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use crate::font::{Metrics, TextItem};
use crate::geom::convert_basic_shapes_to_polygon::transform_round_chamfered_rect_to_polygon;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::stl_sort;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::footprint::{Footprint, FP_THROUGH_HOLE};
use crate::pcb::footprint_flip::flip_footprint;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::Pad;
use crate::pcb::padstack::PadShape;
use crate::pcb::shape::ShapeType;
use crate::pcb::shape_geom::geom_angle;
use crate::pcb::text::FieldId;
use crate::pcb::text_polygons::attributes;
use crate::pcb::text_vars::field_shown_text;
use crate::pcb::track::{BoardTrack, Via, via_layer_set};
use crate::pcb::trigo::{calc_arc_center, rotate_point, EdaAngle, ANGLE_0};
use crate::pcb::units::{ki_round, IU_PER_MILS};

use super::hash_eda::{drawing_key, pad_key, HASH_LAYER, HASH_POS, HASH_ROT, REL_COORD};
use super::pad_compare::pad_compare;
use super::BUILD_VERSION;

const SCALE_FACTOR: f64 = 1000.0 * IU_PER_MILS;

#[derive(Debug, Clone, Default)]
pub struct GencadOptions {
    pub flip_bottom_pads: bool,
    pub use_unique_pins: bool,
    pub use_individual_shapes: bool,
    pub store_origin_coords: bool,
    pub offset: V2,
}

pub fn fmt_double(value: f64) -> String {
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value < 0.0 { "-inf" } else { "inf" }.to_string();
    }
    let sign = if value < 0.0 { "-" } else { "" };
    let scientific = format!("{:e}", value.abs());
    let (mantissa, exponent) = scientific.split_once('e').expect("exponent form");
    let exponent: i32 = exponent.parse().expect("an exponent");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    if !(-4..16).contains(&exponent) {
        let (lead, rest) = digits.split_at(1);
        let point = if rest.is_empty() { "" } else { "." };
        return format!("{sign}{lead}{point}{rest}e{}{:02}", if exponent < 0 { '-' } else { '+' }, exponent.abs());
    }
    if exponent < 0 {
        return format!("{sign}0.{}{digits}", "0".repeat((-exponent - 1) as usize));
    }
    let int_len = exponent as usize + 1;
    if digits.len() <= int_len {
        format!("{sign}{digits}{}", "0".repeat(int_len - digits.len()))
    } else {
        let (whole, fraction) = digits.split_at(int_len);
        format!("{sign}{whole}.{fraction}")
    }
}

fn d(value: f64) -> String {
    fmt_double(value)
}

fn scaled(value: i32) -> String {
    d(f64::from(value) / SCALE_FACTOR)
}

fn gencad_layer_name(cu_count: i32, id: PcbLayerId) -> String {
    if id.is_copper() {
        return if id == F_CU {
            "TOP".to_string()
        } else if id == B_CU {
            "BOTTOM".to_string()
        } else if id.0 <= 14 {
            format!("INNER{}", cu_count - id.0 - 1)
        } else {
            format!("LAYER{}", id.0)
        };
    }
    match id {
        B_ADHES => "B.Adhes",
        F_ADHES => "F.Adhes",
        B_PASTE => "SOLDERPASTE_BOTTOM",
        F_PASTE => "SOLDERPASTE_TOP",
        B_SILKS => "SILKSCREEN_BOTTOM",
        F_SILKS => "SILKSCREEN_TOP",
        B_MASK => "SOLDERMASK_BOTTOM",
        F_MASK => "SOLDERMASK_TOP",
        DWGS_USER => "Dwgs.User",
        CMTS_USER => "Cmts.User",
        ECO1_USER => "Eco1.User",
        ECO2_USER => "Eco2.User",
        EDGE_CUTS => "Edge.Cuts",
        MARGIN => "Margin",
        F_CRTYD => "F_CrtYd",
        B_CRTYD => "B_CrtYd",
        F_FAB => "F_Fab",
        B_FAB => "B_Fab",
        _ => "BAD-INDEX!",
    }
    .to_string()
}

fn gencad_layer_name_flipped(cu_count: i32, id: PcbLayerId) -> String {
    if (1..=14).contains(&id.0) {
        return format!("INNER{}", 14 - id.0);
    }
    gencad_layer_name(cu_count, id)
}

fn escape_string(text: &str) -> String {
    text.replace('"', "\\\"")
}

fn fmt_mask(set: Lset) -> String {
    let bits = set.and(Lset::all_cu()).0;
    if bits == 0 { String::new() } else { format!("{bits:b}") }
}

fn fp_relative(footprint: &Footprint, point: V2) -> V2 {
    rotate_point(point - footprint.pos, -footprint.orient)
}

fn via_width(via: &Via) -> i32 {
    via.padstack.copper_layer(F_CU).shape.size.x
}

const HASH_FLAGS: i32 = HASH_POS | REL_COORD | HASH_ROT | HASH_LAYER;

fn footprint_key(board: &Board, connectivity: &ConnectivityData, index: usize) -> Vec<String> {
    let footprint = &board.footprints[index];
    let mut keys: Vec<String> = footprint
        .drawings
        .iter()
        .map(|drawing| drawing_key(drawing, Some(footprint), HASH_FLAGS))
        .filter(|key| key != "0")
        .collect();
    keys.extend((0..).zip(footprint.pads.iter()).map(|(pi, pad)| {
        let item = ItemRef::Pad { footprint: index as u32, pad: pi };
        pad_key(board, pad, Some(footprint), HASH_FLAGS, |layer| connectivity.flash_layer(board, item, layer))
    }));
    keys.sort();
    keys
}

fn via_sort(board: &Board, a: &Via, b: &Via) -> bool {
    if via_width(a) != via_width(b) {
        return via_width(a) < via_width(b);
    }
    let (drill_a, drill_b) = (a.drill_value(&board.legacy, board.net_name(a.net)), b.drill_value(&board.legacy, board.net_name(b.net)));
    if drill_a != drill_b {
        return drill_a < drill_b;
    }
    let (set_a, set_b) = (via_layer_set(board, a), via_layer_set(board, b));
    if set_a != set_b {
        return set_a.0 < set_b.0;
    }
    false
}

struct GencadExporter<'a> {
    board: &'a Board,
    file_name: &'a str,
    options: &'a GencadOptions,
    connectivity: &'a ConnectivityData,
    flipped: Vec<bool>,
    sub_ratsnest: BTreeMap<(usize, usize), i32>,
    component_shapes: Vec<Option<usize>>,
    shape_keys: Vec<Vec<String>>,
    shape_names: BTreeMap<usize, String>,
    out: String,
}

impl GencadExporter<'_> {
    fn map_x_to(&self, x: i32) -> String {
        d(f64::from(x - self.options.offset.x) / SCALE_FACTOR)
    }

    fn map_y_to(&self, y: i32) -> String {
        d(f64::from(self.options.offset.y - y) / SCALE_FACTOR)
    }

    fn shape_name(&self, index: usize) -> String {
        if self.options.use_individual_shapes {
            return self.board.footprints[index].reference().to_string();
        }
        self.component_shapes[index].and_then(|key| self.shape_names.get(&key)).cloned().unwrap_or_else(|| "invalid".to_string())
    }

    fn create_header_info_data(&mut self) {
        let block = &self.board.title_block;
        let origin = if self.options.store_origin_coords { (self.map_x_to(0), self.map_y_to(0)) } else { ("0".into(), "0".into()) };
        let _ = write!(
            self.out,
            "$HEADER\nGENCAD 1.4\nUSER \"KiCad {BUILD_VERSION}\"\nDRAWING \"{}\"\nREVISION \"{} {}\"\nUNITS INCH\nORIGIN {} {}\nINTERTRACK 0\n$ENDHEADER\n\n",
            self.file_name, block.revision, block.date, origin.0, origin.1
        );
    }

    fn create_board_section(&mut self) {
        self.out += "$BOARD\n";
        let (_, outline) = board_polygon_outlines(self.board, true);
        for polygon in outline.cpolygons() {
            for chain in polygon {
                for i in 0..chain.segment_count() {
                    let seg = chain.csegment(i);
                    let line = format!("LINE {} {} {} {}\n", self.map_x_to(seg.a.x), self.map_y_to(seg.a.y), self.map_x_to(seg.b.x), self.map_y_to(seg.b.y));
                    self.out += &line;
                }
            }
        }
        self.out += "$ENDBOARD\n\n";
    }

    fn write_pad_shape(&mut self, pad: &Pad) {
        let out = &mut self.out;
        let off = pad.padstack.copper_layer(F_CU).shape.offset;
        let size = pad.size(F_CU);
        let drill = scaled(pad.padstack.drill.size.x);
        let (dx, dy) = (size.x / 2, size.y / 2);
        match pad.shape(F_CU) {
            PadShape::Circle => {
                let _ = write!(out, " ROUND {drill}\nCIRCLE {} {} {}\n", scaled(off.x), scaled(-off.y), d(f64::from(size.x) / (SCALE_FACTOR * 2.0)));
            }
            PadShape::Rectangle => {
                let _ = write!(
                    out,
                    " RECTANGULAR {drill}\nRECTANGLE {} {} {} {}\n",
                    scaled(-dx + off.x),
                    scaled(-dy - off.y),
                    d(f64::from(dx) / (SCALE_FACTOR / 2.0)),
                    d(f64::from(dy) / (SCALE_FACTOR / 2.0))
                );
            }
            shape @ (PadShape::RoundRect | PadShape::Oval) => {
                let radius = if shape == PadShape::RoundRect { pad.padstack.round_rect_radius(F_CU) } else { size.x.min(size.y) / 2 };
                let line_x = size.x / 2 - radius;
                let line_y = size.y / 2 - radius;
                let _ = writeln!(out, " POLYGON {drill}");
                let arc = |out: &mut String, [x0, y0, x1, y1, cx, cy]: [i32; 6]| {
                    let _ = writeln!(out, "ARC {} {} {} {} {} {}", scaled(x0), scaled(y0), scaled(x1), scaled(y1), scaled(cx), scaled(cy));
                };
                let line = |out: &mut String, [x0, y0, x1, y1]: [i32; 4]| {
                    let _ = writeln!(out, "LINE {} {} {} {}", scaled(x0), scaled(y0), scaled(x1), scaled(y1));
                };
                arc(out, [off.x - line_x - radius, -off.y - line_y, off.x - line_x, -off.y - line_y - radius, off.x - line_x, -off.y - line_y]);
                if line_x > 0 {
                    line(out, [off.x - line_x, -off.y - line_y - radius, off.x + line_x, -off.y - line_y - radius]);
                }
                arc(out, [off.x + line_x, -off.y - line_y - radius, off.x + line_x + radius, -off.y - line_y, off.x + line_x, -off.y - line_y]);
                if line_y > 0 {
                    line(out, [off.x + line_x + radius, -off.y + line_y, off.x + line_x + radius, -off.y - line_y]);
                }
                arc(out, [off.x + line_x + radius, -off.y + line_y, off.x + line_x, -off.y + line_y + radius, off.x + line_x, -off.y + line_y]);
                if line_x > 0 {
                    line(out, [off.x - line_x, -off.y + line_y + radius, off.x + line_x, -off.y + line_y + radius]);
                }
                arc(out, [off.x - line_x, -off.y + line_y + radius, off.x - line_x - radius, -off.y + line_y, off.x - line_x, -off.y + line_y]);
                if line_y > 0 {
                    line(out, [off.x - line_x - radius, -off.y - line_y, off.x - line_x - radius, -off.y + line_y]);
                }
            }
            PadShape::Trapezoid => {
                let _ = writeln!(out, " POLYGON {drill}");
                let delta = pad.padstack.copper_layer(F_CU).shape.trapezoid_delta_size;
                let (ddx, ddy) = (delta.x / 2, delta.y / 2);
                let poly = [
                    V2::new(-dx + ddy, dy + ddx),
                    V2::new(dx - ddy, dy - ddx),
                    V2::new(dx + ddy, -dy + ddx),
                    V2::new(-dx - ddy, -dy - ddx),
                ];
                write_closed_outline(out, &poly, off);
            }
            PadShape::ChamferedRect => {
                let _ = writeln!(out, " POLYGON {drill}");
                let props = &pad.padstack.copper_layer(F_CU).shape;
                let mut outline = ShapePolySet::new();
                transform_round_chamfered_rect_to_polygon(
                    &mut outline,
                    V2::default(),
                    size,
                    geom_angle(pad.padstack.orientation),
                    pad.padstack.round_rect_radius(F_CU),
                    props.chamfered_rect_ratio,
                    props.chamfered_rect_positions,
                    0,
                    self.board.design.max_error,
                    ErrorLoc::Inside,
                );
                write_outline_lines(out, &outline, V2::default());
            }
            PadShape::Custom => {
                let _ = writeln!(out, " POLYGON {drill}");
                let outline = pad.merge_primitives_as_polygon(F_CU, self.board.design.max_error, ErrorLoc::Inside);
                write_outline_lines(out, &outline, off);
            }
        }
    }

    fn create_pads_shapes_section(&mut self) {
        let mut gc_seq = self.board.enabled_layers.cu_stack();
        gc_seq.reverse();
        let master_layermask = self.board.enabled_layers;
        let cu_count = self.board.copper_layer_count;
        self.out += "$PADS\n";
        let mut pads: Vec<(usize, usize)> =
            self.board.footprints.iter().enumerate().flat_map(|(fi, fp)| (0..fp.pads.len()).map(move |pi| (fi, pi))).collect();
        let board = self.board;
        let pad_at = |(fi, pi): (usize, usize)| &board.footprints[fi].pads[pi];
        stl_sort::sort_by(&mut pads, |a, b| pad_compare(pad_at(*a), pad_at(*b)) < 0);
        let mut vias: Vec<&Via> = self.board.tracks.iter().filter_map(|t| if let BoardTrack::Via(via) = t { Some(via) } else { None }).collect();
        stl_sort::sort_by(&mut vias, |a, b| via_sort(self.board, a, b));
        let mut unique: Vec<&Via> = Vec::new();
        for via in vias {
            if unique.last().is_none_or(|last| via_sort(self.board, last, via)) {
                unique.push(via);
            }
        }
        for via in &unique {
            let drill = via.drill_value(&self.board.legacy, self.board.net_name(via.net));
            let _ = write!(
                self.out,
                "PAD V{}.{}.{} ROUND {}\nCIRCLE 0 0 {}\n",
                via_width(via),
                drill,
                fmt_mask(via_layer_set(self.board, via).and(master_layermask)),
                scaled(drill),
                d(f64::from(via_width(via)) / (SCALE_FACTOR * 2.0))
            );
        }
        let mut padstacks: Vec<(usize, usize)> = Vec::new();
        let mut old_pad: Option<(usize, usize)> = None;
        let mut pad_name_number = 0;
        for &index in &pads {
            self.sub_ratsnest.insert(index, pad_name_number);
            if old_pad.is_some_and(|old| pad_compare(pad_at(old), pad_at(index)) == 0) {
                continue;
            }
            old_pad = Some(index);
            pad_name_number += 1;
            self.sub_ratsnest.insert(index, pad_name_number);
            let _ = write!(self.out, "PAD P{pad_name_number}");
            padstacks.push(index);
            self.write_pad_shape(pad_at(index));
        }
        self.out += "\n$ENDPADS\n\n$PADSTACKS\n";
        for via in &unique {
            let mask = via_layer_set(self.board, via).and(master_layermask);
            let drill = via.drill_value(&self.board.legacy, self.board.net_name(via.net));
            let name = format!("{}.{}.{}", via_width(via), drill, fmt_mask(mask));
            let _ = writeln!(self.out, "PADSTACK VIA{name} {}", scaled(drill));
            for layer in mask.seq_of(&gc_seq) {
                let _ = writeln!(self.out, "PAD V{name} {} 0 0", gencad_layer_name(cu_count, layer));
            }
        }
        for (i, &index) in padstacks.iter().enumerate() {
            let i = i + 1;
            let pad = pad_at(index);
            let drill = scaled(pad.padstack.drill.size.x);
            let _ = writeln!(self.out, "PADSTACK PAD{i} {drill}");
            let pad_set = pad.padstack.layer_set.and(master_layermask);
            for layer in pad_set.seq_of(&gc_seq) {
                let _ = writeln!(self.out, "PAD P{i} {} 0 0", gencad_layer_name(cu_count, layer));
            }
            if self.options.flip_bottom_pads {
                let _ = writeln!(self.out, "PADSTACK PAD{i}F {drill}");
                for layer in pad_set.seq() {
                    let _ = writeln!(self.out, "PAD P{i} {} 0 0", gencad_layer_name_flipped(cu_count, layer));
                }
            }
        }
        self.out += "$ENDPADSTACKS\n\n";
    }

    fn footprint_write_shape(&mut self, index: usize, shape_name: &str) {
        let footprint = &self.board.footprints[index];
        let out = &mut self.out;
        let _ = write!(out, "\nSHAPE \"{}\"\n", escape_string(shape_name));
        out.push_str(if footprint.attributes & FP_THROUGH_HOLE != 0 { "INSERT TH\n" } else { "INSERT SMD\n" });
        for drawing in &footprint.drawings {
            let Drawing::Shape(shape) = drawing else { continue };
            if shape.layer != F_SILKS && shape.layer != B_SILKS {
                continue;
            }
            let base = &shape.base;
            let center = match base.shape {
                ShapeType::Arc => base.arc_center,
                ShapeType::Circle => base.start,
                _ => V2::new((base.start.x + base.end.x) / 2, (base.start.y + base.end.y) / 2),
            };
            let mut start = rotate_point(base.start - footprint.pos, -footprint.orient);
            let mut end = rotate_point(base.end - footprint.pos, -footprint.orient);
            let center = rotate_point(center - footprint.pos, -footprint.orient);
            let line = |out: &mut String, a: V2, b: V2| {
                let _ = writeln!(out, "LINE {} {} {} {}", scaled(a.x), scaled(-a.y), scaled(b.x), scaled(-b.y));
            };
            match base.shape {
                ShapeType::Segment => line(out, start, end),
                ShapeType::Rectangle => {
                    let _ = writeln!(out, "LINE {} {} {} {}", scaled(start.x), scaled(-start.y), scaled(end.x), scaled(-end.y));
                    let _ = writeln!(out, "LINE {} {} {} {}", scaled(end.x), scaled(-start.y), scaled(end.x), scaled(-end.y));
                    let _ = writeln!(out, "LINE {} {} {} {}", scaled(end.x), scaled(-end.y), scaled(start.x), scaled(-end.y));
                    let _ = writeln!(out, "LINE {} {} {} {}", scaled(start.x), scaled(-end.y), scaled(start.x), scaled(-start.y));
                }
                ShapeType::Circle => {
                    let (dx, dy) = (f64::from(end.x) - f64::from(start.x), f64::from(end.y) - f64::from(start.y));
                    let radius = ki_round(dx.hypot(dy));
                    let _ = writeln!(out, "CIRCLE {} {} {}", scaled(start.x), scaled(-start.y), scaled(radius));
                }
                ShapeType::Arc => {
                    if base.arc_angle() > ANGLE_0 {
                        std::mem::swap(&mut start, &mut end);
                    }
                    let _ = writeln!(
                        out,
                        "ARC {} {} {} {} {} {}",
                        scaled(start.x),
                        scaled(-start.y),
                        scaled(end.x),
                        scaled(-end.y),
                        scaled(center.x),
                        scaled(-center.y)
                    );
                }
                ShapeType::Poly | ShapeType::Bezier | ShapeType::Ellipse | ShapeType::EllipseArc => {}
            }
        }
    }

    fn create_shapes_section(&mut self) {
        self.out += "$SHAPES\n";
        let mut shapes: BTreeMap<String, usize> = BTreeMap::new();
        for index in 0..self.board.footprints.len() {
            if !self.options.use_individual_shapes {
                let mut shape_name = self.board.footprints[index].fpid.format();
                let key = footprint_key(self.board, self.connectivity, index);
                let mod_hash = match self.shape_keys.iter().position(|k| *k == key) {
                    Some(found) => found,
                    None => {
                        self.shape_keys.push(key);
                        self.shape_keys.len() - 1
                    }
                };
                let mut shape_it = shapes.get(&shape_name).copied();
                if let Some(existing) = shape_it {
                    if existing != mod_hash {
                        let mut suffix = 0;
                        loop {
                            let new_name = format!("{shape_name}_{suffix}");
                            shape_it = shapes.get(&new_name).copied();
                            suffix += 1;
                            if shape_it.is_none_or(|h| h == mod_hash) {
                                shape_name = new_name;
                                break;
                            }
                        }
                    }
                    if shape_it == Some(mod_hash) {
                        self.component_shapes[index] = Some(mod_hash);
                        continue;
                    }
                }
                self.component_shapes[index] = Some(mod_hash);
                self.shape_names.insert(mod_hash, shape_name.clone());
                shapes.insert(shape_name.clone(), mod_hash);
                self.footprint_write_shape(index, &shape_name);
            } else {
                let reference = self.board.footprints[index].reference().to_string();
                self.footprint_write_shape(index, &reference);
            }
            let footprint = &self.board.footprints[index];
            let mut pins: BTreeSet<String> = BTreeSet::new();
            for (pi, pad) in footprint.pads.iter().enumerate() {
                let mut pinname = if pad.number.is_empty() { "none".to_string() } else { pad.number.clone() };
                if self.options.use_unique_pins {
                    let original = pinname.clone();
                    let mut suffix = 0;
                    while pins.contains(&pinname) {
                        pinname = format!("{original}_{suffix}");
                        suffix += 1;
                    }
                    pins.insert(pinname.clone());
                }
                let orient: EdaAngle = (pad.padstack.orientation - footprint.orient).normalized();
                let pad_pos = fp_relative(footprint, pad.pos);
                let flip = if self.options.flip_bottom_pads && self.flipped[index] { "F" } else { "" };
                let _ = writeln!(
                    self.out,
                    "PIN \"{}\" PAD{}{flip} {} {} TOP {} 0",
                    escape_string(&pinname),
                    self.sub_ratsnest.get(&(index, pi)).copied().unwrap_or(0),
                    scaled(pad_pos.x),
                    scaled(-pad_pos.y),
                    d(orient.degrees())
                );
            }
        }
        self.out += "$ENDSHAPES\n\n";
    }

    fn create_components_section(&mut self) {
        self.out += "$COMPONENTS\n";
        let cu_count = self.board.copper_layer_count;
        for index in 0..self.board.footprints.len() {
            let footprint = &self.board.footprints[index];
            let flipped = self.flipped[index];
            let mut fp_orient = footprint.orient;
            let (mirror, flip) = if flipped {
                fp_orient = (-fp_orient).normalized();
                ("MIRRORX", "FLIP")
            } else {
                ("0", "0")
            };
            let shape_name = escape_string(&self.shape_name(index));
            let mut text = format!("\nCOMPONENT \"{}\"\nDEVICE \"DEV_{shape_name}\"\n", escape_string(footprint.reference()));
            let _ = write!(
                text,
                "PLACE {} {}\nLAYER {}\nROTATION {}\nSHAPE \"{shape_name}\" {mirror} {flip}\n",
                self.map_x_to(footprint.pos.x),
                self.map_y_to(footprint.pos.y),
                if flipped { "BOTTOM" } else { "TOP" },
                d(fp_orient.degrees())
            );
            let layer = gencad_layer_name(cu_count, if flipped { B_SILKS } else { F_SILKS });
            for id in [FieldId::Reference, FieldId::Value] {
                let Some(field) = footprint.fields.iter().find(|f| f.id == id) else { continue };
                let base = &field.text.base;
                let pos = fp_relative(footprint, base.pos);
                let _ = write!(
                    text,
                    "TEXT {} {} {} {} {mirror} {layer} \"{}\"",
                    scaled(pos.x),
                    scaled(-pos.y),
                    scaled(base.size.x),
                    d(base.angle.degrees()),
                    escape_string(&base.text)
                );
                let item = TextItem {
                    shown_text: field_shown_text(self.board, footprint, field, 0),
                    draw_pos: base.pos,
                    attributes: attributes(base, base.angle),
                };
                let text_box = item.text_box(-1, &Metrics::DEFAULT);
                let _ = writeln!(text, " 0 0 {} {}", d(text_box.width as f64 / SCALE_FACTOR), d(text_box.height as f64 / SCALE_FACTOR));
            }
            let _ = writeln!(text, "SHEET \"RefDes: {}, Value: {}\"", footprint.reference(), footprint.value());
            self.out += &text;
        }
        self.out += "$ENDCOMPONENTS\n\n";
    }

    fn create_devices_section(&mut self) {
        self.out += "$DEVICES\n";
        let mut emitted: BTreeSet<String> = BTreeSet::new();
        let mut data: Vec<String> = Vec::new();
        for (index, shape) in self.component_shapes.iter().enumerate() {
            let Some(key) = shape else { continue };
            let shape_name = self.shape_names.get(key).cloned().unwrap_or_default();
            if !emitted.insert(shape_name.clone()) {
                continue;
            }
            let footprint = &self.board.footprints[index];
            data.push(format!(
                "\nDEVICE \"DEV_{}\"\nPART \"{}\"\nPACKAGE \"{}\"\n",
                escape_string(&shape_name),
                escape_string(footprint.value()),
                escape_string(&footprint.fpid.format())
            ));
        }
        data.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        for item in data {
            self.out += &item;
        }
        self.out += "$ENDDEVICES\n\n";
    }

    fn create_signals_section(&mut self) {
        self.out += "$SIGNALS\n";
        for (code, name) in self.board.nets.iter().enumerate() {
            if code == 0 {
                continue;
            }
            let _ = writeln!(self.out, "SIGNAL \"{}\"", escape_string(name));
            for footprint in &self.board.footprints {
                for pad in &footprint.pads {
                    if pad.net == code as i32 {
                        let _ = writeln!(self.out, "NODE \"{}\" \"{}\"", escape_string(footprint.reference()), escape_string(&pad.number));
                    }
                }
            }
        }
        self.out += "$ENDSIGNALS\n\n";
    }

    fn create_tracks_info_data(&mut self) {
        let widths: BTreeSet<i32> = self.board.tracks.iter().filter_map(|t| if let BoardTrack::Track(track) = t { Some(track.width) } else { None }).collect();
        self.out += "$TRACKS\n";
        for size in widths {
            let _ = writeln!(self.out, "TRACK TRACK{size} {}", scaled(size));
        }
        self.out += "$ENDTRACKS\n\n";
    }

    fn create_routes_section(&mut self) {
        let master_layermask = self.board.enabled_layers;
        let cu_count = self.board.copper_layer_count;
        let width = |track: &BoardTrack| match track {
            BoardTrack::Via(via) => via_width(via),
            BoardTrack::Track(track) => track.width,
        };
        let net = |track: &BoardTrack| match track {
            BoardTrack::Via(via) => via.net,
            BoardTrack::Track(track) => track.net,
        };
        let mut tracks: Vec<&BoardTrack> = self.board.tracks.iter().collect();
        stl_sort::sort_by(&mut tracks, |a, b| {
            if net(a) == net(b) {
                if width(a) == width(b) {
                    return a.layer() < b.layer();
                }
                return width(a) < width(b);
            }
            net(a) < net(b)
        });
        self.out += "$ROUTES\n";
        let (mut old_netcode, mut old_width, mut old_layer) = (-1, -1, UNDEFINED_LAYER);
        let mut vianum = 1;
        for track in tracks {
            if old_netcode != net(track) {
                old_netcode = net(track);
                let name = self.board.nets.get(old_netcode.max(0) as usize).filter(|n| old_netcode >= 0 && !n.is_empty());
                let _ = writeln!(self.out, "ROUTE \"{}\"", escape_string(name.map_or("_noname_", |n| n.as_str())));
            }
            if old_width != width(track) {
                old_width = width(track);
                let _ = writeln!(self.out, "TRACK TRACK{old_width}");
            }
            match track {
                BoardTrack::Track(segment) => {
                    if old_layer != segment.layer {
                        old_layer = segment.layer;
                        let _ = writeln!(self.out, "LAYER {}", gencad_layer_name(cu_count, segment.layer));
                    }
                    let (mut start, mut end) = (segment.start, segment.end);
                    match segment.mid {
                        None => {
                            let line = format!("LINE {} {} {} {}\n", self.map_x_to(start.x), self.map_y_to(start.y), self.map_x_to(end.x), self.map_y_to(end.y));
                            self.out += &line;
                        }
                        Some(mid) => {
                            let start_end = (i64::from(end.x) - i64::from(start.x), i64::from(end.y) - i64::from(start.y));
                            let start_mid = (i64::from(mid.x) - i64::from(start.x), i64::from(mid.y) - i64::from(start.y));
                            if start_end.0 * start_mid.1 - start_end.1 * start_mid.0 < 0 {
                                std::mem::swap(&mut start, &mut end);
                            }
                            let center = calc_arc_center(segment.start, mid, segment.end);
                            let line = format!(
                                "ARC {} {} {} {} {} {}\n",
                                self.map_x_to(start.x),
                                self.map_y_to(start.y),
                                self.map_x_to(end.x),
                                self.map_y_to(end.y),
                                self.map_x_to(center.x),
                                self.map_y_to(center.y)
                            );
                            self.out += &line;
                        }
                    }
                }
                BoardTrack::Via(via) => {
                    let vset = via_layer_set(self.board, via).and(master_layermask);
                    let drill = via.drill_value(&self.board.legacy, self.board.net_name(via.net));
                    let line = format!(
                        "VIA VIA{}.{}.{} {} {} ALL {} via{vianum}\n",
                        via_width(via),
                        drill,
                        fmt_mask(vset),
                        self.map_x_to(via.pos.x),
                        self.map_y_to(via.pos.y),
                        scaled(drill)
                    );
                    vianum += 1;
                    self.out += &line;
                }
            }
        }
        self.out += "$ENDROUTES\n\n";
    }
}

fn write_outline_lines(out: &mut String, outline: &ShapePolySet, off: V2) {
    for jj in 0..outline.outline_count() {
        write_closed_outline(out, outline.coutline(jj).cpoints(), off);
    }
}

fn write_closed_outline(out: &mut String, points: &[V2], off: V2) {
    for (from, to) in points.iter().zip(points.iter().cycle().skip(1)) {
        let _ = writeln!(out, "LINE {} {} {} {}", scaled(off.x + from.x), scaled(-off.y - from.y), scaled(off.x + to.x), scaled(-off.y - to.y));
    }
}

pub fn write_gencad(board: &mut Board, connectivity: &ConnectivityData, file_name: &str, options: &GencadOptions) -> String {
    let mut footprints = std::mem::take(&mut board.footprints);
    let mut flipped = Vec::with_capacity(footprints.len());
    for footprint in &mut footprints {
        let bottom = footprint.layer == B_CU;
        if bottom {
            flip_footprint(board, footprint);
        }
        flipped.push(bottom);
    }
    let count = footprints.len();
    board.footprints = footprints;
    let mut exporter = GencadExporter {
        board,
        file_name,
        options,
        connectivity,
        flipped,
        sub_ratsnest: BTreeMap::new(),
        component_shapes: vec![None; count],
        shape_keys: Vec::new(),
        shape_names: BTreeMap::new(),
        out: String::new(),
    };
    exporter.create_header_info_data();
    exporter.create_board_section();
    exporter.create_pads_shapes_section();
    exporter.out += "$ARTWORKS\n$ENDARTWORKS\n\n";
    exporter.create_shapes_section();
    exporter.create_components_section();
    exporter.create_devices_section();
    exporter.create_signals_section();
    exporter.create_tracks_info_data();
    exporter.create_routes_section();
    exporter.out
}
