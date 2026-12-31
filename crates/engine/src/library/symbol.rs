// Port of KiCad 10.0.8 eeschema/lib_symbol.cpp (Flatten and the accessors that a library chooser reads) over the library files of eeschema/sch_io.

use serde::Serialize;

use crate::io_error::IoError;
use crate::database::sch_io_database::SchIoDatabase;
use crate::import::common::eeschema_jobs_handler::{SYMBOL_LIBRARY_PLUGINS, SymbolLibraryPlugin};
use crate::import::common::wx_log::WxLog;
use crate::http_lib::sch_io_http_lib::SchIoHttpLib;
use crate::sch::common::LibId;
use crate::sch::{pin_shape_token, pin_type_token};
use crate::sch::connectivity::items::expand_stacked_pin_notation;
use crate::sch::erc::mismatch::flatten;
use crate::sch::field::FieldId;
use crate::sch::legacy_lib::LegacyLibCache;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PowerKind, SymbolLib, str_num_cmp_ignore_case};
use crate::sch::parse_symbol_lib;

use super::pattern::SearchTerm;
use super::tables::LibraryRow;
use super::{FileStamp, LibraryError};

#[derive(Debug)]
pub struct SymbolLibrary {
    pub nickname: String,
    pub stamp: FileStamp,
    pub lib: SymbolLib,
    pub infos: Vec<SymbolInfo>,
    pub terms: Vec<Vec<SearchTerm>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SymbolInfo {
    pub name: String,
    pub description: String,
    pub keywords: String,
    pub footprint_filters: Vec<String>,
    pub derived_from: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sub_library: String,
    pub power: bool,
    pub units: i32,
    pub body_styles: i32,
    pub pins: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldInfo {
    pub name: String,
    pub value: String,
    pub visible: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PinInfo {
    pub unit: i32,
    pub body_style: i32,
    pub number: String,
    pub name: String,
    #[serde(rename = "type")]
    pub electrical_type: &'static str,
    pub shape: &'static str,
    pub visible: bool,
    pub alternates: Vec<String>,
    pub side: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SymbolDetail {
    #[serde(flatten)]
    pub info: SymbolInfo,
    pub lib_id: String,
    pub datasheet: String,
    pub reference: String,
    pub value: String,
    pub default_footprint: String,
    pub fields: Vec<FieldInfo>,
    pub unit_names: Vec<UnitName>,
    pub body_style_names: Vec<String>,
    pub units_locked: bool,
    pub exclude_from_bom: bool,
    pub exclude_from_board: bool,
    pub exclude_from_sim: bool,
    pub pin_list: Vec<PinInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnitName {
    pub unit: i32,
    pub name: String,
}

impl SymbolLibrary {
    pub fn load(row: &LibraryRow, loader: &dyn Fn(&LibId) -> Option<LibSymbol>) -> Result<SymbolLibrary, LibraryError> {
        let path = &row.path;
        let stamp = FileStamp::of(path).ok_or_else(|| LibraryError::Missing(path.clone()))?;
        let read_error = |error: IoError| LibraryError::Read { path: path.clone(), message: error.into() };
        let lib = match row.library_type.as_str() {
            "KiCad" => {
                let text = std::fs::read_to_string(path).map_err(|error| read_error(error.into()))?;
                parse_symbol_lib(&text).map_err(|error| read_error(error.into()))?
            }
            "Legacy" => LegacyLibCache::load(path).map_err(|error| read_error(error.to_string().into()))?.symbol_lib(),
            "Database" => {
                let symbols = SchIoDatabase::of_table(row.scope).enumerate_symbol_lib(&path.to_string_lossy(), false, loader).map_err(read_error)?;
                live_library(symbols.iter().map(|symbol| symbol.as_ref().clone()).collect())
            }
            "HTTP" => {
                let symbols = SchIoHttpLib::new().enumerate_symbol_lib(&path.to_string_lossy(), false, loader).map_err(read_error)?;
                live_library(symbols.iter().map(|symbol| symbol.as_ref().clone()).collect())
            }
            other => {
                let plugin = symbol_plugin(other).ok_or_else(|| LibraryError::UnsupportedType { nickname: row.nickname.clone(), library_type: other.to_string() })?;
                let symbols = (plugin.enumerate_symbol_lib)(path, &mut WxLog::default()).map_err(read_error)?;
                live_library(symbols)
            }
        };
        Ok(SymbolLibrary::of(&row.nickname, stamp, lib))
    }

    pub fn of(nickname: &str, stamp: FileStamp, lib: SymbolLib) -> SymbolLibrary {
        let mut entries: Vec<(SymbolInfo, Vec<SearchTerm>)> = lib
            .symbols
            .iter()
            .map(|symbol| (SymbolInfo::new(&lib, symbol), search_terms(nickname, &lib, symbol)))
            .collect();
        entries.sort_by(|a, b| str_num_cmp_ignore_case(&a.0.name, &b.0.name));
        let (infos, terms) = entries.into_iter().unzip();
        SymbolLibrary { nickname: nickname.to_string(), stamp, lib, infos, terms }
    }

    pub fn symbol(&self, name: &str) -> Result<&LibSymbol, LibraryError> {
        self.lib.symbol(name).ok_or_else(|| LibraryError::NoSuchItem { library: self.nickname.clone(), name: name.to_string() })
    }

    pub fn flattened(&self, name: &str) -> Result<LibSymbol, LibraryError> {
        let mut flat = flatten(&self.lib, self.symbol(name)?);
        flat.lib_id.lib_nickname = self.nickname.clone();
        Ok(flat)
    }

    pub fn detail(&self, name: &str) -> Result<SymbolDetail, LibraryError> {
        let symbol = self.symbol(name)?;
        let flat = self.flattened(name)?;
        let text = |id: FieldId| flat.field(id).map(|field| field.text.text.clone()).unwrap_or_default();
        let fields = flat
            .ordered_fields()
            .into_iter()
            .map(|field| FieldInfo { name: field.display_name().into_owned(), value: field.text.text.clone(), visible: field.text.visible })
            .collect();
        let mut pin_list: Vec<PinInfo> = flat
            .items
            .iter()
            .filter_map(|item| match item {
                LibItem::Pin(pin) => Some(pin_info(pin)),
                _ => None,
            })
            .collect();
        pin_list.sort_by(|a, b| (a.unit, a.body_style).cmp(&(b.unit, b.body_style)).then_with(|| crate::sch::lib_symbol::str_num_cmp(&a.number, &b.number)));
        Ok(SymbolDetail {
            info: SymbolInfo::new(&self.lib, symbol),
            lib_id: format!("{}:{}", self.nickname, name),
            datasheet: text(FieldId::Datasheet),
            reference: text(FieldId::Reference),
            value: text(FieldId::Value),
            default_footprint: text(FieldId::Footprint),
            fields,
            unit_names: flat.unit_display_names.iter().map(|(unit, name)| UnitName { unit: *unit, name: name.clone() }).collect(),
            body_style_names: flat.body_style_names.clone(),
            units_locked: flat.units_locked,
            exclude_from_bom: flat.excluded_from_bom,
            exclude_from_board: flat.excluded_from_board,
            exclude_from_sim: flat.excluded_from_sim,
            pin_list,
        })
    }
}

impl SymbolInfo {
    pub fn new(lib: &SymbolLib, symbol: &LibSymbol) -> SymbolInfo {
        let flat = flatten(lib, symbol);
        SymbolInfo {
            name: symbol.name.clone(),
            description: shown_description(lib, symbol),
            keywords: symbol.keywords.clone(),
            footprint_filters: symbol.fp_filters.clone(),
            derived_from: symbol.is_derived.then(|| symbol.parent_name.clone()),
            sub_library: symbol.sub_library_name.clone(),
            power: flat.power != PowerKind::Normal,
            units: flat.unit_count,
            body_styles: flat.body_style_count(),
            pins: pin_count(&flat),
        }
    }
}

fn symbol_plugin(library_type: &str) -> Option<&'static SymbolLibraryPlugin> {
    let name = match library_type {
        "Altium" => "Altium Designer",
        "CADSTAR Schematic Archive" => crate::import::cadstar::sch_io::FORMAT_NAME,
        "EAGLE" => "Eagle",
        "EasyEDA (JLCEDA) Std" => "EasyEDA / JLCEDA Std",
        "EasyEDA (JLCEDA) Pro" => "EasyEDA / JLCEDA Pro",
        "PADS Logic" => crate::import::pads::sch_io::FORMAT_NAME,
        _ => return None,
    };
    SYMBOL_LIBRARY_PLUGINS.iter().find(|plugin| plugin.name == name)
}

fn live_library(symbols: Vec<LibSymbol>) -> SymbolLib {
    SymbolLib { version: crate::backplane::symbol_lib_file_version(), generator_version: crate::backplane::generator_version().to_string(), symbols, kicad11: None }
}

fn field_text(symbol: &LibSymbol, id: FieldId) -> String {
    symbol.field(id).map(|field| field.text.text.clone()).unwrap_or_default()
}

fn shown_description(lib: &SymbolLib, symbol: &LibSymbol) -> String {
    let own = field_text(symbol, FieldId::Description);
    if own.is_empty() && symbol.is_derived { field_text(lib.root(symbol), FieldId::Description) } else { own }
}

fn pin_count(flat: &LibSymbol) -> usize {
    flat.items
        .iter()
        .filter_map(|item| match item {
            LibItem::Pin(pin) if pin.body_style <= 1 => {
                let (numbers, valid) = expand_stacked_pin_notation(&pin.number);
                Some(if valid { numbers.len() } else { 1 })
            }
            _ => None,
        })
        .sum()
}

fn search_terms(nickname: &str, lib: &SymbolLib, symbol: &LibSymbol) -> Vec<SearchTerm> {
    let mut terms = vec![
        SearchTerm::new(nickname, 4, false),
        SearchTerm::new(&symbol.name, 8, true),
        SearchTerm::new(&format!("{nickname}:{}", symbol.name), 16, true),
    ];
    terms.extend(symbol.keywords.split_whitespace().map(|word| SearchTerm::new(word, 4, false)));
    terms.push(SearchTerm::new(&symbol.keywords, 1, false));
    terms.push(SearchTerm::new(&shown_description(lib, symbol), 1, false));
    let footprint = field_text(symbol, FieldId::Footprint);
    if !footprint.is_empty() {
        terms.push(SearchTerm::new(&footprint, 1, false));
    }
    terms.push(SearchTerm::new(&field_text(symbol, FieldId::Description), 4, false));
    terms
}

fn pin_info(pin: &Pin) -> PinInfo {
    PinInfo {
        unit: pin.unit,
        body_style: pin.body_style,
        number: pin.number.clone(),
        name: pin.name.clone(),
        electrical_type: pin_type_token(pin.kind),
        shape: pin_shape_token(pin.shape),
        visible: pin.visible,
        alternates: pin.alternates.keys().cloned().collect(),
        side: crate::ax::pin_side(pin),
    }
}

