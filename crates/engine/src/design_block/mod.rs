// Port of KiCad 10.0.8 common/design_block.h, common/design_block.cpp and common/design_block_io.cpp.

pub mod library;
#[cfg(test)]
mod tests;

use std::fmt;
use std::path::{Path, PathBuf};

use serde::de::{Deserializer, MapAccess, Visitor};
use serde::Deserialize;

use crate::io_error::IoError;
use crate::project::json::dump_string;
use crate::sch::common::LibId;

pub const BLOCK_EXTENSION: &str = "kicad_block";
pub const LIBRARY_EXTENSION: &str = "kicad_blocks";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DesignBlock {
    pub lib_id: LibId,
    pub schematic_file: Option<PathBuf>,
    pub board_file: Option<PathBuf>,
    pub lib_description: String,
    pub keywords: String,
    pub fields: Vec<(String, String)>,
}

impl DesignBlock {
    pub fn name(&self) -> &str {
        &self.lib_id.item_name
    }

    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    pub fn set_field(&mut self, name: &str, value: &str) {
        match self.fields.iter_mut().find(|(key, _)| key == name) {
            Some((_, slot)) => *slot = value.to_string(),
            None => self.fields.push((name.to_string(), value.to_string())),
        }
    }
}

fn error(message: String) -> IoError {
    IoError::new(message)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileOp {
    CreateLibrary(PathBuf),
    CreateDir(PathBuf),
    Write { path: PathBuf, text: String },
    WriteText { path: PathBuf, text: String },
    RemoveDir(PathBuf),
    Rename { from: PathBuf, to: PathBuf },
    Parts(Vec<crate::parts::FileWrite>),
}

pub fn block_dir(library: &Path, name: &str) -> PathBuf {
    library.join(format!("{name}.{BLOCK_EXTENSION}"))
}

fn block_file(library: &Path, name: &str, extension: &str) -> PathBuf {
    block_dir(library, name).join(format!("{name}.{extension}"))
}

pub fn enumerate(library: &Path) -> Result<Vec<String>, IoError> {
    let entries = std::fs::read_dir(library).map_err(|_| error(format!("Design block '{}' does not exist.", library.display())))?;
    let suffix = format!(".{BLOCK_EXTENSION}");
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .filter(|name| name.len() > suffix.len() && name.to_ascii_lowercase().ends_with(&suffix))
        .map(|name| name.split('.').next().unwrap_or_default().to_string())
        .collect();
    names.sort();
    Ok(names)
}

pub fn exists(library: &Path, name: &str) -> bool {
    block_dir(library, name).is_dir()
}

pub fn load(library: &Path, name: &str) -> Result<DesignBlock, IoError> {
    let dir = block_dir(library, name);
    if !dir.is_dir() {
        return Err(error(format!("Design block '{}' does not exist.", with_separator(&dir))));
    }
    let mut block = DesignBlock { lib_id: LibId { lib_nickname: String::new(), item_name: name.to_string() }, ..DesignBlock::default() };
    let schematic = block_file(library, name, "kicad_sch");
    let board = block_file(library, name, "kicad_pcb");
    let metadata = block_file(library, name, "json");
    block.schematic_file = schematic.is_file().then_some(schematic);
    block.board_file = board.is_file().then_some(board);
    if metadata.is_file() {
        let unreadable = || error(format!("Design block metadata file '{}' could not be read.", metadata.display()));
        let text = std::fs::read_to_string(&metadata).map_err(|_| unreadable())?;
        let parsed: Metadata = serde_json::from_str(&text).map_err(|_| unreadable())?;
        block.lib_description = parsed.description.unwrap_or_default();
        block.keywords = parsed.keywords.unwrap_or_default();
        if let Some(Fields(fields)) = parsed.fields {
            for (key, value) in fields {
                block.set_field(&key, &value);
            }
        }
    }
    Ok(block)
}

fn with_separator(dir: &Path) -> String {
    format!("{}{}", dir.display(), std::path::MAIN_SEPARATOR)
}

pub fn save(library: &Path, block: &DesignBlock, schematic: Option<String>, board: Option<String>) -> Result<Vec<FileOp>, IoError> {
    if !block.lib_id.is_valid() {
        return Err(error("Design block does not have a valid library ID.".to_string()));
    }
    if block.schematic_file.is_none() && schematic.is_none() && block.board_file.is_none() && board.is_none() {
        return Err(error("Design block does not have a schematic or board file.".to_string()));
    }
    let name = block.name();
    let mut ops = vec![FileOp::CreateDir(block_dir(library, name))];
    let sources = [(schematic, &block.schematic_file, "kicad_sch", "Schematic"), (board, &block.board_file, "kicad_pcb", "Board")];
    for (text, source, extension, kind) in sources {
        let destination = block_file(library, name, extension);
        let op = match (text, source) {
            (Some(text), _) => Some(FileOp::WriteText { path: destination.clone(), text }),
            (None, Some(source)) if !source.is_file() => {
                return Err(error(format!("{kind} source file '{}' does not exist.", source.display())));
            }
            (None, Some(source)) if *source == destination => None,
            (None, Some(source)) => Some(FileOp::Write {
                path: destination.clone(),
                text: std::fs::read_to_string(source).map_err(|_| {
                    error(format!("{kind} file '{}' could not be saved as design block at '{}'.", source.display(), destination.display()))
                })?,
            }),
            (None, None) => None,
        };
        ops.extend(op);
    }
    ops.push(FileOp::Write { path: block_file(library, name, "json"), text: metadata_json(block) });
    Ok(ops)
}

pub fn delete(library: &Path, name: &str) -> Result<FileOp, IoError> {
    let dir = block_dir(library, name);
    if !dir.is_dir() {
        return Err(error(format!("Design block '{name}.{BLOCK_EXTENSION}' does not exist.")));
    }
    Ok(FileOp::RemoveDir(dir))
}

pub fn is_library_writable(library: &Path) -> bool {
    std::fs::metadata(library).is_ok_and(|meta| meta.is_dir() && !meta.permissions().readonly())
}

pub fn metadata_json(block: &DesignBlock) -> String {
    let mut out = String::from("{\n\"description\": ");
    dump_string(&block.lib_description, &mut out);
    out.push_str(",\n\"keywords\": ");
    dump_string(&block.keywords, &mut out);
    out.push_str(",\n\"fields\": ");
    if block.fields.is_empty() {
        out.push_str("{}");
    } else {
        out.push_str("{\n");
        for (index, (key, value)) in block.fields.iter().enumerate() {
            dump_string(key, &mut out);
            out.push_str(": ");
            dump_string(value, &mut out);
            out.push_str(if index + 1 < block.fields.len() { ",\n" } else { "\n" });
        }
        out.push('}');
    }
    out.push_str("\n}");
    out
}

impl FileOp {
    pub fn targets(&self) -> Vec<&PathBuf> {
        match self {
            FileOp::CreateLibrary(path) | FileOp::CreateDir(path) | FileOp::RemoveDir(path) | FileOp::Write { path, .. } | FileOp::WriteText { path, .. } => vec![path],
            FileOp::Rename { from, to } => vec![from, to],
            FileOp::Parts(writes) => writes.iter().map(|write| &write.path).collect(),
        }
    }
}

pub fn apply(ops: &[FileOp]) -> Result<(), IoError> {
    for op in ops {
        match op {
            FileOp::CreateLibrary(dir) => {
                if dir.is_dir() {
                    return Err(error(format!("Cannot overwrite library path '{}'.", dir.display())));
                }
                std::fs::create_dir_all(dir).map_err(|_| {
                    error(format!(
                        "Library path '{}' could not be created.\n\nMake sure you have write permissions and try again.",
                        dir.display()
                    ))
                })?;
            }
            FileOp::CreateDir(dir) => {
                if !dir.is_dir() {
                    std::fs::create_dir(dir)
                        .map_err(|_| error(format!("Design block folder '{}' could not be created.", with_separator(dir))))?;
                }
            }
            FileOp::Write { path, text } => {
                crate::atomic_file::write(path, text.as_bytes())
                    .map_err(|write| error(format!("{}: {write}", path.display())))?;
            }
            FileOp::Parts(writes) => {
                crate::parts::write_all(writes).map_err(|write| error(write.to_string()))?;
            }
            FileOp::WriteText { path, text } => {
                crate::atomic_file::write_text(path, text).map_err(|write| error(format!("{}: {write}", path.display())))?;
            }
            FileOp::RemoveDir(dir) => {
                std::fs::remove_dir_all(dir).map_err(|_| error(format!("Design block folder '{}' could not be deleted.", dir.display())))?;
            }
            FileOp::Rename { from, to } => {
                std::fs::rename(from, to).map_err(|_| error(format!("Design block folder '{}' could not be renamed.", from.display())))?;
            }
        }
    }
    Ok(())
}

pub fn check_name(name: &str) -> Result<(), IoError> {
    let illegal = name.chars().find(|&c| c < ' ' || c == '\\' || c == ':').or_else(|| name.contains('/').then_some('/'));
    match illegal {
        Some(c) => Err(error(format!("Illegal character '{c}' in name '{name}'."))),
        None => Ok(()),
    }
}

pub fn fields_from_grid(rows: &[(String, String)]) -> Result<Vec<(String, String)>, IoError> {
    let mut fields: Vec<(String, String)> = Vec::new();
    for (name, value) in rows {
        let name = name.trim_end_matches([' ', '\t', '\n', '\r']).replace('\n', "").replace("  ", " ");
        if fields.iter().any(|(key, _)| *key == name) {
            return Err(error("Duplicate fields are not allowed.".to_string()));
        }
        fields.push((name, value.clone()));
    }
    Ok(fields)
}

#[derive(Deserialize)]
struct Metadata {
    description: Option<String>,
    keywords: Option<String>,
    fields: Option<Fields>,
}

struct Fields(Vec<(String, String)>);

impl<'de> Deserialize<'de> for Fields {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Fields, D::Error> {
        struct FieldsVisitor;
        impl<'de> Visitor<'de> for FieldsVisitor {
            type Value = Fields;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object of strings")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Fields, A::Error> {
                let mut fields = Vec::new();
                while let Some(entry) = map.next_entry::<String, String>()? {
                    fields.push(entry);
                }
                Ok(Fields(fields))
            }
        }
        deserializer.deserialize_map(FieldsVisitor)
    }
}
