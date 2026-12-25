use kelvin_engine::core::Engine;
use kelvin_engine::pcb::export::Reporter;
use kelvin_render::export::{self, Input, Options, Shot};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::Failure;
use crate::outputs::{self, Outputs, Reach};

const OP: &str = "kelvin.export.model";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Format {
    Glb,
    Pcb3d,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ModelArgs {
    format: Format,
    #[serde(default)]
    file: String,
    #[serde(default = "yes")]
    components: bool,
    #[serde(default)]
    picture: bool,
}

fn yes() -> bool {
    true
}

pub(crate) fn model(engine: &Engine, reach: &Reach, written: &mut Outputs, args: ModelArgs) -> Result<Value, Failure> {
    let board = outputs::board_path(engine, OP)?;
    let extension = match args.format {
        Format::Glb => "glb",
        Format::Pcb3d => "pcb3d",
    };
    let file = if args.file.is_empty() { format!("3d/{}.{extension}", outputs::stem(&board)) } else { args.file };
    let root = outputs::project_dir(engine, OP)?;
    let target = outputs::target(engine, OP, &file, extension)?;
    if reach.dry {
        return Ok(json!({ "would_write": file }));
    }
    let name = board.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let input = Input { board: engine.design().pcb(), project: engine.project.as_ref(), file: &board, name: &name };
    let options = Options { components: args.components, ..Options::default() };
    let mut reporter = Reporter::default();
    let failed = |error: export::ExportError| Failure::new("the 3D export failed", OP, error.to_string(), "fix what the export named, then run it again");
    let (bytes, facts) = match args.format {
        Format::Glb => {
            let (bytes, summary) = export::glb(&input, &options, &mut reporter).map_err(failed)?;
            let [width, height, thickness] = summary.size_mm;
            (bytes, json!({ "triangles": summary.triangles, "parts": summary.parts, "models": summary.models, "synthesized": summary.synthesized, "without_body": summary.missing.len(), "board_mm": [width, height, thickness] }))
        }
        Format::Pcb3d => {
            let (bytes, summary) = export::pcb3d(&input, &options, &mut reporter).map_err(failed)?;
            (bytes, json!({ "component_files": summary.component_files, "pads": summary.pads, "synthesized": summary.synthesized }))
        }
    };
    written.write(OP, &target, &bytes)?;
    let mut reply = json!({ "file": super::shown(&root, &target), "bytes": bytes.len() });
    reply.as_object_mut().expect("a reply is an object").extend(facts.as_object().cloned().unwrap_or_default());
    if args.picture {
        let shot = Shot::default();
        match super::studio(engine, &board, shot).and_then(|view| crate::picture::stack(&view, &[])) {
            Ok(png) => written.picture = Some(png),
            Err(cause) => reply["note"] = json!(format!("no picture: {cause}")),
        }
    }
    Ok(reply)
}
