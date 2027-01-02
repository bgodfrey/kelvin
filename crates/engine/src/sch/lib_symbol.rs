// Port of KiCad 10.0.8 eeschema/lib_symbol.cpp and eeschema/sch_pin.cpp (library pins).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::kiid::Kiid;

use super::common::{DEFAULT_PIN_NAME_OFFSET_MILS, LibId};
use crate::pcb::embedded::EmbeddedFiles;
use super::field::{Field, FieldId, MANDATORY_FIELDS, next_field_ordinal};
use super::format::mils_to_iu;
use super::shape::Shape;
use super::text::{Text, TextBox};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PinType {
    Input,
    Output,
    Bidi,
    TriState,
    Passive,
    Nic,
    Unspecified,
    PowerIn,
    PowerOut,
    OpenCollector,
    OpenEmitter,
    Nc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PinShape {
    Line,
    Inverted,
    Clock,
    InvertedClock,
    InputLow,
    ClockLow,
    OutputLow,
    FallingEdgeClock,
    NonLogic,
}

impl PinType {
    pub const ALL: [PinType; 12] = [
        PinType::Input,
        PinType::Output,
        PinType::Bidi,
        PinType::TriState,
        PinType::Passive,
        PinType::Nic,
        PinType::Unspecified,
        PinType::PowerIn,
        PinType::PowerOut,
        PinType::OpenCollector,
        PinType::OpenEmitter,
        PinType::Nc,
    ];
}

impl PinShape {
    pub const ALL: [PinShape; 9] = [
        PinShape::Line,
        PinShape::Inverted,
        PinShape::Clock,
        PinShape::InvertedClock,
        PinShape::InputLow,
        PinShape::ClockLow,
        PinShape::OutputLow,
        PinShape::FallingEdgeClock,
        PinShape::NonLogic,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PinOrientation {
    Right,
    Left,
    Up,
    Down,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinAlt {
    pub name: String,
    pub kind: PinType,
    pub shape: PinShape,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pin {
    pub position: V2,
    pub length: i32,
    pub orientation: PinOrientation,
    pub shape: PinShape,
    pub kind: PinType,
    pub visible: bool,
    pub name: String,
    pub number: String,
    pub name_text_size: i32,
    pub number_text_size: i32,
    pub alternates: BTreeMap<String, PinAlt>,
    pub unit: i32,
    pub body_style: i32,
    pub uuid: Kiid,
}

impl Pin {
    pub fn new() -> Pin {
        Pin {
            position: V2::ZERO,
            length: mils_to_iu(100.0),
            orientation: PinOrientation::Right,
            shape: PinShape::Line,
            kind: PinType::Unspecified,
            visible: true,
            name: String::new(),
            number: String::new(),
            name_text_size: mils_to_iu(50.0),
            number_text_size: mils_to_iu(50.0),
            alternates: BTreeMap::new(),
            unit: 0,
            body_style: 0,
            uuid: Kiid::NIL,
        }
    }

    pub fn set_name(&mut self, name: &str) {
        self.name = name.replace(' ', "_");
    }

    pub fn set_number(&mut self, number: &str) {
        self.number = number.replace(' ', "_");
    }

    fn compare(&self, other: &Pin) -> Ordering {
        if self.number != other.number {
            return str_num_cmp(&self.number, &other.number);
        }
        self.position.x.cmp(&other.position.x)
            .then(self.position.y.cmp(&other.position.y))
            .then(self.length.cmp(&other.length))
            .then(self.orientation.cmp(&other.orientation))
            .then(self.shape.cmp(&other.shape))
            .then(self.kind.cmp(&other.kind))
            .then((!self.visible).cmp(&!other.visible))
            .then(self.number_text_size.cmp(&other.number_text_size))
            .then(self.name_text_size.cmp(&other.name_text_size))
            .then(self.alternates.len().cmp(&other.alternates.len()))
            .then_with(|| {
                self.alternates
                    .values()
                    .zip(other.alternates.values())
                    .map(|(a, b)| a.name.cmp(&b.name).then(a.kind.cmp(&b.kind)).then(a.shape.cmp(&b.shape)))
                    .find(|order| order.is_ne())
                    .unwrap_or(Ordering::Equal)
            })
    }
}

impl Default for Pin {
    fn default() -> Pin {
        Pin::new()
    }
}

pub fn str_num_cmp(a: &str, b: &str) -> Ordering {
    str_num_compare(a, b, false)
}

pub fn str_num_cmp_ignore_case(a: &str, b: &str) -> Ordering {
    str_num_compare(a, b, true)
}

fn str_num_compare(a: &str, b: &str, ignore_case: bool) -> Ordering {
    let s1: Vec<char> = a.chars().collect();
    let s2: Vec<char> = b.chars().collect();
    let (mut i, mut j) = (0, 0);
    while i < s1.len() && j < s2.len() {
        let mut c1 = s1[i];
        let mut c2 = s2[j];
        if c1.is_ascii_digit() && c2.is_ascii_digit() {
            let (mut nb1, mut nb2) = (0i32, 0i32);
            loop {
                nb1 = nb1.wrapping_mul(10).wrapping_add(s1[i] as i32 - '0' as i32);
                i += 1;
                if i >= s1.len() || !s1[i].is_ascii_digit() {
                    break;
                }
            }
            loop {
                nb2 = nb2.wrapping_mul(10).wrapping_add(s2[j] as i32 - '0' as i32);
                j += 1;
                if j >= s2.len() || !s2[j].is_ascii_digit() {
                    break;
                }
            }
            match nb1.cmp(&nb2) {
                Ordering::Equal => {}
                order => return order,
            }
            c1 = s1.get(i).copied().unwrap_or('\0');
            c2 = s2.get(j).copied().unwrap_or('\0');
        }
        if ignore_case && c1 != c2 {
            c1 = to_upper(c1);
            c2 = to_upper(c2);
        }
        match c1.cmp(&c2) {
            Ordering::Equal => {}
            order => return order,
        }
        if i < s1.len() {
            i += 1;
        }
        if j < s2.len() {
            j += 1;
        }
    }
    match (i >= s1.len(), j >= s2.len()) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        _ => Ordering::Equal,
    }
}

fn to_upper(c: char) -> char {
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(u), None) => u,
        _ => c,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum LibItem {
    Shape(Shape),
    Text(Text),
    TextBox(TextBox),
    Pin(Pin),
}

impl LibItem {
    pub fn unit(&self) -> i32 {
        match self {
            LibItem::Shape(s) => s.unit,
            LibItem::Text(t) => t.unit,
            LibItem::TextBox(t) => t.unit,
            LibItem::Pin(p) => p.unit,
        }
    }

    fn duplicate_for_unit(&self, unit: i32) -> LibItem {
        let mut item = self.clone();
        match &mut item {
            LibItem::Shape(s) => {
                s.unit = unit;
                s.uuid = Kiid::random();
            }
            LibItem::Text(t) => {
                t.unit = unit;
                t.uuid = Kiid::random();
            }
            LibItem::TextBox(t) => {
                t.unit = unit;
                t.uuid = Kiid::random();
            }
            LibItem::Pin(p) => {
                p.unit = unit;
                p.uuid = Kiid::random();
            }
        }
        item
    }

    pub fn uuid(&self) -> Kiid {
        match self {
            LibItem::Shape(s) => s.uuid,
            LibItem::Text(t) => t.uuid,
            LibItem::TextBox(t) => t.uuid,
            LibItem::Pin(p) => p.uuid,
        }
    }

    pub fn set_uuid(&mut self, uuid: Kiid) {
        match self {
            LibItem::Shape(s) => s.uuid = uuid,
            LibItem::Text(t) => t.uuid = uuid,
            LibItem::TextBox(t) => t.uuid = uuid,
            LibItem::Pin(p) => p.uuid = uuid,
        }
    }

    pub fn set_unit(&mut self, unit: i32) {
        match self {
            LibItem::Shape(s) => s.unit = unit,
            LibItem::Text(t) => t.unit = unit,
            LibItem::TextBox(t) => t.unit = unit,
            LibItem::Pin(p) => p.unit = unit,
        }
    }

    pub fn set_body_style(&mut self, body_style: i32) {
        match self {
            LibItem::Shape(s) => s.body_style = body_style,
            LibItem::Text(t) => t.body_style = body_style,
            LibItem::TextBox(t) => t.body_style = body_style,
            LibItem::Pin(p) => p.body_style = body_style,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            LibItem::Shape(_) => "shape",
            LibItem::Text(_) => "text",
            LibItem::TextBox(_) => "text_box",
            LibItem::Pin(_) => "pin",
        }
    }

    pub fn body_style(&self) -> i32 {
        match self {
            LibItem::Shape(s) => s.body_style,
            LibItem::Text(t) => t.body_style,
            LibItem::TextBox(t) => t.body_style,
            LibItem::Pin(p) => p.body_style,
        }
    }

    fn type_rank(&self) -> u8 {
        match self {
            LibItem::Shape(_) => 0,
            LibItem::Text(_) => 2,
            LibItem::TextBox(_) => 3,
            LibItem::Pin(_) => 4,
        }
    }

    pub fn less(&self, other: &LibItem) -> bool {
        if self.type_rank() != other.type_rank() {
            return self.type_rank() < other.type_rank();
        }
        let base = |unit: i32, body: i32, private: bool, other_unit: i32, other_body: i32, other_private: bool| {
            unit.cmp(&other_unit).then(body.cmp(&other_body)).then(private.cmp(&other_private))
        };
        match (self, other) {
            (LibItem::Shape(a), LibItem::Shape(b)) => base(a.unit, a.body_style, a.private, b.unit, b.body_style, b.private)
                .then(a.position().x.cmp(&b.position().x))
                .then(a.position().y.cmp(&b.position().y))
                .then_with(|| a.compare_geometry(b))
                .then(a.uuid.cmp(&b.uuid))
                .is_lt(),
            (LibItem::Pin(a), LibItem::Pin(b)) => base(a.unit, a.body_style, false, b.unit, b.body_style, false)
                .then_with(|| a.compare(b))
                .is_lt(),
            (LibItem::Text(a), LibItem::Text(b)) => a.less(b),
            (LibItem::TextBox(a), LibItem::TextBox(b)) => a.less(b),
            _ => unreachable!("items of one rank have one type"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerKind {
    Normal,
    Global,
    Local,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct HasPadMaps(pub bool);

impl PartialEq for HasPadMaps {
    fn eq(&self, _: &HasPadMaps) -> bool {
        true
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LibSymbol {
    pub lib_id: LibId,
    pub name: String,
    pub parent_name: String,
    pub power: PowerKind,
    pub demorgan: bool,
    pub body_style_names: Vec<String>,
    pub show_pin_numbers: bool,
    pub show_pin_names: bool,
    pub pin_name_offset: i32,
    pub excluded_from_sim: bool,
    pub excluded_from_bom: bool,
    pub excluded_from_board: bool,
    pub excluded_from_pos_files: bool,
    pub duplicate_pin_numbers_are_jumpers: bool,
    pub jumper_pin_groups: Vec<BTreeSet<String>>,
    pub keywords: String,
    pub fp_filters: Vec<String>,
    pub units_locked: bool,
    pub unit_count: i32,
    pub unit_display_names: BTreeMap<i32, String>,
    pub fields: Vec<Field>,
    pub items: Vec<LibItem>,
    pub embedded_fonts: bool,
    pub embedded_files: EmbeddedFiles,
    pub is_derived: bool,
    pub source_lib_id: LibId,
    pub sub_library_name: String,
    pub has_pad_maps: HasPadMaps,
}

impl LibSymbol {
    pub fn new(name: &str) -> LibSymbol {
        let fields = MANDATORY_FIELDS
            .iter()
            .map(|&id| {
                let mut field = Field::new(id, "", 0);
                field.text.visible = matches!(id, FieldId::Reference | FieldId::Value);
                field
            })
            .collect();
        LibSymbol {
            lib_id: LibId { lib_nickname: String::new(), item_name: name.to_string() },
            name: name.to_string(),
            parent_name: String::new(),
            power: PowerKind::Normal,
            demorgan: false,
            body_style_names: Vec::new(),
            show_pin_numbers: true,
            show_pin_names: true,
            pin_name_offset: mils_to_iu(DEFAULT_PIN_NAME_OFFSET_MILS),
            excluded_from_sim: false,
            excluded_from_bom: false,
            excluded_from_board: false,
            excluded_from_pos_files: false,
            duplicate_pin_numbers_are_jumpers: false,
            jumper_pin_groups: Vec::new(),
            keywords: String::new(),
            fp_filters: Vec::new(),
            units_locked: false,
            unit_count: 1,
            unit_display_names: BTreeMap::new(),
            fields,
            items: Vec::new(),
            embedded_fonts: false,
            embedded_files: EmbeddedFiles::default(),
            is_derived: false,
            source_lib_id: LibId::default(),
            sub_library_name: String::new(),
            has_pad_maps: HasPadMaps::default(),
        }
    }

    pub fn field(&self, id: FieldId) -> Option<&Field> {
        self.fields.iter().find(|field| field.id == id)
    }

    pub fn field_mut(&mut self, id: FieldId) -> Option<&mut Field> {
        self.fields.iter_mut().find(|field| field.id == id)
    }

    pub fn field_by_name(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|field| field.display_name() == name)
    }

    pub fn next_field_ordinal(&self) -> i32 {
        next_field_ordinal(&self.fields)
    }

    pub fn ordered_fields(&self) -> Vec<&Field> {
        let mut fields: Vec<&Field> = self.fields.iter().collect();
        fields.sort_by_key(|field| field.ordinal());
        fields
    }

    pub fn set_unit_count(&mut self, count: i32, duplicate_draw_items: bool) {
        if self.unit_count == count {
            return;
        }
        if count < self.unit_count {
            self.items.retain(|item| item.unit() <= count);
        } else if duplicate_draw_items {
            let previous = self.unit_count;
            let mut added = Vec::new();
            for item in &self.items {
                if item.unit() != 1 {
                    continue;
                }
                for unit in previous + 1..=count {
                    added.push(item.duplicate_for_unit(unit));
                }
            }
            self.items.extend(added);
        }
        self.sort_items();
        self.unit_count = count;
    }

    pub fn set_body_style_count(&mut self, count: i32, duplicate_draw_items: bool, duplicate_pins: bool) {
        let previous = self.body_style_count();
        if previous < count && (duplicate_draw_items || duplicate_pins) {
            let mut added = Vec::new();
            for item in &self.items {
                if !matches!(item, LibItem::Pin(_)) && !duplicate_draw_items {
                    continue;
                }
                if item.body_style() == 1 {
                    for body_style in previous + 1..=count {
                        let mut copy = item.clone();
                        copy.set_body_style(body_style);
                        copy.set_uuid(Kiid::random());
                        added.push(copy);
                    }
                }
            }
            self.items.extend(added);
            self.sort_items();
        }
        self.items.retain(|item| item.body_style() <= count);
    }

    pub fn body_style_count(&self) -> i32 {
        if self.demorgan { 2 } else { (self.body_style_names.len() as i32).max(1) }
    }

    pub fn is_multi_body_style(&self) -> bool {
        self.body_style_count() > 1
    }

    pub fn has_legacy_alternate_body_style(&self) -> bool {
        self.items.iter().any(|item| item.body_style() > 1)
    }

    pub fn sort_items(&mut self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.items.len()).collect();
        order.sort_by(|&a, &b| {
            let (a, b) = (&self.items[a], &self.items[b]);
            if a.less(b) {
                Ordering::Less
            } else if b.less(a) {
                Ordering::Greater
            } else {
                Ordering::Equal
            }
        });
        let mut new_index = vec![0; order.len()];
        for (new, old) in order.into_iter().enumerate() {
            new_index[old] = new;
        }
        let mut moved: Vec<(usize, LibItem)> = new_index.iter().copied().zip(std::mem::take(&mut self.items)).collect();
        moved.sort_unstable_by_key(|(new, _)| *new);
        self.items = moved.into_iter().map(|(_, item)| item).collect();
        new_index
    }

    pub fn unit_draw_items(&self) -> Vec<((i32, i32), Vec<&LibItem>)> {
        let mut units: Vec<((i32, i32), Vec<&LibItem>)> = Vec::new();
        if crate::backplane::compatible() {
            units.extend((1..=self.unit_count).flat_map(|unit| (1..=self.body_style_count()).map(move |style| ((unit, style), Vec::new()))));
        }
        for item in &self.items {
            let key = (item.unit(), item.body_style());
            match units.iter_mut().find(|(k, _)| *k == key) {
                Some((_, list)) => list.push(item),
                None => units.push((key, vec![item])),
            }
        }
        units.sort_by_key(|(key, _)| *key);
        units
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SymbolLib {
    pub version: i32,
    pub generator_version: String,
    pub symbols: Vec<LibSymbol>,
    pub kicad11: Option<std::sync::Arc<crate::kicad11::Origin>>,
}

impl SymbolLib {
    pub fn symbol(&self, name: &str) -> Option<&LibSymbol> {
        self.symbols.iter().find(|symbol| symbol.name == name)
    }

    pub fn inheritance_depth(&self, symbol: &LibSymbol) -> u32 {
        let mut depth = 0;
        let mut visited = vec![symbol.name.as_str()];
        let mut current = symbol;
        while current.is_derived {
            let Some(parent) = self.symbol(&current.parent_name) else { break };
            if visited.contains(&parent.name.as_str()) {
                break;
            }
            visited.push(&parent.name);
            depth += 1;
            current = parent;
        }
        depth
    }

    pub fn root<'a>(&'a self, symbol: &'a LibSymbol) -> &'a LibSymbol {
        let mut visited = vec![symbol.name.as_str()];
        let mut current = symbol;
        while current.is_derived {
            let Some(parent) = self.symbol(&current.parent_name) else { break };
            if visited.contains(&parent.name.as_str()) {
                break;
            }
            visited.push(&parent.name);
            current = parent;
        }
        current
    }

    pub fn flatten(&self, symbol: &LibSymbol) -> LibSymbol {
        if !symbol.is_derived {
            return symbol.clone();
        }
        let mut chain: Vec<&LibSymbol> = Vec::new();
        let mut visited = vec![symbol.name.as_str()];
        let mut current = symbol;
        while current.is_derived {
            let Some(parent) = self.symbol(&current.parent_name) else { break };
            if visited.contains(&parent.name.as_str()) {
                break;
            }
            visited.push(&parent.name);
            chain.push(parent);
            current = parent;
        }
        let Some((root, parents)) = chain.split_last() else {
            let mut copy = symbol.clone();
            copy.is_derived = false;
            return copy;
        };
        let mut flat = (*root).clone();
        for derived in parents.iter().rev().copied().chain([symbol]) {
            flat.has_pad_maps.0 |= derived.has_pad_maps.0;
            for id in MANDATORY_FIELDS {
                if let Some(field) = derived.field(id).filter(|field| !field.text.text.is_empty()) {
                    *flat.field_mut(id).expect("a library symbol has every mandatory field") = field.clone();
                }
            }
            for field in derived.fields.iter().filter(|field| !MANDATORY_FIELDS.contains(&field.id)) {
                match flat.fields.iter().position(|existing| existing.display_name() == field.display_name()) {
                    Some(index) => flat.fields[index] = field.clone(),
                    None => flat.fields.push(field.clone()),
                }
            }
            if !derived.keywords.is_empty() {
                flat.keywords = derived.keywords.clone();
            }
            if !derived.fp_filters.is_empty() {
                flat.fp_filters = derived.fp_filters.clone();
            }
        }
        flat.name = symbol.name.clone();
        flat.lib_id = symbol.lib_id.clone();
        let parent = chain[0];
        flat.excluded_from_sim = parent.excluded_from_sim;
        flat.excluded_from_bom = parent.excluded_from_bom;
        flat.excluded_from_board = parent.excluded_from_board;
        flat.excluded_from_pos_files = parent.excluded_from_pos_files;
        flat
    }
}
