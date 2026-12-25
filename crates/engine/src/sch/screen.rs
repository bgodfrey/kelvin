// Port of KiCad 10.0.8 eeschema/sch_screen.cpp (persisted state).

use std::collections::BTreeMap;

use crate::drawing_sheet::{PageInfo, PageSizeType, TitleBlock};
use crate::kiid::Kiid;

use super::common::KiidPath;
use crate::pcb::embedded::EmbeddedFiles;
use super::items::{Bitmap, BusAlias, BusEntry, Group, Junction, Line, NoConnect, RuleArea, Table};
use super::label::{Label, LabelKind};
use super::lib_symbol::LibSymbol;
use super::shape::Shape;
use super::sheet::Sheet;
use super::symbol::Symbol;
use super::text::{Text, TextBox};

#[derive(Debug, Clone, PartialEq)]
pub enum SchItem {
    Symbol(Symbol),
    Bitmap(Bitmap),
    Sheet(Sheet),
    Junction(Junction),
    NoConnect(NoConnect),
    BusEntry(BusEntry),
    Line(Line),
    Shape(Shape),
    RuleArea(RuleArea),
    Text(Text),
    Label(Label),
    TextBox(TextBox),
    Table(Table),
    Group(Group),
}

impl SchItem {
    pub(super) fn has_child(&self, uuid: Kiid) -> bool {
        match self {
            SchItem::Symbol(symbol) => symbol.pins.iter().any(|pin| pin.uuid == uuid),
            SchItem::Sheet(sheet) => sheet.pins.iter().any(|pin| pin.uuid == uuid),
            SchItem::Table(table) => table.cells.iter().any(|cell| cell.uuid == uuid),
            _ => false,
        }
    }

    pub fn uuid(&self) -> Kiid {
        match self {
            SchItem::Symbol(item) => item.uuid,
            SchItem::Bitmap(item) => item.uuid,
            SchItem::Sheet(item) => item.uuid,
            SchItem::Junction(item) => item.uuid,
            SchItem::NoConnect(item) => item.uuid,
            SchItem::BusEntry(item) => item.uuid,
            SchItem::Line(item) => item.uuid,
            SchItem::Shape(item) => item.uuid,
            SchItem::RuleArea(item) => item.polyline.uuid,
            SchItem::Text(item) => item.uuid,
            SchItem::Label(item) => item.uuid,
            SchItem::TextBox(item) => item.uuid,
            SchItem::Table(item) => item.uuid,
            SchItem::Group(item) => item.uuid,
        }
    }

    pub fn type_rank(&self) -> u8 {
        match self {
            SchItem::Shape(_) => 0,
            SchItem::Text(_) => 2,
            SchItem::TextBox(_) => 3,
            SchItem::Junction(_) => 6,
            SchItem::NoConnect(_) => 7,
            SchItem::BusEntry(_) => 8,
            SchItem::Line(_) => 10,
            SchItem::Bitmap(_) => 11,
            SchItem::Table(_) => 12,
            SchItem::Label(label) => match label.kind {
                LabelKind::Local => 14,
                LabelKind::Global => 15,
                LabelKind::Hierarchical => 16,
                LabelKind::Directive => 18,
            },
            SchItem::RuleArea(_) => 17,
            SchItem::Symbol(_) => 19,
            SchItem::Group(_) => 20,
            SchItem::Sheet(_) => 22,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub version: i32,
    pub generator_version: String,
    pub uuid: Kiid,
    pub page: PageInfo,
    pub title_block: TitleBlock,
    pub lib_symbols: BTreeMap<String, LibSymbol>,
    pub items: Vec<SchItem>,
    pub bus_aliases: Vec<BusAlias>,
    pub root_page: Option<String>,
    pub legacy_sheet_instances: Vec<(KiidPath, String)>,
    pub legacy_symbol_instances: Vec<LegacySymbolInstance>,
    pub embedded_fonts: Option<bool>,
    pub embedded_files: EmbeddedFiles,
    pub load_error: Option<LoadFailure>,
    pub removed_sheets: Vec<(usize, SchItem)>,
    pub kicad11: Option<std::sync::Arc<crate::kicad11::Origin>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoadFailure {
    pub file: std::path::PathBuf,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LegacySymbolInstance {
    pub path: KiidPath,
    pub reference: String,
    pub unit: i32,
    pub value: String,
    pub footprint: String,
}

impl Screen {
    pub fn new() -> Screen {
        Screen {
            version: 0,
            generator_version: String::new(),
            uuid: Kiid::random(),
            page: PageInfo::with_user_size(PageSizeType::A4),
            title_block: TitleBlock::default(),
            lib_symbols: BTreeMap::new(),
            items: Vec::new(),
            bus_aliases: Vec::new(),
            root_page: None,
            legacy_sheet_instances: Vec::new(),
            legacy_symbol_instances: Vec::new(),
            embedded_fonts: None,
            embedded_files: EmbeddedFiles::default(),
            load_error: None,
            removed_sheets: Vec::new(),
            kicad11: None,
        }
    }

    pub fn sheets(&self) -> impl Iterator<Item = &Sheet> {
        self.items.iter().filter_map(|item| match item {
            SchItem::Sheet(sheet) => Some(sheet),
            _ => None,
        })
    }
}

impl Default for Screen {
    fn default() -> Screen {
        Screen::new()
    }
}
