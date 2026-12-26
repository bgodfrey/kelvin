// Port of KiCad 10.0.8 eeschema/sch_io/eagle/sch_io_eagle.cpp: loadSegments, loadPolyLine, loadWire, loadCircle,
// loadRectangle, loadJunction, loadLabel, findNearestLinePoint, loadPlainText, adjustNetLabels, moveLabels,
// addBusEntries, and SEG_DESC::LabelAttached.

use crate::font::strings::{escape_string, EscapeContext};
use crate::geom::box2::Box2I;
use crate::geom::seg::Seg;
use crate::geom::trigo::test_segment_hit;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::bounding_box::line_bbox;
use crate::sch::common::{Color, FillType, LineStyle, Stroke};
use crate::sch::format::{ki_round, mils_to_iu};
use crate::sch::items::{BusEntry, Junction, Line, LineLayer};
use crate::sch::label::{set_spin_style, Label, LabelKind, SpinStyle};
use crate::sch::screen::SchItem;
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::text::Text;

use super::parser::{escape_name, Ecircle, Epolygon, Erect, Etext, Ewire, Result};
use super::sch_io_eagle::{norm_key, set_label_position, ConnItem, Loader};
use super::sch_io_eagle_symbols::{
    adjusted_text, arc_center, filled_stroke, load_text_attributes, polygon_points, rotated_rectangle, set_arc_angle_and_end,
};
use super::sch_parser::{Ejunction, Elabel, Esegment};

#[derive(Default)]
pub(super) struct SegDesc {
    labels: Vec<usize>,
    segs: Vec<Seg>,
}

impl SegDesc {
    fn label_attached(&self, position: V2) -> Option<Seg> {
        self.segs.iter().find(|seg| seg.contains(position)).copied()
    }
}

fn entry_size(sign_x: i32, sign_y: i32) -> V2 {
    let size = mils_to_iu(100.0);
    V2::new(size * sign_x, size * sign_y)
}

enum BusEnd {
    Entry { at: V2, quadrant: i32, wire_start: bool },
    Marker(V2),
}

impl Loader<'_> {
    pub(super) fn load_segments(&mut self, segments: &[Esegment], net_name: &str, is_bus: bool) -> Result<()> {
        for esegment in segments {
            let mut labelled = false;
            let mut first_wire = None;
            let desc = self.page.segments.len();
            self.page.segments.push(SegDesc::default());
            for ewire in &esegment.wires {
                let (wire, this_wire) = self.load_wire(ewire)?;
                let index = self.page.screen.items.len();
                for end in [this_wire.a, this_wire.b] {
                    self.page.conn_points.entry(norm_key(end)).or_default().insert(ConnItem::Wire(index));
                }
                first_wire.get_or_insert(this_wire);
                for other in &self.page.segments {
                    if other.labels.first().is_some_and(|&label| self.label(label).text.text == net_name) {
                        continue;
                    }
                    for seg in &other.segs {
                        if let Some(intersection) = this_wire.intersect(seg, true, false) {
                            self.page.wire_intersections.insert(norm_key(intersection));
                        }
                    }
                }
                self.page.segments[desc].segs.push(this_wire);
                self.append(wire);
            }
            for ejunction in &esegment.junctions {
                self.append(SchItem::Junction(load_junction(ejunction)));
            }
            for elabel in &esegment.labels {
                let label = load_label(elabel, net_name, is_bus);
                let index = self.append(SchItem::Label(label));
                self.page.segments[desc].labels.push(index);
                labelled = true;
            }
            for epinref in &esegment.pin_refs {
                let power_port = self.power_ports.get(&format!("#{}", epinref.part));
                if power_port.is_some_and(|value| *value == escape_string(&epinref.pin, EscapeContext::NetName)) {
                    labelled = true;
                }
            }
            let net_count = *self.net_counts.entry(net_name.to_string()).or_insert(0);
            let Some(first_wire) = first_wire.filter(|_| !labelled && (segments.len() > 1 || net_count > 1)) else { continue };
            let mut label = Label::new(if is_bus { LabelKind::Local } else { LabelKind::Global });
            set_label_position(&mut label, first_wire.a);
            label.text.text = escape_name(net_name);
            label.text.set_text_size(V2::new(mils_to_iu(40.0), mils_to_iu(40.0)), true);
            let spin = if first_wire.a.y == first_wire.b.y {
                Some(if first_wire.b.x > first_wire.a.x { SpinStyle::Left } else { SpinStyle::Right })
            } else if first_wire.a.x == first_wire.b.x {
                Some(if first_wire.b.y > first_wire.a.y { SpinStyle::Bottom } else { SpinStyle::Up })
            } else {
                None
            };
            if let Some(spin) = spin {
                let centred = label.centers_vertically();
                set_spin_style(&mut label.text, spin, centred);
            }
            self.append(SchItem::Label(label));
        }
        Ok(())
    }

    fn label(&self, index: usize) -> &Label {
        match &self.page.screen.items[index] {
            SchItem::Label(label) => label,
            _ => unreachable!("a segment's label index names a label"),
        }
    }

    fn label_mut(&mut self, index: usize) -> &mut Label {
        match &mut self.page.screen.items[index] {
            SchItem::Label(label) => label,
            _ => unreachable!("a segment's label index names a label"),
        }
    }

    pub(super) fn load_poly_line(&self, polygon: &Epolygon) -> Shape {
        let mut poly = Shape::new(ShapeKind::Poly, Kiid::random());
        poly.points = polygon_points(polygon, false);
        poly.stroke = filled_stroke(polygon.width.to_sch_units());
        poly.fill.kind = FillType::Outline;
        poly
    }

    pub(super) fn load_wire(&self, wire: &Ewire) -> Result<(SchItem, Seg)> {
        let start = V2::new(wire.x1.to_sch_units(), -wire.y1.to_sch_units());
        let end = V2::new(wire.x2.to_sch_units(), -wire.y2.to_sch_units());
        let endpoints = Seg::new(start, end);
        let layer = self.kicad_layer(wire.layer);
        if let Some(curve) = wire.curve.filter(|_| layer == LineLayer::Notes) {
            let mut arc = Shape::new(ShapeKind::Arc, Kiid::random());
            arc.arc_center = arc_center(start, end, curve)?;
            arc.start = start;
            set_arc_angle_and_end(&mut arc, -curve);
            arc.stroke = filled_stroke(wire.width.to_sch_units());
            return Ok((SchItem::Shape(arc), endpoints));
        }
        let stroke = Stroke::new(wire.width.to_sch_units(), LineStyle::Solid);
        Ok((SchItem::Line(Line { endings: Default::default(), layer, start, end, stroke, uuid: Kiid::random() }), endpoints))
    }

    pub(super) fn load_circle(&self, circle: &Ecircle) -> Shape {
        let mut shape = Shape::new(ShapeKind::Circle, Kiid::random());
        let center = V2::new(circle.x.to_sch_units(), -circle.y.to_sch_units());
        shape.start = center;
        shape.end = V2::new(center.x + circle.radius.to_sch_units(), center.y);
        shape.stroke = filled_stroke(circle.width.to_sch_units());
        shape
    }

    pub(super) fn load_rectangle(&self, rectangle: &Erect) -> Shape {
        rotated_rectangle(rectangle)
    }

    pub(super) fn load_plain_text(&self, etext: &Etext) -> Text {
        let mut text = Text::new(Kiid::random());
        let adjusted = adjusted_text(&etext.text);
        text.text.text = if adjusted.is_empty() { "\" \"".to_string() } else { escape_name(&adjusted) };
        text.text.pos = V2::new(etext.x.to_sch_units(), -etext.y.to_sch_units());
        load_text_attributes(&mut text.text, etext);
        text.text.italic = false;
        text
    }

    pub(super) fn adjust_net_labels(&mut self) {
        let segments = std::mem::take(&mut self.page.segments);
        let intersections = std::mem::take(&mut self.page.wire_intersections);
        let on_intersection = |position: V2| intersections.contains(&norm_key(position));
        for desc in &segments {
            for &index in &desc.labels {
                let position = self.label(index).text.pos;
                let attached = desc.label_attached(position);
                if attached.is_some() && !on_intersection(position) {
                    continue;
                }
                let found = match attached {
                    Some(seg) => Some((position, seg)),
                    None => find_nearest_line_point(position, &desc.segs),
                };
                let Some((mut label_pos, seg)) = found else { continue };
                let mut wire_direction = seg.b - seg.a;
                if wire_direction == V2::ZERO {
                    continue;
                }
                wire_direction = wire_direction.resize(mils_to_iu(50.0));
                let original = label_pos;
                let (mut check_positive, mut check_negative, mut moved) = (true, true, false);
                let mut trial = 0;
                while (!moved || on_intersection(label_pos)) && (check_positive || check_negative) {
                    if trial % 2 == 1 {
                        label_pos = original + wire_direction * trial / 2.0;
                        moved = seg.contains(label_pos);
                        check_positive = moved;
                    } else {
                        label_pos = original - wire_direction * trial / 2.0;
                        moved = seg.contains(label_pos);
                        check_negative = moved;
                    }
                    trial += 1;
                }
                if !moved {
                    continue;
                }
                let label = self.label_mut(index);
                set_label_position(label, label_pos);
                let spin = if wire_direction.x == 0 {
                    Some(if wire_direction.y < 0 { SpinStyle::Up } else { SpinStyle::Bottom })
                } else if wire_direction.y == 0 {
                    Some(if wire_direction.x < 0 { SpinStyle::Left } else { SpinStyle::Right })
                } else {
                    None
                };
                if let Some(spin) = spin {
                    let centred = label.centers_vertically();
                    set_spin_style(&mut label.text, spin, centred);
                }
            }
        }
    }

    fn move_labels(&mut self, wire: usize, new_end_point: V2) {
        let SchItem::Line(line) = &self.page.screen.items[wire] else { unreachable!("a bus entry joins a wire") };
        let (bbox, start, end) = (line_bbox(line, &self.settings), line.start, line.end);
        let mut found: Vec<usize> =
            self.page.appended_bbox.iter().filter(|(_, stored)| overlaps(stored, &bbox)).map(|(&index, _)| index).collect();
        found.sort_unstable();
        for index in found {
            let label = self.label_mut(index);
            if test_segment_hit(label.text.pos, start, end, 0) {
                set_label_position(label, new_end_point);
            }
        }
    }

    pub(super) fn add_bus_entries(&mut self) {
        let lines_on = |layer: LineLayer| -> Vec<usize> {
            (0..self.page.screen.items.len())
                .filter(|&i| matches!(&self.page.screen.items[i], SchItem::Line(line) if line.layer == layer))
                .collect()
        };
        let buses = lines_on(LineLayer::Bus);
        let wires = lines_on(LineLayer::Wire);
        for wire in wires {
            let SchItem::Line(line) = &self.page.screen.items[wire] else { unreachable!() };
            let (wire_start, wire_end) = (line.start, line.end);
            for &bus in &buses {
                let SchItem::Line(bus_line) = &self.page.screen.items[bus] else { unreachable!() };
                let Some(found) = bus_entry_at(wire_start, wire_end, bus_line.start, bus_line.end) else { continue };
                match found {
                    BusEnd::Entry { at, quadrant, wire_start } => {
                        let mut entry = BusEntry::new();
                        entry.position = at;
                        let (sign_x, sign_y) = match quadrant {
                            1 => (1, -1),
                            2 => (1, 1),
                            3 => (-1, 1),
                            _ => (-1, -1),
                        };
                        entry.size = V2::new(entry.size.x * sign_x, entry.size.y * sign_y);
                        self.append(SchItem::BusEntry(entry));
                        self.move_labels(wire, at);
                        let SchItem::Line(line) = &mut self.page.screen.items[wire] else { unreachable!() };
                        if wire_start {
                            line.start = at;
                        } else {
                            line.end = at;
                        }
                    }
                    BusEnd::Marker(at) => self.page.markers.push(at),
                }
                break;
            }
        }
    }
}

fn bus_entry_at(wire_start: V2, wire_end: V2, bus_start: V2, bus_end: V2) -> Option<BusEnd> {
    let hit = |point: V2| test_segment_hit(point, bus_start, bus_end, 0);
    let choose = |point: V2, at: V2, first: (V2, i32), second: (V2, i32), wire_start: bool| {
        if hit(point + first.0) {
            BusEnd::Entry { at, quadrant: first.1, wire_start }
        } else if hit(point + second.0) {
            BusEnd::Entry { at, quadrant: second.1, wire_start }
        } else {
            BusEnd::Marker(point)
        }
    };
    if wire_start.y == wire_end.y && bus_start.x == bus_end.x {
        let (point, other, on_start) = if hit(wire_start) {
            (wire_start, wire_end, true)
        } else if hit(wire_end) {
            (wire_end, wire_start, false)
        } else {
            return None;
        };
        let above = entry_size(0, -1);
        return Some(if other.x < bus_start.x {
            let room_below = if on_start { entry_size(0, 1) } else { above };
            choose(point, point + entry_size(-1, 0), (above, 1), (room_below, 2), on_start)
        } else {
            choose(point, point + entry_size(1, 0), (above, 4), (entry_size(0, 1), 3), on_start)
        });
    }
    if wire_start.x == wire_end.x && bus_start.y == bus_end.y {
        let (point, other, on_start) = if hit(wire_start) {
            (wire_start, wire_end, true)
        } else if hit(wire_end) {
            (wire_end, wire_start, false)
        } else {
            return None;
        };
        let (left, right) = (entry_size(-1, 0), entry_size(1, 0));
        return Some(if other.y < bus_start.y {
            choose(point, point + entry_size(0, -1), (left, 3), (right, 2), on_start)
        } else {
            choose(point, point + entry_size(0, 1), (left, 4), (right, 1), on_start)
        });
    }
    let vector = wire_start - wire_end;
    let (positive_x, positive_y) = (vector.x > 0, vector.y > 0);
    if hit(wire_start) {
        let (sign_x, sign_y, quadrant) = match (positive_x, positive_y) {
            (true, true) => (-1, -1, 2),
            (true, false) => (-1, 1, 1),
            (false, true) => (1, -1, 3),
            (false, false) => (1, 1, 4),
        };
        return Some(BusEnd::Entry { at: wire_start + entry_size(sign_x, sign_y), quadrant, wire_start: true });
    }
    if hit(wire_end) {
        let (sign_x, sign_y, quadrant) = match (positive_x, positive_y) {
            (true, true) => (1, 1, 4),
            (true, false) => (1, -1, 3),
            (false, true) => (-1, 1, 1),
            (false, false) => (-1, -1, 2),
        };
        return Some(BusEnd::Entry { at: wire_end + entry_size(sign_x, sign_y), quadrant, wire_start: false });
    }
    None
}

fn overlaps(a: &Box2I, b: &Box2I) -> bool {
    a.left() <= b.right() && b.left() <= a.right() && a.top() <= b.bottom() && b.top() <= a.bottom()
}

fn find_nearest_line_point(point: V2, lines: &[Seg]) -> Option<(V2, Seg)> {
    let mut nearest = None;
    let mut min_distance = f64::MAX;
    for line in lines {
        let test_point = line.nearest_point(point);
        let distance = point.distance(test_point);
        if distance < min_distance {
            min_distance = distance;
            nearest = Some((test_point, *line));
        }
    }
    nearest
}

fn load_junction(junction: &Ejunction) -> Junction {
    let position = V2::new(junction.x.to_sch_units(), -junction.y.to_sch_units());
    Junction { position, diameter: 0, color: Color::UNSPECIFIED, uuid: Kiid::random() }
}

fn load_label(elabel: &Elabel, net_name: &str, is_bus: bool) -> Label {
    let position = V2::new(elabel.x.to_sch_units(), -elabel.y.to_sch_units());
    let size = f64::from(elabel.size.to_sch_units()) * 0.7;
    let mut label = Label::new(if is_bus { LabelKind::Local } else { LabelKind::Global });
    label.text.text = escape_name(net_name);
    set_label_position(&mut label, position);
    label.text.set_text_size(V2::new(ki_round(size), ki_round(size)), true);
    let centred = label.centers_vertically();
    set_spin_style(&mut label.text, SpinStyle::Right, centred);
    if let Some(rot) = elabel.rot {
        let spin = match (ki_round(rot.degrees), rot.mirror) {
            (90, false) | (270, true) => SpinStyle::Up,
            (90, true) | (270, false) => SpinStyle::Bottom,
            (180, false) => SpinStyle::Left,
            (180, true) | (_, false) => SpinStyle::Right,
            (_, true) => SpinStyle::Left,
        };
        set_spin_style(&mut label.text, spin, centred);
    }
    label
}
