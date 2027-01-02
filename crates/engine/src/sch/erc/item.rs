// Port of KiCad 10.0.8 eeschema/erc/erc_item.cpp, the ERCE_T codes of eeschema/erc/erc_settings.h, the ERC part of
// common/rc_item.cpp (SetItems, SetErrorMessage) and eeschema/sch_marker.cpp (SerializeToString).

use crate::geom::V2;
use crate::jobs::{RPT_SEVERITY_ERROR, RPT_SEVERITY_EXCLUSION, RPT_SEVERITY_WARNING};

pub const RPT_SEVERITY_IGNORE: i32 = 0x40;

macro_rules! erc_codes {
    ($($code:ident = $value:literal, $title:literal, $key:literal;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum ErcCode {
            $($code = $value,)*
        }

        impl ErcCode {
    pub const KICAD11: [ErcCode; 3] = [ErcCode::EmptyLabelName, ErcCode::EmptyPowerValue, ErcCode::WiredImplicitPower];

            pub const ALL: &'static [ErcCode] = &[$(ErcCode::$code,)*];

            pub fn title(self) -> &'static str {
                match self {
                    $(ErcCode::$code => $title,)*
                }
            }

            pub fn key(self) -> &'static str {
                match self {
                    $(ErcCode::$code => $key,)*
                }
            }
        }
    };
}

erc_codes! {
    DuplicateSheetName = 1, "Duplicate sheet names within a given sheet", "duplicate_sheet_names";
    EndpointOffGrid = 2, "Symbol pin or wire end off connection grid", "endpoint_off_grid";
    PinNotConnected = 3, "Pin not connected", "pin_not_connected";
    PinNotDriven = 4, "Input pin not driven by any Output pins", "pin_not_driven";
    PowerpinNotDriven = 5, "Input Power pin not driven by any Output Power pins", "power_pin_not_driven";
    HierachicalLabel = 6, "Mismatch between hierarchical labels and sheet pins", "hier_label_mismatch";
    NoconnectConnected = 7, "A pin with a \"no connection\" flag is connected", "no_connect_connected";
    NoconnectNotConnected = 8, "Unconnected \"no connection\" flag", "no_connect_dangling";
    LabelNotConnected = 9, "Label not connected", "label_dangling";
    SimilarLabels = 10, "Labels are similar (lower/upper case difference only)", "similar_labels";
    SimilarPower = 11, "Power pins are similar (lower/upper case difference only)", "similar_power";
    SimilarLabelAndPower = 12, "Power pin and label are similar (lower/upper case difference only)", "similar_label_and_power";
    SingleGlobalLabel = 13, "Global label only appears once in the schematic", "single_global_label";
    SameLocalGlobalLabel = 14, "Local and global labels have same name", "same_local_global_label";
    SameLocalGlobalPower = 15, "Local and global power symbols have same name", "same_local_global_power";
    DifferentUnitFp = 16, "Different footprint assigned in another unit of the symbol", "different_unit_footprint";
    MissingPowerInputPin = 17, "Symbol has power input pins that are not placed", "missing_power_pin";
    MissingInputPin = 18, "Symbol has input pins that are not placed", "missing_input_pin";
    MissingBidiPin = 19, "Symbol has bidirectional pins that are not placed", "missing_bidi_pin";
    MissingUnit = 20, "Symbol has units that are not placed", "missing_unit";
    DifferentUnitNet = 21, "Different net assigned to a shared pin in another unit of the symbol", "different_unit_net";
    BusAliasConflict = 22, "Conflict between bus alias definitions across schematic sheets", "bus_definition_conflict";
    DriverConflict = 23, "More than one name given to this bus or net", "multiple_net_names";
    BusEntryConflict = 24, "Net is graphically connected to a bus but not a bus member", "net_not_bus_member";
    BusToBusConflict = 25, "Buses are graphically connected but share no bus members", "bus_to_bus_conflict";
    BusToNetConflict = 26, "Invalid connection between bus and net items", "bus_to_net_conflict";
    GroundPinNotGround = 27, "Ground pin not connected to ground net", "ground_pin_not_ground";
    LabelSinglePin = 28, "Label connected to only one pin", "isolated_pin_label";
    UnresolvedVariable = 29, "Unresolved text variable", "unresolved_variable";
    UndefinedNetclass = 30, "Undefined netclass", "undefined_netclass";
    SimulationModel = 31, "SPICE model issue", "simulation_model_issue";
    WireDangling = 32, "Wires not connected to anything", "wire_dangling";
    LibSymbolIssues = 33, "Library symbol issue", "lib_symbol_issues";
    LibSymbolMismatch = 34, "Symbol doesn't match copy in library", "lib_symbol_mismatch";
    FootprintLinkIssues = 35, "Footprint link issue", "footprint_link_issues";
    FootprintFilters = 36, "Assigned footprint doesn't match footprint filters", "footprint_filter";
    Unannotated = 37, "Symbol is not annotated", "unannotated";
    ExtraUnits = 38, "Symbol has more units than are defined", "extra_units";
    DifferentUnitValue = 39, "Units of same symbol have different values", "unit_value_mismatch";
    DuplicateReference = 40, "Duplicate reference designators", "duplicate_reference";
    BusEntryNeeded = 41, "Bus Entry needed", "bus_entry_needed";
    FourWayJunction = 42, "Four connection points are joined together", "four_way_junction";
    LabelMultipleWires = 43, "Label connects more than one wire", "label_multiple_wires";
    UnconnectedWireEndpoint = 44, "Unconnected wire endpoint", "unconnected_wire_endpoint";
    StackedPinSyntax = 45, "Pin name resembles stacked pin", "stacked_pin_name";
    FieldNameWhitespace = 46, "Field name has leading or trailing whitespace", "field_name_whitespace";
    DuplicatePinError = 47, "Duplicate pins with different nets", "duplicate_pins";
    PinToPinWarning = 48, "Conflict problem between pins", "pin_to_pin";
    PinToPinError = 49, "Conflict problem between pins", "pin_to_pin";
    GenericWarning = 51, "Warning", "generic-warning";
    GenericError = 52, "Error", "generic-error";
    EmptyLabelName = 53, "Label has an empty name", "empty_label_name";
    EmptyPowerValue = 54, "Power symbol has an empty value", "empty_power_value";
    WiredImplicitPower = 55, "Wired hidden power input pin also connects globally by name", "wired_implicit_power";
}

impl ErcCode {
    pub const WITH_SEVERITIES: [ErcCode; 47] = [
        ErcCode::PinNotConnected,
        ErcCode::PinNotDriven,
        ErcCode::PowerpinNotDriven,
        ErcCode::NoconnectConnected,
        ErcCode::NoconnectNotConnected,
        ErcCode::LabelNotConnected,
        ErcCode::LabelSinglePin,
        ErcCode::SingleGlobalLabel,
        ErcCode::SameLocalGlobalLabel,
        ErcCode::SameLocalGlobalPower,
        ErcCode::WireDangling,
        ErcCode::BusEntryNeeded,
        ErcCode::EndpointOffGrid,
        ErcCode::FourWayJunction,
        ErcCode::LabelMultipleWires,
        ErcCode::UnconnectedWireEndpoint,
        ErcCode::DuplicateReference,
        ErcCode::PinToPinWarning,
        ErcCode::DifferentUnitValue,
        ErcCode::DifferentUnitFp,
        ErcCode::DifferentUnitNet,
        ErcCode::DuplicateSheetName,
        ErcCode::HierachicalLabel,
        ErcCode::DriverConflict,
        ErcCode::BusAliasConflict,
        ErcCode::BusToBusConflict,
        ErcCode::BusToNetConflict,
        ErcCode::BusEntryConflict,
        ErcCode::GroundPinNotGround,
        ErcCode::StackedPinSyntax,
        ErcCode::FieldNameWhitespace,
        ErcCode::Unannotated,
        ErcCode::UnresolvedVariable,
        ErcCode::UndefinedNetclass,
        ErcCode::SimulationModel,
        ErcCode::SimilarLabels,
        ErcCode::SimilarPower,
        ErcCode::SimilarLabelAndPower,
        ErcCode::LibSymbolIssues,
        ErcCode::LibSymbolMismatch,
        ErcCode::FootprintLinkIssues,
        ErcCode::FootprintFilters,
        ErcCode::ExtraUnits,
        ErcCode::MissingUnit,
        ErcCode::MissingInputPin,
        ErcCode::MissingBidiPin,
        ErcCode::MissingPowerInputPin,
    ];

    pub fn default_severity(self) -> i32 {
        use ErcCode::*;
        match self {
            EndpointOffGrid | PinToPinWarning | SimilarLabels | SimilarPower | SimilarLabelAndPower | SameLocalGlobalLabel
            | SameLocalGlobalPower | GroundPinNotGround | LabelSinglePin | DriverConflict | BusEntryConflict | LibSymbolIssues
            | LibSymbolMismatch | FootprintLinkIssues | NoconnectConnected | NoconnectNotConnected | MissingUnit | MissingInputPin
            | MissingBidiPin | LabelMultipleWires | UnconnectedWireEndpoint | StackedPinSyntax | FieldNameWhitespace | WiredImplicitPower => {
                RPT_SEVERITY_WARNING
            }
            SingleGlobalLabel | FootprintFilters | SimulationModel | FourWayJunction => RPT_SEVERITY_IGNORE,
            _ => RPT_SEVERITY_ERROR,
        }
    }

    pub fn from_key(key: &str) -> Option<ErcCode> {
        ErcCode::ALL.iter().copied().find(|code| code.key() == key)
    }
}

pub fn severity_name(severity: i32) -> &'static str {
    match severity {
        RPT_SEVERITY_ERROR => "error",
        RPT_SEVERITY_WARNING => "warning",
        0x08 => "action",
        0x02 => "info",
        RPT_SEVERITY_EXCLUSION => "exclusion",
        0x80 => "debug",
        _ => "",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    Whole,
    Pin(usize),
    SheetPin(usize),
    Field(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemRef {
    pub screen: usize,
    pub index: usize,
    pub part: Part,
}

impl ItemRef {
    pub fn whole(screen: usize, index: usize) -> ItemRef {
        ItemRef { screen, index, part: Part::Whole }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErcItem {
    pub code: ErcCode,
    pub message: Option<String>,
    pub main: Option<ItemRef>,
    pub aux: Option<ItemRef>,
    pub specific_sheet: Option<usize>,
    pub main_sheet: Option<usize>,
    pub aux_sheet: Option<usize>,
}

impl ErcItem {
    pub fn new(code: ErcCode) -> ErcItem {
        ErcItem { code, message: None, main: None, aux: None, specific_sheet: None, main_sheet: None, aux_sheet: None }
    }

    pub fn items(mut self, main: Option<ItemRef>, aux: Option<ItemRef>) -> ErcItem {
        self.main = main;
        self.aux = aux;
        self
    }

    pub fn item(self, main: ItemRef) -> ErcItem {
        self.items(Some(main), None)
    }

    pub fn message(mut self, message: String) -> ErcItem {
        self.message = Some(message);
        self
    }

    pub(super) fn on_instance(self, sheet: Option<usize>) -> ErcItem {
        match sheet {
            Some(sheet) => self.sheet_specific(sheet).sheets(sheet, None),
            None => self,
        }
    }

    pub fn sheet_specific(mut self, sheet: usize) -> ErcItem {
        self.specific_sheet = Some(sheet);
        self
    }

    pub fn sheets(mut self, main: usize, aux: Option<usize>) -> ErcItem {
        self.main_sheet = Some(main);
        self.aux_sheet = aux;
        self
    }

    pub fn error_message(&self) -> &str {
        self.message.as_deref().unwrap_or(self.code.title())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker {
    pub item: ErcItem,
    pub position: V2,
    pub screen: usize,
    pub excluded: bool,
    pub comment: String,
}
