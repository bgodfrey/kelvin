use crate::io_error::IoError;

const ALWAYS_ALLOWED: u64 = 16 << 20;

pub fn check(what: &str, count: u64, item_size: usize, available: usize) -> Result<usize, IoError> {
    let allowed = (ALWAYS_ALLOWED / item_size as u64).max(available as u64);
    usize::try_from(count).ok().filter(|_| count <= allowed).ok_or_else(|| IoError::new(format!("{what} is {count}, which is more than the file can hold")))
}

pub fn check_i32(what: &str, count: i32, item_size: usize, available: usize) -> Result<usize, IoError> {
    check(what, count.max(0).unsigned_abs().into(), item_size, available)
}
