use std::collections::{BTreeSet, HashMap};

use crate::drawing_sheet::{PageInfo, PageSizeType};
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::sch::bounding_box::{label_bbox, symbol_body_bbox, symbol_field_bbox};
use crate::sch::connectivity::items::is_point_on_segment;
use crate::sch::field::FieldId;
use crate::sch::items::LineLayer;
use crate::sch::screen::SchItem;
use crate::sch::wires;

use super::{GRID, PAPERS};
use crate::core::CommandError;
use crate::core::commit::Commit;
use crate::core::design::{Design, DocId, Item};
use crate::core::sch_create::shown_reference;
use crate::core::sch_item::move_item;

const MM: i32 = 10_000;
const CELL: i32 = 2 * GRID;
const MARGIN: i32 = 12 * MM;
const TITLE: (i32, i32) = (122 * MM, 45 * MM);
const LARGEST_MM: i32 = 3048;

#[derive(Clone, Copy)]
struct Area {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

impl Area {
    fn of(a: V2, b: V2) -> Area {
        Area { x0: a.x.min(b.x), y0: a.y.min(b.y), x1: a.x.max(b.x), y1: a.y.max(b.y) }
    }

    fn boxed(bbox: Box2I) -> Area {
        Area::of(bbox.origin(), bbox.end())
    }

    fn merge(self, other: Area) -> Area {
        Area { x0: self.x0.min(other.x0), y0: self.y0.min(other.y0), x1: self.x1.max(other.x1), y1: self.y1.max(other.y1) }
    }

    fn overlaps(self, other: Area) -> bool {
        self.x0 < other.x1 && other.x0 < self.x1 && self.y0 < other.y1 && other.y0 < self.y1
    }

    fn holds(self, other: Area) -> bool {
        self.x0 <= other.x0 && self.y0 <= other.y0 && self.x1 >= other.x1 && self.y1 >= other.y1
    }
}

struct Piece {
    id: Kiid,
    area: Area,
    points: Vec<V2>,
    wire: Option<(V2, V2)>,
}

pub(super) fn is_new_sheet(design: &Design, doc: DocId, added: &BTreeSet<Kiid>) -> bool {
    !added.is_empty()
        && design.screen(doc).items.iter().all(|item| match item {
            SchItem::Symbol(_) | SchItem::Label(_) | SchItem::Sheet(_) => added.contains(&item.uuid()),
            SchItem::NoConnect(_) | SchItem::Junction(_) => true,
            _ => false,
        })
}

fn pieces(design: &Design, doc: DocId) -> Vec<Piece> {
    let screen = design.screen(doc);
    screen
        .items
        .iter()
        .filter_map(|item| {
            let (area, points, wire) = match item {
                SchItem::Symbol(symbol) => {
                    let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name());
                    let reference = shown_reference(design, doc, symbol);
                    let body = Area::boxed(symbol_body_bbox(symbol, lib, true, design.drawing.max_error));
                    let area = symbol.fields.iter().filter(|field| field.text.visible && !field.text.text.is_empty()).fold(body, |area, field| {
                        let text = if field.id == FieldId::Reference { reference.as_str() } else { field.text.text.as_str() };
                        area.merge(Area::boxed(symbol_field_bbox(symbol, field, text)))
                    });
                    (area, wires::symbol_pins(symbol, lib).iter().map(|pin| pin.position).collect(), None)
                }
                SchItem::Label(label) => (Area::boxed(label_bbox(label, &label.text.text, &design.drawing, &|_| String::new())), vec![label.text.pos], None),
                SchItem::Line(line) => (Area::of(line.start, line.end), vec![line.start, line.end], (line.layer == LineLayer::Wire).then_some((line.start, line.end))),
                SchItem::Junction(junction) => (Area::of(junction.position, junction.position), vec![junction.position], None),
                SchItem::NoConnect(flag) => (Area::of(flag.position, flag.position), vec![flag.position], None),
                SchItem::Sheet(sheet) => {
                    let frame = Area::of(sheet.position, sheet.position + sheet.size);
                    let area = sheet.fields.iter().filter(|field| field.text.visible).fold(frame, |area, field| area.merge(Area::of(field.text.pos, field.text.pos)));
                    (area, sheet.pins.iter().map(|pin| pin.text.pos).collect(), None)
                }
                _ => return None,
            };
            Some(Piece { id: item.uuid(), area, points, wire })
        })
        .collect()
}

fn root(parents: &mut [usize], mut index: usize) -> usize {
    while parents[index] != index {
        parents[index] = parents[parents[index]];
        index = parents[index];
    }
    index
}

fn join(parents: &mut [usize], one: usize, other: usize) {
    let (a, b) = (root(parents, one), root(parents, other));
    parents[a.max(b)] = a.min(b);
}

fn groups(pieces: &[Piece]) -> Vec<(Area, Vec<Kiid>)> {
    let mut parents: Vec<usize> = (0..pieces.len()).collect();
    let mut held: HashMap<(i32, i32), usize> = HashMap::new();
    for (index, piece) in pieces.iter().enumerate() {
        for point in &piece.points {
            let other = *held.entry((point.x, point.y)).or_insert(index);
            join(&mut parents, index, other);
        }
    }
    for (index, piece) in pieces.iter().enumerate() {
        let Some((start, end)) = piece.wire else { continue };
        for (&(x, y), &other) in &held {
            if is_point_on_segment(start, end, V2::new(x, y)) {
                join(&mut parents, index, other);
            }
        }
    }
    let mut found: Vec<Option<(Area, Vec<Kiid>)>> = pieces.iter().map(|_| None).collect();
    for (index, piece) in pieces.iter().enumerate() {
        let group = &mut found[root(&mut parents, index)];
        match group {
            Some((area, ids)) => {
                *area = area.merge(piece.area);
                ids.push(piece.id);
            }
            None => *group = Some((piece.area, vec![piece.id])),
        }
    }
    let mut groups: Vec<(Area, Vec<Kiid>)> = found.into_iter().flatten().collect();
    loop {
        groups.sort_by_key(|(area, _)| (area.x0, area.y0));
        let mut merged: Vec<(Area, Vec<Kiid>)> = Vec::new();
        let before = groups.len();
        for (area, ids) in groups {
            match merged.iter_mut().find(|(held, _)| held.overlaps(area)) {
                Some((held, list)) => {
                    *held = held.merge(area);
                    list.extend(ids);
                }
                None => merged.push((area, ids)),
            }
        }
        groups = merged;
        if groups.len() == before {
            return groups;
        }
    }
}

fn cut(free: &mut Vec<Area>, used: Area) {
    let mut next = Vec::new();
    for area in free.drain(..) {
        if !area.overlaps(used) {
            next.push(area);
            continue;
        }
        if used.x0 > area.x0 {
            next.push(Area { x1: used.x0, ..area });
        }
        if used.x1 < area.x1 {
            next.push(Area { x0: used.x1, ..area });
        }
        if used.y0 > area.y0 {
            next.push(Area { y1: used.y0, ..area });
        }
        if used.y1 < area.y1 {
            next.push(Area { y0: used.y1, ..area });
        }
    }
    for (index, area) in next.iter().enumerate() {
        let inside = next.iter().enumerate().any(|(other, held)| other != index && held.holds(*area) && (!area.holds(*held) || other < index));
        if !inside {
            free.push(*area);
        }
    }
}

fn pack(sizes: &[(i32, i32)], width: i32, height: i32) -> Option<Vec<V2>> {
    let mut free = vec![Area { x0: MARGIN, y0: MARGIN, x1: width - MARGIN, y1: height - MARGIN }];
    cut(&mut free, Area { x0: width - TITLE.0, y0: height - TITLE.1, x1: width, y1: height });
    sizes
        .iter()
        .map(|&(w, h)| {
            let spot = free.iter().filter(|area| area.x1 - area.x0 >= w && area.y1 - area.y0 >= h).min_by_key(|area| (area.y0 + h, area.x0))?;
            let at = V2::new(spot.x0, spot.y0);
            cut(&mut free, Area { x0: at.x, y0: at.y, x1: at.x + w, y1: at.y + h });
            Some(at)
        })
        .collect()
}

fn custom_sizes() -> impl Iterator<Item = (i32, i32)> {
    let (_, width, height) = PAPERS[PAPERS.len() - 1];
    (11..).map(move |tenth| (width * tenth / 10, height * tenth / 10)).take_while(|&(width, _)| width <= LARGEST_MM)
}

pub(super) fn fit_page(commit: &mut Commit, doc: DocId) -> Result<(), CommandError> {
    let DocId::Screen(index) = doc else { return Ok(()) };
    let mut groups = groups(&pieces(commit.design(), doc));
    if groups.is_empty() {
        return Ok(());
    }
    groups.sort_by_key(|(area, _)| (std::cmp::Reverse(i64::from(area.x1 - area.x0) * i64::from(area.y1 - area.y0)), area.y0, area.x0));
    let room = |length: i32| (length + CELL - 1).div_euclid(CELL) * CELL + CELL;
    let sizes: Vec<(i32, i32)> = groups.iter().map(|(area, _)| (room(area.x1 - area.x0), room(area.y1 - area.y0))).collect();
    let standard = PAPERS.iter().find_map(|&(kind, width, height)| {
        pack(&sizes, width * MM, height * MM).map(|spots| (PageInfo::standard(kind, false), spots))
    });
    let found = standard.or_else(|| {
        custom_sizes().find_map(|(width, height)| {
            let spots = pack(&sizes, width * MM, height * MM)?;
            let mut page = PageInfo::with_user_size(PageSizeType::User);
            page.set_user_size_mm(f64::from(width), f64::from(height));
            Some((page, spots))
        })
    });
    let Some((page, spots)) = found else { return Ok(()) };
    let up = |length: i32| (length + GRID - 1).div_euclid(GRID) * GRID;
    for ((area, ids), spot) in groups.into_iter().zip(spots) {
        let by = V2::new(up(spot.x - area.x0), up(spot.y - area.y0));
        if by == V2::ZERO {
            continue;
        }
        for id in ids {
            commit.modify(doc, id, |item| {
                if let Item::Sch(item) = item {
                    move_item(item, by);
                }
            })?;
        }
    }
    commit.edit_screen_settings(index, |settings| {
        settings.page = page;
        Ok(())
    })
}

pub(super) fn centre(commit: &mut Commit, doc: DocId) -> Result<(), CommandError> {
    let design = commit.design();
    let screen = design.screen(doc);
    let pieces = pieces(design, doc);
    if pieces.len() != screen.items.len() {
        return Ok(());
    }
    let Some(all) = pieces.iter().map(|piece| piece.area).reduce(Area::merge) else { return Ok(()) };
    let (width, height) = (screen.page.width_mm() as i32 * MM, screen.page.height_mm() as i32 * MM);
    let spare = |room: i32, used: i32| (room - 2 * MARGIN - used).div_euclid(2);
    let above = spare(height - TITLE.1 + MARGIN, all.y1 - all.y0);
    let across = spare(width, all.x1 - all.x0);
    let beside = spare(width - TITLE.0 + MARGIN, all.x1 - all.x0);
    let down = spare(height, all.y1 - all.y0);
    let (left, top) = if above >= 0 && across >= 0 {
        (across, above)
    } else if beside >= 0 && down >= 0 {
        (beside, down)
    } else {
        return Ok(());
    };
    let whole = |length: i32| (length + GRID / 2).div_euclid(GRID) * GRID;
    let by = V2::new(whole(MARGIN + left - all.x0), whole(MARGIN + top - all.y0));
    if by == V2::ZERO {
        return Ok(());
    }
    for id in pieces.into_iter().map(|piece| piece.id) {
        commit.modify(doc, id, |item| {
            if let Item::Sch(item) = item {
                move_item(item, by);
            }
        })?;
    }
    Ok(())
}
