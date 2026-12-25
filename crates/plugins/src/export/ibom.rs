use kelvin_engine::core::Engine;
use kelvin_engine::fab::ibom::{Options, build, sheet};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::Failure;
use crate::outputs::{self, Outputs, Reach};

const OP: &str = "kelvin.export.ibom";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct IbomArgs {
    #[serde(default)]
    file: String,
    #[serde(default)]
    tracks: bool,
}

pub(crate) fn ibom(engine: &Engine, reach: &Reach, written: &mut Outputs, args: IbomArgs) -> Result<Value, Failure> {
    let board = outputs::board_path(engine, OP)?;
    let file = if args.file.is_empty() { format!("{}-bom.html", outputs::stem(&board)) } else { args.file };
    let root = outputs::project_dir(engine, OP)?;
    let target = outputs::target(engine, OP, &file, "html")?;
    if reach.dry {
        return Ok(json!({ "would_write": file }));
    }
    let (_staged, on_disk) = outputs::board_on_disk(engine, OP)?;
    let failed = |error: kelvin_engine::fab::FabError| Failure::new("the assembly export failed", OP, error.to_string(), "fix what the export named, then run it again");
    written.provisional(OP, &target)?;
    let summary = build(&Options { board: on_disk, output: target.clone(), tracks: args.tracks }).map_err(failed)?;
    written.record(&target);
    written.picture = Some(sheet(engine.design().pcb(), &board).map_err(failed)?);
    Ok(json!({ "file": super::shown(&root, &target), "bytes": summary.bytes, "parts": summary.parts, "bom_lines": summary.lines }))
}
