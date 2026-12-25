// Port of KiCad 10.0.8 pcbnew/tools/pcb_control.cpp (PCB_CONTROL::CollectAndEmbed3DModels) and common/embedded_files.cpp (EMBEDDED_FILES::AddFile, EMBEDDED_FILE::GetLink).

use std::path::Path;

use serde_json::json;

use crate::import::common::embedded_files::compress_and_encode;
use crate::kiid::Kiid;
use crate::pcb::embedded::{add_file, EmbeddedFile, EmbeddedFileType, EmbeddedFiles};
use crate::pcb::model3d::resolver::{FilenameResolver, ModelOrigin};
use crate::project::EMBED_PREFIX;
use crate::project::env_vars::Environment;

use super::args::Args;
use super::commands::CommandDef;
use super::commit::Commit;
use super::pcb_delete::modify_footprint;
use super::design::DocId;
use super::CommandError;

const STEP_ALTERNATIVES: [&str; 9] = ["stp", "step", "STP", "STEP", "Stp", "Step", "stpz", "stpZ", "STPZ"];

pub(super) const COLLECT_3D_MODELS: CommandDef = CommandDef {
    name: "board.collect_3d_models",
    effects: &[],
    title: "Collect and embed 3D models",
    description: "Finds the file of each 3D model of the footprints of the board, as the 3D model resolver does, copies it into the \
                  embedded files of the board and points the model at the embedded copy (a name that starts with kicad-embed:// is \
                  left alone). A VRML model also takes along the STEP file next to it. The output lists the count of models that \
                  were embedded.",
    args: &[],
    kicad_actions: &["pcbnew.EditorControl.collect3DModels"],
    run: collect_3d_models,
};

fn file_type(extension: &str) -> EmbeddedFileType {
    match extension.to_uppercase().as_str() {
        "STP" | "STPZ" | "STEP" | "WRL" | "WRZ" => EmbeddedFileType::Model,
        "WOFF" | "WOFF2" | "TTF" | "OTF" => EmbeddedFileType::Font,
        "PDF" => EmbeddedFileType::Datasheet,
        "KICAD_WKS" => EmbeddedFileType::Worksheet,
        _ => EmbeddedFileType::Other,
    }
}

fn add_file_from_disk(files: &mut EmbeddedFiles, path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    if !files.contains_key(&name) {
        let data = std::fs::read(path).ok()?;
        let (compressed_encoded_data, data_hash) = compress_and_encode(&data);
        let file_type = path.extension().map_or(EmbeddedFileType::Other, |extension| file_type(&extension.to_string_lossy()));
        add_file(files, EmbeddedFile { name: name.clone(), file_type, compressed_encoded_data, data_hash });
    }
    Some(format!("{EMBED_PREFIX}{name}"))
}

fn collect_3d_models(commit: &mut Commit, _args: &Args) -> Result<(), CommandError> {
    let board_path = commit.design().file(DocId::Board).to_path_buf();
    let environment = commit.project().map_or_else(Environment::from_process, |project| project.environment.clone());
    let resolver = FilenameResolver::new(environment, board_path.parent());
    let origin = ModelOrigin { folder: board_path.parent().map(|dir| dir.to_string_lossy().into_owned()).unwrap_or_default(), owner: None };
    let mut files = commit.design().pcb().embedded_files.clone();
    let mut changes: Vec<(Kiid, Vec<(usize, String)>)> = Vec::new();
    let mut embedded = 0;
    for footprint in &commit.design().pcb().footprints {
        let mut renamed = Vec::new();
        for (index, model) in footprint.models.iter().enumerate() {
            if model.filename.starts_with(EMBED_PREFIX) {
                continue;
            }
            let Some(full_path) = resolver.resolve_path(&model.filename, &origin) else { continue };
            let Some(link) = add_file_from_disk(&mut files, &full_path) else { continue };
            renamed.push((index, link));
            embedded += 1;
            let extension = full_path.extension().map(|extension| extension.to_string_lossy().to_uppercase());
            if matches!(extension.as_deref(), Some("WRL" | "WRZ")) {
                let alternative = STEP_ALTERNATIVES.iter().map(|extension| full_path.with_extension(extension)).find(|alternative| alternative.is_file());
                if let Some(alternative) = alternative {
                    add_file_from_disk(&mut files, &alternative);
                }
            }
        }
        if !renamed.is_empty() {
            changes.push((footprint.uuid, renamed));
        }
    }
    if embedded == 0 {
        return Ok(());
    }
    commit.edit_board_embedded_files(|board_files, _| *board_files = files);
    for (id, renamed) in changes {
        modify_footprint(commit, id, |footprint| {
            for (index, link) in renamed {
                footprint.models[index].filename = link;
            }
        })?;
    }
    commit.output(json!({ "embedded": embedded, "message": format!("{embedded} 3D models embedded.") }));
    Ok(())
}
