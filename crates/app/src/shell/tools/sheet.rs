// Port of KiCad 10.0.8 eeschema/tools/sch_selection_tool.cpp: CollectHits and its threshold, itemPassesFilter,
// GuessSelectionCandidates and the candidates of SelectMultiple, over the items of the sheet scene; with the menu text
// of GetItemDescription( aFull = false ) of the schematic item classes, which reads the raw text where KiCad shows
// text with its variables resolved.

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::common::FillType;
use kelvin_engine::sch::erc::describe::{Units, ellipsize_menu_text, pin_shape_text, pin_type_text};
use kelvin_engine::sch::field::FieldId;
use kelvin_engine::sch::items::LineLayer;
use kelvin_engine::sch::label::LabelKind;
use kelvin_engine::sch::lib_symbol::LibItem;
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::sch::shape::ShapeKind;
use kelvin_render::Scene;

use super::super::model::Units as ShownUnits;
use super::super::sheets::{Sheets, SubItem};
use super::super::{SHEET, State};
use super::filter::{Row, SHEET_ROWS};
use super::grid::Anchor;
use super::select::{Area, Candidate, Modifiers, Picked};
use super::{Editor, Moving};

const LINE_PIXELS: f64 = 6.0;

struct Hit {
    index: usize,
    pin: Option<usize>,
    field: bool,
    distance: f64,
    bounds: (V2, V2),
}

fn row(item: &SchItem) -> Row {
    match item {
        SchItem::Symbol(_) | SchItem::Sheet(_) => Row::Symbols,
        SchItem::Junction(_) => Row::Wires,
        SchItem::Line(line) if line.layer != LineLayer::Notes => Row::Wires,
        SchItem::Line(_) | SchItem::Shape(_) => Row::Graphics,
        SchItem::Text(_) | SchItem::TextBox(_) | SchItem::Table(_) => Row::Text,
        SchItem::Label(label) if label.kind != LabelKind::Directive => Row::Labels,
        SchItem::Bitmap(_) => Row::Images,
        SchItem::RuleArea(_) => Row::RuleAreas,
        _ => Row::Other,
    }
}

fn units(s: &State) -> Units {
    match s.doc.cursor.units {
        ShownUnits::Mm => Units::Mm,
        ShownUnits::Mil => Units::Mils,
        ShownUnits::Inch => Units::Inch,
    }
}

pub fn label_of(s: &State, id: Kiid) -> Option<String> {
    let schematic = s.schematic()?;
    let item = s.sheets.as_ref()?.screen(schematic).items.iter().find(|item| item.uuid() == id)?;
    Some(description(s, item))
}

fn reference_of(s: &State, symbol: &kelvin_engine::sch::symbol::Symbol) -> String {
    let shown = s.doc.components.iter().find(|c| c.symbols.iter().any(|r| r.id == symbol.uuid)).map(|c| c.reference.clone());
    shown.or_else(|| symbol.fields.iter().find(|f| f.id == FieldId::Reference).map(|f| f.text.text.clone())).unwrap_or_default()
}

fn description(s: &State, item: &SchItem) -> String {
    let units = units(s);
    let length = |a: V2, b: V2| units.message_text(f64::hypot(f64::from(b.x - a.x), f64::from(b.y - a.y)));
    match item {
        SchItem::Symbol(symbol) => {
            let reference = reference_of(s, symbol);
            let excluded = if symbol.excluded_from_sim { ", excluded from simulation" } else { "" };
            format!("Symbol {} [{}]{excluded}", ellipsize_menu_text(&reference), ellipsize_menu_text(&symbol.lib_id.item_name))
        }
        SchItem::Sheet(sheet) => format!("Hierarchical Sheet '{}'{}", sheet.field(FieldId::SheetName).map_or("", |f| f.text.text.as_str()), if sheet.excluded_from_sim { ", excluded from simulation" } else { "" }),
        SchItem::Label(label) => {
            let text = ellipsize_menu_text(&label.text.text);
            match label.kind {
                LabelKind::Local => format!("Label '{text}'"),
                LabelKind::Global => format!("Global Label '{text}'"),
                LabelKind::Hierarchical => format!("Hierarchical Label '{text}'"),
                LabelKind::Directive => "Directive Label".to_string(),
            }
        }
        SchItem::Line(line) => {
            let kind = match line.layer {
                LineLayer::Wire => "Wire",
                LineLayer::Bus => "Bus",
                LineLayer::Notes => "Graphic Line",
            };
            let direction = if line.start.x == line.end.x {
                "Vertical "
            } else if line.start.y == line.end.y {
                "Horizontal "
            } else {
                ""
            };
            format!("{direction}{kind}, length {}", length(line.start, line.end))
        }
        SchItem::Shape(shape) => match shape.kind {
            ShapeKind::Arc => format!("Arc, radius {}", length(shape.arc_center, shape.start)),
            ShapeKind::Circle => format!("Circle, radius {}", length(shape.start, shape.end)),
            ShapeKind::Rectangle => {
                let (w, h) = ((shape.start.x - shape.end.x).abs(), (shape.start.y - shape.end.y).abs());
                format!("Rectangle, width {} height {}", units.message_text(f64::from(w)), units.message_text(f64::from(h)))
            }
            ShapeKind::Poly => format!("Polyline, {} points", shape.points.len()),
            ShapeKind::Bezier => "Bezier Curve".to_string(),
            ShapeKind::Ellipse | ShapeKind::EllipseArc => {
                let name = if shape.kind == ShapeKind::Ellipse { "Ellipse" } else { "Elliptical Arc" };
                format!("{name}, {} x {}", units.message_text(f64::from(shape.ellipse.major)), units.message_text(f64::from(shape.ellipse.minor)))
            }
        },
        SchItem::BusEntry(_) => "Bus to wire entry".to_string(),
        SchItem::Junction(_) => "Junction".to_string(),
        SchItem::NoConnect(_) => "No Connect".to_string(),
        SchItem::Text(text) => format!("Graphic Text '{}'", ellipsize_menu_text(&text.text.text)),
        SchItem::TextBox(text) => format!("Text box '{}'", ellipsize_menu_text(&text.text.text)),
        SchItem::Table(table) => format!("{} Column Table", table.column_count),
        SchItem::Bitmap(_) => "Image".to_string(),
        SchItem::RuleArea(_) => "Schematic rule area".to_string(),
        SchItem::Group(group) if group.name.is_empty() => format!("Unnamed Group, {} members", group.members.len()),
        SchItem::Group(group) => format!("Group '{}', {} members", group.name, group.members.len()),
    }
}

fn pin_description(s: &State, screen: &kelvin_engine::sch::screen::Screen, item: &SchItem, id: Kiid) -> Option<String> {
    let SchItem::Symbol(symbol) = item else { return None };
    let pin = symbol.pins.iter().find(|pin| pin.uuid == id)?;
    let reference = reference_of(s, symbol);
    let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name())?;
    let LibItem::Pin(lib_pin) = lib.items.get(pin.lib_pin?)? else { return None };
    let alternate = lib_pin.alternates.get(&pin.alt).filter(|_| !pin.alt.is_empty());
    let (name, kind, shape) = alternate.map_or((&lib_pin.name, lib_pin.kind, lib_pin.shape), |alt| (&alt.name, alt.kind, alt.shape));
    let hidden = if lib_pin.visible { "Pin" } else { "Hidden pin" };
    let detail = if name.is_empty() { format!("[{}, {}]", pin_type_text(kind), pin_shape_text(shape)) } else { format!("[{name}, {}, {}]", pin_type_text(kind), pin_shape_text(shape)) };
    Some(format!("Symbol {reference} {hidden} {} {detail}", lib_pin.number))
}

fn contains((lo, hi): (V2, V2), at: V2, grow: i32) -> bool {
    at.x >= lo.x - grow && at.x <= hi.x + grow && at.y >= lo.y - grow && at.y <= hi.y + grow
}

fn box_distance((lo, hi): (V2, V2), at: V2) -> f64 {
    let dx = f64::from((lo.x - at.x).max(at.x - hi.x).max(0));
    let dy = f64::from((lo.y - at.y).max(at.y - hi.y).max(0));
    dx.hypot(dy)
}

fn center((lo, hi): (V2, V2)) -> V2 {
    V2::new(lo.x + (hi.x - lo.x) / 2, lo.y + (hi.y - lo.y) / 2)
}

pub fn point(s: &State, at: V2, pixel_threshold: f64, mods: Modifiers) -> Picked {
    let (Some(sheets), Some(schematic)) = (&s.sheets, s.schematic()) else { return Picked::default() };
    let screen = sheets.screen(schematic);
    let scene = &s.canvases[SHEET].scene;
    let grid = s.grid() as f64 / SheetEditor.nm_per_iu();
    let threshold = pixel_threshold.round().max((grid * std::f64::consts::SQRT_2 / 2.0).round());
    let mut hits: Vec<Hit> = Vec::new();
    for (h, distance) in scene.hit_test(at, threshold as i32) {
        let Some(index) = sheets.item_of(h) else { continue };
        if matches!(screen.items.get(index), Some(SchItem::Group(_))) {
            continue;
        }
        match hits.iter_mut().find(|hit| hit.index == index) {
            Some(hit) => hit.distance = hit.distance.min(distance),
            None => hits.push(Hit { index, pin: None, field: false, distance, bounds: (at, at) }),
        }
    }
    for index in 0..sheets.items.len() {
        let body = matches!(screen.items.get(index), Some(SchItem::Symbol(_) | SchItem::Sheet(_)));
        if body && !hits.iter().any(|h| h.index == index) && sheets.bounds_of(scene, index).is_some_and(|b| contains(b, at, (threshold / 2.0) as i32)) {
            hits.push(Hit { index, pin: None, field: false, distance: f64::INFINITY, bounds: (at, at) });
        }
    }
    for hit in &mut hits {
        hit.bounds = sheets.bounds_of(scene, hit.index).unwrap_or((at, at));
    }
    let pin_floor = sheets.settings.pin_symbol_size / 4;
    let pins = pin_hits(sheets, screen, scene, &hits, at, (threshold as i32).max(pin_floor));
    hits.extend(pins);
    hits.extend(field_hits(sheets, scene, at, threshold as i32));
    hits.sort_by_key(|h| (h.index, h.pin));
    let mut rejected = Vec::new();
    hits.retain(|h| {
        let r = if h.field { Row::Text } else if h.pin.is_some() { Row::Pins } else { row(&screen.items[h.index]) };
        let passes = !s.tools.select.filter.is_off(SHEET, r);
        if !passes {
            rejected.push(r);
        }
        passes
    });
    if let Some(sub) = inside_item(sheets, scene, at, (threshold / 2.0) as i32) {
        return Picked { kept: vec![sub], ..Picked::default() };
    }
    let mut hits = promoted(sheets, hits);
    if hits.is_empty() {
        return Picked { rejected, ..Picked::default() };
    }
    if mods.subtractive {
        hits.retain(|h| s.selected.contains(&sheets.items[h.index].uuid));
    }
    let mut more = Vec::new();
    if hits.len() > 1 && !mods.skip_heuristics {
        more = guess(&screen.items, &mut hits, at, LINE_PIXELS * super::per_point(s), threshold, pin_floor);
    }
    let candidate = |h: &Hit| match h.pin {
        Some(sub) => Candidate { id: sheets.subs[sub].id, label: pin_description(s, screen, &screen.items[h.index], sheets.subs[sub].id).unwrap_or_else(|| sheets.subs[sub].label.clone()), handles: sheets.subs[sub].handles.clone() },
        None => Candidate { id: sheets.items[h.index].uuid, label: description(s, &screen.items[h.index]), handles: sheets.items[h.index].handles.clone() },
    };
    Picked { kept: hits.iter().map(candidate).collect(), more: more.iter().map(candidate).collect(), rejected: Vec::new() }
}

fn inside_item(sheets: &Sheets, scene: &Scene, at: V2, grow: i32) -> Option<Candidate> {
    sheets
        .subs
        .iter()
        .filter(|sub| sub.kind != "symbol pin" && sub.kind != "symbol field")
        .find(|sub| sub.cell.or_else(|| super::super::sheets::box_of(scene, &sub.handles)).is_some_and(|bounds| contains(bounds, at, if sub.cell.is_some() { 0 } else { grow })))
        .map(|sub| Candidate { id: sub.id, label: sub.label.clone(), handles: sub.handles.clone() })
}

fn pin_hits(sheets: &Sheets, screen: &kelvin_engine::sch::screen::Screen, scene: &Scene, hits: &[Hit], at: V2, grow: i32) -> Vec<Hit> {
    let owners: Vec<(usize, &kelvin_engine::sch::symbol::Symbol)> = hits
        .iter()
        .filter_map(|hit| match screen.items.get(hit.index) {
            Some(SchItem::Symbol(symbol)) => Some((hit.index, symbol)),
            _ => None,
        })
        .collect();
    sheets
        .subs
        .iter()
        .enumerate()
        .filter(|(_, sub)| sub.kind == "symbol pin")
        .filter_map(|(sub_index, sub)| {
            let (index, _) = owners.iter().find(|(_, symbol)| symbol.pins.iter().any(|pin| pin.uuid == sub.id))?;
            let bounds = super::super::sheets::box_of(scene, &sub.handles).filter(|bounds| contains(*bounds, at, grow))?;
            Some(Hit { index: *index, pin: Some(sub_index), field: false, distance: box_distance(bounds, at), bounds })
        })
        .collect()
}

fn field_hits(sheets: &Sheets, scene: &Scene, at: V2, grow: i32) -> Vec<Hit> {
    sheets
        .subs
        .iter()
        .enumerate()
        .filter(|(_, sub)| sub.kind == "symbol field")
        .filter_map(|(sub_index, sub)| {
            let bounds = super::super::sheets::box_of(scene, &sub.handles).filter(|bounds| contains(*bounds, at, grow))?;
            Some(Hit { index: sub.owner, pin: Some(sub_index), field: true, distance: box_distance(bounds, at), bounds })
        })
        .collect()
}

fn promoted(sheets: &Sheets, hits: Vec<Hit>) -> Vec<Hit> {
    let mut out: Vec<Hit> = Vec::new();
    for hit in hits {
        if hit.pin.is_some() {
            let symbol = sheets.items[hit.index].uuid;
            if sheets.groups.promote(symbol, sheets.entered) == Some(symbol) {
                out.push(hit);
            }
            continue;
        }
        let Some(id) = sheets.groups.promote(sheets.items[hit.index].uuid, sheets.entered) else { continue };
        let Some(index) = sheets.items.iter().position(|item| item.uuid == id) else { continue };
        let bounds = sheets.groups.boxes.get(&id).copied().filter(|_| index != hit.index).unwrap_or(hit.bounds);
        match out.iter_mut().find(|found| found.index == index && found.pin.is_none()) {
            Some(found) => found.distance = found.distance.min(hit.distance),
            None => out.push(Hit { index, pin: None, field: false, distance: hit.distance, bounds }),
        }
    }
    out
}

fn exact(item: &SchItem, hit: &Hit, at: V2, line_reach: f64, pin_floor: i32) -> bool {
    if hit.field {
        return contains(hit.bounds, at, 0);
    }
    if hit.pin.is_some() {
        return contains(hit.bounds, at, pin_floor);
    }
    match item {
        SchItem::Line(_) => hit.distance <= line_reach,
        SchItem::Shape(shape) if matches!(shape.kind, ShapeKind::Poly | ShapeKind::Arc) => hit.distance <= line_reach,
        SchItem::Table(_) => false,
        SchItem::Symbol(_) | SchItem::Sheet(_) => contains(hit.bounds, at, 0),
        _ => hit.distance == 0.0,
    }
}

fn guess(items: &[SchItem], hits: &mut Vec<Hit>, at: V2, line_reach: f64, threshold: f64, pin_floor: i32) -> Vec<Hit> {
    let mut set_aside = Vec::new();
    let exact_hits: Vec<(usize, Option<usize>)> = hits.iter().filter(|h| exact(&items[h.index], h, at, line_reach, pin_floor)).map(|h| (h.index, h.pin)).collect();
    if !exact_hits.is_empty() && exact_hits.len() < hits.len() {
        let all = std::mem::take(hits);
        for h in all {
            if exact_hits.contains(&(h.index, h.pin)) { hits.push(h) } else { set_aside.push(h) }
        }
    }
    let far = f64::from(i32::MAX / 4);
    let mut closest: Option<usize> = None;
    let mut closest_dist = far;
    for (k, h) in hits.iter().enumerate() {
        let item = &items[h.index];
        let mut dominating = false;
        let dist = if exact_hits.contains(&(h.index, h.pin)) {
            match item {
                _ if h.field => h.distance,
                _ if h.pin.is_some() => {
                    closest = Some(k);
                    break;
                }
                SchItem::Junction(_) => {
                    closest = Some(k);
                    break;
                }
                SchItem::Line(_) | SchItem::Text(_) | SchItem::TextBox(_) | SchItem::Label(_) => h.distance,
                SchItem::Shape(shape) => {
                    dominating = matches!(shape.fill.kind, FillType::Outline | FillType::Color | FillType::Background);
                    h.distance
                }
                SchItem::Symbol(_) if contains(h.bounds, at, 0) => f64::from(center(h.bounds).x - at.x).hypot(f64::from(center(h.bounds).y - at.y)),
                SchItem::Symbol(_) => box_distance(h.bounds, at),
                _ => f64::from(center(h.bounds).x - at.x).hypot(f64::from(center(h.bounds).y - at.y)),
            }
        } else {
            let d = box_distance(h.bounds, at);
            if d <= threshold { d } else { far }
        };
        if !dominating && dist < closest_dist {
            closest_dist = dist;
            closest = Some(k);
        }
    }
    if let Some(k) = closest {
        let (lo, hi) = hits[k].bounds;
        let (dx, dy) = ((hi.x - lo.x) / 4, (hi.y - lo.y) / 4);
        let tight = (V2::new(lo.x + dx, lo.y + dy), V2::new(hi.x - dx, hi.y - dy));
        let keep = (hits[k].index, hits[k].pin);
        let all = std::mem::take(hits);
        for h in all {
            let inside = h.bounds.0.x >= tight.0.x && h.bounds.1.x <= tight.1.x && h.bounds.0.y >= tight.0.y && h.bounds.1.y <= tight.1.y;
            if (h.index, h.pin) == keep || inside { hits.push(h) } else { set_aside.push(h) }
        }
    }
    set_aside
}

pub fn area(s: &State, area: &Area) -> Vec<Kiid> {
    let (Some(sheets), Some(schematic)) = (&s.sheets, s.schematic()) else { return Vec::new() };
    let screen = sheets.screen(schematic);
    let scene: &Scene = &s.canvases[SHEET].scene;
    let groups = &sheets.groups;
    let contained = matches!(area, Area::Rect { touching: false, .. } | Area::Lasso { touching: false, .. });
    let passes = |k: usize| screen.items.get(k).is_some_and(|item| !s.tools.select.filter.is_off(SHEET, row(item)));
    let held_by_group = |id: Kiid| groups.parent(id).is_some_and(|group| sheets.entered != Some(group));
    let mut taken: Vec<Kiid> = (0..sheets.items.len())
        .filter(|&k| !groups.is_group(sheets.items[k].uuid) && passes(k) && !(contained && held_by_group(sheets.items[k].uuid)))
        .filter(|&k| sheets.bounds_of(scene, k).is_some_and(|b| area.takes(b)))
        .map(|k| sheets.items[k].uuid)
        .collect();
    if contained {
        for (&group, &bounds) in &groups.boxes {
            if sheets.entered == Some(group) || !area.takes(bounds) {
                continue;
            }
            taken.extend(groups.members(group).iter().copied().filter(|&member| sheets.items.iter().position(|item| item.uuid == member).is_some_and(passes)));
        }
    }
    let mut out: Vec<Kiid> = Vec::new();
    for id in taken {
        if let Some(id) = groups.promote(id, sheets.entered)
            && !out.contains(&id)
        {
            out.push(id);
        }
    }
    out
}

pub struct SheetEditor;

impl Editor for SheetEditor {
    fn canvas(&self) -> usize {
        SHEET
    }

    fn nm_per_iu(&self) -> f64 {
        100.0
    }

    fn filter_rows(&self) -> &'static [Row] {
        SHEET_ROWS
    }

    fn point(&self, s: &State, at: V2, accuracy: f64, mods: Modifiers) -> Picked {
        point(s, at, accuracy, mods)
    }

    fn area(&self, s: &State, region: &Area) -> Vec<Kiid> {
        area(s, region)
    }

    fn anchors(&self, _: &State, _: V2, _: V2, _: &dyn Fn(Kiid) -> bool) -> Vec<Anchor> {
        Vec::new()
    }

    fn grid_origin(&self, _: &State) -> V2 {
        V2::ZERO
    }

    fn mirror(&self, _: &State, p: V2) -> V2 {
        p
    }

    fn moving(&self, s: &State) -> Moving {
        let Some(sheets) = &s.sheets else { return Moving::default() };
        let tables: Vec<Kiid> = s.engine.as_ref().map_or_else(Vec::new, |engine| {
            sheets.screen(engine.design().schematic()).items.iter().filter_map(|item| match item {
                SchItem::Table(table) if table.cells.iter().any(|cell| s.selected.contains(&cell.uuid)) => Some(table.uuid),
                _ => None,
            }).collect()
        });
        let pin_owner = (s.selected.len() == 1).then(|| s.engine.as_ref().and_then(|engine| {
            sheets.screen(engine.design().schematic()).items.iter().find_map(|item| match item {
                SchItem::Symbol(symbol) if symbol.pins.iter().any(|pin| s.selected.contains(&pin.uuid)) => Some(symbol.uuid),
                _ => None,
            })
        })).flatten();
        let picked: Vec<_> = sheets.items.iter().filter(|item| s.selected.contains(&item.uuid) || tables.contains(&item.uuid) || pin_owner == Some(item.uuid)).collect();
        let carried: Vec<Kiid> = picked.iter().flat_map(|item| sheets.groups.descendants(item.uuid)).collect();
        let alone: Vec<&SubItem> = sheets.subs.iter().filter(|sub| sub.kind == "symbol field" && s.selected.contains(&sub.id) && !picked.iter().any(|item| item.uuid == sheets.items[sub.owner].uuid)).collect();
        let handles = picked.iter().copied().chain(sheets.items.iter().filter(|item| carried.contains(&item.uuid))).flat_map(|item| item.handles.iter().copied()).chain(alone.iter().flat_map(|sub| sub.handles.iter().copied())).collect();
        let ids = picked.iter().map(|item| item.uuid).chain(alone.iter().map(|sub| sub.id)).collect();
        Moving { ids, handles, locked: 0 }
    }
}
