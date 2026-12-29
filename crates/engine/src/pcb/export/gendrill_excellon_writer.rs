// Port of KiCad 10.0.8 pcbnew/exporters/gendrill_excellon_writer.cpp and gendrill_excellon_writer.h.

use std::fmt::Write as _;
use std::path::Path;

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::layer::*;
use crate::pcb::padstack::PostMachiningMode;
use crate::pcb::trigo::rotate_point_about;
use crate::pcb::units::{ki_round, IU_PER_MILS, IU_PER_MM};

use super::gendrill_writer_base::*;
use super::{fixed, jobs::native, BoardFile, DateTime, Reporter, Severity, BUILD_VERSION};

pub struct ExcellonWriter<'a> {
    pub base: GendrillWriterBase<'a>,
    out: String,
    mirror: bool,
    minimal_header: bool,
    use_route_mode_for_oval: bool,
    mantissa_length: usize,
}

impl<'a> ExcellonWriter<'a> {
    pub fn new(pcb: &'a Board, board_file: BoardFile) -> ExcellonWriter<'a> {
        let mut base = GendrillWriterBase::new(pcb, board_file);
        base.zero_format = ZerosFmt::DecimalFormat;
        base.conversion_units = 0.0001;
        base.merge_pth_npth = false;
        base.drill_file_extension = "drl".to_string();
        ExcellonWriter { base, out: String::new(), mirror: false, minimal_header: false, use_route_mode_for_oval: true, mantissa_length: 3 }
    }

    pub fn set_format(&mut self, metric: bool, zeros_fmt: ZerosFmt, left_digits: i32, right_digits: i32) {
        let base = &mut self.base;
        base.units_metric = metric;
        base.zero_format = zeros_fmt;
        base.conversion_units = if metric { 1.0 / IU_PER_MM } else { 0.001 / IU_PER_MILS };
        let left = if left_digits <= 0 { if metric { 3 } else { 2 } } else { left_digits };
        let right = if right_digits <= 0 { if metric { 3 } else { 4 } } else { right_digits };
        base.precision = DrillPrecision { lhs: left, rhs: right };
    }

    pub fn set_options(&mut self, mirror: bool, minimal_header: bool, offset: V2, merge_pth_npth: bool) {
        self.mirror = mirror;
        self.base.offset = offset;
        self.minimal_header = minimal_header;
        self.base.merge_pth_npth = merge_pth_npth;
    }

    pub fn set_route_mode_for_oval_holes(&mut self, use_route_mode: bool) {
        self.use_route_mode_for_oval = use_route_mode;
    }

    pub fn get_drill_file_name(&self, span: &DrillSpan, npth: bool, merge_pth_npth: bool) -> String {
        self.base.base_drill_file_name(span, npth, merge_pth_npth)
    }

    pub fn create_drilland_map_files_set(&mut self, plot_directory: &Path, gen_map: bool, reporter: &mut Reporter) -> bool {
        let mut success = true;
        let mut hole_sets = self.base.get_unique_layer_pairs();
        if !self.base.merge_pth_npth {
            hole_sets.push(DrillSpan::new(F_CU, B_CU, false, true));
        }
        for span in &hole_sets {
            let doing_npth = if self.base.merge_pth_npth { false } else { span.is_non_plated_file };
            self.base.build_holes_list(span, doing_npth);
            if self.base.holes_count() > 0 || doing_npth || span.pair() == THROUGH_PAIR {
                let full_filename = plot_directory.join(self.get_drill_file_name(span, doing_npth, self.base.merge_pth_npth));
                let file_type = if span.pair() == THROUGH_PAIR && !span.is_backdrill {
                    if self.base.merge_pth_npth {
                        TypeFile::MixedFile
                    } else if doing_npth {
                        TypeFile::NpthFile
                    } else {
                        TypeFile::PthFile
                    }
                } else if span.is_backdrill {
                    TypeFile::NpthFile
                } else {
                    TypeFile::PthFile
                };
                self.create_drill_file(span, file_type, false);
                if crate::richio::write_text_output(&full_filename, self.out.as_bytes()).is_err() {
                    reporter.report(format!("Failed to create file '{}'.", native(&full_filename)), Severity::Error);
                    success = false;
                    break;
                }
                reporter.report(format!("Created file '{}'", native(&full_filename)), Severity::Action);
                if span.is_backdrill && self.base.holes_count() > 0 && !self.write_backdrill_layer_pair_file(plot_directory, reporter, span) {
                    success = false;
                    break;
                }
            }
        }
        if gen_map {
            success &= self.base.create_map_files_set(plot_directory, reporter);
        }
        reporter.report("Done.", Severity::Info);
        success
    }

    fn write_hole_attribute(&mut self, attribute: HoleAttribute) {
        if self.minimal_header {
            return;
        }
        self.out.push_str(match attribute {
            HoleAttribute::ViaThrough => "; #@! TA.AperFunction,Plated,PTH,ViaDrill\n",
            HoleAttribute::ViaBuried => "; #@! TA.AperFunction,Plated,Buried,ViaDrill\n",
            HoleAttribute::ViaBackdrill => "; #@! TA.AperFunction,NonPlated,BackDrill\n",
            HoleAttribute::Pad => "; #@! TA.AperFunction,Plated,PTH,ComponentDrill\n",
            HoleAttribute::PadCastellated => "; #@! TA.AperFunction,Plated,PTH,CastelletedDrill\n",
            HoleAttribute::PadPressfit => "; #@! TA.AperFunction,Plated,PTH,ComponentDrill,PressFit\n",
            HoleAttribute::Mechanical => "; #@! TA.AperFunction,NonPlated,NPTH,ComponentDrill\n",
            HoleAttribute::Unknown => "; #@! TD\n",
        });
    }

    fn create_drill_file(&mut self, span: &DrillSpan, holes_type: TypeFile, tag_backdrill_hit: bool) -> i32 {
        self.mantissa_length = if self.base.units_metric { 3 } else { 4 };
        self.out.clear();
        self.write_excellon_header(span, holes_type);
        let mut holes_count = 0;
        for index in 0..self.base.tool_list_buffer.len() {
            let tool = self.base.tool_list_buffer[index].clone();
            self.write_hole_attribute(tool.hole_attribute);
            let _ = writeln!(self.out, "T{}C{}", index + 1, fixed(f64::from(tool.diameter) * self.base.conversion_units, self.mantissa_length));
            if !self.minimal_header {
                if tool.is_backdrill {
                    let format_stub = |stub_length: i32| {
                        let stub_mm = f64::from(stub_length) / IU_PER_MM;
                        let stub_inches = stub_mm / 25.4;
                        format!("{stub_mm:.3}mm ({stub_inches:.4}\")")
                    };
                    let mut comment = "; Backdrill".to_string();
                    if let Some(min) = tool.min_stub_length {
                        comment.push_str(" stub ");
                        comment.push_str(&format_stub(min));
                        if let Some(max) = tool.max_stub_length.filter(|max| *max != min) {
                            comment.push_str(" to ");
                            comment.push_str(&format_stub(max));
                        }
                    }
                    if tool.has_post_machining {
                        comment.push_str(", post-machining");
                    }
                    comment.push('\n');
                    self.out.push_str(&comment);
                } else if tool.has_post_machining {
                    self.out.push_str("; Post-machining\n");
                }
            }
        }
        self.out.push_str("%\n");
        self.out.push_str("G90\n");
        self.out.push_str("G05\n");
        let offset = self.base.offset;
        let conversion = self.base.conversion_units;
        let holes = std::mem::take(&mut self.base.hole_list_buffer);
        let mut tool_reference = -2;
        for hole in holes.iter().filter(|hole| hole.hole_shape == 0) {
            if tool_reference != hole.tool_reference {
                tool_reference = hole.tool_reference;
                let _ = writeln!(self.out, "T{tool_reference}");
            }
            let x0 = hole.hole_pos.x - offset.x;
            let mut y0 = hole.hole_pos.y - offset.y;
            if !self.mirror {
                y0 *= -1;
            }
            self.write_hole_comments(hole, tag_backdrill_hit);
            let line = self.write_coordinates(f64::from(x0) * conversion, f64::from(y0) * conversion);
            self.out.push_str(&line);
            holes_count += 1;
        }
        tool_reference = -2;
        for hole in holes.iter().filter(|hole| hole.hole_shape != 0) {
            if tool_reference != hole.tool_reference {
                tool_reference = hole.tool_reference;
                let _ = writeln!(self.out, "T{tool_reference}");
            }
            let diam = hole.hole_size.x.min(hole.hole_size.y);
            if diam == 0 {
                continue;
            }
            let centre = hole.hole_pos - offset;
            let (mut start, mut end) = (centre, centre);
            if hole.hole_size.x < hole.hole_size.y {
                let delta = (hole.hole_size.y - hole.hole_size.x) / 2;
                start.y -= delta;
                end.y += delta;
            } else {
                let delta = (hole.hole_size.x - hole.hole_size.y) / 2;
                start.x -= delta;
                end.x += delta;
            }
            start = rotate_point_about(start, centre, hole.hole_orient);
            end = rotate_point_about(end, centre, hole.hole_orient);
            if !self.mirror {
                start.y *= -1;
                end.y *= -1;
            }
            self.write_hole_comments(hole, tag_backdrill_hit);
            if self.use_route_mode_for_oval {
                self.out.push_str("G00");
            }
            let line = self.write_coordinates(f64::from(start.x) * conversion, f64::from(start.y) * conversion);
            if self.use_route_mode_for_oval {
                self.out.push_str(&line);
                self.out.push_str("M15\nG01");
            } else {
                self.out.push_str(line.trim_end_matches('\n'));
                self.out.push_str("G85");
            }
            let line = self.write_coordinates(f64::from(end.x) * conversion, f64::from(end.y) * conversion);
            self.out.push_str(&line);
            if self.use_route_mode_for_oval {
                self.out.push_str("M16\n");
            }
            self.out.push_str("G05\n");
            holes_count += 1;
        }
        self.base.hole_list_buffer = holes;
        self.out.push_str("M30\n");
        holes_count
    }

    fn write_coordinates(&self, coord_x: f64, coord_y: f64) -> String {
        let precision = self.base.precision;
        let (mut xpad, mut ypad) = ((precision.lhs + precision.rhs) as usize, (precision.lhs + precision.rhs) as usize);
        let scale = |value: f64| (0..precision.rhs).fold(value, |v, _| v * 10.0);
        match self.base.zero_format {
            ZerosFmt::DecimalFormat => {
                let trim = |text: String| {
                    let mut text = text.trim_end_matches('0').to_string();
                    if text.ends_with('.') {
                        text.push('0');
                    }
                    text
                };
                let xs = trim(fixed(coord_x, self.mantissa_length));
                let ys = trim(fixed(coord_y, self.mantissa_length));
                format!("X{xs}Y{ys}\n")
            }
            ZerosFmt::SuppressLeading => format!("X{}Y{}\n", ki_round(scale(coord_x)), ki_round(scale(coord_y))),
            ZerosFmt::SuppressTrailing => {
                let (x, y) = (scale(coord_x), scale(coord_y));
                if x < 0.0 {
                    xpad += 1;
                }
                if y < 0.0 {
                    ypad += 1;
                }
                let trim = |text: String| {
                    let mut text = text;
                    while text.len() > 1 && text.ends_with('0') {
                        text.pop();
                    }
                    text
                };
                let xs = trim(format!("{:0xpad$}", ki_round(x)));
                let ys = trim(format!("{:0ypad$}", ki_round(y)));
                format!("X{xs}Y{ys}\n")
            }
            ZerosFmt::KeepZeros => {
                let (x, y) = (scale(coord_x), scale(coord_y));
                if x < 0.0 {
                    xpad += 1;
                }
                if y < 0.0 {
                    ypad += 1;
                }
                format!("X{:0xpad$}Y{:0ypad$}\n", ki_round(x), ki_round(y))
            }
        }
    }

    fn write_excellon_header(&mut self, span: &DrillSpan, holes_type: TypeFile) {
        self.out.push_str("M48\n");
        if !self.minimal_header {
            let now = DateTime::now();
            let _ = writeln!(self.out, "; DRILL file KiCad {BUILD_VERSION} date {}", now.iso8601());
            let mut msg = "; FORMAT={".to_string();
            if self.base.zero_format != ZerosFmt::DecimalFormat {
                msg.push_str(&self.base.precision.precision_string());
            } else {
                msg.push_str("-:-");
            }
            msg.push_str("/ absolute / ");
            msg.push_str(if self.base.units_metric { "metric" } else { "inch" });
            msg.push_str(" / ");
            msg.push_str(match self.base.zero_format {
                ZerosFmt::DecimalFormat => "decimal",
                ZerosFmt::SuppressLeading => "suppress leading zeros",
                ZerosFmt::SuppressTrailing => "suppress trailing zeros",
                ZerosFmt::KeepZeros => "keep zeros",
            });
            msg.push_str("}\n");
            self.out.push_str(&msg);
            let _ = writeln!(self.out, "; #@! TF.CreationDate,{}", now.iso8601_with_offset());
            let _ = writeln!(self.out, "; #@! TF.GenerationSoftware,Kicad,Pcbnew,{BUILD_VERSION}");
            let function = self.base.build_file_function_attribute_string(span, holes_type, true);
            let _ = writeln!(self.out, "{function}");
            self.out.push_str("FMAT,2\n");
        }
        self.out.push_str(if self.base.units_metric { "METRIC" } else { "INCH" });
        self.out.push_str(match self.base.zero_format {
            ZerosFmt::DecimalFormat | ZerosFmt::KeepZeros => "\n",
            ZerosFmt::SuppressLeading => ",TZ\n",
            ZerosFmt::SuppressTrailing => ",LZ\n",
        });
    }

    fn write_backdrill_layer_pair_file(&mut self, plot_directory: &Path, reporter: &mut Reporter, span: &DrillSpan) -> bool {
        let name = format!("{}-{}-backdrill.{}", self.base.board_file.name(), self.base.layer_pair_name(span.pair()), self.base.drill_file_extension);
        let full_filename = plot_directory.join(name);
        self.create_drill_file(span, TypeFile::NpthFile, true);
        if crate::richio::write_text_output(&full_filename, self.out.as_bytes()).is_err() {
            reporter.report(format!("Failed to create file '{}'.", native(&full_filename)), Severity::Error);
            return false;
        }
        reporter.report(format!("Created file '{}'", native(&full_filename)), Severity::Action);
        true
    }

    fn write_hole_comments(&mut self, hole: &HoleInfo, tag_backdrill_hit: bool) {
        if tag_backdrill_hit && hole.is_backdrill {
            self.out.push_str("; backdrill\n");
        }
        self.write_post_machining_comment(hole.front_post_machining, hole.front_post_machining_size, hole.front_post_machining_depth, hole.front_post_machining_angle, "front");
        self.write_post_machining_comment(hole.back_post_machining, hole.back_post_machining_size, hole.back_post_machining_depth, hole.back_post_machining_angle, "back");
    }

    fn write_post_machining_comment(&mut self, mode: Option<PostMachiningMode>, size_iu: i32, depth_iu: i32, angle_deci_degree: i32, side_label: &str) {
        let Some(mode) = mode else { return };
        let mut comment = format!(
            "; Post-machining {side_label} {}",
            if mode == PostMachiningMode::Countersink { "countersink" } else { "counterbore" }
        );
        let size = self.format_linear_value(size_iu);
        if !size.is_empty() {
            let _ = write!(comment, " dia {size}");
        }
        let depth = self.format_linear_value(depth_iu);
        if !depth.is_empty() {
            let _ = write!(comment, " depth {depth}");
        }
        if mode == PostMachiningMode::Countersink && angle_deci_degree > 0 {
            let angle = f64::from(angle_deci_degree) / 10.0;
            let text = if angle_deci_degree % 10 == 0 { format!("{angle:.0}deg") } else { format!("{angle:.1}deg") };
            let _ = write!(comment, " angle {text}");
        }
        comment.push('\n');
        self.out.push_str(&comment);
    }

    fn format_linear_value(&self, value_iu: i32) -> String {
        if value_iu <= 0 {
            return String::new();
        }
        let converted = f64::from(value_iu) * self.base.conversion_units;
        format!("{}{}", fixed(converted, self.mantissa_length), if self.base.units_metric { "mm" } else { "in" })
    }

    pub fn gen_drill_report_file(&mut self, full_file_name: &Path, reporter: &mut Reporter) -> bool {
        let text = self.base.gen_drill_report(&|base, span, npth, merge| base.base_drill_file_name(span, npth, merge));
        if crate::atomic_file::write_output(full_file_name, text.as_bytes()).is_err() {
            reporter.report(format!("Error creating drill report file '{}'", native(full_file_name)), Severity::Error);
            return false;
        }
        true
    }
}
