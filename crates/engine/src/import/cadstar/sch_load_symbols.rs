// Port of KiCad 10.0.8 eeschema/sch_io/cadstar/cadstar_sch_archive_loader.cpp (loadPartsLibrary,
// loadSchematicSymbolInstances, loadSymbolGateAndPartFields, loadSchematicSymbol, loadSymbolFieldAttribute,
// getComponentOrientation, getScaledLibPart, isAttributeVisible, getPartDefinitionPin, getKiCadUnitNumberFromGate).

use std::collections::BTreeMap;

use crate::io_error::IoError;
use crate::font::strings::{escape_string, EscapeContext};
use crate::geom::eda_angle::EdaAngle;
use crate::geom::trigo::rotate_point;
use crate::geom::V2;
use crate::sch::bounding_box::{field_drawn_pos, field_text_pos};
use crate::sch::common::{unescape_string, LibId};
use crate::sch::field::{Field, FieldId};
use crate::sch::format::mils_to_iu;
use crate::sch::label::{set_spin_style, Label, LabelKind, LabelShape};
use crate::sch::lib_symbol::{LibItem, LibSymbol, PinType, PowerKind};
use crate::sch::screen::SchItem;
use crate::sch::symbol::{Symbol, SYM_MIRROR_Y, SYM_ORIENT_0, SYM_ORIENT_180, SYM_ORIENT_270, SYM_ORIENT_90};
use crate::sch::transform::{label_autoplace_fields, symbol_set_orientation};

use super::super::common::sch_screen::{append_symbol, new_symbol};
use super::archive::Result;
use super::archive_items::AttributeLocation;
use super::archive_parser::{escape_field_text, handle_text_overbar, Alignment, LINK_ORIGIN_ATTRID, SIGNALNAME_ORIGIN_ATTRID};
use super::archive::UNDEFINED_VALUE;
use super::archive_parts::{DefinitionPin, Part};
use super::sch_load::{create_lib_name, ItemRef, SchLoad};
use super::sch_loader::{add_new_field_to_symbol, copy_symbol_items, get_kicad_pin_type, get_sym_def_from_name, PART_NAME_FIELD_NAME};
use super::sch_loader_symdef::{mirror_x, rotate180, TextKind};
use super::sch_schematic::{Symbol as CadstarSymbol, SymbolVariantType};

fn missing_key() -> IoError {
    IoError::new("invalid map<K, T> key")
}

impl SchLoad<'_> {
    pub(super) fn load_parts_library(&mut self) -> Result<()> {
        let parts: Vec<(String, Part)> = self.l.a.parts.part_definitions.iter().map(|(id, part)| (id.clone(), part.clone())).collect();
        for (part_id, part) in parts {
            let escaped_part_name = escape_string(&part.name, EscapeContext::LibId);
            let mut ki_sym = LibSymbol::new(&escaped_part_name);
            ki_sym.set_unit_count(part.definition.gate_symbols.len() as i32, true);
            let mut ok = true;
            for (gate_id, gate) in &part.definition.gate_symbols {
                let symbol_id = get_sym_def_from_name(&self.l.a.library, &gate.name, &gate.alternate);
                if symbol_id.is_empty() {
                    self.log.warning(&format!(
                        "Part definition '{}' references symbol '{}' (alternate '{}') which could not be found in the symbol library. The part has not been loaded into the KiCad library.",
                        part.name, gate.name, gate.alternate
                    ));
                    ok = false;
                    break;
                }
                self.part_symbols_map.entry((part_id.clone(), gate_id.clone())).or_insert_with(|| symbol_id.clone());
                self.load_symbol_gate_and_part_fields(&symbol_id, &part, gate_id, &mut ki_sym)?;
            }
            if ok && !part.definition.gate_symbols.is_empty() {
                self.loaded_symbols.push(ki_sym.clone());
            } else if part.definition.gate_symbols.is_empty() {
                self.log.warning(&format!(
                    "Part definition '{}' has an incomplete definition (no symbol definitions are associated with it). The part has not been loaded into the KiCad library.",
                    part.name
                ));
            }
            self.part_map.entry(part_id).or_insert(ki_sym);
        }
        Ok(())
    }

    fn load_symbol_gate_and_part_fields(&mut self, symdef_id: &str, part: &Part, gate_id: &str, symbol: &mut LibSymbol) -> Result<()> {
        if !self.l.a.library.symbol_definitions.contains_key(symdef_id) {
            return Ok(());
        }
        let (mut ki_sym_def, terminals) = self.l.load_symdef(symdef_id)?;
        let mut pin_num_map: BTreeMap<i64, String> = BTreeMap::new();
        for (stored_pin_num, &term_id) in &terminals {
            let cs_pin = get_part_definition_pin(part, gate_id, term_id);
            let pin_name = handle_text_overbar(&cs_pin.label);
            let mut pin_num = handle_text_overbar(&cs_pin.name);
            if pin_num.is_empty() {
                pin_num = if !cs_pin.identifier.is_empty() {
                    cs_pin.identifier.clone()
                } else if cs_pin.id == UNDEFINED_VALUE {
                    term_id.to_string()
                } else {
                    cs_pin.id.to_string()
                };
            }
            for item in &mut ki_sym_def.items {
                let LibItem::Pin(pin) = item else { continue };
                if pin.number != *stored_pin_num {
                    continue;
                }
                pin.kind = get_kicad_pin_type(cs_pin.type_);
                pin.set_number(&pin_num);
                pin.set_name(&pin_name);
            }
            pin_num_map.entry(term_id).or_insert(pin_num);
        }
        self.pin_nums_map.entry(format!("{}{}", part.id, gate_id)).or_insert(pin_num_map);

        let gate_number = get_kicad_unit_number_from_gate(gate_id);
        copy_symbol_items(&ki_sym_def, symbol, gate_number, true);
        symbol.field_mut(FieldId::Value).expect("a library symbol has a value field").text.visible = false;
        if let Some(index) = symbol.fields.iter().position(|field| field.display_name() == PART_NAME_FIELD_NAME) {
            symbol.fields[index].set_text(&escape_field_text(&part.name));
        }

        let sym_def_origin = self.l.a.library.symbol_definitions[symdef_id].base.origin.v2();
        let mut footprint_ref_name = String::new();
        let mut footprint_alternate_name = String::new();
        for attr_val in part.definition.attribute_values.values().chain(part.attribute_values.values()) {
            let attr_name = self.l.get_attribute_name(&attr_val.attribute_id);
            let attribute_value = escape_field_text(&attr_val.value);
            match attr_name.as_str() {
                "(PartDefinitionNameStem)" => {
                    symbol.field_mut(FieldId::Reference).expect("a library symbol has a reference field").set_text(&attribute_value.replace(' ', "_"));
                    continue;
                }
                "(PartDescription)" => {
                    symbol.field_mut(FieldId::Description).expect("a library symbol has a description field").set_text(&attribute_value);
                    continue;
                }
                "(PartDefinitionReferenceName)" => {
                    footprint_ref_name = attribute_value;
                    continue;
                }
                "(PartDefinitionAlternateName)" => {
                    footprint_alternate_name = attribute_value;
                    continue;
                }
                _ => {}
            }
            let attr_is_new = !symbol.fields.iter().any(|field| field.display_name() == attr_name);
            let visible = self.is_attribute_visible(&attr_val.attribute_id);
            let attr_field = add_new_field_to_symbol(&attr_name, symbol);
            attr_field.set_text(&attr_val.value);
            attr_field.text.visible = visible;
            if attr_val.has_location {
                self.l.apply_to_library_field_attribute(&attr_val.attribute_location, sym_def_origin, attr_field);
            } else if attr_is_new {
                attr_field.text.visible = false;
                self.l.apply_text_settings(&mut attr_field.text, TextKind::Field, "TC1", Alignment::NoAlignment, 0, true);
            }
        }
        self.l.set_footprint_on_symbol(symbol, &footprint_ref_name, &footprint_alternate_name);
        if part.definition.hide_pin_names {
            symbol.show_pin_names = false;
            symbol.show_pin_numbers = false;
        }
        Ok(())
    }

    pub(super) fn load_schematic_symbol_instances(&mut self) -> Result<()> {
        let symbols: Vec<CadstarSymbol> = self.l.a.schematic.symbols.values().cloned().collect();
        for mut sym in symbols {
            if !sym.variant_id.is_empty() && sym.variant_parent_symbol_id != sym.id {
                continue;
            }
            if sym.is_component {
                if !self.part_map.contains_key(&sym.part_ref.ref_id) {
                    self.log.error(&format!(
                        "Symbol '{}' references part '{}' which could not be found in the library. The symbol was not loaded",
                        sym.component_ref.designator, sym.part_ref.ref_id
                    ));
                    continue;
                }
                if sym.gate_id.is_empty() {
                    sym.gate_id = "A".to_string();
                }
                let part_symbol_id = (sym.part_ref.ref_id.clone(), sym.gate_id.clone());
                let mut ki_sym = self.part_map[&sym.part_ref.ref_id].clone();
                if self.part_symbols_map.get(&part_symbol_id) != Some(&sym.symdef_id) {
                    let part = self.l.a.parts.part_definitions.get(&sym.part_ref.ref_id).cloned().ok_or_else(missing_key)?;
                    self.load_symbol_gate_and_part_fields(&sym.symdef_id, &part, &sym.gate_id, &mut ki_sym)?;
                }
                let scaled_part = get_scaled_lib_part(&ki_sym, sym.scale_ratio_numerator, sym.scale_ratio_denominator);
                let mut sym_orient = EdaAngle::degrees(0.0);
                let at = self.load_schematic_symbol(&sym, &scaled_part, &mut sym_orient)?;

                sym.component_ref.designator = escape_field_text(&sym.component_ref.designator).replace(' ', "_");
                let symbol = self.placed_symbol(at);
                let index = field_index(symbol, FieldId::Reference);
                symbol.fields[index].set_text(&sym.component_ref.designator);
                self.load_symbol_field_attribute(at, index, &sym.component_ref.attr_loc, sym_orient, sym.mirror);

                if sym.has_part_ref {
                    let partname = escape_field_text(&self.get_part(&sym.part_ref.ref_id).name);
                    let visible = self.l.a.symbol_part_name_color.is_visible;
                    let symbol = self.placed_symbol(at);
                    let index = user_field_index(symbol, PART_NAME_FIELD_NAME);
                    symbol.fields[index].set_text(&partname);
                    self.load_symbol_field_attribute(at, index, &sym.part_ref.attr_loc, sym_orient, sym.mirror);
                    self.placed_symbol(at).fields[index].text.visible = visible;
                }

                for attr_val in sym.attribute_values.values() {
                    if !attr_val.has_location {
                        continue;
                    }
                    let attr_name = self.l.get_attribute_name(&attr_val.attribute_id);
                    let visible = self.is_attribute_visible(&attr_val.attribute_id);
                    let symbol = self.placed_symbol(at);
                    let index = user_field_index(symbol, &attr_name);
                    symbol.fields[index].set_text(&escape_field_text(&attr_val.value));
                    self.load_symbol_field_attribute(at, index, &attr_val.attribute_location, sym_orient, sym.mirror);
                    self.placed_symbol(at).fields[index].text.visible = visible;
                }
            } else if sym.is_symbol_variant {
                let Some(lib_sym_def) = self.l.a.library.symbol_definitions.get(&sym.symdef_id).cloned() else {
                    return Err(IoError::new(format!(
                        "Symbol ID '{}' references library symbol '{}' which could not be found in the library. Did you export all items of the design?",
                        sym.id, sym.part_ref.ref_id
                    )));
                };
                if lib_sym_def.terminals.len() != 1 {
                    return Err(IoError::new(format!(
                        "Symbol ID '{}' is a signal reference or global signal but it has too many pins. The expected number of pins is 1 but {} were found.",
                        sym.id,
                        lib_sym_def.terminals.len()
                    )));
                }
                match sym.symbol_variant.type_ {
                    SymbolVariantType::GlobalSignal => {
                        let library_net_name = lib_sym_def.base.alternate.clone();
                        let symbol_instance_net_name = escape_string(&sym.symbol_variant.reference, EscapeContext::LibId);
                        let mut lib_part_name = library_net_name.clone();
                        if lib_part_name != symbol_instance_net_name {
                            lib_part_name = format!("{lib_part_name} ({symbol_instance_net_name})");
                        }
                        if !self.power_sym_lib_map.contains_key(&lib_part_name) {
                            let (mut ki_part, _) = self.l.load_symdef(&sym.symdef_id)?;
                            ki_part.power = PowerKind::Global;
                            ki_part.name = lib_part_name.clone();
                            ki_part.lib_id.item_name = lib_part_name.clone();
                            ki_part.field_mut(FieldId::Value).expect("a library symbol has a value field").set_text(&symbol_instance_net_name);
                            ki_part.show_pin_names = false;
                            ki_part.show_pin_numbers = false;
                            let pins: Vec<usize> = ki_part.items.iter().enumerate().filter(|(_, item)| matches!(item, LibItem::Pin(_))).map(|(index, _)| index).collect();
                            if pins.len() != 1 {
                                return Ok(());
                            }
                            let LibItem::Pin(pin) = &mut ki_part.items[pins[0]] else { unreachable!("the item is a pin") };
                            pin.kind = PinType::PowerIn;
                            pin.set_name(&symbol_instance_net_name);
                            let value = ki_part.field_mut(FieldId::Value).expect("a library symbol has a value field");
                            match lib_sym_def.base.text_locations.get(SIGNALNAME_ORIGIN_ATTRID) {
                                Some(txt_loc) => {
                                    value.text.pos = self.l.get_kicad_library_point(txt_loc.location.position.v2(), lib_sym_def.base.origin.v2());
                                    value.text.visible = true;
                                }
                                None => value.text.visible = false,
                            }
                            let reference = ki_part.field_mut(FieldId::Reference).expect("a library symbol has a reference field");
                            reference.set_text("#PWR");
                            reference.text.visible = false;
                            self.loaded_symbols.push(ki_part.clone());
                            self.power_sym_lib_map.insert(lib_part_name.clone(), ki_part);
                        }
                        let ki_part = &self.power_sym_lib_map[&lib_part_name];
                        let scaled_part = get_scaled_lib_part(ki_part, sym.scale_ratio_numerator, sym.scale_ratio_denominator);
                        let mut returned_orient = EdaAngle::degrees(0.0);
                        let at = self.load_schematic_symbol(&sym, &scaled_part, &mut returned_orient)?;
                        self.power_sym_map.entry(sym.id.clone()).or_insert(at);
                    }
                    SymbolVariantType::SignalRef => {
                        let symbol_terminal = lib_sym_def.terminals.values().next().expect("the definition has one terminal");
                        let mut terminal_pos_offset = symbol_terminal.position.v2() - lib_sym_def.base.origin.v2();
                        let mut rotate = self.l.get_angle(sym.orient_angle);
                        if sym.mirror {
                            rotate += EdaAngle::degrees(180.0);
                        }
                        rotate_point(&mut terminal_pos_offset, -rotate);
                        let mut net_label = Label::new(LabelKind::Global);
                        set_label_position(&mut net_label, self.l.get_kicad_point(sym.origin.v2() + terminal_pos_offset));
                        net_label.text.text = "***UNKNOWN NET****".to_string();
                        net_label.text.set_text_size(V2::new(mils_to_iu(50.0), mils_to_iu(50.0)), true);
                        if let Some(link_origin) = lib_sym_def.base.text_locations.get(LINK_ORIGIN_ATTRID) {
                            let location = &link_origin.location;
                            self.l.apply_text_settings(&mut net_label.text, TextKind::Label(true), &location.text_code_id, location.alignment, 0, false);
                        }
                        set_spin_style(&mut net_label.text, self.l.get_spin_style(sym.orient_angle, sym.mirror), true);
                        let alternate = lib_sym_def.base.alternate.to_lowercase();
                        net_label.shape = if alternate.contains("in") {
                            LabelShape::Input
                        } else if alternate.contains("bi") {
                            LabelShape::Bidi
                        } else if alternate.contains("out") {
                            LabelShape::Output
                        } else {
                            LabelShape::Unspecified
                        };
                        let screen = self.sheet_map.get(&sym.layer_id).ok_or_else(missing_key)?.screen;
                        let shown_text = unescape_string(&net_label.text.text);
                        label_autoplace_fields(&mut net_label, &shown_text, &self.settings);
                        let items = &mut self.screens[screen].screen.items;
                        items.push(SchItem::Label(net_label));
                        let at = ItemRef { screen, item: items.len() - 1 };
                        self.global_labels_map.entry(sym.id.clone()).or_insert(at);
                    }
                    SymbolVariantType::Testpoint => {}
                }
            } else {
                self.log.error(&format!(
                    "Symbol ID '{}' is of an unknown type. It is neither a symbol or a net power / symbol. The symbol was not loaded.",
                    sym.id
                ));
            }

            if sym.scale_ratio_denominator != 1 || sym.scale_ratio_numerator != 1 {
                let symbol_name = if sym.component_ref.designator.is_empty() {
                    format!("ID: {}", sym.id)
                } else {
                    format!("{}{}", sym.component_ref.designator, sym.gate_id)
                };
                self.log.error(&format!(
                    "Symbol '{symbol_name}' is scaled in the original CADSTAR schematic but this is not supported in KiCad. When the symbol is reloaded from the library, it will revert to the original 1:1 scale."
                ));
            }
        }
        Ok(())
    }

    fn load_schematic_symbol(&mut self, cadstar_symbol: &CadstarSymbol, ki_cad_part: &LibSymbol, component_orientation: &mut EdaAngle) -> Result<ItemRef> {
        let lib_name = create_lib_name(&self.l.footprint_lib_name);
        let lib_id = LibId { lib_nickname: lib_name, item_name: ki_cad_part.name.clone() };
        let unit = get_kicad_unit_number_from_gate(&cadstar_symbol.gate_id);
        let ki_sheet = *self.sheet_map.get(&cadstar_symbol.layer_id).ok_or_else(missing_key)?;
        let sheet_path = self.sheet_paths[&cadstar_symbol.layer_id].clone();

        let mut lib = ki_cad_part.clone();
        let mut symbol = new_symbol(&lib, lib_id.clone(), &sheet_path, unit);
        if cadstar_symbol.is_component {
            crate::sch::annotate::set_ref(&mut symbol, &sheet_path, &cadstar_symbol.component_ref.designator, false);
        }
        symbol.move_by(self.l.get_kicad_point(cadstar_symbol.origin.v2()) - symbol.position);

        let mut comp_angle = self.l.get_angle(cadstar_symbol.orient_angle);
        let mut comp_orientation = 0;
        if cadstar_symbol.mirror {
            comp_angle = -comp_angle;
            comp_orientation += SYM_MIRROR_Y;
        }
        comp_orientation += get_component_orientation(comp_angle, component_orientation);
        if comp_angle.normalized180() != component_orientation.normalized180() {
            self.log.error(&format!(
                "Symbol '{}' is rotated by an angle of {:.1} degrees in the original CADSTAR design but KiCad only supports rotation angles multiples of 90 degrees. The connecting wires will need manual fixing.",
                cadstar_symbol.component_ref.designator,
                comp_angle.as_degrees()
            ));
        }
        symbol_set_orientation(&mut symbol, comp_orientation);

        let gate = if cadstar_symbol.gate_id.is_empty() { "A" } else { &cadstar_symbol.gate_id };
        let part_gate_index = format!("{}{gate}", cadstar_symbol.part_ref.ref_id);
        if let Some(term_num_map) = self.pin_nums_map.get(&part_gate_index) {
            let mut pin_num_to_lib_pins: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            for pin_num in term_num_map.values() {
                let pins = lib.items.iter().enumerate().filter(|(_, item)| matches!(item, LibItem::Pin(pin) if pin.number == *pin_num)).map(|(index, _)| index).collect();
                pin_num_to_lib_pins.entry(pin_num.clone()).or_insert(pins);
            }
            let mut replace_pin_number = |old_pin_num: &str, new_pin_num: &str| {
                if old_pin_num == new_pin_num {
                    return;
                }
                for &index in &pin_num_to_lib_pins[old_pin_num] {
                    let LibItem::Pin(pin) = &mut lib.items[index] else { unreachable!("the item is a pin") };
                    pin.set_number(&handle_text_overbar(new_pin_num));
                }
            };
            for pin in cadstar_symbol.pin_numbers.values() {
                replace_pin_number(term_num_map.get(&pin.terminal_id).ok_or_else(missing_key)?, &pin.pin_num.to_string());
            }
            for pin in cadstar_symbol.pin_names.values() {
                replace_pin_number(term_num_map.get(&pin.terminal_id).ok_or_else(missing_key)?, &pin.name_or_label);
            }
            symbol.update_pins(Some(&lib));
        }

        lib.lib_id = lib_id;
        let screen = &mut self.screens[ki_sheet.screen].screen;
        append_symbol(screen, symbol, lib);
        Ok(ItemRef { screen: ki_sheet.screen, item: screen.items.len() - 1 })
    }

    fn load_symbol_field_attribute(&mut self, at: ItemRef, index: usize, location: &AttributeLocation, component_orientation: EdaAngle, is_mirrored: bool) {
        let position = self.l.get_kicad_point(location.position.v2());
        let mut alignment = location.alignment;
        let text_angle = self.l.get_angle(location.orient_angle);
        if is_mirrored {
            let text_is_vertical = crate::geom::util::ki_round(text_angle.as_degrees() / 90.0) % 2;
            if text_is_vertical != 0 {
                alignment = rotate180(alignment);
            }
            alignment = mirror_x(alignment);
        }
        let orient = self.l.get_cadstar_angle(text_angle - component_orientation);
        let SchItem::Symbol(symbol) = &mut self.screens[at.screen].screen.items[at.item] else { unreachable!("the item is a symbol") };
        symbol.fields[index].text.pos = position;
        symbol.fields[index].text.visible = true;
        let mut text = symbol.fields[index].text.clone();
        text.pos = field_text_pos(symbol, text.pos);
        self.l.apply_text_settings(&mut text, TextKind::Field, &location.text_code_id, alignment, orient, location.mirror);
        text.pos = field_drawn_pos(symbol, text.pos);
        symbol.fields[index].text = text;
    }

    pub(super) fn placed_symbol(&mut self, at: ItemRef) -> &mut Symbol {
        let SchItem::Symbol(symbol) = &mut self.screens[at.screen].screen.items[at.item] else { unreachable!("the item is a symbol") };
        symbol
    }

    pub(super) fn is_attribute_visible(&self, attribute_id: &str) -> bool {
        self.l.a.attr_colors.attribute_colors.get(attribute_id).is_some_and(|color| color.is_visible)
    }

    fn get_part(&self, part_id: &str) -> Part {
        self.l.a.parts.part_definitions.get(part_id).cloned().unwrap_or_default()
    }
}

pub(super) fn field_index(symbol: &Symbol, id: FieldId) -> usize {
    symbol.fields.iter().position(|field| field.id == id).expect("a symbol has its mandatory fields")
}

fn user_field_index(symbol: &mut Symbol, name: &str) -> usize {
    if let Some(index) = symbol.field_by_name(name) {
        return index;
    }
    let ordinal = symbol.next_field_ordinal();
    symbol.fields.push(Field::new(FieldId::User, name, ordinal));
    symbol.fields.len() - 1
}

pub(super) fn set_label_position(label: &mut Label, position: V2) {
    let offset = position - label.text.pos;
    label.text.pos = position;
    for field in &mut label.fields {
        field.text.pos += offset;
    }
}

fn get_part_definition_pin(part: &Part, gate_id: &str, terminal_id: i64) -> DefinitionPin {
    part.definition.pins.values().find(|pin| pin.terminal_gate == gate_id && pin.terminal_pin == terminal_id).cloned().unwrap_or_default()
}

pub(super) fn get_kicad_unit_number_from_gate(gate_id: &str) -> i32 {
    match gate_id.chars().next() {
        None => 1,
        Some(first) => first.to_uppercase().next().unwrap_or(first) as i32 - 'A' as i32 + 1,
    }
}

pub(super) fn get_component_orientation(orient_angle: EdaAngle, returned_orientation: &mut EdaAngle) -> i32 {
    let o_deg = orient_angle.normalized180().as_degrees();
    let (orientation, angle) = if (-45.0..=45.0).contains(&o_deg) {
        (SYM_ORIENT_0, 0.0)
    } else if (45.0..=135.0).contains(&o_deg) {
        (SYM_ORIENT_90, 90.0)
    } else if o_deg >= 135.0 || o_deg <= -135.0 {
        (SYM_ORIENT_180, 180.0)
    } else {
        (SYM_ORIENT_270, 270.0)
    };
    *returned_orientation = EdaAngle::degrees(angle);
    orientation
}

fn get_scaled_lib_part(symbol: &LibSymbol, numerator: i64, denominator: i64) -> LibSymbol {
    let mut retval = symbol.clone();
    if numerator == denominator {
        return retval;
    }
    let scale_len = |length: i32| (i64::from(length) * numerator / denominator) as i32;
    let scale_pt = |coord: V2| V2::new(scale_len(coord.x), scale_len(coord.y));
    for item in &mut retval.items {
        match item {
            LibItem::Shape(shape) => match shape.kind {
                crate::sch::shape::ShapeKind::Arc => {
                    shape.arc_center = scale_pt(shape.arc_center);
                    shape.start = scale_pt(shape.start);
                    shape.end = scale_pt(shape.end);
                }
                crate::sch::shape::ShapeKind::Poly => {
                    for point in &mut shape.points {
                        *point = scale_pt(*point);
                    }
                }
                _ => {}
            },
            LibItem::Pin(pin) => {
                pin.position = scale_pt(pin.position);
                pin.length = scale_len(pin.length);
            }
            LibItem::Text(text) => {
                text.text.pos = scale_pt(text.text.pos);
                let size = scale_pt(text.text.size);
                text.text.set_text_size(size, true);
            }
            _ => {}
        }
    }
    retval
}
