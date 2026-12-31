// Port of KiCad 10.0.8 SCHEMATIC::CleanUp and the cleanup scope of SCHEMATIC::RecalculateConnections
// (eeschema/schematic.cpp), the connectivity flags of SCH_COMMIT::pushSchEdit (eeschema/sch_commit.cpp),
// SCH_EDIT_FRAME::TrimWire and DeleteJunction (eeschema/bus-wire-junction.cpp), and SCH_LINE_WIRE_BUS_TOOL::BreakSegment,
// BreakSegments, AddJunction, simplifyWireList and finishSegments (eeschema/tools/sch_line_wire_bus_tool.cpp).

use std::collections::BTreeSet;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::common::Color;
use crate::sch::connectivity::items::is_point_on_segment;
use crate::sch::items::{Junction, Line, LineLayer};
use crate::sch::screen::SchItem;
use crate::sch::std_sort;
use crate::sch::wires;

use super::commit::{Commit, Seen};
use super::design::{DocId, Item};
use super::CommandError;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Cleanup {
    Local(BTreeSet<DocId>),
    Global,
}

pub(super) fn push_hook(commit: &mut Commit) -> Result<(), CommandError> {
    let Some(scope) = cleanup_scope(commit) else { return Ok(()) };
    let docs: Vec<DocId> = match scope {
        Cleanup::Local(docs) => docs.into_iter().collect(),
        Cleanup::Global => {
            let schematic = commit.design().schematic();
            let mut seen = BTreeSet::new();
            schematic.hierarchy.iter().map(|path| DocId::Screen(path.screen)).filter(|doc| seen.insert(*doc)).collect()
        }
    };
    for doc in docs {
        clean_up(commit, doc)?;
    }
    Ok(())
}

fn cleanup_scope(commit: &Commit) -> Option<Cleanup> {
    let mut local = BTreeSet::new();
    for (doc, before, after) in commit.touched(|doc| matches!(doc, DocId::Screen(_))) {
        let (Some(Seen::Sch(item)), other) = (after.or(before), before.zip(after)) else { continue };
        if !wires::is_connectable(item) && !matches!(item, SchItem::RuleArea(_)) {
            continue;
        }
        if let Some((Seen::Sch(old), Seen::Sch(new))) = other {
            if let (SchItem::Symbol(old), SchItem::Symbol(new)) = (old, new)
                && old.pins.len() != new.pins.len()
            {
                return Some(Cleanup::Global);
            }
            if !matches!(new, SchItem::RuleArea(_)) && !has_connectivity_changes(old, new) {
                continue;
            }
        }
        if matches!(item, SchItem::Sheet(_)) {
            return Some(Cleanup::Global);
        }
        local.insert(doc);
    }
    (!local.is_empty()).then_some(Cleanup::Local(local))
}

fn has_connectivity_changes(old: &SchItem, new: &SchItem) -> bool {
    match (old, new) {
        (SchItem::Symbol(_), SchItem::Symbol(_)) => true,
        (SchItem::Line(old), SchItem::Line(new)) => new.layer != LineLayer::Notes && (old.start != new.start || old.end != new.end),
        (SchItem::Label(old), SchItem::Label(new)) => {
            let netclasses = |label: &crate::sch::label::Label| -> Vec<String> {
                let parent = crate::sch::field::FieldParent::Label;
                label.fields.iter().filter(|field| field.canonical_name(parent) == "Netclass").map(|field| field.text.text.clone()).collect()
            };
            old.text.pos != new.text.pos || old.text.text != new.text.text || netclasses(old) != netclasses(new)
        }
        (SchItem::Sheet(old), SchItem::Sheet(new)) => {
            old.position != new.position
                || old.file_name() != new.file_name()
                || old.name() != new.name()
                || old.pins.len() != new.pins.len()
                || old.pins.iter().zip(&new.pins).any(|(a, b)| a.text.pos != b.text.pos || a.text.text != b.text.text || a.shape != b.shape)
        }
        (SchItem::Junction(old), SchItem::Junction(new)) => old.position != new.position,
        (SchItem::NoConnect(old), SchItem::NoConnect(new)) => old.position != new.position,
        (SchItem::BusEntry(old), SchItem::BusEntry(new)) => old.position != new.position || old.size != new.size,
        _ => false,
    }
}

fn lines_of(commit: &Commit, doc: DocId) -> Vec<Line> {
    commit
        .design()
        .screen(doc)
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Line(line) if line.layer != LineLayer::Notes => Some(line.clone()),
            _ => None,
        })
        .collect()
}

fn screen_is_junction(commit: &Commit, doc: DocId, point: V2) -> bool {
    let screen = commit.design().screen(doc);
    wires::is_junction(&screen.items, &screen.lib_symbols, point)
}

pub fn clean_up(commit: &mut Commit, doc: DocId) -> Result<(), CommandError> {
    let screen = commit.design().screen(doc);
    let mut junctions = Vec::new();
    let mut removals = Vec::new();
    for item in &screen.items {
        if let SchItem::Junction(junction) = item {
            if wires::is_explicit_junction_allowed(&screen.items, &screen.lib_symbols, junction.position) {
                junctions.push((junction.uuid, junction.position));
            } else {
                removals.push(junction.uuid);
            }
        }
    }
    let no_connects: Vec<(Kiid, V2)> = screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::NoConnect(no_connect) => Some((no_connect.uuid, no_connect.position)),
            _ => None,
        })
        .collect();
    let mut deleted: BTreeSet<Kiid> = removals.iter().copied().collect();
    for group in [&junctions, &no_connects] {
        for (i, first) in group.iter().enumerate() {
            for second in &group[i + 1..] {
                if deleted.contains(&first.0) || deleted.contains(&second.0) {
                    continue;
                }
                if first.1 == second.1 {
                    deleted.insert(second.0);
                    removals.push(second.0);
                }
            }
        }
    }
    for id in removals {
        commit.remove(doc, id)?;
    }

    let min_x = |line: &Line| line.start.x.min(line.end.x);
    let max_x = |line: &Line| line.start.x.max(line.end.x);
    let min_y = |line: &Line| line.start.y.min(line.end.y);
    let max_y = |line: &Line| line.start.y.max(line.end.y);
    let mut changed = true;
    while changed {
        changed = false;
        let mut lines = lines_of(commit, doc);
        std_sort::sort_by(&mut lines, |a, b| min_x(a) < min_x(b));
        let mut deleted: BTreeSet<Kiid> = BTreeSet::new();
        for i in 0..lines.len() {
            let first = &lines[i];
            if deleted.contains(&first.uuid) {
                continue;
            }
            if first.start == first.end {
                deleted.insert(first.uuid);
                commit.remove(doc, first.uuid)?;
                changed = true;
                continue;
            }
            let first_right = max_x(first);
            for second in &lines[i + 1..] {
                if min_x(second) > first_right {
                    break;
                }
                if min_y(first).max(min_y(second)) > max_y(first).min(max_y(second)) {
                    continue;
                }
                if deleted.contains(&second.uuid) {
                    continue;
                }
                if !wires::is_parallel(second, first)
                    || !wires::is_stroke_equivalent(&second.stroke, &first.stroke)
                    || second.layer != first.layer
                {
                    continue;
                }
                let is_end = |point: V2| point == first.start || point == first.end;
                if is_end(second.start) && is_end(second.end) {
                    deleted.insert(second.uuid);
                    commit.remove(doc, second.uuid)?;
                    changed = true;
                    continue;
                }
                let junction_at = |point: V2| screen_is_junction(commit, doc, point);
                if let Some((start, end)) = wires::merge_overlap(second, first, Some(&junction_at)) {
                    let mut merged = first.clone();
                    merged.start = start;
                    merged.end = end;
                    deleted.insert(first.uuid);
                    deleted.insert(second.uuid);
                    commit.remove(doc, first.uuid)?;
                    commit.remove(doc, second.uuid)?;
                    commit.add(doc, Item::Sch(SchItem::Line(merged)))?;
                    changed = true;
                    break;
                }
            }
        }
    }
    Ok(())
}

pub fn break_segment(commit: &mut Commit, doc: DocId, id: Kiid, point: V2) -> Result<Kiid, CommandError> {
    let slot = commit.design().locate(doc, id).ok_or(CommandError::UnknownItem(id))?;
    let Item::Sch(SchItem::Line(line)) = commit.design().get(doc, slot) else {
        return Err(CommandError::Refused(format!("item {id} is not a wire, a bus, or a graphic line")));
    };
    let mut duplicate = line;
    duplicate.uuid = Kiid::random();
    duplicate.start = point;
    let new_id = duplicate.uuid;
    commit.modify(doc, id, |item| {
        if let Item::Sch(SchItem::Line(line)) = item {
            line.end = point;
        }
    })?;
    commit.add(doc, Item::Sch(SchItem::Line(duplicate)))?;
    if let Some(group) = commit.design().parent_group(doc, id) {
        commit.modify(doc, group, |item| {
            if let Some(members) = item.members_mut() {
                members.push(new_id);
            }
        })?;
    }
    Ok(new_id)
}

pub fn break_segments(commit: &mut Commit, doc: DocId, point: V2) -> Result<bool, CommandError> {
    let items = &commit.design().screen(doc).items;
    let ids: Vec<Kiid> = wires::buses_and_wires(items, point, true).into_iter().map(|index| items[index].uuid()).collect();
    for &id in &ids {
        break_segment(commit, doc, id, point)?;
    }
    Ok(!ids.is_empty())
}

pub fn add_junction(commit: &mut Commit, doc: DocId, point: V2) -> Result<Kiid, CommandError> {
    let junction = Junction { position: point, diameter: 0, color: Color::UNSPECIFIED, uuid: Kiid::random() };
    let id = junction.uuid;
    commit.add(doc, Item::Sch(SchItem::Junction(junction)))?;
    break_segments(commit, doc, point)?;
    Ok(id)
}

pub fn delete_junction(commit: &mut Commit, doc: DocId, id: Kiid) -> Result<(), CommandError> {
    let slot = commit.design().locate(doc, id).ok_or(CommandError::UnknownItem(id))?;
    let Item::Sch(SchItem::Junction(junction)) = commit.design().get(doc, slot) else {
        return Err(CommandError::Refused(format!("item {id} is not a junction")));
    };
    commit.remove(doc, id)?;
    let at = junction.position;
    let mut lines: Vec<(Line, bool, bool)> = lines_of(commit, doc)
        .into_iter()
        .filter(|line| matches!(line.layer, LineLayer::Wire | LineLayer::Bus) && (line.start == at || line.end == at))
        .map(|line| (line, false, false))
        .collect();
    let mut follow = 0;
    while follow + 1 < lines.len() {
        let mut second = follow + 1;
        while second < lines.len() {
            let ((first_line, first_deleted, _), (second_line, second_deleted, _)) = (&lines[follow], &lines[second]);
            second += 1;
            if *first_deleted || *second_deleted || !wires::is_parallel(second_line, first_line) {
                continue;
            }
            let is_end = |point: V2| point == first_line.start || point == first_line.end;
            if is_end(second_line.start) && is_end(second_line.end) {
                lines[follow].1 = true;
                continue;
            }
            if let Some((start, end)) = wires::merge_overlap(second_line, first_line, None) {
                let mut merged = first_line.clone();
                merged.start = start;
                merged.end = end;
                lines[follow].1 = true;
                lines[second - 1].1 = true;
                lines.push((merged, false, true));
            }
        }
        follow += 1;
    }
    for (line, deleted, added) in &lines {
        if *deleted && !*added {
            commit.remove(doc, line.uuid)?;
        }
    }
    for (line, deleted, added) in lines {
        if added && !deleted {
            commit.add(doc, Item::Sch(SchItem::Line(line)))?;
        }
    }
    Ok(())
}

pub fn trim_wire(commit: &mut Commit, doc: DocId, start: V2, end: V2) -> Result<bool, CommandError> {
    if start == end {
        return Ok(false);
    }
    for line in lines_of(commit, doc).into_iter().filter(|line| line.layer == LineLayer::Wire) {
        if !is_point_on_segment(line.start, line.end, start) || !is_point_on_segment(line.start, line.end, end) {
            continue;
        }
        if (line.start == start && line.end == end) || (line.start == end && line.end == start) {
            continue;
        }
        let mut current = line.uuid;
        let new_line = break_segment(commit, doc, current, start)?;
        if segment_contains(commit, doc, new_line, end) {
            current = new_line;
        }
        let new_line = break_segment(commit, doc, current, end)?;
        if segment_contains(commit, doc, new_line, start) {
            current = new_line;
        }
        commit.remove(doc, current)?;
        return Ok(true);
    }
    Ok(false)
}

fn segment_contains(commit: &Commit, doc: DocId, id: Kiid, point: V2) -> bool {
    let Some(slot) = commit.design().locate(doc, id) else { return false };
    match commit.design().get(doc, slot) {
        Item::Sch(SchItem::Line(line)) => is_point_on_segment(line.start, line.end, point),
        _ => false,
    }
}

pub fn simplify_wire_list(mut lines: Vec<Line>) -> Vec<Line> {
    let mut index = 0;
    while index < lines.len() {
        if lines[index].start == lines[index].end {
            lines.remove(index);
            continue;
        }
        if index + 1 == lines.len() {
            break;
        }
        if let Some((start, end)) = wires::merge_overlap(&lines[index], &lines[index + 1], None) {
            let mut merged = lines.remove(index + 1);
            merged.start = start;
            merged.end = end;
            lines[index] = merged;
        }
        index += 1;
    }
    lines
}

pub fn finish_segments(commit: &mut Commit, doc: DocId, lines: Vec<Line>) -> Result<Vec<Kiid>, CommandError> {
    let screen = commit.design().screen(doc);
    let connections = wires::connections(&screen.items, &screen.lib_symbols);
    let mut new_ends = Vec::new();
    let mut ids = Vec::new();
    for line in lines {
        new_ends.push(line.start);
        new_ends.push(line.end);
        new_ends.extend(connections.iter().copied().filter(|&point| is_point_on_segment(line.start, line.end, point)));
        ids.push(line.uuid);
        commit.add(doc, Item::Sch(SchItem::Line(line)))?;
    }
    clean_up(commit, doc)?;
    let screen = commit.design().screen(doc);
    let symbol_points: Vec<Vec<V2>> = screen
        .items
        .iter()
        .filter(|item| matches!(item, SchItem::Symbol(_)))
        .map(|item| wires::connection_points(item, &screen.lib_symbols))
        .collect();
    for points in symbol_points {
        if points.len() > 2 {
            continue;
        }
        for (index, &point) in points.iter().enumerate() {
            for &second in &points[index + 1..] {
                trim_wire(commit, doc, point, second)?;
            }
        }
    }
    for point in new_ends {
        let screen = commit.design().screen(doc);
        if wires::is_explicit_junction_needed(&screen.items, &screen.lib_symbols, point) {
            add_junction(commit, doc, point)?;
        }
    }
    Ok(ids)
}

#[cfg(test)]
mod tests;
