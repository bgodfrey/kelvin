use std::collections::HashMap;
use std::path::PathBuf;

use crate::core::sch_item::{move_item, position};
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::sch::bounding_box::{self as bounds, DrawingSettings};
use crate::sch::common::KiidPath;
use crate::sch::eeschema_helpers::LoadedSchematic;
use crate::sch::field::{Field, FieldId};
use crate::sch::items::LineLayer;
use crate::sch::label::{Label, LabelKind};
use crate::sch::screen::{SchItem, Screen};
use crate::sch::sheet::{Sheet, SheetPin};
use crate::sch::symbol::{Symbol, Transform};

use super::identity::{anonymous_item, paired, written, SCHEMATIC_UUIDS_SINCE};
use super::schematic_nets::net_changes;
use super::{Change, Diff, DiffError, ItemKind, Motion, Property, SheetPair, Status, SCHEMATIC_IU_PER_MM};

pub(super) struct Sheets<'a> {
    pub loaded: &'a LoadedSchematic,
    settings: DrawingSettings,
}

impl<'a> Sheets<'a> {
    pub(super) fn new(loaded: &'a LoadedSchematic) -> Sheets<'a> {
        let settings = loaded.project.as_ref().map_or_else(DrawingSettings::default, |project| DrawingSettings::from_project(|key| project.get(key).and_then(|value| value.as_f64())));
        Sheets { loaded, settings }
    }

    pub fn screen(&self, index: usize) -> &'a Screen {
        &self.loaded.schematic.screens[index].screen
    }

    fn relative(&self, screen: usize) -> PathBuf {
        let file = &self.loaded.schematic.screens[screen].file;
        file.strip_prefix(&self.loaded.project_dir).map_or_else(|_| file.clone(), |path| path.to_path_buf())
    }

    fn paths(&self, screen: usize) -> impl Iterator<Item = &'a KiidPath> {
        self.loaded.schematic.hierarchy.iter().filter(move |sheet| sheet.screen == screen).map(|sheet| &sheet.path)
    }

    pub(super) fn reference(&self, screen: usize, symbol: &Symbol) -> String {
        self.paths(screen)
            .find_map(|path| symbol.instance(path))
            .map(|instance| instance.reference.clone())
            .filter(|reference| !reference.is_empty())
            .unwrap_or_else(|| field_text(symbol, FieldId::Reference).to_string())
    }

    pub fn area(&self, screen: usize, item: &SchItem) -> Option<Box2I> {
        let settings = &self.settings;
        let shown = |field: &Field| field.text.text.clone();
        let area = match item {
            SchItem::Symbol(symbol) => {
                let lib = self.screen(screen).lib_symbols.get(&symbol.sch_symbol_library_name());
                bounds::symbol_bbox(symbol, lib, settings.max_error, &shown)
            }
            SchItem::Sheet(sheet) => bounds::sheet_bbox(sheet, settings, &shown),
            SchItem::Line(line) => bounds::line_bbox(line, settings),
            SchItem::Junction(junction) => bounds::junction_bbox(junction, settings),
            SchItem::NoConnect(no_connect) => bounds::no_connect_bbox(no_connect, settings),
            SchItem::BusEntry(entry) => bounds::bus_entry_bbox(entry, settings),
            SchItem::Bitmap(bitmap) => bounds::bitmap_bbox(bitmap),
            SchItem::Shape(shape) => bounds::shape_bbox(shape, settings.max_error),
            SchItem::RuleArea(area) => bounds::shape_bbox(&area.polyline, settings.max_error),
            SchItem::Text(text) => bounds::text_bbox(&text.text, &text.text.text),
            SchItem::TextBox(text_box) => bounds::text_box_bbox(text_box, settings.max_error),
            SchItem::Table(table) => bounds::table_bbox(table, settings.max_error),
            SchItem::Label(label) => bounds::label_bbox(label, &label.text.text, settings, &shown),
            SchItem::Group(_) => return None,
        };
        Some(area)
    }
}

fn pair_sheets(before: &Sheets, after: &Sheets) -> Vec<SheetPair> {
    let (a, b) = (&after.loaded.schematic, &before.loaded.schematic);
    let mut partner: Vec<Option<usize>> = vec![None; a.screens.len()];
    let mut taken = vec![false; b.screens.len()];
    let mut join = |partner: &mut Vec<Option<usize>>, new: usize, old: usize| {
        if partner[new].is_none() && !taken[old] {
            partner[new] = Some(old);
            taken[old] = true;
        }
    };
    for (new, old) in a.top_levels.iter().zip(&b.top_levels) {
        join(&mut partner, new.screen, old.screen);
    }
    for new in 0..a.screens.len() {
        if let Some(old) = (0..b.screens.len()).find(|&old| before.relative(old) == after.relative(new)) {
            join(&mut partner, new, old);
        }
    }
    for new in 0..a.screens.len() {
        if let Some(old) = (0..b.screens.len()).find(|&old| before.screen(old).uuid == after.screen(new).uuid) {
            join(&mut partner, new, old);
        }
    }
    let mut order: Vec<usize> = Vec::new();
    for sheet in &a.hierarchy {
        if !order.contains(&sheet.screen) {
            order.push(sheet.screen);
        }
    }
    order.extend((0..a.screens.len()).filter(|screen| !a.hierarchy.iter().any(|sheet| sheet.screen == *screen)));
    let pair = |file: PathBuf, before: Option<usize>, after: Option<usize>| {
        let title = file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        SheetPair { file, title, before, after }
    };
    let mut pairs: Vec<SheetPair> = order.into_iter().map(|new| pair(after.relative(new), partner[new], Some(new))).collect();
    pairs.extend((0..b.screens.len()).filter(|&old| !taken[old]).map(|old| pair(before.relative(old), Some(old), None)));
    pairs
}

pub(super) fn field_text(symbol: &Symbol, id: FieldId) -> &str {
    symbol.fields.iter().find(|field| field.id == id).map_or("", |field| field.text.text.as_str())
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn compare(props: &mut Vec<Property>, name: &str, before: &str, after: &str) {
    if before != after {
        props.push(Property::new(name, before, after));
    }
}

fn flag(props: &mut Vec<Property>, name: &str, before: bool, after: bool) {
    compare(props, name, yes_no(before), yes_no(after));
}

fn mirrored(transform: &Transform) -> bool {
    transform.x1 * transform.y2 - transform.y1 * transform.x2 < 0
}

fn heading(transform: &Transform) -> f64 {
    f64::from(-transform.x2).atan2(f64::from(transform.x1)).to_degrees()
}

fn normalised_turn(turn: f64) -> f64 {
    let turn = turn.rem_euclid(360.0);
    if turn > 180.0 { turn - 360.0 } else { turn }
}

fn symbol_description(symbol: &Symbol) -> String {
    [field_text(symbol, FieldId::Value), symbol.lib_id.item_name.as_str()]
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

fn symbol_name(reference: &str, symbol: &Symbol) -> String {
    if reference.starts_with('#') { format!("{} power symbol", field_text(symbol, FieldId::Value)) } else { reference.to_string() }
}

fn field_style(field: &Field) -> (bool, [i32; 2], i32, bool, bool, &str) {
    (field.show_name, [field.text.size.x, field.text.size.y], field.text.thickness, field.text.bold, field.text.italic, field.text.font.as_str())
}

fn field_changes(props: &mut Vec<Property>, before: &Symbol, after: &Symbol) {
    let reoriented = before.transform != after.transform;
    let delta = after.position - before.position;
    let find = |symbol: &'_ Symbol, name: &str| symbol.fields.iter().position(|field| field.display_name() == name);
    for field in &before.fields {
        let name = field.display_name();
        let Some(at) = find(after, &name) else {
            props.push(Property::new(format!("field {name}"), field.text.text.clone(), ""));
            continue;
        };
        let now = &after.fields[at];
        match field.id {
            FieldId::Reference => {}
            FieldId::Value => compare(props, "value", &field.text.text, &now.text.text),
            FieldId::Footprint => compare(props, "footprint", &field.text.text, &now.text.text),
            _ => compare(props, &format!("field {name}"), &field.text.text, &now.text.text),
        }
        if field.text.visible != now.text.visible {
            props.push(Property::new(format!("{name} text {}", if now.text.visible { "shown" } else { "hidden" }), "", ""));
        } else if !reoriented && now.text.visible && (now.text.pos != field.text.pos + delta || now.text.angle != field.text.angle) {
            props.push(Property::new(format!("{name} text moved"), "", ""));
        } else if !reoriented && now.text.visible && (field_style(field) != field_style(now) || field.text.h_align != now.text.h_align || field.text.v_align != now.text.v_align) {
            props.push(Property::new(format!("{name} text restyled"), "", ""));
        }
    }
    for field in &after.fields {
        let name = field.display_name();
        if find(before, &name).is_none() {
            props.push(Property::new(format!("field {name}"), "", field.text.text.clone()));
        }
    }
}

fn plain(symbol: &Symbol) -> Symbol {
    let mut symbol = symbol.clone();
    symbol.uuid = Kiid::NIL;
    symbol.instances.clear();
    symbol.prefix.clear();
    symbol.fields_autoplaced = false;
    symbol.fields.sort_by_key(Field::ordinal);
    for pin in &mut symbol.pins {
        pin.uuid = Kiid::NIL;
        pin.lib_pin = None;
        pin.base_name.clear();
    }
    symbol.pins.sort_by(|a, b| a.number.cmp(&b.number));
    symbol
}

struct Pairing<'a, 'b> {
    before: &'b Sheets<'a>,
    after: &'b Sheets<'a>,
    old: usize,
    new: usize,
    sheet: usize,
}

impl Pairing<'_, '_> {
    fn symbol(&self, was: &Symbol, is: &Symbol) -> Option<Change> {
        let (old_reference, new_reference) = (self.before.reference(self.old, was), self.after.reference(self.new, is));
        let mut props = Vec::new();
        compare(&mut props, "reference", &old_reference, &new_reference);
        for path in self.after.paths(self.new) {
            if let (Some(a), Some(b)) = (was.instance(path), is.instance(path)) {
                if a.reference != b.reference && !(a.reference == old_reference && b.reference == new_reference) {
                    props.push(Property::new("reference in another sheet instance", a.reference.clone(), b.reference.clone()));
                }
                compare(&mut props, "unit", &a.unit.to_string(), &b.unit.to_string());
                if a.variants != b.variants {
                    props.push(Property::new("variants", "", ""));
                }
            }
        }
        props.dedup();
        let (old_lib, new_lib) = (was.lib_id.format(), is.lib_id.format());
        compare(&mut props, "library symbol", &old_lib, &new_lib);
        if old_lib == new_lib {
            let definition = |sheets: &Sheets, screen: usize, symbol: &Symbol| sheets.screen(screen).lib_symbols.get(&symbol.sch_symbol_library_name()).cloned();
            if let (Some(a), Some(b)) = (definition(self.before, self.old, was), definition(self.after, self.new, is))
                && a != b
            {
                props.push(Property::new("symbol definition updated", "", ""));
            }
        }
        compare(&mut props, "body style", &was.body_style.to_string(), &is.body_style.to_string());
        flag(&mut props, "DNP", was.dnp, is.dnp);
        flag(&mut props, "excluded from BOM", was.excluded_from_bom, is.excluded_from_bom);
        flag(&mut props, "excluded from board", was.excluded_from_board, is.excluded_from_board);
        flag(&mut props, "excluded from position files", was.excluded_from_pos_files, is.excluded_from_pos_files);
        flag(&mut props, "excluded from simulation", was.excluded_from_sim, is.excluded_from_sim);
        for pin in &was.pins {
            if let Some(now) = is.pins.iter().find(|now| now.number == pin.number) {
                compare(&mut props, &format!("pin {} function", pin.number), &pin.alt, &now.alt);
            }
        }
        field_changes(&mut props, was, is);
        let flipped = mirrored(&was.transform) != mirrored(&is.transform);
        let turn = if flipped { 0.0 } else { normalised_turn(heading(&is.transform) - heading(&was.transform)) };
        if flipped {
            props.insert(0, Property::new("mirrored", "", ""));
        }
        let motion = (was.position != is.position || turn != 0.0).then_some(Motion { from: was.position, to: is.position, turn, flipped: false });
        if motion.is_none() && props.is_empty() {
            if plain(was) == plain(is) {
                return None;
            }
            props.push(Property::new("other symbol data", "", ""));
        }
        let status = if motion.is_some() { Status::Moved } else { Status::Changed };
        let mut change = Change::new(status, ItemKind::Symbol, symbol_name(&new_reference, is));
        change.description = symbol_description(is);
        change.motion = motion;
        change.properties = props;
        Some(change)
    }

    fn line(&self, was: &SchItem, is: &SchItem) -> Option<Change> {
        let (SchItem::Line(a), SchItem::Line(b)) = (was, is) else { return None };
        let same_run = (a.start == b.start && a.end == b.end) || (a.start == b.end && a.end == b.start);
        if same_run && a.layer == b.layer && a.stroke == b.stroke {
            return None;
        }
        let by = b.start - a.start;
        let translated = by == b.end - a.end && by != V2::ZERO && a.layer == b.layer && a.stroke == b.stroke;
        let mut change = Change::new(if translated { Status::Moved } else { Status::Changed }, line_kind(b.layer), line_name(b.layer));
        if translated {
            change.motion = Some(Motion { from: a.start, to: b.start, turn: 0.0, flipped: false });
        } else {
            let length = |start: V2, end: V2| super::millimetres(f64::from(end.x - start.x).hypot(f64::from(end.y - start.y)), SCHEMATIC_IU_PER_MM);
            compare(&mut change.properties, "length", &length(a.start, a.end), &length(b.start, b.end));
            if !same_run {
                change.properties.push(Property::new("ends moved", "", ""));
            }
            compare(&mut change.properties, "kind", line_name(a.layer), line_name(b.layer));
            if a.stroke != b.stroke {
                change.properties.push(Property::new("line style", "", ""));
            }
        }
        Some(change)
    }

    fn label(&self, a: &Label, b: &Label) -> Option<Change> {
        if a == b {
            return None;
        }
        let mut props = Vec::new();
        compare(&mut props, "name", &a.text.text, &b.text.text);
        compare(&mut props, "kind", label_kind(a.kind), label_kind(b.kind));
        if a.shape != b.shape {
            props.push(Property::new("shape", format!("{:?}", a.shape).to_lowercase(), format!("{:?}", b.shape).to_lowercase()));
        }
        if a.text.angle != b.text.angle || a.text.h_align != b.text.h_align {
            props.push(Property::new("orientation", "", ""));
        }
        if !a.fields.iter().map(|field| (field.display_name(), &field.text.text)).eq(b.fields.iter().map(|field| (field.display_name(), &field.text.text))) {
            props.push(Property::new("fields", "", ""));
        }
        let motion = (a.text.pos != b.text.pos).then_some(Motion { from: a.text.pos, to: b.text.pos, turn: 0.0, flipped: false });
        if motion.is_none() && props.is_empty() {
            props.push(Property::new("appearance", "", ""));
        }
        let status = if motion.is_some() && !props.iter().any(|p| p.name == "name") { Status::Moved } else { Status::Changed };
        let mut change = Change::new(status, ItemKind::Label, b.text.text.clone());
        change.description = label_kind(b.kind).to_string();
        change.motion = motion;
        change.properties = props;
        Some(change)
    }

    fn sheet_symbol(&self, a: &Sheet, b: &Sheet) -> Option<Change> {
        let mut props = Vec::new();
        compare(&mut props, "name", a.name(), b.name());
        compare(&mut props, "file", a.file_name(), b.file_name());
        if a.size != b.size {
            props.push(Property::new("resized", "", ""));
        }
        let by = b.position - a.position;
        let mut left: Vec<&SheetPin> = b.pins.iter().collect();
        let mut unplaced = Vec::new();
        for pin in &a.pins {
            match left.iter().position(|now| now.uuid == pin.uuid) {
                Some(at) => sheet_pin_changes(&mut props, pin, left.remove(at), by, a.size == b.size),
                None => unplaced.push(pin),
            }
        }
        for pin in unplaced {
            match left.iter().position(|now| now.text.text == pin.text.text) {
                Some(at) => sheet_pin_changes(&mut props, pin, left.remove(at), by, a.size == b.size),
                None => props.push(Property::new("sheet pin", pin.text.text.clone(), "")),
            }
        }
        for pin in left {
            props.push(Property::new("sheet pin", "", pin.text.text.clone()));
        }
        flag(&mut props, "DNP", a.dnp, b.dnp);
        flag(&mut props, "excluded from BOM", a.excluded_from_bom, b.excluded_from_bom);
        flag(&mut props, "excluded from board", a.excluded_from_board, b.excluded_from_board);
        flag(&mut props, "excluded from simulation", a.excluded_from_sim, b.excluded_from_sim);
        for field in a.fields.iter().filter(|field| !matches!(field.id, FieldId::SheetName | FieldId::SheetFilename)) {
            let now = b.fields.iter().find(|now| now.display_name() == field.display_name());
            compare(&mut props, &format!("field {}", field.display_name()), &field.text.text, now.map_or("", |now| now.text.text.as_str()));
        }
        let motion = (a.position != b.position).then_some(Motion { from: a.position, to: b.position, turn: 0.0, flipped: false });
        if motion.is_none() && props.is_empty() {
            if plain_sheet(a) == plain_sheet(b) {
                return None;
            }
            props.push(Property::new("appearance", "", ""));
        }
        let mut change = Change::new(if motion.is_some() { Status::Moved } else { Status::Changed }, ItemKind::Sheet, b.name());
        change.motion = motion;
        change.properties = props;
        Some(change)
    }

    fn plain_item(&self, was: &SchItem, is: &SchItem) -> Option<Change> {
        let (old, new) = (anonymous_item(was), anonymous_item(is));
        if old == new {
            return None;
        }
        let kind = item_kind(is);
        let mut change = Change::new(Status::Changed, kind, item_name(is));
        if let (Some(from), Some(to)) = (position(was), position(is))
            && from != to
        {
            let mut moved = old;
            move_item(&mut moved, to - from);
            if moved == new {
                change.status = Status::Moved;
                change.motion = Some(Motion { from, to, turn: 0.0, flipped: false });
                return Some(change);
            }
        }
        match (was, is) {
            (SchItem::Text(a), SchItem::Text(b)) => compare(&mut change.properties, "text", &a.text.text, &b.text.text),
            (SchItem::TextBox(a), SchItem::TextBox(b)) => compare(&mut change.properties, "text", &a.text.text, &b.text.text),
            (SchItem::Group(a), SchItem::Group(b)) => {
                compare(&mut change.properties, "name", &a.name, &b.name);
                compare(&mut change.properties, "members", &a.members.len().to_string(), &b.members.len().to_string());
            }
            _ => {}
        }
        if change.properties.is_empty() {
            change.properties.push(Property::new("appearance", "", ""));
        }
        Some(change)
    }

    fn compare(&self, was: &SchItem, is: &SchItem) -> Vec<Change> {
        let change = match (was, is) {
            (SchItem::Symbol(a), SchItem::Symbol(b)) => self.symbol(a, b),
            (SchItem::Line(_), SchItem::Line(_)) => self.line(was, is),
            (SchItem::Label(a), SchItem::Label(b)) => self.label(a, b),
            (SchItem::Sheet(a), SchItem::Sheet(b)) => self.sheet_symbol(a, b),
            _ if std::mem::discriminant(was) == std::mem::discriminant(is) => self.plain_item(was, is),
            _ => return vec![self.removed(was), self.added(is)],
        };
        change.map(|change| self.placed(change, Some(was), Some(is))).into_iter().collect()
    }

    fn placed(&self, mut change: Change, was: Option<&SchItem>, is: Option<&SchItem>) -> Change {
        change.sheet = self.sheet;
        if let Some(was) = was {
            change.before = vec![was.uuid()];
            change.before_area = self.before.area(self.old, was);
        }
        if let Some(is) = is {
            change.after = vec![is.uuid()];
            change.after_area = self.after.area(self.new, is);
        }
        change
    }

    fn one_sided(&self, sheets: &Sheets, screen: usize, status: Status, item: &SchItem) -> Change {
        let name = match item {
            SchItem::Symbol(symbol) => symbol_name(&sheets.reference(screen, symbol), symbol),
            _ => item_name(item),
        };
        let mut change = Change::new(status, item_kind(item), name);
        change.description = match item {
            SchItem::Symbol(symbol) => symbol_description(symbol),
            SchItem::Label(label) => label_kind(label.kind).to_string(),
            SchItem::Sheet(sheet) => sheet.file_name().to_string(),
            _ => String::new(),
        };
        change
    }

    fn removed(&self, item: &SchItem) -> Change {
        self.placed(self.one_sided(self.before, self.old, Status::Removed, item), Some(item), None)
    }

    fn added(&self, item: &SchItem) -> Change {
        self.placed(self.one_sided(self.after, self.new, Status::Added, item), None, Some(item))
    }
}

fn line_kind(layer: LineLayer) -> ItemKind {
    match layer {
        LineLayer::Wire => ItemKind::Wire,
        LineLayer::Bus => ItemKind::Bus,
        LineLayer::Notes => ItemKind::Graphic,
    }
}

fn line_name(layer: LineLayer) -> &'static str {
    match layer {
        LineLayer::Wire => "wire",
        LineLayer::Bus => "bus",
        LineLayer::Notes => "graphic line",
    }
}

fn label_kind(kind: LabelKind) -> &'static str {
    match kind {
        LabelKind::Local => "local label",
        LabelKind::Global => "global label",
        LabelKind::Hierarchical => "hierarchical label",
        LabelKind::Directive => "directive label",
    }
}

fn item_kind(item: &SchItem) -> ItemKind {
    match item {
        SchItem::Symbol(_) => ItemKind::Symbol,
        SchItem::Sheet(_) => ItemKind::Sheet,
        SchItem::Line(line) => line_kind(line.layer),
        SchItem::Junction(_) => ItemKind::Junction,
        SchItem::NoConnect(_) => ItemKind::NoConnect,
        SchItem::BusEntry(_) => ItemKind::BusEntry,
        SchItem::Label(_) => ItemKind::Label,
        SchItem::Text(_) | SchItem::TextBox(_) => ItemKind::Text,
        SchItem::Bitmap(_) => ItemKind::Image,
        SchItem::Shape(_) | SchItem::RuleArea(_) | SchItem::Table(_) => ItemKind::Graphic,
        SchItem::Group(_) => ItemKind::Group,
    }
}

fn quoted(text: &str) -> String {
    let line = text.lines().next().unwrap_or("");
    let short: String = line.chars().take(32).collect();
    let more = if short.len() < text.len() { "\u{2026}" } else { "" };
    format!("\u{201c}{short}{more}\u{201d}")
}

fn item_name(item: &SchItem) -> String {
    match item {
        SchItem::Sheet(sheet) => sheet.name().to_string(),
        SchItem::Line(line) => line_name(line.layer).to_string(),
        SchItem::Junction(_) => "junction".into(),
        SchItem::NoConnect(_) => "no-connect flag".into(),
        SchItem::BusEntry(_) => "bus entry".into(),
        SchItem::Label(label) => label.text.text.clone(),
        SchItem::Text(text) => format!("Text {}", quoted(&text.text.text)),
        SchItem::TextBox(text) => format!("Text box {}", quoted(&text.text.text)),
        SchItem::Bitmap(_) => "Image".into(),
        SchItem::Shape(_) => "Shape".into(),
        SchItem::RuleArea(_) => "Rule area".into(),
        SchItem::Table(_) => "Table".into(),
        SchItem::Group(group) => format!("Group {}", quoted(&group.name)),
        SchItem::Symbol(symbol) => field_text(symbol, FieldId::Reference).to_string(),
    }
}

fn plain_sheet(sheet: &Sheet) -> Sheet {
    let mut sheet = sheet.clone();
    sheet.uuid = Kiid::NIL;
    sheet.instances.clear();
    sheet.fields_autoplaced = false;
    sheet.pins.iter_mut().for_each(|pin| pin.uuid = Kiid::NIL);
    sheet.pins.sort_by(|a, b| a.text.text.cmp(&b.text.text));
    sheet
}

fn sheet_pin_changes(props: &mut Vec<Property>, was: &SheetPin, is: &SheetPin, by: V2, same_size: bool) {
    compare(props, "sheet pin renamed", &was.text.text, &is.text.text);
    if same_size && was.text.pos + by != is.text.pos {
        props.push(Property::new(format!("sheet pin {} moved", is.text.text), "", ""));
    }
    if was.shape != is.shape {
        props.push(Property::new(format!("sheet pin {} shape", is.text.text), format!("{:?}", was.shape).to_lowercase(), format!("{:?}", is.shape).to_lowercase()));
    }
}

#[derive(PartialEq, Eq, Hash)]
struct Place {
    kind: std::mem::Discriminant<SchItem>,
    ends: [Option<(i32, i32)>; 2],
}

fn place_of(item: &SchItem) -> Place {
    let at = |point: V2| Some((point.x, point.y));
    let ends = match item {
        SchItem::Line(line) => {
            let (a, b) = (at(line.start), at(line.end));
            if a <= b { [a, b] } else { [b, a] }
        }
        _ => [position(item).and_then(at), None],
    };
    Place { kind: std::mem::discriminant(item), ends }
}

fn screen_changes(pair: &Pairing, old: &[SchItem], new: &[SchItem], changes: &mut Vec<Change>, aliases: &mut HashMap<Kiid, Kiid>) {
    let filed = |sheets: &Sheets, screen: usize, item: &SchItem| written(sheets.screen(screen).version, SCHEMATIC_UUIDS_SINCE, item.uuid());
    let both_filed = |was: &SchItem, is: &SchItem| filed(pair.before, pair.old, was) && filed(pair.after, pair.new, is);
    let same = |was: &SchItem, is: &SchItem| match (was, is) {
        (SchItem::Symbol(a), SchItem::Symbol(b)) => pair.symbol(a, b).is_none(),
        (SchItem::Sheet(a), SchItem::Sheet(b)) => pair.sheet_symbol(a, b).is_none(),
        (SchItem::Line(_), SchItem::Line(_)) => pair.line(was, is).is_none(),
        _ => anonymous_item(was) == anonymous_item(is),
    };
    let mut pairs = paired(old.iter().collect(), new.iter().collect(), SchItem::uuid, place_of, place_of, same);
    for &(was, is) in &pairs.both {
        changes.extend(pair.compare(was, is));
    }
    let ids_kept = pairs.both.iter().any(|(was, is)| was.uuid() == is.uuid());
    let mut known: Vec<(&SchItem, &SchItem)> = pairs.both.iter().chain(&pairs.unchanged).copied().collect();
    let mut gone = Vec::new();
    for was in std::mem::take(&mut pairs.removed) {
        let SchItem::Symbol(a) = was else {
            gone.push(was);
            continue;
        };
        let reference = pair.before.reference(pair.old, a);
        let twin = (!reference.contains('?') && !reference.starts_with('#'))
            .then(|| pairs.added.iter().position(|is| matches!(is, SchItem::Symbol(b) if pair.after.reference(pair.new, b) == reference && b.unit == a.unit)))
            .flatten();
        let Some(at) = twin else {
            gone.push(was);
            continue;
        };
        let is = pairs.added.remove(at);
        known.push((was, is));
        let mut replaced = pair.compare(was, is);
        if ids_kept && both_filed(was, is) {
            if replaced.is_empty() {
                let mut change = Change::new(Status::Changed, ItemKind::Symbol, reference.clone());
                change.description = symbol_description(a);
                replaced.push(pair.placed(change, Some(was), Some(is)));
            }
            replaced[0].properties.push(Property::new("re-created on the sheet", "", ""));
        }
        changes.extend(replaced);
    }
    aliases.extend(known.iter().filter(|(was, is)| matches!(was, SchItem::Symbol(_) | SchItem::Sheet(_)) && was.uuid() != is.uuid()).map(|(was, is)| (was.uuid(), is.uuid())));
    changes.extend(gone.into_iter().map(|item| pair.removed(item)));
    changes.extend(pairs.added.into_iter().map(|item| pair.added(item)));
}

fn page_words(screen: &Screen) -> String {
    format!("{:?}{}", screen.page.page_type, if screen.page.portrait { " portrait" } else { "" })
}

fn sheet_setup(before: &Screen, after: &Screen, sheet: usize, title: &str, changes: &mut Vec<Change>) {
    let mut props = Vec::new();
    compare(&mut props, "title", &before.title_block.title, &after.title_block.title);
    compare(&mut props, "revision", &before.title_block.revision, &after.title_block.revision);
    compare(&mut props, "date", &before.title_block.date, &after.title_block.date);
    compare(&mut props, "company", &before.title_block.company, &after.title_block.company);
    if before.title_block.comments != after.title_block.comments {
        props.push(Property::new("title block comments", "", ""));
    }
    compare(&mut props, "page size", &page_words(before), &page_words(after));
    for mut property in props {
        property.name = format!("{title} {}", property.name);
        let mut change = Change::new(Status::Changed, ItemKind::Setup, property.name.clone());
        change.properties.push(property);
        change.sheet = sheet;
        changes.push(change);
    }
}

fn name_clusters(diff: &mut Diff, before: &Sheets, after: &Sheets) {
    let pairs = &diff.sheets;
    super::entries::disambiguate(&mut diff.entries, |entry| {
        let pair = pairs.get(entry.sheet)?;
        let centre = entry.area?.centre();
        [(after, pair.after), (before, pair.before)].into_iter().find_map(|(sheets, screen)| {
            let screen = screen?;
            sheets
                .screen(screen)
                .items
                .iter()
                .filter_map(|item| match item {
                    SchItem::Symbol(symbol) => Some((symbol.position - centre, sheets.reference(screen, symbol))),
                    _ => None,
                })
                .filter(|(_, reference)| !reference.starts_with('#') && !reference.contains('?'))
                .min_by_key(|(by, _)| i64::from(by.x).pow(2) + i64::from(by.y).pow(2))
                .map(|(_, reference)| reference)
        })
    });
}

pub fn diff_schematics(before: &LoadedSchematic, after: &LoadedSchematic) -> Result<Diff, DiffError> {
    let (before, after) = (Sheets::new(before), Sheets::new(after));
    let sheets = pair_sheets(&before, &after);
    let mut changes = Vec::new();
    let mut aliases = HashMap::new();
    for (sheet, pair) in sheets.iter().enumerate() {
        let pairing = Pairing { before: &before, after: &after, old: pair.before.unwrap_or(0), new: pair.after.unwrap_or(0), sheet };
        let old = pair.before.map_or(&[][..], |screen| &before.screen(screen).items[..]);
        let new = pair.after.map_or(&[][..], |screen| &after.screen(screen).items[..]);
        screen_changes(&pairing, old, new, &mut changes, &mut aliases);
        if let (Some(old), Some(new)) = (pair.before, pair.after) {
            let (old, new) = (before.screen(old), after.screen(new));
            if old.uuid != new.uuid {
                aliases.insert(old.uuid, new.uuid);
            }
            sheet_setup(old, new, sheet, &pair.title, &mut changes);
        }
    }
    changes.extend(net_changes(&before, &after, &sheets, &aliases)?);
    let mut diff = Diff::of(SCHEMATIC_IU_PER_MM, changes, sheets);
    name_clusters(&mut diff, &before, &after);
    Ok(diff)
}
