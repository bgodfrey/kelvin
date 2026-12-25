// Port of KiCad 10.0.8 eeschema/sch_io/cadstar/cadstar_sch_archive_loader.cpp.

use std::path::Path;

use crate::io_error::IoError;
use crate::font::strings::{escape_string, EscapeContext};
use crate::geom::eda_angle::EdaAngle;
use crate::geom::util::ki_round;
use crate::geom::V2;
use crate::import::common::wx_log::WxLog;
use crate::sch::bounding_box::{lib_body_bbox, DrawingSettings};
use crate::sch::common::{LibId, LineStyle};
use crate::sch::field::{Field, FieldId};
use crate::sch::format::mils_to_iu;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinShape, PinType};
use crate::sim::model::{SIM_DEVICE_FIELD, SIM_PARAMS_FIELD};

use super::archive::{wx_log_lines, Result};
use super::archive_parser::{generate_lib_name, handle_text_overbar, LineStyle as CadstarLineStyle, TextCode, TXT_HEIGHT_RATIO};
use super::archive_parts::CadstarPinType;
use super::parts_lib_model::CadstarPartEntry;
use super::parts_lib_parser::{check_file_header, read_file};
use super::sch_parser::{CadstarSchArchive, LibraryScm};

pub const PART_NAME_FIELD_NAME: &str = "Part Name";
pub const PART_NUMBER_FIELD_NAME: &str = "Part Number";
pub const PART_VERSION_FIELD_NAME: &str = "Part Version";
pub const PART_ACCEPTANCE_FIELD_NAME: &str = "Part Acceptance";

const DEFAULT_WIRE_WIDTH_MILS: f64 = 6.0;

pub struct CadstarSchArchiveLoader {
    pub(super) a: CadstarSchArchive,
    pub(super) footprint_lib_name: String,
}

pub fn load_parts_lib(archive_path: &Path, filename: &Path, footprint_lib_name: &str, log: &mut WxLog) -> Result<Vec<LibSymbol>> {
    let bytes = std::fs::read(archive_path).map_err(|_| IoError::new(format!("Unable to open file '{}'", archive_path.display())))?;
    let archive = CadstarSchArchive::parse(&bytes)?;
    wx_log_lines(&archive.context.log, log);
    if !check_file_header(filename) {
        return Err(IoError::new("File does not appear to be a CADSTAR parts Library file"));
    }
    let (cs_lib, parse_error) = read_file(filename);
    if let Some(report) = parse_error {
        log.lines.push(report);
    }
    let loader = CadstarSchArchiveLoader { a: archive, footprint_lib_name: footprint_lib_name.to_string() };
    let mut ret_val = Vec::new();
    for part in &cs_lib.part_entries {
        if let Some(loaded_part) = loader.load_lib_part(part, log)? {
            ret_val.push(loaded_part);
        }
    }
    Ok(ret_val)
}

impl CadstarSchArchiveLoader {
    fn load_lib_part(&self, part: &CadstarPartEntry, log: &mut WxLog) -> Result<Option<LibSymbol>> {
        let escaped_part_name = escape_string(&part.name, EscapeContext::LibId);
        let mut ret_sym: Option<LibSymbol> = None;
        for (index, sym) in part.symbols.iter().enumerate() {
            let unit = index as i32 + 1;
            let alternate_name = sym.symbol_alternate_name.clone().unwrap_or_default();
            let symbol_id = get_sym_def_from_name(&self.a.library, &sym.symbol_name, &alternate_name);
            if !self.a.library.symbol_definitions.contains_key(&symbol_id) {
                log.error(&format!(
                    "Unable to find symbol {}, referenced by part {}. The part was not loaded.",
                    generate_lib_name(&sym.symbol_name, &alternate_name),
                    part.name
                ));
                return Ok(None);
            }
            let (mut ki_sym_def, terminals) = self.load_symdef(&symbol_id)?;
            if sym.pins.len() != pin_count(&ki_sym_def) {
                log.error(&format!(
                    "Inconsistent pin numbers in symbol {} compared to the one defined in part {}. The part was not loaded.",
                    generate_lib_name(&sym.symbol_name, &alternate_name),
                    part.name
                ));
                return Ok(None);
            }
            for (stored_pin_num, &term_id) in &terminals {
                if term_id <= 0 || sym.pins.len() < term_id as usize {
                    return Ok(None);
                }
                let part_pin = &sym.pins[term_id as usize - 1];
                let part_pin_num = part_pin.identifier.to_string();
                let pin_name = part.pin_names_map.get(&term_id).or_else(|| part.pin_labels_map.get(&term_id)).map(|name| handle_text_overbar(name));
                for item in &mut ki_sym_def.items {
                    let LibItem::Pin(pin) = item else { continue };
                    if pin.number != *stored_pin_num {
                        continue;
                    }
                    pin.set_number(&part_pin_num);
                    if let Some(name) = &pin_name {
                        pin.set_name(name);
                    }
                    pin.kind = get_kicad_pin_type(part_pin.pin_type);
                }
            }
            ki_sym_def.sort_items();
            match ret_sym.as_mut() {
                None => ret_sym = Some(self.first_unit(ki_sym_def, part, &escaped_part_name)),
                Some(ret_sym) => copy_symbol_items(&ki_sym_def, ret_sym, unit, false),
            }
            let ret_sym = ret_sym.as_mut().expect("the first unit is loaded");
            ret_sym.show_pin_names = part.pins_visible;
            ret_sym.show_pin_numbers = part.pins_visible;
        }
        Ok(ret_sym)
    }

    fn first_unit(&self, mut ret_sym: LibSymbol, part: &CadstarPartEntry, escaped_part_name: &str) -> LibSymbol {
        let unit = 1;
        ret_sym.set_unit_count(part.symbols.len() as i32, true);
        ret_sym.name = escaped_part_name.to_string();
        ret_sym.lib_id.item_name = escaped_part_name.to_string();
        mandatory_field(&mut ret_sym, FieldId::Reference).set_text(&part.component_stem);
        mandatory_field(&mut ret_sym, FieldId::Value).set_text(part.value.as_deref().unwrap_or(""));
        add_new_field_to_symbol(PART_NAME_FIELD_NAME, &mut ret_sym).set_text(&part.name);
        mandatory_field(&mut ret_sym, FieldId::Description).set_text(part.description.as_deref().unwrap_or(""));
        for (name, value) in [
            (PART_NUMBER_FIELD_NAME, &part.number),
            (PART_VERSION_FIELD_NAME, &part.version),
            (PART_ACCEPTANCE_FIELD_NAME, &part.acceptance_part_name),
        ] {
            if let Some(value) = value {
                add_new_field_to_symbol(name, &mut ret_sym).set_text(value);
            }
        }
        self.set_footprint_on_symbol(&mut ret_sym, &part.pcb_component, part.pcb_alternate.as_deref().unwrap_or(""));
        if let Some(model) = &part.spice_model {
            add_new_field_to_symbol(SIM_DEVICE_FIELD, &mut ret_sym).set_text("SPICE");
            add_new_field_to_symbol(SIM_PARAMS_FIELD, &mut ret_sym).set_text(&format!("model=\"{model}\""));
        }
        for (field_name, value) in &part.user_attributes {
            add_new_field_to_symbol(field_name, &mut ret_sym).set_text(value);
        }
        for (field_name, attr_value) in part
            .sch_attributes
            .iter()
            .chain(&part.pcb_attributes)
            .chain(&part.sch_and_pcb_attributes)
            .chain(&part.part_attributes)
        {
            add_new_field_to_symbol(field_name, &mut ret_sym).set_text(&attr_value.value);
        }

        let mut sym_center = lib_body_bbox(&ret_sym, unit, 0, false, DrawingSettings::default().max_error).center();
        sym_center.y = -sym_center.y;
        let mut delta = V2::new(0, 1);
        let mut direction = V2::new(0, -1);
        let spacing = mils_to_iu(50.0);
        for (signal_name, cs_pins) in &part.hidden_pins {
            for cs_pin in cs_pins {
                let mut pin = Pin::new();
                pin.set_number(&cs_pin.identifier.to_string());
                pin.set_name(signal_name);
                pin.kind = PinType::PowerIn;
                pin.visible = false;
                if delta.x == delta.y || (delta.x < 0 && delta.x == -delta.y) || (delta.x > 0 && delta.x == 1 - delta.y) {
                    direction = V2::new(-direction.y, direction.x);
                }
                delta += direction;
                pin.position = sym_center + delta * spacing;
                pin.length = 0;
                pin.shape = PinShape::Line;
                pin.unit = unit;
                ret_sym.items.push(LibItem::Pin(pin));
            }
        }
        ret_sym.sort_items();
        ret_sym
    }

    pub(super) fn set_footprint_on_symbol(&self, symbol: &mut LibSymbol, footprint_name: &str, footprint_alternate: &str) {
        let fp_name_in_library = generate_lib_name(footprint_name, footprint_alternate);
        if fp_name_in_library.is_empty() {
            return;
        }
        symbol.fp_filters = vec![footprint_name.to_string()];
        if !footprint_alternate.is_empty() {
            symbol.fp_filters.push(fp_name_in_library.clone());
        }
        let lib_id = LibId { lib_nickname: self.footprint_lib_name.clone(), item_name: fp_name_in_library };
        mandatory_field(symbol, FieldId::Footprint).set_text(&lib_id.format());
    }

    pub(super) fn get_kicad_length(&self, cadstar_length: i64) -> i32 {
        let divider = i64::from(self.a.kicad_unit_divider);
        let absmod = (cadstar_length % divider).abs();
        let offset = if absmod >= divider / 2 { cadstar_length.signum() } else { 0 };
        (cadstar_length / divider + offset) as i32
    }

    pub(super) fn get_angle(&self, cadstar_angle: i64) -> EdaAngle {
        if self.a.header.format.version > 8 {
            EdaAngle::degrees(cadstar_angle as f64 / 1000.0)
        } else {
            EdaAngle::tenths(cadstar_angle as f64)
        }
    }

    pub(super) fn get_cadstar_angle(&self, angle: EdaAngle) -> i64 {
        let scale = if self.a.header.format.version > 8 { 1000.0 } else { 10.0 };
        i64::from(ki_round(angle.as_degrees() * scale))
    }

    pub(super) fn get_kicad_point(&self, cadstar_point: V2) -> V2 {
        self.get_kicad_library_point(cadstar_point, V2::ZERO)
    }

    pub(super) fn get_kicad_library_point(&self, cadstar_point: V2, cadstar_centre: V2) -> V2 {
        V2::new(
            self.get_kicad_length(i64::from(cadstar_point.x) - i64::from(cadstar_centre.x)),
            -self.get_kicad_length(i64::from(cadstar_point.y) - i64::from(cadstar_centre.y)),
        )
    }

    pub(super) fn get_line_thickness(&self, line_code_id: &str) -> i32 {
        match self.a.assignments.codedefs.base.line_codes.get(line_code_id) {
            Some(line_code) => self.get_kicad_length(line_code.width),
            None => mils_to_iu(DEFAULT_WIRE_WIDTH_MILS),
        }
    }

    pub(super) fn get_line_style(&self, line_code_id: &str) -> LineStyle {
        let Some(line_code) = self.a.assignments.codedefs.base.line_codes.get(line_code_id) else {
            return LineStyle::Solid;
        };
        match line_code.style {
            CadstarLineStyle::Dash => LineStyle::Dash,
            CadstarLineStyle::DashDot | CadstarLineStyle::DashDotDot => LineStyle::DashDot,
            CadstarLineStyle::Dot => LineStyle::Dot,
            CadstarLineStyle::Solid => LineStyle::Solid,
        }
    }

    pub(super) fn get_text_code(&self, text_code_id: &str) -> TextCode {
        self.a.assignments.codedefs.base.text_codes.get(text_code_id).cloned().unwrap_or_default()
    }

    pub(super) fn get_text_height_from_text_code(&self, text_code_id: &str) -> i32 {
        ki_round(f64::from(self.get_kicad_length(self.get_text_code(text_code_id).height)) * TXT_HEIGHT_RATIO)
    }

    pub(super) fn get_attribute_name(&self, attribute_id: &str) -> String {
        match self.a.assignments.codedefs.base.attribute_names.get(attribute_id) {
            Some(attribute_name) => attribute_name.name.clone(),
            None => attribute_id.to_string(),
        }
    }
}

fn pin_count(symbol: &LibSymbol) -> usize {
    symbol.items.iter().filter(|item| matches!(item, LibItem::Pin(pin) if pin.body_style == 0 || pin.body_style == 1)).count()
}

fn mandatory_field(symbol: &mut LibSymbol, id: FieldId) -> &mut Field {
    symbol.field_mut(id).expect("a library symbol has its mandatory fields")
}

pub(super) fn copy_symbol_items(source: &LibSymbol, dest: &mut LibSymbol, dest_unit: i32, override_fields: bool) {
    dest.items.retain(|item| !(item.unit() == dest_unit && item.body_style() == 0));
    for item in source.items.iter().filter(|item| item.unit() == 1 && item.body_style() == 0) {
        let mut copy = item.clone();
        copy.set_unit(dest_unit);
        dest.items.push(copy);
    }
    dest.sort_items();
    if override_fields {
        for template_field in source.ordered_fields() {
            *add_new_field_to_symbol(&template_field.display_name(), dest) = template_field.clone();
        }
    }
}

pub(super) fn add_new_field_to_symbol<'a>(field_name: &str, symbol: &'a mut LibSymbol) -> &'a mut Field {
    if let Some(index) = symbol.fields.iter().position(|field| field.display_name() == field_name) {
        return &mut symbol.fields[index];
    }
    let mut new_field = Field::new(FieldId::User, field_name, symbol.next_field_ordinal());
    new_field.text.visible = false;
    symbol.fields.push(new_field);
    symbol.fields.last_mut().expect("the field was just added")
}

pub(super) fn get_kicad_pin_type(pin_type: CadstarPinType) -> PinType {
    match pin_type {
        CadstarPinType::Uncommitted => PinType::Passive,
        CadstarPinType::PinInput => PinType::Input,
        CadstarPinType::OutputOr => PinType::OpenCollector,
        CadstarPinType::OutputNotOr => PinType::Output,
        CadstarPinType::OutputNotNormOr => PinType::Output,
        CadstarPinType::Power => PinType::PowerIn,
        CadstarPinType::Ground => PinType::PowerIn,
        CadstarPinType::TristateBidir => PinType::Bidi,
        CadstarPinType::TristateInput => PinType::Input,
        CadstarPinType::TristateDriver => PinType::Output,
    }
}

pub fn get_sym_def_from_name(library: &LibraryScm, symdef_name: &str, symdef_alternate: &str) -> String {
    let ref_key_to_find = symdef_name.to_lowercase();
    let alt_key_to_find = symdef_alternate.to_lowercase();
    let mut matching = None;
    let mut default = None;
    for (id, symdef) in &library.symbol_definitions {
        if symdef.base.reference_name.to_lowercase() != ref_key_to_find {
            continue;
        }
        let alt_key = symdef.base.alternate.to_lowercase();
        if alt_key == alt_key_to_find {
            matching = Some(id);
        }
        if default.is_none() || alt_key.is_empty() {
            default = Some(id);
        }
    }
    matching.or(default).cloned().unwrap_or_default()
}
