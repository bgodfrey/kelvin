// Port of KiCad 10.0.8 pcbnew/pcb_io/altium/altium_pcb.cpp (ParseFootprint): one footprint of a footprint library.

use std::collections::BTreeSet;

use crate::io_error::IoError;
use crate::geom::shape::{ErrorLoc, ShapeRef, ARC_HIGH_DEF};
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::import::easyedapro::pcb_board::auto_position_fields;
use crate::pcb::board::Board;
use crate::pcb::connectivity::pad_flash_layer;
use crate::pcb::drc::footprint_checks::likely_attribute;
use crate::pcb::export::Severity;
use crate::pcb::footprint::Footprint;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::pad_geom::{PadEffectiveShape, PadShapes};
use crate::pcb::padstack::{PadShape, Primitive};
use crate::pcb::text::FieldId;
use crate::pcb::units::mm_to_iu;

use super::binary_parser::{format_path, AltiumBinaryParser};
use super::parser_pcb::{record, ALibrary};
use super::parser_pcb_records::{AArc6, AComponentBody6, AFill6, APad6, ARegion6, AText6, ATrack6, AVia6};
use super::parser_utils::altium_to_kicad_lib_id;
use super::pcb::AltiumPcb;
use super::pcb_board::{field_mut, set_field_text};
use super::pcb_compound_file::AltiumPcbCompoundFile;
use super::pcb_fold::{altium_make_pad_layer_custom, altium_set_footprint_stackup};
use super::props_utils::read_string;

const ALL_LAYERS: PcbLayerId = F_CU;

fn file_not_found(path: &[&str]) -> IoError {
    IoError::new(format!("File not found: '{}'.", format_path(path)))
}

impl AltiumPcb<'_> {
    fn note_layer(&self, drawn_copper: &mut Lset, altium_layer: u32) {
        let klayer = self.get_kicad_layer(altium_layer);
        if klayer.is_copper() {
            drawn_copper.set(klayer);
        }
    }

    pub fn parse_footprint(&mut self, lib_file: &mut AltiumPcbCompoundFile, footprint_name: &str) -> Result<Footprint, IoError> {
        let footprint = self.board.footprints.len();
        self.board.footprints.push(Footprint::new().into());
        self.unicode_strings.clear();
        self.extended_primitive_information_maps.clear();

        let lib_stream_name = ["Library", "Data"];
        let lib_stream = lib_file.file.find_stream(&lib_stream_name)?.ok_or_else(|| file_not_found(&lib_stream_name))?;
        let mut lib_parser = AltiumBinaryParser::from_stream(&lib_file.file, &lib_stream)?;
        let lib_data = ALibrary::read(&mut lib_parser, &mut self.log)?;
        self.drain_log();
        self.helper_fill_mechanical_layer_assignments(&lib_data.stackup);

        let Some((fp_dir_name, footprint_stream)) = lib_file.find_lib_footprint_dir_name(footprint_name)? else {
            return Err(IoError::new(format!("Footprint directory not found: '{footprint_name}'.")));
        };
        let stream_name = [fp_dir_name.as_str(), "Data"];
        let footprint_data =
            lib_file.file.find_stream_from(Some(&footprint_stream), &["Data"])?.ok_or_else(|| file_not_found(&stream_name))?;
        let mut parser = AltiumBinaryParser::from_stream(&lib_file.file, &footprint_data)?;
        parser.read_and_set_subrecord_length();
        parser.skip_subrecord();

        let fp = &mut self.board.footprints[footprint];
        fp.fpid = altium_to_kicad_lib_id("", footprint_name);
        match lib_file.file.find_stream_from(Some(&footprint_stream), &["Parameters"])? {
            Some(parameters_data) => {
                let properties = AltiumBinaryParser::from_stream(&lib_file.file, &parameters_data)?.read_properties();
                self.board.footprints[footprint].lib_description = read_string(&properties, "DESCRIPTION", "");
            }
            None => {
                self.report(format!("File not found: '{}'.", format_path(&[&fp_dir_name, "Parameters"])), Severity::Error);
                self.board.footprints[footprint].lib_description = String::new();
            }
        }
        if let Some(extended) = lib_file.file.find_stream_from(Some(&footprint_stream), &["ExtendedPrimitiveInformation", "Data"])? {
            let mut reader = AltiumBinaryParser::from_stream(&lib_file.file, &extended)?;
            self.parse_extended_primitive_information_data(&mut reader)?;
        }

        let fp = &mut self.board.footprints[footprint];
        set_field_text(fp, FieldId::Reference, "REF**".to_string());
        set_field_text(fp, FieldId::Value, footprint_name.to_string());
        field_mut(fp, FieldId::Reference).text.base.visible = true;
        field_mut(fp, FieldId::Value).text.base.visible = true;
        for field in &mut fp.fields {
            field.text.base.size = V2::new(mm_to_iu(1.0), mm_to_iu(1.0));
            field.text.base.stroke_width = mm_to_iu(0.15);
        }

        let mut drawn_copper = Lset::EMPTY;
        let mut primitive_index = 0;
        while parser.get_remaining_bytes() >= 4 {
            let record_type = parser.peek_u8();
            match i32::from(record_type) {
                record::ARC => {
                    let arc = AArc6::read(&mut parser)?;
                    self.note_layer(&mut drawn_copper, arc.layer);
                    self.convert_arcs6_to_footprint_item(footprint, &arc, primitive_index, false)?;
                }
                record::PAD => {
                    let pad = APad6::read(&mut parser, &mut self.log)?;
                    self.drain_log();
                    self.note_layer(&mut drawn_copper, pad.layer);
                    self.convert_pads6_to_footprint_item(footprint, &pad)?;
                }
                record::VIA => {
                    let via = AVia6::read(&mut parser)?;
                    self.note_layer(&mut drawn_copper, via.layer_start);
                    self.note_layer(&mut drawn_copper, via.layer_end);
                    self.convert_vias6_to_footprint_item(footprint, &via)?;
                }
                record::TRACK => {
                    let track = ATrack6::read(&mut parser)?;
                    self.note_layer(&mut drawn_copper, track.layer);
                    self.convert_tracks6_to_footprint_item(footprint, &track, primitive_index, false)?;
                }
                record::TEXT => {
                    let text = AText6::read(&mut parser, &self.unicode_strings)?;
                    self.note_layer(&mut drawn_copper, text.layer);
                    self.convert_texts6_to_footprint_item(footprint, &text);
                }
                record::FILL => {
                    let fill = AFill6::read(&mut parser)?;
                    self.note_layer(&mut drawn_copper, fill.layer);
                    self.convert_fills6_to_footprint_item(footprint, &fill, false)?;
                }
                record::REGION => {
                    let region = ARegion6::read(&mut parser, false, &mut self.log)?;
                    self.drain_log();
                    self.note_layer(&mut drawn_copper, region.layer);
                    self.convert_shape_based_regions6_to_footprint_item(footprint, &region, primitive_index)?;
                }
                record::MODEL => {
                    let component_body = AComponentBody6::read(&mut parser)?;
                    self.convert_component_body6_to_footprint_item(lib_file, footprint, &component_body);
                }
                _ => return Err(IoError::new(format!("Record of unknown type: '{record_type}'."))),
            }
            primitive_index += 1;
        }

        let mut fp = self.board.footprints.remove(footprint).into_inner();
        fold_region_pads(&mut fp);
        number_jumpered_pads(&mut fp, &*self.board);
        auto_position_fields(&*self.board, &mut fp);
        fp.attributes |= likely_attribute(&fp);
        altium_set_footprint_stackup(&mut fp, drawn_copper, 2);

        if parser.has_parsing_error() {
            return Err(IoError::new(format!("{} stream was not parsed correctly", format_path(&stream_name))));
        }
        if parser.get_remaining_bytes() != 0 {
            return Err(IoError::new(format!("{} stream is not fully parsed", format_path(&stream_name))));
        }
        Ok(fp)
    }
}

fn is_region_pad(pad: &Pad) -> bool {
    pad.number.is_empty()
        && [ALL_LAYERS, F_CU, B_CU]
            .into_iter()
            .any(|layer| pad.shape(layer) == PadShape::Custom && !pad.padstack.copper_layer(layer).custom_shapes.is_empty())
}

fn common_copper_layer(region_pad: &Pad, named_pad: &Pad) -> PcbLayerId {
    if region_pad.is_on_layer(F_CU) && named_pad.is_on_layer(F_CU) {
        F_CU
    } else if region_pad.is_on_layer(B_CU) && named_pad.is_on_layer(B_CU) {
        B_CU
    } else {
        ALL_LAYERS
    }
}

fn merge_region_pad_into(named_pad: &mut Pad, region_pad: &Pad) {
    let layer = common_copper_layer(region_pad, named_pad);
    altium_make_pad_layer_custom(named_pad, layer, ARC_HIGH_DEF);
    let named_angle = named_pad.padstack.orientation;
    let anchor_shift = region_pad.shape_pos(ALL_LAYERS) - named_pad.shape_pos(layer);
    for prim_layer in [ALL_LAYERS, F_CU, B_CU] {
        for src in &region_pad.padstack.copper_layer(prim_layer).custom_shapes {
            let mut copy: Primitive = src.clone();
            copy.shape.base.rotate(V2::default(), region_pad.padstack.orientation, ARC_HIGH_DEF);
            copy.shape.base.move_by(anchor_shift);
            copy.shape.base.rotate(V2::default(), -named_angle, ARC_HIGH_DEF);
            named_pad.padstack.copper_layer_mut(layer).custom_shapes.push(copy);
        }
    }
    if region_pad.padstack.solder_mask_margin.is_some() && named_pad.padstack.solder_mask_margin.is_none() {
        named_pad.padstack.solder_mask_margin = region_pad.padstack.solder_mask_margin;
    }
    if region_pad.padstack.solder_paste_margin.is_some() && named_pad.padstack.solder_paste_margin.is_none() {
        named_pad.padstack.solder_paste_margin = region_pad.padstack.solder_paste_margin;
    }
    named_pad.padstack.layer_set = named_pad.padstack.layer_set.or(region_pad.padstack.layer_set);
}

fn effective_polygon(pad: &Pad, layer: PcbLayerId) -> ShapePolySet {
    let mut polygon = ShapePolySet::new();
    pad.transform_shape_to_polygon(&mut polygon, pad.padstack.effective_layer_for(layer), 0, ARC_HIGH_DEF, ErrorLoc::Inside, ARC_HIGH_DEF);
    polygon
}

fn fold_region_pads(footprint: &mut Footprint) {
    let region_pads: Vec<usize> = (0..footprint.pads.len()).filter(|&i| is_region_pad(&footprint.pads[i])).collect();
    let named_pads: Vec<usize> = (0..footprint.pads.len())
        .filter(|&i| !is_region_pad(&footprint.pads[i]) && !footprint.pads[i].number.is_empty())
        .collect();
    let mut consumed_named = BTreeSet::new();
    let mut removed = BTreeSet::new();
    for &region_index in &region_pads {
        let region_pad = &footprint.pads[region_index];
        let region_cu = if region_pad.is_on_layer(F_CU) {
            F_CU
        } else if region_pad.is_on_layer(B_CU) {
            B_CU
        } else {
            ALL_LAYERS
        };
        let outline = effective_polygon(region_pad, region_cu);
        if outline.outline_count() == 0 {
            continue;
        }
        let mut best_named = None;
        let mut best_dist_sq = i64::MAX;
        for &named_index in &named_pads {
            if consumed_named.contains(&named_index) {
                continue;
            }
            let named_pad = &footprint.pads[named_index];
            if common_copper_layer(region_pad, named_pad) == ALL_LAYERS
                && !named_pad.padstack.layer_set.and(region_pad.padstack.layer_set).and(Lset::all_cu()).any()
            {
                continue;
            }
            if !outline.contains(named_pad.pos, -1, 0, false) {
                continue;
            }
            let delta = named_pad.pos - region_pad.pos;
            let dist_sq = i64::from(delta.x) * i64::from(delta.x) + i64::from(delta.y) * i64::from(delta.y);
            if dist_sq < best_dist_sq {
                best_dist_sq = dist_sq;
                best_named = Some(named_index);
            }
        }
        if let Some(named_index) = best_named {
            let region_pad = footprint.pads[region_index].clone();
            merge_region_pad_into(&mut footprint.pads[named_index], &region_pad);
            consumed_named.insert(named_index);
            removed.insert(region_index);
        }
    }
    let mut index = 0;
    footprint.pads.retain(|_| {
        index += 1;
        !removed.contains(&(index - 1))
    });
}

fn shape_ref<'a>(effective: &'a PadEffectiveShape, shapes: &'a PadShapes) -> ShapeRef<'a> {
    match effective {
        PadEffectiveShape::Null => ShapeRef::Null,
        PadEffectiveShape::Hole(hole) => ShapeRef::Segment(hole),
        PadEffectiveShape::Circle(circle) => ShapeRef::Circle(circle),
        PadEffectiveShape::Layer(layer) => ShapeRef::Compound(&shapes.layers[layer]),
    }
}

fn effective_shape(pad: &Pad, shapes: &PadShapes, layer: PcbLayerId, board: &Board) -> PadEffectiveShape {
    let flash = pad.attribute != PadAttrib::Pth || pad_flash_layer(pad, layer, |_| true);
    pad.effective_shape(shapes, layer, flash, board)
}

fn number_jumpered_pads(footprint: &mut Footprint, board: &Board) {
    let shapes: Vec<PadShapes> = footprint.pads.iter().map(|pad| pad.build_effective_shapes(ARC_HIGH_DEF)).collect();
    let mut changes = true;
    while changes {
        changes = false;
        for first in 0..footprint.pads.len() {
            for second in first + 1..footprint.pads.len() {
                if footprint.pads[first].number.is_empty() == footprint.pads[second].number.is_empty() {
                    continue;
                }
                for layer in footprint.pads[first].padstack.layer_set.seq() {
                    let (pad1, pad2) = (&footprint.pads[first], &footprint.pads[second]);
                    let shape1 = effective_shape(pad1, &shapes[first], layer, board);
                    let shape2 = effective_shape(pad2, &shapes[second], layer, board);
                    if shape_ref(&shape1, &shapes[first]).collide(&shape_ref(&shape2, &shapes[second]), 0, None, None) {
                        if pad1.number.is_empty() {
                            footprint.pads[first].number = footprint.pads[second].number.clone();
                        } else {
                            footprint.pads[second].number = footprint.pads[first].number.clone();
                        }
                        changes = true;
                    }
                }
            }
        }
    }
}
