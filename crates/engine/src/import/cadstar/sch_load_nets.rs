// Port of KiCad 10.0.8 eeschema/sch_io/cadstar/cadstar_sch_archive_loader.cpp (loadBusses, loadNets,
// getLocationOfNetElement, getNetName).

use std::collections::BTreeMap;

use crate::io_error::IoError;
use crate::font::text::pen_size_for_normal;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::trigo::rotate_point_around;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::bounding_box::{field_drawn_pos, field_text_pos};
use crate::sch::common::{unescape_string, LineStyle, Stroke};
use crate::sch::field::FieldId;
use crate::sch::format::IU_PER_MM;
use crate::sch::items::{BusEntry, Junction, Line, LineLayer};
use crate::sch::label::{set_spin_style, Label, LabelKind};
use crate::sch::screen::SchItem;
use crate::sch::transform::label_autoplace_fields;

use super::archive::{Result, UNDEFINED_VALUE};
use super::archive_items::AttributeLocation;
use super::archive_parser::{handle_text_overbar, Point, Vertex, VertexType};
use super::sch_load::{ItemRef, PinRef, SchLoad};
use super::sch_load_symbols::{field_index, get_component_orientation, set_label_position};
use super::sch_loader_symdef::{spin_style_of, TextKind, ARC_ACCURACY};
use super::sch_schematic::NetSch;
use crate::sch::transform::{spin_mirror_x, spin_mirror_y};

const SMALL_LABEL_SIZE: i32 = (IU_PER_MM * 0.4 + 0.5) as i32;

fn missing_key() -> IoError {
    IoError::new("invalid map<K, T> key")
}

impl SchLoad<'_> {
    pub(super) fn load_busses(&mut self) -> Result<()> {
        let buses: Vec<_> = self.l.a.schematic.buses.values().cloned().collect();
        for bus in buses {
            if bus.layer_id == "NO_SHEET" {
                continue;
            }
            let screen = self.sheet_map.get(&bus.layer_id).ok_or_else(missing_key)?.screen;
            self.bus_aliases.insert(bus.name.clone());
            self.loaded_buses.insert(bus.id.clone());
            let busname = handle_text_overbar(&bus.name);
            let mut label = Label::new(LabelKind::Local);
            label.text.text = format!("{{{busname}}}");
            label.text.visible = true;
            let label_at = self.push_item(screen, SchItem::Label(label));

            let mut bus_line_chain = ShapeLineChain::new();
            let mut last: Option<&Vertex> = None;
            for cur in &bus.shape.vertices {
                bus_line_chain.append(self.l.get_kicad_point(cur.end.v2()), false);
                let Some(prev) = last else {
                    last = Some(cur);
                    if !bus.has_bus_label {
                        let position = self.l.get_kicad_point(cur.end.v2());
                        set_label_position(self.label_mut(label_at), position);
                    }
                    continue;
                };
                let line = Line { endings: Default::default(),
                    layer: LineLayer::Bus,
                    start: self.l.get_kicad_point(prev.end.v2()),
                    end: self.l.get_kicad_point(cur.end.v2()),
                    stroke: Stroke::new(self.l.get_line_thickness(&bus.line_code_id), LineStyle::Default),
                    uuid: Kiid::random(),
                };
                self.push_item(screen, SchItem::Line(line));
                last = Some(cur);
            }

            if bus.has_bus_label {
                let bus_label_loc = self.l.get_kicad_point(bus.bus_label.position.v2());
                let nearest_pt = bus_line_chain.nearest_point(bus_label_loc, true);
                let SchItem::Label(label) = &mut self.screens[label_at.screen].screen.items[label_at.item] else { unreachable!("the item is a label") };
                set_label_position(label, nearest_pt);
                self.l.apply_text_settings(&mut label.text, TextKind::Label(false), &bus.bus_label.text_code_id, bus.bus_label.alignment, 0, false);
                label.text.text = format!("{{{busname}}}");
            }
        }
        Ok(())
    }

    pub(super) fn load_nets(&mut self) -> Result<()> {
        let nets: Vec<NetSch> = self.l.a.schematic.nets.values().cloned().collect();
        for net in nets {
            let mut net_name = net.base.name.clone();
            if net_name.is_empty() {
                net_name = format!("${}", net.base.signal_num);
            }
            let net_name = handle_text_overbar(&net_name);
            let mut netlabels: BTreeMap<String, ItemRef> = BTreeMap::new();

            for net_term in net.terminals.values() {
                if let Some(&at) = self.power_sym_map.get(&net_term.symbol_id) {
                    let symbol = self.placed_symbol(at);
                    let index = field_index(symbol, FieldId::Value);
                    let val = &mut symbol.fields[index];
                    val.set_text(&net_name);
                    if val.text.bold {
                        val.text.thickness = pen_size_for_normal(val.text.size.x.min(val.text.size.y));
                        val.text.bold = false;
                    }
                    val.text.visible = false;
                    if net_term.has_net_label {
                        let position = self.l.get_kicad_point(net_term.net_label.position.v2());
                        let val = &mut self.placed_symbol(at).fields[index];
                        val.text.visible = true;
                        val.text.pos = position;
                        self.apply_symbol_field_text_settings(at, index, &net_term.net_label);
                    }
                } else if let Some(&at) = self.global_labels_map.get(&net_term.symbol_id) {
                    self.label_mut(at).text.text = net_name.clone();
                    let sheet = self.l.a.schematic.symbols.get(&net_term.symbol_id).ok_or_else(missing_key)?.layer_id.clone();
                    if self.sheet_map.contains_key(&sheet) {
                        let SchItem::Label(label) = &mut self.screens[at.screen].screen.items[at.item] else { unreachable!("the item is a label") };
                        let shown = unescape_string(&label.text.text);
                        label_autoplace_fields(label, &shown, &self.settings);
                    }
                } else if !net.base.name.is_empty() && self.l.a.schematic.symbols.contains_key(&net_term.symbol_id) && net_term.has_net_label {
                    let pin_location = self.get_location_of_net_element(&net, &net_term.id)?;
                    let mut label = Label::new(LabelKind::Local);
                    label.text.text = net_name.clone();
                    set_label_position(&mut label, self.l.get_kicad_point(pin_location));
                    label.text.visible = true;
                    let location = &net_term.net_label;
                    self.l.apply_text_settings(&mut label.text, TextKind::Label(false), &location.text_code_id, location.alignment, 0, false);
                    let sheet = self.l.a.schematic.symbols[&net_term.symbol_id].layer_id.clone();
                    let screen = self.sheet_map.get(&sheet).ok_or_else(missing_key)?.screen;
                    let at = self.push_item(screen, SchItem::Label(label));
                    netlabels.entry(net_term.id.clone()).or_insert(at);
                }
            }

            for block_id in net.block_terminals.keys() {
                if let Some(pin) = self.get_hierarchical_label(&net, block_id)? {
                    self.pin_text_mut(pin).text = net_name.clone();
                }
            }

            for bus_term in net.bus_terminals.values() {
                let bus = self.l.a.schematic.buses.get(&bus_term.bus_id).cloned().ok_or_else(missing_key)?;
                if !self.loaded_buses.contains(&bus.id) {
                    return Err(missing_key());
                }
                let first = self.l.get_kicad_point(bus_term.first_point.v2());
                let mut bus_entry = BusEntry::new();
                bus_entry.position = first;
                bus_entry.size = self.l.get_kicad_point(bus_term.second_point.v2()) - first;
                let screen = self.sheet_map.get(&bus.layer_id).ok_or_else(missing_key)?.screen;
                self.push_item(screen, SchItem::BusEntry(bus_entry));

                let mut label = Label::new(LabelKind::Local);
                label.text.text = net_name.clone();
                set_label_position(&mut label, self.l.get_kicad_point(bus_term.second_point.v2()));
                label.text.visible = true;
                if bus_term.has_net_label {
                    let location = &bus_term.net_label;
                    self.l.apply_text_settings(&mut label.text, TextKind::Label(false), &location.text_code_id, location.alignment, 0, false);
                } else {
                    label.text.set_text_size(V2::new(SMALL_LABEL_SIZE, SMALL_LABEL_SIZE), true);
                }
                let at = self.push_item(screen, SchItem::Label(label));
                netlabels.entry(bus_term.id.clone()).or_insert(at);
            }

            for dangler in net.danglers.values() {
                let mut label = Label::new(LabelKind::Local);
                set_label_position(&mut label, self.l.get_kicad_point(dangler.position.v2()));
                label.text.visible = true;
                if dangler.has_net_label {
                    let location = &dangler.net_label;
                    self.l.apply_text_settings(&mut label.text, TextKind::Label(false), &location.text_code_id, location.alignment, 0, false);
                }
                label.text.text = net_name.clone();
                let screen = self.sheet_map.get(&dangler.layer_id).ok_or_else(missing_key)?.screen;
                let at = self.push_item(screen, SchItem::Label(label));
                netlabels.entry(dangler.id.clone()).or_insert(at);
            }

            for conn in &net.connections {
                self.load_connection(&net, conn, &netlabels)?;
            }

            for junc in net.junctions.values() {
                let position = self.l.get_kicad_point(junc.base.location.v2());
                let screen = self.sheet_map.get(&junc.base.layer_id).ok_or_else(missing_key)?.screen;
                let junction = Junction { position, diameter: 0, color: crate::sch::common::Color::UNSPECIFIED, uuid: Kiid::random() };
                self.push_item(screen, SchItem::Junction(junction));
                if junc.has_net_label {
                    let mut label = Label::new(LabelKind::Local);
                    label.text.text = net_name.clone();
                    set_label_position(&mut label, position);
                    label.text.visible = true;
                    let spin = spin_style_of(self.l.get_angle(junc.net_label.orient_angle));
                    set_spin_style(&mut label.text, spin, false);
                    self.push_item(screen, SchItem::Label(label));
                }
            }
        }
        Ok(())
    }

    fn load_connection(&mut self, net: &NetSch, conn: &super::sch_schematic::ConnectionSch, netlabels: &BTreeMap<String, ItemRef>) -> Result<()> {
        if conn.layer_id == "NO_SHEET" {
            return Ok(());
        }
        let start = self.get_location_of_net_element(net, &conn.base.start_node)?;
        let end = self.get_location_of_net_element(net, &conn.base.end_node)?;
        if i64::from(start.x) == UNDEFINED_VALUE || i64::from(end.x) == UNDEFINED_VALUE {
            return Ok(());
        }
        let mut path = conn.path.clone();
        let point_vertex = |point: V2| Vertex { type_: VertexType::Point, end: Point::new(point.x, point.y), center: Point::default() };
        if path.is_empty() || path[0].end.v2() != start {
            path.insert(0, point_vertex(start));
        }
        if path.len() < 2 || path[path.len() - 1].end.v2() != end {
            path.push(point_vertex(end));
        }

        let mut wire_chain = ShapeLineChain::new();
        let to_kicad = |point: V2| self.l.get_kicad_point(point);
        for vertex in &path {
            vertex.append_to_chain(&mut wire_chain, &to_kicad, ARC_ACCURACY);
        }

        for node in [&conn.base.start_node, &conn.base.end_node] {
            let Some(PinRef::SheetPin { sheet, pin }) = self.get_hierarchical_label(net, node)? else { continue };
            let SchItem::Sheet(parent_sheet) = &self.screens[sheet.screen].screen.items[sheet.item] else { unreachable!("the item is a sheet") };
            let (left_side, top_side) = (parent_sheet.position.x, parent_sheet.position.y);
            let right_side = parent_sheet.position.x + parent_sheet.size.x;
            let bot_side = parent_sheet.position.y + parent_sheet.size.y;
            let mut sheet_edge = ShapeLineChain::new();
            for corner in [(left_side, top_side), (right_side, top_side), (right_side, bot_side), (left_side, bot_side), (left_side, top_side)] {
                sheet_edge.append(V2::new(corner.0, corner.1), false);
            }
            let mut wire_to_sheet_intersects = Vec::new();
            let is_start = *node == conn.base.start_node;
            if wire_chain.intersect_chain(&sheet_edge, &mut wire_to_sheet_intersects, false, None) == 0 {
                let pin_position = parent_sheet.pins[pin].text.pos;
                if is_start {
                    wire_chain = wire_chain.reverse();
                }
                wire_chain.append(pin_position, false);
                if is_start {
                    wire_chain = wire_chain.reverse();
                }
            } else {
                let intsct_pt = wire_to_sheet_intersects[0].p;
                let intsct_indx = wire_chain.find_segment(intsct_pt, 1);
                if is_start {
                    wire_chain.replace_with_point(0, intsct_indx, intsct_pt);
                } else {
                    wire_chain.replace_with_point(intsct_indx + 1, -1, intsct_pt);
                }
                let SchItem::Sheet(parent_sheet) = &mut self.screens[sheet.screen].screen.items[sheet.item] else { unreachable!("the item is a sheet") };
                let mut moved = parent_sheet.pins[pin].clone();
                parent_sheet.constrain_on_edge(&mut moved, intsct_pt);
                parent_sheet.pins[pin] = moved;
            }
        }

        let points = wire_chain.cpoints().to_vec();
        let mut last_wire: Option<(V2, V2)> = None;
        for &[last, pt] in points.array_windows() {
            if last_wire.is_none() {
                self.fix_net_labels_and_sheet_pins(net, EdaAngle::from_vector(last - pt), &conn.base.start_node, netlabels)?;
            }
            let screen = self.sheet_map.get(&conn.layer_id).ok_or_else(missing_key)?.screen;
            let width = if conn.connection_line_code.is_empty() { 0 } else { self.l.get_line_thickness(&conn.connection_line_code) };
            let wire = Line { endings: Default::default(), layer: LineLayer::Wire, start: last, end: pt, stroke: Stroke::new(width, LineStyle::Default), uuid: Kiid::random() };
            self.push_item(screen, SchItem::Line(wire));
            last_wire = Some((last, pt));
        }
        if let Some((wire_start, wire_end)) = last_wire {
            self.fix_net_labels_and_sheet_pins(net, EdaAngle::from_vector(wire_end - wire_start), &conn.base.end_node, netlabels)?;
        }
        Ok(())
    }

    fn fix_net_labels_and_sheet_pins(&mut self, net: &NetSch, wire_angle: EdaAngle, net_ele_id: &str, netlabels: &BTreeMap<String, ItemRef>) -> Result<()> {
        let spin = spin_style_of(wire_angle);
        if let Some(&at) = netlabels.get(net_ele_id) {
            set_spin_style(&mut self.label_mut(at).text, spin_mirror_y(spin), false);
        }
        if let Some(pin) = self.get_hierarchical_label(net, net_ele_id)? {
            set_spin_style(self.pin_text_mut(pin), spin_mirror_x(spin), true);
        }
        Ok(())
    }

    fn get_hierarchical_label(&self, net: &NetSch, node: &str) -> Result<Option<PinRef>> {
        if !node.contains("BLKT") {
            return Ok(None);
        }
        let block_term = net.block_terminals.get(node).ok_or_else(missing_key)?;
        Ok(self.sheet_pin_map.get(&(block_term.block_id.clone(), block_term.terminal_id)).copied())
    }

    pub(super) fn get_location_of_net_element(&mut self, net: &NetSch, net_element_id: &str) -> Result<V2> {
        let undefined = V2::new(UNDEFINED_VALUE as i32, UNDEFINED_VALUE as i32);
        let unknown = |this: &mut Self| {
            this.log.error(&format!(
                "Net {} references unknown net element {}. The net was not properly loaded and may require manual fixing.",
                get_net_name(net),
                net_element_id
            ));
            Ok(undefined)
        };
        if net_element_id.contains('J') {
            return match net.junctions.get(net_element_id) {
                Some(junction) => Ok(junction.base.location.v2()),
                None => unknown(self),
            };
        }
        if net_element_id.contains('P') {
            let Some(terminal) = net.terminals.get(net_element_id) else { return unknown(self) };
            let Some(sym) = self.l.a.schematic.symbols.get(&terminal.symbol_id) else { return unknown(self) };
            let Some(symdef) = self.l.a.library.symbol_definitions.get(&sym.symdef_id) else { return unknown(self) };
            let libpin_position = symdef.terminals.get(&terminal.terminal_id).ok_or_else(missing_key)?.position.v2();
            let symbol_origin = sym.origin.v2();
            let mut pin_offset = libpin_position - symdef.base.origin.v2();
            pin_offset.x = (i64::from(pin_offset.x) * sym.scale_ratio_numerator / sym.scale_ratio_denominator) as i32;
            pin_offset.y = (i64::from(pin_offset.y) * sym.scale_ratio_numerator / sym.scale_ratio_denominator) as i32;
            let mut pin_position = symbol_origin + pin_offset;
            if sym.mirror {
                pin_position.x = 2 * symbol_origin.x - pin_position.x;
            }
            let comp_angle = self.l.get_angle(sym.orient_angle);
            let mut adjusted_orientation = EdaAngle::degrees(0.0);
            get_component_orientation(comp_angle, &mut adjusted_orientation);
            rotate_point_around(&mut pin_position, symbol_origin, -adjusted_orientation);
            return Ok(pin_position);
        }
        if net_element_id.contains("BT") {
            return match net.bus_terminals.get(net_element_id) {
                Some(bus_term) => Ok(bus_term.second_point.v2()),
                None => unknown(self),
            };
        }
        if net_element_id.contains("BLKT") {
            let Some(block_term) = net.block_terminals.get(net_element_id) else { return unknown(self) };
            let Some(block) = self.l.a.schematic.blocks.get(&block_term.block_id) else { return unknown(self) };
            return Ok(block.terminals.get(&block_term.terminal_id).ok_or_else(missing_key)?.position.v2());
        }
        if net_element_id.contains('D') {
            return match net.danglers.get(net_element_id) {
                Some(dangler) => Ok(dangler.position.v2()),
                None => unknown(self),
            };
        }
        unknown(self)
    }

    fn apply_symbol_field_text_settings(&mut self, at: ItemRef, index: usize, location: &AttributeLocation) {
        let SchItem::Symbol(symbol) = &mut self.screens[at.screen].screen.items[at.item] else { unreachable!("the item is a symbol") };
        let mut text = symbol.fields[index].text.clone();
        text.pos = field_text_pos(symbol, text.pos);
        self.l.apply_text_settings(&mut text, TextKind::Field, &location.text_code_id, location.alignment, location.orient_angle, location.mirror);
        text.pos = field_drawn_pos(symbol, text.pos);
        symbol.fields[index].text = text;
    }

    pub(super) fn push_item(&mut self, screen: usize, item: SchItem) -> ItemRef {
        let items = &mut self.screens[screen].screen.items;
        items.push(item);
        ItemRef { screen, item: items.len() - 1 }
    }

    fn label_mut(&mut self, at: ItemRef) -> &mut Label {
        let SchItem::Label(label) = &mut self.screens[at.screen].screen.items[at.item] else { unreachable!("the item is a label") };
        label
    }

    fn pin_text_mut(&mut self, pin: PinRef) -> &mut crate::sch::common::EdaText {
        match pin {
            PinRef::SheetPin { sheet, pin } => {
                let SchItem::Sheet(sheet) = &mut self.screens[sheet.screen].screen.items[sheet.item] else { unreachable!("the item is a sheet") };
                &mut sheet.pins[pin].text
            }
            PinRef::Label(at) => &mut self.label_mut(at).text,
        }
    }
}

fn get_net_name(net: &NetSch) -> String {
    if net.base.name.is_empty() { format!("${}", net.base.signal_num) } else { net.base.name.clone() }
}
