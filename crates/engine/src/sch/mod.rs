// Port of KiCad 10.0.8 eeschema/sch_file_versions.h and the file entry points of eeschema/sch_io/kicad_sexpr.

use std::fmt;

use crate::sexpr;

pub mod annotate;
pub(crate) mod variant_override;
pub mod autoplace_fields;
pub mod bitmap_base;
pub mod wx_image;
pub mod bom_plugins;
pub mod bus_aliases;
pub mod bounding_box;
pub mod common;
pub mod connectivity;
pub mod cvpcb;
pub mod eeschema_helpers;
pub mod embedded;
pub mod erc;
pub mod field;
pub mod format;
pub mod hierarchy;
pub mod hop_over;
pub mod items;
pub mod bbox;
pub mod label;
pub mod line_ending;
pub mod legacy_lib;
mod lib_read;
pub mod lib_symbol;
pub mod plot;
pub mod point_editor;
pub mod point_editor_table;
mod lib_write;
pub mod netlist;
pub mod pin_numbers;
#[cfg(test)]
mod image_load_tests;
pub mod operating_point;
pub mod refdes_tracker;
mod read;
mod sch_read;
mod sch_read_items;
mod sch_write;
pub mod screen;
pub mod shape;
pub mod sheet;
pub mod std_sort;
mod std_sort_gnu;
pub mod symbol;
pub mod symbol_editor;
pub mod text;
pub mod transform;
pub mod tree;
pub mod variants;
pub mod wires;
mod write;


pub use lib_read::parse_symbol_lib;
pub use lib_symbol::{LibSymbol, SymbolLib};
pub use lib_write::{pin_shape_token, pin_type_token, save_symbol, write_symbol_lib};
pub use hierarchy::{LoadError, Schematic, SheetPath, TopLevelSheetInfo, load_schematic, load_top_level_sheets, project_top_level_sheets};
pub use sch_read::parse_schematic;
pub use sch_write::{SaveContext, label_shape_token, write_item, write_schematic, write_screen, write_selection};
pub use screen::Screen;

pub const SEXPR_SCHEMATIC_FILE_VERSION: i32 = 20260306;
pub const SEXPR_SYMBOL_LIB_FILE_VERSION: i32 = 20251024;
pub const GENERATOR_VERSION: &str = "10.0";

#[derive(Debug, Clone, PartialEq)]
pub enum SchError {
    Syntax(sexpr::ParseError),
    Parse { offset: usize, message: String },
    FutureFormat { version: i32, generator_version: String },
}

impl fmt::Display for SchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SchError::Syntax(error) => write!(f, "syntax error: {error}"),
            SchError::Parse { offset, message } => write!(f, "{message} at byte {offset}"),
            SchError::FutureFormat { version, generator_version } => {
                write!(f, "file version {version} (generator {generator_version:?}) is newer than KiCad 10")
            }
        }
    }
}

impl std::error::Error for SchError {}
