#[track_caller]
pub fn run_cases(cases: &[(&str, fn())]) {
    for (label, case) in cases {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(*case)) {
            let message = payload.downcast_ref::<String>().map(String::as_str).or_else(|| payload.downcast_ref::<&str>().copied()).unwrap_or_default();
            panic!("{label}: {message}");
        }
    }
}
