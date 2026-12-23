pub mod erc_exclusion;
pub mod exclusion;
pub mod merge;

use std::sync::OnceLock;

pub const BOARD_FILE_VERSION: i32 = 20261031;
pub const FOOTPRINT_LIB_FILE_VERSION: i32 = 20261031;
pub const SCHEMATIC_FILE_VERSION: i32 = 20261130;
pub const SYMBOL_LIB_FILE_VERSION: i32 = 20261130;
pub const FIRST_FP_AFFINE_TRANSFORM: i32 = 20260616;
const FIRST_FRACTIONAL_IMAGE_PPI: i32 = 20260623;
const FIRST_BOLD_MULTIPLIER: i32 = 20260826;
const BOLD_STROKE_MULTIPLIER: f64 = 1.6;
const GENERATOR_VERSION: &str = "10.99";

static COMPATIBLE: OnceLock<bool> = OnceLock::new();

pub fn compatible() -> bool {
    *COMPATIBLE.get_or_init(|| std::env::var_os("KELVIN_BACKPLANE").is_some_and(|value| value == "1"))
}

pub fn settings_folder(config_home: &std::path::Path) -> Option<std::path::PathBuf> {
    let folder = config_home.join(GENERATOR_VERSION);
    (compatible() && folder.is_dir()).then_some(folder)
}

pub fn board_file_version() -> i32 {
    if compatible() { BOARD_FILE_VERSION } else { crate::pcb::board::SEXPR_BOARD_FILE_VERSION }
}

pub fn schematic_file_version() -> i32 {
    if compatible() { SCHEMATIC_FILE_VERSION } else { crate::sch::SEXPR_SCHEMATIC_FILE_VERSION }
}

pub fn symbol_lib_file_version() -> i32 {
    if compatible() { SYMBOL_LIB_FILE_VERSION } else { crate::sch::SEXPR_SYMBOL_LIB_FILE_VERSION }
}

pub fn generator_version() -> &'static str {
    if compatible() { GENERATOR_VERSION } else { crate::sch::GENERATOR_VERSION }
}

// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/eda_text.cpp (MigrateLegacyBoldStrokeWidth).
pub fn migrated_text_thickness(file_version: i32, thickness: i32, bold: bool, stroke_font: bool) -> i32 {
    if !compatible() || file_version >= FIRST_BOLD_MULTIPLIER || !bold || thickness <= 1 || !stroke_font {
        return thickness;
    }
    crate::geom::util::ki_round(f64::from(thickness) / BOLD_STROKE_MULTIPLIER).max(2)
}

// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/eda_text.cpp (GetEffectiveTextPenWidth).
pub fn bold_pen_width(thickness: i32, bold: bool, stroke_font: bool) -> i32 {
    if compatible() && bold && stroke_font { crate::geom::util::ki_round(f64::from(thickness) * BOLD_STROKE_MULTIPLIER) } else { thickness }
}

// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) sch_io_kicad_sexpr_parser.cpp (parseImage) and
// pcb_io_kicad_sexpr_parser.cpp (parsePCB_REFERENCE_IMAGE).
pub fn migrated_image_scale(file_version: i32, scale: f64, data: &[u8]) -> f64 {
    if !compatible() || file_version >= FIRST_FRACTIONAL_IMAGE_PPI {
        return scale;
    }
    crate::drawing_sheet::PngHeader::read(data).map_or(scale, |header| scale * f64::from(header.ppi) / f64::from(header.legacy_ppi))
}

// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) sch_io_kicad_sexpr_parser.cpp (parseSymbolPolyLine).
pub fn close_filled_polyline(poly: &mut crate::sch::shape::Shape) {
    let count = poly.points.len();
    if compatible() && poly.fill.kind != crate::sch::common::FillType::None && count >= 3 && poly.points[count - 1] == poly.points[count - 2] {
        poly.points[count - 1] = poly.points[0];
    }
}
