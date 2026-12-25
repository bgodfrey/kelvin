// Port of KiCad 10.0.8 pcbnew/pcb_io/odbpp/odb_attribute.cpp and odb_attribute.h.

use std::collections::HashMap;
use std::fmt::Write;

use super::util::{gen_legal_entity_name, CheckOnce};

#[derive(Debug, Clone, Copy)]
pub enum Attr<'a> {
    Smd,
    TearDrop,
    NoPop,
    String(&'a str),
    Geometry(&'a str),
    Drill(Drill),
    PadUsage(PadUsage),
    CompMountType(CompMountType),
}

#[derive(Debug, Clone, Copy)]
pub enum Drill {
    Plated = 0,
    NonPlated = 1,
    Via = 2,
}

#[derive(Debug, Clone, Copy)]
pub enum PadUsage {
    Toeprint = 0,
    Via = 1,
}

#[derive(Debug, Clone, Copy)]
pub enum CompMountType {
    Other = 0,
    MtSmd = 1,
    Tht = 2,
}

const NO_VALUE: u32 = u32::MAX;

#[derive(Debug, Clone, Default)]
pub struct RecordAttributes(Vec<(u32, u32)>);

impl RecordAttributes {
    pub fn new() -> RecordAttributes {
        RecordAttributes(Vec::new())
    }

    fn insert_if_absent(&mut self, id: usize, value: u32) {
        let id = id as u32;
        if let Err(at) = self.0.binary_search_by_key(&id, |&(key, _)| key) {
            self.0.insert(at, (id, value));
        }
    }
}

pub fn write_record_attributes(out: &mut String, attributes: &RecordAttributes) {
    let mut once = CheckOnce::new();
    out.push(' ');
    for &(id, value) in &attributes.0 {
        out.push(if once.first() { ';' } else { ',' });
        let _ = write!(out, "{id}");
        if value != NO_VALUE {
            let _ = write!(out, "={value}");
        }
    }
}

#[derive(Default)]
struct TextIndex {
    map: HashMap<String, usize>,
    list: Vec<(usize, String)>,
}

impl TextIndex {
    fn index(&mut self, text: String) -> usize {
        if let Some(&index) = self.map.get(&text) {
            return index;
        }
        let index = self.map.len();
        self.map.insert(text.clone(), index);
        self.list.push((index, text));
        index
    }
}

#[derive(Default)]
pub struct AttrManager {
    names: TextIndex,
    texts: TextIndex,
    text_numbers: HashMap<String, u32>,
    name_ids: Vec<(&'static str, usize)>,
}

impl AttrManager {
    pub fn add_system_attribute(&mut self, record: &mut RecordAttributes, attr: Attr) {
        let (name, value) = match attr {
            Attr::Smd => ("SMD", NO_VALUE),
            Attr::TearDrop => ("TEAR_DROP", NO_VALUE),
            Attr::NoPop => ("NO_POP", NO_VALUE),
            Attr::String(text) => ("STRING", self.text_number(text)),
            Attr::Geometry(text) => ("GEOMETRY", self.text_number(text)),
            Attr::Drill(value) => ("DRILL", value as u32),
            Attr::PadUsage(value) => ("PAD_USAGE", value as u32),
            Attr::CompMountType(value) => ("COMP_MOUNT_TYPE", value as u32),
        };
        let id = match self.name_ids.iter().find(|(known, _)| *known == name) {
            Some(&(_, id)) => id,
            None => {
                let id = self.names.index(format!(".{name}").to_lowercase());
                self.name_ids.push((name, id));
                id
            }
        };
        record.insert_if_absent(id, value);
    }

    fn text_number(&mut self, text: &str) -> u32 {
        if let Some(&number) = self.text_numbers.get(text) {
            return number;
        }
        let number = self.texts.index(gen_legal_entity_name(text).to_uppercase()) as u32;
        self.text_numbers.insert(text.to_string(), number);
        number
    }

    pub fn write_attributes(&self, out: &mut String) {
        out.push_str("\n#\n#Feature attribute names\n#\n");
        for (n, name) in &self.names.list {
            out.push_str(&format!("@{n} {name}\n"));
        }
        out.push_str("\n#\n#Feature attribute text strings\n#\n");
        for (n, text) in &self.texts.list {
            out.push_str(&format!("&{n} {text}\n"));
        }
    }
}
