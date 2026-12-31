// Port of KiCad 10.0.8 eeschema/tools/sch_edit_tool.cpp (DoDelete), with SCH_SCREEN::GetItem (eeschema/sch_screen.cpp)
// and SCH_JUNCTION::HitTest (eeschema/sch_junction.cpp).

use std::collections::BTreeSet;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::bounding_box::junction_radius;
use crate::sch::screen::SchItem;
use crate::sch::wires;

use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::{CommandError, sch_wire};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Deletable {
    Item(Kiid),
    SheetPin { sheet: Kiid, pin: Kiid },
    TableCell { table: Kiid, cell: Kiid },
}

pub(super) fn delete_schematic_items(commit: &mut Commit, ids: &[Kiid]) -> Result<Vec<Kiid>, CommandError> {
    let mut rest = Vec::new();
    let mut screens: Vec<(DocId, Vec<Deletable>)> = Vec::new();
    for &id in ids {
        let Some((doc, target)) = deletable(commit.design(), id)? else {
            rest.push(id);
            continue;
        };
        let at = match screens.iter().position(|(other, _)| *other == doc) {
            Some(at) => at,
            None => {
                screens.push((doc, Vec::new()));
                screens.len() - 1
            }
        };
        if !screens[at].1.contains(&target) {
            screens[at].1.push(target);
        }
    }
    for (doc, targets) in screens {
        do_delete(commit, doc, &targets)?;
    }
    Ok(rest)
}

fn deletable(design: &Design, id: Kiid) -> Result<Option<(DocId, Deletable)>, CommandError> {
    match design.find_one(id) {
        Ok((DocId::Board, _)) | Err(CommandError::UnknownItem(_)) => Ok(None),
        Ok((doc @ DocId::Screen(_), _)) => Ok(Some((doc, Deletable::Item(id)))),
        Ok((DocId::Footprint(_) | DocId::DrawingSheet | DocId::SymbolLib(_), _)) => Err(CommandError::argument("ids", format!("{id} is a library document, not an item in one; footprint.delete removes a footprint from its library"))),
        Err(CommandError::InsideItem { parent, .. }) => {
            let Ok((doc @ DocId::Screen(_), _)) = design.find_one(parent) else { return Ok(None) };
            Ok(match design.sch_item(doc, parent) {
                Some(SchItem::Sheet(_)) => Some((doc, Deletable::SheetPin { sheet: parent, pin: id })),
                Some(SchItem::Table(_)) => Some((doc, Deletable::TableCell { table: parent, cell: id })),
                _ => None,
            })
        }
        Err(error) => Err(error),
    }
}

fn do_delete(commit: &mut Commit, doc: DocId, targets: &[Deletable]) -> Result<(), CommandError> {
    let design = commit.design();
    let in_selected_group = |mut id: Kiid| {
        while let Some(group) = design.parent_group(doc, id) {
            if targets.contains(&Deletable::Item(group)) {
                return true;
            }
            id = group;
        }
        false
    };
    let targets: Vec<Deletable> =
        targets.iter().copied().filter(|target| !matches!(target, Deletable::Item(id) if in_selected_group(*id))).collect();
    let mut points: Vec<V2> = Vec::new();
    let mut marked: BTreeSet<Kiid> = BTreeSet::new();
    let mut group_junctions: Vec<Kiid> = Vec::new();
    for &target in &targets {
        let screen = commit.design().screen(doc);
        match target {
            Deletable::SheetPin { sheet, pin } => {
                if let Some(SchItem::Sheet(item)) = screen.items.iter().find(|item| item.uuid() == sheet) {
                    points.extend(item.pins.iter().filter(|p| p.uuid == pin).map(|p| p.text.pos));
                }
                if !targets.contains(&Deletable::Item(sheet)) {
                    commit.modify(doc, sheet, |item| {
                        if let Item::Sch(SchItem::Sheet(sheet)) = item {
                            sheet.pins.retain(|p| p.uuid != pin);
                        }
                    })?;
                }
            }
            Deletable::TableCell { table, cell } => commit.modify(doc, table, |item| {
                if let Item::Sch(SchItem::Table(table)) = item {
                    table.cells.iter_mut().filter(|c| c.uuid == cell).for_each(|c| c.text.text.clear());
                }
            })?,
            Deletable::Item(id) => {
                let Some(item) = screen.items.iter().find(|item| item.uuid() == id).cloned() else { continue };
                if wires::is_connectable(&item) {
                    points.extend(wires::connection_points(&item, &screen.lib_symbols));
                }
                match item {
                    SchItem::Junction(_) => {
                        marked.insert(id);
                    }
                    SchItem::Group(_) => {
                        for (_, member) in commit.expand_groups(&[id])?.into_iter().skip(1) {
                            let screen = commit.design().screen(doc);
                            match screen.items.iter().find(|item| item.uuid() == member) {
                                Some(SchItem::Junction(_)) => {
                                    marked.insert(member);
                                    group_junctions.push(member);
                                }
                                Some(_) => commit.remove(doc, member)?,
                                None => {}
                            }
                        }
                        commit.remove(doc, id)?;
                    }
                    _ => commit.remove(doc, id)?,
                }
            }
        }
    }
    for point in points {
        let Some(junction) = junction_at(commit.design(), doc, point) else { continue };
        let screen = commit.design().screen(doc);
        let explicit = || {
            let unmarked: Vec<SchItem> = screen.items.iter().filter(|item| !marked.contains(&item.uuid())).cloned().collect();
            wires::is_explicit_junction(&unmarked, &screen.lib_symbols, point)
        };
        if marked.contains(&junction) || !explicit() {
            sch_wire::delete_junction(commit, doc, junction)?;
        }
    }
    for junction in group_junctions {
        if commit.design().locate(doc, junction).is_some() {
            commit.remove(doc, junction)?;
        }
    }
    Ok(())
}

pub(super) fn junction_at(design: &Design, doc: DocId, point: V2) -> Option<Kiid> {
    design.screen(doc).items.iter().find_map(|item| {
        let SchItem::Junction(junction) = item else { return None };
        let radius = i64::from(junction_radius(junction, &design.drawing));
        let (dx, dy) = (i64::from(point.x) - i64::from(junction.position.x), i64::from(point.y) - i64::from(junction.position.y));
        let distance = dx * dx + dy * dy;
        (distance == 0 || distance < radius * radius).then_some(junction.uuid)
    })
}
