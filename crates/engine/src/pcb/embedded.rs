// Port of KiCad 10.0.8 common/embedded_files.cpp (EMBEDDED_FILES_PARSER::ParseEmbedded, WriteEmbeddedFiles, ClearEmbeddedFonts).

use std::collections::BTreeMap;

use crate::font::outline::EmbeddingPermission;
use crate::font::{Font, get_font};
use crate::import::common::embedded_files::{compress_and_encode, register_font_files, upgrade_legacy_hash};

use super::item::Drawing;
use super::lexer::{Lexer, Result, Tok};
use super::out::{quote, Out};
use super::parser::Parser;
use super::text::EdaText;

pub(crate) const MIME_BASE64_LENGTH: usize = 76;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbeddedFileType {
    Datasheet,
    Font,
    Model,
    Worksheet,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedFile {
    pub name: String,
    pub file_type: EmbeddedFileType,
    pub compressed_encoded_data: String,
    pub data_hash: String,
}

pub type EmbeddedFiles = BTreeMap<String, EmbeddedFile>;

pub fn add_file(files: &mut EmbeddedFiles, file: EmbeddedFile) {
    files.entry(file.name.clone()).or_insert(file);
}

pub fn fonts_to_embed<'a>(files: &EmbeddedFiles, texts: impl Iterator<Item = &'a EdaText>) -> EmbeddedFiles {
    let mut fonts = EmbeddedFiles::new();
    for text in texts {
        let Font::Outline(font) = get_font(&text.font_name, text.bold, text.italic, &[]) else { continue };
        if !matches!(font.get_embedding_permission(), EmbeddingPermission::Installable | EmbeddingPermission::Editable) {
            continue;
        }
        let Some(name) = font.file.file_name().map(|name| name.to_string_lossy().into_owned()) else { continue };
        if files.contains_key(&name) || fonts.contains_key(&name) {
            continue;
        }
        let Ok(data) = std::fs::read(&font.file) else { continue };
        let (compressed_encoded_data, data_hash) = compress_and_encode(&data);
        add_file(&mut fonts, EmbeddedFile { name, file_type: EmbeddedFileType::Font, compressed_encoded_data, data_hash });
    }
    fonts
}

pub fn drawing_text(drawing: &Drawing) -> Option<&EdaText> {
    match drawing {
        Drawing::Text(text) => Some(&text.base),
        Drawing::TextBox(text_box) => Some(&text_box.text),
        Drawing::Dimension(dimension) => Some(&dimension.text.base),
        _ => None,
    }
}

impl Parser<'_> {
    pub fn parse_embedded_files(&mut self, files: &mut EmbeddedFiles) -> Result<()> {
        let knew_bar = self.lx.knows_bar();
        self.lx.set_knows_bar(true);
        let result = self.parse_embedded_file_list(files);
        self.lx.set_knows_bar(knew_bar);
        register_font_files(
            files.values().filter(|file| file.file_type == EmbeddedFileType::Font).map(|file| (file.name.as_str(), file.compressed_encoded_data.as_str(), file.data_hash.as_str())),
        );
        result
    }

    fn parse_embedded_file_list(&mut self, files: &mut EmbeddedFiles) -> Result<()> {
        while self.next_list()? {
            if !self.is("file") {
                return Err(self.lx.expecting("file"));
            }
            let mut file: Option<EmbeddedFile> = None;
            while self.next_list()? {
                let key = self.text();
                if key != "name" && file.is_none() {
                    return Err(self.lx.expecting("name"));
                }
                match key.as_str() {
                    "checksum" => file.as_mut().expect("checked").data_hash = self.closing(Self::parse_text)?,
                    "data" => {
                        if self.next()? != Tok::Bar {
                            if self.lx.cur_tok() == Tok::Right {
                                continue;
                            }
                            return Err(self.lx.expecting("|"));
                        }
                        let data = match self.lx.read_bar_data() {
                            Some(data) => data,
                            None => {
                                let mut data = String::new();
                                while self.next()? != Tok::Bar {
                                    if !Lexer::is_symbol(self.lx.cur_tok()) {
                                        return Err(self.lx.expecting("base64 file data"));
                                    }
                                    data.push_str(self.lx.text());
                                }
                                data
                            }
                        };
                        file.as_mut().expect("checked").compressed_encoded_data = data;
                        self.need_right()?;
                    }
                    "name" => {
                        self.lx.need_symbol_or_number()?;
                        file = Some(EmbeddedFile {
                            name: self.text(),
                            file_type: EmbeddedFileType::Other,
                            compressed_encoded_data: String::new(),
                            data_hash: String::new(),
                        });
                        self.need_right()?;
                    }
                    "type" => {
                        self.next()?;
                        file.as_mut().expect("checked").file_type = match self.lx.text() {
                            "datasheet" => EmbeddedFileType::Datasheet,
                            "font" => EmbeddedFileType::Font,
                            "model" => EmbeddedFileType::Model,
                            "worksheet" => EmbeddedFileType::Worksheet,
                            "other" => EmbeddedFileType::Other,
                            _ => return Err(self.lx.expecting("datasheet, font, model, worksheet or other")),
                        };
                        self.need_right()?;
                    }
                    _ => return Err(self.lx.expecting("checksum, data or name")),
                }
            }
            if let Some(mut file) = file {
                upgrade_legacy_hash(&file.compressed_encoded_data, &mut file.data_hash);
                add_file(files, file);
            }
        }
        Ok(())
    }
}

impl Out<'_> {
    pub fn format_embedded_files<'f>(&mut self, files: impl Iterator<Item = &'f EmbeddedFile>, write_data: bool) {
        self.print("(embedded_files ");
        for file in files.filter(|file| !file.compressed_encoded_data.is_empty()) {
            let file_type = match file.file_type {
                EmbeddedFileType::Datasheet => "datasheet",
                EmbeddedFileType::Font => "font",
                EmbeddedFileType::Model => "model",
                EmbeddedFileType::Worksheet => "worksheet",
                EmbeddedFileType::Other => "other",
            };
            self.print(&format!("(file (name {})(type {file_type})", quote(&file.name)));
            if write_data {
                self.print("(data");
                let data = &file.compressed_encoded_data;
                let mut first = 0;
                while first < data.len() {
                    let length = (data.len() - first).min(MIME_BASE64_LENGTH);
                    let lead = if first == 0 { "|" } else { "" };
                    let tail = if data.len() - first == length { "|" } else { "" };
                    self.print(&format!("\n{lead}{}{tail}\n", &data[first..first + length]));
                    first += MIME_BASE64_LENGTH;
                }
                self.print(")");
            }
            self.print(&format!("(checksum {}))", quote(&file.data_hash)));
        }
        self.print(")");
    }
}
