// Port of KiCad 10.0.8 pcbnew/pcb_io/eagle/pcb_io_eagle.cpp: loadLibrary, loadElements, and the footprint and text
// orientation of elements.

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::footprint_flip::{flip_footprint, flip_layer};
use crate::pcb::item::Drawing;
use crate::pcb::pad::PadAttrib;
use crate::pcb::layer::*;
use crate::pcb::shape::ARC_HIGH_DEF;
use crate::pcb::text::{FieldId, HAlign, Text, VAlign};
use crate::pcb::trigo::EdaAngle;
use crate::pcb::units::ki_round;

use super::super::common::string_utils::replace_illegal_file_name_chars;
use super::parser::*;
use super::pcb_io_eagle::*;
use super::xml::XmlNode;

impl PcbIoEagle {
    pub(super) fn load_library(&mut self, lib: &XmlNode, lib_name: Option<&str>) -> Result<()> {
        let urn = lib.attr("urn");
        let library_urn = if urn.is_empty() { Eurn::default() } else { Eurn::parse(urn) };
        let Some(packages) = lib.mapped_child("packages") else { return Ok(()) };
        let lib_key = lib_name.map(|name| {
            if library_urn.is_valid() { format!("{name}_{}", library_urn.asset_id) } else { name.to_string() }
        });
        self.xpath.push("packages", "");
        for package in &packages.children {
            self.xpath.push("package", "name");
            let pack_ref = replace_illegal_file_name_chars(package.attr("name"), '_');
            self.xpath.value(&pack_ref);
            let key = match &lib_key {
                Some(lib_key) => make_key(lib_key, &pack_ref),
                None => pack_ref.clone(),
            };
            let footprint = self.make_footprint(package, &pack_ref)?;
            if self.templates.contains_key(&key) {
                return Err(EagleError::Io(format!(
                    "<package> '{pack_ref}' duplicated in <library> '{}'",
                    lib_name.unwrap_or_default()
                ).into()));
            }
            self.templates.insert(key, footprint);
            self.xpath.pop();
        }
        self.xpath.pop();
        Ok(())
    }

    pub(super) fn load_elements(&mut self, elements: Option<&XmlNode>) -> Result<()> {
        let Some(elements) = elements else { return Ok(()) };
        self.xpath.push("elements.element", "name");
        for element in elements.children.iter().filter(|e| e.name == "element") {
            let e = Eelement::parse(element)?;
            self.xpath.value(&e.name);
            let mut name_attr: Option<Eattr> = None;
            let mut value_attr: Option<Eattr> = None;
            let mut lib_key = e.library.clone();
            if let Some(urn) = &e.library_urn {
                lib_key = format!("{lib_key}_{}", urn.asset_id);
            }
            let Some(template) = self.templates.get(&make_key(&lib_key, &e.package)) else {
                return Err(EagleError::Io(format!("No '{}' package in library '{}'.", e.package, e.library).into()));
            };
            let mut footprint = duplicate_footprint(template);
            for pad in &mut footprint.pads {
                if let Some(net) = self.pads_to_nets.get(&make_key(&e.name, &pad.number)) {
                    pad.net = *net;
                }
            }
            let mut reference_preset = true;
            let mut value_preset = true;
            let delta = Self::point(e.x, e.y) - footprint.pos;
            crate::core::pcb_item::move_footprint(&mut footprint, delta);
            if footprint.reference().is_empty() {
                field_mut(&mut footprint, FieldId::Reference).text.base.visible = false;
                reference_preset = false;
            }
            if footprint.value().is_empty() {
                field_mut(&mut footprint, FieldId::Value).text.base.visible = false;
                value_preset = false;
            }
            let mut reference = e.name.clone();
            if reference.find(|c: char| !c.is_ascii_digit()) != Some(0) {
                reference.insert_str(0, "UNK");
            }
            if reference.find(|c: char| c != '#') != Some(0) {
                reference.insert_str(0, "UNK");
            }
            if reference.rfind(|c: char| !c.is_ascii_digit()) == Some(reference.len() - reference.chars().last().map_or(1, char::len_utf8)) {
                reference.push('0');
            }
            set_field_text(&mut footprint, FieldId::Reference, &reference);
            set_field_text(&mut footprint, FieldId::Value, &e.value);
            match e.smashed {
                None | Some(false) => {
                    if value_preset {
                        field_mut(&mut footprint, FieldId::Value).text.base.visible = true;
                    }
                    if reference_preset {
                        field_mut(&mut footprint, FieldId::Reference).text.base.visible = true;
                    }
                }
                Some(true) => {
                    field_mut(&mut footprint, FieldId::Value).text.base.visible = false;
                    field_mut(&mut footprint, FieldId::Reference).text.base.visible = false;
                    self.xpath.push("attribute", "name");
                    for attribute in element.children.iter().filter(|a| a.name == "attribute") {
                        let a = Eattr::parse(attribute)?;
                        if a.name == "NAME" {
                            let mut name_attr_store = a.clone();
                            match a.display.unwrap_or(DISPLAY_VALUE) {
                                DISPLAY_VALUE => {
                                    name_attr_store.name = reference.clone();
                                    if reference_preset {
                                        field_mut(&mut footprint, FieldId::Reference).text.base.visible = true;
                                    }
                                }
                                DISPLAY_NAME => {
                                    if reference_preset {
                                        set_field_text(&mut footprint, FieldId::Reference, "NAME");
                                        field_mut(&mut footprint, FieldId::Reference).text.base.visible = true;
                                    }
                                }
                                DISPLAY_BOTH => {
                                    if reference_preset {
                                        field_mut(&mut footprint, FieldId::Reference).text.base.visible = true;
                                    }
                                    name_attr_store.name = format!("{} = {}", name_attr_store.name, e.name);
                                    set_field_text(&mut footprint, FieldId::Reference, &format!("NAME = {}", e.name));
                                }
                                _ => field_mut(&mut footprint, FieldId::Reference).text.base.visible = false,
                            }
                            name_attr = Some(name_attr_store.clone());
                        } else if a.name == "VALUE" {
                            let mut value_attr_store = a.clone();
                            match a.display.unwrap_or(DISPLAY_VALUE) {
                                DISPLAY_VALUE => {
                                    value_attr_store.value = Some(e.value.clone()).filter(|v| !v.is_empty());
                                    set_field_text(&mut footprint, FieldId::Value, &e.value);
                                    if value_preset {
                                        field_mut(&mut footprint, FieldId::Value).text.base.visible = true;
                                    }
                                }
                                DISPLAY_NAME => {
                                    if value_preset {
                                        field_mut(&mut footprint, FieldId::Value).text.base.visible = true;
                                    }
                                    set_field_text(&mut footprint, FieldId::Value, "VALUE");
                                }
                                DISPLAY_BOTH => {
                                    if value_preset {
                                        field_mut(&mut footprint, FieldId::Value).text.base.visible = true;
                                    }
                                    value_attr_store.value = Some(format!("VALUE = {}", e.value));
                                    set_field_text(&mut footprint, FieldId::Value, &format!("VALUE = {}", e.value));
                                }
                                _ => field_mut(&mut footprint, FieldId::Value).text.base.visible = false,
                            }
                            value_attr = Some(value_attr_store.clone());
                        }
                    }
                    self.xpath.pop();
                }
            }
            self.orient_footprint_and_text(&mut footprint, &e, name_attr.as_ref(), value_attr.as_ref());
            self.adjust_footprint_for_design_rules(&mut footprint);
            self.board.footprints.push(footprint.into());
        }
        self.xpath.pop();
        Ok(())
    }

    fn orient_footprint_and_text(&self, footprint: &mut Footprint, e: &Eelement, name_attr: Option<&Eattr>, value_attr: Option<&Eattr>) {
        let defs: Vec<(usize, f64, bool, bool, Option<&Eattr>)> = footprint
            .fields
            .iter()
            .enumerate()
            .map(|(index, field)| {
                let attr = match field.id {
                    FieldId::Reference => name_attr,
                    FieldId::Value => value_attr,
                    _ => None,
                };
                (index, field.text.base.angle.degrees(), field.text.base.mirrored, !field.text.base.keep_upright, attr)
            })
            .collect();
        if let Some(rot) = e.rot {
            if rot.mirror {
                set_footprint_orientation(footprint, EdaAngle(rot.degrees + 180.0));
                flip_footprint_with_zones(&self.board, footprint);
            } else {
                set_footprint_orientation(footprint, EdaAngle(rot.degrees));
            }
        }
        for (index, def_degrees, def_mirror, def_spin, attr) in defs {
            let text = &mut footprint.fields[index].text;
            orient_fp_text(text, e, attr, def_degrees, def_mirror, def_spin);
        }
    }

    fn adjust_footprint_for_design_rules(&self, footprint: &mut Footprint) {
        let rules = &self.rules;
        for pad in &mut footprint.pads {
            let has_drilled_hole = pad.padstack.drill.size.x > 0 && pad.padstack.drill.size.y > 0;
            if pad.attribute == PadAttrib::Npth && rules.md_copper_dimension != 0.0 {
                pad.padstack.copper_layer_mut(F_CU).clearance = Some(rules.md_copper_dimension as i32);
            }
            if !has_drilled_hole || pad.attribute == PadAttrib::Npth || pad.shape(F_CU) != crate::pcb::padstack::PadShape::Circle {
                continue;
            }
            let padstack = &mut pad.padstack;
            let drill = f64::from(padstack.drill.size.x);
            if rules.rl_min_pad_top != 0.0 && padstack.layer_set.contains(F_CU) {
                let adjusted = (drill + rules.rl_min_pad_top * 2.0) as i32;
                if padstack.copper_layer(F_CU).shape.size.x < adjusted {
                    padstack.set_size(V2 { x: adjusted, y: adjusted }, F_CU);
                }
                if padstack.mode == crate::pcb::padstack::PadstackMode::Normal {
                    continue;
                }
            }
            if rules.rl_min_pad_bottom != 0.0 && padstack.layer_set.contains(B_CU) {
                let adjusted = (drill + rules.rl_min_pad_bottom * 2.0) as i32;
                if padstack.copper_layer(B_CU).shape.size.x < adjusted {
                    padstack.set_size(V2 { x: adjusted, y: adjusted }, B_CU);
                }
            }
            if rules.rl_min_pad_inner != 0.0 {
                for layer in padstack.layer_set.and(Lset::internal_cu()).seq() {
                    let adjusted = (drill + rules.rl_min_pad_inner * 2.0) as i32;
                    if padstack.copper_layer(layer).shape.size.x < adjusted {
                        padstack.set_size(V2 { x: adjusted, y: adjusted }, layer);
                    }
                }
            }
        }
    }
}

pub(super) fn kicad_alignment_from_eagle(align: i32) -> (VAlign, HAlign) {
    match align {
        BOTTOM_LEFT => (VAlign::Bottom, HAlign::Left),
        BOTTOM_RIGHT => (VAlign::Bottom, HAlign::Right),
        BOTTOM_CENTER => (VAlign::Bottom, HAlign::Center),
        CENTER_RIGHT => (VAlign::Center, HAlign::Right),
        CENTER_LEFT => (VAlign::Center, HAlign::Left),
        TOP_CENTER => (VAlign::Top, HAlign::Center),
        TOP_LEFT => (VAlign::Top, HAlign::Left),
        TOP_RIGHT => (VAlign::Top, HAlign::Right),
        _ => (VAlign::Center, HAlign::Center),
    }
}

fn eagle_alignment_from_kicad(v: VAlign, h: HAlign) -> i32 {
    match (v, h) {
        (VAlign::Bottom, HAlign::Left) => BOTTOM_LEFT,
        (VAlign::Bottom, HAlign::Right) => BOTTOM_RIGHT,
        (VAlign::Bottom, HAlign::Center) => BOTTOM_CENTER,
        (VAlign::Center, HAlign::Right) => CENTER_RIGHT,
        (VAlign::Center, HAlign::Left) => CENTER_LEFT,
        (VAlign::Top, HAlign::Center) => TOP_CENTER,
        (VAlign::Top, HAlign::Left) => TOP_LEFT,
        (VAlign::Top, HAlign::Right) => TOP_RIGHT,
        _ => CENTER,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn eagle_pcb_text_to_kicad_alignment(
    text: &mut Text,
    text_align: i32,
    text_degrees: f64,
    text_mirror: bool,
    text_spin: bool,
    element_degrees: f64,
    element_mirror: bool,
    element_spin: bool,
) {
    let mut align = text_align;
    let spin = text_spin != element_spin;
    let mirror = text_mirror != element_mirror;
    let text_def = EdaAngle(text_degrees).normalized().degrees();
    let element = EdaAngle(element_degrees).normalized().degrees();
    let mut degrees = (if text_mirror { -1.0 } else { 1.0 }) * text_def + element;
    degrees = EdaAngle(degrees).normalized().degrees();
    if !spin && ((!text_mirror && degrees > 90.0 && degrees <= 270.0) || (text_mirror && (90.0..270.0).contains(&degrees))) {
        align = -align;
        degrees -= 180.0;
    }
    if element_mirror {
        degrees = -degrees;
    }
    text.base.set_text_angle(EdaAngle(degrees).normalized());
    text.base.mirrored = mirror;
    text.base.keep_upright = false;
    let (v, h) = kicad_alignment_from_eagle(align);
    text.base.h_align = h;
    text.base.v_align = v;
}

fn orient_fp_text(text: &mut Text, e: &Eelement, attr: Option<&Eattr>, def_angle: f64, def_mirror: bool, def_spin: bool) {
    match attr {
        Some(a) => {
            if let Some(value) = &a.value {
                text.base.text = value.clone();
            }
            if let (Some(x), Some(y)) = (a.x, a.y) {
                text.base.pos = PcbIoEagle::point(x, y);
            }
            let ratio = a.ratio.unwrap_or(8.0);
            let fontz = text.base.size;
            let thickness = ki_round(f64::from(fontz.y) * ratio / 100.0);
            text.base.stroke_width = thickness;
            if let Some(size) = a.size {
                text.base.set_text_size(PcbIoEagle::kicad_fontsize(size, thickness));
            }
            let align = a.align.unwrap_or(BOTTOM_LEFT);
            let rot = a.rot.unwrap_or_default();
            eagle_pcb_text_to_kicad_alignment(text, align, rot.degrees, rot.mirror, rot.spin, 0.0, false, false);
        }
        None => {
            let align = eagle_alignment_from_kicad(text.base.v_align, text.base.h_align);
            let rot = e.rot.unwrap_or_default();
            eagle_pcb_text_to_kicad_alignment(text, align, def_angle, def_mirror, def_spin, rot.degrees, rot.mirror, rot.spin);
        }
    }
}

pub(super) fn field_mut(footprint: &mut Footprint, id: FieldId) -> &mut crate::pcb::text::Field {
    footprint.fields.iter_mut().find(|f| f.id == id).expect("mandatory fields exist")
}

pub(super) fn set_field_text(footprint: &mut Footprint, id: FieldId, text: &str) {
    field_mut(footprint, id).text.base.text = text.to_string();
}

pub(super) fn duplicate_footprint(template: &Footprint) -> Footprint {
    let mut footprint = template.clone();
    footprint.uuid = Kiid::random();
    for field in &mut footprint.fields {
        field.text.uuid = Kiid::random();
    }
    for pad in &mut footprint.pads {
        pad.uuid = Kiid::random();
    }
    for zone in &mut footprint.zones {
        zone.uuid = Kiid::random();
    }
    for drawing in &mut footprint.drawings {
        match drawing {
            Drawing::Shape(shape) => shape.uuid = Kiid::random(),
            Drawing::Text(text) => text.uuid = Kiid::random(),
            Drawing::Dimension(dimension) => dimension.text.uuid = Kiid::random(),
            _ => {}
        }
    }
    footprint
}

fn set_footprint_orientation(footprint: &mut Footprint, angle: EdaAngle) {
    let change = angle - footprint.orient;
    footprint.orient = angle;
    footprint.orient.normalize180();
    let centre = footprint.pos;
    for field in &mut footprint.fields {
        field.text.rotate(centre, change);
    }
    for pad in &mut footprint.pads {
        pad.rotate(centre, change);
    }
    for zone in &mut footprint.zones {
        rotate_zone(zone, centre, change);
    }
    for drawing in &mut footprint.drawings {
        match drawing {
            Drawing::Shape(shape) => shape.base.rotate(centre, change, ARC_HIGH_DEF),
            Drawing::Text(text) => text.rotate(centre, change),
            _ => {}
        }
    }
}

fn flip_footprint_with_zones(board: &Board, footprint: &mut Footprint) {
    flip_footprint(board, footprint);
    let centre_y = footprint.pos.y;
    for zone in &mut footprint.zones {
        for chain in &mut zone.outline {
            for p in &mut chain.points {
                p.y = 2 * centre_y - p.y;
            }
        }
        let mut flipped = Lset::EMPTY;
        for layer in zone.layers.seq() {
            flipped.set(flip_layer(board, layer));
        }
        zone.set_layer_set(flipped);
    }
}
