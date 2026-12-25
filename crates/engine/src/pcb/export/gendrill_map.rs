// Port of KiCad 10.0.8 pcbnew/exporters/gendrill_writer_base.cpp (CreateMapFilesSet, genDrillMapFile, plotDrillMarks).

use std::path::Path;

use crate::drawing_sheet::{PageInfo, PageSizeType};
use crate::font::{Angle, HAlign, Metrics, TextAttributes, VAlign};
use crate::geom::{V2, V2D};
use crate::pcb::footprint_bbox::{compute_bounding_box, BoardVisibility};
use crate::pcb::item::Drawing;
use crate::pcb::item_polygons::geom_angle;
use crate::pcb::layer::*;
use crate::pcb::plot::brditems::{AnyPlotter, BoardPlotter, BrdItemsPlotter};
use crate::pcb::plot::params::PlotParams;
use crate::pcb::plot::pcbplot::add_gerber_x2_header;
use crate::pcb::plot::start::new_plotter;
use crate::pcb::units::{ki_round, mm_to_iu, IU_PER_MILS, IU_PER_MM};
use crate::plot::dxf::DxfUnits;
use crate::plot::render_settings::RenderSettings;
use crate::plot::{default_plot_extension, PageSettings, PlotFormat, Plotter, USE_DEFAULT_LINE_WIDTH};
use crate::settings::color4d::Color4d;

use super::gendrill_writer_base::*;
use super::{jobs::native, DateTime, Reporter, Severity};

fn get_marker_best_pen_size(marker_diameter: i32) -> i32 {
    let bestsize = marker_diameter / 10;
    bestsize.max(mm_to_iu(0.1))
}

fn get_sketch_oval_best_pen_size() -> i32 {
    mm_to_iu(0.1)
}

fn get_default_pen_size() -> i32 {
    mm_to_iu(0.2)
}

fn tool_counts(tool: &DrillTool) -> String {
    let mut extra_info = String::new();
    if tool.hole_attribute == HoleAttribute::PadCastellated {
        extra_info.push_str(", castellated");
    } else if tool.hole_attribute == HoleAttribute::PadPressfit {
        extra_info.push_str(", press-fit");
    }
    if tool.is_backdrill {
        match tool.min_stub_length {
            Some(min_stub) => {
                let min_stub = f64::from(min_stub) / IU_PER_MM;
                match tool.max_stub_length {
                    Some(max_stub) if tool.max_stub_length != tool.min_stub_length => {
                        extra_info.push_str(&format!(", backdrill stub {min_stub:.3}-{:.3}mm", f64::from(max_stub) / IU_PER_MM));
                    }
                    _ => extra_info.push_str(&format!(", backdrill stub {min_stub:.3}mm")),
                }
            }
            None => extra_info.push_str(", backdrill"),
        }
    }
    if tool.has_post_machining {
        extra_info.push_str(", post-machined");
    }
    if tool.total_count == 1 && tool.oval_count == 0 {
        format!("(1 hole{extra_info})")
    } else if tool.total_count == 1 {
        format!("(1 slot{extra_info})")
    } else if tool.oval_count == 0 {
        format!("({} holes{extra_info})", tool.total_count)
    } else if tool.oval_count == 1 {
        format!("({} holes + 1 slot{extra_info})", tool.total_count - 1)
    } else {
        format!("({} holes + {} slots{extra_info})", tool.total_count - tool.oval_count, tool.oval_count)
    }
}

impl GendrillWriterBase<'_> {
    pub fn create_map_files_set(&mut self, plot_directory: &Path, reporter: &mut Reporter) -> bool {
        let mut hole_sets = self.get_unique_layer_pairs();
        if !self.merge_pth_npth {
            hole_sets.push(DrillSpan::new(F_CU, B_CU, false, true));
        }
        for span in &hole_sets {
            let doing_npth = span.is_non_plated_file;
            self.build_holes_list(span, doing_npth);
            if self.holes_count() > 0 || doing_npth || span.pair() == THROUGH_PAIR {
                let name = self.base_drill_file_name(span, doing_npth, self.merge_pth_npth);
                let stem = name.rsplit_once('.').map_or(name.as_str(), |(stem, _)| stem);
                let full_file_name = plot_directory.join(format!("{stem}-drl_map.{}", default_plot_extension(self.map_file_fmt)));
                if !self.gen_drill_map_file(&full_file_name, self.map_file_fmt) {
                    reporter.report(format!("Failed to create file '{}'.", native(&full_file_name)), Severity::Error);
                    return false;
                }
                reporter.report(format!("Created file '{}'.", native(&full_file_name)), Severity::Action);
            }
        }
        true
    }

    fn gen_drill_map_file(&self, full_file_name: &Path, format: PlotFormat) -> bool {
        let mut scale = 1.0;
        let mut offset = self.offset;
        let page_info = PageInfo::standard(PageSizeType::A4, false);
        let mut bottom_limit = 0;
        let plot_opts = PlotParams::default();
        let bbbox = compute_bounding_box(self.pcb, &BoardVisibility::default(), true, true);
        let format = if format == PlotFormat::Hpgl { PlotFormat::Pdf } else { format };
        let date = DateTime::now();
        let Some(any) = new_plotter(format, &date) else { unreachable!("HPGL became PDF") };
        let mut plotter = BoardPlotter::new(any);
        let page_settings = PageSettings {
            size_mils: V2D { x: page_info.width_mils, y: page_info.height_mils },
            type_name: page_info.type_as_string().to_string(),
            portrait: page_info.portrait,
        };
        match format {
            PlotFormat::Gerber => {
                plotter.p().set_viewport(offset, IU_PER_MILS / 10.0, scale, false);
                plotter.p().set_gerber_coordinates_format(5, false);
            }
            PlotFormat::Dxf => {
                if let AnyPlotter::Dxf(dxf) = &mut plotter.plotter {
                    dxf.set_units(if self.units_metric { DxfUnits::Mm } else { DxfUnits::Inch });
                }
                plotter.p().set_page_settings(page_settings);
                plotter.p().set_viewport(offset, IU_PER_MILS / 10.0, scale, false);
            }
            _ => {
                let page_size_iu = V2D::new(IU_PER_MILS * page_info.width_mils, IU_PER_MILS * page_info.height_mils).to_v2();
                let margin = mm_to_iu(10.0);
                let xscale = f64::from(page_size_iu.x - 2 * margin) / bbbox.width() as f64;
                let ypagesize_for_board = ki_round(f64::from(page_size_iu.y) * 0.6);
                let yscale = f64::from(ypagesize_for_board - margin) / bbbox.height() as f64;
                scale = xscale.min(yscale).min(3.0);
                let centre = bbbox.centre();
                offset.x = ki_round(f64::from(centre.x) - (f64::from(page_size_iu.x) / 2.0) / scale);
                offset.y = ki_round(f64::from(centre.y) - (f64::from(ypagesize_for_board) / 2.0) / scale);
                bottom_limit = (f64::from(page_size_iu.y - margin) / scale.min(1.0)) as i32;
                plotter.p().set_page_settings(page_settings);
                plotter.p().set_viewport(offset, IU_PER_MILS / 10.0, scale, false);
            }
        }
        plotter.p().set_creator("PCBNEW");
        plotter.p().set_color_mode(false);
        let render_settings = RenderSettings { default_pen_width: get_default_pen_size(), ..RenderSettings::default() };
        plotter.p().set_render_settings(render_settings);
        if !plotter.p().open_file(&full_file_name.to_string_lossy()) {
            return false;
        }
        if let Some(gerber) = plotter.gerber() {
            gerber.disable_apert_macros = false;
            gerber.use_x2_format = true;
            gerber.use_net_attributes = false;
            add_gerber_x2_header(gerber, self.pcb, &self.board_file.path, false, &date);
            gerber.add_line_to_header("%TF.FileFunction,Drillmap*%");
            gerber.add_line_to_header("%TF.FilePolarity,Positive*%");
        }
        plotter.p().start_plot("1");
        {
            let mut itemplotter = BrdItemsPlotter::new(&mut plotter, self.pcb, &plot_opts, "", Lset::of(&[DWGS_USER]));
            for item in &self.pcb.drawings {
                if let Drawing::Shape(shape) = item {
                    if shape.layer == EDGE_CUTS {
                        let mut dummy_shape = shape.clone();
                        dummy_shape.layer = DWGS_USER;
                        itemplotter.plot_shape(&dummy_shape, None);
                    }
                }
            }
            for (index, footprint) in self.pcb.footprints.iter().enumerate() {
                for item in &footprint.drawings {
                    if let Drawing::Shape(shape) = item {
                        if shape.layer == EDGE_CUTS {
                            let mut dummy_shape = shape.clone();
                            dummy_shape.layer = DWGS_USER;
                            itemplotter.plot_shape(&dummy_shape, Some(index));
                        }
                    }
                }
            }
        }
        let p = plotter.p();
        let text_margin_after_symbol = mm_to_iu(2.0);
        p.set_current_line_width(-1, None);
        self.plot_drill_marks(p);
        let char_size = mm_to_iu(2.0);
        let char_scale = (1.0f64).min(1.0 / scale);
        let scaled_char_size = f64::from(char_size) * char_scale;
        let text_width = ki_round(scaled_char_size / 10.0);
        let mut intervalle = ki_round(scaled_char_size) + text_width;
        let mut plot_x = ki_round(f64::from(bbbox.x()) + f64::from(text_margin_after_symbol) * char_scale);
        let mut plot_y = bbbox.bottom() + intervalle;
        let attrs = TextAttributes {
            stroke_width: text_width,
            angle: Angle::ZERO,
            size: V2::new(ki_round(scaled_char_size), ki_round(scaled_char_size)),
            halign: HAlign::Left,
            valign: VAlign::Center,
            multiline: false,
            ..TextAttributes::default()
        };
        p.plot_text(V2::new(plot_x, plot_y), &Color4d::UNSPECIFIED, "Drill Map:", &attrs, None, &Metrics::DEFAULT, None);
        let mut max_line_len = 0;
        for (ii, tool) in (0..).zip(self.tool_list_buffer.iter()) {
            if tool.total_count == 0 {
                continue;
            }
            plot_y += intervalle;
            if bottom_limit != 0 && plot_y + intervalle > bottom_limit {
                plot_y = bbbox.bottom() + intervalle;
                plot_x += max_line_len + mm_to_iu(10.0);
                max_line_len = 0;
            }
            let plot_diam = tool.diameter.min(ki_round(scaled_char_size));
            let x = ki_round(f64::from(plot_x) - f64::from(text_margin_after_symbol) * char_scale - f64::from(plot_diam) / 2.0);
            let y = ki_round(f64::from(plot_y) + scaled_char_size);
            p.set_current_line_width(get_marker_best_pen_size(plot_diam), None);
            p.marker(V2::new(x, y), plot_diam, ii);
            p.set_current_line_width(-1, None);
            let mut msg = format!("{:.3}mm / {:.4}\" ", diameter_in_mm(f64::from(tool.diameter)), diameter_in_inches(f64::from(tool.diameter)));
            msg.push_str(&tool_counts(tool));
            if tool.hole_not_plated && !tool.is_backdrill {
                msg.push_str(" (not plated)");
            }
            p.plot_text(V2::new(plot_x, y), &Color4d::UNSPECIFIED, &msg, &attrs, None, &Metrics::DEFAULT, None);
            intervalle = ki_round((scaled_char_size + f64::from(text_width)) * 1.2);
            let minimum = f64::from(plot_diam) + IU_PER_MM / scale + f64::from(text_width);
            if f64::from(intervalle) < minimum {
                intervalle = minimum as i32;
            }
            let text_len = (msg.chars().count() as f64 * (scaled_char_size + f64::from(text_width))) as i32;
            max_line_len = max_line_len.max(text_len + plot_diam);
        }
        p.end_plot();
        plotter.write_output(full_file_name).is_ok()
    }

    fn plot_drill_marks(&self, plotter: &mut dyn Plotter) {
        for hole in &self.hole_list_buffer {
            plotter.set_current_line_width(get_marker_best_pen_size(hole.hole_diameter), None);
            plotter.marker(hole.hole_pos, hole.hole_diameter, (hole.tool_reference - 1) as u32);
            if hole.hole_shape != 0 {
                plotter.thick_oval(hole.hole_pos, hole.hole_size, geom_angle(hole.hole_orient), get_sketch_oval_best_pen_size(), None);
            }
        }
        plotter.set_current_line_width(USE_DEFAULT_LINE_WIDTH, None);
    }
}
