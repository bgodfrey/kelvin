// Port of KiCad 10.0.8 pcb_calculator/class_regulator_data.h and pcb_calculator/datafile_read_write.cpp.

use std::fmt;

use super::regulator::RegulatorType;
use crate::pcb::units::format_g;
use crate::sch::lib_symbol::str_num_cmp_ignore_case;
use crate::sexpr::{self, List, Node};

#[derive(Debug, Clone, PartialEq)]
pub struct RegulatorData {
    pub name: String,
    pub regulator_type: RegulatorType,
    pub vref_min: f64,
    pub vref_typ: f64,
    pub vref_max: f64,
    pub iadj_typ: f64,
    pub iadj_max: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RegulatorList {
    pub list: Vec<RegulatorData>,
}

impl RegulatorList {
    pub fn add(&mut self, item: RegulatorData) {
        let at = self.list.iter().position(|old| str_num_cmp_ignore_case(&item.name, &old.name).is_lt()).unwrap_or(self.list.len());
        self.list.insert(at, item);
    }

    pub fn get_reg(&self, name: &str) -> Option<&RegulatorData> {
        self.list.iter().find(|regulator| same_name(name, &regulator.name))
    }

    pub fn remove(&mut self, name: &str) {
        if let Some(at) = self.list.iter().position(|regulator| same_name(name, &regulator.name)) {
            self.list.remove(at);
        }
    }

    pub fn replace(&mut self, item: RegulatorData) {
        if let Some(old) = self.list.iter_mut().find(|regulator| same_name(&item.name, &regulator.name)) {
            *old = item;
        }
    }

    pub fn get_reg_list(&self) -> Vec<String> {
        self.list.iter().map(|regulator| regulator.name.clone()).collect()
    }
}

use crate::ctext::eq_ignore_case as same_name;

#[derive(Debug, Clone, PartialEq)]
pub enum DataFileError {
    Syntax(String),
    Expecting { keyword: String, offset: usize },
    Unexpected { text: String, offset: usize },
}

impl fmt::Display for DataFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DataFileError::Syntax(message) => write!(f, "{message}"),
            DataFileError::Expecting { keyword, offset } => write!(f, "expecting {keyword} at byte {offset}"),
            DataFileError::Unexpected { text, offset } => write!(f, "unexpected {text} at byte {offset}"),
        }
    }
}

impl std::error::Error for DataFileError {}

const TYPE_NAMES: [&str; 2] = ["normal", "3terminal"];

pub fn parse(text: &str) -> Result<RegulatorList, DataFileError> {
    let root = match sexpr::parse(text) {
        Err(sexpr::ParseError { kind: sexpr::ParseErrorKind::TrailingContent, offset }) => sexpr::parse(&text[..offset]),
        other => other,
    }
    .map_err(|error| DataFileError::Syntax(error.to_string()))?;
    let mut list = RegulatorList::default();
    find_regulators(&root, &mut list)?;
    Ok(list)
}

fn find_regulators(parent: &List<'_>, list: &mut RegulatorList) -> Result<(), DataFileError> {
    for child in parent.children() {
        if child.name() == "regulators" {
            parse_regulators(child, list)?;
        } else {
            find_regulators(child, list)?;
        }
    }
    Ok(())
}

fn parse_regulators(regulators: &List<'_>, list: &mut RegulatorList) -> Result<(), DataFileError> {
    for node in regulators.args() {
        let Node::List(item) = node else { continue };
        if item.name() != "regulator" {
            continue;
        }
        let name = item.atom(0).map(|atom| atom.text().into_owned()).unwrap_or_default();
        let mut regulator = RegulatorData { name, regulator_type: RegulatorType::FourTerminal, vref_min: 0.0, vref_typ: 0.0, vref_max: 0.0, iadj_typ: 0.0, iadj_max: 0.0 };
        for field in item.args().iter().skip(1) {
            parse_field(field, &mut regulator)?;
        }
        if !regulator.name.is_empty() {
            list.add(regulator);
        }
    }
    Ok(())
}

fn parse_field(node: &Node<'_>, regulator: &mut RegulatorData) -> Result<(), DataFileError> {
    let field = match node {
        Node::List(field) => field,
        Node::Atom(atom) => return Err(DataFileError::Unexpected { text: atom.raw.to_owned(), offset: atom.start }),
    };
    match field.name() {
        "reg_vref" => {
            let value = number(field)?;
            regulator.vref_typ = value;
            regulator.vref_min = value;
            regulator.vref_max = value;
        }
        "reg_vref_min" => regulator.vref_min = number(field)?,
        "reg_vref_typ" => regulator.vref_typ = number(field)?,
        "reg_vref_max" => regulator.vref_max = number(field)?,
        "reg_iadj" => {
            let value = number(field)?;
            regulator.iadj_typ = value;
            regulator.iadj_max = value;
        }
        "reg_iadj_typ" => regulator.iadj_typ = number(field)?,
        "reg_iadj_max" => regulator.iadj_max = number(field)?,
        "reg_type" => {
            let atom = field.atom(0).ok_or(DataFileError::Unexpected { text: ")".to_owned(), offset: field.span.end })?;
            let text = atom.text();
            regulator.regulator_type = if text.eq_ignore_ascii_case(TYPE_NAMES[0]) {
                RegulatorType::FourTerminal
            } else if text.eq_ignore_ascii_case(TYPE_NAMES[1]) {
                RegulatorType::ThreeTerminal
            } else {
                return Err(DataFileError::Unexpected { text: text.into_owned(), offset: atom.start });
            };
            end_of(field, 1)?;
        }
        other => return Err(DataFileError::Unexpected { text: other.to_owned(), offset: field.span.start }),
    }
    Ok(())
}

fn number(field: &List<'_>) -> Result<f64, DataFileError> {
    let expecting = || DataFileError::Expecting { keyword: "NUMBER".to_owned(), offset: field.span.start };
    let atom = field.atom(0).filter(|atom| !atom.quoted).ok_or_else(expecting)?;
    let text = atom.raw.trim();
    if !text.bytes().all(|byte| byte.is_ascii_digit() || matches!(byte, b'.' | b'-' | b'+' | b'e' | b'E')) {
        return Err(expecting());
    }
    let value = text.parse().map_err(|_| expecting())?;
    end_of(field, 1)?;
    Ok(value)
}

fn end_of(field: &List<'_>, used: usize) -> Result<(), DataFileError> {
    match field.args().get(used) {
        None => Ok(()),
        Some(Node::Atom(atom)) => Err(DataFileError::Unexpected { text: atom.raw.to_owned(), offset: atom.start }),
        Some(Node::List(list)) => Err(DataFileError::Unexpected { text: list.name().to_owned(), offset: list.span.start }),
    }
}

fn quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for character in text.chars() {
        match character {
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

fn print(out: &mut String, nest_level: usize, text: &str) {
    out.push_str(&" ".repeat(2 * nest_level));
    out.push_str(text);
}

pub fn format(list: &RegulatorList, date: &str, tool: &str) -> String {
    let mut out = String::new();
    print(&mut out, 0, "(datafile\n");
    print(&mut out, 1, "(version 2)\n");
    print(&mut out, 2, &format!("(date {})\n", quote(date)));
    print(&mut out, 3, &format!("(tool {})\n", quote(tool)));
    let nest_level = 4;
    print(&mut out, nest_level, "(regulators\n");
    for item in &list.list {
        print(&mut out, nest_level + 1, &format!("(regulator {}\n", quote(&item.name)));
        for (keyword, value) in [("reg_vref_min", item.vref_min), ("reg_vref_typ", item.vref_typ), ("reg_vref_max", item.vref_max)] {
            print(&mut out, nest_level + 2, &format!("({keyword} {})\n", format_g(value, 6)));
        }
        if item.regulator_type == RegulatorType::ThreeTerminal {
            print(&mut out, nest_level + 2, &format!("(reg_iadj_typ {})\n", format_g(item.iadj_typ, 6)));
            print(&mut out, nest_level + 2, &format!("(reg_iadj_max {})\n", format_g(item.iadj_max, 6)));
        }
        let type_name = TYPE_NAMES[usize::from(item.regulator_type == RegulatorType::ThreeTerminal)];
        print(&mut out, nest_level + 2, &format!("(reg_type {type_name})\n"));
        print(&mut out, nest_level + 1, ")\n");
    }
    print(&mut out, nest_level, ")\n");
    // Forced by KiCad: it closes `nest_level` lists but opened one: the file ends with three unmatched parentheses, and its reader ignores them.
    for level in (0..nest_level).rev() {
        print(&mut out, level, ")\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "(datafile\n  (version 2)\n    (date \"2025-11-17T21:30:00\")\n      (tool \"kelvin 10.0.8-kelvin\")\n        (regulators\n          (regulator \"LM317\"\n            (reg_vref_min 1.2)\n            (reg_vref_typ 1.25)\n            (reg_vref_max 1.3)\n            (reg_iadj_typ 50)\n            (reg_iadj_max 100)\n            (reg_type 3terminal)\n          )\n          (regulator \"TLV1117\"\n            (reg_vref_min 1.2)\n            (reg_vref_typ 1.25)\n            (reg_vref_max 1.3)\n            (reg_type normal)\n          )\n        )\n      )\n    )\n  )\n)\n";

    #[test]
    fn a_file_written_by_kicad_rewrites_byte_identical() {
        let list = parse(FILE).unwrap();
        assert_eq!(list.get_reg_list(), ["LM317", "TLV1117"]);
        assert_eq!(format(&list, "2025-11-17T21:30:00", "kelvin 10.0.8-kelvin"), FILE);
    }

    #[test]
    fn legacy_entries_set_every_value_and_a_bad_type_is_an_error() {
        let legacy = "(datafile (regulators (regulator \"A\" (reg_vref 1.25) (reg_iadj 40) (reg_type 3TERMINAL))))";
        let list = parse(legacy).unwrap();
        let a = list.get_reg("A").unwrap();
        assert_eq!((a.vref_min, a.vref_typ, a.vref_max, a.iadj_typ, a.iadj_max), (1.25, 1.25, 1.25, 40.0, 40.0));
        assert_eq!(a.regulator_type, RegulatorType::ThreeTerminal);
        assert!(parse("(datafile (regulators (regulator \"A\" (reg_type weird))))").is_err());
        assert!(parse("(datafile (regulators (regulator \"A\" (reg_vref_min x))))").is_err());
    }
}
