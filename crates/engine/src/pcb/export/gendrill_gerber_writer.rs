// Port of KiCad 10.0.8 pcbnew/exporters/gendrill_gerber_writer.cpp and gendrill_gerber_writer.h.

use std::path::Path;

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::layer::*;
use crate::pcb::pad::PadProp;
use crate::pcb::trigo::{rotate_point, EdaAngle, ANGLE_90};
use crate::pcb::units::{IU_PER_MILS, IU_PER_MM};

use super::gendrill_writer_base::*;
use crate::pcb::plot::pcbplot::add_gerber_x2_header;
use crate::pcb::plot::start::gerber_plotter;
use crate::plot::gerber::GerberPlotter;
use crate::plot::gerber_metadata::{GbrApertureAttrib, GbrMetadata, GBR_NETINFO_CMP};
use crate::plot::plotter::Plotter;
use super::{jobs::native, BoardFile, DateTime, Reporter, Severity};

pub struct GerberWriter<'a> {
    pub base: GendrillWriterBase<'a>,
}

const FEATURES: [Ipc4761Feature; 8] = [
    Ipc4761Feature::Filled,
    Ipc4761Feature::Capped,
    Ipc4761Feature::CoveredBack,
    Ipc4761Feature::CoveredFront,
    Ipc4761Feature::PluggedBack,
    Ipc4761Feature::PluggedFront,
    Ipc4761Feature::TentedBack,
    Ipc4761Feature::TentedFront,
];

impl<'a> GerberWriter<'a> {
    pub fn new(pcb: &'a Board, board_file: BoardFile) -> GerberWriter<'a> {
        let mut base = GendrillWriterBase::new(pcb, board_file);
        base.zero_format = ZerosFmt::SuppressLeading;
        base.conversion_units = 1.0;
        base.units_metric = true;
        base.drill_file_extension = "gbr".to_string();
        base.merge_pth_npth = false;
        GerberWriter { base }
    }

    pub fn set_format(&mut self, right_digits: i32) {
        self.base.conversion_units = 1.0 / IU_PER_MM;
        self.base.precision = DrillPrecision { lhs: 4, rhs: if right_digits == 6 { 6 } else { 5 } };
    }

    pub fn set_options(&mut self, offset: V2) {
        self.base.offset = offset;
    }

    pub fn get_drill_file_name(&self, span: &DrillSpan, npth: bool, merge_pth_npth: bool) -> String {
        let name = self.base.base_drill_file_name(span, npth, merge_pth_npth);
        let stem = name.strip_suffix(".gbr").unwrap_or(&name);
        format!("{stem}-drl.gbr")
    }

    pub fn create_drilland_map_files_set(&mut self, plot_directory: &Path, gen_map: bool, gen_tenting: bool, reporter: &mut Reporter) -> bool {
        let mut success = true;
        self.base.merge_pth_npth = false;
        let mut hole_sets = self.base.get_unique_layer_pairs();
        hole_sets.push(DrillSpan::new(F_CU, B_CU, false, true));
        for span in &hole_sets {
            let doing_npth = span.is_non_plated_file;
            self.base.build_holes_list(span, doing_npth);
            if self.base.holes_count() == 0 {
                continue;
            }
            let full_filename = plot_directory.join(self.get_drill_file_name(span, doing_npth, false));
            let is_non_plated = doing_npth || span.is_backdrill;
            let text = self.create_drill_file(is_non_plated, span);
            if crate::richio::write_text_output(&full_filename, text.as_ref()).is_err() {
                reporter.report(format!("Failed to create file '{}'.", native(&full_filename)), Severity::Error);
                success = false;
                break;
            }
            reporter.report(format!("Created file '{}'.", native(&full_filename)), Severity::Action);
            if span.is_backdrill {
                let name = format!("{}-{}-backdrill-drl.gbr", self.base.board_file.name(), self.base.layer_pair_name(span.pair()));
                let full_filename = plot_directory.join(name);
                let text = self.create_drill_file(true, span);
                if crate::richio::write_text_output(&full_filename, text.as_ref()).is_err() {
                    reporter.report(format!("Failed to create file '{}'.", native(&full_filename)), Severity::Error);
                    success = false;
                    break;
                }
                reporter.report(format!("Created file '{}'.", native(&full_filename)), Severity::Action);
            }
            if doing_npth {
                continue;
            }
            for feature in FEATURES {
                if !gen_tenting && matches!(feature, Ipc4761Feature::TentedBack | Ipc4761Feature::TentedFront) {
                    continue;
                }
                if !self.has_via_type(feature) {
                    continue;
                }
                let full_filename = plot_directory.join(self.base.get_protection_file_name(span, feature));
                let text = self.create_protection_file(feature);
                if crate::richio::write_text_output(&full_filename, text.as_ref()).is_err() {
                    reporter.report(format!("Failed to create file '{}'.", native(&full_filename)), Severity::Error);
                    success = false;
                } else {
                    reporter.report(format!("Created file '{}'.", native(&full_filename)), Severity::Action);
                }
            }
        }
        if gen_map {
            success &= self.base.create_map_files_set(plot_directory, reporter);
        }
        reporter.report("Done.", Severity::Info);
        success
    }

    fn new_plotter(&self) -> GerberPlotter {
        let date = DateTime::now();
        let mut plotter = gerber_plotter(&date);
        plotter.use_x2_format = true;
        plotter.use_net_attributes = true;
        plotter.disable_apert_macros = false;
        add_gerber_x2_header(&mut plotter, self.base.pcb, &self.base.board_file.path, false, &date);
        plotter.set_viewport(self.base.offset, IU_PER_MILS / 10.0, 1.0, false);
        plotter.set_gerber_coordinates_format(self.base.precision.rhs, false);
        plotter.set_creator("PCBNEW");
        plotter
    }

    fn create_protection_file(&self, feature: Ipc4761Feature) -> String {
        let mut plotter = self.new_plotter();
        let (name, attrib) = match feature {
            Ipc4761Feature::Capped => ("Capping", "Capping"),
            Ipc4761Feature::Filled => ("Filling", "Filling"),
            Ipc4761Feature::CoveredBack => ("Covering-Back", "Covering"),
            Ipc4761Feature::CoveredFront => ("Covering-Front", "Covering"),
            Ipc4761Feature::PluggedBack => ("Plugging-Back", "Plugging"),
            Ipc4761Feature::PluggedFront => ("Plugging-Front", "Plugging"),
            Ipc4761Feature::TentedBack => ("Tenting-Back", "Tenting"),
            Ipc4761Feature::TentedFront => ("Tenting-Front", "Tenting"),
        };
        plotter.add_line_to_header(&format!("%TF,FileFunction,Other,{name}*%"));
        plotter.add_line_to_header("%TF.FilePolarity,Positive*%");
        plotter.start_plot("1");
        for hole in &self.base.hole_list_buffer {
            let HoleParent::Via(index) = hole.item_parent else { continue };
            let via = self.base.via(index);
            let width = |layer: PcbLayerId| via.padstack.copper_layer(layer).shape.size.x;
            let (top, bottom) = via.layer_pair();
            let (skip, diameter) = match feature {
                Ipc4761Feature::Filled => (!hole.hole_filled, hole.hole_diameter),
                Ipc4761Feature::Capped => (!hole.hole_capped, hole.hole_diameter),
                Ipc4761Feature::CoveredBack => (!hole.hole_bot_covered, width(bottom)),
                Ipc4761Feature::CoveredFront => (!hole.hole_top_covered, width(top)),
                Ipc4761Feature::PluggedBack => (!hole.hole_bot_plugged, hole.hole_diameter),
                Ipc4761Feature::PluggedFront => (!hole.hole_top_plugged, hole.hole_diameter),
                Ipc4761Feature::TentedBack => (!hole.hole_bot_tented, width(bottom)),
                Ipc4761Feature::TentedFront => (!hole.hole_top_tented, width(top)),
            };
            if skip {
                continue;
            }
            let mut metadata = GbrMetadata::default();
            metadata.set_custom_aperture_attrib(attrib);
            plotter.flash_pad_circle(hole.hole_pos, diameter, Some(&metadata));
        }
        finish(plotter)
    }

    fn create_drill_file(&self, is_npth: bool, span: &DrillSpan) -> String {
        let mut plotter = self.new_plotter();
        let file_type = if is_npth { TypeFile::NpthFile } else { TypeFile::PthFile };
        plotter.add_line_to_header(&self.base.build_file_function_attribute_string(span, file_type, false));
        plotter.add_line_to_header("%TF.FilePolarity,Positive*%");
        plotter.start_plot("1");
        let mut last_item_is_via = true;
        for hole in &self.base.hole_list_buffer {
            let hole_pos = hole.hole_pos;
            let mut metadata = GbrMetadata::default();
            match hole.item_parent {
                HoleParent::Via(_) => {
                    metadata.set_aperture_attrib(if hole.is_backdrill { GbrApertureAttrib::Backdrill } else { GbrApertureAttrib::ViaDrill });
                    if !last_item_is_via {
                        plotter.end_block(None);
                    }
                    last_item_is_via = true;
                }
                HoleParent::Pad { footprint, pad } => {
                    last_item_is_via = false;
                    let footprint = &self.base.pcb.footprints[footprint];
                    let pad = &footprint.pads[pad];
                    metadata.set_aperture_attrib(match pad.property {
                        PadProp::Castellated => GbrApertureAttrib::CastellatedDrill,
                        PadProp::Pressfit => GbrApertureAttrib::PressfitDrill,
                        _ if hole.hole_shape != 0 => GbrApertureAttrib::CmpOblongDrill,
                        _ => GbrApertureAttrib::CmpDrill,
                    });
                    metadata.set_cmp_reference(footprint.reference());
                    metadata.set_net_attrib_type(GBR_NETINFO_CMP);
                }
            }
            if hole.hole_shape != 0 {
                let (start, end) = convert_oblong_to_segment(hole.hole_size, hole.hole_orient);
                let width = hole.hole_size.x.min(hole.hole_size.y);
                if width == 0 {
                    continue;
                }
                plotter.thick_segment(start + hole_pos, end + hole_pos, width, Some(&metadata));
            } else {
                let diameter = hole.hole_size.x.min(hole.hole_size.y);
                plotter.flash_pad_circle(hole_pos, diameter, Some(&metadata));
            }
        }
        finish(plotter)
    }

    fn has_via_type(&self, feature: Ipc4761Feature) -> bool {
        self.base.hole_list_buffer.iter().filter(|hole| hole.is_via()).any(|hole| match feature {
            Ipc4761Feature::Filled => hole.hole_filled,
            Ipc4761Feature::Capped => hole.hole_capped,
            Ipc4761Feature::CoveredBack => hole.hole_bot_covered,
            Ipc4761Feature::CoveredFront => hole.hole_top_covered,
            Ipc4761Feature::PluggedBack => hole.hole_bot_plugged,
            Ipc4761Feature::PluggedFront => hole.hole_top_plugged,
            Ipc4761Feature::TentedBack => hole.hole_bot_tented,
            Ipc4761Feature::TentedFront => hole.hole_top_tented,
        })
    }

    pub fn gen_drill_report_file(&mut self, full_file_name: &Path, reporter: &mut Reporter) -> bool {
        let text = self.base.gen_drill_report(&|base, span, npth, merge| {
            let name = base.base_drill_file_name(span, npth, merge);
            let stem = name.strip_suffix(".gbr").unwrap_or(&name).to_string();
            format!("{stem}-drl.gbr")
        });
        if crate::atomic_file::write_output(full_file_name, text.as_bytes()).is_err() {
            reporter.report(format!("Error creating drill report file '{}'", native(full_file_name)), Severity::Error);
            return false;
        }
        true
    }
}

fn convert_oblong_to_segment(size: V2, orient: EdaAngle) -> (V2, V2) {
    let (mut size, mut orient) = (size, orient);
    if size.x > size.y {
        std::mem::swap(&mut size.x, &mut size.y);
        orient = orient + ANGLE_90;
    }
    let deltaxy = size.y - size.x;
    let start = rotate_point(V2 { x: 0, y: deltaxy / 2 }, orient);
    let end = rotate_point(V2 { x: 0, y: -deltaxy / 2 }, orient);
    (start, end)
}

fn finish(mut plotter: GerberPlotter) -> String {
    plotter.end_plot();
    String::from_utf8(plotter.base.out).expect("a Gerber file is text")
}
