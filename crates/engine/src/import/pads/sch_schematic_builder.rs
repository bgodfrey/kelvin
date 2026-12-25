// Port of KiCad 10.0.8 eeschema/sch_io/pads/pads_sch_schematic_builder.cpp: the members that LoadSchematicFile calls.

use std::collections::BTreeSet;
use std::path::Path;

use crate::drawing_sheet::TitleBlock;
use crate::geom::V2;
use crate::sch::common::{HAlign, KiidPath, VAlign};
use crate::sch::field::{Field, FieldId};
use crate::sch::label::{set_spin_style, Label, LabelKind, LabelShape, SpinStyle};
use crate::sch::screen::SchItem;
use crate::sch::sheet::Sheet;
use crate::sch::symbol::Symbol;
use crate::sch::transform::sheet_autoplace_fields;
use crate::sch::bounding_box::DrawingSettings;

use super::pcb_io_pads::from_utf8;
use super::sch_attribute_mapper::{
    get_kicad_field_name, is_footprint_field, is_reference_field, is_standard_field, is_value_field,
};
use super::sch_types::{PartAttribute, PartPlacement, Parameters, SchSignal};

const PADS_SCH_TEXT_HEIGHT_SCALE: f64 = 0.50;
const PADS_SCH_TEXT_WIDTH_SCALE: f64 = 0.46;

use crate::ctext::mils;

fn convert_net_name(name: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    match name.strip_prefix('/') {
        Some(rest) => format!("~{{{}}}", from_utf8(rest)),
        None => from_utf8(name),
    }
}

pub(super) fn compute_label_orientation(label_pos: V2, adjacent_pos: V2) -> SpinStyle {
    let dx = adjacent_pos.x - label_pos.x;
    let dy = adjacent_pos.y - label_pos.y;
    if dx.abs() >= dy.abs() {
        if dx > 0 { SpinStyle::Left } else { SpinStyle::Right }
    } else if dy > 0 {
        SpinStyle::Up
    } else {
        SpinStyle::Bottom
    }
}

pub struct PadsSchSchematicBuilder<'a> {
    params: &'a Parameters,
    page_height_iu: i32,
}

impl<'a> PadsSchSchematicBuilder<'a> {
    pub fn new(params: &'a Parameters) -> PadsSchSchematicBuilder<'a> {
        PadsSchSchematicBuilder { params, page_height_iu: mils(params.sheet_size.height as i32) }
    }

    fn to_kicad_units(&self, pads_value: f64) -> i32 {
        mils(pads_value as i32)
    }

    fn to_kicad_y(&self, pads_y: f64) -> i32 {
        self.page_height_iu - self.to_kicad_units(pads_y)
    }

    pub fn create_net_labels(
        &self,
        signals: &[SchSignal],
        items: &mut Vec<SchItem>,
        signal_opc_ids: &BTreeSet<String>,
        skip_signals: &BTreeSet<String>,
    ) -> usize {
        let mut label_count = 0;
        for signal in signals {
            if signal.name.is_empty() || signal.name.starts_with('$') {
                continue;
            }
            if skip_signals.contains(&signal.name) || signal.wires.is_empty() {
                continue;
            }

            let mut opc_placements: Vec<(V2, V2)> = Vec::new();
            for wire in &signal.wires {
                if wire.vertices.len() < 2 {
                    continue;
                }
                if wire.endpoint_a.starts_with("@@@") && signal_opc_ids.contains(&wire.endpoint_a) {
                    let first = wire.vertices[0];
                    let adjacent = wire.vertices[1];
                    opc_placements.push((
                        V2::new(self.to_kicad_units(first.x), self.to_kicad_y(first.y)),
                        V2::new(self.to_kicad_units(adjacent.x), self.to_kicad_y(adjacent.y)),
                    ));
                }
                if wire.endpoint_b.starts_with("@@@") && signal_opc_ids.contains(&wire.endpoint_b) {
                    let last = wire.vertices.len() - 1;
                    let end = wire.vertices[last];
                    let adjacent = wire.vertices[last - 1];
                    opc_placements.push((
                        V2::new(self.to_kicad_units(end.x), self.to_kicad_y(end.y)),
                        V2::new(self.to_kicad_units(adjacent.x), self.to_kicad_y(adjacent.y)),
                    ));
                }
            }

            for (label_pos, adjacent_pos) in opc_placements {
                let orient = compute_label_orientation(label_pos, adjacent_pos);
                items.push(SchItem::Label(self.create_net_label(signal, label_pos, orient)));
                label_count += 1;
            }
        }
        label_count
    }

    fn create_net_label(&self, signal: &SchSignal, position: V2, orientation: SpinStyle) -> Label {
        let mut label = Label::new(LabelKind::Global);
        label.text.text = convert_net_name(&signal.name);
        label.text.pos = position;
        for field in &mut label.fields {
            field.text.pos = position;
        }
        label.shape = LabelShape::Bidi;
        set_spin_style(&mut label.text, orientation, true);
        let label_size = mils(50);
        label.text.set_text_size(V2::new(label_size, label_size), true);
        label
    }

    pub fn apply_part_attributes(&self, symbol: &mut Symbol, placement: &PartPlacement, current_sheet: &KiidPath) {
        if !placement.reference.is_empty() {
            let mut reference = placement.reference.as_str();
            let sep_pos = reference.rfind('-').or_else(|| reference.rfind('.'));
            if let Some(sep_pos) = sep_pos && reference.as_bytes().get(sep_pos + 1).is_some_and(u8::is_ascii_alphabetic) {
                reference = &reference[..sep_pos];
            }
            crate::sch::annotate::set_ref(symbol, current_sheet, &from_utf8(reference), false);
        }

        if !placement.part_type.is_empty() {
            symbol.field_mut(FieldId::Value).set_text(&from_utf8(&placement.part_type));
        }

        for attr in &placement.attributes {
            if attr.name == "PCB DECAL" || attr.name == "PCB_DECAL" || attr.name == "FOOTPRINT" {
                if !attr.value.is_empty() {
                    symbol.field_mut(FieldId::Footprint).set_text(&from_utf8(&attr.value));
                }
                break;
            }
        }

        self.apply_field_settings(symbol, placement);
    }

    fn apply_field_settings(&self, symbol: &mut Symbol, placement: &PartPlacement) {
        for attr in &placement.attributes {
            let (field_id, is_ref_or_value) = if is_reference_field(&attr.name) {
                (FieldId::Reference, true)
            } else if is_value_field(&attr.name) {
                (FieldId::Value, true)
            } else if is_footprint_field(&attr.name) {
                (FieldId::Footprint, false)
            } else {
                continue;
            };

            let is_ref = is_reference_field(&attr.name);
            let symbol_position = symbol.position;
            let field = symbol.field_mut(field_id);

            field.text.visible = if is_ref { true } else if is_ref_or_value { attr.visible } else { false };

            let mut fx = self.to_kicad_units(attr.position.x);
            if placement.mirror_flags & 1 != 0 {
                fx = -fx;
            }
            field.text.pos = symbol_position + V2::new(fx, -self.to_kicad_units(attr.position.y));

            if attr.rotation != 0.0 {
                field.text.angle = attr.rotation;
            }

            if attr.height > 0 {
                let scaled_h = (f64::from(mils(attr.height)) * PADS_SCH_TEXT_HEIGHT_SCALE) as i32;
                let scaled_w = (f64::from(mils(attr.height)) * PADS_SCH_TEXT_WIDTH_SCALE) as i32;
                field.text.set_text_size(V2::new(scaled_w, scaled_h), true);
            } else {
                let field_text_size = mils(50);
                field.text.set_text_size(V2::new(field_text_size, field_text_size), true);
            }

            if attr.width > 0 {
                field.text.thickness = mils(attr.width);
            }

            field.text.h_align = HAlign::Center;
            field.text.v_align = if is_ref { VAlign::Bottom } else { VAlign::Center };
        }
    }

    pub fn create_custom_fields(&self, symbol: &mut Symbol, placement: &PartPlacement) -> usize {
        let mut fields_created = 0;
        let mut processed_names: BTreeSet<&str> = BTreeSet::new();

        for attr in &placement.attributes {
            if is_standard_field(&attr.name) || attr.value.is_empty() {
                continue;
            }
            processed_names.insert(&attr.name);

            let field_name = from_utf8(&get_kicad_field_name(&attr.name));
            match symbol.field_by_name(&field_name) {
                Some(index) => {
                    let field = &mut symbol.fields[index];
                    field.set_text(&from_utf8(&attr.value));
                    field.text.visible = false;
                }
                None => {
                    let field = self.new_attribute_field(symbol, &field_name, attr);
                    symbol.fields.push(field);
                    fields_created += 1;
                }
            }
        }

        for (name, value) in &placement.attr_overrides {
            if value.is_empty() || processed_names.contains(name.as_str()) || is_standard_field(name) {
                continue;
            }
            let field_name = from_utf8(&get_kicad_field_name(name));
            match symbol.field_by_name(&field_name) {
                Some(index) => {
                    let field = &mut symbol.fields[index];
                    field.set_text(&from_utf8(value));
                    field.text.visible = false;
                }
                None => {
                    let ordinal = symbol.next_field_ordinal();
                    let mut field = Field::new(FieldId::User, &field_name, ordinal);
                    field.set_text(&from_utf8(value));
                    field.text.visible = false;
                    field.text.pos = symbol.position;
                    symbol.fields.push(field);
                    fields_created += 1;
                }
            }
        }
        fields_created
    }

    fn new_attribute_field(&self, symbol: &Symbol, field_name: &str, attr: &PartAttribute) -> Field {
        let ordinal = symbol.next_field_ordinal();
        let mut field = Field::new(FieldId::User, field_name, ordinal);
        field.set_text(&from_utf8(&attr.value));
        field.text.visible = false;
        field.text.pos = symbol.position + V2::new(self.to_kicad_units(attr.position.x), -self.to_kicad_units(attr.position.y));
        if attr.rotation != 0.0 {
            field.text.angle = attr.rotation;
        }
        if attr.size > 0.0 {
            let text_size = self.to_kicad_units(attr.size);
            field.text.set_text_size(V2::new(text_size, text_size), true);
        }
        field
    }

    pub fn create_title_block(&self) -> TitleBlock {
        let find_field = |candidates: &[&str]| -> String {
            for name in candidates {
                if let Some(value) = self.params.fields.get(*name) && !value.is_empty() {
                    return value.clone();
                }
            }
            String::new()
        };

        let mut title_block = TitleBlock::default();

        let mut title = find_field(&["Title", "TITLE1"]);
        if title.is_empty() {
            title = self.params.job_name.clone();
        }
        if !title.is_empty() {
            title_block.title = from_utf8(&title);
        }
        let date = find_field(&["DATE", "Release Date", "Drawn Date"]);
        if !date.is_empty() {
            title_block.date = from_utf8(&date);
        }
        let revision = find_field(&["Revision", "VER"]);
        if !revision.is_empty() {
            title_block.revision = from_utf8(&revision);
        }
        let company = find_field(&["Company Name"]);
        if !company.is_empty() {
            title_block.company = from_utf8(&company);
        }
        let comments: [(usize, &[&str]); 4] = [
            (0, &["DN", "Drawing Number"]),
            (1, &["DESIGNER"]),
            (2, &["DRAWNBY", "Drawn By"]),
            (3, &["BUILTFOR"]),
        ];
        for (index, names) in comments {
            let value = find_field(names);
            if !value.is_empty() {
                title_block.comments[index] = from_utf8(&value);
            }
        }
        title_block
    }

    pub fn create_hierarchical_sheet(&self, sheet_number: i32, total_sheets: i32, base_filename: &Path) -> (Sheet, String) {
        let mut sheet = Sheet::new();
        sheet.position = self.calculate_sheet_position(sheet_number - 1, total_sheets);
        sheet.size = V2::new(mils(2000), mils(1500));
        sheet_autoplace_fields(&mut sheet, &DrawingSettings::default());

        let stem = base_filename.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let sheet_filename = format!("{stem}_sheet{sheet_number}.kicad_sch");
        for field in &mut sheet.fields {
            match field.id {
                FieldId::SheetFilename => field.set_text(&sheet_filename),
                FieldId::SheetName => field.set_text(&format!("Sheet {sheet_number}")),
                _ => {}
            }
        }
        (sheet, sheet_filename)
    }

    fn calculate_sheet_position(&self, sheet_index: i32, total_sheets: i32) -> V2 {
        let (start_x, start_y) = (mils(500), mils(500));
        let (spacing_x, spacing_y) = (mils(2500), mils(2000));
        let columns = ((f64::from(total_sheets)).sqrt().ceil() as i32).max(1);
        let row = sheet_index / columns;
        let col = sheet_index % columns;
        V2::new(start_x + col * spacing_x, start_y + row * spacing_y)
    }
}
