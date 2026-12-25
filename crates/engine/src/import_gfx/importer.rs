// Port of KiCad 10.0.8 common/import_gfx/graphics_importer.h (the interface that the importer buffer replays into).

use crate::geom::eda_angle::EdaAngle;
use crate::geom::vector2d::V2D;
use crate::pcb::text::{HAlign, VAlign};
use crate::sch::common::Color;

use super::buffer::ImportedStroke;

pub trait GraphicsImporter {
    fn scale(&self) -> V2D;
    fn set_scale(&mut self, scale: V2D);
    fn import_offset_mm(&self) -> V2D;
    fn set_import_offset_mm(&mut self, offset: V2D);
    fn millimeter_to_iu(&self) -> f64;
    fn line_width_mm(&self) -> f64;
    fn report_msg(&mut self, message: String);
    fn add_line(&mut self, start: V2D, end: V2D, stroke: ImportedStroke);
    fn add_circle(&mut self, center: V2D, radius: f64, stroke: ImportedStroke, filled: bool, fill_color: Color);
    fn add_arc(&mut self, center: V2D, start: V2D, angle: EdaAngle, stroke: ImportedStroke);
    #[allow(clippy::too_many_arguments)]
    fn add_text(&mut self, origin: V2D, text: &str, height: f64, width: f64, thickness: f64, orientation: f64, h_justify: HAlign, v_justify: VAlign);
    fn add_polygon(&mut self, vertices: &[V2D], stroke: ImportedStroke, filled: bool, fill_color: Color);
    fn add_spline(&mut self, start: V2D, control1: V2D, control2: V2D, end: V2D, stroke: ImportedStroke);
}
