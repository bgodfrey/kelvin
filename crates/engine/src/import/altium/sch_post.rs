// Port of KiCad 10.0.8 eeschema/sch_io/altium/sch_io_altium.cpp: CreateAliases, AltiumWrapBusLabel,
// AltiumDeriveSheetName, PostProcessBusLabels, EnsureSheetSymbolNames, ResolveSheetFileName and
// NormalizeRepeatedSheetInstances.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::geom::box2::Box2I;
use crate::geom::{V2, V2L};
use crate::kiid::Kiid;
use crate::sch::annotate::set_ref;
use crate::sch::bounding_box::{label_bbox, line_bbox};
use crate::sch::common::{HAlign, KiidPath, LineStyle, Stroke, VAlign};
use crate::sch::connectivity::connection::is_bus_label;
use crate::sch::field::FieldId;
use crate::sch::format::mils_to_iu;
use crate::sch::hierarchy::{Schematic, SheetPath};
use crate::sch::items::{BusAlias, Line, LineLayer};
use crate::sch::label::{Label, LabelKind};
use crate::sch::screen::SchItem;
use crate::sch::sheet::{Sheet, SheetInstance};
use crate::sch::symbol::SymbolInstance;
use crate::sch::wires::line_hit_test;

use super::pcb_board::win_file_name;
use super::sch_loader::{Harness, SchLoader};

fn point_key(point: V2) -> (i32, i32) {
    (point.x, point.y)
}

fn is_bus(item: &SchItem) -> bool {
    matches!(item, SchItem::Line(line) if line.layer == LineLayer::Bus)
}

fn bus_line_at(items: &[SchItem], index: usize) -> &Line {
    match &items[index] {
        SchItem::Line(line) => line,
        _ => unreachable!("an index of a bus line names a line"),
    }
}

fn walk_bus_line(items: &[SchItem], map: &HashMap<(i32, i32), Vec<usize>>, start: V2, visited: &mut HashSet<usize>) -> Option<usize> {
    let lines = map.get(&point_key(start))?;
    for &index in lines {
        if !visited.insert(index) {
            continue;
        }
        let line = bus_line_at(items, index);
        for (label_index, item) in items.iter().enumerate() {
            if let SchItem::Label(label) = item && label.kind == LabelKind::Local && line_hit_test(line, label.text.pos, 0) {
                return Some(label_index);
            }
        }
        let other_end = if start == line.start { line.end } else { line.start };
        if let Some(found) = walk_bus_line(items, map, other_end, visited) {
            return Some(found);
        }
    }
    None
}

fn bus_segment(start: V2, end: V2, template: &Line) -> SchItem {
    let mut stroke = Stroke::new(template.stroke.width, LineStyle::Default);
    stroke.color = template.stroke.color;
    SchItem::Line(Line { endings: Default::default(), layer: LineLayer::Bus, start, end, stroke, uuid: Kiid::random() })
}

pub fn altium_wrap_bus_label(text: &str) -> String {
    if is_bus_label(text) {
        return text.to_string();
    }
    if text.contains(' ') || text.contains(',') {
        return format!("{{\"{text}\"}}");
    }
    format!("{{{text}}}")
}

pub fn altium_derive_sheet_name(file_name: &str, existing_names: &BTreeSet<String>) -> String {
    let mut base_name = win_file_name(file_name).1.replace('/', "_");
    if base_name.trim().is_empty() {
        base_name = "Sheet".to_string();
    }
    let mut sheet_name = base_name.clone();
    let mut index = 1;
    while existing_names.contains(&sheet_name) {
        sheet_name = format!("{base_name}_{index}");
        index += 1;
    }
    sheet_name
}

fn is_readable_file(path: &Path) -> bool {
    path.is_file() && fs::File::open(path).is_ok()
}

pub fn has_extension(file_name: &str) -> bool {
    let name = file_name.rsplit(['\\', '/']).next().unwrap_or("");
    name.rfind('.').is_some_and(|at| at > 0)
}

use crate::ctext::eq_ignore_case as same_name_ignoring_case;

pub fn resolve_sheet_file_name(parent_path: &Path, sheet_file_name: &str) -> PathBuf {
    let load = parent_path.join(sheet_file_name);
    if is_readable_file(&load) {
        return load;
    }
    if !has_extension(sheet_file_name) {
        let with_extension = parent_path.join(format!("{sheet_file_name}.SchDoc"));
        if is_readable_file(&with_extension) {
            return with_extension;
        }
    }
    let extensionless = !has_extension(sheet_file_name);
    let sheet_stem = win_file_name(sheet_file_name).1;
    let mut candidates: Vec<PathBuf> = fs::read_dir(parent_path)
        .map(|entries| entries.filter_map(Result::ok).map(|entry| entry.path()).filter(|path| path.is_file()).collect())
        .unwrap_or_default();
    candidates.sort();
    for candidate in candidates {
        let full_name = candidate.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let (_, name) = win_file_name(&full_name);
        let extension = candidate.extension().map(|ext| ext.to_string_lossy().into_owned()).unwrap_or_default();
        if same_name_ignoring_case(&full_name, sheet_file_name)
            || (extensionless && !sheet_stem.is_empty() && same_name_ignoring_case(&name, &sheet_stem) && same_name_ignoring_case(&extension, "SchDoc"))
        {
            return candidate;
        }
    }
    load
}

impl SchLoader<'_> {
    pub fn create_aliases(&mut self) {
        let screen_index = self.current_screen();
        let settings = self.settings.clone();
        let harnesses: Vec<Harness> = self.harnesses.values().cloned().collect();
        let screen = &mut self.screens[screen_index].screen;

        let mut bus_line_map: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (index, item) in screen.items.iter().enumerate() {
            if let SchItem::Line(line) = item && line.layer == LineLayer::Bus {
                bus_line_map.entry(point_key(line.start)).or_default().push(index);
                bus_line_map.entry(point_key(line.end)).or_default().push(index);
            }
        }

        for harness in harnesses {
            screen.bus_aliases.push(BusAlias { name: harness.name.clone(), members: harness.ports.iter().map(|port| port.name.clone()).collect() });

            let mut pos = V2::ZERO;
            let harness_box = Box2I::new(harness.location, V2L::new(i64::from(harness.size.x), i64::from(harness.size.y)));
            let mut bus_line: Option<usize> = None;

            for (index, item) in screen.items.iter().enumerate() {
                let SchItem::Line(line) = item else { continue };
                if !line_bbox(line, &settings).intersects(&harness_box) || line.layer != LineLayer::Bus {
                    continue;
                }
                bus_line = Some(index);
                for point in [line.start, line.end] {
                    if harness_box.contains(point) {
                        pos = point;
                        break;
                    }
                }
            }

            if bus_line.is_none() {
                let found = screen.items.iter().find_map(|item| match item {
                    SchItem::Label(label)
                        if label.kind == LabelKind::Hierarchical
                            && label_bbox(label, &label.text.text, &settings, &|field| field.text.text.clone()).intersects(&harness_box) =>
                    {
                        Some(label.text.pos)
                    }
                    _ => None,
                });
                if let Some(label_pos) = found {
                    pos = label_pos;
                    let center = harness_box.center();
                    let (delta_x, delta_y) = (center.x - pos.x, center.y - pos.y);
                    let end = if delta_x.abs() > delta_y.abs() { V2::new(center.x, pos.y) } else { V2::new(pos.x, center.y) };
                    let template = Line { endings: Default::default(), layer: LineLayer::Bus, start: pos, end, stroke: Stroke::new(0, LineStyle::Default), uuid: Kiid::random() };
                    screen.items.push(SchItem::Line(template));
                    bus_line = Some(screen.items.len() - 1);
                }
            }

            let Some(bus_index) = bus_line else { continue };
            let bus = bus_line_at(&screen.items, bus_index).clone();

            let mut visited = HashSet::new();
            let label = walk_bus_line(&screen.items, &bus_line_map, pos, &mut visited);
            let mut has_label = false;
            if let Some(label_index) = label && let SchItem::Label(label) = &mut screen.items[label_index] {
                has_label = true;
                if !label.text.text.starts_with('{') {
                    label.text.text = format!("{}{{{}}}", label.text.text, harness.name);
                }
            }
            if !has_label {
                let mut label = Label::new(LabelKind::Local);
                label.text.pos = bus.start;
                label.text.text = format!("{{{}}}", harness.name);
                label.text.v_align = VAlign::Bottom;
                label.text.h_align = if bus.end.x < bus.start.x { HAlign::Right } else { HAlign::Left };
                screen.items.push(SchItem::Label(label));
            }

            let mut is_vertical = true;
            if harness.ports.len() > 1 {
                let first = harness.ports.first().expect("ports has a first").location;
                let last = harness.ports.last().expect("ports has a last").location;
                if first.y == last.y {
                    is_vertical = false;
                }
            }

            if is_vertical {
                let Some(first_port) = harness.ports.first() else { continue };
                let mut bottom = first_port.entry_location;
                let mut top = first_port.entry_location;
                let delta_space = mils_to_iu(100.0);
                for port in &harness.ports {
                    if port.entry_location.y > bottom.y {
                        bottom = port.entry_location;
                    }
                    if port.entry_location.y < top.y {
                        top = port.entry_location;
                    }
                }

                screen.items.push(bus_segment(bottom, top, &bus));
                let squared = |a: V2, b: V2| {
                    let (dx, dy) = (i64::from(a.x - b.x), i64::from(a.y - b.y));
                    dx * dx + dy * dy
                };
                let mut last_pt = if squared(bus.start, top) < squared(bus.start, bottom) { top } else { bottom };

                if last_pt.y != bus.start.y {
                    let hop = if bus.start.x - last_pt.x < 0 { -delta_space } else { delta_space };
                    let hop_end = last_pt + V2::new(hop, 0);
                    screen.items.push(bus_segment(last_pt, hop_end, &bus));
                    last_pt = hop_end;
                    let drop_end = last_pt + V2::new(0, bus.start.y - last_pt.y);
                    screen.items.push(bus_segment(last_pt, drop_end, &bus));
                    last_pt = drop_end;
                }
                screen.items.push(bus_segment(last_pt, bus.start, &bus));
            }
        }
    }

    pub fn post_process_bus_labels(&mut self) {
        let screen_index = self.current_screen();
        let screen = &mut self.screens[screen_index].screen;
        if !screen.items.iter().any(is_bus) {
            return;
        }
        let mut to_wrap = Vec::new();
        for (index, item) in screen.items.iter().enumerate() {
            let SchItem::Label(label) = item else { continue };
            if label.kind != LabelKind::Local || is_bus_label(&label.text.text) {
                continue;
            }
            let on_bus = screen.items.iter().any(|other| matches!(other, SchItem::Line(line) if line.layer == LineLayer::Bus && line_hit_test(line, label.text.pos, 0)));
            if on_bus {
                to_wrap.push(index);
            }
        }
        for index in to_wrap {
            if let SchItem::Label(label) = &mut screen.items[index] {
                label.text.text = altium_wrap_bus_label(&label.text.text);
            }
        }
    }

    pub fn ensure_sheet_symbol_names(&mut self) {
        let screen_index = self.current_screen();
        let mut existing: BTreeSet<String> = self.screens[screen_index]
            .screen
            .items
            .iter()
            .filter_map(|item| match item {
                SchItem::Sheet(sheet) if !sheet.name().trim().is_empty() => Some(sheet.name().to_string()),
                _ => None,
            })
            .collect();
        let sheets: Vec<_> = self.sheets.values().copied().collect();
        for item in sheets {
            let SchItem::Sheet(sheet) = &mut self.screens[item.screen].screen.items[item.item] else {
                unreachable!("m_sheets names a sheet item")
            };
            if !sheet.name().trim().is_empty() {
                continue;
            }
            let file_name = sheet.file_name().to_string();
            let name = altium_derive_sheet_name(&file_name, &existing);
            let field = sheet.fields.iter_mut().find(|field| field.id == FieldId::SheetName).expect("a sheet has a name field");
            field.set_text(&name);
            existing.insert(name);
        }
    }
}

pub fn set_sheet_page(sheet: &mut Sheet, parent: &KiidPath, page: &str) {
    match sheet.instances.iter_mut().find(|instance| &instance.path == parent) {
        Some(instance) => instance.page_number = page.to_string(),
        None => sheet.instances.push(SheetInstance {
            path: parent.clone(),
            page_number: page.to_string(),
            project_name: String::new(),
            variants: Default::default(),
        }),
    }
}

fn parent_of(path: &KiidPath) -> KiidPath {
    let mut parent = path.clone();
    parent.0.pop();
    parent
}

fn locate_sheet(schematic: &Schematic, path: &KiidPath) -> Option<(usize, usize)> {
    let parent = schematic.hierarchy.iter().find(|entry| entry.path == parent_of(path))?;
    let last = *path.0.last()?;
    let item = schematic.screens[parent.screen].screen.items.iter().position(|item| matches!(item, SchItem::Sheet(sheet) if sheet.uuid == last))?;
    Some((parent.screen, item))
}

fn sheet_ref(schematic: &Schematic, location: (usize, usize)) -> &Sheet {
    match &schematic.screens[location.0].screen.items[location.1] {
        SchItem::Sheet(sheet) => sheet,
        _ => unreachable!("locate_sheet returns a sheet"),
    }
}

fn live_page_number(schematic: &Schematic, path: &SheetPath) -> String {
    match locate_sheet(schematic, &path.path) {
        Some(location) => sheet_ref(schematic, location).page_number(&parent_of(&path.path)).to_string(),
        None => path.page_number.clone(),
    }
}

fn next_page_number(schematic: &Schematic) -> i64 {
    let used: BTreeSet<i64> = schematic
        .hierarchy
        .iter()
        .filter_map(|path| live_page_number(schematic, path).trim().parse::<i64>().ok())
        .filter(|&page| page > 0)
        .collect();
    let mut next = 1;
    while used.contains(&next) {
        next += 1;
    }
    next
}

pub fn normalize_repeated_sheet_instances(schematic: &mut Schematic) {
    schematic.refresh_hierarchy();
    let sheet_list = schematic.hierarchy.clone();
    let mut paths_by_file: BTreeMap<String, Vec<SheetPath>> = BTreeMap::new();
    for sheet_path in &sheet_list {
        if sheet_path.path.0.len() < 2 {
            continue;
        }
        let Some(location) = locate_sheet(schematic, &sheet_path.path) else { continue };
        let file_name = sheet_ref(schematic, location).file_name().to_lowercase();
        if file_name.is_empty() {
            continue;
        }
        let key = format!("{}|{}", parent_of(&sheet_path.path).as_string(), file_name);
        paths_by_file.entry(key).or_default().push(sheet_path.clone());
    }

    for (_, mut sheet_paths) in paths_by_file {
        if sheet_paths.len() < 2 {
            continue;
        }
        let position_of = |schematic: &Schematic, path: &SheetPath| {
            locate_sheet(schematic, &path.path).map_or(V2::ZERO, |location| sheet_ref(schematic, location).position)
        };
        sheet_paths.sort_by(|first, second| {
            let (first_pos, second_pos) = (position_of(schematic, first), position_of(schematic, second));
            first_pos.y.cmp(&second_pos.y).then(first_pos.x.cmp(&second_pos.x))
        });

        let mut base_page: i64 = 0;
        for sheet_path in &sheet_paths {
            if let Ok(page) = live_page_number(schematic, sheet_path).trim().parse::<i64>() && page > 0 {
                base_page = if base_page == 0 { page } else { base_page.min(page) };
            }
        }
        if base_page == 0 {
            base_page = next_page_number(schematic);
        }
        if base_page == 0 {
            base_page = 1;
        }

        for (offset, sheet_path) in sheet_paths.iter().enumerate() {
            let location = locate_sheet(schematic, &sheet_path.path).expect("the sheet of a path exists");
            let sheet_name = sheet_ref(schematic, location).name().to_string();
            let parent = parent_of(&sheet_path.path);
            let page = (base_page + offset as i64).to_string();
            if let SchItem::Sheet(sheet) = &mut schematic.screens[location.0].screen.items[location.1] {
                set_sheet_page(sheet, &parent, &page);
            }
            for item in &mut schematic.screens[sheet_path.screen].screen.items {
                let SchItem::Symbol(symbol) = item else { continue };
                let base_ref = symbol.field_mut(FieldId::Reference).text.text.clone();
                if base_ref.starts_with('#') {
                    if !symbol.instances.iter().any(|instance| instance.path == sheet_path.path) {
                        let mut instance = SymbolInstance::new(sheet_path.path.clone());
                        instance.reference = base_ref.clone();
                        instance.unit = symbol.unit;
                        symbol.add_hierarchical_reference(instance);
                    }
                    continue;
                }
                if !base_ref.is_empty() {
                    set_ref(symbol, &sheet_path.path, &format!("{base_ref}_{sheet_name}"), false);
                }
            }
        }
    }
    schematic.refresh_hierarchy();
}
