// Port of KiCad 10.0.8 pcbnew/api/api_handler_pcb.cpp (handleAddEmbeddedFiles, handleSetEmbeddedFiles),
// pcbnew/api/api_pcb_utils.cpp (UnpackEmbeddedFiles), common/tool/embed_tool.cpp (EMBED_TOOL::AddFile, RemoveFile)
// and common/embedded_files.cpp (EMBEDDED_FILES::AddFile from a disk file, RemoveFile).

use crate::core::FileArg;
use std::path::Path;

use serde_json::Value;

use crate::import::common::embedded_files::{compress_and_encode, decompress_and_decode};
use crate::pcb::embedded::{add_file, EmbeddedFile, EmbeddedFileType, EmbeddedFiles};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::Design;
use super::{CommandError, Engine};

pub const SET_EMBEDDED_FILES: CommandDef = CommandDef {
    name: "board.set_embedded_files",
    effects: &[],
    title: "Set the embedded files of the board",
    description: "Checks each file as the IPC API does (the data must decode and decompress, and the hash must match; an empty hash is \
                  filled in) and then adds the files to the embedded files of the board, or with replace makes them the embedded \
                  files of the board. A file that does not pass leaves the board as it was. Replacing clears the flag that embeds fonts.",
    args: &[
        ArgDef::new("files", ArgKind::Json, "A list of {\"name\",\"type\",\"data\",\"data_hash\"}: name is the file name; type is datasheet, font, model, worksheet or other (other when omitted or unknown); data is base64 of the zstd-compressed bytes; data_hash may be omitted and is then computed, otherwise it must match. Example: [{\"name\":\"sheet.kicad_wks\",\"type\":\"worksheet\",\"data\":\"KLUv/SA...\",\"data_hash\":\"\"}] (data abbreviated).")
            .required(),
        ArgDef::new("replace", ArgKind::Bool, "True makes these the only embedded files of the board (an empty files list removes all). Omit or false to add to the present files."),
    ],
    kicad_actions: &[],
    run: set_embedded_files,
};

fn file_type(name: &str) -> EmbeddedFileType {
    match name {
        "datasheet" => EmbeddedFileType::Datasheet,
        "font" => EmbeddedFileType::Font,
        "model" => EmbeddedFileType::Model,
        "worksheet" => EmbeddedFileType::Worksheet,
        _ => EmbeddedFileType::Other,
    }
}

fn set_embedded_files(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let given: Vec<Value> = serde_json::from_value(args.json("files").clone()).map_err(|error| CommandError::argument("files", error.to_string()))?;
    let text = |entry: &Value, key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let mut unpacked = EmbeddedFiles::new();
    for entry in &given {
        let file = EmbeddedFile {
            name: text(entry, "name"),
            file_type: file_type(&text(entry, "type")),
            compressed_encoded_data: text(entry, "data"),
            data_hash: text(entry, "data_hash"),
        };
        let (_, hash) = decompress_and_decode(&file.compressed_encoded_data, &file.data_hash, true)
            .ok_or_else(|| CommandError::Refused("embedded file validation failed".to_string()))?;
        add_file(&mut unpacked, EmbeddedFile { data_hash: hash, ..file });
    }
    let replace = args.opt_bool("replace").unwrap_or(false);
    commit.edit_board_embedded_files(|files, embedded_fonts| {
        if replace {
            *files = unpacked;
            *embedded_fonts = false;
        } else {
            for file in unpacked.into_values() {
                add_file(files, file);
            }
        }
    });
    Ok(())
}

pub const ADD_EMBEDDED_FILE: CommandDef = CommandDef {
    name: "board.add_embedded_file",
    effects: &[],
    title: "Embed a file in the board",
    description: "Reads a file, compresses it and adds it to the embedded files of the board under its file name. The type comes from \
                  the extension: STP, STPZ, STEP, WRL and WRZ are models, WOFF, WOFF2, TTF and OTF are fonts, PDF is a datasheet, \
                  KICAD_WKS is a drawing sheet, anything else is other. A file with the same name stays as it is.",
    args: &[ArgDef::new("file", ArgKind::Text, "The file, absolute or relative to the project directory.").file(FileArg::Path).required()],
    kicad_actions: &["common.Embed.embededFile"],
    run: add_embedded_file,
};

pub const REMOVE_EMBEDDED_FILE: CommandDef = CommandDef {
    name: "board.remove_embedded_file",
    effects: &[],
    title: "Remove an embedded file from the board",
    description: "Removes the embedded file of that name from the board. A name that no file has changes nothing.",
    args: &[ArgDef::new("name", ArgKind::Text, "The name of the embedded file.").required()],
    kicad_actions: &["common.Embed.removeFile"],
    run: remove_embedded_file,
};

pub const SET_EMBEDDED_FONTS: CommandDef = CommandDef {
    name: "board.set_embedded_fonts",
    effects: &[],
    title: "Embed the fonts in the board file",
    description: "Sets the flag that makes the board file keep its embedded font files (the Embed fonts check box of the embedded files page of the board setup).",
    args: &[ArgDef::new("embed", ArgKind::Bool, "True to embed the fonts.").required()],
    kicad_actions: &[],
    run: set_embedded_fonts,
};

fn set_embedded_fonts(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    commit.design().open_board()?;
    let embed = args.bool("embed");
    commit.edit_board_embedded_files(|_, embedded_fonts| *embedded_fonts = embed);
    Ok(())
}

fn type_of_extension(name: &str) -> EmbeddedFileType {
    match Path::new(name).extension().map(|extension| extension.to_string_lossy().to_uppercase()).as_deref() {
        Some("STP" | "STPZ" | "STEP" | "WRL" | "WRZ") => EmbeddedFileType::Model,
        Some("WOFF" | "WOFF2" | "TTF" | "OTF") => EmbeddedFileType::Font,
        Some("PDF") => EmbeddedFileType::Datasheet,
        Some("KICAD_WKS") => EmbeddedFileType::Worksheet,
        _ => EmbeddedFileType::Other,
    }
}

fn add_embedded_file(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    embed_board_file(commit, args.text("file")).map(|_| ())
}

pub(super) fn embed_board_file(commit: &mut Commit, file: &str) -> Result<String, CommandError> {
    let embedded = read_file(commit.design(), file)?;
    let name = embedded.name.clone();
    commit.edit_board_embedded_files(|files, _| add_file(files, embedded));
    Ok(name)
}

pub(super) fn read_file(design: &Design, file: &str) -> Result<EmbeddedFile, CommandError> {
    let path = design.dir.join(file);
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or_else(|| CommandError::argument("file", "the path has no file name".to_string()))?;
    let data = std::fs::read(&path).map_err(|error| CommandError::Refused(format!("{}: {error}", path.display())))?;
    let (compressed_encoded_data, data_hash) = compress_and_encode(&data);
    Ok(EmbeddedFile { file_type: type_of_extension(&name), name, compressed_encoded_data, data_hash })
}

fn remove_embedded_file(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let name = args.text("name").to_string();
    commit.edit_board_embedded_files(|files, _| {
        files.remove(&name);
    });
    Ok(())
}

pub(super) fn extract_file(files: &EmbeddedFiles, owner: &str, name: &str, path: &Path) -> Result<(), String> {
    let file = files.get(name).ok_or_else(|| format!("The {owner} has no embedded file '{name}'."))?;
    let (data, _) = decompress_and_decode(&file.compressed_encoded_data, &file.data_hash, true)
        .ok_or_else(|| format!("The embedded file '{name}' does not decompress."))?;
    crate::atomic_file::write(path, &data).map_err(|error| format!("{}: {error}", path.display()))
}

impl Engine {
    pub fn extract_board_embedded_file(&self, name: &str, path: &Path) -> Result<(), String> {
        extract_file(&self.design.pcb().embedded_files, "board", name, path)
    }
}
