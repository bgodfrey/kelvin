// Port of KiCad 10.0.8 eeschema/sch_sheet.cpp, eeschema/sch_sheet_pin.cpp (persisted state, edge placement) and
// eeschema/sch_sheet_path.h (SCH_SHEET_INSTANCE, SCH_SHEET_VARIANT).

use std::collections::BTreeMap;

use crate::geom::V2;
use crate::kiid::Kiid;

use super::common::{Color, EdaText, KiidPath};
use super::field::{Field, FieldId};
use super::label::{LabelShape, SpinStyle, set_spin_style};
use super::symbol::Variant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetSide {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SheetPin {
    pub text: EdaText,
    pub shape: LabelShape,
    pub side: SheetSide,
    pub uuid: Kiid,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SheetInstance {
    pub path: KiidPath,
    pub page_number: String,
    pub project_name: String,
    pub variants: BTreeMap<String, Variant>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub position: V2,
    pub size: V2,
    pub excluded_from_sim: bool,
    pub excluded_from_bom: bool,
    pub excluded_from_board: bool,
    pub dnp: bool,
    pub fields_autoplaced: bool,
    pub border_width: i32,
    pub border_color: Color,
    pub background_color: Color,
    pub uuid: Kiid,
    pub fields: Vec<Field>,
    pub pins: Vec<SheetPin>,
    pub instances: Vec<SheetInstance>,
}

impl Sheet {
    pub fn new() -> Sheet {
        Sheet {
            position: V2::ZERO,
            size: V2::ZERO,
            excluded_from_sim: false,
            excluded_from_bom: false,
            excluded_from_board: false,
            dnp: false,
            fields_autoplaced: false,
            border_width: 0,
            border_color: Color::UNSPECIFIED,
            background_color: Color::UNSPECIFIED,
            uuid: Kiid::random(),
            fields: vec![Field::new(FieldId::SheetName, "", 0), Field::new(FieldId::SheetFilename, "", 0)],
            pins: Vec::new(),
            instances: Vec::new(),
        }
    }

    pub fn field(&self, id: FieldId) -> Option<&Field> {
        self.fields.iter().find(|field| field.id == id)
    }

    pub fn name(&self) -> &str {
        self.field(FieldId::SheetName).map_or("", |field| field.text.text.as_str())
    }

    pub fn file_name(&self) -> &str {
        self.field(FieldId::SheetFilename).map_or("", |field| field.text.text.as_str())
    }

    pub fn set_fields(&mut self, fields: Vec<Field>) {
        self.fields = fields;
        let file_name = self.file_name().replace('\\', "/");
        let at = match self.fields.iter().position(|field| field.id == FieldId::SheetFilename) {
            Some(at) => at,
            None => {
                self.fields.push(Field::new(FieldId::SheetFilename, "", 0));
                self.fields.len() - 1
            }
        };
        self.fields[at].set_text(&file_name);
    }

    pub fn is_vertical_orientation(&self) -> bool {
        let top_bottom = self.pins.iter().filter(|pin| matches!(pin.side, SheetSide::Top | SheetSide::Bottom)).count();
        top_bottom > 0 && top_bottom == self.pins.len()
    }

    pub fn page_number(&self, parent_path: &KiidPath) -> &str {
        self.instances.iter().find(|instance| &instance.path == parent_path).map_or("", |instance| instance.page_number.as_str())
    }

    pub fn new_pin(&self, name: &str) -> SheetPin {
        let mut pin = SheetPin { text: EdaText::new(name), shape: LabelShape::Input, side: SheetSide::Left, uuid: Kiid::random() };
        pin.text.multiline = false;
        let side = if self.is_vertical_orientation() { SheetSide::Top } else { SheetSide::Left };
        self.set_side(&mut pin, side);
        pin
    }

    pub fn set_side(&self, pin: &mut SheetPin, side: SheetSide) {
        pin.side = side;
        let spin = match side {
            SheetSide::Left => {
                pin.text.pos.x = self.position.x;
                SpinStyle::Right
            }
            SheetSide::Right => {
                pin.text.pos.x = self.position.x + self.size.x;
                SpinStyle::Left
            }
            SheetSide::Top => {
                pin.text.pos.y = self.position.y;
                SpinStyle::Bottom
            }
            SheetSide::Bottom => {
                pin.text.pos.y = self.position.y + self.size.y;
                SpinStyle::Up
            }
        };
        set_spin_style(&mut pin.text, spin, true);
    }

    pub fn constrain_on_edge(&self, pin: &mut SheetPin, position: V2) {
        let left = self.position.x;
        let right = self.position.x + self.size.x;
        let top = self.position.y;
        let bottom = self.position.y + self.size.y;
        let corners = [V2::new(left, top), V2::new(right, top), V2::new(right, bottom), V2::new(left, bottom), V2::new(left, top)];
        let mut nearest = 0;
        let mut min_distance = i64::from(i32::MAX);
        for segment in 0..4 {
            let distance = segment_distance(corners[segment], corners[segment + 1], position);
            if distance < min_distance {
                min_distance = distance;
                nearest = segment;
            }
        }
        let side = [SheetSide::Top, SheetSide::Right, SheetSide::Bottom, SheetSide::Left][nearest];
        self.set_side(pin, side);
        self.clamp_on_side(pin, position);
    }

    pub fn constrain_on_edge_keeping_side(&self, pin: &mut SheetPin, position: V2) {
        self.set_side(pin, pin.side);
        self.clamp_on_side(pin, position);
    }

    fn clamp_on_side(&self, pin: &mut SheetPin, position: V2) {
        let (left, top) = (self.position.x, self.position.y);
        let (right, bottom) = (left + self.size.x, top + self.size.y);
        match pin.side {
            SheetSide::Left | SheetSide::Right => pin.text.pos.y = clamp_edge(position.y, top, bottom),
            SheetSide::Top | SheetSide::Bottom => pin.text.pos.x = clamp_edge(position.x, left, right),
        }
    }
}

impl Default for Sheet {
    fn default() -> Sheet {
        Sheet::new()
    }
}

fn clamp_edge(value: i32, low: i32, high: i32) -> i32 {
    let value = if value < low { low } else { value };
    if value > high { high } else { value }
}

fn segment_distance(a: V2, b: V2, p: V2) -> i64 {
    let ab = (i64::from(b.x) - i64::from(a.x), i64::from(b.y) - i64::from(a.y));
    let ap = (i64::from(p.x) - i64::from(a.x), i64::from(p.y) - i64::from(a.y));
    let e = ap.0 * ab.0 + ap.1 * ab.1;
    let squared = if e <= 0 {
        ap.0 * ap.0 + ap.1 * ap.1
    } else {
        let f = ab.0 * ab.0 + ab.1 * ab.1;
        if e >= f {
            let bp = (i64::from(p.x) - i64::from(b.x), i64::from(p.y) - i64::from(b.y));
            bp.0 * bp.0 + bp.1 * bp.1
        } else {
            let g = (ap.0 * ap.0 + ap.1 * ap.1) as f64 - (e as f64 * e as f64) / f as f64;
            if g < 0.0 || g > i64::MAX as f64 { 0 } else { g.round() as i64 }
        }
    };
    isqrt(squared)
}

fn isqrt(x: i64) -> i64 {
    const SQRT_MAX: i64 = 3_037_000_499;
    if x < 0 {
        return SQRT_MAX;
    }
    let mut r = (x as f64).sqrt() as i64;
    while r < SQRT_MAX && r * r < x {
        r += 1;
    }
    while r > SQRT_MAX || r * r > x {
        r -= 1;
    }
    r
}
