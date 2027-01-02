// Port of KiCad 10.0.8 eeschema/sch_io/altium/sch_io_altium.cpp and sch_io_altium.h: the state of SCH_IO_ALTIUM, the
// owner lookups that every record handler shares, and ParseRecord.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use crate::io_error::IoError;
use crate::drawing_sheet::TitleBlock;
use crate::geom::V2;
use crate::import::common::wx_log::WxLog;
use crate::kiid::Kiid;
use crate::pcb::export::Severity;
use crate::sch::bounding_box::DrawingSettings;
use crate::sch::common::KiidPath;
use crate::sch::hierarchy::LoadedScreen;
use crate::sch::lib_symbol::LibSymbol;
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;

use super::parser_sch::{
    read_record, record, AschNoErc, AschOwner, AschPort, AschSheet, AschStorageFile, AschSymbol, AschTemplate, ALTIUM_COMPONENT_NONE,
};
use super::props_utils::Props;
use super::sch_helpers::get_relative_position;

pub type Result<T> = std::result::Result<T, IoError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sev {
    Error,
    Warning,
    Info,
    Debug,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemRef {
    pub screen: usize,
    pub item: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct SheetFrame {
    pub screen: usize,
    pub uuid: Kiid,
    pub item: Option<ItemRef>,
}

#[derive(Debug, Clone, Default)]
pub struct HarnessPort {
    pub location: V2,
    pub entry_location: V2,
    pub harness_connector_side: i32,
    pub primary_connection_position: i32,
    pub name: String,
}

#[derive(Debug, Clone, Default)]
pub struct Harness {
    pub name: String,
    pub location: V2,
    pub size: V2,
    pub ports: Vec<HarnessPort>,
    pub entry: HarnessPort,
}

#[derive(Debug, Clone, Copy)]
pub struct LibTarget {
    pub slot: Slot,
    pub owner: Option<i32>,
}

#[derive(Debug, Clone, Copy)]
pub enum Slot {
    Listed(usize),
    Component(i32),
}

pub struct SchLoader<'a> {
    pub log: &'a mut WxLog,
    pub root_file_path: Option<PathBuf>,
    pub project_dir: PathBuf,
    pub project_name: String,
    pub lib_name: String,
    pub is_int_lib: bool,
    pub screens: Vec<LoadedScreen>,
    pub loaded_sheets: HashMap<PathBuf, usize>,
    pub sheet_targets: HashMap<Kiid, usize>,
    pub sheet_path: Vec<SheetFrame>,
    pub sheet_offset: V2,
    pub altium_sheet: Option<AschSheet>,
    pub symbols: BTreeMap<i32, ItemRef>,
    pub sheets: BTreeMap<i32, ItemRef>,
    pub lib_symbols: BTreeMap<i32, LibSymbol>,
    pub power_symbols: BTreeMap<String, LibSymbol>,
    pub storage: Vec<AschStorageFile>,
    pub components: BTreeMap<i32, AschSymbol>,
    pub templates: BTreeMap<i32, AschTemplate>,
    pub implementation_list: BTreeMap<i32, i32>,
    pub ports_current_sheet: Vec<AschPort>,
    pub harness_ports_current_sheet: Vec<AschPort>,
    pub harnesses: BTreeMap<i32, Harness>,
    pub harness_owner_index_offset: i32,
    pub harness_entry_parent: i32,
    pub symbol_to_uid: HashMap<Kiid, String>,
    pub error_messages: Vec<(String, Sev)>,
    pub title_block: Option<TitleBlock>,
    pub text_vars: BTreeMap<String, String>,
    pub settings: DrawingSettings,
    pub symbol_parts: HashMap<Kiid, LibSymbol>,
}

impl<'a> SchLoader<'a> {
    pub fn new(log: &'a mut WxLog) -> SchLoader<'a> {
        SchLoader {
            log,
            root_file_path: None,
            project_dir: PathBuf::new(),
            project_name: String::new(),
            lib_name: String::new(),
            is_int_lib: false,
            screens: Vec::new(),
            loaded_sheets: HashMap::new(),
            sheet_targets: HashMap::new(),
            sheet_path: Vec::new(),
            sheet_offset: V2::ZERO,
            altium_sheet: None,
            symbols: BTreeMap::new(),
            sheets: BTreeMap::new(),
            lib_symbols: BTreeMap::new(),
            power_symbols: BTreeMap::new(),
            storage: Vec::new(),
            components: BTreeMap::new(),
            templates: BTreeMap::new(),
            implementation_list: BTreeMap::new(),
            ports_current_sheet: Vec::new(),
            harness_ports_current_sheet: Vec::new(),
            harnesses: BTreeMap::new(),
            harness_owner_index_offset: 0,
            harness_entry_parent: 0,
            symbol_to_uid: HashMap::new(),
            error_messages: Vec::new(),
            title_block: None,
            text_vars: BTreeMap::new(),
            settings: DrawingSettings::default(),
            symbol_parts: HashMap::new(),
        }
    }

    pub fn message(&mut self, text: impl Into<String>, severity: Sev) {
        let text = text.into();
        if !self.error_messages.iter().any(|(existing, _)| *existing == text) {
            self.error_messages.push((text, severity));
        }
    }

    pub fn flush_messages(&mut self) {
        for (text, severity) in std::mem::take(&mut self.error_messages) {
            match severity {
                Sev::Error => self.log.report(&text, Severity::Error),
                Sev::Warning => self.log.report(&text, Severity::Warning),
                Sev::Info => self.log.report(&text, Severity::Info),
                Sev::Debug => {}
            }
        }
    }

    pub fn current_frame(&self) -> SheetFrame {
        *self.sheet_path.last().expect("a sheet is being loaded")
    }

    pub fn current_screen(&self) -> usize {
        self.current_frame().screen
    }

    pub fn sheet_path_kiids(&self) -> KiidPath {
        KiidPath(self.sheet_path.iter().map(|frame| frame.uuid).filter(|uuid| *uuid != Kiid::NIL).collect())
    }

    pub fn current_sheet_name(&self) -> String {
        match self.current_frame().item {
            Some(item) => match &self.screens[item.screen].screen.items[item.item] {
                SchItem::Sheet(sheet) => sheet.name().to_string(),
                _ => unreachable!("a sheet frame names a sheet item"),
            },
            None => String::new(),
        }
    }

    pub fn append(&mut self, item: SchItem) -> usize {
        let screen = self.current_screen();
        let items = &mut self.screens[screen].screen.items;
        items.push(item);
        items.len() - 1
    }

    pub fn symbol_mut(&mut self, owner: i32) -> &mut Symbol {
        let item = self.symbols[&owner];
        match &mut self.screens[item.screen].screen.items[item.item] {
            SchItem::Symbol(symbol) => symbol,
            _ => unreachable!("m_symbols names a symbol item"),
        }
    }

    pub fn symbol_ref(&self, owner: i32) -> &Symbol {
        let item = self.symbols[&owner];
        match &self.screens[item.screen].screen.items[item.item] {
            SchItem::Symbol(symbol) => symbol,
            _ => unreachable!("m_symbols names a symbol item"),
        }
    }

    pub fn relative_position(&self, position: V2, owner: i32) -> V2 {
        let symbol = self.symbol_ref(owner);
        get_relative_position(position, symbol.position, &symbol.transform)
    }

    pub fn should_put_item_on_sheet(&self, ownerindex: i32) -> bool {
        ownerindex == ALTIUM_COMPONENT_NONE || self.templates.contains_key(&ownerindex)
    }

    pub fn is_component_part_visible(&self, owner: &AschOwner) -> bool {
        if let Some(component) = self.components.get(&owner.ownerindex) {
            return component.displaymode == owner.ownerpartdisplaymode;
        }
        self.templates.contains_key(&owner.ownerindex)
    }

    pub fn resolve_lib_target(&mut self, symbols: &[LibSymbol], owner: &AschOwner, what: &str) -> Option<LibTarget> {
        let listed = usize::try_from(owner.ownerpartdisplaymode).ok().filter(|&mode| mode < symbols.len());
        if let Some(mode) = listed {
            return Some(LibTarget { slot: Slot::Listed(mode), owner: None });
        }
        if !self.lib_symbols.contains_key(&owner.ownerindex) {
            self.message(format!("{what}'s owner ({}) not found.", owner.ownerindex), Sev::Debug);
            return None;
        }
        Some(LibTarget { slot: Slot::Component(owner.ownerindex), owner: Some(owner.ownerindex) })
    }

    pub fn lib_mut<'s>(&'s mut self, symbols: &'s mut [LibSymbol], target: &LibTarget) -> &'s mut LibSymbol {
        match target.slot {
            Slot::Listed(mode) => &mut symbols[mode],
            Slot::Component(owner) => self.lib_symbols.get_mut(&owner).expect("the owner was found"),
        }
    }

    pub fn lib_position(&self, target: &LibTarget, position: V2) -> V2 {
        match target.owner {
            Some(owner) => self.relative_position(position + self.sheet_offset, owner),
            None => position,
        }
    }

    pub fn parse_record(&mut self, index: i32, props: &Props, section: &str) -> Result<()> {
        let record_id = read_record(props);
        let mut no_symbols: Vec<LibSymbol> = Vec::new();
        match record_id {
            record::HEADER => return Err(IoError::new("Header already parsed")),
            record::COMPONENT => self.parse_component(index, props),
            record::PIN => self.parse_pin(props, &mut no_symbols),
            record::IEEE_SYMBOL => self.message("Record 'IEEE_SYMBOL' not handled.", Sev::Info),
            record::LABEL => self.parse_label(props, &mut no_symbols, &[]),
            record::BEZIER => self.parse_bezier(props, &mut no_symbols),
            record::POLYLINE => self.parse_polyline(props, &mut no_symbols),
            record::POLYGON => self.parse_polygon(props, &mut no_symbols),
            record::ELLIPSE => self.parse_ellipse(props, &mut no_symbols),
            record::PIECHART => self.parse_pie_chart(props, &mut no_symbols),
            record::ROUND_RECTANGLE => self.parse_round_rectangle(props, &mut no_symbols),
            record::ELLIPTICAL_ARC => self.parse_elliptical_arc(props, &mut no_symbols),
            record::ARC => self.parse_arc(props, &mut no_symbols),
            record::LINE => self.parse_line(props, &mut no_symbols),
            record::RECTANGLE => self.parse_rectangle(props, &mut no_symbols),
            record::SHEET_SYMBOL => self.parse_sheet_symbol(index, props),
            record::SHEET_ENTRY => self.parse_sheet_entry(props),
            record::POWER_PORT => self.parse_power_port(props),
            record::PORT => self.ports_current_sheet.push(AschPort::new(props)),
            record::NO_ERC => self.parse_no_erc(&AschNoErc::new(props)),
            record::NET_LABEL => self.parse_net_label(props),
            record::BUS => self.parse_bus(props),
            record::WIRE => self.parse_wire(props),
            record::TEXT_FRAME => self.parse_text_frame(props, &mut no_symbols, &[]),
            record::JUNCTION => self.parse_junction(props),
            record::IMAGE => self.parse_image(props),
            record::SHEET => self.parse_sheet(props),
            record::SHEET_NAME => self.parse_sheet_name(props),
            record::FILE_NAME => self.parse_file_name(props),
            record::DESIGNATOR => self.parse_designator(props),
            record::BUS_ENTRY => self.parse_bus_entry(props),
            record::TEMPLATE => self.parse_template(index, props),
            record::PARAMETER => self.parse_parameter(props),
            record::PARAMETER_SET => self.message("Parameter Set not currently supported.", Sev::Error),
            record::IMPLEMENTATION_LIST => {
                let owner = AschOwner::new(props);
                self.implementation_list.entry(index).or_insert(owner.ownerindex);
            }
            record::IMPLEMENTATION => self.parse_implementation(props, &mut no_symbols),
            record::MAP_DEFINER_LIST | record::MAP_DEFINER | record::IMPL_PARAMS => {}
            record::NOTE => self.parse_note(props),
            record::COMPILE_MASK => self.message("Compile mask not currently supported.", Sev::Error),
            record::HYPERLINK => {}
            record::HARNESS_CONNECTOR => self.parse_harness_connector(index, props),
            record::HARNESS_ENTRY => self.parse_harness_entry(props),
            record::HARNESS_TYPE => self.parse_harness_type(props),
            record::SIGNAL_HARNESS => self.parse_signal_harness(props),
            record::BLANKET => self.message("Blanket not currently supported.", Sev::Error),
            _ => self.message(format!("Unknown or unexpected record id {record_id} found in {section}."), Sev::Error),
        }
        self.harness_owner_index_offset = index;
        Ok(())
    }
}
