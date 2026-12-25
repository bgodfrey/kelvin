use std::path::PathBuf;

use kelvin_engine::fab::bundle::{build, Options};
use kelvin_engine::fab::house::House;

use crate::board_command;
use crate::cli::Outcome;

const USAGE: &str = "usage: kelvin pcb fab BOARD --preset jlcpcb|pcbway|oshpark [-o DIR] [--no-refill] [--smd-only] [--no-drc]\n\
\n\
Writes the files a board house asks for: Gerbers and drill files (also zipped), BOM and placement CSV,\n\
a FABRICATION.md with the order settings, a preflight sheet that renders every produced layer, and a report. The default DIR is fab/<preset> next to the board.\n\
Zones are refilled in memory before plotting and checking unless --no-refill is given.\n\
Each preflight row reads pass, info (a fact, not a check), warn or FAIL. DRC errors under the project's own\n\
rules and anything under the house's published limits are FAIL.\n\
Advice rows (reference text, vias in pads, copper balance) read info or warn and never fail; they need DRC on.\n\
Price cliff rows name each item (small via, thin track, board size, via in a pad, extended part) that moves the quote past the fab's standard price, and what to change; they warn and never fail.\n\
Exit code 0: no row failed. Exit code 5: the files were written and at least one row failed.";

fn options(args: &[String]) -> Result<Options, String> {
    let (mut board, mut preset, mut out) = (None, None, None);
    let (mut check_zones, mut smd_only, mut drc) = (true, false, true);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--preset" => preset = Some(value()?),
            "-o" | "--output" => out = Some(PathBuf::from(value()?)),
            "--no-refill" => check_zones = false,
            "--smd-only" => smd_only = true,
            "--no-drc" => drc = false,
            other if other.starts_with('-') || board.is_some() => return Err(format!("unknown argument {other}")),
            other => board = Some(PathBuf::from(other)),
        }
    }
    let board = board.ok_or("no board given")?;
    let preset = preset.ok_or("--preset is required")?;
    let house = House::from_id(&preset).ok_or_else(|| format!("unknown preset {preset}"))?;
    let out = out.unwrap_or_else(|| board.parent().unwrap_or_else(|| std::path::Path::new("")).join("fab").join(house.id()));
    Ok(Options { house, board, out, check_zones, smd_only, drc })
}

pub fn run(args: &[String]) -> Outcome {
    board_command::with_options(args, USAGE, options, write)
}

fn write(options: Options) -> Outcome {
    if !options.board.is_file() {
        return Outcome::failed(3, format!("{}: no such board", options.board.display()));
    }
    let bundle = match build(&options) {
        Ok(bundle) => bundle,
        Err(error) => return Outcome::failed(1, error),
    };
    let mut stdout = format!("{} ({} files)\n", bundle.zip.display(), bundle.zipped.len());
    for name in &bundle.zipped {
        stdout.push_str(&format!("  {name}\n"));
    }
    stdout.push_str(&format!("{} ({} lines)\n", bundle.bom.display(), bundle.assembly.bom_lines));
    stdout.push_str(&format!("{} ({} placements)\n", bundle.cpl.display(), bundle.assembly.placements));
    stdout.push_str(&format!("{}\n{}\n{}\n", bundle.fabrication.display(), bundle.preflight.display(), bundle.report.display()));
    for check in &bundle.checks {
        stdout.push_str(&format!("{}  {}: {}\n", check.level.word(), check.title, check.detail));
    }
    Outcome { code: if bundle.failures() > 0 { 5 } else { 0 }, stdout, ..Outcome::default() }
}
