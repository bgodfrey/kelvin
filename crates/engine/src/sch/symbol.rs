// Port of KiCad 10.0.8 eeschema/sch_symbol.cpp (persisted state, orientation, instances, UpdatePins),
// libs/kimath/src/transform.cpp and eeschema/sch_sheet_path.h (SCH_SYMBOL_INSTANCE, SCH_SYMBOL_VARIANT).

use std::collections::BTreeMap;

use crate::geom::V2;
use crate::kiid::Kiid;

use super::common::{KiidPath, LibId};
use super::field::{Field, FieldId, MANDATORY_FIELDS, next_field_ordinal};
use super::lib_symbol::{LibItem, LibSymbol};

pub const SYM_ORIENT_0: i32 = 3;
pub const SYM_ORIENT_90: i32 = 4;
pub const SYM_ORIENT_180: i32 = 5;
pub const SYM_ORIENT_270: i32 = 6;
pub const SYM_MIRROR_X: i32 = 0x100;
pub const SYM_MIRROR_Y: i32 = 0x200;
const SYM_NORMAL: i32 = 0;
pub const SYM_ROTATE_CLOCKWISE: i32 = 1;
pub const SYM_ROTATE_COUNTERCLOCKWISE: i32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transform {
    pub x1: i32,
    pub y1: i32,
    pub x2: i32,
    pub y2: i32,
}

impl Transform {
    pub const IDENTITY: Transform = Transform { x1: 1, y1: 0, x2: 0, y2: 1 };

    pub fn new(x1: i32, y1: i32, x2: i32, y2: i32) -> Transform {
        Transform { x1, y1, x2, y2 }
    }

    pub fn set_orientation(&mut self, orientation: i32) {
        let temp = match orientation {
            SYM_ORIENT_0 | SYM_NORMAL => {
                *self = Transform::IDENTITY;
                return;
            }
            SYM_ROTATE_COUNTERCLOCKWISE => Transform::new(0, 1, -1, 0),
            SYM_ROTATE_CLOCKWISE => Transform::new(0, -1, 1, 0),
            SYM_MIRROR_Y => Transform::new(-1, 0, 0, 1),
            SYM_MIRROR_X => Transform::new(1, 0, 0, -1),
            _ => {
                let rotation = orientation & !(SYM_MIRROR_X | SYM_MIRROR_Y);
                let steps: &[i32] = match rotation {
                    SYM_ORIENT_90 => &[SYM_ORIENT_0, SYM_ROTATE_COUNTERCLOCKWISE],
                    SYM_ORIENT_180 => &[SYM_ORIENT_0, SYM_ROTATE_COUNTERCLOCKWISE, SYM_ROTATE_COUNTERCLOCKWISE],
                    SYM_ORIENT_270 => &[SYM_ORIENT_0, SYM_ROTATE_CLOCKWISE],
                    _ => &[SYM_ORIENT_0],
                };
                for &step in steps {
                    self.set_orientation(step);
                }
                if orientation & SYM_MIRROR_X != 0 {
                    self.set_orientation(SYM_MIRROR_X);
                }
                if orientation & SYM_MIRROR_Y != 0 {
                    self.set_orientation(SYM_MIRROR_Y);
                }
                return;
            }
        };
        let m = *self;
        *self = Transform {
            x1: m.x1 * temp.x1 + m.x2 * temp.y1,
            y1: m.y1 * temp.x1 + m.y2 * temp.y1,
            x2: m.x1 * temp.x2 + m.x2 * temp.y2,
            y2: m.y1 * temp.x2 + m.y2 * temp.y2,
        };
    }

    pub fn orientation(&self) -> i32 {
        const ROTATE_VALUES: [i32; 12] = [
            SYM_ORIENT_0,
            SYM_ORIENT_90,
            SYM_ORIENT_180,
            SYM_ORIENT_270,
            SYM_MIRROR_X + SYM_ORIENT_0,
            SYM_MIRROR_X + SYM_ORIENT_90,
            SYM_MIRROR_X + SYM_ORIENT_270,
            SYM_MIRROR_Y,
            SYM_MIRROR_Y + SYM_ORIENT_0,
            SYM_MIRROR_Y + SYM_ORIENT_90,
            SYM_MIRROR_Y + SYM_ORIENT_180,
            SYM_MIRROR_Y + SYM_ORIENT_270,
        ];
        let mut temp = *self;
        for value in ROTATE_VALUES {
            temp.set_orientation(value);
            if temp == *self {
                return value;
            }
        }
        SYM_NORMAL
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Variant {
    pub name: String,
    pub dnp: bool,
    pub excluded_from_sim: bool,
    pub excluded_from_bom: bool,
    pub excluded_from_board: bool,
    pub excluded_from_pos_files: bool,
    pub fields: BTreeMap<String, String>,
    pub symbol_override: Option<String>,
    pub inherited: BTreeMap<String, String>,
}

impl Variant {
    pub fn field(&self, name: &str) -> Option<&String> {
        self.fields.get(name).or_else(|| self.inherited.get(name))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SymbolInstance {
    pub path: KiidPath,
    pub reference: String,
    pub unit: i32,
    pub project_name: String,
    pub variants: BTreeMap<String, Variant>,
}

impl SymbolInstance {
    pub fn new(path: KiidPath) -> SymbolInstance {
        SymbolInstance { path, reference: String::new(), unit: 1, project_name: String::new(), variants: BTreeMap::new() }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SymbolPin {
    pub number: String,
    pub alt: String,
    pub uuid: Kiid,
    pub base_name: String,
    pub lib_pin: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    pub lib_id: LibId,
    pub lib_name: String,
    pub position: V2,
    pub transform: Transform,
    pub unit: i32,
    pub body_style: i32,
    pub excluded_from_sim: bool,
    pub excluded_from_bom: bool,
    pub excluded_from_board: bool,
    pub excluded_from_pos_files: bool,
    pub dnp: bool,
    pub fields_autoplaced: bool,
    pub uuid: Kiid,
    pub fields: Vec<Field>,
    pub pins: Vec<SymbolPin>,
    pub instances: Vec<SymbolInstance>,
    pub prefix: String,
    pub pin_name_offset: i32,
}

impl Symbol {
    pub fn new() -> Symbol {
        Symbol {
            lib_id: LibId::default(),
            lib_name: String::new(),
            position: V2::ZERO,
            transform: Transform::IDENTITY,
            unit: 1,
            body_style: 1,
            excluded_from_sim: false,
            excluded_from_bom: false,
            excluded_from_board: false,
            excluded_from_pos_files: false,
            dnp: false,
            fields_autoplaced: false,
            uuid: Kiid::random(),
            fields: MANDATORY_FIELDS.iter().map(|&id| Field::new(id, "", 0)).collect(),
            pins: Vec::new(),
            instances: Vec::new(),
            prefix: "U".to_string(),
            pin_name_offset: 0,
        }
    }

    pub fn field_mut(&mut self, id: FieldId) -> &mut Field {
        let at = match self.fields.iter().position(|field| field.id == id) {
            Some(at) => at,
            None => {
                self.fields.push(Field::new(id, "", 0));
                self.fields.len() - 1
            }
        };
        &mut self.fields[at]
    }

    pub fn field_by_name(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|field| field.display_name() == name)
    }

    pub fn next_field_ordinal(&self) -> i32 {
        next_field_ordinal(&self.fields)
    }

    pub fn move_by(&mut self, delta: V2) {
        if delta == V2::ZERO {
            return;
        }
        self.position += delta;
        for field in &mut self.fields {
            field.text.pos += delta;
        }
    }

    pub fn sch_symbol_library_name(&self) -> String {
        if self.lib_name.is_empty() { self.lib_id.format() } else { self.lib_name.clone() }
    }

    pub fn ordered_fields(&self) -> Vec<&Field> {
        let mut fields: Vec<&Field> = self.fields.iter().collect();
        fields.sort_by_key(|field| field.ordinal());
        fields
    }

    pub fn instance(&self, path: &KiidPath) -> Option<&SymbolInstance> {
        self.instances.iter().find(|instance| &instance.path == path)
    }

    pub fn add_hierarchical_reference(&mut self, instance: SymbolInstance) {
        self.instances.retain(|existing| existing.path != instance.path);
        self.instances.push(instance);
        if self.instances.len() == 1 {
            let first = self.instances[0].clone();
            self.field_mut(FieldId::Reference).set_text(&first.reference);
            self.unit = first.unit;
        }
    }

    pub fn update_prefix(&mut self) {
        let reference = self.field_mut(FieldId::Reference).text.text.replace('~', " ");
        let prefix = reference.trim_end_matches(|c: char| c.is_ascii_digit() || c == '?' || c == '*');
        let prefix = prefix.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r'));
        if !prefix.is_empty() {
            self.prefix = prefix.to_string();
        }
    }

    pub fn update_pins(&mut self, lib_symbol: Option<&LibSymbol>) {
        for pin in &mut self.pins {
            pin.base_name.clear();
            pin.lib_pin = None;
        }
        let Some(lib_symbol) = lib_symbol else { return };
        let mut unassigned_sch: Vec<bool> = vec![true; self.pins.len()];
        let mut taken: Vec<bool> = vec![false; self.pins.len()];
        let mut unassigned_lib = Vec::new();
        for (item_index, item) in lib_symbol.items.iter().enumerate() {
            let LibItem::Pin(lib_pin) = item else { continue };
            if lib_pin.body_style != 0 && self.body_style != 0 && self.body_style != lib_pin.body_style {
                continue;
            }
            match (0..self.pins.len()).find(|&i| !taken[i] && self.pins[i].number == lib_pin.number) {
                Some(i) => {
                    taken[i] = true;
                    unassigned_sch[i] = false;
                    self.pins[i].base_name = lib_pin.name.clone();
                    self.pins[i].lib_pin = Some(item_index);
                }
                None => unassigned_lib.push((item_index, lib_pin)),
            }
        }
        let mut reuse = (0..self.pins.len()).filter(|&i| unassigned_sch[i]).collect::<Vec<_>>().into_iter();
        for (item_index, lib_pin) in unassigned_lib {
            match reuse.next() {
                Some(i) => {
                    unassigned_sch[i] = false;
                    let pin = &mut self.pins[i];
                    pin.number = lib_pin.number.clone();
                    pin.base_name = lib_pin.name.clone();
                    pin.lib_pin = Some(item_index);
                }
                None => {
                    self.pins.push(SymbolPin {
                        number: lib_pin.number.clone(),
                        alt: String::new(),
                        uuid: Kiid::random(),
                        base_name: lib_pin.name.clone(),
                        lib_pin: Some(item_index),
                    });
                    unassigned_sch.push(false);
                }
            }
        }
        let mut index = 0;
        self.pins.retain(|_| {
            index += 1;
            !unassigned_sch[index - 1]
        });
    }
}

impl Default for Symbol {
    fn default() -> Symbol {
        Symbol::new()
    }
}
