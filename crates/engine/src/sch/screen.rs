// Port of KiCad 10.0.8 eeschema/sch_screen.cpp (persisted state), common/page_info.cpp and common/title_block.cpp.

use std::collections::BTreeMap;

use crate::kiid::Kiid;

use super::common::KiidPath;
use super::embedded::EmbeddedFiles;
use super::items::{Bitmap, BusAlias, BusEntry, Group, Junction, Line, NoConnect, RuleArea, Table};
use super::label::{Label, LabelKind};
use super::lib_symbol::LibSymbol;
use super::shape::Shape;
use super::sheet::Sheet;
use super::symbol::Symbol;
use super::text::{Text, TextBox};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageType {
    A5,
    A4,
    A3,
    A2,
    A1,
    A0,
    A,
    B,
    C,
    D,
    E,
    Gerber,
    UsLetter,
    UsLegal,
    UsLedger,
    User,
}

const PAGE_TYPE_NAMES: [(PageType, &str); 16] = [
    (PageType::A5, "A5"),
    (PageType::A4, "A4"),
    (PageType::A3, "A3"),
    (PageType::A2, "A2"),
    (PageType::A1, "A1"),
    (PageType::A0, "A0"),
    (PageType::A, "A"),
    (PageType::B, "B"),
    (PageType::C, "C"),
    (PageType::D, "D"),
    (PageType::E, "E"),
    (PageType::Gerber, "GERBER"),
    (PageType::UsLetter, "USLetter"),
    (PageType::UsLegal, "USLegal"),
    (PageType::UsLedger, "USLedger"),
    (PageType::User, "User"),
];

impl PageType {
    pub fn parse(name: &str) -> Option<PageType> {
        PAGE_TYPE_NAMES.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)).map(|(t, _)| *t)
    }

    pub fn name(self) -> &'static str {
        PAGE_TYPE_NAMES.iter().find(|(t, _)| *t == self).map(|(_, n)| *n).expect("every page type has a name")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageInfo {
    pub kind: PageType,
    pub width_mils: f64,
    pub height_mils: f64,
    pub portrait: bool,
}

impl PageInfo {
    pub fn new(kind: PageType) -> PageInfo {
        PageInfo { kind, width_mils: 17000.0, height_mils: 11000.0, portrait: false }
    }

    pub fn set_portrait(&mut self, portrait: bool) {
        if self.portrait != portrait {
            std::mem::swap(&mut self.width_mils, &mut self.height_mils);
            self.portrait = portrait;
        }
    }

    pub fn set_user_size_mm(&mut self, width: f64, height: f64) {
        self.width_mils = width * 1000.0 / 25.4;
        self.height_mils = height * 1000.0 / 25.4;
        self.portrait = self.height_mils > self.width_mils;
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TitleBlock {
    pub title: String,
    pub date: String,
    pub revision: String,
    pub company: String,
    pub comments: [String; 9],
}

impl TitleBlock {
    pub fn is_empty(&self) -> bool {
        self.title.is_empty()
            && self.date.is_empty()
            && self.revision.is_empty()
            && self.company.is_empty()
            && self.comments.iter().all(String::is_empty)
    }
}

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
            page: PageInfo::new(PageType::A4),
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
