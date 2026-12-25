// Port of KiCad 10.0.8 pcbnew/pcb_io/fabmaster/import_fabmaster.cpp: processLine, processArc, processCircle,
// processRectangle, processFigRectangle, processSquare, processOblong, processPolygon, processCross, processText and
// processGraphic.

use crate::geom::eda_angle::{EdaAngle as GeomAngle, FULL_CIRCLE};
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_utils::make_regular_polygon_points_radius;
use crate::geom::{V2, V2D};
use crate::pcb::text::HAlign;
use crate::pcb::trigo::{rotate_point_about, EdaAngle, ANGLE_0, ANGLE_360};
use crate::pcb::units::ki_round;

use super::model::{Fabmaster, GraphicArc, GraphicData, GraphicItem, GraphicShape, GraphicText};
use super::read::read_double;

fn scaled(text: &[u8], scale: f64) -> i32 {
    ki_round(read_double(text) * scale)
}

fn split<'a>(text: &'a [u8], delimiters: &[u8]) -> Vec<&'a [u8]> {
    let mut tokens = Vec::new();
    let (mut pos, mut last_pos) = (0, 0);
    while pos < text.len() {
        pos = text[last_pos.min(text.len())..].iter().position(|b| delimiters.contains(b)).map_or(text.len(), |p| p + last_pos);
        tokens.push(&text[last_pos..pos]);
        last_pos = pos + 1;
    }
    tokens
}

impl Fabmaster {
    fn process_line(data: &GraphicData, scale: f64) -> GraphicItem {
        let [start_x, start_y, end_x, end_y, width, ..] = data.data.map(|text| scaled(text, scale));
        let mut line = GraphicItem::new(GraphicShape::Line { end_x, end_y: -end_y });
        line.start_x = start_x;
        line.start_y = -start_y;
        line.width = width;
        line
    }

    fn process_arc(data: &GraphicData, scale: f64) -> GraphicItem {
        let [start_x, start_y, end_x, end_y, center_x, center_y, radius, width, _] = data.data.map(|text| scaled(text, scale));
        let start = V2::new(start_x, -start_y);
        let end = V2::new(end_x, -end_y);
        let center = V2::new(center_x, -center_y);
        let clockwise = data.data[8] != b"COUNTERCLOCKWISE";
        let vector = |p: V2| EdaAngle::from_vector(f64::from(p.x - center.x), f64::from(p.y - center.y));
        let startangle = vector(start).normalized();
        let endangle = vector(end).normalized();
        let mut angle = endangle - startangle;
        if clockwise && angle < ANGLE_0 {
            angle = angle + ANGLE_360;
        }
        if !clockwise && angle > ANGLE_0 {
            angle = angle - ANGLE_360;
        }
        if start == end {
            angle = -ANGLE_360;
        }
        let mid = rotate_point_about(start, center, EdaAngle(-angle.0 / 2.0));
        let arc = GraphicArc {
            end_x: end.x,
            end_y: end.y,
            center_x: center.x,
            center_y: center.y,
            radius,
            result: ShapeArc::new(start, mid, end, 0),
        };
        let mut item = GraphicItem::new(if start == end { GraphicShape::Circle(arc) } else { GraphicShape::Arc(arc) });
        item.start_x = start.x;
        item.start_y = start.y;
        item.width = width;
        item
    }

    fn process_circle(&mut self, data: &GraphicData, scale: f64) -> Option<GraphicItem> {
        let [center_x, center_y, size_x, size_y, width, ..] = data.data.map(|text| scaled(text, scale));
        let center = V2::new(center_x, -center_y);
        if size_x != size_y {
            self.log.error(&format!("Circle with unequal x and y radii (x={size_x}, y={size_y})"));
            return None;
        }
        let radius = size_x / 2;
        let start = center - V2::new(radius, 0);
        let mid = center + V2::new(radius, 0);
        let arc = GraphicArc {
            end_x: start.x,
            end_y: start.y,
            center_x: center.x,
            center_y: center.y,
            radius,
            result: ShapeArc::new(start, mid, start, 0),
        };
        let mut item = GraphicItem::new(GraphicShape::Circle(arc));
        item.width = width;
        item.start_x = start.x;
        item.start_y = start.y;
        Some(item)
    }

    fn process_rectangle(data: &GraphicData, scale: f64) -> GraphicItem {
        let [start_x, start_y, end_x, end_y, ..] = data.data.map(|text| scaled(text, scale));
        let mut rect = GraphicItem::new(GraphicShape::Rectangle { end_x, end_y: -end_y, fill: data.data[4] == b"1" });
        rect.start_x = start_x;
        rect.start_y = -start_y;
        rect
    }

    fn process_fig_rectangle(data: &GraphicData, scale: f64) -> GraphicItem {
        let [center_x, center_y, size_x, size_y, ..] = data.data.map(|text| scaled(text, scale));
        let mut rect = GraphicItem::new(GraphicShape::Rectangle {
            end_x: center_x + size_x / 2,
            end_y: -center_y - size_y / 2,
            fill: data.data[4] == b"1",
        });
        rect.start_x = center_x - size_x / 2;
        rect.start_y = -center_y + size_y / 2;
        rect
    }

    fn process_oblong(data: &GraphicData, scale: f64) -> GraphicItem {
        let [start_x, start_y, size_x, size_y, width, ..] = data.data.map(|text| scaled(text, scale));
        let mut oblong = GraphicItem::new(GraphicShape::Oblong { oblong_x: data.name == b"OBLONG_X", size_x, size_y });
        oblong.start_x = start_x;
        oblong.start_y = -start_y;
        oblong.width = width;
        oblong
    }

    fn process_polygon(data: &GraphicData, scale: f64) -> GraphicItem {
        let [center_x, center_y, size_x, ..] = data.data.map(|text| read_double(text) * scale);
        let radius = (size_x / 2.0) as i32;
        let mut across_corners = true;
        let mut pt0_angle = GeomAngle::degrees(90.0);
        let n_pts = match data.name {
            b"TRIANGLE_1" => 3,
            b"DIAMOND" => 4,
            b"HEXAGON_X" => {
                pt0_angle = GeomAngle::degrees(0.0);
                6
            }
            b"HEXAGON_Y" => 6,
            _ => {
                across_corners = false;
                pt0_angle = FULL_CIRCLE / 16.0;
                8
            }
        };
        let center = V2D::new(center_x, -center_y).to_v2();
        let pts = make_regular_polygon_points_radius(center, n_pts, radius, across_corners, pt0_angle);
        let mut polygon = GraphicItem::new(GraphicShape::Polygon { pts });
        polygon.width = scaled(data.data[4], scale);
        polygon
    }

    fn process_cross(data: &GraphicData, scale: f64) -> GraphicItem {
        let [start_x, start_y, size_x, size_y, width, ..] = data.data.map(|text| scaled(text, scale));
        let mut cross = GraphicItem::new(GraphicShape::Cross { size_x, size_y });
        cross.start_x = start_x;
        cross.start_y = -start_y;
        cross.width = width;
        cross
    }

    fn process_text(&mut self, data: &GraphicData, scale: f64) -> GraphicItem {
        let [start_x, start_y, rotation, mirror, orient, font, text, ..] = data.data;
        let orient = match orient {
            b"RIGHT" => HAlign::Right,
            b"CENTER" => HAlign::Center,
            _ => HAlign::Left,
        };
        let toks = split(font, b" \t");
        let (height, width, ital, thickness) = if let &[_, _, height, width, ital, _, _, thickness, ..] = toks.as_slice() {
            (scaled(height, scale), scaled(width, scale), read_double(ital) != 0.0, scaled(thickness, scale))
        } else {
            self.log.error(&format!("Invalid token count. Expected 8 but found {}.", toks.len()));
            (0, 0, false, 0)
        };
        let mut text = GraphicItem::new(GraphicShape::Text(GraphicText {
            rotation: f64::from(ki_round(read_double(rotation))),
            mirror: mirror == b"YES",
            orient,
            height,
            thickness,
            ital,
            text: text.to_vec(),
        }));
        text.start_x = scaled(start_x, scale);
        text.start_y = -scaled(start_y, scale);
        text.width = width;
        text
    }

    pub fn process_graphic(&mut self, data: &GraphicData, scale: f64) -> Option<GraphicItem> {
        match data.name {
            b"LINE" => Some(Self::process_line(data, scale)),
            b"ARC" => Some(Self::process_arc(data, scale)),
            b"CIRCLE" => self.process_circle(data, scale),
            b"RECTANGLE" => Some(Self::process_rectangle(data, scale)),
            b"FIG_RECTANGLE" | b"SQUARE" => Some(Self::process_fig_rectangle(data, scale)),
            b"OBLONG_X" | b"OBLONG_Y" => Some(Self::process_oblong(data, scale)),
            b"TRIANGLE_1" | b"DIAMOND" | b"HEXAGON_X" | b"HEXAGON_Y" | b"OCTAGON" => Some(Self::process_polygon(data, scale)),
            b"CROSS" => Some(Self::process_cross(data, scale)),
            b"TEXT" => Some(self.process_text(data, scale)),
            _ => None,
        }
    }
}
