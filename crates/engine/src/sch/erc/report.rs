// Port of KiCad 10.0.8 eeschema/erc/erc_report.cpp (WriteJsonReport), SHEETLIST_ERC_ITEMS_PROVIDER of
// eeschema/erc/erc_settings.cpp, SCH_MARKER::SerializeToString of eeschema/sch_marker.cpp, RC_ITEM::GetJsonViolation of
// common/rc_item.cpp, the matching part of SCHEMATIC::ResolveERCExclusions of eeschema/schematic.cpp and the report
// structures of common/rc_json_schema.h.

use std::collections::{BTreeSet, HashMap};

use serde::Serialize;

use crate::geom::V2;
use crate::jobs::{RPT_SEVERITY_ERROR, RPT_SEVERITY_EXCLUSION, RPT_SEVERITY_WARNING};
use crate::kiid::Kiid;
use crate::sch::common::kiid_from_string;
use crate::sch::lib_symbol::LibItem;
use crate::sch::netlist::Netlist;
use crate::sch::screen::SchItem;

use super::describe::{Describer, Units, current_sheet};
use super::label_text::LabelText;
use super::item::{ErcCode, ErcItem, ItemRef, Marker, Part, RPT_SEVERITY_IGNORE, severity_name};
use super::settings::ErcSettings;

pub fn serialize(netlist: &Netlist, marker: &Marker) -> String {
    let design = netlist.design;
    let item = &marker.item;
    let path = |sheet: Option<usize>| sheet.map_or(String::new(), |s| design.sheets[s].path.as_string());
    let uuid = |item: Option<ItemRef>| item.map_or(Kiid::NIL, |i| item_uuid(netlist, i)).to_string();
    let key = item.code.key();
    let (x, y) = (marker.position.x, marker.position.y);
    if matches!(item.code, ErcCode::GenericWarning | ErcCode::GenericError | ErcCode::UnresolvedVariable)
        && let Some(main) = item.main
    {
        let parent = &design.screen(main.screen).items[main.index];
        let text = match (parent, main.part) {
            (SchItem::Symbol(symbol), Part::Field(field)) => Some(&symbol.fields[field].text.text),
            (SchItem::Label(label), Part::Field(field)) if label.kind == crate::sch::label::LabelKind::Local => Some(&label.fields[field].text.text),
            (SchItem::Sheet(sheet), Part::Field(field)) => Some(&sheet.fields[field].text.text),
            (SchItem::Sheet(sheet), Part::SheetPin(pin)) => Some(&sheet.pins[pin].text.text),
            _ => None,
        };
        if let Some(text) = text {
            return format!("{key}|{x}|{y}|{}|{text}|{}|{}|", parent.uuid(), path(item.specific_sheet), path(item.main_sheet));
        }
    }
    format!(
        "{key}|{x}|{y}|{}|{}|{}|{}|{}",
        uuid(item.main),
        uuid(item.aux),
        path(item.specific_sheet),
        path(item.main_sheet),
        path(item.aux_sheet)
    )
}

pub fn item_uuid(netlist: &Netlist, item: ItemRef) -> Kiid {
    let screen = netlist.design.screen(item.screen);
    match (&screen.items[item.index], item.part) {
        (SchItem::Symbol(symbol), Part::Pin(pin)) => symbol.pins[pin].uuid,
        (SchItem::Sheet(sheet), Part::SheetPin(pin)) => sheet.pins[pin].uuid,
        (_, Part::Field(_)) => Kiid::NIL,
        (other, _) => other.uuid(),
    }
}

pub(super) fn item_map(netlist: &Netlist) -> HashMap<Kiid, ItemRef> {
    let mut map = HashMap::new();
    for &sheet in &netlist.loaded.hierarchy {
        let screen = netlist.design.sheets[sheet].screen;
        let items = &netlist.design.screen(screen).items;
        let in_file_order = (0..items.len()).collect::<Vec<_>>();
        for index in netlist.item_orders.get(screen).unwrap_or(&in_file_order).iter().copied() {
            let item = &items[index];
            map.insert(item.uuid(), ItemRef { screen, index, part: Part::Whole });
            let pins: Vec<(Kiid, Part)> = match item {
                SchItem::Symbol(symbol) => symbol.pins.iter().enumerate().map(|(i, pin)| (pin.uuid, Part::Pin(i))).collect(),
                SchItem::Sheet(sheet_item) => sheet_item.pins.iter().enumerate().map(|(i, pin)| (pin.uuid, Part::SheetPin(i))).collect(),
                _ => Vec::new(),
            };
            for (uuid, part) in pins {
                map.insert(uuid, ItemRef { screen, index, part });
            }
        }
    }
    map
}

pub(super) fn mapped(netlist: &Netlist, map: &HashMap<Kiid, ItemRef>, part: ItemRef) -> ItemRef {
    match part.part {
        Part::Field(_) => part,
        _ => map.get(&item_uuid(netlist, part)).copied().unwrap_or(part),
    }
}

pub fn exclusion_marker(netlist: &Netlist, serialized: &str, settings: &ErcSettings) -> Option<Marker> {
    let mut marker = deserialize(netlist, serialized)?;
    marker.excluded = true;
    marker.comment = settings.exclusion_comments.get(serialized).cloned().unwrap_or_default();
    Some(marker)
}

pub fn resolve_exclusions(netlist: &Netlist, markers: &mut Vec<Marker>, settings: &ErcSettings) {
    let mut unmatched: BTreeSet<String> = settings.exclusions.iter().filter(|serialized| deserialize(netlist, serialized).is_some()).cloned().collect();
    for &sheet in &netlist.loaded.hierarchy {
        let screen = netlist.design.sheets[sheet].screen;
        for marker in markers.iter_mut().filter(|m| m.screen == screen) {
            let serialized = serialize(netlist, marker);
            if unmatched.remove(&serialized) {
                marker.excluded = true;
                marker.comment = settings.exclusion_comments.get(&serialized).cloned().unwrap_or_default();
            }
        }
    }
    markers.extend(unmatched.iter().filter_map(|serialized| exclusion_marker(netlist, serialized, settings)));
}

fn strtol(text: &str) -> i32 {
    let text = text.trim_start();
    let sign = usize::from(text.starts_with(['-', '+']));
    let digits = text[sign..].bytes().take_while(u8::is_ascii_digit).count();
    text[..sign + digits].parse::<i64>().map_or(0, |value| value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
}

fn resolve_item(netlist: &Netlist, uuid: Kiid) -> Option<(usize, ItemRef)> {
    netlist.loaded.hierarchy.iter().find_map(|&sheet| {
        let screen = netlist.design.sheets[sheet].screen;
        netlist.design.screen(screen).items.iter().enumerate().find_map(|(index, item)| {
            let part = if item.uuid() == uuid {
                Some(Part::Whole)
            } else {
                match item {
                    SchItem::Symbol(symbol) => symbol.pins.iter().position(|pin| pin.uuid == uuid).map(Part::Pin),
                    SchItem::Sheet(sheet_item) => sheet_item.pins.iter().position(|pin| pin.uuid == uuid).map(Part::SheetPin),
                    _ => None,
                }
            };
            part.map(|part| (sheet, ItemRef { screen, index, part }))
        })
    })
}

fn text_child(netlist: &Netlist, parent: ItemRef, text: &str) -> Option<Option<ItemRef>> {
    let part = |part: Part| Some(ItemRef { part, ..parent });
    match &netlist.design.screen(parent.screen).items[parent.index] {
        SchItem::Symbol(symbol) => match symbol.fields.iter().rposition(|field| field.text.text == text) {
            Some(field) => Some(part(Part::Field(field))),
            None => {
                let lib = netlist.design.lib_symbol(parent.screen, symbol)?;
                let named = lib.items.iter().any(|item| match item {
                    LibItem::Text(lib_text) => lib_text.text.text == text,
                    LibItem::TextBox(text_box) => text_box.text.text == text,
                    _ => false,
                });
                named.then_some(None)
            }
        },
        SchItem::Label(label) => label.fields.iter().rposition(|field| field.text.text == text).map(|field| part(Part::Field(field))),
        SchItem::Sheet(sheet) => match sheet.pins.iter().rposition(|pin| pin.text.text == text) {
            Some(pin) => Some(part(Part::SheetPin(pin))),
            None => sheet.fields.iter().rposition(|field| field.text.text == text).map(|field| part(Part::Field(field))),
        },
        _ => None,
    }
}

fn deserialize(netlist: &Netlist, data: &str) -> Option<Marker> {
    let props: Vec<&str> = data.split('|').collect();
    let [code, x, y, main_id, aux_id, specific_sheet, main_sheet, aux_sheet] = props.try_into().ok()?;
    let code = ErcCode::from_key(code)?;
    let generic = matches!(code, ErcCode::GenericWarning | ErcCode::GenericError | ErcCode::UnresolvedVariable);
    let resolve = |text: &str| resolve_item(netlist, kiid_from_string(text));
    let mut main = resolve(main_id);
    if generic && !aux_id.is_empty() {
        let (sheet, parent) = main?;
        main = text_child(netlist, parent, aux_id)?.map(|child| (sheet, child));
    }
    let mut item = ErcItem::new(code);
    item.main = main.map(|(_, item)| item);
    if !generic {
        item.aux = resolve(aux_id).map(|(_, item)| item);
    }
    let sheet = |path: &str| (0..netlist.design.sheets.len()).find(|&s| netlist.design.sheets[s].path.as_string() == path);
    if !specific_sheet.is_empty() {
        item.specific_sheet = sheet(specific_sheet);
    }
    if !main_sheet.is_empty()
        && let Some(main_sheet) = sheet(main_sheet)
    {
        if aux_sheet.is_empty() {
            item.main_sheet = Some(main_sheet);
        } else if let Some(aux_sheet) = sheet(aux_sheet) {
            item.main_sheet = Some(main_sheet);
            item.aux_sheet = Some(aux_sheet);
        }
    }
    let root = netlist.design.sheets[netlist.loaded.hierarchy[0]].screen;
    let screen = main.map_or(root, |(sheet, _)| netlist.design.sheets[sheet].screen);
    let position = V2::new(strtol(x), strtol(y));
    Some(Marker { item, position, screen, excluded: false, comment: String::new() })
}

pub fn unordered_sheets(netlist: &Netlist) -> Vec<usize> {
    let design = netlist.design;
    let key = |sheet: usize| {
        let info = &design.sheets[sheet];
        let levels: Vec<(i32, i32, Kiid)> = info
            .chain
            .iter()
            .map(|&(screen, index)| {
                let item = design.sheet_item(screen, index);
                (item.position.x, item.position.y, item.uuid)
            })
            .collect();
        (info.top, levels)
    };
    let mut sheets: Vec<usize> = (0..design.sheets.len()).collect();
    sheets.sort_by_key(|&s| key(s));
    sheets
}

pub fn marker_severity(settings: &ErcSettings, marker: &Marker) -> i32 {
    if marker.excluded { RPT_SEVERITY_EXCLUSION } else { settings.severity(marker.item.code) }
}

pub fn provider(netlist: &Netlist, settings: &ErcSettings, markers: &[Marker], severities: i32) -> (Vec<usize>, [usize; 3]) {
    let design = netlist.design;
    let keys: Vec<String> = markers.iter().map(|m| serialize(netlist, m)).collect();
    let mut seen_screens = Vec::new();
    let mut filtered = Vec::new();
    let mut counts = [0; 3];
    for sheet in unordered_sheets(netlist) {
        let screen = design.sheets[sheet].screen;
        let first_time = !seen_screens.contains(&screen);
        if first_time {
            seen_screens.push(screen);
        }
        let mut ordered: Vec<usize> = (0..markers.len()).filter(|&m| markers[m].screen == screen).collect();
        ordered.sort_by(|&a, &b| {
            let (pa, pb) = (markers[a].position, markers[b].position);
            (pa.x, pa.y, &keys[a]).cmp(&(pb.x, pb.y, &keys[b]))
        });
        ordered.dedup_by(|&mut a, &mut b| markers[a].position == markers[b].position && keys[a] == keys[b]);
        for m in ordered {
            let item = &markers[m].item;
            match item.specific_sheet {
                Some(specific) if specific != sheet => continue,
                None if !first_time => continue,
                _ => {}
            }
            let severity = marker_severity(settings, &markers[m]);
            match severity {
                RPT_SEVERITY_ERROR => counts[0] += 1,
                RPT_SEVERITY_WARNING => counts[1] += 1,
                RPT_SEVERITY_EXCLUSION => counts[2] += 1,
                _ => {}
            }
            if severity & severities != 0 {
                filtered.push(m);
            }
        }
    }
    filtered.sort_by_key(|&m| std::cmp::Reverse(marker_severity(settings, &markers[m])));
    (filtered, counts)
}

#[derive(Serialize)]
struct Report {
    #[serde(rename = "$schema")]
    schema: &'static str,
    coordinate_units: &'static str,
    date: String,
    ignored_checks: Vec<IgnoredCheck>,
    included_severities: Vec<&'static str>,
    kicad_version: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<&'static str>,
    sheets: Vec<JsonSheet>,
    source: String,
}

#[derive(Serialize)]
struct IgnoredCheck {
    description: &'static str,
    key: &'static str,
}

#[derive(Serialize)]
struct JsonSheet {
    path: String,
    uuid_path: String,
    violations: Vec<Violation>,
}

#[derive(Serialize)]
struct Violation {
    #[serde(skip_serializing_if = "Option::is_none")]
    comment: Option<String>,
    description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    excluded: Option<bool>,
    items: Vec<AffectedItem>,
    severity: &'static str,
    #[serde(rename = "type")]
    kind: &'static str,
}

#[derive(Serialize)]
struct AffectedItem {
    description: String,
    pos: Position,
    uuid: String,
}

#[derive(Serialize)]
struct Position {
    x: f64,
    y: f64,
}

fn format_severities(severities: i32) -> String {
    let names: Vec<&str> = [(RPT_SEVERITY_ERROR, "Errors"), (RPT_SEVERITY_WARNING, "Warnings"), (RPT_SEVERITY_EXCLUSION, "Exclusions")]
        .into_iter()
        .filter(|&(bit, _)| severities & bit != 0)
        .map(|(_, name)| name)
        .collect();
    if names.is_empty() { "None".to_string() } else { names.join(", ") }
}

fn report_sheet(item: &ErcItem, root: usize, per_instance: bool) -> usize {
    item.main_sheet.or(if per_instance { item.specific_sheet } else { None }).unwrap_or(root)
}

pub fn text_report(netlist: &Netlist, settings: &ErcSettings, markers: &[Marker], severities: i32, units: Units) -> String {
    let per_instance = netlist.loaded.schematic.kicad11_rules_note().is_some();
    let design = netlist.design;
    let (filtered, _) = provider(netlist, settings, markers, severities);
    let hierarchy: Vec<usize> = netlist.loaded.hierarchy.clone();
    let labels = LabelText::new(&netlist.graph, &hierarchy, netlist.loaded.project.as_ref(), current_sheet(design));
    let mut describer = Describer::new(&netlist.graph, labels, units);
    let map = item_map(netlist);
    let mut text = format!("ERC report ({}, Encoding UTF8)\n", netlist.date);
    text.push_str(&format!("Report includes: {}\n", format_severities(severities)));
    if let Some(note) = netlist.loaded.schematic.kicad11_rules_note() {
        text.push_str(&format!("Note: {note}\n"));
    }
    let (mut total, mut errors, mut warnings) = (0, 0, 0);
    for &sheet in &hierarchy {
        text.push_str(&format!("\n***** Sheet {}\n", design.path_human_readable(sheet, false, false)));
        for &m in filtered.iter().filter(|&&m| report_sheet(&markers[m].item, hierarchy[0], per_instance) == sheet) {
            let marker = &markers[m];
            let item = &marker.item;
            let severity = settings.severity(item.code);
            total += 1;
            match severity {
                RPT_SEVERITY_ERROR => errors += 1,
                RPT_SEVERITY_WARNING => warnings += 1,
                _ => {}
            }
            let shown_severity = if marker.excluded { format!("{} (excluded)", severity_name(severity)) } else { severity_name(severity).to_string() };
            text.push_str(&format!("[{}]: {}\n    ; {shown_severity}\n", item.code.key(), item.error_message()));
            if let Some(main) = item.main {
                let mut parts = vec![(main, item.main_sheet)];
                parts.extend(item.aux.map(|aux| (aux, item.aux_sheet)));
                for (part, part_sheet) in parts {
                    let part = mapped(netlist, &map, part);
                    let position = describer.position(part);
                    let coordinate = format!("@({}, {})", units.message_text(f64::from(position.x)), units.message_text(f64::from(position.y)));
                    text.push_str(&format!("    {coordinate}: {}\n", describer.describe(part, part_sheet)));
                }
            }
            if marker.excluded && !marker.comment.is_empty() {
                text.push_str(&format!("    {}\n", marker.comment));
            }
        }
    }
    text.push_str(&format!("\n ** ERC messages: {total}  Errors {errors}  Warnings {warnings}\n"));
    text.push_str("\n ** Ignored checks:\n");
    let ignored: Vec<ErcCode> = ErcCode::WITH_SEVERITIES.iter().copied().filter(|&code| settings.severity(code) == RPT_SEVERITY_IGNORE).collect();
    for code in &ignored {
        text.push_str(&format!("    - {}\n", code.title()));
    }
    if ignored.is_empty() {
        text.push_str("    - None\n");
    }
    text
}

pub fn report_sheets(netlist: &Netlist, settings: &ErcSettings, markers: &[Marker], severities: i32) -> Vec<(usize, Vec<usize>)> {
    let per_instance = netlist.loaded.schematic.kicad11_rules_note().is_some();
    let (filtered, _) = provider(netlist, settings, markers, severities);
    let hierarchy = &netlist.loaded.hierarchy;
    hierarchy
        .iter()
        .map(|&sheet| (sheet, filtered.iter().copied().filter(|&m| report_sheet(&markers[m].item, hierarchy[0], per_instance) == sheet).collect()))
        .collect()
}

pub fn json_report(netlist: &Netlist, settings: &ErcSettings, markers: &[Marker], severities: i32, units: Units) -> String {
    let design = netlist.design;
    let hierarchy: Vec<usize> = netlist.loaded.hierarchy.clone();
    let labels = LabelText::new(&netlist.graph, &hierarchy, netlist.loaded.project.as_ref(), current_sheet(design));
    let mut describer = Describer::new(&netlist.graph, labels, units);
    let map = item_map(netlist);
    let mut sheets = Vec::new();
    for (sheet, ordered) in report_sheets(netlist, settings, markers, severities) {
        let mut violations = Vec::new();
        for m in ordered {
            let marker = &markers[m];
            let item = &marker.item;
            let mut items = Vec::new();
            for (part, item_sheet) in [(item.main, item.main_sheet), (item.aux, item.aux_sheet)] {
                let Some(part) = part else { continue };
                let part = mapped(netlist, &map, part);
                let position = describer.position(part);
                items.push(AffectedItem {
                    description: describer.describe(part, item_sheet),
                    pos: Position { x: units.to_user(f64::from(position.x)), y: units.to_user(f64::from(position.y)) },
                    uuid: item_uuid(netlist, part).to_string(),
                });
            }
            let excluded = marker.excluded;
            violations.push(Violation {
                comment: excluded.then(|| marker.comment.clone()),
                description: item.error_message().to_string(),
                excluded: excluded.then_some(true),
                items,
                severity: severity_name(settings.severity(item.code)),
                kind: item.code.key(),
            });
        }
        sheets.push(JsonSheet {
            path: design.path_human_readable(sheet, false, false),
            uuid_path: design.sheets[sheet].path.as_string(),
            violations,
        });
    }
    let ignored_checks = ErcCode::WITH_SEVERITIES
        .iter()
        .filter(|&&code| settings.severity(code) == RPT_SEVERITY_IGNORE)
        .map(|&code| IgnoredCheck { description: code.title(), key: code.key() })
        .collect();
    let included_severities = [(RPT_SEVERITY_ERROR, "error"), (RPT_SEVERITY_WARNING, "warning"), (RPT_SEVERITY_EXCLUSION, "exclusion")]
        .into_iter()
        .filter(|&(bit, _)| severities & bit != 0)
        .map(|(_, name)| name)
        .collect();
    let report = Report {
        schema: "https://schemas.kicad.org/erc.v1.json",
        coordinate_units: units.label(),
        date: netlist.date.clone(),
        ignored_checks,
        included_severities,
        kicad_version: "10.0.8",
        note: netlist.loaded.schematic.kicad11_rules_note(),
        sheets,
        source: std::path::Path::new(&netlist.source_file()).file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()),
    };
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
    report.serialize(&mut serializer).expect("a report serializes");
    let mut text = String::from_utf8(out).expect("serde_json writes UTF-8");
    text.push('\n');
    text
}
