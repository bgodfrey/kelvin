pub const FIND_BYTES: usize = 4_096;
pub const CHECK_BYTES: usize = 3_072;
pub const SEARCH_BYTES: usize = 2_560;
pub const SCRIPT_BYTES: usize = 14_000;
pub const PICTURE_BYTES: usize = 1_024;
pub const SUMMARY_BYTES: usize = 4_096;

fn bytes_for(verb: &str) -> usize {
    match verb {
        "find" => FIND_BYTES,
        "check" => CHECK_BYTES,
        "search" => SEARCH_BYTES,
        "script" => SCRIPT_BYTES,
        "picture" => PICTURE_BYTES,
        "summary" => SUMMARY_BYTES,
        _ => 0,
    }
}

pub fn within(verb: &str, text: &str) -> bool {
    text.len() <= bytes_for(verb)
}
