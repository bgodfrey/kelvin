// Port of KiCad 10.0.8 common/io/altium/altium_binary_parser.cpp.

use std::collections::BTreeMap;
use std::path::Path;

use miniz_oxide::inflate::decompress_to_vec_zlib;

use super::compound_file_reader::{CfbEntry, CompoundFileReader};
use super::parser_utils::{altium_property_to_kicad_string, wx_trim, wx_trim_end};
use super::props_utils::{convert_to_kicad_unit, Props};
use super::AltiumError;
use crate::geom::vector2d::V2;

pub fn format_path(path: &[&str]) -> String {
    path.join("\\")
}

pub fn latin1_cstr(bytes: &[u8]) -> String {
    bytes.iter().take_while(|&&b| b != 0).map(|&b| char::from(b)).collect()
}

pub fn utf8_cstr(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8(bytes[..end].to_vec()).unwrap_or_default()
}

pub fn utf16le(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
    String::from_utf16(&units).unwrap_or_default()
}

#[derive(Debug, Clone, Copy, Default)]
pub struct AltiumSymbolData {
    pub symbol: Option<CfbEntry>,
    pub pins_frac: Option<CfbEntry>,
    pub pins_wide_text: Option<CfbEntry>,
    pub pins_text_data: Option<CfbEntry>,
    pub pins_symbol_line_width: Option<CfbEntry>,
}

pub struct AltiumCompoundFile {
    pub reader: CompoundFileReader,
}

impl AltiumCompoundFile {
    pub fn open(path: &Path) -> Result<AltiumCompoundFile, AltiumError> {
        let buffer = std::fs::read(path).map_err(|_| AltiumError(format!("Cannot open file '{}'.", path.display())))?;
        AltiumCompoundFile::from_buffer(buffer)
    }

    pub fn from_buffer(buffer: Vec<u8>) -> Result<AltiumCompoundFile, AltiumError> {
        let reader = CompoundFileReader::new(buffer).map_err(|error| AltiumError(error.to_string()))?;
        Ok(AltiumCompoundFile { reader })
    }

    pub fn decode_int_lib_stream(&self, entry: &CfbEntry) -> Result<Option<AltiumCompoundFile>, AltiumError> {
        if entry.size < 1 {
            return Ok(None);
        }
        let buffer = self.reader.read_file(entry, 0, entry.size as usize)?;
        match buffer[0] {
            0x02 => {
                let decoded = decompress_to_vec_zlib(&buffer[1..]).unwrap_or_default();
                AltiumCompoundFile::from_buffer(decoded).map(Some)
            }
            0x00 => AltiumCompoundFile::from_buffer(buffer[1..].to_vec()).map(Some),
            _ => Ok(None),
        }
    }

    pub fn find_stream_single_level(&self, entry: Option<&CfbEntry>, name: &str, is_stream: bool) -> Result<Option<CfbEntry>, AltiumError> {
        let Some(entry) = entry else { return Ok(None) };
        let mut found = None;
        self.reader.enum_files(entry, 1, &mut |candidate, _, _| {
            if found.is_some() {
                return Ok(1);
            }
            if self.reader.is_stream(candidate) == is_stream && candidate.name_utf8() == name {
                found = Some(*candidate);
                return Ok(1);
            }
            Ok(0)
        })?;
        Ok(found)
    }

    pub fn get_lib_symbols(&self, start: Option<&CfbEntry>) -> Result<BTreeMap<String, AltiumSymbolData>, AltiumError> {
        let root = match start {
            Some(start) => Some(*start),
            None => self.reader.get_root_entry()?,
        };
        let Some(root) = root else { return Ok(BTreeMap::new()) };
        let mut folders: BTreeMap<String, AltiumSymbolData> = BTreeMap::new();
        self.reader.enum_files(&root, 1, &mut |dir_entry, _, _| {
            let dir_name = dir_entry.name_wstring();
            if self.reader.is_stream(dir_entry) {
                return Ok(0);
            }
            self.reader.enum_files(dir_entry, 1, &mut |entry, _, _| {
                if self.reader.is_stream(entry) {
                    let slot = match entry.name_wstring().as_str() {
                        "Data" => Some(0),
                        "PinFrac" => Some(1),
                        "PinWideText" => Some(2),
                        "PinTextData" => Some(3),
                        _ => None,
                    };
                    if let Some(slot) = slot {
                        let data = folders.entry(dir_name.clone()).or_default();
                        let target = match slot {
                            0 => &mut data.symbol,
                            1 => &mut data.pins_frac,
                            2 => &mut data.pins_wide_text,
                            _ => &mut data.pins_text_data,
                        };
                        *target = Some(*entry);
                    }
                }
                Ok(0)
            })?;
            Ok(0)
        })?;
        Ok(folders)
    }

    pub fn enum_dir(&self, dir: &str) -> Result<BTreeMap<String, CfbEntry>, AltiumError> {
        let Some(root) = self.reader.get_root_entry()? else { return Ok(BTreeMap::new()) };
        let mut files = BTreeMap::new();
        self.reader.enum_files(&root, 1, &mut |dir_entry, _, _| {
            if self.reader.is_stream(dir_entry) || dir_entry.name_wstring() != dir {
                return Ok(0);
            }
            self.reader.enum_files(dir_entry, 1, &mut |entry, _, _| {
                if self.reader.is_stream(entry) {
                    files.insert(entry.name_wstring(), *entry);
                }
                Ok(0)
            })?;
            Ok(0)
        })?;
        Ok(files)
    }

    pub fn find_stream_from(&self, start: Option<&CfbEntry>, path: &[&str]) -> Result<Option<CfbEntry>, AltiumError> {
        let mut current = match start {
            Some(start) => Some(*start),
            None => self.reader.get_root_entry()?,
        };
        let mut names = path.iter().peekable();
        while let Some(entry) = current {
            let Some(name) = names.next() else { return Ok(None) };
            if names.peek().is_none() {
                return self.find_stream_single_level(Some(&entry), name, true);
            }
            current = self.find_stream_single_level(Some(&entry), name, false)?;
        }
        Ok(None)
    }

    pub fn find_stream(&self, path: &[&str]) -> Result<Option<CfbEntry>, AltiumError> {
        self.find_stream_from(None, path)
    }
}

pub struct AltiumBinaryParser {
    content: Vec<u8>,
    pos: usize,
    subrecord_end: Option<usize>,
    error: bool,
}

impl AltiumBinaryParser {
    pub fn from_stream(file: &AltiumCompoundFile, entry: &CfbEntry) -> Result<AltiumBinaryParser, AltiumError> {
        let content = file.reader.read_file(entry, 0, entry.size as usize)?;
        Ok(AltiumBinaryParser::new(content))
    }

    pub fn new(content: Vec<u8>) -> AltiumBinaryParser {
        AltiumBinaryParser { content, pos: 0, subrecord_end: None, error: false }
    }

    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        if self.get_remaining_bytes() >= N {
            let bytes: [u8; N] = self.content[self.pos..self.pos + N].try_into().expect("N bytes");
            self.pos += N;
            Some(bytes)
        } else {
            self.pos = self.content.len();
            self.error = true;
            None
        }
    }

    pub fn read_u8(&mut self) -> u8 {
        self.take::<1>().map_or(0, |b| b[0])
    }

    pub fn read_u16(&mut self) -> u16 {
        self.take::<2>().map_or(0, u16::from_le_bytes)
    }

    pub fn read_u32(&mut self) -> u32 {
        self.take::<4>().map_or(0, u32::from_le_bytes)
    }

    pub fn read_i32(&mut self) -> i32 {
        self.take::<4>().map_or(0, i32::from_le_bytes)
    }

    pub fn read_f64(&mut self) -> f64 {
        self.take::<8>().map_or(0.0, f64::from_le_bytes)
    }

    pub fn peek_u8(&mut self) -> u8 {
        let (pos, error) = (self.pos, self.error);
        let value = self.read_u8();
        (self.pos, self.error) = (pos, error);
        value
    }

    pub fn read_char_buffer(&mut self) -> Vec<u8> {
        let len = self.read_u8() as usize;
        if self.get_remaining_bytes() >= len {
            let bytes = self.content[self.pos..self.pos + len].to_vec();
            self.pos += len;
            bytes
        } else {
            self.error = true;
            Vec::new()
        }
    }

    pub fn read_wx_string(&mut self) -> String {
        latin1_cstr(&self.read_char_buffer())
    }

    pub fn read_wide_string_table(&mut self) -> BTreeMap<u32, String> {
        let mut table = BTreeMap::new();
        let mut remaining = self.get_remaining_bytes();
        while remaining >= 8 {
            let index = self.read_u32();
            let mut length = self.read_u32() as usize;
            let mut text = String::new();
            remaining -= 8;
            if length <= 2 {
                length = 0;
            } else {
                if length > remaining {
                    break;
                }
                text = utf16le(&self.content[self.pos..self.pos + length - 2]);
            }
            table.entry(index).or_insert(text);
            self.pos += length;
            remaining -= length;
        }
        table
    }

    pub fn read_vector(&mut self, size: usize) -> Vec<u8> {
        if size > self.get_remaining_bytes() {
            self.error = true;
            return Vec::new();
        }
        let data = self.content[self.pos..self.pos + size].to_vec();
        self.pos += size;
        data
    }

    pub fn read_bytes(&mut self, out: &mut [u8]) -> usize {
        if out.len() > self.get_remaining_bytes() {
            self.error = true;
            return 0;
        }
        out.copy_from_slice(&self.content[self.pos..self.pos + out.len()]);
        self.pos += out.len();
        out.len()
    }

    pub fn read_kicad_unit(&mut self) -> i32 {
        convert_to_kicad_unit(self.read_i32() as f64)
    }

    pub fn read_kicad_unit_x(&mut self) -> i32 {
        self.read_kicad_unit()
    }

    pub fn read_kicad_unit_y(&mut self) -> i32 {
        -self.read_kicad_unit()
    }

    pub fn read_vector2i_pos(&mut self) -> V2 {
        let x = self.read_kicad_unit_x();
        let y = self.read_kicad_unit_y();
        V2::new(x, y)
    }

    pub fn read_vector2i_size(&mut self) -> V2 {
        let x = self.read_kicad_unit();
        let y = self.read_kicad_unit();
        V2::new(x, y)
    }

    pub fn read_and_set_subrecord_length(&mut self) -> usize {
        let length = self.read_u32() as usize;
        self.subrecord_end = Some(self.pos + length);
        length
    }

    pub fn read_properties(&mut self) -> Props {
        self.read_properties_with(|_| Props::new())
    }

    pub fn read_properties_with(&mut self, handle_binary_data: impl FnOnce(&[u8]) -> Props) -> Props {
        let mut kv = Props::new();
        let mut length = self.read_u32() as usize;
        let is_binary = length & 0xff00_0000 != 0;
        length &= 0x00ff_ffff;
        if length > self.get_remaining_bytes() {
            self.error = true;
            return kv;
        }
        if length == 0 {
            return kv;
        }
        let has_null_byte = self.content[self.pos + length - 1] == 0;
        let str_len = length - usize::from(has_null_byte && !is_binary);
        let raw = self.content[self.pos..self.pos + str_len].to_vec();
        self.pos += length;
        if is_binary {
            return handle_binary_data(&raw);
        }
        parse_property_tokens(&raw, |key, value| {
            kv.entry(key).or_insert_with(|| wx_trim_end(&value).to_string());
        });
        if kv.get("RECORD").map(String::as_str) != Some("4") {
            for key in ["DESIGNATOR", "NAME", "TEXT"] {
                if let Some(value) = kv.get_mut(key) {
                    *value = altium_property_to_kicad_string(value);
                }
            }
        }
        kv
    }

    pub fn skip(&mut self, length: usize) {
        if self.get_remaining_bytes() >= length {
            self.pos += length;
        } else {
            self.error = true;
        }
    }

    pub fn skip_subrecord(&mut self) {
        match self.subrecord_end {
            Some(end) if end >= self.pos => self.pos = end,
            _ => self.error = true,
        }
    }

    pub fn expect_fully_parsed(&self, stream: &str) -> Result<(), AltiumError> {
        if self.get_remaining_bytes() == 0 { Ok(()) } else { Err(AltiumError(format!("{stream} stream is not fully parsed"))) }
    }

    pub fn get_remaining_bytes(&self) -> usize {
        self.content.len().saturating_sub(self.pos)
    }

    pub fn get_remaining_subrecord_bytes(&self) -> usize {
        match self.subrecord_end {
            Some(end) if end > self.pos => end - self.pos,
            _ => 0,
        }
    }

    pub fn has_parsing_error(&self) -> bool {
        self.error
    }
}

pub fn parse_property_tokens(raw: &[u8], mut insert: impl FnMut(String, String)) {
    let find = |needle: u8, from: usize| raw.get(from..).and_then(|rest| rest.iter().position(|&b| b == needle)).map(|at| at + from);
    let mut token_end = Some(0);
    while let Some(end) = token_end.filter(|&end| end < raw.len()) {
        let token_start = find(b'|', end);
        let token_equal = find(b'=', end);
        let key_start = if token_start.unwrap_or(usize::MAX) <= token_equal.unwrap_or(usize::MAX) {
            token_start.map_or(0, |start| start + 1)
        } else {
            end
        };
        token_end = find(b'|', key_start);
        let equal = token_equal.unwrap_or(usize::MAX);
        if equal >= token_end.unwrap_or(usize::MAX) {
            continue;
        }
        let stop = *token_end.get_or_insert(raw.len() + 1);
        let key = wx_trim(&latin1_cstr(&raw[key_start..equal])).to_ascii_uppercase();
        let value_bytes = &raw[equal + 1..stop.min(raw.len())];
        let mut value = if key.starts_with("%UTF8%") { utf8_cstr(value_bytes) } else { latin1_cstr(value_bytes) };
        if key != "PATTERN" && key != "SOURCEFOOTPRINTLIBRARY" {
            value = value.replace('\u{ff}', "\u{a0}");
        }
        insert(key, value);
    }
}
