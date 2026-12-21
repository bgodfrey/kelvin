use std::sync::OnceLock;

static COMPATIBLE: OnceLock<bool> = OnceLock::new();

pub fn compatible() -> bool {
    *COMPATIBLE.get_or_init(|| std::env::var_os("KELVIN_BACKPLANE").is_some_and(|value| value == "1"))
}
