// Port of KiCad 10.0.8 common/embedded_files.cpp (EMBEDDED_FILES_PARSER::ParseEmbedded, WriteEmbeddedFiles).

use crate::import::common::embedded_files::{register_font_files, upgrade_legacy_hash};
use crate::pcb::embedded::{EmbeddedFile, EmbeddedFileType, EmbeddedFiles, MIME_BASE64_LENGTH};
use crate::sexpr::{List, Writer};

use super::read::{R, expect_list, parse_err, string_arg, token};

pub fn parse_embedded(list: &List<'_>, files: &mut EmbeddedFiles) -> R<()> {
    for node in list.args() {
        let file_list = expect_list(node)?;
        if file_list.name() != "file" {
            return Err(parse_err(file_list.span.start, "Expecting file"));
        }
        let mut file: Option<EmbeddedFile> = None;
        for node in file_list.args() {
            let entry = expect_list(node)?;
            let need_file = |file: &Option<EmbeddedFile>| {
                if file.is_none() { Err(parse_err(entry.span.start, "Expecting name")) } else { Ok(()) }
            };
            match entry.name() {
                "checksum" => {
                    need_file(&file)?;
                    file.as_mut().expect("checked").data_hash = string_arg(entry, 0)?;
                }
                "data" => {
                    need_file(&file)?;
                    let mut data = String::new();
                    for node in entry.args() {
                        let Some(atom) = node.as_atom() else {
                            return Err(parse_err(node.span().start, "Expecting base64 file data"));
                        };
                        data.push_str(&atom.text());
                    }
                    let data = data.strip_prefix('|').unwrap_or(&data);
                    let data = data.strip_suffix('|').unwrap_or(data);
                    file.as_mut().expect("checked").compressed_encoded_data = data.to_string();
                }
                "name" => {
                    file = Some(EmbeddedFile {
                        name: string_arg(entry, 0)?,
                        file_type: EmbeddedFileType::Other,
                        compressed_encoded_data: String::new(),
                        data_hash: String::new(),
                    });
                }
                "type" => {
                    need_file(&file)?;
                    file.as_mut().expect("checked").file_type = match entry.args().first().and_then(token) {
                        Some("datasheet") => EmbeddedFileType::Datasheet,
                        Some("font") => EmbeddedFileType::Font,
                        Some("model") => EmbeddedFileType::Model,
                        Some("worksheet") => EmbeddedFileType::Worksheet,
                        Some("other") => EmbeddedFileType::Other,
                        _ => return Err(parse_err(entry.span.start, "Expecting datasheet, font, model, worksheet or other")),
                    };
                }
                _ => return Err(parse_err(entry.span.start, "Expecting checksum, data or name")),
            }
        }
        if let Some(mut file) = file {
            upgrade_legacy_hash(&file.compressed_encoded_data, &mut file.data_hash);
            files.insert(file.name.clone(), file);
        }
    }
    register_font_files(
        files.values().filter(|file| file.file_type == EmbeddedFileType::Font).map(|file| (file.name.as_str(), file.compressed_encoded_data.as_str(), file.data_hash.as_str())),
    );
    Ok(())
}

pub fn write_embedded(w: &mut Writer, files: &EmbeddedFiles, write_data: bool) {
    w.open("embedded_files");
    for file in files.values() {
        if file.compressed_encoded_data.is_empty() {
            continue;
        }
        w.open("file");
        w.open("name").string(&file.name).close();
        let kind = match file.file_type {
            EmbeddedFileType::Datasheet => "datasheet",
            EmbeddedFileType::Font => "font",
            EmbeddedFileType::Model => "model",
            EmbeddedFileType::Worksheet => "worksheet",
            EmbeddedFileType::Other => "other",
        };
        w.open("type").sym(kind).close();
        if write_data {
            w.open("data");
            let data = file.compressed_encoded_data.as_bytes();
            let mut first = 0;
            while first < data.len() {
                let length = (data.len() - first).min(MIME_BASE64_LENGTH);
                let chunk = std::str::from_utf8(&data[first..first + length]).expect("base64 is ASCII");
                let lead = if first == 0 { "|" } else { "" };
                let tail = if data.len() - first == length { "|" } else { "" };
                w.raw(&format!("{lead}{chunk}{tail}"));
                first += MIME_BASE64_LENGTH;
            }
            w.close();
        }
        w.open("checksum").string(&file.data_hash).close();
        w.close();
    }
    w.close();
}

pub fn clear_embedded_fonts(files: &mut EmbeddedFiles) {
    files.retain(|_, file| file.file_type != EmbeddedFileType::Font);
}
