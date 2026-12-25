// Port of KiCad 10.0.8 pcbnew/pcb_io/altium/altium_pcb.cpp: the Dimensions6 stream.

use crate::io_error::IoError;
use crate::font::{Metrics, TextItem};
use crate::geom::seg::Seg;
use crate::geom::V2;
use crate::pcb::dimension::{ArrowDirection, DimUnits, Dimension, DimensionKind};
use crate::pcb::export::Severity;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::shape::{LineStyle, Shape, ShapeType, Stroke};
use crate::pcb::text::{HAlign, Text, VAlign};
use crate::pcb::text_polygons::attributes;
use crate::pcb::trigo::{rotate_point, EdaAngle};
use crate::pcb::units::ki_round;

use super::binary_parser::AltiumBinaryParser;
use super::parser_pcb::{dimension_kind, ADimension6, AltiumUnit};
use super::pcb::{AltiumPcb, BOLD_FACTOR};

const UNITS_FORMAT_NO_SUFFIX: i32 = 0;
const UNITS_FORMAT_BARE_SUFFIX: i32 = 1;

fn segment(layer: PcbLayerId, width: i32, start: V2, end: V2) -> Shape {
    let mut shape = Shape::new(ShapeType::Segment);
    shape.set_layer(layer);
    shape.base.stroke = Stroke::new(width, LineStyle::Solid);
    shape.base.start = start;
    shape.base.end = end;
    shape
}

fn set_dimension_units(dimension: &mut Dimension, unit: AltiumUnit) {
    match unit {
        AltiumUnit::Inch => dimension.units = DimUnits::Inch,
        AltiumUnit::Mils => dimension.units = DimUnits::Mils,
        AltiumUnit::Mm | AltiumUnit::Cm => dimension.units = DimUnits::Mm,
        AltiumUnit::Unknown => {}
    }
}

fn set_bold_thickness(text: &mut Text, bold: bool) {
    if bold {
        text.base.stroke_width = (f64::from(text.base.stroke_width) * BOLD_FACTOR) as i32;
    }
}

impl AltiumPcb<'_> {
    fn dimension_layer(&mut self, elem: &ADimension6, severity: Severity) -> PcbLayerId {
        let klayer = self.get_kicad_layer(elem.layer);
        if klayer != UNDEFINED_LAYER {
            return klayer;
        }
        self.report(
            format!(
                "Dimension found on an Altium layer ({}) with no KiCad equivalent. It has been moved to KiCad layer Eco1_User.",
                elem.layer
            ),
            severity,
        );
        ECO1_USER
    }

    fn helper_parse_dimensions6_linear(&mut self, elem: &ADimension6) -> Result<(), IoError> {
        if elem.reference_point.len() != 2 {
            return Err(IoError::new("Incorrect number of reference points for linear dimension object"));
        }
        let klayer = self.dimension_layer(elem, Severity::Info);
        let reference_point0 = elem.reference_point[0];
        let reference_point1 = elem.reference_point[1];
        let mut height = 0;
        let end = if reference_point0 != elem.xy1 {
            let direction = elem.xy1 - reference_point0;
            let reference_diff = reference_point1 - reference_point0;
            let direction_normal = direction.perpendicular();
            let segm1 = Seg::new(reference_point0, reference_point0 + direction_normal);
            let segm2 = Seg::new(reference_point1, reference_point1 + direction);
            let Some(intersection) = segm1.intersect(&segm2, true, true) else {
                return Err(IoError::new("Invalid dimension.  This should never happen."));
            };
            height = direction.euclidean_norm();
            let cross = i64::from(direction.x) * i64::from(reference_diff.y) - i64::from(direction.y) * i64::from(reference_diff.x);
            if cross > 0 {
                height = -height;
            }
            intersection
        } else {
            reference_point1
        };
        let mut dimension = Dimension::new(DimensionKind::Aligned { height, extension_height: 0 });
        dimension.precision = elem.textprecision;
        dimension.text.layer = klayer;
        dimension.start = reference_point0;
        dimension.end = end;
        dimension.line_thickness = elem.linewidth as i32;
        dimension.units_format = UNITS_FORMAT_NO_SUFFIX;
        dimension.prefix = elem.textprefix.clone();
        let dist = (dimension.end - dimension.start).euclidean_norm();
        if dist < 3 * dimension.arrow_length {
            dimension.arrow_direction = ArrowDirection::Inward;
        }
        let suffix = &elem.textsuffix;
        if ["mm", "in", "mils", "thou", "'", "\""].iter().any(|unit| suffix.contains(unit)) {
            dimension.units_format = UNITS_FORMAT_BARE_SUFFIX;
        } else {
            dimension.suffix = suffix.clone();
        }
        dimension.text.base.stroke_width = elem.textlinewidth as i32;
        dimension.text.base.set_text_size(V2::new(elem.textheight.cast_signed(), elem.textheight.cast_signed()));
        dimension.text.base.italic = elem.textitalic;
        set_bold_thickness(&mut dimension.text, elem.textbold);
        set_dimension_units(&mut dimension, elem.textunit);
        self.board.drawings.push(Drawing::Dimension(Box::new(dimension)));
        Ok(())
    }

    fn helper_parse_dimensions6_radial(&mut self, elem: &ADimension6) -> Result<(), IoError> {
        if elem.reference_point.len() < 2 {
            return Err(IoError::new("Not enough reference points for radial dimension object"));
        }
        let klayer = self.dimension_layer(elem, Severity::Info);
        let mut dimension = Dimension::new(DimensionKind::Radial { leader_length: 0 });
        dimension.precision = elem.textprecision;
        dimension.text.layer = klayer;
        dimension.start = elem.reference_point[0];
        dimension.end = elem.xy1;
        dimension.line_thickness = elem.linewidth as i32;
        dimension.keep_text_aligned = false;
        dimension.prefix = elem.textprefix.clone();
        dimension.units_format = if elem.textsuffix.is_empty() { UNITS_FORMAT_NO_SUFFIX } else { UNITS_FORMAT_BARE_SUFFIX };
        set_dimension_units(&mut dimension, elem.textunit);
        let Some(text_point) = elem.text_point.first() else {
            self.report("No text position present for leader dimension object", Severity::Error);
            return Ok(());
        };
        dimension.text.base.pos = *text_point;
        dimension.text.base.stroke_width = elem.textlinewidth as i32;
        dimension.text.base.set_text_size(V2::new(elem.textheight.cast_signed(), elem.textheight.cast_signed()));
        dimension.text.base.italic = elem.textitalic;
        set_bold_thickness(&mut dimension.text, elem.textbold);
        dimension.text.base.v_align = VAlign::Bottom;
        dimension.text.base.h_align = HAlign::Left;
        dimension.update();
        let base = &dimension.text.base;
        let item = TextItem { shown_text: base.text.clone(), draw_pos: base.pos, attributes: attributes(base, base.angle) };
        let text_box = item.text_box(-1, &Metrics::DEFAULT);
        let y_adjust = (i64::from(text_box.pos.y) + text_box.height / 2) as i32 - base.pos.y;
        dimension.text.base.pos += V2::new(0, y_adjust + elem.textgap as i32);
        dimension.text.base.v_align = VAlign::Center;
        self.radial_dimensions.push(self.board.drawings.len());
        self.board.drawings.push(Drawing::Dimension(Box::new(dimension)));
        Ok(())
    }

    fn helper_parse_dimensions6_leader(&mut self, elem: &ADimension6) {
        let klayer = self.dimension_layer(elem, Severity::Error);
        let width = elem.linewidth as i32;
        if let Some(&reference_point0) = elem.reference_point.first() {
            let mut last = reference_point0;
            for point in &elem.reference_point[1..] {
                self.board.drawings.push(Drawing::Shape(segment(klayer, width, last, *point)));
                last = *point;
            }
            if elem.reference_point.len() >= 2 {
                let dir_vec = elem.reference_point[1] - reference_point0;
                if dir_vec.x != 0 || dir_vec.y != 0 {
                    let scaling = f64::from(dir_vec.euclidean_norm()) / f64::from(elem.arrowsize);
                    let arr_vec = V2::new(ki_round(f64::from(dir_vec.x) / scaling), ki_round(f64::from(dir_vec.y) / scaling));
                    let arr_vec = rotate_point(arr_vec, EdaAngle(20.0));
                    self.board.drawings.push(Drawing::Shape(segment(klayer, width, reference_point0, reference_point0 + arr_vec)));
                    let arr_vec = rotate_point(arr_vec, EdaAngle(-40.0));
                    self.board.drawings.push(Drawing::Shape(segment(klayer, width, reference_point0, reference_point0 + arr_vec)));
                }
            }
        }
        let Some(text_point) = elem.text_point.first() else {
            self.report("No text position present for leader dimension object", Severity::Error);
            return;
        };
        let mut text = Text::new_on_board();
        text.base.text = elem.textformat.clone();
        text.base.pos = *text_point;
        text.layer = klayer;
        text.base.set_text_size(V2::new(elem.textheight.cast_signed(), elem.textheight.cast_signed()));
        text.base.stroke_width = elem.textlinewidth as i32;
        text.base.h_align = HAlign::Left;
        text.base.v_align = VAlign::Bottom;
        self.board.drawings.push(Drawing::Text(Box::new(text)));
    }

    fn helper_parse_dimensions6_center(&mut self, elem: &ADimension6) {
        let klayer = self.dimension_layer(elem, Severity::Info);
        let vec = rotate_point(V2::new(0, elem.height / 2), EdaAngle(elem.angle));
        let mut dimension = Dimension::new(DimensionKind::Center);
        dimension.text.layer = klayer;
        dimension.line_thickness = elem.linewidth as i32;
        dimension.start = elem.xy1;
        dimension.end = elem.xy1 + vec;
        self.board.drawings.push(Drawing::Dimension(Box::new(dimension)));
    }

    pub(super) fn parse_dimensions6_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), IoError> {
        while reader.get_remaining_bytes() >= 4 {
            let elem = ADimension6::read(reader, &mut self.log)?;
            self.drain_log();
            match elem.kind {
                dimension_kind::LINEAR => self.helper_parse_dimensions6_linear(&elem)?,
                dimension_kind::ANGULAR => self.report("Ignored Angular dimension (not yet supported).", Severity::Info),
                dimension_kind::RADIAL => self.helper_parse_dimensions6_radial(&elem)?,
                dimension_kind::LEADER => self.helper_parse_dimensions6_leader(&elem),
                dimension_kind::DATUM => self.report("Ignored Datum dimension (not yet supported).", Severity::Info),
                dimension_kind::BASELINE => self.report("Ignored Baseline dimension (not yet supported).", Severity::Info),
                dimension_kind::CENTER => self.helper_parse_dimensions6_center(&elem),
                dimension_kind::LINEAR_DIAMETER => self.report("Ignored Linear dimension (not yet supported).", Severity::Info),
                dimension_kind::RADIAL_DIAMETER => self.report("Ignored Radial dimension (not yet supported).", Severity::Info),
                kind => self.report(format!("Ignored dimension of kind {kind} (not yet supported)."), Severity::Info),
            }
        }
        reader.expect_fully_parsed("Dimensions6")
    }
}
