// Port of KiCad 10.0.8 eeschema/erc/erc_settings.cpp (ERC_SETTINGS: the pin map, the severities, the exclusions) and
// the connection grid parameter of eeschema/schematic_settings.cpp.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::Value;

use crate::jobs::{RPT_SEVERITY_ERROR, RPT_SEVERITY_WARNING};
use crate::project::project_file::ProjectFile;
use crate::sch::lib_symbol::PinType;

use super::item::{ErcCode, RPT_SEVERITY_IGNORE};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinError {
    Ok,
    Warning,
    Error,
    Unconnected,
}

use PinError::{Error as ERR, Ok as OK, Warning as WAR};

pub const DEFAULT_PIN_MAP: [[PinError; 12]; 12] = [
    [OK, OK, OK, OK, OK, OK, WAR, OK, OK, OK, OK, ERR],
    [OK, ERR, OK, WAR, OK, OK, WAR, OK, ERR, ERR, ERR, ERR],
    [OK, OK, OK, OK, OK, OK, WAR, OK, WAR, OK, WAR, ERR],
    [OK, WAR, OK, OK, OK, OK, WAR, WAR, ERR, WAR, WAR, ERR],
    [OK, OK, OK, OK, OK, OK, WAR, OK, OK, OK, OK, ERR],
    [OK, OK, OK, OK, OK, OK, OK, OK, OK, OK, OK, ERR],
    [WAR, WAR, WAR, WAR, WAR, OK, WAR, WAR, WAR, WAR, WAR, ERR],
    [OK, OK, OK, WAR, OK, OK, WAR, OK, OK, OK, OK, ERR],
    [OK, ERR, WAR, ERR, OK, OK, WAR, OK, ERR, ERR, ERR, ERR],
    [OK, ERR, OK, WAR, OK, OK, WAR, OK, ERR, OK, OK, ERR],
    [OK, ERR, WAR, WAR, OK, OK, WAR, OK, ERR, OK, OK, ERR],
    [ERR, ERR, ERR, ERR, ERR, ERR, ERR, ERR, ERR, ERR, ERR, ERR],
];

const DEFAULT_CONNECTION_GRID_MILS: f64 = 50.0;
const MIN_CONNECTION_GRID_MILS: f64 = 25.0;
const IU_PER_MILS: f64 = 254.0;

#[derive(Debug, Clone)]
pub struct ErcSettings {
    severities: HashMap<ErcCode, i32>,
    independent_pin_severities: bool,
    pub pin_map: [[PinError; 12]; 12],
    pub exclusions: BTreeSet<String>,
    pub exclusion_comments: BTreeMap<String, String>,
    pub connection_grid_size: i32,
}

impl Default for ErcSettings {
    fn default() -> ErcSettings {
        ErcSettings {
            severities: ErcCode::ALL.iter().map(|&code| (code, code.default_severity())).collect(),
            independent_pin_severities: false,
            pin_map: DEFAULT_PIN_MAP,
            exclusions: BTreeSet::new(),
            exclusion_comments: BTreeMap::new(),
            connection_grid_size: (DEFAULT_CONNECTION_GRID_MILS * IU_PER_MILS).round() as i32,
        }
    }
}

fn migrated_exclusion(serialized: String) -> Option<String> {
    let props: Vec<&str> = serialized.split('|').collect();
    if props.len() == 8 || props.len() < 5 {
        return Some(serialized);
    }
    (!matches!(props[0], "pin_to_pin" | "hier_label_mismatch" | "different_unit_net")).then(|| format!("{}|||", props[..5].join("|")))
}

impl ErcSettings {
    pub(crate) fn for_netlist(netlist: &crate::sch::netlist::Netlist) -> Self {
        let mut settings = Self::from_project(netlist.loaded.project.as_ref());
        settings.independent_pin_severities = netlist.loaded.schematic.kicad11_rules_note().is_some();
        settings
    }

    pub fn from_project(project: Option<&ProjectFile>) -> ErcSettings {
        let mut settings = ErcSettings::default();
        let Some(project) = project else { return settings };
        if let Some(Value::Object(severities)) = project.get("erc.rule_severities") {
            for code in ErcCode::WITH_SEVERITIES.into_iter().chain(ErcCode::KICAD11) {
                if let Some(name) = severities.get(code.key()) {
                    settings.severities.insert(code, severity_from_string(name.as_str().unwrap_or("")));
                }
            }
        }
        if let Some(Value::Array(entries)) = project.get("erc.erc_exclusions") {
            for entry in entries {
                match entry {
                    Value::Array(pair) => {
                        let text = |i: usize| pair.get(i).and_then(Value::as_str).unwrap_or("").to_string();
                        settings.exclusions.insert(text(0));
                        settings.exclusion_comments.insert(text(0), text(1));
                    }
                    Value::String(serialized) => {
                        settings.exclusions.insert(serialized.clone());
                    }
                    Value::Object(_) if crate::backplane::compatible() => {
                        if let Some((serialized, comment)) = crate::backplane::erc_exclusion::read(entry) {
                            settings.exclusions.insert(serialized.clone());
                            settings.exclusion_comments.insert(serialized, comment);
                        }
                    }
                    _ => {}
                }
            }
        }
        settings.exclusions = std::mem::take(&mut settings.exclusions).into_iter().filter_map(migrated_exclusion).collect();
        if let Some(Value::Array(rows)) = project.get("erc.pin_map")
            && rows.len() == 12
        {
            'rows: for (i, row) in rows.iter().enumerate() {
                let Some(row) = row.as_array().filter(|row| row.len() == 12) else { break 'rows };
                for (j, value) in row.iter().enumerate() {
                    if let Some(value) = value.as_i64() {
                        settings.pin_map[i][j] = match value {
                            0 => PinError::Ok,
                            1 => PinError::Warning,
                            2 => PinError::Error,
                            3 => PinError::Unconnected,
                            _ => settings.pin_map[i][j],
                        };
                    }
                }
            }
        }
        if let Some(mils) = project.get("schematic.connection_grid_size").and_then(Value::as_f64) {
            let iu = (mils * IU_PER_MILS).round() as i32;
            let range = (MIN_CONNECTION_GRID_MILS * IU_PER_MILS) as i32..=(10000.0 * IU_PER_MILS) as i32;
            if range.contains(&iu) {
                settings.connection_grid_size = iu;
            }
        }
        settings
    }

    pub fn ignore(&mut self, code: ErcCode) {
        self.severities.insert(code, RPT_SEVERITY_IGNORE);
    }

    pub fn severity(&self, code: ErcCode) -> i32 {
        let pin_setting = if self.independent_pin_severities { code } else { ErcCode::PinToPinWarning };
        match code {
            ErcCode::DuplicatePinError => RPT_SEVERITY_ERROR,
            ErcCode::PinToPinError | ErcCode::PinToPinWarning if self.severities[&pin_setting] == RPT_SEVERITY_IGNORE => RPT_SEVERITY_IGNORE,
            ErcCode::PinToPinError => RPT_SEVERITY_ERROR,
            ErcCode::PinToPinWarning => RPT_SEVERITY_WARNING,
            ErcCode::GenericWarning => RPT_SEVERITY_WARNING,
            ErcCode::GenericError => RPT_SEVERITY_ERROR,
            _ => self.severities[&code],
        }
    }

    pub fn set_severity(&mut self, code: ErcCode, severity: i32) {
        self.severities.insert(code, severity);
    }

    pub fn is_test_enabled(&self, code: ErcCode) -> bool {
        self.severity(code) != RPT_SEVERITY_IGNORE
    }

    pub fn pin_map_value(&self, first: PinType, second: PinType) -> PinError {
        self.pin_map[first as usize][second as usize]
    }

    pub fn pin_type_weight(kind: PinType) -> usize {
        match kind {
            PinType::Nic => 11,
            PinType::Unspecified => 10,
            PinType::Passive => 9,
            PinType::OpenCollector => 8,
            PinType::OpenEmitter => 7,
            PinType::Input => 6,
            PinType::TriState => 5,
            PinType::Bidi => 4,
            PinType::Output => 3,
            PinType::PowerIn => 2,
            PinType::PowerOut => 1,
            PinType::Nc => 0,
        }
    }
}

fn severity_from_string(name: &str) -> i32 {
    match name {
        "warning" => RPT_SEVERITY_WARNING,
        "ignore" => RPT_SEVERITY_IGNORE,
        _ => RPT_SEVERITY_ERROR,
    }
}
