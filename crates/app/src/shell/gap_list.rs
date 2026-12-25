use std::io::Write;

pub fn stale(list: &str, gap: &str) {
    let Ok(path) = std::env::var("KELVIN_STALE_GAPS") else { return };
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path).expect("the file of stale gaps opens");
    writeln!(file, "{list}: {gap}").expect("the stale gap is written");
}
