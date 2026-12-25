// Port of KiCad 10.0.8 bitmap2component/bitmap2component.cpp.

pub mod image;
pub mod potrace;

#[cfg(test)]
mod tests;

use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::util::ki_round;
use crate::kiid::Kiid;
use crate::libeval::units::format_g;
use crate::pcb::board::MAJOR_MINOR_VERSION;
use crate::pcb::export::export_gencad_writer::fmt_double;
use potrace::{Bitmap, DPoint, Params, Segment, Sign, TracedPath};

const PCB_IU_PER_MM: f64 = 1e6;
const SCH_IU_PER_MM: f64 = 1e4;
const PL_IU_PER_MM: f64 = 1e3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    Symbol,
    SymbolPaste,
    Footprint,
    PostScript,
    DrawingSheet,
}

#[derive(Clone, Debug)]
pub struct Conversion {
    pub data: String,
    pub errors: Vec<String>,
}

struct BitmapConvInfo<'a> {
    data: String,
    errors: Vec<String>,
    format: OutputFormat,
    pixmap_width: i32,
    pixmap_height: i32,
    scale_x: f64,
    scale_y: f64,
    paths: &'a [TracedPath],
    cmp_name: &'static str,
}

pub fn convert_bitmap(bitmap: &Bitmap, format: OutputFormat, dpi_x: i32, dpi_y: i32, layer: &str) -> Conversion {
    let params = Params { turdsize: 0, opttolerance: 0.2, ..Params::default() };
    let paths = potrace::trace(&params, bitmap);
    let (scale_x, scale_y) = match format {
        OutputFormat::DrawingSheet => (PL_IU_PER_MM * 25.4 / f64::from(dpi_x), PL_IU_PER_MM * 25.4 / f64::from(dpi_y)),
        OutputFormat::PostScript => (1.0, 1.0),
        OutputFormat::Symbol | OutputFormat::SymbolPaste => (SCH_IU_PER_MM * 25.4 / f64::from(dpi_x), -SCH_IU_PER_MM * 25.4 / f64::from(dpi_y)),
        OutputFormat::Footprint => (PCB_IU_PER_MM * 25.4 / f64::from(dpi_x), PCB_IU_PER_MM * 25.4 / f64::from(dpi_y)),
    };
    let mut info = BitmapConvInfo {
        data: String::new(),
        errors: Vec::new(),
        format,
        pixmap_width: bitmap.w,
        pixmap_height: bitmap.h,
        scale_x,
        scale_y,
        paths: &paths,
        cmp_name: "LOGO",
    };
    info.create_output_data(layer);
    Conversion { data: info.data, errors: info.errors }
}

impl BitmapConvInfo<'_> {
    fn output_data_header(&mut self, brd_layer_name: &str) {
        let mut ypos = f64::from(self.pixmap_height) / 2.0 * self.scale_y;
        match self.format {
            OutputFormat::PostScript => {
                self.data += "%!PS-Adobe-3.0 EPSF-3.0\n";
                self.data += &format!("%%BoundingBox: 0 0 {} {}\n", self.pixmap_width, self.pixmap_height);
                self.data += "gsave\n";
            }
            OutputFormat::Footprint => {
                self.data += &format!(
                    "(footprint \"{}\" (version 20221018) (generator \"bitmap2component\") (generator_version \"{}\")\n  (layer \"F.Cu\")\n",
                    self.cmp_name, MAJOR_MINOR_VERSION
                );
                self.data += "  (attr board_only exclude_from_pos_files exclude_from_bom)\n";
                self.data += &format!(
                    "  (fp_text reference \"G***\" (at 0 0) (layer \"{}\")\n      (effects (font (size 1.5 1.5) (thickness 0.3)))\n    (uuid {})\n  )\n",
                    brd_layer_name,
                    Kiid::random()
                );
                self.data += &format!(
                    "  (fp_text value \"{}\" (at 0.75 0) (layer \"{}\") hide\n      (effects (font (size 1.5 1.5) (thickness 0.3)))\n    (uuid {})\n  )\n",
                    self.cmp_name,
                    brd_layer_name,
                    Kiid::random()
                );
            }
            OutputFormat::DrawingSheet => {
                self.data += &format!("(kicad_wks (version 20220228) (generator \"bitmap2component\") (generator_version \"{MAJOR_MINOR_VERSION}\")\n");
                self.data += "  (setup (textsize 1.5 1.5)(linewidth 0.15)(textlinewidth 0.15)\n";
                self.data += "  (left_margin 10)(right_margin 10)(top_margin 10)(bottom_margin 10))\n";
                self.data += "  (polygon (name \"\") (pos 0 0) (linewidth 0.01)\n";
            }
            OutputFormat::Symbol | OutputFormat::SymbolPaste => {
                if self.format == OutputFormat::Symbol {
                    self.data += &format!("(kicad_symbol_lib (version 20220914) (generator \"bitmap2component\") (generator_version \"{MAJOR_MINOR_VERSION}\")\n");
                }
                let field_size = 1.27;
                ypos /= SCH_IU_PER_MM;
                ypos += field_size / 2.0;
                let size = format_g(field_size, 6);
                self.data += &format!("  (symbol \"{}\" (pin_names (offset 1.016)) (in_bom yes) (on_board yes)\n", self.cmp_name);
                self.data += &format!("    (property \"Reference\" \"#G\" (at 0 {} 0)\n      (effects (font (size {size} {size})) hide)\n    )\n", format_g(-ypos, 6));
                self.data += &format!("    (property \"Value\" \"{}\" (at 0 {} 0)\n      (effects (font (size {size} {size})) hide)\n    )\n", self.cmp_name, format_g(ypos, 6));
                self.data += &format!("    (property \"Footprint\" \"\" (at 0 0 0)\n      (effects (font (size {size} {size})) hide)\n    )\n");
                self.data += &format!("    (property \"Datasheet\" \"\" (at 0 0 0)\n      (effects (font (size {size} {size})) hide)\n    )\n");
                self.data += &format!("    (symbol \"{}_0_0\"\n", self.cmp_name);
            }
        }
    }

    fn output_data_end(&mut self) {
        match self.format {
            OutputFormat::PostScript => self.data += "grestore\n%%EOF\n",
            OutputFormat::Footprint => self.data += ")\n",
            OutputFormat::DrawingSheet => self.data += "  )\n)\n",
            OutputFormat::SymbolPaste => self.data += "    )\n  )\n",
            OutputFormat::Symbol => self.data += "    )\n  )\n)\n",
        }
    }

    fn output_one_polygon(&mut self, polygon: &ShapeLineChain, brd_layer_name: &str) {
        let offset_x = ki_round(f64::from(self.pixmap_width) / 2.0 * self.scale_x);
        let mut offset_y = ki_round(f64::from(self.pixmap_height) / 2.0 * self.scale_y);
        let startpoint = polygon.cpoint(0);
        match self.format {
            OutputFormat::PostScript => {
                offset_y = (f64::from(self.pixmap_height) * self.scale_y) as i32;
                self.data += &format!("newpath\n{} {} moveto\n", startpoint.x, offset_y - startpoint.y);
                let mut jj = 0;
                for ii in 1..polygon.point_count() {
                    let currpoint = polygon.cpoint(ii);
                    self.data += &format!(" {} {} lineto", currpoint.x, offset_y - currpoint.y);
                    let wrap = jj > 6;
                    jj += 1;
                    if wrap {
                        jj = 0;
                        self.data += "\n";
                    }
                }
                self.data += "\nclosepath fill\n";
            }
            OutputFormat::Footprint => {
                self.data += "  (fp_poly\n    (pts\n";
                for ii in 0..polygon.point_count() {
                    let currpoint = polygon.cpoint(ii);
                    self.data += &format!(
                        "      (xy {} {})\n",
                        fmt_double(f64::from(currpoint.x - offset_x) / PCB_IU_PER_MM),
                        fmt_double(f64::from(currpoint.y - offset_y) / PCB_IU_PER_MM)
                    );
                }
                self.data += "    )\n\n";
                self.data += &format!("    (stroke (width {:.6}) (type solid)) (fill solid) (layer \"{}\") (uuid {}))\n", 0.0, brd_layer_name, Kiid::random());
            }
            OutputFormat::DrawingSheet => {
                self.data += "    (pts";
                let mut jj = 1;
                for ii in 0..polygon.point_count() {
                    let currpoint = polygon.cpoint(ii);
                    self.data += &format!(" (xy {:.3} {:.3})", f64::from(currpoint.x - offset_x) / PL_IU_PER_MM, f64::from(currpoint.y - offset_y) / PL_IU_PER_MM);
                    let wrap = jj > 4;
                    jj += 1;
                    if wrap {
                        jj = 0;
                        self.data += "\n     ";
                    }
                }
                self.data += &format!(" (xy {:.3} {:.3}) )\n", f64::from(startpoint.x - offset_x) / PL_IU_PER_MM, f64::from(startpoint.y - offset_y) / PL_IU_PER_MM);
            }
            OutputFormat::Symbol | OutputFormat::SymbolPaste => {
                self.data += "      (polyline\n        (pts\n";
                for ii in 0..polygon.point_count() {
                    let currpoint = polygon.cpoint(ii);
                    self.data += &format!("          (xy {:.6} {:.6})\n", f64::from(currpoint.x - offset_x) / SCH_IU_PER_MM, f64::from(currpoint.y - offset_y) / SCH_IU_PER_MM);
                }
                self.data += &format!("          (xy {:.6} {:.6})\n", f64::from(startpoint.x - offset_x) / SCH_IU_PER_MM, f64::from(startpoint.y - offset_y) / SCH_IU_PER_MM);
                self.data += "        )\n";
                self.data += &format!("        (stroke (width {}) (type default))\n        (fill (type outline))\n", format_g(0.01, 6));
                self.data += "      )\n";
            }
        }
    }

    fn create_output_data(&mut self, layer: &str) {
        let mut polyset_areas = ShapePolySet::new();
        let mut polyset_holes = ShapePolySet::new();
        self.output_data_header("F.SilkS");
        let mut main_outline = true;
        if self.paths.is_empty() {
            self.errors.push("No shape in black and white image to convert: no outline created.".to_string());
        }
        let paths = self.paths;
        for (index, path) in paths.iter().enumerate() {
            let mut corners: Vec<DPoint> = Vec::new();
            let mut startpoint = path.curve.last().expect("a traced path has segments").end();
            for segment in &path.curve {
                match *segment {
                    Segment::Corner { vertex, end } => corners.extend([vertex, end]),
                    Segment::Curveto { control1, control2, end } => bezier_to_polyline(&mut corners, startpoint, control1, control2, end),
                }
                startpoint = segment.end();
            }
            let target = if main_outline {
                main_outline = false;
                polyset_areas.new_outline();
                &mut polyset_areas
            } else {
                polyset_holes.new_outline();
                &mut polyset_holes
            };
            for pt in &corners {
                target.append_xy((pt.x * self.scale_x) as i32, (pt.y * self.scale_y) as i32, -1, -1, false);
            }
            let ends_group = paths.get(index + 1).is_none_or(|next| next.sign == Sign::Plus);
            if ends_group {
                polyset_areas.simplify();
                polyset_holes.simplify();
                polyset_areas.boolean_subtract(&polyset_holes);
                if polyset_areas.normalize_area_outlines() != 0 {
                    polyset_areas.fracture(true);
                    for ii in 0..polyset_areas.outline_count() {
                        let poly = polyset_areas.outline_mut(ii).clone();
                        self.output_one_polygon(&poly, layer);
                    }
                    polyset_areas.remove_all_contours();
                    polyset_holes.remove_all_contours();
                    main_outline = true;
                }
            }
        }
        self.output_data_end();
    }
}

fn bezier_to_polyline(corners: &mut Vec<DPoint>, p1: DPoint, p2: DPoint, p3: DPoint, p4: DPoint) {
    let square = |x: f64| x * x;
    let cube = |x: f64| x * x * x;
    let delta = 0.25;
    let dd0 = square(p1.x - 2.0 * p2.x + p3.x) + square(p1.y - 2.0 * p2.y + p3.y);
    let dd1 = square(p2.x - 2.0 * p3.x + p4.x) + square(p2.y - 2.0 * p3.y + p4.y);
    let dd = 6.0 * dd0.max(dd1).sqrt();
    let e2 = if 8.0 * delta <= dd { 8.0 * delta / dd } else { 1.0 };
    let epsilon = e2.sqrt();
    let mut t = epsilon;
    while t < 1.0 {
        corners.push(DPoint {
            x: p1.x * cube(1.0 - t) + 3.0 * p2.x * square(1.0 - t) * t + 3.0 * p3.x * (1.0 - t) * square(t) + p4.x * cube(t),
            y: p1.y * cube(1.0 - t) + 3.0 * p2.y * square(1.0 - t) * t + 3.0 * p3.y * (1.0 - t) * square(t) + p4.y * cube(t),
        });
        t += epsilon;
    }
    corners.push(p4);
}
