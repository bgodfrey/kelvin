use std::sync::OnceLock;

pub const BOARD_FILE_VERSION: i32 = 20261031;
pub const FOOTPRINT_LIB_FILE_VERSION: i32 = 20261031;
pub const SCHEMATIC_FILE_VERSION: i32 = 20261130;
pub const SYMBOL_LIB_FILE_VERSION: i32 = 20261130;
pub const FIRST_FP_AFFINE_TRANSFORM: i32 = 20260616;

static COMPATIBLE: OnceLock<bool> = OnceLock::new();

pub fn compatible() -> bool {
    *COMPATIBLE.get_or_init(|| std::env::var_os("KELVIN_BACKPLANE").is_some_and(|value| value == "1"))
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
