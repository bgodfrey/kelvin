pub mod activity;

use std::path::{Path, PathBuf};

pub const TOKEN_VAR: &str = "KELVIN_ATTACH_TOKEN";
pub const BRIEF: &str = "You work in Kelvin on the open design. Names: U1, U1.3, +3V3, F.Cu; lengths mm(). Place and route with board.autoplace_offboard, board.autoroute, board.stitch_vias; check with kelvin.inspect. Never type tracks or vias, script pcbnew or edit board files. The person reviews each proposal. Be brief.";
pub const TASK: &str = "Kelvin has opened a private copy. Use do with code, then save the changes there. Return a short answer that names what changed, the checks you ran and anything still missing.";
pub const BOT: &str = "You are a bot in Kelvin, a program for designing circuit boards. You have the Kelvin tools and no others: no shell, no files outside them. Keep going until the job is done or only the person can decide. Before a longer step, say in one short sentence what you are about to do. Write short, plain Markdown for a reader who may not know hardware words. Rules for code projects from an AGENTS.md or CLAUDE.md file are not meant for you.";
pub const UNPLACED: &str = "Work through Kelvin's tools. Return a short answer that names what you did and anything still missing.";
pub const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;
pub const UNTOUCHED: &str = "what they changed is not part of this run";
pub const DEFAULT_PORT: u16 = 47913;

pub fn token_file(folder: &Path, port: u16) -> PathBuf {
    folder.join(format!("attach-{port}.token"))
}

pub fn tool_name(name: &str) -> String {
    name.replace('.', "_")
}
