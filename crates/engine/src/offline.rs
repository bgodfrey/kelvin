use std::io::Write;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

pub const LOG_NAME: &str = "kelvin-network-refused.log";
pub const SELF_TEST_HOST: &str = "offline-self-test.invalid";
pub const REFUSAL: &str = "network access is off (KELVIN_OFFLINE=1 or a scene run)";

static FORBIDDEN: AtomicBool = AtomicBool::new(false);

pub fn forbid_network() {
    FORBIDDEN.store(true, Ordering::Relaxed);
}

pub fn network_is_forbidden() -> bool {
    FORBIDDEN.load(Ordering::Relaxed) || std::env::var_os("KELVIN_OFFLINE").is_some_and(|value| value == "1")
}

pub fn tell_child(command: &mut Command) {
    if network_is_forbidden() {
        command.env("KELVIN_OFFLINE", "1");
    }
}

pub fn record_refusal(attempt: &str) {
    let thread = std::thread::current();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let Ok(mut log) = std::fs::OpenOptions::new().create(true).append(true).open(std::env::temp_dir().join(LOG_NAME)) {
        let line = format!("{attempt} | thread {} | arguments {}\n", thread.name().unwrap_or("unnamed"), arguments.join(" "));
        let _ = log.write_all(line.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::{LOG_NAME, REFUSAL, SELF_TEST_HOST};

    #[test]
    fn a_request_under_tests_is_refused_and_recorded() {
        let error = crate::http_lib::transport::get_bytes(&format!("http://{SELF_TEST_HOST}/"), &[]).expect_err("the guard refuses the request");
        assert!(error.message().contains(REFUSAL), "{error}");
        let log = std::fs::read_to_string(std::env::temp_dir().join(LOG_NAME)).expect("the refusal is recorded");
        assert!(log.lines().any(|line| line.starts_with(SELF_TEST_HOST)), "{log}");
    }
}
