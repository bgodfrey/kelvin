mod annotate;
pub mod bus_migration;
pub mod assign_netclass;
pub mod change_symbols;
mod edit_text_and_graphics;
pub mod field_properties;
pub mod pin_alternates;
pub mod find;
mod image_properties;
mod import_graphics;
pub mod lib_shape_properties;
mod table_properties;
mod increment;
pub mod new_symbol;
pub mod pin_properties;
mod rescue;
mod update_from_pcb;
pub mod update_symbol_fields;

use serde_json::json;

use super::{Dialog, Values, text};
use crate::shell::palette::form::Form;

pub use annotate::ANNOTATE;
pub use bus_migration::MIGRATE_BUSES;
pub use assign_netclass::ASSIGN_NETCLASS;
pub use change_symbols::{CHANGE_SYMBOLS, UPDATE_SYMBOLS};
pub use edit_text_and_graphics::SCH_EDIT_TEXT_AND_GRAPHICS;
pub use field_properties::FIELD_PROPERTIES;
pub use pin_alternates::PIN_ALTERNATES;
pub use import_graphics::{IMPORT_GRAPHICS, LIB_IMPORT_GRAPHICS};
pub use image_properties::IMAGE_PROPERTIES;
pub use increment::INCREMENT;
pub use lib_shape_properties::LIB_SHAPE_PROPERTIES;
pub use table_properties::TABLE_PROPERTIES;
pub use new_symbol::NEW_SYMBOL;
pub use pin_properties::PIN_PROPERTIES;
pub use rescue::{REMAP_SYMBOLS, RESCUE_SYMBOLS, open_remap, open_rescue};
pub use update_from_pcb::UPDATE_FROM_PCB;
pub use update_symbol_fields::UPDATE_SYMBOL_FIELDS;

pub static DIALOGS: &[&Dialog] = &[
    &IMPORT_GRAPHICS,
    &LIB_IMPORT_GRAPHICS,
    &ANNOTATE,
    &INCREMENT,
    &UPDATE_SYMBOLS,
    &CHANGE_SYMBOLS,
    &ASSIGN_NETCLASS,
    &SCH_EDIT_TEXT_AND_GRAPHICS,
    &FIELD_PROPERTIES,
    &MIGRATE_BUSES,
    &TABLE_PROPERTIES,
    &IMAGE_PROPERTIES,
    &LIB_SHAPE_PROPERTIES,
    &PIN_ALTERNATES,
    &UPDATE_FROM_PCB,
    &RESCUE_SYMBOLS,
    &REMAP_SYMBOLS,
    &NEW_SYMBOL,
    &PIN_PROPERTIES,
    &UPDATE_SYMBOL_FIELDS,
];

fn current_sheet(args: &mut Values, form: &Form) {
    if let Some(document) = &form.document {
        args.insert("document".into(), json!(document));
    }
    if let Some(page) = &form.page {
        args.insert("page".into(), json!(page));
    }
}
