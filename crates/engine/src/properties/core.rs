// Port of KiCad 10.0.8 common/properties/property_mgr.cpp (CLASS_DESC::rebuild, collectPropsRecur, IsAvailableFor, IsWriteableFor) and include/properties/property.h (PROPERTY_BASE).

use std::collections::BTreeSet;

use super::item::{Cx, ItemMut, ItemRef};
use super::value::{CoordType, Display, PropError, Validator, Value, ValueKind};

pub type GetFn = fn(&Cx, &ItemRef) -> Result<Value, PropError>;
pub type SetFn = fn(&Cx, &mut ItemMut, Value) -> Result<(), PropError>;
pub type PredFn = fn(&Cx, &ItemRef) -> bool;

pub const HIDE_PROPERTIES_MANAGER: u8 = 1;
pub const HIDE_LIBRARY_EDITORS: u8 = 2;
pub const HIDE_DESIGN_EDITORS: u8 = 4;
pub const HIDE_RULES_EDITOR: u8 = 8;

pub struct Property {
    pub name: &'static str,
    pub group: &'static str,
    pub display: Display,
    pub coord: CoordType,
    pub kind: ValueKind,
    pub hidden: u8,
    pub base: &'static str,
    pub avail: Option<PredFn>,
    pub writable: Option<PredFn>,
    pub validator: Option<Validator>,
    pub read_only: bool,
}

impl Property {
    pub const DEFAULT: Property = Property {
        name: "",
        group: "",
        display: Display::Default,
        coord: CoordType::NotACoord,
        kind: ValueKind::Int,
        hidden: 0,
        base: "",
        avail: None,
        writable: None,
        validator: None,
        read_only: false,
    };

    pub fn is_hidden_from(&self, flag: u8) -> bool {
        self.hidden & flag != 0
    }
}

pub struct Class {
    pub name: &'static str,
    pub bases: &'static [&'static str],
    pub props: &'static [Property],
    pub replaced: &'static [(&'static str, &'static str)],
    pub masked: &'static [(&'static str, &'static str, )],
    pub avail_overrides: &'static [(&'static str, &'static str, PredFn)],
    pub write_overrides: &'static [(&'static str, &'static str, PredFn)],
}

impl Class {
    pub const EMPTY: Class = Class {
        name: "",
        bases: &[],
        props: &[],
        replaced: &[],
        masked: &[],
        avail_overrides: &[],
        write_overrides: &[],
    };
}

#[derive(Clone, Copy)]
pub struct Listed {
    pub prop: &'static Property,
    pub owner: &'static Class,
}

fn collect(class: &'static Class, result: &mut Vec<(Listed, i32)>, replaced: &mut BTreeSet<(&'static str, &'static str)>, masked: &mut BTreeSet<(&'static str, &'static str)>) {
    replaced.extend(class.replaced.iter().copied());
    masked.extend(class.masked.iter().copied());
    let mut start = 0;
    if let Some(first) = result.iter().map(|(_, order)| *order).min() {
        start = first - class.props.len() as i32;
    }
    let mut index = 0;
    for prop in class.props {
        let key = (class.name, prop.name);
        if replaced.contains(&key) || masked.contains(&key) {
            continue;
        }
        result.push((Listed { prop, owner: class }, start + index));
        index += 1;
    }
    for base in class.bases.iter().rev() {
        if let Some(base) = super::class_by_name(base) {
            collect(base, result, replaced, masked);
        }
    }
}

pub fn listed_properties(class: &'static Class) -> Vec<Listed> {
    let mut result = Vec::new();
    collect(class, &mut result, &mut BTreeSet::new(), &mut BTreeSet::new());
    result.sort_by_key(|(_, order)| *order);
    result.into_iter().map(|(listed, _)| listed).collect()
}

pub fn group_display_order(class: &'static Class) -> Vec<&'static str> {
    fn walk(class: &'static Class, seen: &mut BTreeSet<&'static str>, out: &mut Vec<&'static str>) {
        for prop in class.props {
            if seen.insert(prop.group) {
                out.push(prop.group);
            }
        }
        for base in class.bases {
            if let Some(base) = super::class_by_name(base) {
                walk(base, seen, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(class, &mut BTreeSet::new(), &mut out);
    out
}

pub fn is_available(class: &'static Class, listed: &Listed, cx: &Cx, item: &ItemRef) -> bool {
    let prop = listed.prop;
    if let Some(avail) = prop.avail && !avail(cx, item) {
        return false;
    }
    let base = if prop.base.is_empty() { listed.owner.name } else { prop.base };
    match class.avail_overrides.iter().find(|(b, n, _)| *b == base && *n == prop.name) {
        Some((_, _, over)) => over(cx, item),
        None => true,
    }
}

pub fn is_writable(class: &'static Class, listed: &Listed, cx: &Cx, item: &ItemRef) -> bool {
    let prop = listed.prop;
    if prop.read_only || accessor_of(listed).is_none_or(|a| a.set.is_none()) {
        return false;
    }
    if let Some(writable) = prop.writable && !writable(cx, item) {
        return false;
    }
    let base = if prop.base.is_empty() { listed.owner.name } else { prop.base };
    match class.write_overrides.iter().find(|(b, n, _)| *b == base && *n == prop.name) {
        Some((_, _, over)) => over(cx, item),
        None => true,
    }
}

#[derive(Clone, Copy)]
pub struct Accessor {
    pub get: GetFn,
    pub set: Option<SetFn>,
    pub incomplete: &'static str,
}

pub fn accessor_of(listed: &Listed) -> Option<Accessor> {
    super::access::accessor(listed.owner.name, listed.prop.name)
}
