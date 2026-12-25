use std::path::{Path, PathBuf};

pub const TOKEN_VAR: &str = "KELVIN_ATTACH_TOKEN";
pub const BRIEF: &str = "You work in Kelvin on the open design. Names: U1, U1.3, +3V3, F.Cu; lengths mm(). Place and route with board.autoplace_offboard, board.autoroute, board.stitch_vias; check with kelvin.inspect. Never type tracks or vias, script pcbnew or edit board files. The person reviews each proposal. Be brief.";
pub const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;
pub const UNTOUCHED: &str = "what they changed is not part of this run";
pub const DEFAULT_PORT: u16 = 47913;

pub fn token_file(folder: &Path, port: u16) -> PathBuf {
    folder.join(format!("attach-{port}.token"))
}

pub fn tool_name(name: &str) -> String {
    name.replace('.', "_")
}
