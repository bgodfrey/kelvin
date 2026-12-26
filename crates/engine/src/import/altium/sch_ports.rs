// Port of KiCad 10.0.8 eeschema/sch_io/altium/sch_io_altium.cpp: ParsePort, ParsePortHelper, ParseHarnessPort, ParseNoERC,
// ParseNetLabel, ParseBus, ParseWire, ParseJunction, ParseBusEntry, ParseImage, ParseHarnessConnector,
// ParseHarnessEntry, ParseHarnessType, and eeschema/sch_screen.cpp SCH_SCREEN::IsTerminalPoint.

use std::io::Read;

use flate2::read::ZlibDecoder;

use crate::geom::box2::Box2I;
use crate::geom::trigo::test_segment_hit;
use crate::geom::{V2, V2L};
use crate::kiid::Kiid;
use crate::sch::bounding_box::junction_radius;
use crate::sch::common::{Color, LineStyle, Stroke};
use crate::sch::format::mils_to_iu;
use crate::sch::items::{png_ppi, Bitmap, BusEntry, Junction, Line, LineLayer, NoConnect};
use crate::sch::label::{set_spin_style, Label, LabelKind, LabelShape, SpinStyle};
use crate::sch::screen::SchItem;
use crate::sch::transform::label_autoplace_fields;
use crate::sch::wires::{bus_entry_end, line_hit_test};

use super::parser_sch::{
    entry_side, port_iotype, port_style, AschBus, AschBusEntry, AschHarnessConnector, AschHarnessEntry, AschHarnessType, AschImage,
    AschJunction, AschNetLabel, AschNoErc, AschPort, AschStorageFile,
};
use super::props_utils::Props;
use super::sch_helpers::set_text_positioning;
use super::sch_loader::{HarnessPort, SchLoader, Sev};

fn wire_line(layer: LineLayer, start: V2, end: V2, width: i32) -> SchItem {
    SchItem::Line(Line { endings: Default::default(), layer, start, end, stroke: Stroke::new(width, LineStyle::Default), uuid: Kiid::random() })
}

fn horizontal_style(style: i32) -> bool {
    !matches!(style, port_style::NONE_VERTICAL | port_style::TOP | port_style::BOTTOM | port_style::TOP_BOTTOM)
}

impl SchLoader<'_> {
    pub fn is_terminal_point(&self, screen: usize, position: V2, layer: LineLayer) -> bool {
        let items = &self.screens[screen].screen.items;
        let line_on = |wanted: LineLayer| {
            items.iter().any(|item| matches!(item, SchItem::Line(line) if line.layer == wanted && line_hit_test(line, position, 1)))
        };
        let sheet_pin = || {
            items.iter().any(|item| matches!(item, SchItem::Sheet(sheet) if sheet.pins.iter().any(|pin| pin.text.pos == position)))
        };
        match layer {
            LineLayer::Bus => line_on(LineLayer::Bus) || sheet_pin(),
            LineLayer::Wire => {
                items.iter().any(|item| match item {
                    SchItem::BusEntry(entry) => test_segment_hit(position, entry.position, bus_entry_end(entry), 1),
                    SchItem::Junction(junction) => {
                        let radius = i64::from(junction_radius(junction, &self.settings)) + 1;
                        let delta = position - junction.position;
                        i64::from(delta.x) * i64::from(delta.x) + i64::from(delta.y) * i64::from(delta.y) <= radius * radius
                    }
                    SchItem::Symbol(symbol) => {
                        let lib = self.symbol_parts.get(&symbol.uuid);
                        crate::sch::wires::symbol_pins(symbol, lib).iter().any(|pin| pin.position == position)
                    }
                    _ => false,
                }) || line_on(LineLayer::Wire)
                    || sheet_pin()
            }
            LineLayer::Notes => line_on(LineLayer::Notes),
        }
    }

    pub fn parse_port(&mut self, port: AschPort) {
        if !port.harness_type.is_empty() {
            self.harness_ports_current_sheet.push(port);
            return;
        }
        self.parse_port_helper(&port);
    }

    pub fn parse_port_helper(&mut self, elem: &AschPort) {
        let start = elem.location + self.sheet_offset;
        let mut end = start;
        if horizontal_style(elem.style) {
            end.x += elem.width;
        } else {
            end.y -= elem.width;
        }

        let screen = self.current_screen();
        let start_is_wire_terminal = self.is_terminal_point(screen, start, LineLayer::Wire);
        let mut start_is_bus_terminal = self.is_terminal_point(screen, start, LineLayer::Bus);
        let end_is_wire_terminal = self.is_terminal_point(screen, end, LineLayer::Wire);
        let mut end_is_bus_terminal = self.is_terminal_point(screen, end, LineLayer::Bus);

        let mut connection_found = start_is_wire_terminal || start_is_bus_terminal || end_is_wire_terminal || end_is_bus_terminal;
        if !connection_found {
            let found = self.harnesses.values().find_map(|harness| {
                if harness.name.to_lowercase() != elem.harness_type.to_lowercase() {
                    return None;
                }
                let bbox = Box2I::new(harness.location, V2L::new(i64::from(harness.size.x), i64::from(harness.size.y))).inflated(10, 10);
                if bbox.contains(start) {
                    Some(true)
                } else if bbox.contains(end) {
                    Some(false)
                } else {
                    None
                }
            });
            match found {
                Some(true) => {
                    start_is_bus_terminal = true;
                    connection_found = true;
                }
                Some(false) => {
                    end_is_bus_terminal = true;
                    connection_found = true;
                }
                None => {}
            }
            if !connection_found {
                self.message(format!("Port {} has no connections.", elem.name), Sev::Warning);
            }
        }

        let start_connected = start_is_wire_terminal || start_is_bus_terminal;
        let position = if start_connected { start } else { end };
        let mut label_name = elem.name.clone();
        if !elem.harness_type.is_empty() {
            label_name.push_str(&format!("{{{}}}", elem.harness_type));
        }

        let mut label = Label::new(LabelKind::Hierarchical);
        label.text.pos = position;
        label.text.text = label_name.clone();
        label.shape = match elem.io_type {
            port_iotype::OUTPUT => LabelShape::Output,
            port_iotype::IO_INPUT => LabelShape::Input,
            port_iotype::BIDI => LabelShape::Bidi,
            _ => LabelShape::Unspecified,
        };
        let spin = match (horizontal_style(elem.style), start_connected) {
            (true, true) => SpinStyle::Right,
            (true, false) => SpinStyle::Left,
            (false, true) => SpinStyle::Up,
            (false, false) => SpinStyle::Bottom,
        };
        set_spin_style(&mut label.text, spin, true);
        label_autoplace_fields(&mut label, &label_name, &self.settings);
        self.append(SchItem::Label(label));

        if start_is_wire_terminal && end_is_wire_terminal {
            self.append(wire_line(LineLayer::Wire, start, end, mils_to_iu(2.0)));
        } else if start_is_bus_terminal && end_is_bus_terminal {
            self.append(wire_line(LineLayer::Bus, start, end, mils_to_iu(2.0)));
        }
    }

    pub fn parse_no_erc(&mut self, elem: &AschNoErc) {
        if elem.is_active && elem.suppress_all {
            let position = elem.location + self.sheet_offset;
            self.append(SchItem::NoConnect(NoConnect { position, uuid: Kiid::random() }));
        }
    }

    pub fn parse_net_label(&mut self, props: &Props) {
        let elem = AschNetLabel::new(props);
        let mut label = Label::new(LabelKind::Local);
        label.text.pos = elem.location + self.sheet_offset;
        label.text.text = elem.text.clone();
        set_text_positioning(&mut label.text, elem.justification, elem.orientation);
        self.append(SchItem::Label(label));
    }

    pub fn parse_bus(&mut self, props: &Props) {
        let elem = AschBus::new(props);
        let offset = self.sheet_offset;
        for &[start, end] in elem.points.array_windows() {
            self.append(wire_line(LineLayer::Bus, start + offset, end + offset, elem.line_width));
        }
    }

    pub fn parse_wire(&mut self, props: &Props) {
        let elem = AschBus::new(props);
        let offset = self.sheet_offset;
        for &[start, end] in elem.points.array_windows() {
            self.append(wire_line(LineLayer::Wire, start + offset, end + offset, 0));
        }
    }

    pub fn parse_junction(&mut self, props: &Props) {
        let elem = AschJunction::new(props);
        let position = elem.location + self.sheet_offset;
        self.append(SchItem::Junction(Junction { position, diameter: 0, color: Color::UNSPECIFIED, uuid: Kiid::random() }));
    }

    pub fn parse_bus_entry(&mut self, props: &Props) {
        let elem = AschBusEntry::new(props);
        let mut entry = BusEntry::new();
        entry.position = elem.location + self.sheet_offset;
        entry.size = elem.corner - elem.location;
        self.append(SchItem::BusEntry(entry));
    }

    fn file_from_storage(&self, filename: &str) -> Option<&AschStorageFile> {
        let mut non_exact = None;
        for file in &self.storage {
            if file.filename.eq_ignore_ascii_case(filename) {
                return Some(file);
            }
            if file.filename.ends_with(filename) {
                non_exact = Some(file);
            }
        }
        non_exact
    }

    pub fn parse_image(&mut self, props: &Props) {
        let elem = AschImage::new(props);
        if let Some(component) = self.components.get(&elem.owner.ownerindex) && component.currentpartid != elem.owner.ownerpartid {
            return;
        }
        let sum = elem.location + elem.corner;
        let center = V2::new(sum.x / 2, sum.y / 2) + self.sheet_offset;

        let data = if elem.embedimage {
            let Some(file) = self.file_from_storage(&elem.filename) else {
                self.message(format!("Embedded file {} not found in storage.", elem.filename), Sev::Error);
                return;
            };
            let mut inflated = Vec::new();
            if ZlibDecoder::new(file.data.as_slice()).read_to_end(&mut inflated).is_err() {
                self.message(format!("Error reading image {}.", elem.filename), Sev::Error);
                return;
            }
            inflated
        } else {
            if !std::path::Path::new(&elem.filename).is_file() {
                self.message(format!("File not found {}.", elem.filename), Sev::Error);
                return;
            }
            match std::fs::read(&elem.filename) {
                Ok(data) => data,
                Err(_) => {
                    self.message(format!("Error reading image {}.", elem.filename), Sev::Error);
                    return;
                }
            }
        };
        let Some((width, height)) = png_size(&data).filter(|_| crate::sch::bitmap_base::loads_in_kicad(&data)) else {
            self.message(format!("Error reading image {}.", elem.filename), Sev::Error);
            return;
        };

        let pixel_size = 254000.0 / 300.0;
        let expected = elem.location - elem.corner;
        let scale_x = (f64::from(expected.x) / (f64::from(width) * pixel_size)).abs();
        let scale_y = (f64::from(expected.y) / (f64::from(height) * pixel_size)).abs();
        let mut bitmap =
            Bitmap { position: center, scale: 1.0, uuid: Kiid::random(), ppi: png_ppi(&data), data, transform_origin_offset: V2::ZERO, rotation: 0.0, opacity: 1.0 };
        bitmap.set_image_scale(scale_x.min(scale_y));
        self.append(SchItem::Bitmap(bitmap));
    }

    pub fn parse_harness_port(&mut self, port: &AschPort) {
        self.parse_port_helper(port);
    }

    pub fn parse_harness_connector(&mut self, index: i32, props: &Props) {
        let elem = AschHarnessConnector::new(props);
        if !self.should_put_item_on_sheet(elem.owner.ownerindex) {
            self.message("Harness connector, belonging to the part is not currently supported.", Sev::Debug);
            return;
        }
        self.harness_entry_parent = index + self.harness_owner_index_offset;
        let pos = elem.location + self.sheet_offset;
        let size = elem.size;
        let place = elem.primary_connection_position;
        let location = match elem.harness_connector_side {
            entry_side::RIGHT => V2::new(pos.x + size.x, pos.y + place),
            entry_side::TOP => V2::new(pos.x + place, pos.y),
            entry_side::BOTTOM => V2::new(pos.x + place, pos.y + size.y),
            _ => V2::new(pos.x, pos.y + place),
        };
        let harness = self.harnesses.entry(self.harness_entry_parent).or_default();
        harness.location = pos;
        harness.size = size;
        harness.entry.location = location;
    }

    pub fn parse_harness_entry(&mut self, props: &Props) {
        let elem = AschHarnessEntry::new(props);
        let Some(harness) = self.harnesses.get(&self.harness_entry_parent) else {
            self.message(format!("Harness entry's parent ({}) not found.", self.harness_entry_parent), Sev::Debug);
            return;
        };
        let (pos, size) = (harness.location, harness.size);
        let mut port = HarnessPort { name: elem.name.clone(), harness_connector_side: elem.side, ..HarnessPort::default() };
        let distance = elem.distance_from_top;
        let mut quadrant = 1;
        port.location = match elem.side {
            entry_side::RIGHT => {
                quadrant = 4;
                V2::new(pos.x + size.x, pos.y + distance)
            }
            entry_side::TOP => V2::new(pos.x + distance, pos.y),
            entry_side::BOTTOM => {
                quadrant = 2;
                V2::new(pos.x + distance, pos.y + size.y)
            }
            _ => V2::new(pos.x, pos.y + distance),
        };
        let mut entry = BusEntry::new();
        entry.position = port.location;
        match quadrant {
            1 => entry.size.y = -entry.size.y,
            3 => entry.size.x = -entry.size.x,
            4 => {
                entry.size.x = -entry.size.x;
                entry.size.y = -entry.size.y;
            }
            _ => {}
        }
        port.entry_location = entry.position + entry.size;
        self.append(SchItem::BusEntry(entry));
        self.harnesses.get_mut(&self.harness_entry_parent).expect("checked").ports.push(port);
    }

    pub fn parse_harness_type(&mut self, props: &Props) {
        let elem = AschHarnessType::new(props);
        let parent = self.harness_entry_parent;
        match self.harnesses.get_mut(&parent) {
            Some(harness) => harness.name = elem.text,
            None => self.message(format!("Harness type's parent ({parent}) not found."), Sev::Debug),
        }
    }
}

fn png_size(data: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    if data.len() < 24 || !data.starts_with(&SIGNATURE) || &data[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([data[16], data[17], data[18], data[19]]);
    let height = u32::from_be_bytes([data[20], data[21], data[22], data[23]]);
    (width > 0 && height > 0).then_some((width, height))
}
