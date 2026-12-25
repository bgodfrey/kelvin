// Port of KiCad 10.0.8 pcbnew/specctra_import_export/specctra_export.cpp (isRoundKeepout, makePath, makePADSTACK, makeIMAGE, makeVia).

use std::collections::BTreeMap;

use crate::geom::convert_basic_shapes_to_polygon::{convert_arc_to_polyline_center, transform_round_chamfered_rect_to_polygon};
use crate::geom::convex_hull::build_convex_hull_of_poly_set;
use crate::geom::eda_angle::{ANGLE_0, ANGLE_360};
use crate::geom::shape::{ErrorLoc, ARC_HIGH_DEF};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::pcb::drc::geometry::zone_outline_poly_set;
use crate::pcb::footprint::Footprint;
use crate::pcb::footprint_courtyard::courtyard;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::pad_bbox;
use crate::pcb::item_polygons::geom_angle;
use crate::pcb::layer::{Lset, B_CRTYD, F_CRTYD, F_CU};
use crate::pcb::pad::Pad;
use crate::pcb::padstack::PadShape;
use crate::pcb::shape::ShapeType;
use crate::pcb::track::Via as BoardVia;

use super::export::{iu2um, keepout_type, map_pt, map_pt_fp, scale, zone_keepout, SpecctraExporter};
use super::library::{Image, Padstack, Pin, Shape};
use super::model::{Circle, Keepout, Path, Point, Rectangle, ShapeDescriptor};
use super::tokens::T;

fn is_round_keepout(pad: &Pad) -> bool {
    pad.shape(F_CU) == PadShape::Circle && (pad.padstack.drill.size.x >= pad.size(F_CU).x || !pad.padstack.layer_set.and(Lset::all_cu()).any())
}

fn make_path(start: Point, end: Point, layer_name: &str) -> Path {
    let mut path = Path::new(T::path);
    path.points.push(start);
    path.points.push(end);
    path.layer_id = layer_name.to_string();
    path
}

fn offset_by(point: Point, offset: Point) -> Point {
    Point::new(point.x + offset.x, point.y + offset.y)
}

fn polygon_shape(layer_name: &str, points: Vec<Point>) -> Shape {
    let mut polygon = Path::new(T::polygon);
    polygon.layer_id = layer_name.to_string();
    polygon.points = points;
    shape_of(ShapeDescriptor::Path(polygon))
}

fn shape_of(descriptor: ShapeDescriptor) -> Shape {
    let mut shape = Shape::new(T::shape);
    shape.shape = Some(descriptor);
    shape
}

fn outline_of(path: Path) -> Shape {
    let mut outline = Shape::new(T::outline);
    outline.shape = Some(ShapeDescriptor::Path(path));
    outline
}

fn fixed(value: f64) -> String {
    format!("{value:.6}")
}

impl SpecctraExporter<'_> {
    pub(super) fn make_padstack(&self, pad: &Pad) -> Padstack {
        let mut padstack = Padstack::default();
        let mut uniqifier = String::from("[");

        let copper_count = self.board.copper_layer_count as usize;
        let all_cu = Lset::all_cu_mask(self.board.copper_layer_count);
        let mut layer_name = Vec::with_capacity(copper_count);
        let on_all_copper_layers = pad.padstack.layer_set.and(all_cu) == all_cu;

        if on_all_copper_layers {
            uniqifier.push('A');
        }

        for layer in 0..copper_count {
            let kilayer = self.pcb_layer2kicad[layer];
            if on_all_copper_layers || pad.is_on_layer(kilayer) {
                layer_name.push(self.layer_ids[layer].as_str());
                if !on_all_copper_layers {
                    uniqifier.push(match layer {
                        0 => 'T',
                        _ if layer == copper_count - 1 => 'B',
                        _ => char::from(b'0' + layer as u8),
                    });
                }
            }
        }

        uniqifier.push(']');

        let props = &pad.padstack.copper_layer(F_CU).shape;
        let pad_size = pad.size(F_CU);
        let offset = props.offset;
        let mut dsn_offset = Point::default();

        if offset.x != 0 || offset.y != 0 {
            dsn_offset = map_pt(offset);
            uniqifier += &format!("[{},{}]", fixed(dsn_offset.x), fixed(dsn_offset.y));
        }

        match pad.shape(F_CU) {
            PadShape::Circle => {
                let diameter = scale(pad_size.x);
                for layer in &layer_name {
                    padstack.kids.push(shape_of(ShapeDescriptor::Circle(Circle { layer_id: layer.to_string(), diameter, vertex: dsn_offset })));
                }
                padstack.padstack_id = format!("Round{uniqifier}Pad_{}_um", fixed(iu2um(pad_size.x)));
            }

            PadShape::Rectangle => {
                let dx = scale(pad_size.x) / 2.0;
                let dy = scale(pad_size.y) / 2.0;
                let lower_left = offset_by(Point::new(-dx, -dy), dsn_offset);
                let upper_right = offset_by(Point::new(dx, dy), dsn_offset);
                for layer in &layer_name {
                    let mut rect = Rectangle { layer_id: layer.to_string(), ..Rectangle::default() };
                    rect.set_corners(lower_left, upper_right);
                    padstack.kids.push(shape_of(ShapeDescriptor::Rect(rect)));
                }
                padstack.padstack_id = format!("Rect{uniqifier}Pad_{}x{}_um", fixed(iu2um(pad_size.x)), fixed(iu2um(pad_size.y)));
            }

            PadShape::Oval => {
                let dx = scale(pad_size.x) / 2.0;
                let dy = scale(pad_size.y) / 2.0;
                let mut dr = dx - dy;
                let radius;
                let (pstart, pstop);
                if dr >= 0.0 {
                    radius = dy;
                    pstart = Point::new(-dr, 0.0);
                    pstop = Point::new(dr, 0.0);
                } else {
                    radius = dx;
                    dr = -dr;
                    pstart = Point::new(0.0, -dr);
                    pstop = Point::new(0.0, dr);
                }
                let (pstart, pstop) = (offset_by(pstart, dsn_offset), offset_by(pstop, dsn_offset));
                for layer in &layer_name {
                    let mut path = make_path(pstart, pstop, layer);
                    path.aperture_width = 2.0 * radius;
                    padstack.kids.push(shape_of(ShapeDescriptor::Path(path)));
                }
                padstack.padstack_id = format!("Oval{uniqifier}Pad_{}x{}_um", fixed(iu2um(pad_size.x)), fixed(iu2um(pad_size.y)));
            }

            PadShape::Trapezoid => {
                let dx = scale(pad_size.x) / 2.0;
                let dy = scale(pad_size.y) / 2.0;
                let delta = props.trapezoid_delta_size;
                let ddx = scale(delta.x) / 2.0;
                let ddy = scale(delta.y) / 2.0;
                let corners = [
                    Point::new(-dx - ddy, -dy - ddx),
                    Point::new(-dx + ddy, dy + ddx),
                    Point::new(dx - ddy, dy - ddx),
                    Point::new(dx + ddy, -dy + ddx),
                ]
                .map(|corner| offset_by(corner, dsn_offset));
                for layer in &layer_name {
                    padstack.kids.push(polygon_shape(layer, corners.to_vec()));
                }
                let sign = |value: i32| if value < 0 { "n" } else { "p" };
                padstack.padstack_id = format!(
                    "Trapz{uniqifier}Pad_{}x{}_{}{}x{}{}_um",
                    fixed(iu2um(pad_size.x)),
                    fixed(iu2um(pad_size.y)),
                    sign(delta.x),
                    fixed(iu2um(delta.x).abs()),
                    sign(delta.y),
                    fixed(iu2um(delta.y).abs())
                );
            }

            shape @ (PadShape::ChamferedRect | PadShape::RoundRect) => {
                const CIRCLE_TO_SEGMENTS_COUNT: i32 = 36;
                let mut rradius = pad.padstack.round_rect_radius(F_CU);
                let correction_factor = (std::f64::consts::PI / f64::from(CIRCLE_TO_SEGMENTS_COUNT)).cos();
                let extra_clearance = crate::pcb::units::ki_round(f64::from(rradius) * (1.0 - correction_factor));
                let psize = V2::new(pad_size.x + extra_clearance * 2, pad_size.y + extra_clearance * 2);
                rradius += extra_clearance;
                let do_chamfer = shape == PadShape::ChamferedRect;
                let chamfer_ratio = if do_chamfer { props.chamfered_rect_ratio } else { 0.0 };
                let chamfer_positions = if do_chamfer { props.chamfered_rect_positions } else { 0 };

                let mut corner_buffer = ShapePolySet::new();
                transform_round_chamfered_rect_to_polygon(
                    &mut corner_buffer,
                    V2::default(),
                    psize,
                    ANGLE_0,
                    rradius,
                    props.chamfered_rect_ratio,
                    chamfer_positions,
                    0,
                    self.board.design.max_error,
                    ErrorLoc::Inside,
                );

                let polygonal_shape = corner_buffer.coutline(0);
                for layer in &layer_name {
                    let mut points: Vec<Point> =
                        polygonal_shape.cpoints().iter().map(|corner| offset_by(Point::new(scale(corner.x), scale(-corner.y)), dsn_offset)).collect();
                    if let Some(&first_corner) = points.first() {
                        points.push(first_corner);
                    }
                    padstack.kids.push(polygon_shape(layer, points));
                }

                padstack.padstack_id = format!(
                    "RoundRect{uniqifier}Pad_{}x{}_{}_um_{}_{:X}",
                    fixed(iu2um(pad_size.x)),
                    fixed(iu2um(pad_size.y)),
                    fixed(iu2um(rradius)),
                    fixed(chamfer_ratio),
                    chamfer_positions
                );
            }

            PadShape::Custom => {
                let pad_shape = pad.merge_primitives_as_polygon(F_CU, self.board.design.max_error, ErrorLoc::Inside);
                let mut polygonal_shape = Vec::new();
                build_convex_hull_of_poly_set(&mut polygonal_shape, &pad_shape, V2::default(), ANGLE_0);

                if let (Some(&front), Some(&back)) = (polygonal_shape.first(), polygonal_shape.last())
                    && front != back
                {
                    polygonal_shape.push(front);
                }

                for layer in &layer_name {
                    let points = polygonal_shape.iter().map(|pt| offset_by(Point::new(scale(pt.x), scale(-pt.y)), dsn_offset)).collect();
                    padstack.kids.push(polygon_shape(layer, points));
                }

                let hash = pad_shape.get_hash();
                let rect = pad_bbox(pad, self.board.design.max_error);
                padstack.padstack_id = format!(
                    "Cust{uniqifier}Pad_{}x{}_{}x{}_{}_um_{}",
                    fixed(iu2um(pad_size.x)),
                    fixed(iu2um(pad_size.y)),
                    fixed(iu2um(rect.width() as i32)),
                    fixed(iu2um(rect.height() as i32)),
                    polygonal_shape.len(),
                    hash.to_string_hex()
                );
            }
        }

        padstack
    }

    pub(super) fn make_image(&mut self, footprint: &Footprint) -> Image {
        let mut pinmap: BTreeMap<&str, i32> = BTreeMap::new();
        let mut image = Image { image_id: footprint.fpid.format(), ..Image::default() };
        let frame = footprint.frame();

        for pad in &footprint.pads {
            if is_round_keepout(pad) {
                let vertex = map_pt(pad.fp_relative_position(Some(&frame)));
                let diameter = scale(pad.padstack.drill.size.x) + scale(self.hole_clearance * 2);
                for layer in &self.layer_ids {
                    let mut keepout = Keepout::new(T::keepout);
                    keepout.shape = Some(ShapeDescriptor::Circle(Circle { layer_id: layer.clone(), diameter, vertex }));
                    image.keepouts.push(keepout);
                }
                continue;
            }

            if !pad.padstack.layer_set.and(Lset::all_cu()).any() {
                continue;
            }

            let padstack = self.make_padstack(pad);
            let padstack_id = padstack.padstack_id.clone();
            let hash = padstack.hash();
            let position = self.padstackset.binary_search_by(|(other_hash, other)| other_hash.cmp(&hash).then_with(|| other.padstack_id.cmp(&padstack.padstack_id)));
            if let Err(index) = position {
                self.padstackset.insert(index, (hash, padstack));
            }

            let mut pin = Pin { pin_id: pad.number.clone(), ki_net_code: pad.net, padstack_id, ..Pin::default() };
            if !pad.number.is_empty() && !pinmap.contains_key(pad.number.as_str()) {
                pinmap.insert(&pad.number, 0);
            } else {
                let duplicates = pinmap.entry(&pad.number).or_insert(0);
                *duplicates += 1;
                pin.pin_id += &format!("@{duplicates}");
            }

            pin.set_rotation((pad.padstack.orientation - footprint.orient).normalized().degrees());
            pin.set_vertex(map_pt(pad.fp_relative_position(Some(&frame))));
            image.pins.push(pin);
        }

        let mut crt_yd = courtyard(footprint, F_CRTYD);
        crt_yd.append_set(&courtyard(footprint, B_CRTYD));
        crt_yd.simplify();

        for chain in crt_yd.cpolygons().iter().flatten() {
            let mut path = Path::new(T::polygon);
            path.aperture_width = 0.0;
            path.layer_id = "signal".to_string();
            path.points = chain.cpoints().iter().map(|&corner| map_pt_fp(corner, footprint)).collect();
            image.kids.push(outline_of(path));
        }

        for drawing in &footprint.drawings {
            let Drawing::Shape(graphic) = drawing else { continue };
            if graphic.layer == F_CRTYD || graphic.layer == B_CRTYD {
                continue;
            }
            let base = &graphic.base;
            let mut path = match base.shape {
                ShapeType::Segment => {
                    let mut path = Path::new(T::path);
                    path.aperture_width = scale(base.width());
                    path.points = vec![map_pt_fp(base.start, footprint), map_pt_fp(base.end, footprint)];
                    path
                }
                ShapeType::Circle => {
                    let mut path = Path::new(T::path);
                    path.aperture_width = scale(base.width());
                    let mut polyline = ShapeLineChain::new();
                    convert_arc_to_polyline_center(&mut polyline, base.start, base.radius(), ANGLE_0, ANGLE_360, f64::from(ARC_HIGH_DEF), ErrorLoc::Inside);
                    path.points = polyline.cpoints().iter().map(|&corner| map_pt_fp(corner, footprint)).collect();
                    path
                }
                ShapeType::Rectangle => {
                    let mut path = Path::new(T::path);
                    path.aperture_width = scale(base.width());
                    let (start, end) = (base.start, base.end);
                    path.points = [start, V2::new(end.x, start.y), end, V2::new(start.x, end.y), start].iter().map(|&corner| map_pt_fp(corner, footprint)).collect();
                    path
                }
                ShapeType::Arc => {
                    let mut path = Path::new(T::polygon);
                    path.aperture_width = 0.0;
                    let mut poly_buffer = ShapePolySet::new();
                    base.transform_shape_to_polygon(&mut poly_buffer, 0, ARC_HIGH_DEF, ErrorLoc::Inside, false);
                    path.points = poly_buffer.coutline(0).cpoints().iter().map(|&corner| map_pt_fp(corner, footprint)).collect();
                    path
                }
                _ => continue,
            };
            path.layer_id = "signal".to_string();
            image.kids.push(outline_of(path));
        }

        let all_cu = Lset::all_cu_mask(self.board.copper_layer_count);
        for zone in footprint.zones.iter().filter(|zone| zone.is_rule_area) {
            let mut untransformed = zone_outline_poly_set(zone);
            untransformed.rotate(geom_angle((-footprint.orient).normalized()), footprint.pos);

            let window_layer = if zone.layers.count() == 1 { zone.first_layer() } else { crate::pcb::layer::UNDEFINED_LAYER };
            let window_layer_id = &self.layer_ids[self.kicad_layer2pcb.get(&window_layer).copied().unwrap_or(0)];
            let relative = |point: V2| map_pt(point - footprint.pos);

            for layer in zone.layers.and(all_cu).cu_stack() {
                let layer_id = &self.layer_ids[self.kicad_layer2pcb[&layer]];
                image.keepouts.push(zone_keepout(keepout_type(zone), &untransformed, &relative, layer_id, window_layer_id));
            }
        }

        image
    }

    pub(super) fn make_via(&self, copper_diameter: i32, drill_diameter: i32, top_layer: usize, bot_layer: usize) -> Padstack {
        let mut padstack = Padstack::default();
        let dsn_diameter = scale(copper_diameter);
        for layer in top_layer..=bot_layer {
            padstack.kids.push(shape_of(ShapeDescriptor::Circle(Circle { layer_id: self.layer_ids[layer].clone(), diameter: dsn_diameter, vertex: Point::default() })));
        }
        let mut name = format!("Via[{top_layer}-{bot_layer}]_{}:{}_um", super::out::g6(dsn_diameter), super::out::g6(iu2um(drill_diameter)));
        name.truncate(47);
        padstack.padstack_id = name;
        padstack
    }

    pub(super) fn make_board_via(&self, via: &BoardVia) -> Padstack {
        let (top_layer_num, bot_layer_num) = via.layer_pair();
        let mut top_layer = self.kicad_layer2pcb[&top_layer_num];
        let mut bot_layer = self.kicad_layer2pcb[&bot_layer_num];
        if top_layer > bot_layer {
            std::mem::swap(&mut top_layer, &mut bot_layer);
        }
        let width = via.padstack.copper_layer(F_CU).shape.size.x;
        let drill = via.drill_value(&self.board.legacy, self.board.net_name(via.net));
        self.make_via(width, drill, top_layer, bot_layer)
    }
}
