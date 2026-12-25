// Port of KiCad 10.0.8 eeschema/sch_io/altium/sch_io_altium.cpp: CanReadLibrary, ParseLibComponent, ParseLibFile,
// ParseLibHeader, ensureLoadedLibrary and EnumerateSymbolLib; common/io/altium/altium_binary_parser.h:
// ALTIUM_BINARY_READER and ALTIUM_COMPRESSED_READER.

use std::cmp::Ordering;
use std::path::Path;

use crate::claimed;
use crate::io_error::IoError;
use miniz_oxide::inflate::decompress_to_vec_zlib;

use crate::import::common::wx_log::WxLog;
use crate::pcb::footprint_variant::cmp_no_case;
use crate::sch::bounding_box::DrawingSettings;
use crate::sch::field::FieldId;
use crate::sch::format::mils_to_iu;
use crate::sch::lib_symbol::LibSymbol;

use super::binary_parser::{AltiumBinaryParser, AltiumCompoundFile};
use super::parser_sch::{check_counts, read_record, record, AschOwner, AschSymbol};
use super::parser_utils::altium_to_kicad_lib_id;
use super::props_utils::{read_int, read_string, wx_atoi, Props};
use super::sch_helpers::{fixup_draw_items, fixup_symbol_pin_name_numbers};
use super::sch_loader::SchLoader;
use super::sch_records::{sch_lib_id, set_lib_description};

const LIBRARY_HEADER: &str = "Protel for Windows - Schematic Library Editor Binary File Version 5.0";
const OUT_OF_RANGE: &str = "ALTIUM_BINARY_READER: out of range";

const DRAWN: [i32; 12] = [
    record::LABEL,
    record::BEZIER,
    record::POLYLINE,
    record::POLYGON,
    record::ELLIPSE,
    record::PIECHART,
    record::ROUND_RECTANGLE,
    record::ELLIPTICAL_ARC,
    record::ARC,
    record::LINE,
    record::RECTANGLE,
    record::TEXT_FRAME,
];

fn io_error(message: &str) -> IoError {
    IoError::new(message.to_string())
}

fn std_error(message: &str) -> IoError {
    IoError::new(format!("Error parsing Altium library: {message}"))
}

pub fn can_read_library(path: &Path) -> bool {
    let has_extension = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("schlib") || ext.eq_ignore_ascii_case("intlib"));
    has_extension && check_file_header(path)
}

pub fn check_file_header(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else { return false };
    const COMPOUND_FILE_HEADER: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    if bytes.starts_with(&COMPOUND_FILE_HEADER) {
        return true;
    }
    let first_line = bytes.split(|&byte| byte == b'\n').next().unwrap_or(&[]);
    let first_line = first_line.strip_suffix(b"\r").unwrap_or(first_line);
    first_line.starts_with(b"|HEADER=")
}

struct BinaryReader<'a> {
    data: &'a [u8],
    position: usize,
}

impl<'a> BinaryReader<'a> {
    fn new(data: &'a [u8]) -> BinaryReader<'a> {
        BinaryReader { data, position: 0 }
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], IoError> {
        if self.position + count > self.data.len() {
            return Err(std_error(OUT_OF_RANGE));
        }
        let bytes = &self.data[self.position..self.position + count];
        self.position += count;
        Ok(bytes)
    }

    fn read_i32(&mut self) -> Result<i32, IoError> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().expect("four bytes")))
    }

    fn read_i16(&mut self) -> Result<i16, IoError> {
        Ok(i16::from_le_bytes(self.take(2)?.try_into().expect("two bytes")))
    }

    fn read_byte(&mut self) -> Result<u8, IoError> {
        Ok(self.take(1)?[0])
    }

    fn read_short_pascal_string(&mut self) -> Result<String, IoError> {
        let length = usize::from(self.read_byte()?);
        Ok(self.take(length)?.iter().map(|&byte| char::from(byte)).collect())
    }

    fn read_full_pascal_string(&mut self) -> Result<&'a [u8], IoError> {
        let length = self.read_i32()? as u32 as usize;
        self.take(length)
    }

    fn read_compressed_string(&mut self) -> Result<(i32, Vec<u8>), IoError> {
        if self.read_byte()? != 0xD0 {
            return Err(std_error("ALTIUM_COMPRESSED_READER: invalid compressed string"));
        }
        let id = self.read_short_pascal_string()?.parse::<i32>().unwrap_or(-1);
        let data = decompress_to_vec_zlib(self.read_full_pascal_string()?).unwrap_or_default();
        Ok((id, data))
    }
}

#[derive(Debug, Clone, Copy)]
struct SymbolPinFrac {
    x_frac: i32,
    y_frac: i32,
    len_frac: i32,
}

#[derive(Default)]
pub struct CaseInsensitiveMap {
    entries: Vec<(String, LibSymbol)>,
}

impl CaseInsensitiveMap {
    fn position(&self, key: &str) -> Result<usize, usize> {
        self.entries.binary_search_by(|(existing, _)| cmp_no_case(existing, key))
    }

    fn set(&mut self, key: String, value: LibSymbol) {
        match self.position(&key) {
            Ok(at) => self.entries[at].1 = value,
            Err(at) => self.entries.insert(at, (key, value)),
        }
    }

    fn insert(&mut self, key: String, value: LibSymbol) {
        if let Err(at) = self.position(&key) {
            self.entries.insert(at, (key, value));
        }
    }

    pub fn into_symbols(self) -> Vec<LibSymbol> {
        self.entries.into_iter().map(|(_, symbol)| symbol).collect()
    }
}

type FontSizes = Vec<i32>;

impl SchLoader<'_> {
    fn parse_lib_header(&mut self, file: &AltiumCompoundFile) -> Result<FontSizes, IoError> {
        let Some(entry) = file.find_stream(&["FileHeader"])? else { return Err(io_error("FileHeader not found")) };
        let mut reader = AltiumBinaryParser::from_stream(file, &entry)?;
        if reader.get_remaining_bytes() == 0 {
            return Err(io_error("FileHeader does not contain any data"));
        }
        let properties = reader.read_properties();
        let libtype = read_string(&properties, "HEADER", "");
        if cmp_no_case(&libtype, LIBRARY_HEADER) != Ordering::Equal {
            return Err(io_error("Expected Altium Schematic Library file version 5.0"));
        }

        let mut font_sizes: FontSizes = Vec::new();
        for (key, value) in &properties {
            let upper_key = key.to_uppercase();
            let Some(remaining) = upper_key.strip_prefix("SIZE") else { continue };
            if remaining.is_empty() {
                continue;
            }
            let Ok(index) = usize::try_from(wx_atoi(remaining)) else { continue };
            if index < 1 {
                continue;
            }
            if font_sizes.len() < index {
                claimed::check("The number of font sizes", index as u64, size_of::<i32>(), 0)?;
                font_sizes.resize(index, 0);
            }
            font_sizes[index - 1] = mils_to_iu(f64::from((f64::from(wx_atoi(value)) * 72.0 / 10.0) as i32));
        }
        Ok(font_sizes)
    }

    fn parse_lib_component(&mut self, properties: &Props) -> Vec<LibSymbol> {
        let elem = AschSymbol::new(properties);
        let mut symbols = Vec::new();
        for i in 0..elem.displaymodecount {
            let mut symbol = LibSymbol::new("");
            symbol.name = if elem.displaymodecount > 1 {
                format!("{} (Altium Display {})", elem.libreference, i + 1)
            } else {
                elem.libreference.clone()
            };
            symbol.lib_id.item_name = symbol.name.clone();
            let lib_name = self.get_lib_name();
            let lib_id = sch_lib_id(&altium_to_kicad_lib_id(&lib_name, &symbol.name));
            set_lib_description(&mut symbol, &elem.componentdescription);
            symbol.lib_id = lib_id;
            symbol.set_unit_count((elem.partcount - 1).max(1), true);
            symbols.push(symbol);
        }
        symbols
    }

    fn read_pin_fracs(file: &AltiumCompoundFile, stream: &crate::import::altium::compound_file_reader::CfbEntry) -> Result<Vec<(i32, SymbolPinFrac)>, IoError> {
        let mut reader = AltiumBinaryParser::from_stream(file, stream)?;
        let mut fracs = Vec::new();
        let mut failure = None;
        while reader.get_remaining_bytes() > 0 {
            reader.read_properties_with(|binary| {
                let outcome = (|| {
                    let mut compressed = BinaryReader::new(binary);
                    let (id, data) = compressed.read_compressed_string()?;
                    let mut inner = BinaryReader::new(&data);
                    let frac = SymbolPinFrac { x_frac: inner.read_i32()?, y_frac: inner.read_i32()?, len_frac: inner.read_i32()? };
                    Ok::<_, IoError>((id, frac))
                })();
                match outcome {
                    Ok((id, frac)) => {
                        if !fracs.iter().any(|(existing, _)| *existing == id) {
                            fracs.push((id, frac));
                        }
                    }
                    Err(error) => failure = Some(error),
                }
                Props::new()
            });
            if let Some(error) = failure {
                return Err(error);
            }
        }
        Ok(fracs)
    }

    fn binary_pin_properties(binary: &[u8], pin_fracs: &[(i32, SymbolPinFrac)], pin_index: i32) -> Result<Props, IoError> {
        let mut result = Props::new();
        let mut reader = BinaryReader::new(binary);
        let record_id = reader.read_i32()?;
        if record_id != record::PIN {
            return Err(io_error("Binary record missing PIN record"));
        }
        result.insert("RECORD".to_string(), record_id.to_string());
        reader.read_byte()?;
        result.insert("OWNERPARTID".to_string(), reader.read_i16()?.to_string());
        for key in ["OWNERPARTDISPLAYMODE", "SYMBOL_INNEREDGE", "SYMBOL_OUTEREDGE", "SYMBOL_INNER", "SYMBOL_OUTER"] {
            result.insert(key.to_string(), reader.read_byte()?.to_string());
        }
        result.insert("TEXT".to_string(), reader.read_short_pascal_string()?);
        reader.read_byte()?;
        result.insert("ELECTRICAL".to_string(), reader.read_byte()?.to_string());
        result.insert("PINCONGLOMERATE".to_string(), reader.read_byte()?.to_string());
        result.insert("PINLENGTH".to_string(), reader.read_i16()?.to_string());
        result.insert("LOCATION.X".to_string(), reader.read_i16()?.to_string());
        result.insert("LOCATION.Y".to_string(), reader.read_i16()?.to_string());
        result.insert("COLOR".to_string(), reader.read_i32()?.to_string());
        result.insert("NAME".to_string(), reader.read_short_pascal_string()?);
        result.insert("DESIGNATOR".to_string(), reader.read_short_pascal_string()?);
        result.insert("SWAPIDGROUP".to_string(), reader.read_short_pascal_string()?);
        if let Some((_, frac)) = pin_fracs.iter().find(|(id, _)| *id == pin_index) {
            result.insert("LOCATION.X_FRAC".to_string(), frac.x_frac.to_string());
            result.insert("LOCATION.Y_FRAC".to_string(), frac.y_frac.to_string());
            result.insert("PINLENGTH_FRAC".to_string(), frac.len_frac.to_string());
        }
        let part_seq = reader.read_short_pascal_string()?;
        let parts: Vec<&str> = part_seq.split('|').collect();
        if parts.len() == 3 {
            result.insert("PART".to_string(), parts[0].to_string());
            result.insert("SEQ".to_string(), parts[2].to_string());
        }
        Ok(result)
    }

    fn parse_lib_file(&mut self, file: &AltiumCompoundFile) -> Result<CaseInsensitiveMap, IoError> {
        let mut ret = CaseInsensitiveMap::default();
        let font_sizes = self.parse_lib_header(file)?;
        let syms = file.get_lib_symbols(None)?;
        let max_error = DrawingSettings::default().max_error;

        for (name, entry) in &syms {
            let pin_fracs = match &entry.pins_frac {
                Some(stream) => Self::read_pin_fracs(file, stream)?,
                None => Vec::new(),
            };

            let Some(symbol_stream) = &entry.symbol else { return Err(io_error("LibSymbol does not contain any data")) };
            let mut reader = AltiumBinaryParser::from_stream(file, symbol_stream)?;
            if reader.get_remaining_bytes() == 0 {
                return Err(io_error("LibSymbol does not contain any data"));
            }

            let mut symbols = {
                let properties = reader.read_properties();
                if read_int(&properties, "RECORD", 0) != record::COMPONENT {
                    return Err(io_error("LibSymbol does not start with COMPONENT record"));
                }
                check_counts(&properties)?;
                self.parse_lib_component(&properties)
            };

            let mut pin_index = 0;
            while reader.get_remaining_bytes() > 0 {
                let mut failure = None;
                let properties = reader.read_properties_with(|binary| match Self::binary_pin_properties(binary, &pin_fracs, pin_index) {
                    Ok(properties) => properties,
                    Err(error) => {
                        failure = Some(error);
                        Props::new()
                    }
                });
                if let Some(error) = failure {
                    return Err(error);
                }
                if properties.is_empty() {
                    continue;
                }
                check_counts(&properties)?;
                let record_id = read_record(&properties);
                if symbols.is_empty() && DRAWN.contains(&record_id) && self.should_put_item_on_sheet(AschOwner::new(&properties).ownerindex) {
                    return Err(IoError::new(format!("The component {name} has no display mode, but it has graphics")));
                }
                match record_id {
                    record::PIN => {
                        self.parse_pin(&properties, &mut symbols);
                        pin_index += 1;
                    }
                    record::LABEL => self.parse_label(&properties, &mut symbols, &font_sizes),
                    record::BEZIER => self.parse_bezier(&properties, &mut symbols),
                    record::POLYLINE => self.parse_polyline(&properties, &mut symbols),
                    record::POLYGON => self.parse_polygon(&properties, &mut symbols),
                    record::ELLIPSE => self.parse_ellipse(&properties, &mut symbols),
                    record::PIECHART => self.parse_pie_chart(&properties, &mut symbols),
                    record::ROUND_RECTANGLE => self.parse_round_rectangle(&properties, &mut symbols),
                    record::ELLIPTICAL_ARC => self.parse_elliptical_arc(&properties, &mut symbols),
                    record::ARC => self.parse_arc(&properties, &mut symbols),
                    record::LINE => self.parse_line(&properties, &mut symbols),
                    record::RECTANGLE => self.parse_rectangle(&properties, &mut symbols),
                    record::DESIGNATOR => self.parse_lib_designator(&properties, &mut symbols, &font_sizes),
                    record::PARAMETER => self.parse_lib_parameter(&properties, &mut symbols, &font_sizes),
                    record::TEXT_FRAME => self.parse_text_frame(&properties, &mut symbols, &font_sizes),
                    record::IMPLEMENTATION => self.parse_implementation(&properties, &mut symbols),
                    record::IMPL_PARAMS
                    | record::MAP_DEFINER
                    | record::MAP_DEFINER_LIST
                    | record::IEEE_SYMBOL
                    | record::IMAGE
                    | record::IMPLEMENTATION_LIST => {}
                    _ => {
                        let first = symbols.first().map(|symbol| symbol.name.clone()).unwrap_or_default();
                        self.message(
                            format!("Unknown or unexpected record id {record_id} found in {first}."),
                            super::sch_loader::Sev::Error,
                        );
                    }
                }
            }

            if reader.has_parsing_error() {
                return Err(io_error("stream was not parsed correctly!"));
            }
            if reader.get_remaining_bytes() != 0 {
                return Err(io_error("stream is not fully parsed"));
            }

            let count = symbols.len();
            for (index, mut symbol) in symbols.into_iter().enumerate() {
                fixup_draw_items(&mut symbol, max_error);
                fixup_symbol_pin_name_numbers(&mut symbol);
                let value = symbol.field_mut(FieldId::Value).expect("a library symbol has a value field");
                if value.text.text.is_empty() {
                    value.set_text(name);
                }
                let cache_name = if count == 1 { name.clone() } else { format!("{name} (Altium Display {})", index + 1) };
                symbol.name = cache_name.clone();
                symbol.lib_id.item_name = cache_name.clone();
                ret.set(cache_name, symbol);
            }
        }
        Ok(ret)
    }

    pub fn ensure_loaded_library(&mut self, library_path: &Path) -> Result<CaseInsensitiveMap, IoError> {
        self.lib_name = library_path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let extension = library_path.extension().map(|ext| ext.to_string_lossy().to_lowercase()).unwrap_or_default();

        let mut compound_files: Vec<AltiumCompoundFile> = Vec::new();
        if extension == "schlib" {
            self.is_int_lib = false;
            compound_files.push(AltiumCompoundFile::open(library_path)?);
        } else if extension == "intlib" {
            self.is_int_lib = true;
            let int_file = AltiumCompoundFile::open(library_path)?;
            for entry in int_file.enum_dir("SchLib")?.values() {
                if let Some(decoded) = int_file.decode_int_lib_stream(entry)? {
                    compound_files.push(decoded);
                }
            }
        }

        let mut cache = CaseInsensitiveMap::default();
        for file in &compound_files {
            for (key, symbol) in self.parse_lib_file(file)?.entries {
                cache.insert(key, symbol);
            }
        }
        Ok(cache)
    }
}

pub fn enumerate_symbol_lib(library_path: &Path, log: &mut WxLog) -> Result<Vec<LibSymbol>, IoError> {
    let mut loader = SchLoader::new(log);
    loader.ensure_loaded_library(library_path).map(CaseInsensitiveMap::into_symbols)
}
