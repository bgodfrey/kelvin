use std::collections::{BTreeSet, HashSet};

use kelvin_engine::plot::fmt::fixed;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::libeval::layers::layer_name;
use kelvin_engine::libeval::units::format_g;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::dimension::{Dimension, DimensionKind};
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::properties::core::{HIDE_DESIGN_EDITORS, HIDE_PROPERTIES_MANAGER, accessor_of, is_writable};
use kelvin_engine::properties::single::Surroundings;
use kelvin_render::pcb::ItemId as Painted;
use kelvin_engine::properties::symbol_view::Owner;
use kelvin_engine::properties::{self, Choices, Cx, Display, ItemRef, Kind, Listed, PropError, Property as Prop, Value, ValueKind};
use kelvin_engine::sch::common::{KiidPath, unescape_string};
use kelvin_engine::sch::erc::describe::{pin_shape_text, pin_type_text};
use kelvin_engine::sch::field::FieldParent;
use kelvin_engine::sch::lib_symbol::LibItem;
use kelvin_engine::sch::pin_numbers;
use kelvin_engine::sch::screen::{SchItem, Screen};
use kelvin_engine::settings::color4d::Color4d;

use super::origin::OriginTransforms;
use super::model::{PropValue, Property, PropertyGroup, ItemAction};

const BASIC_PROPERTIES: &str = "Basic Properties";

#[derive(Clone, Debug, PartialEq, Hash)]
pub enum Edit {
    ReadOnly(Option<String>),
    Field,
    Toggle,
    Choice { list: ChoiceList, current: Option<i32> },
    Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Hash)]
pub enum ChoiceList {
    Fixed(&'static [(i32, &'static str)]),
    Layers { copper: bool },
    Sides,
    Nets,
    SchematicFonts,
}

pub struct Picked<'a> {
    pub item: ItemRef<'a>,
    around: Surroundings,
    owner: Owner,
}

impl Picked<'_> {
    pub fn cx(&self) -> Cx<'_> {
        self.around.cx(self.owner)
    }
}

pub fn screen_items<'a>(screen: &'a Screen, ids: &[Kiid], sheet_path: &KiidPath) -> Vec<Picked<'a>> {
    let inside = screen.items.iter().flat_map(|item| -> Vec<Picked<'a>> {
        let picked = |item, around| Picked { item, around, owner: Owner::default() };
        match item {
            SchItem::Sheet(sheet) => sheet.pins.iter().filter(|pin| ids.contains(&pin.uuid)).map(|pin| picked(ItemRef::SchSheetPin(pin), Surroundings::of_screen(None, sheet_path.clone()))).collect(),
            SchItem::Table(table) => {
                let columns = table.column_count.max(1) as usize;
                table
                    .cells
                    .iter()
                    .enumerate()
                    .filter(|(_, cell)| ids.contains(&cell.uuid))
                    .map(|(index, cell)| {
                        let around = Surroundings::of_screen(None, sheet_path.clone()).with_cell(table.column_width((index % columns) as i32), table.row_height((index / columns) as i32));
                        picked(ItemRef::SchTextBox(cell), around)
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    });
    let inside = inside;
    let top: Vec<Picked<'a>> = screen
        .items
        .iter()
        .filter(|item| ids.contains(&item.uuid()))
        .map(|item| {
            let (item, part, owner) = match item {
                SchItem::Symbol(symbol) => (
                    ItemRef::SchSymbol(symbol),
                    screen.lib_symbols.get(&symbol.sch_symbol_library_name()),
                    Owner { position: symbol.position, transform: symbol.transform },
                ),
                SchItem::Bitmap(i) => (ItemRef::SchBitmap(i), None, Owner::default()),
                SchItem::Sheet(i) => (ItemRef::SchSheet(i), None, Owner::default()),
                SchItem::Junction(i) => (ItemRef::SchJunction(i), None, Owner::default()),
                SchItem::NoConnect(i) => (ItemRef::SchNoConnect(i), None, Owner::default()),
                SchItem::BusEntry(i) => (ItemRef::SchBusEntry(i), None, Owner::default()),
                SchItem::Line(i) => (ItemRef::SchLine(i), None, Owner::default()),
                SchItem::Shape(i) => (ItemRef::SchShape(i), None, Owner::default()),
                SchItem::RuleArea(i) => (ItemRef::SchRuleArea(i), None, Owner::default()),
                SchItem::Text(i) => (ItemRef::SchText(i), None, Owner::default()),
                SchItem::Label(i) => (ItemRef::SchLabel(i), None, Owner::default()),
                SchItem::TextBox(i) => (ItemRef::SchTextBox(i), None, Owner::default()),
                SchItem::Table(i) => (ItemRef::SchTable(i), None, Owner::default()),
                SchItem::Group(i) => (ItemRef::SchGroup(i), None, Owner::default()),
            };
            Picked { item, around: Surroundings::of_screen(part, sheet_path.clone()), owner }
        })
        .collect();
    top.into_iter().chain(inside).collect()
}

const LINEAR_IDS: usize = 8;

fn drawing_ref(d: &Drawing) -> ItemRef<'_> {
    match d {
        Drawing::Shape(s) => ItemRef::PcbShape(s),
        Drawing::Text(t) => ItemRef::PcbText(t),
        Drawing::Dimension(d) => ItemRef::Dimension(d),
        Drawing::Target(t) => ItemRef::Target(t),
        Drawing::TextBox(t) => ItemRef::PcbTextBox(t),
        Drawing::ReferenceImage(i) => ItemRef::ReferenceImage(i),
        Drawing::Table(t) => ItemRef::PcbTable(t),
        Drawing::Barcode(b) => ItemRef::Barcode(b),
    }
}

fn track_ref(t: &BoardTrack) -> (ItemRef<'_>, Kiid) {
    match t {
        BoardTrack::Track(t) => (ItemRef::Track(t), t.uuid),
        BoardTrack::Via(v) => (ItemRef::Via(v), v.uuid),
    }
}

pub fn painted_board_items<'a, 'p>(board: &'a Board, ids: &HashSet<Kiid>, painted: impl Fn(&Kiid) -> &'p [Painted]) -> Vec<Picked<'a>> {
    let mut found: Vec<((u8, usize, usize, usize), ItemRef<'a>, Kiid)> = Vec::new();
    for id in ids {
        let before = found.len();
        for &item in painted(id) {
            let entry = match item {
                Painted::Footprint(f) => ((0, f, 0, 0), ItemRef::Footprint(&board.footprints[f]), board.footprints[f].uuid),
                Painted::Drawing(i) => ((1, 0, i, 0), drawing_ref(&board.drawings[i]), board.drawings[i].uuid()),
                Painted::FpDrawing(f, i) => ((1, 1, f, i), drawing_ref(&board.footprints[f].drawings[i]), board.footprints[f].drawings[i].uuid()),
                Painted::Track(i) => {
                    let (item, uuid) = track_ref(&board.tracks[i]);
                    ((2, i, 0, 0), item, uuid)
                }
                Painted::Zone(i) => ((3, i, 0, 0), ItemRef::Zone(&board.zones[i]), board.zones[i].uuid),
                Painted::Point(i) => ((4, i, 0, 0), ItemRef::Point(&board.points[i]), board.points[i].uuid),
                Painted::FpPad(f, i) => ((5, f, i, 0), ItemRef::Pad(&board.footprints[f].pads[i]), board.footprints[f].pads[i].uuid),
                Painted::FpField(..) | Painted::FpZone(..) | Painted::FpPoint(..) | Painted::BoardOutline => continue,
            };
            if entry.2 == *id {
                found.push(entry);
            }
        }
        if found.len() == before {
            return board_items(board, ids);
        }
    }
    found.sort_by_key(|&(key, ..)| key);
    let around = Surroundings::of_whole_board(board, Vec::new());
    found.into_iter().map(|(_, item, id)| Picked { item, around: around.for_item(board, id), owner: Owner::default() }).collect()
}

pub fn board_items<'a>(board: &'a Board, ids: &HashSet<Kiid>) -> Vec<Picked<'a>> {
    let few: Vec<Kiid> = if ids.len() <= LINEAR_IDS { ids.iter().copied().collect() } else { Vec::new() };
    let shared = std::cell::LazyCell::new(|| Surroundings::of_whole_board(board, Vec::new()));
    let shared = &shared;
    let wanted = |id: &Kiid| if few.is_empty() { ids.contains(id) } else { few.contains(id) };
    let footprints = board.footprints.iter().filter(|f| wanted(&f.uuid)).map(|f| (ItemRef::Footprint(f), f.uuid));
    let drawings = board.drawings.iter().chain(board.footprints.iter().flat_map(|f| f.drawings.iter())).filter(|d| wanted(&d.uuid())).map(|d| (drawing_ref(d), d.uuid()));
    let tracks = board.tracks.iter().filter(|t| wanted(&t.uuid())).map(track_ref);
    let zones = board.zones.iter().filter(|z| wanted(&z.uuid)).map(|z| (ItemRef::Zone(z), z.uuid));
    let points = board.points.iter().filter(|p| wanted(&p.uuid)).map(|p| (ItemRef::Point(p), p.uuid));
    let pads = board.footprints.iter().flat_map(|f| &f.pads).filter(|p| wanted(&p.uuid)).map(|p| (ItemRef::Pad(p), p.uuid));
    let cells = board.drawings.iter().chain(board.footprints.iter().flat_map(|f| f.drawings.iter())).filter_map(|d| if let Drawing::Table(t) = d { Some(t) } else { None }).flat_map(|table| {
        let columns = usize::try_from(table.col_count).unwrap_or(1).max(1);
        table.cells.iter().enumerate().filter(|(_, cell)| wanted(&cell.textbox.uuid)).map(move |(index, cell)| Picked {
            item: ItemRef::PcbTableCell(cell),
            around: shared.for_item(board, cell.textbox.uuid).with_cell(table.col_width(index % columns), table.row_height(index / columns)),
            owner: Owner::default(),
        })
    });
    footprints
        .chain(drawings)
        .chain(tracks)
        .chain(zones)
        .chain(points)
        .chain(pads)
        .map(|(item, id)| Picked { item, around: shared.for_item(board, id), owner: Owner::default() })
        .chain(cells)
        .collect()
}

pub fn groups(items: &[Picked], count: usize, board: Option<&Board>, origin: Option<OriginTransforms>) -> Vec<PropertyGroup> {
    if items.len() != count { return Vec::new() }
    let Some(first) = items.first() else { return Vec::new() };
    if let [Picked { item: ItemRef::SchSheetPin(pin), .. }] = items {
        return vec![PropertyGroup { title: SHEET_PIN.into(), props: sheet_pin_rows(pin) }];
    }
    let mut kinds = vec![first.item.kind()];
    for picked in items {
        if !kinds.contains(&picked.item.kind()) {
            kinds.push(picked.item.kind());
        }
    }
    let mut group_order = properties::groups(kinds[0]);
    for &kind in &kinds[1..] {
        for group in properties::groups(kind) {
            if !group_order.contains(&group) {
                group_order.push(group);
            }
        }
    }
    let candidates = properties::properties(kinds[0]).into_iter().map(|listed| listed.prop);
    let common = candidates.filter(|prop| !prop.is_hidden_from(HIDE_PROPERTIES_MANAGER) && !prop.is_hidden_from(HIDE_DESIGN_EDITORS));
    let mut shown: Vec<(&'static str, Property)> = Vec::new();
    for prop in common {
        if shown.iter().any(|(_, p)| p.name == prop.name) {
            continue;
        }
        let named: Vec<_> = kinds.iter().map(|&kind| (kind, properties::named(kind, prop.name))).collect();
        if let Some((value, current)) = common_value(items, prop, &named, board, origin) {
            let edit = edit_of(items, prop, &named, &value, current, board);
            shown.push((prop.group, Property { name: prop.name.into(), label: None, value, edit }));
        }
    }
    if let [Picked { item: ItemRef::Dimension(dimension), .. }] = items
        && let Some(measured) = measured_row(dimension)
    {
        match shown.iter().position(|(_, p)| p.name == "Units") {
            Some(at) => shown.insert(at + 1, ("Dimension Properties", measured)),
            None => shown.push(("Dimension Properties", measured)),
        }
    }
    if let [Picked { item: ItemRef::PcbTable(_), .. }] = items {
        for (_, prop) in &mut shown {
            prop.label = match prop.name.as_str() {
                "Position X" => Some("Table origin X".into()),
                "Position Y" => Some("Table origin Y".into()),
                "Start X" => Some("Cursor start X".into()),
                "Start Y" => Some("Cursor start Y".into()),
                _ => continue,
            };
        }
    }
    if kinds.len() == 1 && matches!(kinds[0], properties::Kind::PcbTableCell | properties::Kind::SchTableCell) {
        let (table, style): (Vec<_>, Vec<_>) = shown.into_iter().partition(|(group, p)| *group == "Table" || matches!(p.name.as_str(), "Text" | "Locked"));
        return [("Table", table), ("Text style", style)].into_iter().filter(|(_, rows)| !rows.is_empty())
            .map(|(title, rows)| PropertyGroup { title: title.into(), props: rows.into_iter().map(|(_, p)| p).collect() }).collect();
    }
    let fields = field_rows(items);
    if !fields.is_empty() && !group_order.contains(&FIELDS) {
        group_order.push(FIELDS);
    }
    shown.extend(fields.into_iter().map(|row| (FIELDS, row)));
    let pins = pin_rows(items);
    if !pins.is_empty() {
        group_order.push(PINS);
        shown.extend(pins.into_iter().map(|row| (PINS, row)));
    }
    group_order
        .into_iter()
        .filter_map(|group| {
            let props: Vec<Property> = shown.iter().filter(|(g, _)| *g == group).map(|(_, p)| p.clone()).collect();
            let title = if group.is_empty() { BASIC_PROPERTIES } else { group };
            (!props.is_empty()).then(|| PropertyGroup { title: title.into(), props })
        })
        .collect()
}

fn measured_row(dimension: &Dimension) -> Option<Property> {
    let vector = dimension.end - dimension.start;
    let measured = match dimension.kind {
        DimensionKind::Aligned { .. } | DimensionKind::Radial { .. } => (f64::from(vector.x).powi(2) + f64::from(vector.y).powi(2)).sqrt(),
        DimensionKind::Orthogonal { vertical: true, .. } => f64::from(vector.y.abs()),
        DimensionKind::Orthogonal { vertical: false, .. } => f64::from(vector.x.abs()),
        DimensionKind::Leader { .. } | DimensionKind::Center => return None,
    };
    if measured <= 0.0 {
        return None;
    }
    Some(Property { name: "Measured".into(), label: None, value: PropValue::Text(format!("{} in \u{b7} {} mm", fixed(measured / 25_400_000.0, 4), fixed(measured / 1_000_000.0, 4))), edit: Edit::ReadOnly(None) })
}

const FIELDS: &str = "Fields";
const PINS: &str = "Pins";
const SHEET_PIN: &str = "Sheet Pin";

pub const PIN_NAME: &str = "Name";
pub const PIN_SHAPE: &str = "Shape";
pub const PIN_TEXT_SIZE: &str = "Text Size";
pub const PIN_FONT: &str = "Font";
pub const PIN_BOLD: &str = "Bold";
pub const PIN_ITALIC: &str = "Italic";
pub const PIN_COLOR: &str = "Color";

pub const PIN_SHAPES: [&str; 5] = ["input", "output", "bidirectional", "tri_state", "passive"];

fn sheet_pin_rows(pin: &kelvin_engine::sch::sheet::SheetPin) -> Vec<Property> {
    use kelvin_engine::sch::label::LabelShape;
    let shape = match pin.shape {
        LabelShape::Input => 0,
        LabelShape::Output => 1,
        LabelShape::Bidi => 2,
        LabelShape::TriState => 3,
        _ => 4,
    };
    let shapes = kelvin_engine::properties::enums::LABEL_SHAPE;
    let label = shapes.iter().find(|(value, _)| *value == shape).map_or_else(String::new, |(_, label)| (*label).to_owned());
    vec![
        Property { name: PIN_NAME.into(), label: None, value: PropValue::Text(unescape_string(&pin.text.text)), edit: Edit::Field },
        Property { name: PIN_SHAPE.into(), label: None, value: PropValue::Text(label), edit: Edit::Choice { list: ChoiceList::Fixed(shapes), current: Some(shape) } },
        Property {
            name: PIN_FONT.into(),
            label: None,
            value: PropValue::Text(if pin.text.font.is_empty() { "Default Font".to_owned() } else { pin.text.font.clone() }),
            edit: Edit::Choice { list: ChoiceList::SchematicFonts, current: kelvin_engine::font::font_choices(true).iter().position(|name| *name == if pin.text.font.is_empty() { "Default Font" } else { pin.text.font.as_str() }).map(|at| at as i32) },
        },
        Property { name: PIN_TEXT_SIZE.into(), label: None, value: PropValue::Distance { iu: i64::from(pin.text.size.y), schematic: true, area: false }, edit: Edit::Field },
        Property { name: PIN_BOLD.into(), label: None, value: PropValue::Flag(pin.text.bold), edit: Edit::Toggle },
        Property { name: PIN_ITALIC.into(), label: None, value: PropValue::Flag(pin.text.italic), edit: Edit::Toggle },
        Property { name: PIN_COLOR.into(), label: None, value: color_value(Color4d::new(pin.text.color.r, pin.text.color.g, pin.text.color.b, pin.text.color.a)), edit: Edit::Color },
    ]
}

pub const HIERARCHICAL_PATH: &str = "Hierarchical path";
pub const EXCLUDE_FROM_SIM: &str = "Exclude From Simulation";

fn excluded_from_sim(item: &Picked) -> Option<bool> {
    match item.item {
        ItemRef::SchText(text) => Some(text.excluded_from_sim),
        ItemRef::SchTextBox(text_box) if item.cx().cell_column_width == 0 => Some(text_box.excluded_from_sim),
        _ => None,
    }
}

pub fn is_text_exclusion_row(name: &str, items: &[Picked]) -> bool {
    name == EXCLUDE_FROM_SIM && !items.is_empty() && items.iter().all(|item| excluded_from_sim(item).is_some())
}

pub fn text_exclusion_row(items: &[Picked]) -> Option<Property> {
    let states: Vec<bool> = items.iter().map(excluded_from_sim).collect::<Option<_>>()?;
    let first = *states.first()?;
    let value = if states.iter().all(|state| *state == first) { PropValue::Flag(first) } else { PropValue::Mixed };
    Some(Property { name: EXCLUDE_FROM_SIM.into(), label: None, value, edit: Edit::Toggle })
}

pub fn sheet_hierarchical_path(items: &[Picked], schematic: &kelvin_engine::sch::hierarchy::Schematic, text_vars: &std::collections::BTreeMap<String, String>, open_sheet: usize) -> Option<Property> {
    let [Picked { item: ItemRef::SchSheet(sheet), .. }] = items else { return None };
    let resolver = kelvin_engine::sch::connectivity::design::Design::new(schematic, Vec::new(), text_vars.clone());
    let path = resolver.path_human_readable_with_file_name(open_sheet) + &resolver.field_shown_text(sheet.name(), open_sheet);
    Some(Property { name: HIERARCHICAL_PATH.into(), label: None, value: PropValue::Text(path), edit: Edit::ReadOnly(None) })
}

fn has_alternates(item: &Picked) -> bool {
    let ItemRef::SchSymbol(symbol) = &item.item else { return false };
    let Some(part) = item.cx().part else { return false };
    symbol.pins.iter().any(|pin| matches!(pin.lib_pin.and_then(|index| part.items.get(index)), Some(LibItem::Pin(lib_pin)) if !lib_pin.alternates.is_empty()))
}

pub fn item_actions(items: &[Picked]) -> Vec<ItemAction> {
    match items {
        [one] if matches!(one.item, ItemRef::SchSymbol(_)) => {
            let mut actions = vec![ItemAction::UpdateFromLibrary, ItemAction::Change, ItemAction::EditSymbol, ItemAction::EditLibrarySymbol, ItemAction::SimulationModel, ItemAction::FieldProperties];
            actions.extend(has_alternates(one).then_some(ItemAction::PinAlternates));
            actions
        }
        [one] if matches!(one.item, ItemRef::SchSheet(_)) => vec![ItemAction::FieldProperties, ItemAction::PageNumber],
        [one] if matches!(one.item, ItemRef::SchLabel(_)) => vec![ItemAction::FieldProperties, ItemAction::SyntaxHelp],
        [one] if matches!(one.item, ItemRef::SchText(_) | ItemRef::SchSheetPin(_)) => vec![ItemAction::SyntaxHelp],
        [one] if matches!(one.item, ItemRef::Zone(zone) if !zone.is_rule_area) => vec![ItemAction::ZoneProperties],
        [one] if matches!(one.item, ItemRef::Zone(zone) if zone.is_rule_area) => vec![ItemAction::RuleAreaProperties],
        [one] if matches!(one.item, ItemRef::Footprint(_)) => vec![ItemAction::FootprintProperties],
        [one] if matches!(one.item, ItemRef::Pad(_)) => vec![ItemAction::PadProperties],
        [one] if matches!(one.item, ItemRef::PcbTable(_)) => vec![ItemAction::TableProperties],
        [one] if matches!(one.item, ItemRef::SchBitmap(_) | ItemRef::ReferenceImage(_)) => vec![ItemAction::ImageProperties],
        [one] if matches!(one.item, ItemRef::SchTextBox(_)) && one.cx().cell_column_width > 0 => vec![ItemAction::TableProperties],
        [one] if matches!(one.item, ItemRef::SchTextBox(_)) => vec![ItemAction::SyntaxHelp],
        [..] if !items.is_empty() && items.iter().all(|item| matches!(item.item, ItemRef::Track(_) | ItemRef::Via(_))) => vec![ItemAction::TrackViaProperties],
        [_, _, ..] if items.iter().all(|item| matches!(item.item, ItemRef::Footprint(_))) => vec![ItemAction::ChangeFootprints],
        _ => Vec::new(),
    }
}

fn pin_rows(items: &[Picked]) -> Vec<Property> {
    let [Picked { item: ItemRef::SchSymbol(symbol), .. }] = items else { return Vec::new() };
    let Some(part) = items[0].cx().part.filter(|part| !part.is_multi_body_style()) else { return Vec::new() };
    let mut pins: Vec<_> = symbol.pins.iter().collect();
    pins.sort_by(|a, b| pin_numbers::compare(&a.number, &b.number).cmp(&0));
    pins.into_iter()
        .map(|pin| {
            let lib_pin = pin.lib_pin.and_then(|index| match part.items.get(index) {
                Some(LibItem::Pin(lib_pin)) => Some(lib_pin),
                _ => None,
            });
            let alternates = lib_pin.filter(|lib_pin| !lib_pin.alternates.is_empty());
            let shown = match alternates {
                Some(lib_pin) if pin.alt.is_empty() => &lib_pin.name,
                Some(_) => &pin.alt,
                None => &pin.base_name,
            };
            let mut reason = lib_pin.map(|lib_pin| format!("Electrical type: {}. Graphic style: {}.", pin_type_text(lib_pin.kind), pin_shape_text(lib_pin.shape)));
            if let Some(lib_pin) = alternates {
                let names: Vec<&str> = std::iter::once(lib_pin.name.as_str()).chain(lib_pin.alternates.keys().map(String::as_str)).collect();
                let note = format!("Alternates: {}. Choose one with Pin alternates.", names.join(", "));
                reason = Some(reason.map_or(note.clone(), |reason| format!("{reason} {note}")));
            }
            let shown_name = unescape_string(&shown);
            let value = if shown_name.is_empty() || shown_name == "~" { "(no name)".to_owned() } else { shown_name };
            Property { name: format!("Pin {}", pin.number), label: None, value: PropValue::Text(value), edit: Edit::ReadOnly(reason) }
        })
        .collect()
}

fn fields_of(item: &ItemRef) -> Option<Vec<(String, String)>> {
    let schematic = |fields: &[kelvin_engine::sch::field::Field], parent| fields.iter().filter(|f| !f.private).map(|f| (f.canonical_name(parent).to_owned(), f.text.text.clone())).collect();
    Some(match item {
        ItemRef::Footprint(footprint) => footprint.fields.iter().map(|f| (f.name(), f.text.base.text.clone())).collect(),
        ItemRef::SchSymbol(symbol) => schematic(&symbol.fields, FieldParent::Symbol),
        ItemRef::SchSheet(sheet) => schematic(&sheet.fields, FieldParent::Sheet),
        _ => return None,
    })
}

fn field_rows(items: &[Picked]) -> Vec<Property> {
    let Some(first) = items.first() else { return Vec::new() };
    let kind = first.item.kind();
    let per_item: Option<Vec<Vec<(String, String)>>> = items.iter().map(|p| if p.item.kind() == kind { fields_of(&p.item) } else { None }).collect();
    let Some(per_item) = per_item else { return Vec::new() };
    let footprint = matches!(first.item, ItemRef::Footprint(_));
    let named: BTreeSet<&String> = per_item.iter().flatten().map(|(name, _)| name).collect();
    let names = footprint.then(|| "Value".to_owned()).into_iter().chain(named.into_iter().filter(|n| !footprint || n.as_str() != "Value").cloned());
    names
        .filter(|name| properties::find(kind, name).is_none() && per_item.iter().all(|fields| fields.iter().any(|(n, _)| n == name)))
        .map(|name| {
            let mut texts = per_item.iter().map(|fields| fields.iter().find(|(n, _)| *n == name).map(|(_, text)| text));
            let first = texts.next().flatten();
            let value = match first {
                Some(text) if texts.all(|t| t == Some(text)) => PropValue::Text(unescape_string(text)),
                _ => PropValue::Mixed,
            };
            Property { name, label: None, value, edit: Edit::Field }
        })
        .collect()
}

type Named = [(Kind, Vec<Listed>)];

fn descriptors(named: &Named, kind: Kind) -> &[Listed] {
    named.iter().find(|(k, _)| *k == kind).map_or(&[], |(_, list)| list.as_slice())
}

fn common_value(items: &[Picked], prop: &Prop, named: &Named, board: Option<&Board>, origin: Option<OriginTransforms>) -> Option<(PropValue, Option<Value>)> {
    let mut common: Option<Value> = None;
    let first = items.first()?.cx();
    let mut mixed = false;
    for picked in items {
        let cx = picked.cx();
        let list = descriptors(named, picked.item.kind());
        let own = properties::find_in(&cx, &picked.item, list)?;
        if own.prop.is_hidden_from(HIDE_PROPERTIES_MANAGER) || own.prop.is_hidden_from(HIDE_DESIGN_EDITORS) || choices(own.prop) != choices(prop) {
            return None;
        }
        match properties::get_named(&cx, &picked.item, prop.name, list) {
            Ok(value) if common.as_ref().is_some_and(|c| *c != value) => mixed = true,
            Ok(value) => common = Some(value),
            Err(PropError::NotAvailable | PropError::NoSuchProperty(_)) => return None,
            Err(_) => return Some((PropValue::Unavailable, None)),
        }
    }
    if mixed { return Some((PropValue::Mixed, None)) }
    let value = common?;
    Some((shown(prop, value.clone(), &first, board, board.is_none(), origin), Some(value)))
}

pub fn choice_label(list: &'static [(i32, &'static str)], label: &str) -> String {
    if std::ptr::eq(list.as_ptr(), kelvin_engine::properties::enums::SYMBOL_ORIENTATION_PROP.as_ptr()) { format!("{label}\u{b0}") } else { label.to_owned() }
}

fn choices(prop: &Prop) -> Option<Choices> {
    match prop.kind {
        ValueKind::Enum(Choices::FootprintLayers) => Some(Choices::AllLayers),
        ValueKind::Enum(choices) => Some(choices),
        _ => None,
    }
}

fn edit_of(items: &[Picked], prop: &'static Prop, named: &Named, value: &PropValue, current: Option<Value>, board: Option<&Board>) -> Edit {
    if *value == PropValue::Unavailable {
        return Edit::ReadOnly(Some("Kelvin cannot read this property yet.".into()));
    }
    let mut copper = false;
    for picked in items {
        let cx = picked.cx();
        let kind = picked.item.kind();
        let (Some(listed), Some(class)) = (properties::find_in(&cx, &picked.item, descriptors(named, kind)), properties::class_of(kind)) else {
            return Edit::ReadOnly(None);
        };
        copper |= properties::layer_limit(listed.owner.name, listed.prop.name) == Some(properties::LayerLimit::EnabledCopper);
        let accessor = accessor_of(&listed);
        if !listed.prop.read_only && accessor.is_some_and(|a| a.set.is_none()) {
            return Edit::ReadOnly(Some("Kelvin cannot set this property yet.".into()));
        }
        if listed.prop.read_only || !is_writable(class, &listed, &cx, &picked.item) {
            return Edit::ReadOnly(None);
        }
        if accessor.is_some_and(|a| !a.incomplete.is_empty() && !(board.is_some() && kelvin_engine::core::board_property_completed(picked.item.kind(), prop.name))) {
            return Edit::ReadOnly(Some("Kelvin cannot set this property yet.".into()));
        }
    }
    let current = current.as_ref().and_then(Value::as_int);
    match (prop.kind, prop.display) {
        (_, Display::Net) | (ValueKind::Enum(Choices::Nets), _) => Edit::Choice { list: ChoiceList::Nets, current },
        (ValueKind::Enum(Choices::Fixed([solid_and_hatch @ .., _])), _) if prop.name == "Fill Mode" && board.is_some_and(|board| board.kicad11.is_none()) => {
            Edit::Choice { list: ChoiceList::Fixed(solid_and_hatch), current }
        }
        (ValueKind::Enum(Choices::Fixed(list)), _) => Edit::Choice { list: ChoiceList::Fixed(list), current },
        (ValueKind::Enum(Choices::AllLayers), _) => Edit::Choice { list: ChoiceList::Layers { copper }, current },
        (ValueKind::Enum(Choices::FootprintLayers), _) => Edit::Choice { list: ChoiceList::Sides, current },
        (ValueKind::Enum(Choices::Dynamic), _) => Edit::ReadOnly(Some("Kelvin has no list of fonts yet.".into())),
        (ValueKind::Bool, _) => Edit::Toggle,
        (ValueKind::Color, _) => Edit::Color,
        _ => Edit::Field,
    }
}

fn number(value: &Value) -> Option<f64> {
    match *value {
        Value::Int(v) | Value::Enum(v) => Some(f64::from(v)),
        Value::OptInt(v) => v.map(f64::from),
        Value::Long(v) => Some(v as f64),
        Value::Uint(v) => Some(f64::from(v)),
        Value::Double(v) | Value::Angle(v) => Some(v),
        Value::OptDouble(v) => v,
        _ => None,
    }
}

fn text(value: String) -> PropValue {
    PropValue::Text(value)
}

fn shown(prop: &Prop, value: Value, cx: &Cx, board: Option<&Board>, schematic: bool, origin: Option<OriginTransforms>) -> PropValue {
    let Some(n) = number(&value) else { return default(prop.kind, value, cx, board) };
    match prop.display {
        Display::Coord => PropValue::Distance { iu: origin.map_or(n, |origin| origin.to_display(n, prop.coord)).round() as i64, schematic, area: false },
        Display::Size => PropValue::Distance { iu: n.round() as i64, schematic, area: false },
        Display::Area => PropValue::Distance { iu: n.round() as i64, schematic, area: true },
        Display::Time => PropValue::Time { iu: n.round() as i64 },
        Display::Degree | Display::Decidegree if matches!(value, Value::Angle(_)) => text(super::model::angle_text(n)),
        Display::Degree => text(super::model::angle_text(n)),
        Display::Decidegree => text(super::model::angle_text(n / 10.0)),
        Display::Ratio => text(format_g(n, 6)),
        Display::Net => text(cx.nets.get(n as usize).map(|net| super::net_name::display_net(net)).unwrap_or_default()),
        Display::Default => default(prop.kind, value, cx, board),
    }
}

fn default(kind: ValueKind, value: Value, cx: &Cx, board: Option<&Board>) -> PropValue {
    match (kind, value) {
        (ValueKind::Enum(Choices::AllLayers | Choices::FootprintLayers), Value::Enum(v)) => {
            PropValue::Layer { id: v, name: board.map_or_else(|| layer_name(v), |b| b.layer_name(PcbLayerId(v))) }
        }
        (ValueKind::Enum(choices), Value::Enum(v)) => text(match choices {
            Choices::Fixed(list) => list.iter().find(|(c, _)| *c == v).map_or_else(|| v.to_string(), |(_, label)| choice_label(list, label)),
            Choices::Nets => cx.nets.get(v as usize).map(|net| super::net_name::display_net(net)).unwrap_or_default(),
            _ => v.to_string(),
        }),
        (_, Value::Bool(b)) => PropValue::Flag(b),
        (_, Value::Str(s)) => text(unescape_string(&s)),
        (_, Value::Color(c)) => color_value(Color4d::new(c.r, c.g, c.b, c.a)),
        (_, Value::Double(v) | Value::OptDouble(Some(v))) => text(trimmed(v)),
        (_, Value::OptInt(None) | Value::OptDouble(None)) => text(String::new()),
        (_, Value::Int(v) | Value::Enum(v) | Value::OptInt(Some(v))) => text(v.to_string()),
        (_, Value::Long(v)) => text(v.to_string()),
        (_, Value::Uint(v)) => text(v.to_string()),
        (_, Value::Angle(v)) => text(super::model::angle_text(v)),
    }
}

fn color_value(color: Color4d) -> PropValue {
    let w = color.to_colour();
    let unset = color.r == 0.0 && color.g == 0.0 && color.b == 0.0 && color.a == 0.0;
    PropValue::Color { css: if unset { "Default".to_owned() } else { color.to_css_string() }, hex: format!("#{:02x}{:02x}{:02x}{:02x}", w.red, w.green, w.blue, w.alpha) }
}

pub fn trimmed(v: f64) -> String {
    let text = format!("{v:.6}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

