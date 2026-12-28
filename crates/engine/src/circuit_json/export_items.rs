use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::geom::V2;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::pcb::footprint::{FP_DNP, Footprint};
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::{DrillShape, PadShape, PadstackMode};
use crate::pcb::shape::{FillType, Shape, ShapeType};
use crate::pcb::text::{FieldId, HAlign, Text, VAlign};
use crate::pcb::trigo::rotate_point;
use crate::pcb::zone::Zone;

use super::export::{Export, mm, net_id};
use super::import_pads::{ANCHOR, reach_inside};

const TEXT_FIELDS: [&str; 14] = ["ftype", "manufacturer_part_number", "display_name", "display_resistance", "display_capacitance", "display_inductance", "display_max_resistance", "display_frequency", "transistor_type", "channel_type", "mosfet_mode", "gender", "pin_variant", "standard"];
const NUMBER_FIELDS: [&str; 9] = ["resistance", "capacitance", "inductance", "frequency", "max_resistance", "max_voltage_rating", "max_current_rating", "load_capacitance", "pin_count"];
const FLAG_FIELDS: [&str; 1] = ["are_pins_interchangeable"];
const POLYGON_ERROR: i32 = 5000;

fn side(layer: PcbLayerId) -> &'static str {
    if layer.is_back() { "bottom" } else { "top" }
}

fn family(layer: PcbLayerId) -> Option<&'static str> {
    match layer {
        F_SILKS | B_SILKS => Some("silkscreen"),
        F_FAB | B_FAB => Some("fabrication_note"),
        F_CRTYD | B_CRTYD => Some("courtyard"),
        CMTS_USER => Some("note"),
        _ => None,
    }
}

fn exact_polygon(pad: &Pad) -> Option<Vec<V2>> {
    let props = pad.padstack.copper_layer(F_CU);
    let [primitive] = props.custom_shapes.as_slice() else { return None };
    let shape = &primitive.shape.base;
    let [polygon] = shape.poly.as_slice() else { return None };
    let [outline] = polygon.as_slice() else { return None };
    let diameter = props.shape.size.x;
    let anchor_inside = diameter <= ANCHOR || diameter <= 2 * reach_inside(&outline.points, V2::default());
    if props.shape.shape != PadShape::Custom || shape.shape != ShapeType::Poly || shape.stroke.width > 0 || props.shape.anchor_shape != PadShape::Circle || !anchor_inside {
        return None;
    }
    Some(outline.points.iter().map(|p| pad.pos + rotate_point(*p, pad.padstack.orientation)).collect())
}

impl Export<'_> {
    fn polygon_of(&mut self, pad: &Pad, id: &str) -> Option<Vec<V2>> {
        if let Some(outline) = exact_polygon(pad) {
            return Some(outline);
        }
        let mut set = ShapePolySet::new();
        pad.transform_shape_to_polygon(&mut set, F_CU, 0, POLYGON_ERROR, ErrorLoc::Inside, POLYGON_ERROR);
        set.simplify();
        if set.outline_count() != 1 || set.hole_count(0) != 0 {
            return None;
        }
        self.report.changed("custom, trapezoid or chamfered pad exported as one polygon", id);
        Some(set.coutline(0).cpoints().to_vec())
    }

    fn outline_shape(&self, pad: &Pad, size: V2) -> Option<Value> {
        let props = &pad.padstack.copper_layer(F_CU).shape;
        let angle = pad.padstack.orientation.degrees();
        let (x, y) = self.xy(pad.shape_pos(F_CU));
        let turned = angle != 0.0;
        Some(match props.shape {
            PadShape::Circle => json!({ "shape": "circle", "x": x, "y": y, "radius": mm(size.x) / 2.0 }),
            PadShape::Rectangle | PadShape::RoundRect => {
                let radius = (props.shape == PadShape::RoundRect).then(|| mm(size.x.min(size.y)) * props.round_rect_radius_ratio);
                json!({ "shape": if turned { "rotated_rect" } else { "rect" }, "x": x, "y": y, "width": mm(size.x), "height": mm(size.y), "corner_radius": radius, "ccw_rotation": turned.then_some(angle) })
            }
            PadShape::Oval => json!({ "shape": if turned { "rotated_pill" } else { "pill" }, "x": x, "y": y, "width": mm(size.x), "height": mm(size.y), "radius": mm(size.x.min(size.y)) / 2.0, "ccw_rotation": turned.then_some(angle) }),
            _ => return None,
        })
    }

    fn surface_pad(&mut self, pad: &Pad, base: &Map<String, Value>, id: &str) {
        let layers = pad.padstack.layer_set;
        let copper: Vec<PcbLayerId> = self.board.enabled_layers.cu_stack().into_iter().filter(|l| layers.contains(*l)).collect();
        if pad.attribute == PadAttrib::Conn {
            self.report.changed("edge connector pad exported as an ordinary SMT pad", id);
        }
        let props = pad.padstack.copper_layer(F_CU).shape.clone();
        let geometry = match self.outline_shape(pad, props.size) {
            Some(shape) => shape,
            None => match self.polygon_of(pad, id) {
                Some(points) => json!({ "shape": "polygon", "points": self.points(&points) }),
                None => return self.report.dropped("pad whose copper is not one outline without holes", id),
            },
        };
        for layer in &copper {
            let Some(name) = self.copper_name(*layer) else {
                self.report.dropped("SMT pad on a copper layer Circuit JSON cannot name", id);
                continue;
            };
            let back = *layer == B_CU;
            let (mask, paste) = if back { (B_MASK, B_PASTE) } else { (F_MASK, F_PASTE) };
            let outer = back || *layer == F_CU;
            let mut fields = base.clone();
            fields.extend(geometry.as_object().expect("geometry is an object").iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())));
            fields.insert("layer".to_owned(), json!(name));
            if outer && !layers.contains(mask) {
                fields.insert("is_covered_with_solder_mask".to_owned(), json!(true));
            }
            fields.insert("soldermask_margin".to_owned(), json!(pad.padstack.solder_mask_margin.map(mm)));
            let pad_id = self.push("pcb_smtpad", Value::Object(fields));
            if outer && layers.contains(paste) {
                let margin = pad.padstack.solder_paste_margin.unwrap_or(0);
                let ratio = pad.padstack.solder_paste_margin_ratio.unwrap_or(0.0);
                let grow = |d: i32| d.saturating_add(margin.saturating_add((f64::from(d) * ratio).round() as i32).saturating_mul(2));
                let size = V2 { x: grow(props.size.x), y: grow(props.size.y) };
                match self.outline_shape(pad, size) {
                    _ if size.x <= 0 || size.y <= 0 => self.report.changed("paste margin closes the opening: no paste element", id),
                    Some(mut shape) => {
                        shape["layer"] = json!(side(*layer));
                        shape["pcb_smtpad_id"] = json!(pad_id);
                        shape["pcb_component_id"] = base.get("pcb_component_id").cloned().unwrap_or(Value::Null);
                        self.push("pcb_solder_paste", shape);
                    }
                    None => match self.polygon_of(pad, id).filter(|_| margin == 0 && ratio == 0.0) {
                        Some(points) => {
                            let points = self.points(&points);
                            self.push("pcb_solder_paste", json!({ "shape": "polygon", "layer": side(*layer), "points": points, "pcb_smtpad_id": pad_id, "pcb_component_id": base.get("pcb_component_id") }));
                        }
                        None => self.report.dropped("paste opening of a polygon pad with a paste margin", id),
                    },
                }
            }
        }
        if copper.is_empty() {
            match self.outline_shape(pad, props.size).filter(|_| layers.contains(F_PASTE) || layers.contains(B_PASTE)) {
                Some(mut shape) => {
                    shape["layer"] = json!(if layers.contains(F_PASTE) { "top" } else { "bottom" });
                    self.push("pcb_solder_paste", shape);
                    self.report.changed("paste-only pad exported as a bare paste opening, which imports as a drawing", id);
                }
                None => self.report.dropped("pad without copper", id),
            }
        }
    }

    fn drilled_pad(&mut self, pad: &Pad, base: &Map<String, Value>, id: &str) {
        let props = pad.padstack.copper_layer(F_CU).shape.clone();
        let drill = pad.padstack.drill.size;
        let slot = pad.padstack.drill.shape == DrillShape::Oblong && drill.x != drill.y;
        let angle = pad.padstack.orientation.degrees();
        let (x, y) = self.xy(pad.shape_pos(F_CU));
        let (hx, hy) = self.xy(pad.pos);
        let offset = props.offset != V2::default();
        let mut fields = base.clone();
        if !pad.padstack.layer_set.contains(F_MASK) && !pad.padstack.layer_set.contains(B_MASK) {
            fields.insert("is_covered_with_solder_mask".to_owned(), json!(true));
        }
        fields.insert("soldermask_margin".to_owned(), json!(pad.padstack.solder_mask_margin.map(mm)));
        if pad.attribute == PadAttrib::Npth {
            fields.remove("port_hints");
            fields.remove("pcb_port_id");
            if !pad.padstack.layer_set.contains(F_CU) && !pad.padstack.layer_set.contains(B_CU) {
                self.report.changed("unplated hole without copper layers: an import gives it the usual ones", id);
            }
            if props.size != drill {
                self.report.changed("unplated hole with a pad larger than the drill: only the drill is exported", id);
            }
            let geometry = if slot {
                json!({ "hole_shape": if angle == 0.0 { "pill" } else { "rotated_pill" }, "hole_width": mm(drill.x), "hole_height": mm(drill.y), "x": hx, "y": hy, "ccw_rotation": (angle != 0.0).then_some(angle) })
            } else {
                json!({ "hole_shape": "circle", "hole_diameter": mm(drill.x), "x": hx, "y": hy })
            };
            fields.extend(geometry.as_object().expect("geometry is an object").clone());
            self.push("pcb_hole", Value::Object(fields));
            return;
        }
        let stack: Vec<String> = self.board.enabled_layers.cu_stack().into_iter().filter(|l| pad.padstack.layer_set.contains(*l)).filter_map(|l| self.copper_name(l)).collect();
        fields.insert("layers".to_owned(), json!(stack));
        let geometry = match props.shape {
            PadShape::Circle if !slot && !offset => json!({ "shape": "circle", "x": x, "y": y, "outer_diameter": mm(props.size.x), "hole_diameter": mm(drill.x) }),
            PadShape::Circle | PadShape::Oval if !offset => {
                let height = if props.shape == PadShape::Circle { props.size.x } else { props.size.y };
                json!({ "shape": "pill", "x": x, "y": y, "outer_width": mm(props.size.x), "outer_height": mm(height), "hole_width": mm(drill.x), "hole_height": mm(if slot { drill.y } else { drill.x }), "ccw_rotation": angle })
            }
            PadShape::Rectangle | PadShape::RoundRect => {
                let radius = (props.shape == PadShape::RoundRect).then(|| mm(props.size.x.min(props.size.y)) * props.round_rect_radius_ratio);
                let mut shape = json!({ "pad_shape": "rect", "x": x, "y": y, "rect_pad_width": mm(props.size.x), "rect_pad_height": mm(props.size.y), "rect_border_radius": radius, "hole_offset_x": hx - x, "hole_offset_y": hy - y, "rect_ccw_rotation": angle });
                if slot {
                    shape["shape"] = json!("rotated_pill_hole_with_rect_pad");
                    shape["hole_shape"] = json!("rotated_pill");
                    shape["hole_width"] = json!(mm(drill.x));
                    shape["hole_height"] = json!(mm(drill.y));
                    shape["hole_ccw_rotation"] = json!(angle);
                } else {
                    shape["shape"] = json!("circular_hole_with_rect_pad");
                    shape["hole_shape"] = json!("circle");
                    shape["hole_diameter"] = json!(mm(drill.x));
                }
                shape
            }
            _ => {
                let Some(points) = self.polygon_of(pad, id) else { return self.report.dropped("plated pad shape without a Circuit JSON equivalent", id) };
                if props.shape != PadShape::Custom {
                    self.report.changed("plated pad exported as a polygon pad", id);
                }
                let outline: Vec<Value> = points.iter().map(|p| {
                    let (px, py) = self.xy(*p);
                    json!({ "x": px - hx, "y": py - hy })
                }).collect();
                let mut shape = json!({ "shape": "hole_with_polygon_pad", "x": hx, "y": hy, "pad_outline": outline });
                if slot {
                    shape["hole_shape"] = json!(if angle == 0.0 { "pill" } else { "rotated_pill" });
                    shape["hole_width"] = json!(mm(drill.x));
                    shape["hole_height"] = json!(mm(drill.y));
                    shape["ccw_rotation"] = json!((angle != 0.0).then_some(angle));
                } else {
                    shape["hole_shape"] = json!("circle");
                    shape["hole_diameter"] = json!(mm(drill.x));
                }
                shape
            }
        };
        fields.extend(geometry.as_object().expect("geometry is an object").iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())));
        self.push("pcb_plated_hole", Value::Object(fields));
    }

    fn part(&mut self, footprint: &Footprint, component: &str) -> String {
        let id = self.next_id("source_component");
        let mut part = json!({ "type": "source_component", "source_component_id": id, "name": footprint.field(FieldId::Reference).text.base.text, "display_value": footprint.field(FieldId::Value).text.base.text });
        for field in footprint.fields.iter().filter(|f| !matches!(f.id, FieldId::Reference | FieldId::Value)) {
            let value = &field.text.base.text;
            if value.is_empty() {
                continue;
            }
            let name = field.name();
            let typed = if TEXT_FIELDS.contains(&name.as_str()) {
                Some(json!(value))
            } else if NUMBER_FIELDS.contains(&name.as_str()) {
                value.parse::<f64>().ok().map(|n| json!(n))
            } else if FLAG_FIELDS.contains(&name.as_str()) {
                value.parse::<bool>().ok().map(|b| json!(b))
            } else {
                None
            };
            match typed {
                Some(typed) => part[name] = typed,
                None => self.report.add(super::Category::Field, format!("footprint field {name}"), component),
            }
        }
        let kind = part["ftype"].as_str().unwrap_or_default().to_owned();
        let needed: &[&str] = match kind.as_str() {
            "" => &["ftype"],
            "simple_resistor" => &["resistance"],
            "simple_capacitor" => &["capacitance"],
            "simple_inductor" => &["inductance"],
            "simple_potentiometer" => &["max_resistance"],
            "simple_crystal" => &["frequency"],
            "simple_pin_header" => &["pin_count"],
            "simple_transistor" => &["transistor_type"],
            "simple_mosfet" => &["channel_type", "mosfet_mode"],
            _ => &[],
        };
        if needed.iter().any(|key| part.get(key).is_none()) {
            part["ftype"] = json!("simple_chip");
            self.report.changed("source_component without the values its ftype needs was exported as simple_chip", component);
        }
        self.elements.push(part);
        id
    }

    pub fn footprint(&mut self, footprint: &Footprint) {
        let reference = footprint.field(FieldId::Reference).text.base.text.clone();
        let source = self.part(footprint, &reference);
        let component = self.next_id("pcb_component");
        let mut low: Option<V2> = None;
        let mut high: Option<V2> = None;
        for pad in &footprint.pads {
            let props = &pad.padstack.copper_layer(F_CU).shape;
            let turn = pad.padstack.orientation.degrees().to_radians();
            let (w, h) = (f64::from(props.size.x) / 2.0, f64::from(props.size.y) / 2.0);
            let half = V2 { x: (w * turn.cos().abs() + h * turn.sin().abs()).round() as i32, y: (w * turn.sin().abs() + h * turn.cos().abs()).round() as i32 };
            let centre = pad.shape_pos(F_CU);
            let (a, b) = (centre - half, centre + half);
            low = Some(low.map_or(a, |l| V2 { x: l.x.min(a.x), y: l.y.min(a.y) }));
            high = Some(high.map_or(b, |h| V2 { x: h.x.max(b.x), y: h.y.max(b.y) }));
        }
        let size = low.zip(high).map_or(V2::default(), |(a, b)| b - a);
        let fields = json!({
            "type": "pcb_component",
            "pcb_component_id": component,
            "source_component_id": source,
            "center": self.point(footprint.pos),
            "footprint_origin": self.point(footprint.pos),
            "layer": side(footprint.layer),
            "rotation": footprint.orient.degrees(),
            "width": mm(size.x),
            "height": mm(size.y),
            "do_not_place": footprint.attributes & FP_DNP != 0,
            "metadata": { "kicad_footprint": { "footprintName": footprint.fpid.format() } },
        });
        self.elements.push(fields);
        let mut ports: BTreeMap<(&str, i32), String> = BTreeMap::new();
        for pad in &footprint.pads {
            let id = format!("{reference} pad {}", pad.number);
            if pad.padstack.mode != PadstackMode::Normal {
                self.report.changed("pad with different shapes by layer: the front shape is used", id.as_str());
            }
            let mut base = Map::new();
            base.insert("pcb_component_id".to_owned(), json!(component));
            if !pad.number.is_empty() && pad.attribute != PadAttrib::Npth && !pad.is_aperture_pad() {
                let port = match ports.get(&(pad.number.as_str(), pad.net)) {
                    Some(port) => port.clone(),
                    None => {
                        let port = self.next_id("source_port");
                        let name = if pad.pin_function.is_empty() { &pad.number } else { &pad.pin_function };
                        let mut element = json!({ "type": "source_port", "source_port_id": port, "source_component_id": source, "name": name, "port_hints": [pad.number] });
                        if let Ok(number) = pad.number.parse::<u32>() {
                            element["pin_number"] = json!(number);
                        }
                        self.elements.push(element);
                        ports.insert((&pad.number, pad.net), port.clone());
                        port
                    }
                };
                if pad.net > 0 {
                    let listed = self.net_ports.entry(pad.net).or_default();
                    if !listed.contains(&port) {
                        listed.push(port.clone());
                    }
                }
                let (x, y) = self.xy(pad.pos);
                let layers: Vec<String> = self.board.enabled_layers.cu_stack().into_iter().filter(|l| pad.padstack.layer_set.contains(*l)).filter_map(|l| self.copper_name(l)).collect();
                let pcb_port = self.push("pcb_port", json!({ "source_port_id": port, "pcb_component_id": component, "x": x, "y": y, "layers": layers }));
                base.insert("pcb_port_id".to_owned(), json!(pcb_port));
                base.insert("port_hints".to_owned(), json!([pad.number]));
            } else if pad.net > 0 {
                self.report.dropped("net of a pad without a number", id.as_str());
            }
            match pad.attribute {
                PadAttrib::Pth | PadAttrib::Npth => self.drilled_pad(pad, &base, &id),
                PadAttrib::Smd | PadAttrib::Conn => self.surface_pad(pad, &base, &id),
            }
        }
        for field in &footprint.fields {
            if field.text.base.visible && !field.text.base.text.is_empty() {
                self.lettering(&field.text, Some(&component));
            }
        }
        for drawing in &footprint.drawings {
            self.drawing(drawing, Some(&component));
        }
        for zone in &footprint.zones {
            self.zone(zone);
        }
        if !footprint.points.is_empty() || !footprint.groups.is_empty() {
            self.report.dropped("footprint points and groups", reference.as_str());
        }
    }

    fn lettering(&mut self, text: &Text, component: Option<&str>) {
        let kind = match family(text.layer) {
            Some("silkscreen") => "pcb_silkscreen_text",
            Some("fabrication_note") => "pcb_fabrication_note_text",
            Some("note") => "pcb_note_text",
            _ => return self.report.dropped(format!("text on layer {}", self.board.layer_name(text.layer)), text.uuid.to_string()),
        };
        let v = match text.base.v_align {
            VAlign::Top => "top",
            VAlign::Bottom => "bottom",
            _ => "center",
        };
        let h = match text.base.h_align {
            HAlign::Left => "left",
            HAlign::Right => "right",
            _ => "center",
        };
        let alignment = match (v, h) {
            ("center", "center") => "center".to_owned(),
            (v, h) if kind != "pcb_silkscreen_text" && (v == "center" || h == "center") => {
                self.report.changed(format!("text anchor {v}_{h} of a fabrication or comment text exported as center"), text.uuid.to_string());
                "center".to_owned()
            }
            (v, h) => format!("{v}_{h}"),
        };
        if text.base.text.contains("${") {
            self.report.changed("text variables are exported unexpanded", text.uuid.to_string());
        }
        let mut fields = json!({
            "pcb_component_id": component.unwrap_or(""),
            "text": text.base.text,
            "layer": side(text.layer),
            "font_size": mm(text.base.size.y),
            "anchor_position": self.point(text.base.pos),
            "anchor_alignment": alignment,
        });
        if kind == "pcb_silkscreen_text" {
            fields["ccw_rotation"] = json!(text.base.angle.degrees());
            fields["is_mirrored"] = json!(text.base.mirrored);
            fields["is_knockout"] = json!(text.knockout);
        } else if !text.base.angle.is_zero() {
            self.report.changed("rotation of a fabrication or comment text", text.uuid.to_string());
        }
        self.push(kind, fields);
    }

    fn shape(&mut self, shape: &Shape, component: Option<&str>) {
        let id = shape.uuid.to_string();
        if shape.layer == EDGE_CUTS {
            return;
        }
        let base = &shape.base;
        let filled = !matches!(base.fill, FillType::NoFill);
        let width = mm(base.stroke.width);
        if matches!(shape.layer, F_PASTE | B_PASTE) {
            let geometry = match base.shape {
                ShapeType::Circle if filled => {
                    let (x, y) = self.xy(base.start);
                    let radius = f64::from(base.end.x - base.start.x).hypot(f64::from(base.end.y - base.start.y)) / 1e6;
                    json!({ "shape": "circle", "x": x, "y": y, "radius": radius })
                }
                ShapeType::Poly if filled && base.poly.first().is_some_and(|p| p.len() == 1) => json!({ "shape": "polygon", "points": self.points(&base.poly[0][0].points) }),
                _ => return self.report.dropped("drawing on a paste layer", id),
            };
            let mut fields = geometry;
            fields["layer"] = json!(side(shape.layer));
            fields["pcb_component_id"] = json!(component);
            self.push("pcb_solder_paste", fields);
            return;
        }
        let Some(family) = family(shape.layer) else { return self.report.dropped(format!("drawing on layer {}", self.board.layer_name(shape.layer)), id) };
        if shape.net > 0 {
            self.report.dropped("net of a drawn shape", id.as_str());
        }
        let owner = json!(component.unwrap_or(""));
        let layer = json!(side(shape.layer));
        let points: Vec<V2> = match base.shape {
            ShapeType::Segment => vec![base.start, base.end],
            ShapeType::Rectangle => {
                let centre = V2 { x: base.start.x + (base.end.x - base.start.x) / 2, y: base.start.y + (base.end.y - base.start.y) / 2 };
                if family == "note" || family == "silkscreen" || family == "courtyard" || family == "fabrication_note" {
                    let mut fields = json!({ "pcb_component_id": owner, "layer": layer, "center": self.point(centre), "width": mm((base.end.x - base.start.x).abs()), "height": mm((base.end.y - base.start.y).abs()) });
                    if family != "courtyard" {
                        fields["stroke_width"] = json!(width);
                        fields["is_filled"] = json!(filled);
                    }
                    let kind = match family {
                        "silkscreen" => "pcb_silkscreen_rect",
                        "fabrication_note" => "pcb_fabrication_note_rect",
                        "courtyard" => "pcb_courtyard_rect",
                        _ => "pcb_note_rect",
                    };
                    self.push(kind, fields);
                }
                return;
            }
            ShapeType::Circle => {
                let radius = f64::from(base.end.x - base.start.x).hypot(f64::from(base.end.y - base.start.y));
                let centre = base.start;
                match family {
                    "silkscreen" | "courtyard" => {
                        let mut fields = json!({ "pcb_component_id": owner, "layer": layer, "center": self.point(centre), "radius": radius / 1e6 });
                        if family == "silkscreen" {
                            fields["stroke_width"] = json!(width);
                            fields["is_filled"] = json!(filled);
                        }
                        self.push(if family == "silkscreen" { "pcb_silkscreen_circle" } else { "pcb_courtyard_circle" }, fields);
                        return;
                    }
                    _ => {
                        self.report.changed("circle exported as a polyline", id.as_str());
                        (0..=72).map(|i| {
                            let turn = f64::from(i * 5).to_radians();
                            centre + V2 { x: (radius * turn.cos()).round() as i32, y: (radius * turn.sin()).round() as i32 }
                        }).collect()
                    }
                }
            }
            ShapeType::Arc => {
                self.report.changed("arc exported as a polyline", id.as_str());
                crate::pcb::polyline::ShapeArc::new(base.start, base.arc_mid(), base.end).convert_to_polyline(POLYGON_ERROR)
            }
            ShapeType::Poly => {
                let Some([outline]) = base.poly.first().map(Vec::as_slice) else { return self.report.dropped("polygon drawing with holes", id) };
                if filled {
                    self.report.changed("filled polygon drawing exported as its outline", id.as_str());
                }
                let mut points = outline.points.clone();
                points.extend(outline.points.first().copied());
                points
            }
            ShapeType::Bezier | ShapeType::Ellipse | ShapeType::EllipseArc => return self.report.dropped("curve drawing", id),
        };
        let route = self.points(&points);
        let (kind, fields) = match family {
            "silkscreen" => ("pcb_silkscreen_path", json!({ "pcb_component_id": owner, "layer": layer, "route": route, "stroke_width": width })),
            "fabrication_note" => ("pcb_fabrication_note_path", json!({ "pcb_component_id": owner, "layer": layer, "route": route, "stroke_width": width })),
            "courtyard" => ("pcb_courtyard_outline", json!({ "pcb_component_id": owner, "layer": layer, "outline": route })),
            _ => ("pcb_note_path", json!({ "pcb_component_id": owner, "layer": layer, "route": route, "stroke_width": width })),
        };
        self.push(kind, fields);
    }

    pub fn drawing(&mut self, drawing: &Drawing, component: Option<&str>) {
        match drawing {
            Drawing::Shape(shape) => self.shape(shape, component),
            Drawing::Text(text) => self.lettering(text, component),
            _ => self.report.dropped("dimension, image, table, text box, barcode or target", drawing.uuid().to_string()),
        }
    }

    pub fn zone(&mut self, zone: &Zone) {
        let id = if zone.name.is_empty() { zone.uuid.to_string() } else { zone.name.clone() };
        let layers: Vec<PcbLayerId> = self.board.enabled_layers.cu_stack().into_iter().filter(|l| zone.layers.contains(*l)).collect();
        if zone.layers.without(Lset::all_cu()).any() {
            self.report.dropped("zone on a non-copper layer", id.as_str());
        }
        if zone.is_rule_area {
            let Some(outline) = zone.outline.first().filter(|_| !layers.is_empty()) else { return self.report.dropped("rule area without a copper layer", id) };
            if zone.outline.len() > 1 {
                self.report.changed("rule area holes are not exported", id.as_str());
            }
            let names: Vec<String> = layers.iter().filter_map(|l| self.copper_name(*l)).collect();
            let p = &outline.points;
            let square = p.len() == 4 && (0..4).all(|i| p[i].x == p[(i + 1) % 4].x || p[i].y == p[(i + 1) % 4].y);
            let mut fields = if square {
                let centre = V2 { x: p[0].x + (p[2].x - p[0].x) / 2, y: p[0].y + (p[2].y - p[0].y) / 2 };
                json!({ "shape": "rect", "center": self.point(centre), "width": mm((p[2].x - p[0].x).abs()), "height": mm((p[2].y - p[0].y).abs()) })
            } else {
                self.report.changed("rule area exported as an outline keepout, which a reader may take as a stroked line", id.as_str());
                json!({ "shape": "outline", "outline": self.points(p), "stroke_width": 0 })
            };
            fields["layers"] = json!(names);
            fields["allow_traces"] = json!(!zone.do_not_allow_tracks && !zone.do_not_allow_vias);
            fields["allow_placements"] = json!(!zone.do_not_allow_footprints && !zone.do_not_allow_pads);
            if zone.do_not_allow_tracks != zone.do_not_allow_vias || zone.do_not_allow_pads != zone.do_not_allow_footprints {
                self.report.changed("rule area permissions are coarser in Circuit JSON", id.as_str());
            }
            self.push("pcb_keepout", fields);
            return;
        }
        let mut exported = false;
        for layer in layers {
            let Some(fill) = zone.fills.get(&layer) else { continue };
            let Some(name) = self.copper_name(layer) else {
                self.report.dropped("zone fill on a copper layer Circuit JSON cannot name", id.as_str());
                continue;
            };
            for outline in &fill.outlines {
                let fields = json!({ "shape": "polygon", "layer": name, "source_net_id": net_id(zone.net), "points": self.points(&outline.points), "covered_with_solder_mask": true });
                self.push("pcb_copper_pour", fields);
                exported = true;
            }
        }
        if exported {
            self.report.changed("zone exported as its filled copper only; outline and fill rules are not carried", id);
        } else if zone.fills.values().all(|fill| fill.outlines.is_empty()) {
            self.report.dropped("zone without a fill: fill the zones before the export", id);
        }
    }
}
