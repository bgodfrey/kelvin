use std::path::Path;
use std::process::Command;

pub fn kelvin(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_kelvin"))
        .current_dir(dir)
        .args(args)
        .env("KELVIN_OFFLINE", "1")
        .env("KELVIN_PARTS_CACHE", dir.join("cache"))
        .env("KICAD_CONFIG_HOME", dir.join("config"))
        .env_remove("KELVIN_LEVEL")
        .output()
        .unwrap();
    (output.status.code().unwrap_or(-1), String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap())
}
