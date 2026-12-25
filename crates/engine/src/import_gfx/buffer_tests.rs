use crate::geom::eda_angle::EdaAngle;
use crate::geom::vector2d::V2D;
use crate::pcb::text::{HAlign, VAlign};
use crate::sch::common::Color;

use super::buffer::{Buffer, ImportedStroke};
use super::importer::GraphicsImporter;

struct LineCollector {
    scale: V2D,
    import_offset_mm: V2D,
    lines: Vec<(V2D, V2D)>,
}

impl LineCollector {
    fn new() -> LineCollector {
        LineCollector { scale: V2D::new(1.0, 1.0), import_offset_mm: V2D::new(0.0, 0.0), lines: Vec::new() }
    }
}

impl GraphicsImporter for LineCollector {
    fn scale(&self) -> V2D {
        self.scale
    }

    fn set_scale(&mut self, scale: V2D) {
        self.scale = scale;
    }

    fn import_offset_mm(&self) -> V2D {
        self.import_offset_mm
    }

    fn set_import_offset_mm(&mut self, offset: V2D) {
        self.import_offset_mm = offset;
    }

    fn millimeter_to_iu(&self) -> f64 {
        1e6
    }

    fn line_width_mm(&self) -> f64 {
        1.0
    }

    fn report_msg(&mut self, _message: String) {}

    fn add_line(&mut self, start: V2D, end: V2D, _stroke: ImportedStroke) {
        self.lines.push((start, end));
    }

    fn add_circle(&mut self, _center: V2D, _radius: f64, _stroke: ImportedStroke, _filled: bool, _fill_color: Color) {}

    fn add_arc(&mut self, _center: V2D, _start: V2D, _angle: EdaAngle, _stroke: ImportedStroke) {}

    fn add_text(&mut self, _origin: V2D, _text: &str, _height: f64, _width: f64, _thickness: f64, _orientation: f64, _h_justify: HAlign, _v_justify: VAlign) {}

    fn add_polygon(&mut self, _vertices: &[V2D], _stroke: ImportedStroke, _filled: bool, _fill_color: Color) {}

    fn add_spline(&mut self, _start: V2D, _control1: V2D, _control2: V2D, _end: V2D, _stroke: ImportedStroke) {}
}

fn buffer_with_line(start: V2D, end: V2D) -> Buffer {
    let mut buffer = Buffer::default();
    buffer.add_line(start, end, ImportedStroke::width(0.1));
    buffer
}

#[test]
fn gfx_buffer_offset() {
    let cases: &[(&str, fn())] = &[
        ("large_coordinates_are_offset_into_the_valid_range", || {
    let buffer = buffer_with_line(V2D::new(2300.0, 1400.0), V2D::new(2350.0, 1450.0));
    let mut importer = LineCollector::new();
    assert_eq!(importer.import_offset_mm(), V2D::new(0.0, 0.0));
    buffer.import_to(&mut importer);
    let offset = importer.import_offset_mm();
    assert!(offset.x < 0.0, "X offset should be negative to shift large coords down");
    let (start, _) = importer.lines[0];
    let max_coord = f64::from(i32::MAX) / importer.millimeter_to_iu();
    assert!(start.x + offset.x < max_coord, "Imported X coord should be within valid range");
    assert!(start.y + offset.y < max_coord, "Imported Y coord should be within valid range");
}),
        ("normal_coordinates_are_not_offset", || {
    let buffer = buffer_with_line(V2D::new(100.0, 100.0), V2D::new(200.0, 200.0));
    let mut importer = LineCollector::new();
    buffer.import_to(&mut importer);
    assert_eq!(importer.import_offset_mm(), V2D::new(0.0, 0.0), "Normal coordinates should not trigger auto-offset");
}),
    ];
    crate::test_ref::run_cases(cases);
}

