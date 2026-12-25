use std::path::PathBuf;

use kelvin_engine::fab::ibom::{build, Options};

use crate::board_command;
use crate::cli::Outcome;

const USAGE: &str = "usage: kelvin pcb ibom BOARD [-o FILE.html] [--tracks]\n\
\n\
Writes one self-contained HTML file for assembly: the BOM beside front and back views of the board,\n\
with search, highlighting, pin 1 marks and sourced and placed check marks. It needs no network.\n\
The default FILE is <board>-bom.html next to the board. --tracks adds the outer-layer tracks and vias.";

fn options(args: &[String]) -> Result<Options, String> {
    let (mut board, mut output, mut tracks) = (None, None, false);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-o" | "--output" => output = Some(PathBuf::from(args.next().ok_or_else(|| format!("{arg} needs a value"))?)),
            "--tracks" => tracks = true,
            other if other.starts_with('-') || board.is_some() => return Err(format!("unknown argument {other}")),
            other => board = Some(PathBuf::from(other)),
        }
    }
    let board: PathBuf = board.ok_or("no board given")?;
    let output = output.unwrap_or_else(|| {
        let stem = board.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        board.with_file_name(format!("{stem}-bom.html"))
    });
    Ok(Options { board, output, tracks })
}

pub fn run(args: &[String]) -> Outcome {
    board_command::with_options(args, USAGE, options, write)
}

fn write(options: Options) -> Outcome {
    if !options.board.is_file() {
        return Outcome::failed(3, format!("{}: no such board", options.board.display()));
    }
    match build(&options) {
        Ok(summary) => Outcome::said(format!("{}: {} parts in {} BOM lines, {} bytes\n", options.output.display(), summary.parts, summary.lines, summary.bytes)),
        Err(error) => Outcome::failed(1, error),
    }
}
