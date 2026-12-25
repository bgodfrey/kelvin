// Port of KiCad 10.0.8 pcbnew/exporters/gerber_placefile_writer.cpp.

use std::path::{Path, PathBuf};

use crate::font::strings::unescape_string;
use crate::geom::box2::Box2I;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::footprint_courtyard::courtyard_cache;
use crate::pcb::export::DateTime;
use crate::pcb::footprint::{Footprint, FP_SMD, FP_THROUGH_HOLE};
use crate::pcb::text::FieldId;
use crate::pcb::item::Drawing;
use crate::pcb::item_polygons::geom_angle;
use crate::pcb::layer::*;
use crate::pcb::text_vars::shown_text;
use crate::pcb::units::{mm_to_iu, IU_PER_MILS};
use crate::plot::fmt::general;
use crate::plot::gerber_metadata::{convert_not_allowed_chars_in_gerber, GbrApertureAttrib, GbrMetadata, GBR_NETINFO_CMP, GBR_NETINFO_PAD};
use crate::plot::plotter::{base_plot_poly_chain, FillT, Plotter};

use super::brditems::{AnyPlotter, BoardPlotter, BrdItemsPlotter};
use super::pcbplot::add_gerber_x2_header;
use super::start::gerber_plotter;

const MOUNT_TYPE_STRINGS: [&str; 3] = ["Other", "SMD", "TH"];

pub struct PlacefileGerberWriter<'a> {
    board: &'a Board,
    board_path: &'a Path,
    variant: String,
    layer: PcbLayerId,
    offset: V2,
}

impl<'a> PlacefileGerberWriter<'a> {
    pub fn new(board: &'a Board, board_path: &'a Path) -> PlacefileGerberWriter<'a> {
        PlacefileGerberWriter { board, board_path, variant: String::new(), layer: UNDEFINED_LAYER, offset: V2::default() }
    }

    pub fn set_variant(&mut self, variant: &str) {
        self.variant = variant.to_string();
    }

    pub fn create_place_file(&mut self, full_filename: &Path, layer: PcbLayerId, include_brd_edges: bool, exclude_dnp: bool, exclude_bom: bool, date: &DateTime) -> Option<usize> {
        let board = self.board;
        self.layer = layer;
        let plot_opts = &board.plot_params;
        if plot_opts.use_aux_origin {
            self.offset = board.design.aux_origin;
        }
        let fp_list: Vec<usize> = board
            .footprints
            .iter()
            .enumerate()
            .filter(|(_, footprint)| {
                !footprint.excluded_from_pos_files_for_variant(&self.variant)
                    && !(exclude_dnp && footprint.dnp_for_variant(&self.variant))
                    && !(exclude_bom && footprint.excluded_from_bom_for_variant(&self.variant))
                    && footprint.layer == layer
            })
            .map(|(index, _)| index)
            .collect();
        let mut plotter = gerber_plotter(date);
        plotter.use_x2_format = true;
        plotter.use_net_attributes = true;
        add_gerber_x2_header(&mut plotter, board, self.board_path, false, date);
        plotter.set_viewport(self.offset, IU_PER_MILS / 10.0, 1.0, false);
        plotter.set_gerber_coordinates_format(6, false);
        plotter.set_creator("PCBNEW");
        let (index, side) = if layer == B_CU { (board.copper_layer_count, "Bot") } else { (1, "Top") };
        plotter.add_line_to_header(&format!("%TF.FileFunction,Component,L{index},{side}*%"));
        plotter.add_line_to_header("%TF.FilePolarity,Positive*%");
        plotter.start_plot("1");
        let flash_position_shape_diam = mm_to_iu(0.3);
        let pad1_mark_size = mm_to_iu(0.36);
        let other_pads_mark_size = mm_to_iu(0.1);
        let line_thickness = mm_to_iu(0.1);
        let allow_utf8 = true;
        let quote_option = false;
        let mut cmp_count = 0;
        for &fp_index in &fp_list {
            let footprint = &board.footprints[fp_index];
            let mut metadata = GbrMetadata::default();
            metadata.set_aperture_attrib(GbrApertureAttrib::CmpPosition);
            let reference_field = footprint.fields.iter().find(|field| field.id == FieldId::Reference).expect("a footprint has a reference");
            let reference = shown_text(board, Some(footprint), &reference_field.text, 0);
            metadata.set_cmp_reference(&convert_not_allowed_chars_in_gerber(&reference, allow_utf8, quote_option));
            metadata.set_net_attrib_type(GBR_NETINFO_CMP);
            let orientation = map_rotation_angle(footprint.orient.0, layer == B_CU);
            let mount_type = if footprint.attributes & FP_THROUGH_HOLE != 0 {
                2
            } else { usize::from(footprint.attributes & FP_SMD != 0) };
            let fp_value = unescape_string(&footprint.field_value_for_variant(&self.variant, "Value"));
            let pnp = format_cmp_pnp_metadata(
                &convert_not_allowed_chars_in_gerber(&footprint.fpid.item, allow_utf8, quote_option),
                &convert_not_allowed_chars_in_gerber(&fp_value, allow_utf8, quote_option),
                &convert_not_allowed_chars_in_gerber(&footprint.fpid.library, allow_utf8, quote_option),
                mount_type,
                orientation,
            );
            metadata.netlist_metadata.extra_data = pnp;
            plotter.flash_pad_circle(footprint.pos, flash_position_shape_diam, Some(&metadata));
            metadata.netlist_metadata.extra_data.clear();
            metadata.netlist_metadata.try_keep_previous_attributes = true;
            let mut use_fp_pads_bbox = true;
            let on_back = layer == B_CU;
            if let Some(courtyard) = courtyard_cache(footprint, if on_back { B_CRTYD } else { F_CRTYD }) {
                metadata.set_aperture_attrib(GbrApertureAttrib::CmpCourtyard);
                for outline in 0..courtyard.outline_count() {
                    let poly = courtyard.coutline(outline);
                    if poly.point_count() == 0 {
                        continue;
                    }
                    use_fp_pads_bbox = false;
                    base_plot_poly_chain(&mut plotter, poly, FillT::NoFill, line_thickness, Some(&metadata));
                }
            }
            if use_fp_pads_bbox {
                metadata.set_aperture_attrib(GbrApertureAttrib::CmpFootprint);
                let bbox = fp_pads_local_bbox(board, footprint);
                let y_sign = if layer == B_CU { -1 } else { 1 };
                let mut poly = ShapeLineChain::new();
                poly.append(V2::new(bbox.left(), y_sign * bbox.top()), false);
                poly.append(V2::new(bbox.left(), y_sign * bbox.bottom()), false);
                poly.append(V2::new(bbox.right(), y_sign * bbox.bottom()), false);
                poly.append(V2::new(bbox.right(), y_sign * bbox.top()), false);
                poly.set_closed(true);
                poly.rotate(geom_angle(footprint.orient), V2::default());
                poly.move_by(footprint.pos);
                base_plot_poly_chain(&mut plotter, &poly, FillT::NoFill, line_thickness, Some(&metadata));
            }
            let pad_key_list = self.find_pads1(footprint);
            for &pad1 in &pad_key_list {
                let pad = &footprint.pads[pad1];
                metadata.set_aperture_attrib(GbrApertureAttrib::Pad1Pos);
                metadata.set_pad_name(&pad.number, allow_utf8, quote_option);
                metadata.set_pad_pin_function(&pad.pin_function, allow_utf8, quote_option);
                metadata.set_net_attrib_type(GBR_NETINFO_PAD);
                plotter.flash_regular_polygon(pad.pos, pad1_mark_size, 4, Default::default(), Some(&metadata));
            }
            metadata.set_aperture_attrib(GbrApertureAttrib::PadOtherPos);
            metadata.set_net_attrib_type(GBR_NETINFO_PAD);
            for (pad_index, pad) in footprint.pads.iter().enumerate() {
                if pad_key_list.contains(&pad_index) || !pad.is_on_layer(layer) {
                    continue;
                }
                metadata.set_pad_name(&pad.number, allow_utf8, quote_option);
                metadata.set_pad_pin_function(&pad.pin_function, allow_utf8, quote_option);
                plotter.flash_pad_circle(pad.pos, other_pads_mark_size, Some(&metadata));
            }
            plotter.clear_all_attributes();
            cmp_count += 1;
        }
        let mut out = BoardPlotter::new(AnyPlotter::Gerber(plotter));
        if include_brd_edges {
            let mut brd_plotter = BrdItemsPlotter::new(&mut out, board, plot_opts, &self.variant, Lset::of(&[EDGE_CUTS]));
            for item in &board.drawings {
                brd_plotter.plot_board_graphic_item(item);
            }
            for &fp_index in &fp_list {
                for item in &board.footprints[fp_index].drawings {
                    if let Drawing::Shape(shape) = item {
                        if shape.layer == EDGE_CUTS {
                            brd_plotter.plot_shape(shape, Some(fp_index));
                        }
                    }
                }
            }
        }
        out.p().end_plot();
        out.write_output(full_filename.as_ref()).ok()?;
        Some(cmp_count)
    }

    fn find_pads1(&self, footprint: &Footprint) -> Vec<usize> {
        footprint
            .pads
            .iter()
            .enumerate()
            .filter(|(_, pad)| pad.is_on_layer(self.layer) && (pad.number == "1" || pad.number == "A1"))
            .map(|(index, _)| index)
            .collect()
    }
}

pub fn place_file_name(full_base_filename: &Path, layer: PcbLayerId) -> PathBuf {
    let stem = full_base_filename.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let side = if layer == B_CU { "bottom" } else { "top" };
    full_base_filename.with_file_name(format!("{stem}-pnp_{side}.gbr"))
}

fn map_rotation_angle(angle: f64, is_flipped: bool) -> f64 {
    if is_flipped {
        let mut gbr_angle = 180.0 + angle;
        if gbr_angle <= -180.0 {
            gbr_angle += 360.0;
        } else if gbr_angle > 180.0 {
            gbr_angle -= 360.0;
        }
        return gbr_angle;
    }
    angle
}

fn format_cmp_pnp_metadata(footprint: &str, value: &str, library_name: &str, mount_type: usize, orientation: f64) -> String {
    let mut text = String::new();
    if !footprint.is_empty() {
        text.push_str(&format!("%TO.CFtp,{footprint}*%\n"));
    }
    if !value.is_empty() {
        text.push_str(&format!("%TO.CVal,{value}*%\n"));
    }
    if !library_name.is_empty() {
        text.push_str(&format!("%TO.CLbN,{library_name}*%\n"));
    }
    text.push_str(&format!("%TO.CMnt,{}*%\n", MOUNT_TYPE_STRINGS[mount_type]));
    text.push_str(&format!("%TO.CRot,{}*%\n", general(orientation, 6)));
    text
}

fn fp_pads_local_bbox(board: &Board, footprint: &Footprint) -> Box2I {
    let mut bbox = Box2I::default();
    for pad in &footprint.pads {
        let mut local = pad.clone();
        local.pos -= footprint.pos;
        local.rotate(V2::default(), -footprint.orient);
        if footprint.layer == B_CU {
            crate::pcb::footprint_flip::flip_pad(board, &mut local, V2::default());
        }
        bbox.merge(&local.build_effective_shapes(board.design.max_error).bbox);
    }
    bbox
}
