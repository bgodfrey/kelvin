// Port of KiCad 10.0.8 pcbnew/exporters/place_file_exporter.cpp (GenPositionData, GenReportData) and
// place_file_exporter.h.

use std::fmt::Write as _;

use crate::font::strings::unescape_string;
use crate::geom::stl_sort;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::footprint::{Footprint, FP_SMD, FP_THROUGH_HOLE};
use crate::pcb::footprint_bbox::{BoardVisibility, compute_bounding_box};
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::PadShape;
use crate::pcb::parser::FpFrame;
use crate::pcb::sort::str_num_cmp;
use crate::pcb::text::FieldId;
use crate::pcb::text_vars::field_shown_text;
use crate::pcb::units::{IU_PER_MILS, IU_PER_MM};
use crate::sch::lib_symbol::str_num_cmp_ignore_case;

use super::{DateTime, BUILD_VERSION};

pub const FRONT_SIDE_NAME: &str = "top";
pub const BACK_SIDE_NAME: &str = "bottom";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SelectSide {
    NoSide,
    BackSide,
    FrontSide,
    BothSides,
}

#[derive(Clone)]
struct ListMod<'a> {
    footprint: &'a Footprint,
    reference: String,
    value: String,
    layer: PcbLayerId,
}

pub struct PlaceFileExporter<'a> {
    board: &'a Board,
    units_mm: bool,
    only_smd: bool,
    exclude_all_th: bool,
    exclude_dnp: bool,
    exclude_bom: bool,
    negate_bottom_x: bool,
    side: SelectSide,
    format_csv: bool,
    place_offset: V2,
    variant: String,
    fp_count: std::cell::Cell<usize>,
}

pub fn has_through_hole_pads(footprint: &Footprint) -> bool {
    footprint.pads.iter().any(|pad| pad.attribute != PadAttrib::Smd)
}

fn show_legacy_pad_shape(pad: &Pad) -> &'static str {
    match pad.padstack.copper_layer(F_CU).shape.shape {
        PadShape::Circle => "Circle",
        PadShape::Oval => "Oval",
        PadShape::Rectangle => "Rect",
        PadShape::Trapezoid => "Trap",
        PadShape::RoundRect => "Roundrect",
        PadShape::ChamferedRect => "Chamferedrect",
        PadShape::Custom => "CustomShape",
    }
}

fn left(text: &str, width: usize) -> String {
    format!("{text:<width$}")
}

impl<'a> PlaceFileExporter<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        board: &'a Board,
        units_mm: bool,
        only_smd: bool,
        exclude_all_th: bool,
        exclude_dnp: bool,
        exclude_bom: bool,
        top_side: bool,
        bottom_side: bool,
        format_csv: bool,
        use_aux_origin: bool,
        negate_bottom_x: bool,
    ) -> PlaceFileExporter<'a> {
        let side = match (top_side, bottom_side) {
            (true, true) => SelectSide::BothSides,
            (true, false) => SelectSide::FrontSide,
            (false, true) => SelectSide::BackSide,
            (false, false) => SelectSide::NoSide,
        };
        PlaceFileExporter {
            board,
            units_mm,
            only_smd,
            exclude_all_th,
            exclude_dnp,
            exclude_bom,
            negate_bottom_x,
            side,
            format_csv,
            place_offset: if use_aux_origin { board.design.aux_origin } else { V2::default() },
            variant: String::new(),
            fp_count: std::cell::Cell::new(0),
        }
    }

    pub fn footprint_count(&self) -> usize {
        self.fp_count.get()
    }

    pub fn set_variant(&mut self, variant: &str) {
        self.variant = variant.to_string();
    }

    fn units(&self) -> (f64, &'static str) {
        if self.units_mm {
            (1.0 / IU_PER_MM, "## Unit = mm, Angle = deg.\n")
        } else {
            (0.001 / IU_PER_MILS, "## Unit = inches, Angle = deg.\n")
        }
    }

    pub fn gen_position_data(&self) -> String {
        let mut buffer = String::new();
        let (mut len_ref_text, mut len_val_text, mut len_pkg_text) = (8, 8, 16);
        let (conv_unit, unit_text) = self.units();
        let mut list = Vec::new();
        for footprint in &self.board.footprints {
            if self.side != SelectSide::BothSides {
                if footprint.layer == B_CU && self.side != SelectSide::BackSide {
                    continue;
                }
                if footprint.layer == F_CU && self.side != SelectSide::FrontSide {
                    continue;
                }
            }
            if footprint.excluded_from_pos_files_for_variant(&self.variant) {
                continue;
            }
            if self.only_smd && footprint.attributes & FP_SMD == 0 {
                continue;
            }
            if self.exclude_all_th && has_through_hole_pads(footprint) {
                continue;
            }
            if self.exclude_dnp && footprint.dnp_for_variant(&self.variant) {
                continue;
            }
            if self.exclude_bom && footprint.excluded_from_bom_for_variant(&self.variant) {
                continue;
            }
            let item = ListMod {
                footprint,
                reference: footprint.reference().to_string(),
                value: unescape_string(&footprint.field_value_for_variant(&self.variant, "Value")),
                layer: footprint.layer,
            };
            len_ref_text = len_ref_text.max(item.reference.chars().count());
            len_val_text = len_val_text.max(item.value.chars().count());
            len_pkg_text = len_pkg_text.max(footprint.fpid.item.len());
            list.push(item);
        }
        self.fp_count.set(list.len());
        if list.len() > 1 {
            stl_sort::sort_by(&mut list, |a, b| if a.layer == b.layer { str_num_cmp(&a.reference, &b.reference) < 0 } else { a.layer > b.layer });
        }
        let side_name = |layer: PcbLayerId| if layer == F_CU { FRONT_SIDE_NAME } else { BACK_SIDE_NAME };
        if self.format_csv {
            buffer.push_str("Ref,Val,Package,PosX,PosY,Rot,Side\n");
            for item in &list {
                let mut pos = item.footprint.pos - self.place_offset;
                if item.layer == B_CU && self.negate_bottom_x {
                    pos.x = -pos.x;
                }
                let _ = writeln!(
                    buffer,
                    "\"{}\",\"{}\",\"{}\",{:.6},{:.6},{:.6},{}",
                    item.reference,
                    item.value,
                    item.footprint.fpid.item,
                    f64::from(pos.x) * conv_unit,
                    f64::from(-pos.y) * conv_unit,
                    item.footprint.orient.degrees(),
                    side_name(item.layer)
                );
            }
        } else {
            let _ = writeln!(buffer, "### Footprint positions - created on {} ###", DateTime::now().iso8601());
            let _ = writeln!(buffer, "### Printed by KiCad version {BUILD_VERSION}");
            buffer.push_str(unit_text);
            buffer.push_str("## Side : ");
            buffer.push_str(match self.side {
                SelectSide::BackSide => BACK_SIDE_NAME,
                SelectSide::FrontSide => FRONT_SIDE_NAME,
                SelectSide::BothSides => "All",
                SelectSide::NoSide => "---",
            });
            buffer.push('\n');
            let _ = writeln!(
                buffer,
                "{}  {}  {}  {:>9.9}  {:>9.9}  {:>8.8}  Side",
                left("# Ref", len_ref_text),
                left("Val", len_val_text),
                left("Package", len_pkg_text),
                "PosX",
                "PosY",
                "Rot"
            );
            for item in &list {
                let mut pos = item.footprint.pos - self.place_offset;
                if item.layer == B_CU && self.negate_bottom_x {
                    pos.x = -pos.x;
                }
                let _ = writeln!(
                    buffer,
                    "{}  {}  {}  {:9.4}  {:9.4}  {:8.4}  {}",
                    left(&item.reference.replace(' ', "_"), len_ref_text),
                    left(&item.value.replace(' ', "_"), len_val_text),
                    left(&item.footprint.fpid.item.replace(' ', "_"), len_pkg_text),
                    f64::from(pos.x) * conv_unit,
                    f64::from(-pos.y) * conv_unit,
                    item.footprint.orient.degrees(),
                    side_name(item.layer)
                );
            }
            buffer.push_str("## End\n");
        }
        buffer
    }

    pub fn gen_report_data(&self, visibility: &BoardVisibility) -> String {
        let mut buffer = String::new();
        let (conv_unit, unit_text) = self.units();
        let _ = writeln!(buffer, "## Footprint report - date {}", DateTime::now().iso8601());
        let _ = writeln!(buffer, "## Printed by KiCad version {BUILD_VERSION}");
        buffer.push_str(unit_text);
        buffer.push_str("\n$BeginDESCRIPTION\n");
        let bbbox = compute_bounding_box(self.board, visibility, false, true);
        buffer.push_str("\n$BOARD\n");
        let _ = writeln!(buffer, "upper_left_corner {:9.6} {:9.6}", f64::from(bbbox.x()) * conv_unit, f64::from(bbbox.y()) * conv_unit);
        buffer.push_str("$EndBOARD\n\n");
        let mut sorted_footprints: Vec<&Footprint> = self.board.footprints.iter().map(|footprint| &**footprint).collect();
        stl_sort::sort_by(&mut sorted_footprints, |a, b| str_num_cmp_ignore_case(a.reference(), b.reference()).is_lt());
        for footprint in sorted_footprints {
            let reference = field_shown_text(self.board, footprint, footprint.field(FieldId::Reference), 0);
            let value = unescape_string(&footprint.field_value_for_variant(&self.variant, "Value"));
            let _ = writeln!(buffer, "$MODULE {reference}");
            let _ = writeln!(buffer, "reference {reference}");
            let _ = writeln!(buffer, "value {value}");
            let _ = writeln!(buffer, "footprint {}", footprint.fpid.format());
            buffer.push_str("attribut");
            if footprint.attributes & (FP_THROUGH_HOLE | FP_SMD) == 0 {
                buffer.push_str(" virtual");
            }
            if footprint.attributes & FP_SMD != 0 {
                buffer.push_str(" smd");
            }
            if footprint.attributes & FP_THROUGH_HOLE != 0 {
                buffer.push_str(" none");
            }
            buffer.push('\n');
            let _ = writeln!(
                buffer,
                "position {:9.6} {:9.6}  orientation {:.2}",
                f64::from(footprint.pos.x) * conv_unit,
                f64::from(footprint.pos.y) * conv_unit,
                footprint.orient.degrees()
            );
            buffer.push_str(match footprint.layer {
                F_CU => "layer front\n",
                B_CU => "layer back\n",
                _ => "layer other\n",
            });
            let mut sorted_pads: Vec<&Pad> = footprint.pads.iter().collect();
            stl_sort::sort_by(&mut sorted_pads, |a, b| str_num_cmp_ignore_case(&a.number, &b.number).is_lt());
            let frame = FpFrame { pos: footprint.pos, orient: footprint.orient };
            for pad in sorted_pads {
                let _ = writeln!(buffer, "$PAD \"{}\"", pad.number);
                let layers = pad.padstack.layer_set;
                let layer = usize::from(layers.contains(B_CU)) | usize::from(layers.contains(F_CU)) << 1;
                let _ = writeln!(buffer, "Shape {} Layer {}", show_legacy_pad_shape(pad), ["nocopper", "back", "front", "both"][layer]);
                let pad_pos = pad.fp_relative_position(Some(&frame));
                let shape = &pad.padstack.copper_layer(F_CU).shape;
                let _ = writeln!(
                    buffer,
                    "position {:9.6} {:9.6} size {:9.6} {:9.6} orientation {:.2}",
                    f64::from(pad_pos.x) * conv_unit,
                    f64::from(pad_pos.y) * conv_unit,
                    f64::from(shape.size.x) * conv_unit,
                    f64::from(shape.size.y) * conv_unit,
                    pad.padstack.orientation.degrees()
                );
                let _ = writeln!(buffer, "drill {:9.6}", f64::from(pad.padstack.drill.size.x) * conv_unit);
                let _ = writeln!(buffer, "shape_offset {:9.6} {:9.6}", f64::from(shape.offset.x) * conv_unit, f64::from(shape.offset.y) * conv_unit);
                buffer.push_str("$EndPAD\n");
            }
            let _ = writeln!(buffer, "$EndMODULE {reference}\n");
        }
        buffer.push_str("$EndDESCRIPTION\n");
        buffer
    }

    pub fn decorate_filename(base_name: &str, front: bool, back: bool) -> String {
        match (front, back) {
            (true, true) => format!("{base_name}-all"),
            (true, false) => format!("{base_name}-{FRONT_SIDE_NAME}"),
            (false, true) => format!("{base_name}-{BACK_SIDE_NAME}"),
            (false, false) => base_name.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn footprint_report_of_custom_fields() {
        let reference = std::env::var("KELVIN_REF").expect("KELVIN_REF names the reference directory");
        let file = std::path::Path::new(&reference).join("kicad/qa/data/pcbnew/custom_fields.kicad_pcb");
        let board = crate::pcb::parse_board(&std::fs::read_to_string(file).unwrap()).unwrap();
        let visibility = BoardVisibility::default();
        let exporter = PlaceFileExporter::new(&board, true, false, false, false, false, true, true, false, true, false);
        let report = exporter.gen_report_data(&visibility);
        let (date_line, rest) = report.split_once('\n').unwrap();
        assert!(date_line.starts_with("## Footprint report - date "));
        let corner = compute_bounding_box(&board, &visibility, false, true);
        let expected = format!(
            "## Printed by KiCad version {BUILD_VERSION}\n\
            ## Unit = mm, Angle = deg.\n\
            \n$BeginDESCRIPTION\n\
            \n$BOARD\n\
            upper_left_corner {:9.6} {:9.6}\n\
            $EndBOARD\n\
            \n$MODULE J1\n\
            reference J1\n\
            value Conn_01x02\n\
            footprint Connector_JST:JST_XH_B2B-XH-A_1x02_P2.50mm_Vertical\n\
            attribut none\n\
            position 52.500000 42.000000  orientation 90.00\n\
            layer front\n\
            $PAD \"1\"\n\
            Shape Roundrect Layer both\n\
            position  0.000000  0.000000 size  1.700000  2.000000 orientation 90.00\n\
            drill  1.000000\n\
            shape_offset  0.000000  0.000000\n\
            $EndPAD\n\
            $PAD \"2\"\n\
            Shape Oval Layer both\n\
            position  2.500000  0.000000 size  1.700000  2.000000 orientation 90.00\n\
            drill  1.000000\n\
            shape_offset  0.000000  0.000000\n\
            $EndPAD\n\
            $EndMODULE J1\n\
            \n$MODULE R1\n\
            reference R1\n\
            value R\n\
            footprint Resistor_SMD:R_1206_3216Metric\n\
            attribut smd\n\
            position 43.000000 40.500000  orientation 90.00\n\
            layer front\n\
            $PAD \"1\"\n\
            Shape Roundrect Layer front\n\
            position -1.462500  0.000000 size  1.125000  1.750000 orientation 90.00\n\
            drill  0.000000\n\
            shape_offset  0.000000  0.000000\n\
            $EndPAD\n\
            $PAD \"2\"\n\
            Shape Roundrect Layer front\n\
            position  1.462500  0.000000 size  1.125000  1.750000 orientation 90.00\n\
            drill  0.000000\n\
            shape_offset  0.000000  0.000000\n\
            $EndPAD\n\
            $EndMODULE R1\n\
            \n$EndDESCRIPTION\n",
            corner.x() as f64 / IU_PER_MM,
            corner.y() as f64 / IU_PER_MM
        );
        assert_eq!(rest, expected);
    }
}
