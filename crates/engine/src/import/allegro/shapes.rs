// Port of KiCad 10.0.8 pcbnew/pcb_io/allegro/allegro_builder.cpp: buildLineSegment, buildArc, buildPcbText, buildDrillMarker,
// buildGraphicItems, buildShapes, buildRect, buildPolygon, buildPolygonShapes, buildSegmentChain, buildOutline,
// shapeToPolySet and createBoardShapes, createBoardText.

use std::collections::HashSet;

use crate::io_error::IoError;
use crate::geom::eda_angle::{EdaAngle as GeomAngle, ANGLE_360, ANGLE_90};
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_utils::{make_cross_segments, make_regular_polygon_points_radius};
use crate::geom::trigo::rotate_point_around;
use crate::geom::util::ki_round;
use crate::geom::V2;
use crate::import::common::board::line_thickness;
use crate::import::easyeda::common::set_poly_shape;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{PcbLayerId, B_CRTYD, F_CRTYD};
use crate::pcb::shape::{Shape, ShapeType};
use crate::pcb::text::{clamp_text_size, HAlign, Text};
use crate::pcb::trigo::rotate_point_about;

use super::block_types::{pad_type, Arc, Block, Data, Segment, StrWrapper, TextAlignment, TextReversal};
use super::builder::{data_as, from_millidegrees, Builder};
use super::layers::layer_is_zone;
use super::structs::LayerInfo;

fn arc_mid_point(start: V2, end: V2, center: V2, clockwise: bool) -> V2 {
    let mut start_angle = GeomAngle::from_vector(start - center);
    let mut end_angle = GeomAngle::from_vector(end - center);
    start_angle.normalize();
    end_angle.normalize();
    let mut angle = end_angle - start_angle;
    if clockwise && angle < GeomAngle::degrees(0.0) {
        angle += ANGLE_360;
    }
    if !clockwise && angle > GeomAngle::degrees(0.0) {
        angle -= ANGLE_360;
    }
    let mut mid = start;
    rotate_point_around(&mut mid, center, -angle / 2.0);
    mid
}

impl Builder<'_> {
    fn scale_arc_points(&self, arc: &Arc) -> (V2, V2, V2) {
        let start = self.scale_point(arc.start_x, arc.start_y);
        let end = self.scale_point(arc.end_x, arc.end_y);
        let center = self.scale_point(ki_round(arc.center_x), ki_round(arc.center_y));
        (start, end, center)
    }

    pub fn arc_track_points(&self, arc: &Arc) -> (V2, V2, V2) {
        let (start, end, center) = self.scale_arc_points(arc);
        (start, arc_mid_point(start, end, center, arc.sub_type & 0x40 != 0), end)
    }

    fn build_line_segment(&mut self, segment: &Segment, layer: PcbLayerId) -> Shape {
        let start = self.scale_point(segment.start_x, segment.start_y);
        let end = self.scale_point(segment.end_x, segment.end_y);
        let width = self.scale_int(segment.width as i32);
        let mut shape = Shape::new(ShapeType::Segment);
        shape.set_layer(layer);
        shape.base.start = start;
        shape.base.end = end;
        shape.base.stroke.width = if width <= 0 { line_thickness(layer) } else { width };
        shape
    }

    fn build_arc(&mut self, arc: &Arc, layer: PcbLayerId) -> Shape {
        let mut shape = Shape::new(ShapeType::Arc);
        shape.set_layer(layer);
        let (start, end, center) = self.scale_arc_points(arc);
        let radius = self.scale_int(ki_round(arc.radius));
        let clockwise = arc.sub_type & 0x40 != 0;
        let arc_width = self.scale_int(arc.width as i32);
        shape.base.stroke.width = if arc_width <= 0 { line_thickness(layer) } else { arc_width };
        if start == end {
            shape.base.shape = ShapeType::Circle;
            shape.base.start = center;
            shape.base.end = V2::new(center.x.wrapping_add(radius), center.y);
        } else {
            let mid = arc_mid_point(start, end, center, clockwise);
            shape.base.set_arc_geometry(start, mid, end);
        }
        shape
    }

    pub fn build_pcb_text(&mut self, wrapper: &StrWrapper, key: u32) -> Option<Text> {
        let mut text = Text::new_on_board();
        text.layer = self.get_layer(wrapper.layer);
        let graphic = self.expect_block(wrapper.str_graphic_ptr, 0x31);
        let Some(graphic) = graphic else {
            self.warn(&format!(
                "Failed to find string graphic (0x31) with key {:#010x} in string wrapper (0x30) with key {:#010x}",
                wrapper.str_graphic_ptr, key
            ));
            return None;
        };
        let string_graphic = data_as!(graphic, SGraphic);
        let Some(props) = wrapper.font.or(wrapper.font_16x) else {
            self.warn(&format!("Expected one of the font properties fields in 0x30 object (key {key:#010x}) to be set."));
            return None;
        };
        let font_def = self.get_font_def(u32::from(props.key))?;
        text.base.text = super::db::wx(&string_graphic.value);
        text.base.size.x = clamp_text_size(self.scale_int(font_def.char_width as i32));
        text.base.size.y = clamp_text_size(self.scale_int(font_def.char_height as i32));
        text.base.stroke_width = if font_def.stroke_width > 0 {
            self.scale_int(font_def.stroke_width as i32)
        } else {
            ki_round(f64::from(self.scale_int(font_def.char_height as i32)) / 8.0)
        };
        let text_angle = from_millidegrees(wrapper.rotation);
        text.base.set_text_angle(text_angle);
        let text_pos = self.scale_point(wrapper.coords_x as i32, wrapper.coords_y as i32);
        let font_offset = V2::new(0, -(self.scale_int(font_def.char_height as i32).wrapping_mul(45)) / 100);
        text.base.pos = text_pos + rotate_point_about(font_offset, V2::new(0, 0), text_angle);
        if matches!(props.reversal, TextReversal::Reversed | TextReversal::Reversed3) {
            text.base.mirrored = true;
        }
        match props.alignment {
            TextAlignment::Left => text.base.h_align = HAlign::Left,
            TextAlignment::Center => text.base.h_align = HAlign::Center,
            TextAlignment::Right => text.base.h_align = HAlign::Right,
            TextAlignment::Unknown => {}
        }
        Some(text)
    }

    fn get_font_def(&mut self, index: u32) -> Option<super::block_types::FontDef> {
        if index == 0 || index as usize > self.font_defs.len() {
            let have = self.font_defs.len();
            self.warn(&format!("Font def index {index} requested, have {have} entries"));
            return None;
        }
        Some(self.font_defs[index as usize - 1])
    }

    pub fn build_drill_marker(&mut self, block: &Block) -> Vec<Drawing> {
        let pin = data_as!(block, PinDef);
        let marker = pin.shape_16x.or(pin.shape.map(u32::from)).unwrap_or(0);
        let layer = self.get_layer(pin.layer);
        let center = self.scale_point(pin.coords[0], pin.coords[1]);
        let size = self.scale_size(pin.size[0], pin.size[1]);
        let half = V2::new(ki_round(f64::from(size.x) / 2.0), ki_round(f64::from(size.y) / 2.0));
        let poly = |points: Vec<V2>| {
            let mut shape = Shape::new(ShapeType::Poly);
            let mut set = ShapePolySet::new();
            set.new_outline();
            for point in points {
                set.append(point, -1, -1);
            }
            set_poly_shape(&mut shape.base, &set);
            shape
        };
        let mut shapes: Vec<Shape> = Vec::new();
        match u8::try_from(marker).unwrap_or(0xFF) {
            pad_type::CIRCLE => {
                let mut shape = Shape::new(ShapeType::Circle);
                shape.base.start = center;
                shape.base.end = V2::new(center.x.wrapping_add(size.x / 2), center.y);
                shapes.push(shape);
            }
            pad_type::SQUARE | pad_type::RECTANGLE => {
                let mut shape = Shape::new(ShapeType::Rectangle);
                shape.base.start = center - half;
                shape.base.end = center + half;
                shapes.push(shape);
            }
            pad_type::CROSS => {
                for seg in make_cross_segments(center, size, GeomAngle::degrees(0.0)) {
                    let mut shape = Shape::new(ShapeType::Segment);
                    shape.base.start = seg.a;
                    shape.base.end = seg.b;
                    shapes.push(shape);
                }
            }
            pad_type::OBLONG_X | pad_type::OBLONG_Y => {
                let mut shape = Shape::new(ShapeType::Rectangle);
                shape.base.start = center - half;
                shape.base.end = center + half;
                shape.base.set_corner_radius(size.x.min(size.y) / 2);
                shapes.push(shape);
            }
            pad_type::TRIANGLE => shapes.push(poly(make_regular_polygon_points_radius(center, 3, size.x / 2, true, ANGLE_90))),
            pad_type::DIAMOND => shapes.push(poly(make_regular_polygon_points_radius(center, 4, size.x / 2, true, ANGLE_90))),
            pad_type::PENTAGON => shapes.push(poly(make_regular_polygon_points_radius(center, 5, size.x / 2, true, ANGLE_90))),
            pad_type::HEXAGON_X | pad_type::HEXAGON_Y => {
                let start = if marker == u32::from(pad_type::HEXAGON_X) { GeomAngle::degrees(0.0) } else { ANGLE_90 };
                shapes.push(poly(make_regular_polygon_points_radius(center, 6, size.x / 2, true, start)));
            }
            pad_type::OCTAGON => {
                let start = ANGLE_360 / 16.0;
                shapes.push(poly(make_regular_polygon_points_radius(center, 8, size.x / 2, false, start)));
            }
            _ => {}
        }
        shapes
            .into_iter()
            .map(|mut shape| {
                shape.set_layer(layer);
                shape.base.stroke.width = 0;
                Drawing::Shape(shape)
            })
            .collect()
    }

    pub fn build_graphic_items(&mut self, block: &Block) -> R<Vec<Drawing>> {
        let mut items = Vec::new();
        match block.block_type {
            0x0C => items = self.build_drill_marker(block),
            0x0E => {
                let rect = data_as!(block, Rect0E);
                items.push(Drawing::Shape(self.build_rect(rect.layer, rect.coords, rect.rotation)));
            }
            0x14 => {
                for shape in self.build_shapes(block)? {
                    items.push(Drawing::Shape(shape));
                }
            }
            0x24 => {
                let rect = data_as!(block, Rect24);
                items.push(Drawing::Shape(self.build_rect(rect.layer, rect.coords, rect.rotation)));
            }
            0x28 => {
                if let Some(shape) = self.build_polygon(block) {
                    items.push(Drawing::Shape(shape));
                }
            }
            0x30 => {
                let wrapper = data_as!(block, StrWrapper);
                if let Some(text) = self.build_pcb_text(wrapper, block.key) {
                    items.push(Drawing::Text(Box::new(text)));
                }
            }
            _ => {}
        }
        Ok(items)
    }

    pub fn build_shapes(&mut self, block: &Block) -> R<Vec<Shape>> {
        let graphic = data_as!(block, Graphic);
        let mut layer = self.get_layer(graphic.layer);
        if layer == F_CRTYD {
            layer = self.layers.get_place_bounds(self.board, true);
        } else if layer == B_CRTYD {
            layer = self.layers.get_place_bounds(self.board, false);
        }
        let mut shapes = Vec::new();
        for segment_block in self.walk(graphic.segment_ptr, block.key) {
            match segment_block.block_type {
                0x01 => shapes.push(self.build_arc(data_as!(segment_block, Arc), layer)),
                0x15..=0x17 => shapes.push(self.build_line_segment(data_as!(segment_block, Segment), layer)),
                _ => {}
            }
        }
        Ok(shapes)
    }

    pub fn build_rect(&mut self, layer: LayerInfo, coords: [i32; 4], rotation: u32) -> Shape {
        let mut shape = Shape::new(ShapeType::Rectangle);
        shape.set_layer(self.get_layer(layer));
        let corner_a = self.scale_point(coords[0], coords[1]);
        let corner_b = self.scale_point(coords[2], coords[3]);
        shape.base.start = corner_a;
        shape.base.end = corner_b;
        shape.base.rotate(corner_a, from_millidegrees(rotation), crate::pcb::units::mm_to_iu(0.005));
        shape.base.stroke.width = 0;
        shape
    }

    fn build_polygon(&mut self, block: &Block) -> Option<Shape> {
        let polygon = data_as!(block, Shape);
        let mut shape = Shape::new(ShapeType::Poly);
        shape.set_layer(self.get_layer(polygon.layer));
        let mut chain = self.build_outline(block);
        if chain.point_count() < 3 {
            return None;
        }
        chain.set_closed(true);
        set_poly_shape(&mut shape.base, &ShapePolySet::from_outline(&chain));
        shape.base.stroke.width = 0;
        Some(shape)
    }

    fn append_arc_to_chain(&self, chain: &mut ShapeLineChain, arc: &Arc) {
        let (start, end, center) = self.scale_arc_points(arc);
        if start == end {
            chain.append_arc(&ShapeArc::from_center(center, start, ANGLE_360, 0));
        } else {
            let mid = arc_mid_point(start, end, center, arc.sub_type & 0x40 != 0);
            chain.append_arc(&ShapeArc::new(start, mid, end, 0));
        }
    }

    fn append_segment_to_chain(&self, chain: &mut ShapeLineChain, segment: &Segment) {
        let start = self.scale_point(segment.start_x, segment.start_y);
        if chain.point_count() == 0 || chain.clast_point() != start {
            chain.append(start, false);
        }
        chain.append(self.scale_point(segment.end_x, segment.end_y), false);
    }

    pub fn build_outline(&self, block: &Block) -> ShapeLineChain {
        let mut outline = ShapeLineChain::new();
        match &block.data {
            Data::Rect0E(rect) => self.rect_outline(&mut outline, rect.coords, rect.rotation),
            Data::Rect24(rect) => self.rect_outline(&mut outline, rect.coords, rect.rotation),
            Data::Shape(shape) => {
                for segment_block in self.walk(shape.first_segment_ptr, block.key) {
                    match &segment_block.data {
                        Data::Arc(arc) => self.append_arc_to_chain(&mut outline, arc),
                        Data::Segment(segment) => self.append_segment_to_chain(&mut outline, segment),
                        _ => {}
                    }
                }
            }
            _ => unreachable!("an outline comes from a 0x0E, 0x24 or 0x28 block"),
        }
        outline
    }

    fn rect_outline(&self, outline: &mut ShapeLineChain, coords: [i32; 4], rotation: u32) {
        let top_left = self.scale_point(coords[0], coords[1]);
        let bottom_right = self.scale_point(coords[2], coords[3]);
        outline.append(top_left, false);
        outline.append(V2::new(bottom_right.x, top_left.y), false);
        outline.append(bottom_right, false);
        outline.append(V2::new(top_left.x, bottom_right.y), false);
        outline.rotate(GeomAngle::degrees(from_millidegrees(rotation).0), top_left);
    }

    pub fn build_segment_chain(&mut self, start_key: u32) -> ShapeLineChain {
        if let Some(cached) = self.seg_chain_cache.get(&start_key) {
            return cached.clone();
        }
        let mut outline = ShapeLineChain::new();
        let mut current = start_key;
        let mut visited = 0;
        while current != 0 && visited < 50000 {
            let Some(block) = self.db.object_by_key(current) else { break };
            visited += 1;
            match &block.data {
                Data::Arc(arc) => {
                    self.append_arc_to_chain(&mut outline, arc);
                    current = block.next;
                }
                Data::Segment(segment) => {
                    self.append_segment_to_chain(&mut outline, segment);
                    current = block.next;
                }
                _ => current = 0,
            }
        }
        self.seg_chain_cache.insert(start_key, outline.clone());
        outline
    }

    pub fn shape_to_poly_set(&mut self, shape: &super::block_types::Shape28) -> ShapePolySet {
        let mut poly_set = ShapePolySet::new();
        let mut outline = self.build_segment_chain(shape.first_segment_ptr);
        if outline.point_count() < 3 {
            return poly_set;
        }
        outline.set_closed(true);
        poly_set.add_outline(&outline);
        let mut hole_key = shape.first_keepout_ptr;
        let mut visited = HashSet::new();
        while hole_key != 0 && visited.insert(hole_key) {
            let Some(hole_block) = self.db.object_by_key(hole_key) else { break };
            if hole_block.block_type != 0x34 {
                break;
            }
            let keepout = data_as!(hole_block, Keepout);
            let mut hole = self.build_segment_chain(keepout.first_segment_ptr);
            if hole.point_count() >= 3 {
                hole.set_closed(true);
                poly_set.add_hole(&hole, -1);
            }
            hole_key = hole_block.next;
        }
        poly_set
    }

    fn build_polygon_shapes(&mut self, block: &Block) -> Vec<Shape> {
        let shape_data = data_as!(block, Shape);
        let layer = self.get_layer(shape_data.layer);
        let mut shapes = Vec::new();
        for segment_block in self.walk(shape_data.first_segment_ptr, block.key) {
            let mut shape = Shape::new(ShapeType::Segment);
            shape.set_layer(layer);
            shape.base.stroke.width = line_thickness(layer);
            match &segment_block.data {
                Data::Arc(arc) => {
                    let (start, end, center) = self.scale_arc_points(arc);
                    let radius = self.scale_int(arc.radius as i32);
                    if start == end {
                        shape.base.shape = ShapeType::Circle;
                        shape.base.start = center;
                        shape.base.end = V2::new(center.x.wrapping_add(radius), center.y);
                    } else {
                        shape.base.shape = ShapeType::Arc;
                        let mid = arc_mid_point(start, end, center, arc.sub_type & 0x40 != 0);
                        shape.base.set_arc_geometry(start, mid, end);
                    }
                }
                Data::Segment(segment) => {
                    shape.base.start = self.scale_point(segment.start_x, segment.start_y);
                    shape.base.end = self.scale_point(segment.end_x, segment.end_y);
                    shape.base.stroke.width = line_thickness(layer);
                }
                _ => continue,
            }
            shapes.push(shape);
        }
        shapes
    }

    pub fn create_board_shapes(&mut self) {
        let header = &self.db.header;
        let (outline_list, shapes_list, graphic_list) = (header.ll_0x24_0x28, header.ll_shapes, header.ll_0x14);
        let mut new_items: Vec<Drawing> = Vec::new();

        for (list, takes_rect_0e) in [(outline_list, false), (shapes_list, true)] {
            for block in self.walk(list.head, list.tail) {
                let (layer, coords, rotation) = match &block.data {
                    Data::Rect24(rect) => (rect.layer, rect.coords, rect.rotation),
                    Data::Rect0E(rect) if takes_rect_0e => (rect.layer, rect.coords, rect.rotation),
                    Data::Shape(shape) => {
                        if !layer_is_zone(shape.layer) {
                            new_items.extend(self.build_polygon_shapes(block).into_iter().map(Drawing::Shape));
                        }
                        continue;
                    }
                    _ => continue,
                };
                if !layer_is_zone(layer) {
                    new_items.push(Drawing::Shape(self.build_rect(layer, coords, rotation)));
                }
            }
        }
        for block in self.walk(graphic_list.head, graphic_list.tail) {
            if let Data::Graphic(graphic) = &block.data {
                if layer_is_zone(graphic.layer) {
                    continue;
                }
                if let Ok(shapes) = self.build_shapes(block) {
                    new_items.extend(shapes.into_iter().map(Drawing::Shape));
                }
            }
        }
        self.board.drawings.extend(new_items);
    }

    pub fn create_board_text(&mut self) {
        let list = self.db.header.ll_0x03_0x30;
        let mut new_items: Vec<Drawing> = Vec::new();
        for block in self.walk(list.head, list.tail) {
            let Data::StrWrapper(wrapper) = &block.data else { continue };
            let Some(text) = self.build_pcb_text(wrapper, block.key) else { continue };
            if wrapper.group_ptr() != 0 {
                continue;
            }
            new_items.push(Drawing::Text(Box::new(text)));
        }
        self.board.drawings.extend(new_items);
    }
}

type R<T> = Result<T, IoError>;
