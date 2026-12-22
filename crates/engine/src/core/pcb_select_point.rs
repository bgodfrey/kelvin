// Port of KiCad 10.0.8 pcbnew/tools/pcb_selection_tool.cpp (selectPoint, GuessSelectionCandidates, hitTestDistance),
// pcbnew/collectors.cpp (GENERAL_COLLECTOR::Inspect and Collect, with the guide of getCollectorsGuide) and
// pcbnew/footprint.cpp (GetCoverageArea, CoverageRatio), for the board editor with every element visible, where
// pruneObscuredSelectionCandidates changes nothing and no selection restricts FilterCollectorForFootprints.

use crate::core::ReadScope;
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use serde_json::{Value as Json, json};

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::convert_basic_shapes_to_polygon::{transform_arc_to_polygon, transform_circle_to_polygon, transform_oval_to_polygon};
use crate::geom::seg::Seg;
use crate::geom::shape::{ARC_LOW_DEF, ErrorLoc, Shape};
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_rect::ShapeRect;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef as ConnRef;
use crate::pcb::drc::geometry::zone_outline_poly_set;
use crate::pcb::expr::item::ItemId;
use crate::pcb::footprint::Footprint;
use crate::pcb::footprint_hull::{bounding_hull, polygon_area, transform_pads_to_poly_set};
use crate::pcb::item::Drawing;
use crate::pcb::footprint_layers::{hit_test_on_layer_rect, layer_bounding_box};
use crate::pcb::item_bbox::{footprint_bbox, point_bbox};
use crate::pcb::item_hit::{
    TextHitBox, drawing_hit_point, footprint_hit_point, pad_hit_point, point_hit_point, text_hit_point, track_hit_point, zone_hit_for_corner,
    zone_hit_for_edge,
};
use crate::pcb::layer::{B_SILKS, F_SILKS, Lset, PCB_LAYER_ID_COUNT, PcbLayerId, UNDEFINED_LAYER};
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::pad_geom::PadEffectiveShape;
use crate::pcb::shape::ShapeType;
use crate::pcb::text::Text;
use crate::pcb::text_polygons::{effective_text_shape, rendered_text_to_poly_set, simplified_rendered_text, text_to_polygon};
use crate::pcb::track::BoardTrack;
use crate::pcb::units::ki_round;
use crate::pcb::zone::Zone;

use super::args::{ArgDef, ArgKind, Args};
use super::pcb_item::BoardRef;
use super::pcb_property::layer_by_name;
use super::design::Design;
use super::pcb_select::{Candidate, ENTERED_DOC, FILTER_DOC, Scope, SelectionFilter, item_id};
use super::queries::QueryDef;
use super::{CommandError, Engine};

pub(super) const SELECT_POINT: QueryDef = QueryDef {
    name: "board.select_point",
    effects: &[],
    scope: ReadScope::Board,
    title: "Select at a point",
    description: "Returns the ids that KiCad's selection tool selects with a click at point. More than one id is what \
                  KiCad's disambiguation menu offers. KiCad hits within 5 screen pixels, prefers the active layer, \
                  and gives way to the closest and then the smallest item under the cursor. entered_group comes back \
                  null when the point is outside the entered group, as KiCad leaves the group then. untested lists \
                  items whose geometry is not ported (dimensions, text boxes, tables, barcodes, reference images, \
                  targets); when one of them is a candidate, the ids are every candidate, as KiCad's menu shows them \
                  before its guesses. A tuning pattern hits on its tracks only: its outline is not ported.",
    args: &[
        ArgDef::new("point", ArgKind::Point, "The click [x, y] in nanometres.").required(),
        ArgDef::new("pixel", ArgKind::Number, "The size of a screen pixel in nanometres, from the zoom.").required(),
        ArgDef::new("layer", ArgKind::Text, "The active layer.").default("\"F.Cu\""),
        ArgDef::new(
            "viewport",
            ArgKind::Box,
            "The visible area [x1, y1, x2, y2] in nanometres: a footprint larger than it comes last. Without it, no \
             footprint is larger than the view.",
        ),
        ArgDef::new("zone_fills", ArgKind::Bool, "Whether zone fills show, so that a click inside a fill hits the zone.").default("true"),
        ArgDef::new("hidden_layers", ArgKind::Texts, "Layer names treated as hidden, such as [\"B.Cu\"]: their items are not selectable. Omit to hide none."),
        ArgDef::new(
            "high_contrast",
            ArgKind::Bool,
            "High-contrast mode: only items on the active layer are selectable, and a footprint needs a hit on it.",
        )
        .default("false"),
        ArgDef::new("on_drag", ArgKind::Bool, "The click starts a drag: locked items are left out.").default("false"),
        ArgDef::new("filter", ArgKind::Json, "An object of booleans that are all true by default: locked_items, footprints, text, tracks, vias, pads, graphics, zones, keepouts, dimensions, points, other_items; such as {\"zones\":false}. Omit to select every kind."),
        ArgDef::new("entered_group", ArgKind::Id, "A group id to select inside: items outside it are left out and its members are returned in place of the group. Omit to select at the top level."),
    ],
    run: select_point,
};

const MAX_SLOP: i32 = 5;
const CACHE_ENTRIES: usize = 512;

pub struct PickGeometry {
    hulls: Vec<OnceLock<Option<ShapePolySet>>>,
    zone_areas: Vec<OnceLock<f64>>,
    texts: OnceLock<Vec<(ItemId, TextHitBox)>>,
    rendered: Mutex<(i32, HashMap<(ItemId, bool), ShapePolySet>)>,
    text_covers: Mutex<(i32, HashMap<ItemId, ShapePolySet>)>,
    text_areas: Mutex<(i32, HashMap<ItemId, f64>)>,
    own_covers: Mutex<(i32, HashMap<usize, Option<ShapePolySet>>)>,
}

fn cached<K: Hash + Eq, T: Clone>(cache: &Mutex<(i32, HashMap<K, T>)>, margin: i32, key: K, make: impl FnOnce() -> T) -> T {
    {
        let mut entries = cache.lock().unwrap_or_else(PoisonError::into_inner);
        if entries.0 != margin {
            *entries = (margin, HashMap::new());
        }
        if let Some(found) = entries.1.get(&key) {
            return found.clone();
        }
    }
    let made = make();
    let mut entries = cache.lock().unwrap_or_else(PoisonError::into_inner);
    if entries.0 == margin {
        if entries.1.len() >= CACHE_ENTRIES {
            entries.1.clear();
        }
        entries.1.insert(key, made.clone());
    }
    made
}

fn holds<K: Hash + Eq, T>(cache: &Mutex<(i32, HashMap<K, T>)>, margin: i32, key: &K) -> bool {
    let entries = cache.lock().unwrap_or_else(PoisonError::into_inner);
    entries.0 == margin && entries.1.contains_key(key)
}

fn text_of(board: &Board, item: ItemId) -> Option<(Option<&Footprint>, &Text)> {
    match candidate_of(board, item)? {
        Candidate::Field(footprint, field) => Some((Some(footprint), &field.text)),
        Candidate::FpDrawing(footprint, Drawing::Text(text)) => Some((Some(footprint), text)),
        Candidate::Item(BoardRef::Drawing(Drawing::Text(text))) => Some((None, text)),
        _ => None,
    }
}

fn footprint_index(board: &Board, footprint: &Footprint) -> Option<usize> {
    board.footprints.iter().position(|candidate| std::ptr::eq(&**candidate, footprint))
}

fn par_map<T: Sync, R: Send>(items: &[T], threads: usize, work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = threads.min(items.len());
    if threads <= 1 {
        return items.iter().map(work).collect();
    }
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let k = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(k) else { break };
                        out.push((k, work(item)));
                    }
                    out
                })
            })
            .collect();
        workers.into_iter().flat_map(|worker| worker.join().expect("a pick worker finishes")).collect()
    });
    done.sort_by_key(|&(k, _)| k);
    done.into_iter().map(|(_, result)| result).collect()
}

fn kept_places<T>(old: &[T], new: &[T], uuid: impl Fn(&T) -> Kiid, same: impl Fn(&T, &T) -> bool) -> Vec<Option<usize>> {
    let at: HashMap<Kiid, usize> = new.iter().enumerate().map(|(j, item)| (uuid(item), j)).collect();
    let olds: HashMap<Kiid, usize> = old.iter().enumerate().map(|(i, item)| (uuid(item), i)).collect();
    if at.len() != new.len() || olds.len() != old.len() {
        return vec![None; old.len()];
    }
    old.iter().map(|item| at.get(&uuid(item)).copied().filter(|&j| same(item, &new[j]))).collect()
}

fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

enum FillJob {
    Hull(usize),
    Text(usize),
    Zone(usize),
}

impl PickGeometry {
    pub fn new(board: &Board) -> PickGeometry {
        PickGeometry {
            hulls: board.footprints.iter().map(|_| OnceLock::new()).collect(),
            zone_areas: board.zones.iter().map(|_| OnceLock::new()).collect(),
            texts: OnceLock::new(),
            rendered: Mutex::default(),
            text_covers: Mutex::default(),
            text_areas: Mutex::default(),
            own_covers: Mutex::default(),
        }
    }

    pub fn carried(old: std::sync::Arc<PickGeometry>, old_board: &Board, board: &Board) -> PickGeometry {
        let footprints = kept_places(&old_board.footprints, &board.footprints, |fp| fp.uuid, |a, b| std::ptr::eq::<Footprint>(&**a, &**b) || a == b);
        let drawings = if std::ptr::eq(&*old_board.drawings, &*board.drawings) { (0..board.drawings.len()).map(Some).collect() } else { kept_places(&old_board.drawings, &board.drawings, Drawing::uuid, |a, b| a == b) };
        let zones = if crate::pcb::shared::Shared::all_ptr_eq(&old_board.zones, &board.zones) { (0..board.zones.len()).map(Some).collect() } else { kept_places(&old_board.zones, &board.zones, |zone| zone.uuid, |a, b| a == b) };
        let place = |list: &[Option<usize>], i: u32| list.get(i as usize).copied().flatten().map(|j| j as u32);
        let moved = |item: ItemId| -> Option<ItemId> {
            Some(match item {
                ItemId::Drawing(d) => ItemId::Drawing(place(&drawings, d)?),
                ItemId::TableCell { table, cell } => ItemId::TableCell { table: place(&drawings, table)?, cell },
                ItemId::Zone(z) => ItemId::Zone(place(&zones, z)?),
                ItemId::Footprint(f) => ItemId::Footprint(place(&footprints, f)?),
                ItemId::Field { footprint, field } => ItemId::Field { footprint: place(&footprints, footprint)?, field },
                ItemId::Pad { footprint, pad } => ItemId::Pad { footprint: place(&footprints, footprint)?, pad },
                ItemId::FpDrawing { footprint, drawing } => ItemId::FpDrawing { footprint: place(&footprints, footprint)?, drawing },
                ItemId::FpTableCell { footprint, table, cell } => ItemId::FpTableCell { footprint: place(&footprints, footprint)?, table, cell },
                ItemId::FpZone { footprint, zone } => ItemId::FpZone { footprint: place(&footprints, footprint)?, zone },
                ItemId::FpPoint { footprint, point } => ItemId::FpPoint { footprint: place(&footprints, footprint)?, point },
                ItemId::FpGroup { footprint, group } => ItemId::FpGroup { footprint: place(&footprints, footprint)?, group },
                ItemId::Track(_) | ItemId::Group(_) | ItemId::Generator(_) | ItemId::Point(_) => return None,
            })
        };
        fn moved_cells<T>(cells: Vec<T>, places: &[Option<usize>], len: usize, empty: impl Fn() -> T) -> Vec<T> {
            let mut fresh: Vec<T> = (0..len).map(|_| empty()).collect();
            for (cell, place) in cells.into_iter().zip(places) {
                if let Some(at) = place {
                    fresh[*at] = cell;
                }
            }
            fresh
        }
        fn moved_entries<K: Hash + Eq, T>(cache: Mutex<(i32, HashMap<K, T>)>, moved: impl Fn(K) -> Option<K>) -> Mutex<(i32, HashMap<K, T>)> {
            let (margin, entries) = cache.into_inner().unwrap_or_else(PoisonError::into_inner);
            Mutex::new((margin, entries.into_iter().filter_map(|(key, value)| Some((moved(key)?, value))).collect()))
        }
        let old = std::sync::Arc::try_unwrap(old).unwrap_or_else(|shared| shared.copy());
        let PickGeometry { hulls, zone_areas, texts, rendered, text_covers, text_areas, own_covers } = old;
        let carried_texts = OnceLock::new();
        if let Some(old_boxes) = texts.into_inner() {
            let mut kept: HashMap<ItemId, TextHitBox> = old_boxes.into_iter().filter_map(|(item, hit_box)| Some((moved(item)?, hit_box))).collect();
            let boxes = board_texts(board).into_iter().map(|(item, footprint, text)| (item, kept.remove(&item).unwrap_or_else(|| TextHitBox::of(board, footprint, text)))).collect();
            let _ = carried_texts.set(boxes);
        }
        PickGeometry {
            hulls: moved_cells(hulls, &footprints, board.footprints.len(), OnceLock::new),
            zone_areas: moved_cells(zone_areas, &zones, board.zones.len(), OnceLock::new),
            texts: carried_texts,
            rendered: moved_entries(rendered, |(item, outside)| Some((moved(item)?, outside))),
            text_covers: moved_entries(text_covers, moved),
            text_areas: moved_entries(text_areas, moved),
            own_covers: moved_entries(own_covers, |f| place(&footprints, f as u32).map(|g| g as usize)),
        }
    }

    fn copy(&self) -> PickGeometry {
        fn locked<T: Clone>(cache: &Mutex<T>) -> Mutex<T> {
            Mutex::new(cache.lock().unwrap_or_else(PoisonError::into_inner).clone())
        }
        PickGeometry {
            hulls: self.hulls.clone(),
            zone_areas: self.zone_areas.clone(),
            texts: self.texts.clone(),
            rendered: locked(&self.rendered),
            text_covers: locked(&self.text_covers),
            text_areas: locked(&self.text_areas),
            own_covers: locked(&self.own_covers),
        }
    }

    #[cfg(test)]
    pub(super) fn wrong_entries(&self, board: &Board) -> Vec<String> {
        fn held<K: Clone, T: Clone>(cache: &Mutex<(i32, HashMap<K, T>)>) -> (i32, Vec<(K, T)>) {
            let held = cache.lock().unwrap_or_else(PoisonError::into_inner);
            (held.0, held.1.iter().map(|(key, value)| (key.clone(), value.clone())).collect())
        }
        let truth = PickGeometry::new(board);
        let mut wrong = Vec::new();
        for ((item, outside), value) in held(&self.rendered).1 {
            let error_loc = if outside { ErrorLoc::Outside } else { ErrorLoc::Inside };
            let right = text_of(board, item).map(|(footprint, text)| truth.rendered(board, footprint, text, item, error_loc));
            if right.map(|right| format!("{right:?}")) != Some(format!("{value:?}")) {
                wrong.push(format!("rendered {item:?} {outside}"));
            }
        }
        for (item, value) in held(&self.text_covers).1 {
            let right = text_of(board, item).map(|(footprint, text)| truth.text_cover(board, footprint, text, item));
            if right.map(|right| format!("{right:?}")) != Some(format!("{value:?}")) {
                wrong.push(format!("text cover {item:?}"));
            }
        }
        let (margin, areas) = held(&self.text_areas);
        for (item, value) in areas {
            let right = text_of(board, item).map(|(footprint, text)| truth.text_area(board, footprint, text, item, margin));
            if right.map(f64::to_bits) != Some(value.to_bits()) {
                wrong.push(format!("text area {item:?}"));
            }
        }
        let (margin, covers) = held(&self.own_covers);
        for (f, value) in covers {
            if f >= board.footprints.len() || format!("{:?}", truth.own_cover(board, f, margin)) != format!("{value:?}") {
                wrong.push(format!("own cover {f}"));
            }
        }
        wrong.sort();
        wrong
    }

    #[cfg(test)]
    pub(super) fn differing_content(&self, other: &PickGeometry) -> Vec<String> {
        let cells = |hulls: &[OnceLock<Option<ShapePolySet>>]| hulls.iter().map(|cell| format!("{:?}", cell.get())).collect::<Vec<_>>();
        let areas = |zones: &[OnceLock<f64>]| zones.iter().map(|cell| cell.get().map(|area| area.to_bits())).collect::<Vec<_>>();
        let mut differing = Vec::new();
        let (a, b) = (cells(&self.hulls), cells(&other.hulls));
        differing.extend((0..a.len().max(b.len())).filter(|&f| a.get(f) != b.get(f)).map(|f| format!("hull {f}")));
        if areas(&self.zone_areas) != areas(&other.zone_areas) {
            differing.push("zone areas".into());
        }
        let (a, b) = (self.texts.get().map(Vec::as_slice).unwrap_or_default(), other.texts.get().map(Vec::as_slice).unwrap_or_default());
        differing.extend((0..a.len().max(b.len())).filter(|&k| a.get(k) != b.get(k)).map(|k| format!("text box {k}: {:?} / {:?}", a.get(k).map(|t| t.0), b.get(k).map(|t| t.0))));
        differing
    }

    pub fn prepare(&self, board: &Board) {
        let texts = board_texts(board);
        self.texts.get_or_init(|| hit_boxes(board, &texts));
    }

    pub fn fill(&self, board: &Board, going: impl Fn() -> bool + Sync) {
        let texts = board_texts(board);
        self.texts.get_or_init(|| hit_boxes(board, &texts));
        let jobs: Vec<FillJob> =
            (0..board.footprints.len()).map(FillJob::Hull).chain((0..texts.len()).map(FillJob::Text)).chain((0..board.zones.len()).map(FillJob::Zone)).collect();
        par_map(&jobs, (cores() / 2).max(1), |job| {
            if !going() {
                return;
            }
            match *job {
                FillJob::Hull(f) => {
                    self.hull(board, f);
                }
                FillJob::Text(k) => {
                    let (item, footprint, text) = texts[k];
                    if footprint.is_some() {
                        self.rendered(board, footprint, text, item, ErrorLoc::Outside);
                    }
                    self.text_cover(board, footprint, text, item);
                }
                FillJob::Zone(z) => {
                    self.zone_area(board, &board.zones[z]);
                }
            }
        });
    }

    pub fn cold(&self, board: &Board, items: &[ItemId], pixel: f64) -> Vec<ItemId> {
        let margin = ki_round(f64::from(MAX_SLOP) * pixel);
        items
            .iter()
            .copied()
            .filter(|&item| match item {
                ItemId::Footprint(f) => self.hulls.get(f as usize).is_some_and(|hull| hull.get().is_none()) || !holds(&self.own_covers, margin, &(f as usize)),
                ItemId::Zone(z) => self.zone_areas.get(z as usize).is_some_and(|area| area.get().is_none()),
                _ => text_of(board, item).is_some() && (!holds(&self.text_areas, margin, &item) || !holds(&self.text_covers, 0, &item)),
            })
            .collect()
    }

    pub fn warm(&self, board: &Board, items: &[ItemId], pixel: f64) {
        let margin = ki_round(f64::from(MAX_SLOP) * pixel);
        par_map(items, cores(), |&item| match item {
            ItemId::Footprint(f) if (f as usize) < board.footprints.len() => {
                self.hull(board, f as usize);
                self.own_cover(board, f as usize, margin);
            }
            ItemId::Zone(z) => {
                if let Some(zone) = board.zones.get(z as usize) {
                    self.zone_area(board, zone);
                }
            }
            _ => {
                if let Some((footprint, text)) = text_of(board, item) {
                    self.text_area(board, footprint, text, item, margin);
                    self.text_cover(board, footprint, text, item);
                }
            }
        });
    }

    pub fn hull(&self, board: &Board, footprint: usize) -> Option<&ShapePolySet> {
        self.hulls.get(footprint)?.get_or_init(|| bounding_hull(board, &board.footprints[footprint])).as_ref()
    }

    pub fn hit_test_accurate(&self, board: &Board, footprint: usize, position: V2, accuracy: i32) -> Option<bool> {
        Some(self.hull(board, footprint)?.collide_point(position, accuracy, None, None))
    }

    fn hull_of(&self, board: &Board, footprint: &Footprint) -> Option<ShapePolySet> {
        match footprint_index(board, footprint) {
            Some(index) => self.hull(board, index).cloned(),
            None => bounding_hull(board, footprint),
        }
    }

    fn zone_area(&self, board: &Board, zone: &Zone) -> f64 {
        match board.zones.iter().position(|item| std::ptr::eq(&**item, zone)).and_then(|index| self.zone_areas.get(index)) {
            Some(cell) => *cell.get_or_init(|| zone_coverage_area(zone)),
            None => zone_coverage_area(zone),
        }
    }

    fn rendered(&self, board: &Board, footprint: Option<&Footprint>, text: &Text, item: ItemId, error_loc: ErrorLoc) -> ShapePolySet {
        cached(&self.rendered, 0, (item, error_loc == ErrorLoc::Outside), || simplified_rendered_text(board, footprint, text, ARC_LOW_DEF, error_loc))
    }

    fn text_cover(&self, board: &Board, footprint: Option<&Footprint>, text: &Text, item: ItemId) -> ShapePolySet {
        cached(&self.text_covers, 0, item, || {
            let mut polygon = ShapePolySet::new();
            text_to_polygon(board, footprint, text, &mut polygon, 0, ARC_LOW_DEF, ErrorLoc::Outside);
            polygon
        })
    }

    fn text_area(&self, board: &Board, footprint: Option<&Footprint>, text: &Text, item: ItemId, text_margin: i32) -> f64 {
        cached(&self.text_areas, text_margin, item, || {
            let mut poly = ShapePolySet::new();
            let shape = simplified_rendered_text(board, footprint, text, ARC_LOW_DEF, ErrorLoc::Inside);
            rendered_text_to_poly_set(text, footprint.is_some(), shape, text.knockout, &mut poly, text_margin, ARC_LOW_DEF, ErrorLoc::Inside);
            polygon_area(&mut poly)
        })
    }

    fn own_cover(&self, board: &Board, f: usize, text_margin: i32) -> Option<ShapePolySet> {
        cached(&self.own_covers, text_margin, f, || {
            let footprint = &board.footprints[f];
            let mut texts: Vec<(ItemId, &Text)> = Vec::new();
            for (d, drawing) in footprint.drawings.iter().enumerate() {
                if footprint.private_layers.contains(drawing.layer()) {
                    continue;
                }
                match drawing {
                    Drawing::Text(text) => texts.push((ItemId::FpDrawing { footprint: f as u32, drawing: d as u32 }, text)),
                    Drawing::TextBox(_) => return None,
                    _ => {}
                }
            }
            let fields = footprint.fields.iter().enumerate().filter(|(_, field)| field.text.base.visible);
            texts.extend(fields.map(|(k, field)| (ItemId::Field { footprint: f as u32, field: k as u32 }, &field.text)));
            let mut covered = ShapePolySet::new();
            transform_pads_to_poly_set(board, footprint, &mut covered, ARC_LOW_DEF, ErrorLoc::Outside);
            let inflated = par_map(&texts, cores(), |&(item, text)| {
                let mut buffer = ShapePolySet::new();
                let shape = self.rendered(board, Some(footprint), text, item, ErrorLoc::Outside);
                rendered_text_to_poly_set(text, true, shape, text.knockout, &mut buffer, text_margin, ARC_LOW_DEF, ErrorLoc::Outside);
                buffer
            });
            for buffer in &inflated {
                covered.append_set(buffer);
            }
            Some(covered)
        })
    }
}

pub struct Flashes(HashMap<(ConnRef, PcbLayerId), bool>);

pub fn pad_flashes(design: &Design, items: &[ItemId]) -> Option<Flashes> {
    let (connectivity, (_, board)) = design.connectivity().zip(design.board.as_ref())?;
    let mut flashes = HashMap::new();
    for &item in items {
        let ItemId::Pad { footprint, pad } = item else { continue };
        let Some(found) = board.footprints.get(footprint as usize).and_then(|f| f.pads.get(pad as usize)) else { continue };
        if found.attribute != PadAttrib::Pth {
            continue;
        }
        let at = ConnRef::Pad { footprint, pad };
        for layer in found.padstack.unique_layers() {
            flashes.insert((at, layer), connectivity.flash_layer(board, at, layer));
        }
    }
    Some(Flashes(flashes))
}

fn flashed(scope: &Scope, guide: &Guide, item: ConnRef, layer: PcbLayerId) -> bool {
    match scope.has_connectivity() {
        Some(connectivity) => connectivity.flash_layer(scope.board, item, layer),
        None => layer == UNDEFINED_LAYER || guide.flashes.expect("a scope without connectivity has the flashes of its pads").0[&(item, layer)],
    }
}

struct Guide<'a> {
    geometry: &'a PickGeometry,
    flashes: Option<&'a Flashes>,
    layer: PcbLayerId,
    pixel: f64,
    accuracy: i32,
    zone_fills: bool,
    viewport: Option<Box2I>,
}

fn to_i32(value: i64, name: &str) -> Result<i32, CommandError> {
    i32::try_from(value).map_err(|_| CommandError::argument(name, format!("{value} is outside the board's coordinate range")))
}

fn select_point(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let [x, y] = args.point("point");
    let position = V2::new(to_i32(x, "point")?, to_i32(y, "point")?);
    let pixel = args.number("pixel");
    if pixel <= 0.0 {
        return Err(CommandError::argument("pixel", format!("{pixel} is not a positive size")));
    }
    let mut scope = Scope::new(engine, args, args.opt_id("entered_group"))?;
    let board = scope.board;
    let layer = layer_by_name(board, args.text("layer")).ok_or_else(|| CommandError::argument("layer", format!("{:?} is not a layer of the board", args.text("layer"))))?;
    if let Some(entered) = scope.entered
        && let Some(group) = board.groups.iter().find(|group| group.uuid == entered)
        && scope.group_bbox(&group.members).is_some_and(|bbox| !bbox.contains(position))
    {
        scope.entered = None;
    }
    let viewport = match args.opt_box("viewport") {
        Some([x1, y1, x2, y2]) => Some(Box2I::by_corners(
            V2::new(to_i32(x1, "viewport")?, to_i32(y1, "viewport")?),
            V2::new(to_i32(x2, "viewport")?, to_i32(y2, "viewport")?),
        )),
        None => None,
    };
    for name in args.texts("hidden_layers") {
        let hidden = layer_by_name(board, name).ok_or_else(|| CommandError::argument("hidden_layers", format!("{name:?} is not a layer of the board")))?;
        scope.hidden.set(hidden);
    }
    if args.bool("high_contrast") {
        scope.contrast = Some(Lset::of(&[layer]));
    }
    let geometry = PickGeometry::new(board);
    let guide = Guide { geometry: &geometry, flashes: None, layer, pixel, accuracy: ki_round(5.0 * pixel), zone_fills: args.bool("zone_fills"), viewport };
    let mut untested = Vec::new();
    let mut collector = collect(&scope, &guide, position, &mut untested);
    let on_drag = args.bool("on_drag");
    collector.retain(|candidate| scope.selectable(*candidate) && !(on_drag && scope.locked(*candidate)));
    collector.retain(|candidate| scope.passes(*candidate, false));
    scope.filter_for_hierarchy(&mut collector, false);
    filter_collector_for_footprints(&scope, &mut collector, position, guide.viewport);
    if collector.len() > 1
        && let Err(unported) = guess_selection_candidates(&scope, &guide, &mut collector, position)
    {
        untested.extend(unported);
    }
    let ids: Vec<String> = collector.iter().map(|candidate| candidate.uuid().to_string()).collect();
    let untested: Vec<String> = untested.iter().map(Kiid::to_string).collect();
    Ok(json!({ "ids": ids, "entered_group": scope.entered.map(|id| id.to_string()), "untested": untested }))
}

fn visit_order(board: &Board) -> Vec<(ItemId, Candidate<'_>)> {
    let mut list = Vec::new();
    for (index, footprint) in board.footprints.iter().enumerate() {
        let fp = index as u32;
        for (drawing_index, drawing) in footprint.drawings.iter().enumerate() {
            if matches!(drawing, Drawing::Text(_)) {
                list.push((ItemId::FpDrawing { footprint: fp, drawing: drawing_index as u32 }, Candidate::FpDrawing(footprint, drawing)));
            }
        }
        list.extend(footprint.pads.iter().enumerate().map(|(pad, item)| (ItemId::Pad { footprint: fp, pad: pad as u32 }, Candidate::Pad(footprint, item))));
        list.extend(footprint.fields.iter().enumerate().map(|(field, item)| (ItemId::Field { footprint: fp, field: field as u32 }, Candidate::Field(footprint, item))));
        list.push((ItemId::Footprint(fp), Candidate::Item(BoardRef::Footprint(footprint))));
    }
    list.extend(board.drawings.iter().enumerate().map(|(index, item)| (ItemId::Drawing(index as u32), Candidate::Item(BoardRef::Drawing(item)))));
    list.extend(board.tracks.iter().enumerate().map(|(index, item)| (ItemId::Track(index as u32), Candidate::Item(BoardRef::Track(item)))));
    list.extend(board.zones.iter().enumerate().map(|(index, item)| (ItemId::Zone(index as u32), Candidate::Item(BoardRef::Zone(item)))));
    list.extend(board.points.iter().enumerate().map(|(index, item)| (ItemId::Point(index as u32), Candidate::Item(BoardRef::Point(item)))));
    list.extend(board.generators.iter().enumerate().map(|(index, item)| (ItemId::Generator(index as u32), Candidate::Item(BoardRef::Generator(item)))));
    list
}

fn collect<'a>(scope: &Scope<'a>, guide: &Guide, position: V2, untested: &mut Vec<Kiid>) -> Vec<Candidate<'a>> {
    let board = scope.board;
    let mut primary = Vec::new();
    let mut secondary = Vec::new();
    for (item, candidate) in visit_order(board) {
        match inspect(scope, guide, candidate, position) {
            Some(true) if item.is_on_layer(board, guide.layer) => primary.push(candidate),
            Some(true) => secondary.push(candidate),
            Some(false) => {}
            None => untested.push(candidate.uuid()),
        }
    }
    primary.extend(secondary);
    primary
}

fn layer_visible(scope: &Scope, layer: PcbLayerId) -> bool {
    (0..PCB_LAYER_ID_COUNT).contains(&layer.0) && !scope.hidden.contains(layer)
}

fn filter_collector_for_footprints(scope: &Scope, collector: &mut Vec<Candidate>, position: V2, viewport: Option<Box2I>) {
    let board = scope.board;
    let layers = scope.contrast.unwrap_or_else(|| {
        Lset::of(&(0..PCB_LAYER_ID_COUNT).map(PcbLayerId).collect::<Vec<_>>()).without(scope.hidden)
    });
    collector.retain(|candidate| {
        let Candidate::Item(BoardRef::Footprint(footprint)) = candidate else { return true };
        layers.contains(footprint.layer)
            || layer_bounding_box(board, footprint, layers).is_some_and(|bbox| bbox.contains(position))
                && viewport.is_none_or(|view| layers.seq().into_iter().any(|layer| hit_test_on_layer_rect(board, footprint, view, layer)))
    });
}

fn filled_area_hit(zone: &Zone, layer: PcbLayerId, position: V2) -> bool {
    if zone.is_rule_area {
        return zone_outline_poly_set(zone).contains(position, -1, 0, false);
    }
    zone.hit_test_filled_area(layer, position, 0)
}

fn inspect(scope: &Scope, guide: &Guide, candidate: Candidate, position: V2) -> Option<bool> {
    let board = scope.board;
    let accuracy = guide.accuracy;
    Some(match candidate {
        Candidate::Field(footprint, field) => {
            field.text.base.visible && layer_visible(scope, field.text.layer) && text_hit_point(board, Some(footprint), &field.text, position, accuracy)
        }
        Candidate::FpDrawing(footprint, drawing) => layer_visible(scope, drawing.layer()) && drawing_hit_point(board, Some(footprint), drawing, position, accuracy)?,
        Candidate::Pad(_, pad) => pad_hit_point(pad, position, accuracy, board.design.max_error),
        Candidate::Item(item) => match item {
            BoardRef::Footprint(footprint) => {
                footprint_hit_point(board, footprint, position, accuracy)? && guide.geometry.hull_of(board, footprint)?.collide_point(position, accuracy, None, None)
            }
            BoardRef::Track(track @ BoardTrack::Via(_)) => track_hit_point(track, position, accuracy),
            BoardRef::Track(track @ BoardTrack::Track(segment)) => layer_visible(scope, segment.layer) && track_hit_point(track, position, accuracy),
            BoardRef::Zone(zone) => {
                zone_hit_for_corner(zone, position, accuracy * 2)
                    || zone_hit_for_edge(zone, position, accuracy)
                    || (guide.zone_fills && zone.layers.seq().into_iter().any(|layer| layer_visible(scope, layer) && filled_area_hit(zone, layer, position)))
            }
            BoardRef::Drawing(drawing) => {
                let accuracy = if matches!(drawing, Drawing::Dimension(_)) { ki_round(f64::from(accuracy) * 1.5) } else { accuracy };
                layer_visible(scope, drawing.layer()) && drawing_hit_point(board, None, drawing, position, accuracy)?
            }
            BoardRef::Point(point) => layer_visible(scope, point.layer) && point_hit_point(point, position, accuracy),
            BoardRef::Generator(generator) => {
                if !layer_visible(scope, generator.layer) {
                    return Some(false);
                }
                let mut hit = false;
                for member in scope.members(&generator.members) {
                    let BoardRef::Track(track) = member else { return None };
                    hit |= track_hit_point(track, position, accuracy);
                }
                hit
            }
            BoardRef::Group(_) => false,
        },
    })
}

fn single_layer_silk_type(candidate: Candidate) -> bool {
    match candidate {
        Candidate::Field(..) | Candidate::FpDrawing(..) => true,
        Candidate::Item(BoardRef::Drawing(drawing)) => {
            matches!(drawing, Drawing::Text(_) | Drawing::TextBox(_) | Drawing::Table(_) | Drawing::Shape(_) | Drawing::Barcode(_))
        }
        _ => false,
    }
}

fn guess_selection_candidates<'a>(scope: &Scope<'a>, guide: &Guide, collector: &mut Vec<Candidate<'a>>, position: V2) -> Result<(), Vec<Kiid>> {
    let board = scope.board;
    let active = guide.layer;
    let mut work = collector.clone();
    if active == F_SILKS || active == B_SILKS {
        let preferred: Vec<Candidate> = work
            .iter()
            .copied()
            .filter(|&candidate| {
                let layer = item_id(board, candidate).layer(board);
                single_layer_silk_type(candidate) && (layer == F_SILKS || layer == B_SILKS)
            })
            .collect();
        if !preferred.is_empty() {
            work = preferred;
            if work.len() == 1 {
                *collector = work;
                return Ok(());
            }
        }
    }
    let single_pixel = ki_round(guide.pixel);
    let max_slop = ki_round(f64::from(MAX_SLOP) * guide.pixel);
    let mut unported = Vec::new();
    let slops: Vec<i32> = work
        .iter()
        .map(|&candidate| {
            hit_test_distance(scope, guide, candidate, position, max_slop).unwrap_or_else(|| {
                unported.push(candidate.uuid());
                i32::MAX
            })
        })
        .collect();
    if !unported.is_empty() {
        return Err(unported);
    }
    let min_slop = slops.iter().copied().min().unwrap_or(i32::MAX);
    if min_slop < i32::MAX {
        let mut slop = slops.into_iter();
        work.retain(|_| slop.next().expect("one slop per candidate") <= min_slop + single_pixel);
    }
    let mut by_area = Vec::with_capacity(work.len());
    for &candidate in &work {
        let area = match candidate {
            Candidate::Item(BoardRef::Zone(zone)) if zone_hit_for_edge(zone, position, max_slop / 2) => (Seg::square(single_pixel) * i64::from(MAX_SLOP)) as f64,
            Candidate::Item(BoardRef::Track(BoardTrack::Via(via))) => Seg::square(via.padstack.drill.size.x / 2) as f64,
            _ => match coverage_area(scope, guide.geometry, candidate, guide.accuracy) {
                Some(area) => area,
                None => {
                    unported.push(candidate.uuid());
                    continue;
                }
            },
        };
        by_area.push((candidate, area));
    }
    let mut ratios = Vec::new();
    for &candidate in &work {
        if let Candidate::Item(BoardRef::Footprint(footprint)) = candidate {
            match coverage_ratio(scope, guide.geometry, footprint, &work, guide.accuracy) {
                Some(ratio) => ratios.push((candidate.uuid(), ratio)),
                None => unported.push(candidate.uuid()),
            }
        }
    }
    if !unported.is_empty() {
        return Err(unported);
    }
    by_area.sort_by(|(_, a), (_, b)| a.total_cmp(b));
    const SIZE_RATIO: f64 = 1.5;
    let mut rejected: Vec<Kiid> = Vec::new();
    let mut rejecting = false;
    for pair in by_area.windows(2) {
        if pair[1].1 > pair[0].1 * SIZE_RATIO {
            rejecting = true;
        }
        if rejecting {
            rejected.push(pair[1].0.uuid());
        }
    }
    const MAX_COVER_RATIO: f64 = 0.70;
    rejected.retain(|id| !ratios.iter().any(|(footprint, ratio)| footprint == id && *ratio > MAX_COVER_RATIO));
    if work.len() > rejected.len() {
        work.retain(|candidate| !rejected.contains(&candidate.uuid()));
    }
    if work.len() > 1 && work.iter().any(|&candidate| item_id(board, candidate).is_on_layer(board, active)) {
        work.retain(|&candidate| item_id(board, candidate).is_on_layer(board, active));
    }
    *collector = work;
    Ok(())
}

fn collide(shape: &Shape, position: V2, max_distance: i32) -> i32 {
    let mut distance = i32::MAX;
    shape.as_ref().collide_seg(&Seg::new(position, position), max_distance, Some(&mut distance), None);
    distance
}

fn text_glyph_distance(board: &Board, footprint: Option<&Footprint>, text: &Text, position: V2, max_distance: i32) -> Option<i32> {
    let mut distance = i32::MAX;
    effective_text_shape(board, footprint, text).collide_seg(&Seg::new(position, position), max_distance, Some(&mut distance), None).then_some(distance)
}

fn text_distance(board: &Board, footprint: Option<&Footprint>, text: &Text, position: V2, max_distance: i32) -> i32 {
    text_glyph_distance(board, footprint, text, position, max_distance).map_or(i32::MAX, |distance| (distance - max_distance / 2).clamp(0, distance))
}

fn board_texts(board: &Board) -> Vec<(ItemId, Option<&Footprint>, &Text)> {
    let mut texts: Vec<(ItemId, Option<&Footprint>, &Text)> = Vec::new();
    for (index, drawing) in board.drawings.iter().enumerate() {
        if let Drawing::Text(text) = drawing {
            texts.push((ItemId::Drawing(index as u32), None, text));
        }
    }
    for (f, footprint) in board.footprints.iter().enumerate() {
        let fp = f as u32;
        for (index, field) in footprint.fields.iter().enumerate().filter(|(_, field)| field.text.base.visible) {
            texts.push((ItemId::Field { footprint: fp, field: index as u32 }, Some(footprint), &field.text));
        }
        for (index, drawing) in footprint.drawings.iter().enumerate() {
            if let Drawing::Text(text) = drawing {
                texts.push((ItemId::FpDrawing { footprint: fp, drawing: index as u32 }, Some(footprint), text));
            }
        }
    }
    texts
}

fn hit_boxes(board: &Board, texts: &[(ItemId, Option<&Footprint>, &Text)]) -> Vec<(ItemId, TextHitBox)> {
    texts.iter().map(|&(item, footprint, text)| (item, TextHitBox::of(board, footprint, text))).collect()
}

pub fn text_box_hits(board: &Board, geometry: &PickGeometry, position: V2, accuracy: i32) -> Vec<ItemId> {
    let boxes = geometry.texts.get_or_init(|| hit_boxes(board, &board_texts(board)));
    boxes.iter().filter(|(_, hit_box)| hit_box.hit(position, accuracy)).map(|&(item, _)| item).collect()
}

pub fn text_hits(board: &Board, geometry: &PickGeometry, position: V2, accuracy: i32, max_distance: i32) -> Vec<(ItemId, i32)> {
    let boxes = geometry.texts.get_or_init(|| hit_boxes(board, &board_texts(board)));
    boxes
        .iter()
        .filter(|(_, hit_box)| hit_box.hit(position, accuracy))
        .filter_map(|&(item, _)| {
            let (footprint, text) = text_of(board, item)?;
            Some((item, text_glyph_distance(board, footprint, text, position, max_distance).unwrap_or(i32::MAX)))
        })
        .collect()
}

fn pad_effective_shape(scope: &Scope, guide: &Guide, footprint: &Footprint, pad: &Pad, layer: PcbLayerId) -> Shape {
    let board = scope.board;
    let shapes = pad.build_effective_shapes(board.design.max_error);
    let ItemId::Pad { footprint: fp, pad: index } = item_id(board, Candidate::Pad(footprint, pad)) else { unreachable!("a pad is a pad") };
    let flash = pad.attribute != PadAttrib::Pth || flashed(scope, guide, ConnRef::Pad { footprint: fp, pad: index }, layer);
    match pad.effective_shape(&shapes, layer, flash, board) {
        PadEffectiveShape::Null => Shape::Null,
        PadEffectiveShape::Hole(hole) => Shape::Segment(hole),
        PadEffectiveShape::Circle(circle) => Shape::Circle(circle),
        PadEffectiveShape::Layer(layer) => Shape::Compound(shapes.layers[&layer].clone()),
    }
}

fn hit_test_distance(scope: &Scope, guide: &Guide, candidate: Candidate, position: V2, max_distance: i32) -> Option<i32> {
    let board = scope.board;
    Some(match candidate {
        Candidate::Field(footprint, field) => text_distance(board, Some(footprint), &field.text, position, max_distance),
        Candidate::FpDrawing(footprint, Drawing::Text(text)) => text_distance(board, Some(footprint), text, position, max_distance),
        Candidate::FpDrawing(..) => return None,
        Candidate::Pad(footprint, pad) => pad
            .padstack
            .unique_layers()
            .into_iter()
            .map(|layer| collide(&pad_effective_shape(scope, guide, footprint, pad, layer), position, max_distance))
            .min()
            .unwrap_or(i32::MAX),
        Candidate::Item(item) => match item {
            BoardRef::Drawing(Drawing::Text(text)) => text_distance(board, None, text, position, max_distance),
            BoardRef::Drawing(Drawing::Shape(shape)) => collide(&Shape::Compound(shape.effective_shape(board.design.max_error)), position, max_distance),
            BoardRef::Drawing(Drawing::Target(target)) => collide(&Shape::Circle(ShapeCircle::new(target.pos, target.size / 2)), position, max_distance),
            BoardRef::Drawing(_) => return None,
            BoardRef::Zone(zone) => {
                if zone_hit_for_edge(zone, position, max_distance / 2) {
                    0
                } else if zone_hit_for_edge(zone, position, max_distance) {
                    max_distance / 2
                } else if zone.is_rule_area {
                    collide(&Shape::PolySet(Box::new(zone_outline_poly_set(zone))), position, max_distance)
                } else {
                    i32::MAX
                }
            }
            BoardRef::Footprint(footprint) => {
                let bbox = footprint_bbox(board, footprint, false)?;
                let distance = collide(&Shape::PolySet(Box::new(guide.geometry.hull_of(board, footprint)?)), position, max_distance);
                match guide.viewport {
                    Some(viewport) if bbox.height() > viewport.height() || bbox.width() > viewport.width() => i32::MAX / 2,
                    _ => distance,
                }
            }
            BoardRef::Group(group) => members_distance(scope, guide, &group.members, position, max_distance)?,
            BoardRef::Generator(generator) => members_distance(scope, guide, &generator.members, position, max_distance)?,
            BoardRef::Track(BoardTrack::Track(track)) => collide(&track.effective_shape(UNDEFINED_LAYER, board), position, max_distance),
            BoardRef::Track(track @ BoardTrack::Via(via)) => {
                let ItemId::Track(index) = item_id(board, Candidate::Item(BoardRef::Track(track))) else { unreachable!("a via is a track") };
                let flash = flashed(scope, guide, ConnRef::Track(index), UNDEFINED_LAYER);
                collide(&Shape::Circle(via.effective_shape(UNDEFINED_LAYER, flash, board)), position, max_distance)
            }
            BoardRef::Point(point) => collide(&Shape::Rect(ShapeRect::from_box(&point_bbox(point))), position, max_distance),
        },
    })
}

fn members_distance(scope: &Scope, guide: &Guide, members: &[Kiid], position: V2, max_distance: i32) -> Option<i32> {
    let mut distance = i32::MAX;
    for member in scope.members(members) {
        distance = distance.min(hit_test_distance(scope, guide, Candidate::Item(member), position, max_distance)?);
    }
    Some(distance)
}

fn coverage_area(scope: &Scope, geometry: &PickGeometry, candidate: Candidate, text_margin: i32) -> Option<f64> {
    let board = scope.board;
    let mut poly = ShapePolySet::new();
    match candidate {
        Candidate::Field(footprint, field) => return Some(geometry.text_area(board, Some(footprint), &field.text, item_id(board, candidate), text_margin)),
        Candidate::FpDrawing(footprint, Drawing::Text(text)) => return Some(geometry.text_area(board, Some(footprint), text, item_id(board, candidate), text_margin)),
        Candidate::FpDrawing(..) => return None,
        Candidate::Pad(_, pad) => {
            for layer in pad.padstack.unique_layers() {
                let mut layer_poly = ShapePolySet::new();
                pad.transform_shape_to_polygon(&mut layer_poly, layer, 0, ARC_LOW_DEF, ErrorLoc::Outside, board.design.max_error);
                poly.boolean_add(&layer_poly);
            }
        }
        Candidate::Item(item) => match item {
            BoardRef::Group(group) => return members_area(scope, geometry, &group.members, text_margin),
            BoardRef::Generator(generator) => return members_area(scope, geometry, &generator.members, text_margin),
            BoardRef::Footprint(footprint) => poly = geometry.hull_of(board, footprint)?,
            BoardRef::Drawing(Drawing::Text(text)) => return Some(geometry.text_area(board, None, text, item_id(board, candidate), text_margin)),
            BoardRef::Drawing(Drawing::Shape(shape)) => {
                let width = shape.base.width();
                match shape.base.shape {
                    ShapeType::Segment | ShapeType::Arc | ShapeType::Bezier => return Some(f64::from(width.wrapping_mul(width))),
                    ShapeType::Rectangle | ShapeType::Circle | ShapeType::Poly if !shape.base.is_any_fill() => {
                        return Some(f64::from(width.wrapping_mul(width)));
                    }
                    _ => shape.base.transform_shape_to_polygon(&mut poly, 0, ARC_LOW_DEF, ErrorLoc::Outside, false),
                }
            }
            BoardRef::Drawing(_) => return None,
            BoardRef::Track(BoardTrack::Track(track)) => return Some(f64::from(track.width) * f64::from(track.width)),
            BoardRef::Track(BoardTrack::Via(via)) => transform_circle_to_polygon(&mut poly, via.pos, via.width(UNDEFINED_LAYER) / 2, ARC_LOW_DEF, ErrorLoc::Outside),
            BoardRef::Zone(zone) => return Some(geometry.zone_area(board, zone)),
            BoardRef::Point(_) => {}
        },
    }
    Some(polygon_area(&mut poly))
}

fn zone_coverage_area(zone: &Zone) -> f64 {
    let mut poly = ShapePolySet::new();
    if !zone.is_rule_area {
        for layer in zone.layers.seq() {
            let mut layer_poly = ShapePolySet::new();
            if zone.fills.contains_key(&layer) {
                layer_poly.append_set(&zone.fill_poly_set(layer));
            }
            poly.boolean_add(&layer_poly);
        }
    }
    if poly.outline_count() == 0 {
        poly = zone_outline_poly_set(zone);
    }
    polygon_area(&mut poly)
}

fn members_area(scope: &Scope, geometry: &PickGeometry, members: &[Kiid], text_margin: i32) -> Option<f64> {
    let mut area = 0.0;
    for member in scope.members(members) {
        area += coverage_area(scope, geometry, Candidate::Item(member), text_margin)?;
    }
    Some(area)
}

fn cover_polygon(board: &Board, geometry: &PickGeometry, candidate: Candidate, buffer: &mut ShapePolySet) -> Option<()> {
    let (error, outside) = (ARC_LOW_DEF, ErrorLoc::Outside);
    match candidate {
        Candidate::Field(footprint, field) => buffer.append_set(&geometry.text_cover(board, Some(footprint), &field.text, item_id(board, candidate))),
        Candidate::FpDrawing(footprint, Drawing::Text(text)) => buffer.append_set(&geometry.text_cover(board, Some(footprint), text, item_id(board, candidate))),
        Candidate::Item(BoardRef::Drawing(Drawing::Text(text))) => buffer.append_set(&geometry.text_cover(board, None, text, item_id(board, candidate))),
        Candidate::Item(BoardRef::Drawing(Drawing::Shape(shape))) => shape.base.transform_shape_to_polygon(buffer, 0, error, outside, false),
        Candidate::Item(BoardRef::Drawing(Drawing::TextBox(_) | Drawing::Barcode(_))) | Candidate::FpDrawing(..) => return None,
        Candidate::Item(BoardRef::Track(BoardTrack::Track(track))) => match track.mid {
            Some(mid) => transform_arc_to_polygon(buffer, track.start, mid, track.end, track.width, error, outside),
            None => transform_oval_to_polygon(buffer, track.start, track.end, track.width, error, outside, 0),
        },
        Candidate::Item(BoardRef::Track(BoardTrack::Via(via))) => transform_circle_to_polygon(buffer, via.pos, via.width(UNDEFINED_LAYER) / 2, error, outside),
        _ => {}
    }
    Some(())
}

fn coverage_ratio(scope: &Scope, geometry: &PickGeometry, footprint: &Footprint, collector: &[Candidate], text_margin: i32) -> Option<f64> {
    let board = scope.board;
    let mut footprint_region = geometry.hull_of(board, footprint)?;
    let index = footprint_index(board, footprint).expect("a candidate footprint is a footprint of the board");
    let mut covered = geometry.own_cover(board, index, text_margin)?;
    for &candidate in collector {
        let own = match candidate {
            Candidate::Field(parent, _) | Candidate::FpDrawing(parent, _) => std::ptr::eq(parent, footprint),
            _ => false,
        };
        match candidate {
            Candidate::Item(BoardRef::Footprint(other)) if !std::ptr::eq(other, footprint) => {
                match footprint_index(board, other) {
                    Some(index) => covered.add_outline(geometry.hull(board, index)?.coutline(0)),
                    None => covered.add_outline(bounding_hull(board, other)?.coutline(0)),
                };
            }
            _ if !own => cover_polygon(board, geometry, candidate, &mut covered)?,
            _ => {}
        }
    }
    covered.boolean_intersection(&footprint_region);
    let footprint_area = polygon_area(&mut footprint_region);
    let uncovered_area = footprint_area - polygon_area(&mut covered);
    let covered_area = footprint_area - uncovered_area;
    if footprint_area == 0.0 {
        return Some(1.0);
    }
    let ratio = covered_area / footprint_area;
    if ratio < 0.0 {
        return Some(1.0);
    }
    Some(ratio.min(1.0))
}

pub struct Coverage {
    pub distance: Option<i32>,
    pub area: Option<f64>,
}

fn candidate_of(board: &Board, item: ItemId) -> Option<Candidate<'_>> {
    Some(match item {
        ItemId::Footprint(f) => Candidate::Item(BoardRef::Footprint(board.footprints.get(f as usize)?)),
        ItemId::Pad { footprint, pad } => {
            let footprint = board.footprints.get(footprint as usize)?;
            Candidate::Pad(footprint, footprint.pads.get(pad as usize)?)
        }
        ItemId::Field { footprint, field } => {
            let footprint = board.footprints.get(footprint as usize)?;
            Candidate::Field(footprint, footprint.fields.get(field as usize)?)
        }
        ItemId::FpDrawing { footprint, drawing } => {
            let footprint = board.footprints.get(footprint as usize)?;
            Candidate::FpDrawing(footprint, footprint.drawings.get(drawing as usize)?)
        }
        ItemId::Drawing(i) => Candidate::Item(BoardRef::Drawing(board.drawings.get(i as usize)?)),
        ItemId::Track(i) => Candidate::Item(BoardRef::Track(board.tracks.get(i as usize)?)),
        ItemId::Zone(i) => Candidate::Item(BoardRef::Zone(board.zones.get(i as usize)?)),
        ItemId::Point(i) => Candidate::Item(BoardRef::Point(board.points.get(i as usize)?)),
        ItemId::Group(i) => Candidate::Item(BoardRef::Group(board.groups.get(i as usize)?)),
        ItemId::Generator(i) => Candidate::Item(BoardRef::Generator(board.generators.get(i as usize)?)),
        _ => return None,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn coverage(board: &Board, flashes: &Flashes, geometry: &PickGeometry, items: &[ItemId], position: V2, pixel: f64, viewport: Option<Box2I>, with_area: bool) -> Vec<Coverage> {
    let accuracy = ki_round(f64::from(MAX_SLOP) * pixel);
    let guide = Guide { geometry, flashes: Some(flashes), layer: UNDEFINED_LAYER, pixel, accuracy, zone_fills: true, viewport };
    let Ok(scope) = Scope::of_board(board, None, SelectionFilter::ALL, None) else { return items.iter().map(|_| Coverage { distance: None, area: None }).collect() };
    let candidates: Vec<Option<Candidate>> = items.iter().map(|&item| candidate_of(scope.board, item)).collect();
    par_map(&candidates, cores(), |&candidate| {
        let Some(candidate) = candidate else { return Coverage { distance: None, area: None } };
        let distance = hit_test_distance(&scope, &guide, candidate, position, accuracy);
        let area = if with_area { coverage_area(&scope, geometry, candidate, accuracy) } else { None };
        Coverage { distance, area }
    })
}

pub fn coverage_ratios(board: &Board, geometry: &PickGeometry, collector: &[ItemId], footprints: &[usize], pixel: f64) -> Vec<Option<f64>> {
    let accuracy = ki_round(f64::from(MAX_SLOP) * pixel);
    let Ok(scope) = Scope::of_board(board, None, SelectionFilter::ALL, None) else { return footprints.iter().map(|_| None).collect() };
    let candidates: Vec<Candidate> = collector.iter().filter_map(|&item| candidate_of(scope.board, item)).collect();
    par_map(footprints, cores(), |&f| coverage_ratio(&scope, geometry, scope.board.footprints.get(f)?, &candidates, accuracy))
}
