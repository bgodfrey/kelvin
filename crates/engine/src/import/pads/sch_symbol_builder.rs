// Port of KiCad 10.0.8 eeschema/sch_io/pads/pads_sch_symbol_builder.cpp: the library symbols of PADS Logic decals and
// part types.

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::common::{FillType, Stroke};
use crate::sch::format::mils_to_iu;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinOrientation, PinShape, PinType as LibPinType};
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::text::Text;

use super::common::pads_line_style_to_kicad;
use super::pcb_io_pads::from_utf8;
use super::sch_parser::parse_pin_type_char;
use super::sch_types::*;

const PADS_SCH_TEXT_HEIGHT_SCALE: f64 = 0.50;
const PADS_SCH_TEXT_WIDTH_SCALE: f64 = 0.46;

pub struct PadsSchSymbolBuilder<'a> {
    params: &'a Parameters,
    symbol_cache: BTreeMap<String, LibSymbol>,
}

impl<'a> PadsSchSymbolBuilder<'a> {
    pub fn new(params: &'a Parameters) -> PadsSchSymbolBuilder<'a> {
        PadsSchSymbolBuilder { params, symbol_cache: BTreeMap::new() }
    }

    fn to_kicad_units(&self, pads_value: f64) -> i32 {
        mils_to_iu(pads_value as i32 as f64)
    }

    pub fn build_symbol(&self, symbol_def: &SymbolDef) -> LibSymbol {
        let mut lib_symbol = LibSymbol::new(&from_utf8(&symbol_def.name));
        self.add_graphics(&mut lib_symbol, symbol_def, None);
        for pin in &symbol_def.pins {
            let sch_pin = self.create_pin(pin);
            lib_symbol.items.push(LibItem::Pin(sch_pin));
            lib_symbol.sort_items();
        }
        self.add_texts(&mut lib_symbol, symbol_def, None);
        lib_symbol.show_pin_numbers = false;
        lib_symbol.show_pin_names = false;
        lib_symbol
    }

    pub fn get_or_create_symbol(&mut self, symbol_def: &SymbolDef) -> &LibSymbol {
        if !self.symbol_cache.contains_key(&symbol_def.name) {
            let symbol = self.build_symbol(symbol_def);
            self.symbol_cache.insert(symbol_def.name.clone(), symbol);
        }
        &self.symbol_cache[&symbol_def.name]
    }

    pub fn build_multi_unit_symbol(&self, part_type: &ParttypeDef, symbol_defs: &[SymbolDef]) -> LibSymbol {
        let mut sym_def_by_name: BTreeMap<&str, &SymbolDef> = BTreeMap::new();
        for sd in symbol_defs {
            sym_def_by_name.insert(&sd.name, sd);
        }

        let gate_count = part_type.gates.len() as i32;
        let mut lib_symbol = LibSymbol::new(&from_utf8(&part_type.name));
        lib_symbol.set_unit_count(gate_count, false);
        lib_symbol.units_locked = true;

        for (gi, gate) in part_type.gates.iter().enumerate() {
            let unit = gi as i32 + 1;
            let decal_name = gate.decal_names.first().map(String::as_str).unwrap_or("");
            let Some(sym_def) = sym_def_by_name.get(decal_name) else { continue };

            self.add_graphics(&mut lib_symbol, sym_def, Some(unit));
            for (p, base) in sym_def.pins.iter().enumerate() {
                let mut pin = base.clone();
                if let Some(gate_pin) = gate.pins.get(p) {
                    pin.name = gate_pin.pin_name.clone();
                    pin.number = gate_pin.pin_id.clone();
                    if gate_pin.pin_type != 0 {
                        pin.pin_type = parse_pin_type_char(gate_pin.pin_type);
                    }
                }
                let mut sch_pin = self.create_pin(&pin);
                sch_pin.unit = unit;
                lib_symbol.items.push(LibItem::Pin(sch_pin));
                lib_symbol.sort_items();
            }
            self.add_texts(&mut lib_symbol, sym_def, Some(unit));
        }

        lib_symbol.show_pin_numbers = true;
        lib_symbol.show_pin_names = true;
        lib_symbol
    }

    pub fn get_or_create_multi_unit_symbol(&mut self, part_type: &ParttypeDef, symbol_defs: &[SymbolDef]) -> &LibSymbol {
        let cache_key = format!("parttype:{}", part_type.name);
        if !self.symbol_cache.contains_key(&cache_key) {
            let symbol = self.build_multi_unit_symbol(part_type, symbol_defs);
            self.symbol_cache.insert(cache_key.clone(), symbol);
        }
        &self.symbol_cache[&cache_key]
    }

    pub fn get_or_create_part_type_symbol(&mut self, part_type: &ParttypeDef, symbol_def: &SymbolDef) -> Option<&LibSymbol> {
        let cache_key = format!("{}:{}", part_type.name, symbol_def.name);
        if self.symbol_cache.contains_key(&cache_key) {
            return Some(&self.symbol_cache[&cache_key]);
        }
        if part_type.gates.is_empty() {
            return None;
        }

        let mut lib_symbol = LibSymbol::new(&from_utf8(&symbol_def.name));
        self.add_graphics(&mut lib_symbol, symbol_def, None);

        let gate = &part_type.gates[0];
        for (p, base) in symbol_def.pins.iter().enumerate() {
            let mut pin = base.clone();
            if let Some(gate_pin) = gate.pins.get(p) {
                pin.name = gate_pin.pin_name.clone();
                pin.number = gate_pin.pin_id.clone();
                if gate_pin.pin_type != 0 {
                    pin.pin_type = parse_pin_type_char(gate_pin.pin_type);
                }
            }
            lib_symbol.items.push(LibItem::Pin(self.create_pin(&pin)));
            lib_symbol.sort_items();
        }
        self.add_texts(&mut lib_symbol, symbol_def, None);

        let has_pin_names = gate.pins.iter().any(|pin| !pin.pin_name.is_empty());
        lib_symbol.show_pin_numbers = has_pin_names;
        lib_symbol.show_pin_names = has_pin_names;

        self.symbol_cache.insert(cache_key.clone(), lib_symbol);
        Some(&self.symbol_cache[&cache_key])
    }

    pub fn build_multi_unit_connector_symbol(&self, part_type: &ParttypeDef, symbol_def: &SymbolDef, pin_numbers: &[String]) -> LibSymbol {
        let unit_count = pin_numbers.len() as i32;
        let mut lib_symbol = LibSymbol::new(&from_utf8(&part_type.name));
        lib_symbol.set_unit_count(unit_count, false);
        lib_symbol.units_locked = true;

        let mut pt_pin_by_id: BTreeMap<&str, &ParttypePin> = BTreeMap::new();
        if let Some(gate) = part_type.gates.first() {
            for pt_pin in &gate.pins {
                pt_pin_by_id.insert(&pt_pin.pin_id, pt_pin);
            }
        }

        for (u, pin_number) in pin_numbers.iter().enumerate() {
            let unit = u as i32 + 1;
            self.add_graphics(&mut lib_symbol, symbol_def, Some(unit));

            if let Some(first) = symbol_def.pins.first() {
                let mut pin = first.clone();
                pin.number = pin_number.clone();
                if let Some(pt_pin) = pt_pin_by_id.get(pin_number.as_str()) {
                    if pt_pin.pin_type != 0 {
                        pin.pin_type = parse_pin_type_char(pt_pin.pin_type);
                    }
                    if !pt_pin.pin_name.is_empty() {
                        pin.name = pt_pin.pin_name.clone();
                    }
                }
                let mut sch_pin = self.create_pin(&pin);
                sch_pin.unit = unit;
                lib_symbol.items.push(LibItem::Pin(sch_pin));
                lib_symbol.sort_items();
            }
            self.add_texts(&mut lib_symbol, symbol_def, Some(unit));
        }

        lib_symbol.show_pin_numbers = true;
        lib_symbol.show_pin_names = false;
        lib_symbol
    }

    pub fn get_or_create_multi_unit_connector_symbol(&mut self, part_type: &ParttypeDef, symbol_def: &SymbolDef, pin_numbers: &[String], cache_key: &str) -> &LibSymbol {
        if !self.symbol_cache.contains_key(cache_key) {
            let symbol = self.build_multi_unit_connector_symbol(part_type, symbol_def, pin_numbers);
            self.symbol_cache.insert(cache_key.to_string(), symbol);
        }
        &self.symbol_cache[cache_key]
    }

    pub fn get_symbol(&self, name: &str) -> Option<&LibSymbol> {
        self.symbol_cache.get(name)
    }

    pub fn add_hidden_power_pins_cached(&mut self, cache_key: &str, sigpins: &[ParttypeSigpin]) {
        if let Some(mut symbol) = self.symbol_cache.remove(cache_key) {
            self.add_hidden_power_pins(&mut symbol, sigpins);
            self.symbol_cache.insert(cache_key.to_string(), symbol);
        }
    }

    pub fn add_hidden_power_pins(&self, symbol: &mut LibSymbol, sigpins: &[ParttypeSigpin]) {
        let mut existing_pins: BTreeSet<String> = symbol
            .items
            .iter()
            .filter_map(|item| match item {
                LibItem::Pin(pin) => Some(pin.number.clone()),
                _ => None,
            })
            .collect();

        for sp in sigpins {
            let pin_num = from_utf8(&sp.pin_number);
            if existing_pins.contains(&pin_num) {
                continue;
            }
            let mut pin = Pin::new();
            pin.set_number(&pin_num);
            pin.set_name(&from_utf8(&sp.net_name));
            pin.kind = LibPinType::PowerIn;
            pin.visible = false;
            pin.length = 0;
            pin.position = V2::ZERO;
            pin.shape = PinShape::Line;
            symbol.items.push(LibItem::Pin(pin));
            symbol.sort_items();
            existing_pins.insert(pin_num);
        }
    }

    fn add_graphics(&self, symbol: &mut LibSymbol, symbol_def: &SymbolDef, unit: Option<i32>) {
        for graphic in &symbol_def.graphics {
            for mut shape in self.create_shapes(graphic) {
                if let Some(unit) = unit {
                    shape.unit = unit;
                }
                symbol.items.push(LibItem::Shape(shape));
                symbol.sort_items();
            }
        }
    }

    fn add_texts(&self, symbol: &mut LibSymbol, symbol_def: &SymbolDef, unit: Option<i32>) {
        for text in &symbol_def.texts {
            if text.content.is_empty() {
                continue;
            }
            let mut sch_text = Text::new(Kiid::random());
            sch_text.text.text = from_utf8(&text.content);
            sch_text.text.pos = V2::new(self.to_kicad_units(text.position.x), -self.to_kicad_units(text.position.y));

            if text.size > 0.0 {
                let scaled_size = self.to_kicad_units(text.size);
                let char_height = (scaled_size as f64 * PADS_SCH_TEXT_HEIGHT_SCALE) as i32;
                let char_width = (scaled_size as f64 * PADS_SCH_TEXT_WIDTH_SCALE) as i32;
                sch_text.text.set_text_size(V2::new(char_width, char_height), true);
            }
            if text.rotation != 0.0 {
                sch_text.text.angle = text.rotation;
            }
            if let Some(unit) = unit {
                sch_text.unit = unit;
            }
            symbol.items.push(LibItem::Text(sch_text));
            symbol.sort_items();
        }
    }

    fn point(&self, x: f64, y: f64) -> V2 {
        V2::new(self.to_kicad_units(x), -self.to_kicad_units(y))
    }

    fn line_width(&self, graphic: &SymbolGraphic) -> i32 {
        let width = self.to_kicad_units(graphic.line_width);
        if width == 0 {
            self.to_kicad_units(self.params.line_width)
        } else {
            width
        }
    }

    fn create_shape(&self, graphic: &SymbolGraphic) -> Option<Shape> {
        let mut shape = match graphic.graphic_type {
            GraphicType::Line | GraphicType::Polyline => {
                if graphic.points.iter().any(|pt| pt.arc.is_some()) {
                    return None;
                }
                let mut shape = Shape::new(ShapeKind::Poly, Kiid::random());
                for pt in &graphic.points {
                    shape.points.push(self.point(pt.coord.x, pt.coord.y));
                }
                shape
            }
            GraphicType::Rectangle => {
                let mut shape = Shape::new(ShapeKind::Rectangle, Kiid::random());
                if graphic.points.len() >= 2 {
                    shape.start = self.point(graphic.points[0].coord.x, graphic.points[0].coord.y);
                    shape.end = self.point(graphic.points[1].coord.x, graphic.points[1].coord.y);
                }
                shape
            }
            GraphicType::Circle => {
                let mut shape = Shape::new(ShapeKind::Circle, Kiid::random());
                let center = self.point(graphic.center.x, graphic.center.y);
                let radius = self.to_kicad_units(graphic.radius);
                shape.start = center;
                shape.end = V2::new(center.x + radius, center.y);
                shape
            }
            GraphicType::Arc => {
                let mut shape = Shape::new(ShapeKind::Arc, Kiid::random());
                let center = self.point(graphic.center.x, graphic.center.y);
                let radius = self.to_kicad_units(graphic.radius) as f64;
                let start_angle = graphic.start_angle * std::f64::consts::PI / 180.0;
                let end_angle = graphic.end_angle * std::f64::consts::PI / 180.0;
                shape.start = V2::new((center.x as f64 + radius * start_angle.cos()) as i32, (center.y as f64 - radius * start_angle.sin()) as i32);
                shape.end = V2::new((center.x as f64 + radius * end_angle.cos()) as i32, (center.y as f64 - radius * end_angle.sin()) as i32);
                shape.arc_center = center;
                shape
            }
        };

        shape.stroke = Stroke::new(self.line_width(graphic), pads_line_style_to_kicad(graphic.line_style));
        if graphic.filled {
            shape.fill.kind = FillType::Outline;
        }
        Some(shape)
    }

    fn create_shapes(&self, graphic: &SymbolGraphic) -> Vec<Shape> {
        if let Some(single) = self.create_shape(graphic) {
            return vec![single];
        }

        let line_width = self.line_width(graphic);
        let line_style = pads_line_style_to_kicad(graphic.line_style);
        let mut result = Vec::new();

        for pair in graphic.points.windows(2) {
            let (cur, next) = (&pair[0], &pair[1]);
            let start_pt = self.point(cur.coord.x, cur.coord.y);
            let end_pt = self.point(next.coord.x, next.coord.y);

            let mut shape = if let Some(ad) = &cur.arc {
                let cx = (ad.bbox_x1 + ad.bbox_x2) / 2.0;
                let cy = (ad.bbox_y1 + ad.bbox_y2) / 2.0;
                let center = self.point(cx, cy);

                let sx = (start_pt.x - center.x) as f64;
                let sy = (start_pt.y - center.y) as f64;
                let ex = (end_pt.x - center.x) as f64;
                let ey = (end_pt.y - center.y) as f64;
                let radius = (sx * sx + sy * sy).sqrt();

                let mx = sx + ex;
                let my = sy + ey;
                let mlen = (mx * mx + my * my).sqrt();

                let mut mid_pt = if mlen > 0.001 {
                    V2::new(center.x + (radius * mx / mlen) as i32, center.y + (radius * my / mlen) as i32)
                } else {
                    V2::new(center.x + (-sy * radius / radius.max(1.0)) as i32, center.y + (sx * radius / radius.max(1.0)) as i32)
                };

                if ad.angle.abs() > 1800.0 {
                    mid_pt = V2::new(2 * center.x - mid_pt.x, 2 * center.y - mid_pt.y);
                }

                let mut arc = Shape::new(ShapeKind::Arc, Kiid::random());
                arc.set_arc_geometry(start_pt, mid_pt, end_pt);
                arc
            } else {
                if start_pt == end_pt {
                    continue;
                }
                let mut line = Shape::new(ShapeKind::Poly, Kiid::random());
                line.points.push(start_pt);
                line.points.push(end_pt);
                line
            };

            shape.stroke = Stroke::new(line_width, line_style);
            if graphic.filled {
                shape.fill.kind = FillType::Outline;
            }
            result.push(shape);
        }
        result
    }

    fn create_pin(&self, pads_pin: &SymbolPin) -> Pin {
        let mut pin = Pin::new();
        pin.set_name(&from_utf8(&pads_pin.name));
        pin.set_number(&from_utf8(&pads_pin.number));
        pin.position = self.point(pads_pin.position.x, pads_pin.position.y);
        pin.length = self.to_kicad_units(pads_pin.length);

        let is_vertical_decal = pads_pin.pin_decal_name.contains("VRT");
        let angle = pads_pin.rotation as i32 % 360;
        pin.orientation = if is_vertical_decal {
            if pads_pin.side == 2 {
                PinOrientation::Up
            } else {
                PinOrientation::Down
            }
        } else if (45..135).contains(&angle) {
            if pads_pin.side >= 2 {
                PinOrientation::Down
            } else {
                PinOrientation::Up
            }
        } else if (225..315).contains(&angle) {
            if pads_pin.side >= 2 {
                PinOrientation::Up
            } else {
                PinOrientation::Down
            }
        } else if (135..225).contains(&angle) {
            if pads_pin.side & 1 != 0 {
                PinOrientation::Right
            } else {
                PinOrientation::Left
            }
        } else if pads_pin.side & 1 != 0 {
            PinOrientation::Left
        } else {
            PinOrientation::Right
        };

        pin.kind = map_pin_type(pads_pin.pin_type);
        pin.shape = if pads_pin.inverted {
            PinShape::Inverted
        } else if pads_pin.clock {
            PinShape::Clock
        } else {
            PinShape::Line
        };

        let pin_text_size = mils_to_iu(50.0);
        pin.number_text_size = pin_text_size;
        pin.name_text_size = pin_text_size;
        pin
    }
}

fn map_pin_type(pads_type: PinType) -> LibPinType {
    match pads_type {
        PinType::Input => LibPinType::Input,
        PinType::Output => LibPinType::Output,
        PinType::Bidirectional => LibPinType::Bidi,
        PinType::Tristate => LibPinType::TriState,
        PinType::OpenCollector => LibPinType::OpenCollector,
        PinType::OpenEmitter => LibPinType::OpenEmitter,
        PinType::Power => LibPinType::PowerIn,
        PinType::Passive => LibPinType::Passive,
        PinType::Unspecified => LibPinType::Unspecified,
    }
}
