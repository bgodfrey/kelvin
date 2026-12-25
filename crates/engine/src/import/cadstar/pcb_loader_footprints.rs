// Port of KiCad 10.0.8 pcbnew/pcb_io/cadstar/cadstar_pcb_archive_loader.cpp (loadComponentLibrary, loadLibraryFigures, loadLibraryCoppers, loadLibraryAreas, loadLibraryPads, getKiCadPad, getPadReference, loadComponents, loadComponentAttributes, addAttribute).

use crate::io_error::IoError;
use crate::core::pcb_item::move_footprint;
use crate::geom::box2::Box2I;
use crate::geom::vector2d::V2L;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::drc::geometry::zone_bbox;
use crate::pcb::footprint::{Footprint, LibId};
use crate::pcb::footprint_flip::{flip_footprint, flip_layer};
use crate::pcb::item::Drawing;
use crate::pcb::layer::{Lset, B_CU, B_MASK, B_PASTE, CMTS_USER, DWGS_USER, ECO1_USER, ECO2_USER, F_CU, F_MASK, F_PASTE, UNDEFINED_LAYER};
use crate::pcb::pad::{Pad, PadAttrib, RECT_CHAMFER_BOTTOM_LEFT, RECT_CHAMFER_TOP_LEFT};
use crate::pcb::padstack::{DrillShape, PadShape, Primitive};
use crate::pcb::polyline::LineChain;
use crate::pcb::shape::{FillType, LineStyle, Shape, ShapeType, Stroke};
use crate::pcb::text::{Field, FieldId, HAlign, Text, VAlign};
use crate::pcb::trigo::{rotate_point, EdaAngle, ANGLE_0, ANGLE_180};
use crate::pcb::units::mm_to_iu;
use crate::pcb::zone::Zone;

use super::archive::{Result, UNDEFINED_VALUE};
use super::archive_items::AttributeLocation;
use super::archive_parser::{Alignment, ShapeType as CadstarShapeType, COMPONENT_NAME_2_ATTRID, COMPONENT_NAME_ATTRID, PART_NAME_ATTRID};
use super::pcb_loader::CadstarPcbArchiveLoader;
use super::pcb_loader_draw::{fix_text_position_no_alignment, model_poly_set, Transform};
use super::pcb_library::{ComponentPad, PadSide, SymdefPcb};
use super::pcb_parser::{LayerType, PadShapeType};

const RECT_CHAMFER_ALL: i32 = 15;

pub(super) fn set_footprint_position(footprint: &mut Footprint, pos: V2) {
    let delta = pos - footprint.pos;
    move_footprint(footprint, delta);
}

pub(super) fn set_footprint_orientation(footprint: &mut Footprint, angle: EdaAngle, max_error: i32) {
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
        for chain in zone.outline.iter_mut().chain(zone.fills.values_mut().flat_map(|fill| fill.outlines.iter_mut())) {
            chain.rotate(change, centre);
        }
    }
    for drawing in &mut footprint.drawings {
        if let Drawing::Shape(shape) = drawing {
            shape.base.rotate(centre, change, max_error);
        }
    }
}

fn mirror_chain_y(chain: &mut LineChain, centre_y: i32) {
    for point in &mut chain.points {
        point.y = 2 * centre_y - point.y;
    }
}

fn flip_zone(board: &Board, zone: &mut Zone, centre: V2) {
    for chain in &mut zone.outline {
        mirror_chain_y(chain, centre.y);
    }
    let fills = std::mem::take(&mut zone.fills);
    for (layer, mut fill) in fills {
        for chain in &mut fill.outlines {
            mirror_chain_y(chain, centre.y);
        }
        zone.fills.insert(flip_layer(board, layer), fill);
    }
    let mut flipped = Lset::EMPTY;
    for layer in zone.layers.seq() {
        flipped.set(flip_layer(board, layer));
    }
    zone.set_layer_set(flipped);
}

fn flip_footprint_left_right(board: &Board, footprint: &mut Footprint) {
    flip_footprint(board, footprint);
    let centre = footprint.pos;
    let mut zones = std::mem::take(&mut footprint.zones);
    for zone in &mut zones {
        flip_zone(board, zone, centre);
    }
    footprint.zones = zones;
    let new_orientation = footprint.orient + ANGLE_180;
    set_footprint_orientation(footprint, new_orientation, board.design.max_error);
}

fn duplicate_footprint(footprint: &Footprint) -> Footprint {
    let mut copy = footprint.clone();
    copy.uuid = Kiid::random();
    for field in &mut copy.fields {
        field.text.uuid = Kiid::random();
    }
    for pad in &mut copy.pads {
        pad.uuid = Kiid::random();
    }
    for zone in &mut copy.zones {
        zone.uuid = Kiid::random();
    }
    for drawing in &mut copy.drawings {
        if let Drawing::Shape(shape) = drawing {
            shape.uuid = Kiid::random();
        }
    }
    copy
}

fn footprint_bbox_without_text(footprint: &Footprint, max_error: i32) -> Box2I {
    let mut bbox = Box2I::new(footprint.pos, V2L::new(0, 0));
    bbox.inflate_by(mm_to_iu(0.25));
    for drawing in &footprint.drawings {
        let layer = drawing.layer();
        if layer.0 > UNDEFINED_LAYER.0 && footprint.private_layers.contains(layer) {
            continue;
        }
        if [CMTS_USER, DWGS_USER, ECO1_USER, ECO2_USER].contains(&layer) {
            continue;
        }
        if let Drawing::Shape(shape) = drawing {
            bbox.merge(&shape.base.bounding_box(max_error));
        }
    }
    for pad in &footprint.pads {
        bbox.merge(&pad.build_effective_shapes(max_error).bbox);
    }
    for zone in &footprint.zones {
        bbox.merge(&zone_bbox(zone));
    }
    bbox
}

fn auto_position_fields(footprint: &mut Footprint, max_error: i32) {
    let mut bbox = footprint_bbox_without_text(footprint, max_error);
    bbox.inflate_by(mm_to_iu(0.2));
    for (id, top) in [(FieldId::Reference, true), (FieldId::Value, false)] {
        let field = footprint.fields.iter_mut().find(|f| f.id == id).expect("mandatory fields exist");
        let text = &mut field.text.base;
        if text.pos != V2::ZERO {
            continue;
        }
        text.h_align = HAlign::Center;
        text.v_align = VAlign::Center;
        text.set_text_angle(ANGLE_0);
        text.pos.x = bbox.center().x;
        text.pos.y = if top { bbox.top() - text.size.y / 2 } else { bbox.bottom() + text.size.y / 2 };
    }
}

fn field_mut(footprint: &mut Footprint, id: FieldId) -> &mut Field {
    footprint.fields.iter_mut().find(|f| f.id == id).expect("mandatory fields exist")
}

fn add_user_field(footprint: &mut Footprint, name: &str, value: &str) -> usize {
    let mut text = Text::new_in_footprint(footprint.pos, footprint.layer);
    text.base.text = value.to_string();
    let ordinal = footprint.next_field_ordinal();
    footprint.fields.push(Field { text, id: FieldId::User, ordinal, name: name.to_string() });
    footprint.fields.len() - 1
}

fn get_pad_reference(footprint: &Footprint, cadstar_pad_id: i64) -> Result<usize> {
    let index = (cadstar_pad_id - 1) as usize;
    if index >= footprint.pads.len() {
        return Err(IoError::new(format!("Unable to find pad index '{cadstar_pad_id}' in footprint '{}'.", footprint.reference())));
    }
    Ok(index)
}

impl CadstarPcbArchiveLoader<'_> {
    pub(super) fn load_component_library(&mut self) -> Result<()> {
        for (key, component) in &self.a.library.component_definitions {
            let component_layer = if let Some(first) = component.base.figures.values().next() {
                first.layer_id.clone()
            } else if let Some(first) = component.base.texts.values().next() {
                first.layer_id.clone()
            } else {
                String::new()
            };
            if !component_layer.is_empty() && self.get_layer_type(&component_layer) == LayerType::NoLayer {
                continue;
            }
            let mut footprint = Footprint::new();
            set_footprint_position(&mut footprint, self.get_kicad_point(component.base.origin.v2()));
            let lib_id = LibId::parse(&component.base.build_lib_name());
            footprint.fpid = lib_id.clone();
            self.load_library_figures(component, &mut footprint);
            self.load_library_areas(component, &mut footprint);
            self.load_library_pads(component, &mut footprint);
            self.load_library_coppers(component, &mut footprint)?;
            set_footprint_position(&mut footprint, V2::ZERO);
            field_mut(&mut footprint, FieldId::Reference).text.base.text = "REF**".into();
            field_mut(&mut footprint, FieldId::Value).text.base.text = lib_id.item.clone();
            auto_position_fields(&mut footprint, self.board.design.max_error);
            self.library_map.entry(key.clone()).or_insert(footprint);
        }
        Ok(())
    }

    fn load_library_figures(&mut self, component: &SymdefPcb, footprint: &mut Footprint) {
        for fig in component.base.figures.values() {
            for layer in self.get_kicad_layer_set(&fig.layer_id).seq() {
                let thickness = self.get_line_thickness(&fig.line_code_id);
                let shapes = self.draw_cadstar_shape(&fig.shape, layer, thickness, &Transform::NONE);
                footprint.drawings.extend(shapes.into_iter().map(Drawing::Shape));
            }
        }
    }

    fn load_library_coppers(&mut self, component: &SymdefPcb, footprint: &mut Footprint) -> Result<()> {
        for comp_copper in &component.component_coppers {
            let line_thickness = self.get_copper_width(&comp_copper.copper_code_id);
            let layers = self.get_kicad_layer_set(&comp_copper.layer_id);
            let copper_layers = Lset::all_cu().and(layers);
            let mut remaining_layers = layers;
            if !comp_copper.associated_pad_ids.is_empty() && copper_layers.count() > 0 && comp_copper.shape.type_ == CadstarShapeType::Solid {
                let pad_at = |id: &i64| {
                    component.component_pads.get(id).cloned().ok_or_else(|| IoError::new(format!("map::at: pad '{id}'")))
                };
                let mut anchor_pad = None;
                for pad_id in &comp_copper.associated_pad_ids {
                    let pad = pad_at(pad_id)?;
                    if !pad.pcb_only_pad {
                        anchor_pad = Some(pad);
                        break;
                    }
                }
                let anchor_pad = match anchor_pad {
                    Some(pad) => pad,
                    None => pad_at(&comp_copper.associated_pad_ids[0])?,
                };
                let mut pad = Pad::new(footprint.pos, self.board.copper_layer_count);
                pad.set_attribute(PadAttrib::Smd);
                pad.padstack.layer_set = copper_layers;
                pad.number = if anchor_pad.identifier.is_empty() { anchor_pad.id.to_string() } else { anchor_pad.identifier.clone() };
                let anchorpadcode = self.get_pad_code(&anchor_pad.pad_code_id);
                let mut anchor_size = self.get_kicad_length(anchorpadcode.shape.size);
                let anchor_pos = self.get_kicad_point(anchor_pad.position.v2());
                if anchor_size <= 0 {
                    anchor_size = 1;
                }
                {
                    let shape = &mut pad.padstack.copper_layer_mut(F_CU).shape;
                    shape.shape = PadShape::Custom;
                    shape.anchor_shape = PadShape::Circle;
                    shape.size = V2::new(anchor_size, anchor_size);
                }
                pad.pos = anchor_pos;
                let mut shape_polys = self.get_poly_set_from_cadstar_shape(&comp_copper.shape, line_thickness, &Transform::NONE);
                shape_polys.move_by(-anchor_pos);
                add_primitive_poly(&mut pad, &shape_polys);
                let number = pad.number.clone();
                for pad_id in &comp_copper.associated_pad_ids {
                    let index = get_pad_reference(footprint, *pad_id)?;
                    footprint.pads[index].number = number.clone();
                }
                footprint.pads.push(pad);
                self.librarycopperpads
                    .entry(component.base.id.clone())
                    .or_default()
                    .entry(anchor_pad.id)
                    .or_default()
                    .push(footprint.pads.len() as i64);
                remaining_layers = remaining_layers.without(copper_layers).or(copper_layers.without(remaining_layers));
            }
            if remaining_layers.any() {
                for layer in remaining_layers.seq() {
                    let shapes = self.draw_cadstar_shape(&comp_copper.shape, layer, line_thickness, &Transform::NONE);
                    footprint.drawings.extend(shapes.into_iter().map(Drawing::Shape));
                }
            }
        }
        Ok(())
    }

    fn load_library_areas(&mut self, component: &SymdefPcb, footprint: &mut Footprint) {
        for area in component.component_areas.values() {
            if area.no_vias || area.no_tracks {
                let mut zone = self.get_zone_from_cadstar_shape(&area.shape, 0);
                if self.is_layer_set(&area.layer_id) {
                    zone.set_layer_set(self.get_kicad_layer_set(&area.layer_id));
                } else {
                    zone.set_layer_set(Lset::of(&[self.get_kicad_layer(&area.layer_id)]));
                }
                zone.is_rule_area = true;
                zone.do_not_allow_pads = false;
                zone.name = area.id.clone();
                zone.do_not_allow_tracks = area.no_tracks;
                zone.do_not_allow_zone_fills = area.no_tracks;
                zone.do_not_allow_vias = area.no_vias;
                footprint.zones.push(zone);
            } else {
                let mut lib_name = component.base.reference_name.clone();
                if !component.base.alternate.is_empty() {
                    lib_name += &format!(" ({})", component.base.alternate);
                }
                self.error(format!(
                    "The CADSTAR area '{}' in library component '{lib_name}' does not have a KiCad equivalent. The area is neither a via nor route keepout area. The area was not imported.",
                    area.id
                ));
            }
        }
    }

    fn load_library_pads(&mut self, component: &SymdefPcb, footprint: &mut Footprint) {
        for pad in component.component_pads.values() {
            let pad = self.get_kicad_pad(pad, footprint);
            footprint.pads.push(pad);
        }
    }

    fn get_kicad_pad(&mut self, cadstar_pad: &ComponentPad, parent: &Footprint) -> Pad {
        let mut cs_padcode = self.get_pad_code(&cadstar_pad.pad_code_id);
        let mut error_msg = String::new();
        let mut pad = Pad::new(parent.pos, self.board.copper_layer_count);
        let mut pad_layer_set = match cadstar_pad.side {
            PadSide::Maximum => Lset::of(&[B_CU, B_PASTE, B_MASK]),
            PadSide::Minimum => Lset::of(&[F_CU, F_PASTE, F_MASK]),
            PadSide::ThroughHole => Lset::all_cu_mask(self.num_copper_layers).or(Lset::of(&[F_MASK, B_MASK, F_PASTE, B_PASTE])),
        };
        pad.set_attribute(PadAttrib::Smd);
        pad.padstack.solder_mask_margin = Some(0);
        pad.padstack.solder_paste_margin = Some(0);
        pad.padstack.solder_paste_margin_ratio = Some(0.0);
        let mut complex_pad_error_logged = false;
        for (layer, shape) in &cs_padcode.reassigns {
            let ki_layer = self.get_kicad_layer(layer);
            if shape.size == 0 {
                if ki_layer.0 > UNDEFINED_LAYER.0 {
                    pad_layer_set.reset(ki_layer);
                }
            } else {
                let new_margin = self.get_kicad_length(shape.size - cs_padcode.shape.size) / 2;
                if ki_layer == F_MASK || ki_layer == B_MASK {
                    let margin = &mut pad.padstack.solder_mask_margin;
                    if margin.is_none_or(|local| local.abs() < new_margin.abs()) {
                        *margin = Some(new_margin);
                    }
                } else if ki_layer == F_PASTE || ki_layer == B_PASTE {
                    let margin = &mut pad.padstack.solder_paste_margin;
                    if margin.is_none_or(|local| local.abs() < new_margin.abs()) {
                        *margin = Some(new_margin);
                    }
                } else if !complex_pad_error_logged {
                    complex_pad_error_logged = true;
                    error_msg += &format!(
                        "\n - The CADSTAR pad definition '{}' is a complex pad stack, which is not supported in KiCad. Please review the imported pads as they may require manual correction.",
                        cs_padcode.name
                    );
                }
            }
        }
        pad.padstack.layer_set = pad_layer_set;
        pad.number = if cadstar_pad.pcb_only_pad {
            String::new()
        } else if cadstar_pad.identifier.is_empty() {
            cadstar_pad.id.to_string()
        } else {
            cadstar_pad.identifier.clone()
        };
        if cs_padcode.shape.size == 0 {
            if cs_padcode.drill_diameter == UNDEFINED_VALUE && cadstar_pad.side == PadSide::ThroughHole {
                pad.set_attribute(PadAttrib::Smd);
                pad.padstack.layer_set = Lset::of(&[F_MASK]);
            }
            cs_padcode.shape.size = 1;
        }
        let mut pad_offset = V2::ZERO;
        let mut drill_offset = V2::ZERO;
        let cs_shape = cs_padcode.shape;
        let size = self.get_kicad_length(cs_shape.size);
        let long_size = self.get_kicad_length(cs_shape.size + cs_shape.left_length + cs_shape.right_length);
        let length_offset = self.get_kicad_length(cs_shape.left_length / 2 - cs_shape.right_length / 2);
        {
            let props = &mut pad.padstack.copper_layer_mut(F_CU).shape;
            match cs_shape.shape_type {
                PadShapeType::Annulus | PadShapeType::Circle => {
                    props.shape = PadShape::Circle;
                    props.size = V2::new(size, size);
                }
                PadShapeType::Bullet => {
                    props.shape = PadShape::ChamferedRect;
                    props.size = V2::new(long_size, size);
                    props.chamfered_rect_positions = RECT_CHAMFER_BOTTOM_LEFT | RECT_CHAMFER_TOP_LEFT;
                    props.round_rect_radius_ratio = 0.5;
                    props.chamfered_rect_ratio = 0.0;
                    pad_offset.x = length_offset;
                }
                PadShapeType::Diamond => {
                    let size_of_square = (f64::from(size) * 2.0_f64.sqrt()) as i32;
                    props.shape = PadShape::Rectangle;
                    props.chamfered_rect_ratio = 0.5;
                    props.size = V2::new(size_of_square, size_of_square);
                    pad_offset.x = length_offset;
                }
                PadShapeType::Finger => {
                    props.shape = PadShape::Oval;
                    props.size = V2::new(long_size, size);
                    pad_offset.x = length_offset;
                }
                PadShapeType::Octagon => {
                    props.shape = PadShape::ChamferedRect;
                    props.chamfered_rect_positions = RECT_CHAMFER_ALL;
                    props.chamfered_rect_ratio = 0.25;
                    props.size = V2::new(size, size);
                }
                PadShapeType::Rectangle => {
                    props.shape = PadShape::Rectangle;
                    props.size = V2::new(long_size, size);
                    pad_offset.x = length_offset;
                }
                PadShapeType::RoundedRect => {
                    props.shape = PadShape::RoundRect;
                    let radius = self.get_kicad_length(cs_shape.internal_feature);
                    let min_r = props.size.x.min(props.size.y);
                    if min_r > 0 {
                        props.round_rect_radius_ratio = f64::from(radius) / f64::from(min_r);
                    }
                    props.size = V2::new(long_size, size);
                    pad_offset.x = length_offset;
                }
                PadShapeType::Square => {
                    props.shape = PadShape::Rectangle;
                    props.size = V2::new(size, size);
                }
            }
        }
        if cs_padcode.relief_clearance != UNDEFINED_VALUE {
            pad.padstack.copper_layer_mut(F_CU).thermal_gap = Some(self.get_kicad_length(cs_padcode.relief_clearance));
        }
        if cs_padcode.relief_width != UNDEFINED_VALUE {
            pad.padstack.copper_layer_mut(F_CU).thermal_spoke_width = Some(self.get_kicad_length(cs_padcode.relief_width));
        }
        if cs_padcode.drill_diameter != UNDEFINED_VALUE {
            let drill = self.get_kicad_length(cs_padcode.drill_diameter);
            if cs_padcode.slot_length != UNDEFINED_VALUE {
                pad.padstack.drill.shape = DrillShape::Oblong;
                pad.padstack.drill.size = V2::new(self.get_kicad_length(cs_padcode.slot_length + cs_padcode.drill_diameter), drill);
            } else {
                pad.padstack.drill.shape = DrillShape::Circle;
                pad.padstack.drill.size = V2::new(drill, drill);
            }
            drill_offset.x = -self.get_kicad_length(cs_padcode.drill_xoffset);
            drill_offset.y = self.get_kicad_length(cs_padcode.drill_yoffset);
            pad.set_attribute(if cs_padcode.plated { PadAttrib::Pth } else { PadAttrib::Npth });
        } else {
            pad.padstack.drill.size = V2::ZERO;
        }
        if cs_padcode.slot_orientation != 0 {
            let lset = pad.padstack.layer_set.and(Lset::all_cu());
            if lset.any() {
                let layer = lset.first();
                let max_error = self.board.design.max_error;
                let mut pad_outline = ShapePolySet::new();
                pad.pos = V2::ZERO;
                pad.transform_shape_to_polygon(&mut pad_outline, layer, 0, max_error, ErrorLoc::Inside, max_error);
                let mut pad_shape = Shape::new(ShapeType::Poly);
                pad_shape.base.fill = FillType::FilledShape;
                pad_shape.base.poly = model_poly_set(&pad_outline);
                pad_shape.base.stroke = Stroke::new(0, LineStyle::Default);
                pad_shape.base.move_by(pad_offset - drill_offset);
                pad_shape.base.rotate(V2::ZERO, ANGLE_180 - self.get_angle(cs_padcode.slot_orientation), max_error);
                if shape_poly_contains(&pad_shape, V2::ZERO) {
                    let props = &mut pad.padstack.copper_layer_mut(F_CU);
                    props.shape.anchor_shape = PadShape::Rectangle;
                    props.shape.size = V2::new(4, 4);
                    props.shape.shape = PadShape::Custom;
                    props.custom_shapes.push(Primitive { shape: pad_shape, proxy: false });
                    pad_offset = V2::ZERO;
                } else {
                    cs_padcode.slot_orientation = 0;
                    drill_offset = V2::ZERO;
                    error_msg += &format!(
                        "\n - The CADSTAR pad definition '{}' has the hole shape outside the pad shape. The hole has been moved to the center of the pad.",
                        cs_padcode.name
                    );
                }
            } else {
                cs_padcode.slot_orientation = 0;
                pad.padstack.copper_layer_mut(F_CU).shape.offset = drill_offset;
            }
        } else {
            pad.padstack.copper_layer_mut(F_CU).shape.offset = drill_offset;
        }
        let pad_orientation = self.get_angle(cadstar_pad.orient_angle) + self.get_angle(cs_shape.orient_angle);
        pad_offset = rotate_point(pad_offset, pad_orientation);
        drill_offset = rotate_point(drill_offset, pad_orientation);
        pad.pos = self.get_kicad_point(cadstar_pad.position.v2()) - pad_offset - drill_offset;
        pad.set_orientation(pad_orientation + self.get_angle(cs_padcode.slot_orientation));
        if !self.padcodes_tested.contains(&cs_padcode.id) && !error_msg.is_empty() {
            self.error(format!("The CADSTAR pad definition '{}' has import errors: {error_msg}", cs_padcode.name));
            self.padcodes_tested.insert(cs_padcode.id);
        }
        pad
    }

    pub(super) fn load_components(&mut self) -> Result<()> {
        for comp in self.a.layout.components.values() {
            if !comp.variant_id.is_empty() && comp.variant_parent_component_id != comp.id {
                continue;
            }
            let Some(lib_footprint) = self.library_map.get(&comp.symdef_id) else {
                return Err(IoError::new(format!("Unable to find component '{}' in the library (Symdef ID: '{}')", comp.name, comp.symdef_id)));
            };
            let mut footprint = duplicate_footprint(lib_footprint);
            if let Some(part) = self.a.parts.part_definitions.get(&comp.part_id) && part.definition.pins.len() == footprint.pads.len() {
                for pin in part.definition.pins.values() {
                    let mut pin_name = pin.name.clone();
                    if pin_name.is_empty() {
                        pin_name = pin.identifier.clone();
                    }
                    if pin_name.is_empty() {
                        pin_name = pin.id.to_string();
                    }
                    let index = get_pad_reference(&footprint, pin.id)?;
                    footprint.pads[index].number = pin_name;
                }
            }
            if !comp.pad_exceptions.is_empty() {
                let fp_lib_entry = self.a.library.component_definitions.get(&comp.symdef_id).ok_or_else(|| IoError::new(format!("map::at: symdef '{}'", comp.symdef_id)))?;
                for (pad_id, pad_ex) in &comp.pad_exceptions {
                    let mut cs_pad = fp_lib_entry.component_pads.get(pad_id).cloned().ok_or_else(|| IoError::new(format!("map::at: pad '{pad_id}'")))?;
                    let moved = cs_pad.position.v2() - fp_lib_entry.base.origin.v2() + self.design_center;
                    cs_pad.position = super::archive_parser::Point::new(moved.x, moved.y);
                    if !pad_ex.pad_code.is_empty() {
                        cs_pad.pad_code_id = pad_ex.pad_code.clone();
                    }
                    if pad_ex.override_exits {
                        cs_pad.exits = pad_ex.exits;
                    }
                    if pad_ex.override_orientation {
                        cs_pad.orient_angle = pad_ex.orient_angle;
                    }
                    if pad_ex.override_side {
                        cs_pad.side = pad_ex.side;
                    }
                    let index = get_pad_reference(&footprint, pad_ex.id)?;
                    let pad_number = footprint.pads[index].number.clone();
                    let mut ki_pad = self.get_kicad_pad(&cs_pad, &footprint);
                    ki_pad.number = pad_number;
                    footprint.pads[index] = ki_pad;
                }
            }
            field_mut(&mut footprint, FieldId::Value).text.base.text = String::new();
            let max_error = self.board.design.max_error;
            set_footprint_position(&mut footprint, self.get_kicad_point(comp.origin.v2()));
            set_footprint_orientation(&mut footprint, self.get_angle(comp.orient_angle), max_error);
            field_mut(&mut footprint, FieldId::Reference).text.base.text = comp.name.clone();
            if comp.mirror {
                let mut mirrored_angle = -self.get_angle(comp.orient_angle);
                mirrored_angle.normalize180();
                set_footprint_orientation(&mut footprint, mirrored_angle, max_error);
                flip_footprint_left_right(&self.board, &mut footprint);
            }
            self.load_component_attributes(comp, &mut footprint);
            if !comp.part_id.is_empty() && comp.part_id != "NO_PART" {
                footprint.lib_description = self.get_part(&comp.part_id).map(|part| part.definition.name.clone()).unwrap_or_default();
            }
            self.board.footprints.push(footprint.into());
            self.component_map.entry(comp.id.clone()).or_insert(self.board.footprints.len() - 1);
        }
        Ok(())
    }

    fn load_component_attributes(&mut self, component: &super::pcb_layout::Component, footprint: &mut Footprint) {
        for attrval in component.attribute_values.values() {
            if attrval.has_location {
                self.add_attribute(&attrval.attribute_location, &attrval.attribute_id, footprint, &attrval.value);
            }
        }
        for textloc in component.text_locations.values() {
            let attrval = if textloc.attribute_id == COMPONENT_NAME_ATTRID {
                String::new()
            } else if textloc.attribute_id == COMPONENT_NAME_2_ATTRID {
                "${REFERENCE}".to_string()
            } else if textloc.attribute_id == PART_NAME_ATTRID {
                self.get_part(&component.part_id).map(|part| part.name.clone()).unwrap_or_default()
            } else {
                Self::get_attribute_value(&textloc.attribute_id, &component.attribute_values)
            };
            self.add_attribute(&textloc.location, &textloc.attribute_id, footprint, &attrval);
        }
    }

    fn add_attribute(&mut self, attr_loc: &AttributeLocation, attribute_id: &str, footprint: &mut Footprint, attribute_value: &str) {
        let index = if attribute_id == COMPONENT_NAME_ATTRID {
            footprint.fields.iter().position(|f| f.id == FieldId::Reference).expect("mandatory fields exist")
        } else if attribute_id == PART_NAME_ATTRID {
            let index = if footprint.value().is_empty() {
                let value = field_mut(footprint, FieldId::Value);
                value.text.base.text = attribute_value.to_string();
                footprint.fields.iter().position(|f| f.id == FieldId::Value).expect("mandatory fields exist")
            } else {
                add_user_field(footprint, attribute_id, attribute_value)
            };
            footprint.fields[index].text.base.visible = false;
            index
        } else if attribute_id != COMPONENT_NAME_2_ATTRID && self.get_attribute_name(attribute_id) == "Value" {
            if !footprint.value().is_empty() {
                let mut copy = field_mut(footprint, FieldId::Value).clone();
                copy.text.uuid = Kiid::random();
                footprint.fields.push(copy);
            }
            let value = field_mut(footprint, FieldId::Value);
            value.text.base.text = attribute_value.to_string();
            value.text.base.visible = false;
            footprint.fields.iter().position(|f| f.id == FieldId::Value).expect("mandatory fields exist")
        } else {
            let index = add_user_field(footprint, attribute_id, attribute_value);
            footprint.fields[index].text.base.visible = false;
            index
        };
        let pos = self.get_kicad_point(attr_loc.position.v2());
        let layer = self.get_kicad_layer(&attr_loc.layer_id);
        let mut angle = self.get_angle(attr_loc.orient_angle);
        let field = &mut footprint.fields[index];
        field.text.base.pos = pos;
        field.text.base.render_cache = None;
        field.text.layer = layer;
        field.text.base.mirrored = attr_loc.mirror;
        field.text.base.set_text_angle(angle);
        if attr_loc.mirror {
            angle = -field.text.base.angle;
            field.text.base.set_text_angle(angle);
        }
        let mut text = std::mem::take(&mut field.text.base);
        self.apply_text_code(&mut text, &attr_loc.text_code_id);
        text.keep_upright = false;
        if attr_loc.alignment == Alignment::NoAlignment {
            fix_text_position_no_alignment(&mut text);
        }
        super::pcb_loader_draw::apply_alignment(&mut text, attr_loc.alignment);
        footprint.fields[index].text.base = text;
    }
}

fn add_primitive_poly(pad: &mut Pad, poly: &ShapePolySet) {
    let mut poly_no_hole = poly.clone();
    if poly_no_hole.has_holes() {
        poly_no_hole.fracture(true);
    }
    for ii in 0..poly_no_hole.outline_count() {
        let mut item = Shape::new(ShapeType::Poly);
        item.base.fill = FillType::FilledShape;
        let outline = poly_no_hole.coutline(ii);
        let points: Vec<V2> = (0..outline.point_count()).map(|i| outline.cpoint(i)).collect();
        let mut chain = LineChain::default();
        for point in points {
            chain.append(point);
        }
        chain.set_closed(true);
        item.base.poly = vec![vec![chain]];
        item.base.stroke = Stroke::new(0, LineStyle::Solid);
        pad.padstack.copper_layer_mut(F_CU).custom_shapes.push(Primitive { shape: item, proxy: false });
    }
}

fn shape_poly_contains(shape: &Shape, point: V2) -> bool {
    let mut poly = ShapePolySet::new();
    for polygon in &shape.base.poly {
        for (index, chain) in polygon.iter().enumerate() {
            let geom = crate::pcb::shape_geom::geom_chain(chain);
            if index == 0 {
                poly.add_outline(&geom);
            } else {
                poly.add_hole(&geom, -1);
            }
        }
    }
    poly.contains(point, -1, 0, false)
}
