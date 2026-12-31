use std::path::{Path, PathBuf};

use crate::cli::Outcome;
pub use kelvin_plugins::assembly_guide::export;

pub(crate) fn run(args: &[String], package: bool) -> Outcome {
    let usage = "kelvin assembly guide|package FILE [-o NEW_FOLDER_OR_ZIP] [--units N] [--letter] [--case PIECE.step]... [--save-steps]";
    if args.iter().any(|s| matches!(s.as_str(), "-h" | "--help")) {
        return Outcome::said(format!("{usage}\n"));
    }
    let mut file = None;
    let mut output = None;
    let mut cases = Vec::new();
    let (mut units, mut letter, mut save) = (1, false, false);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-o" | "--output" => match args.next() {
                Some(v) => output = Some(PathBuf::from(v)),
                None => return Outcome::failed(1, usage),
            },
            "--case" => match args.next() {
                Some(v) => cases.push(PathBuf::from(v)),
                None => return Outcome::failed(1, usage),
            },
            "--units" => match args.next().and_then(|v| v.parse().ok()) {
                Some(v) => units = v,
                None => return Outcome::failed(1, usage),
            },
            "--letter" => letter = true,
            "--save-steps" => save = true,
            v if !v.starts_with('-') && file.is_none() => file = Some(Path::new(v)),
            _ => return Outcome::failed(1, usage),
        }
    }
    let Some(file) = file else { return Outcome::failed(1, usage) };
    let output = output.unwrap_or_else(|| file.with_extension(if package { "box-build.zip" } else { "guide" }));
    match export(file, &cases, &output, units, package, letter, save) {
        Ok(steps) => Outcome::said(format!("{} ({} steps)\n", output.display(), steps.len())),
        Err(e) => Outcome::failed(5, e),
    }
}
