// Port of KiCad 10.0.8 pcbnew/drc/drc_cache_generator.cpp, with BOARD::GetMaxClearanceValue and
// BOARD_DESIGN_SETTINGS::GetBiggestClearanceValue.

use crate::pcb::board::indices;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};

use crate::geom::box2::Box2I;
use crate::geom::shape::Shape;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::kiid::Kiid;
use crate::geom::vector2d::V2;
use crate::libeval::drc_rule::DrcConstraintType;

use super::super::expr::item::ItemId;
use super::super::expr::sharded::OnceMap;
use super::super::expr::ExprBoard;
use super::super::item::{
    Drawing,
    PCB_ARC_T, PCB_BARCODE_T, PCB_DIMENSION_T, PCB_FIELD_T, PCB_PAD_T, PCB_SHAPE_T, PCB_TABLECELL_T, PCB_TABLE_T, PCB_TEXTBOX_T, PCB_TEXT_T,
    PCB_TRACE_T, PCB_VIA_T,
};
use super::super::layer::{Lset, PcbLayerId};
use super::super::footprint::Footprint;
use super::super::shared::Shared;
use super::super::track::BoardTrack;
use super::super::text::Text;
use super::super::text_polygons::text_effective_shape;
use super::super::text_vars::shown_text;
use super::engine::DrcEngine;
use super::eval::maximum_clearance;
use super::geometry::zone_bbox;
use super::item_props::{clearance_overrides, is_on_copper_layer, zone_of};
use super::provider::for_each_geometry_item;
use super::rtree::DrcRtree;
use super::zone_query::CopperZone;

const _: fn() = || {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<crate::libeval::value::Value>();
    send_sync::<crate::libeval::vm::FuncCall<super::super::expr::PcbExpr>>();
    send_sync::<super::super::expr::LayerChoices>();
    send_sync::<crate::pcb::netclass::NetClass>();
    send_sync::<crate::pcb::component_class::ComponentClass>();
    send_sync::<crate::geom::shape_poly_set::ShapePolySet>();
    send_sync::<DrcRtree>();
};

pub struct DrcCaches {
    pub max_clearance: i32,
    pub max_physical_clearance: i32,
    pub zones: Vec<ItemId>,
    pub copper_zones: Vec<ItemId>,
    copper_zone_boxes: Vec<(ItemId, Box2I)>,
    item_clearance: OnceLock<i32>,
    zone_bboxes: HashMap<ItemId, Box2I>,
    copper_items: OnceLock<Arc<DrcRtree>>,
    copper_zone_queries: OnceMap<ItemId, Option<Arc<CopperZone>>>,
    copper_slivers: OnceLock<Vec<Arc<Vec<V2>>>>,
    sliver_layers: Lset,
    run_caches: Option<Arc<RunCaches>>,
}

pub type Spots = Vec<(V2, V2)>;

pub enum CopperRef<'a> {
    Pad(&'a Shared<Footprint>, usize),
    Track(&'a BoardTrack),
    Fill(Option<Arc<ShapePolySet>>),
}

struct DigestWriter(blake3::Hasher);

impl std::fmt::Write for DigestWriter {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.0.update(text.as_bytes());
        Ok(())
    }
}

fn digest_write(writer: &mut DigestWriter, args: std::fmt::Arguments) {
    std::fmt::Write::write_fmt(writer, args).expect("a digest takes every write");
}

fn digest_poly_set(writer: &mut DigestWriter, poly: &ShapePolySet) {
    digest_write(writer, format_args!("F{};", poly.outline_count()));
    for polygon in poly.cpolygons() {
        digest_write(writer, format_args!("{};", polygon.len()));
        for chain in polygon {
            if chain.arc_count() > 0 {
                digest_write(writer, format_args!("A{chain:?};"));
                continue;
            }
            digest_write(writer, format_args!("{} {} {};", chain.cpoints().len(), chain.is_closed(), chain.width()));
            for point in chain.cpoints() {
                writer.0.update(&point.x.to_le_bytes());
                writer.0.update(&point.y.to_le_bytes());
            }
        }
    }
}

fn copper_digest(items: &[CopperRef], max_error: i32, widths: &[i32], epsilon: i32) -> blake3::Hash {
    let mut writer = DigestWriter(blake3::Hasher::new());
    digest_write(&mut writer, format_args!("{max_error} {epsilon} {widths:?} {};", items.len()));
    for item in items {
        match item {
            CopperRef::Pad(footprint, pad) => digest_write(&mut writer, format_args!("P{:?};", footprint.pads[*pad])),
            CopperRef::Track(track) => digest_write(&mut writer, format_args!("T{track:?};")),
            CopperRef::Fill(None) => digest_write(&mut writer, format_args!("N;")),
            CopperRef::Fill(Some(poly)) => digest_poly_set(&mut writer, poly),
        }
    }
    writer.0.finalize()
}

struct NarrowSpots {
    digest: blake3::Hash,
    spots: Arc<Vec<Spots>>,
    used: AtomicU64,
}

struct TextShape {
    text: Text,
    shown: String,
    in_footprint: bool,
    max_error: i32,
    shape: Arc<Shape>,
    used: AtomicU64,
}

#[derive(Default)]
pub struct RunCaches {
    generation: AtomicU64,
    narrow_spots: Mutex<HashMap<(i32, PcbLayerId), Arc<NarrowSpots>>>,
    text_shapes: RwLock<HashMap<Kiid, Arc<TextShape>>>,
    slivers: Mutex<HashMap<PcbLayerId, (blake3::Hash, Arc<Vec<V2>>)>>,
}

impl RunCaches {
    pub fn slivers(&self, layer: PcbLayerId, input: ShapePolySet, find: impl FnOnce(ShapePolySet) -> Vec<V2>) -> Arc<Vec<V2>> {
        let mut writer = DigestWriter(blake3::Hasher::new());
        digest_poly_set(&mut writer, &input);
        let digest = writer.0.finalize();
        let cached = self.slivers.lock().unwrap_or_else(PoisonError::into_inner).get(&layer).cloned();
        if let Some((_, found)) = cached.filter(|(cached, _)| *cached == digest) {
            return found;
        }
        let found = Arc::new(find(input));
        self.slivers.lock().unwrap_or_else(PoisonError::into_inner).insert(layer, (digest, found.clone()));
        found
    }

    fn narrow_spots(&self, key: (i32, PcbLayerId), items: &[CopperRef], max_error: i32, widths: &[i32], epsilon: i32, find: impl FnOnce() -> Vec<Spots>) -> Arc<Vec<Spots>> {
        let digest = copper_digest(items, max_error, widths, epsilon);
        let cached = self.narrow_spots.lock().unwrap_or_else(PoisonError::into_inner).get(&key).cloned();
        if let Some(cached) = cached.filter(|cached| cached.digest == digest) {
            cached.used.store(self.generation.load(Ordering::Relaxed), Ordering::Relaxed);
            return cached.spots.clone();
        }
        let spots = Arc::new(find());
        let used = AtomicU64::new(self.generation.load(Ordering::Relaxed));
        self.narrow_spots.lock().unwrap_or_else(PoisonError::into_inner).insert(key, Arc::new(NarrowSpots { digest, spots: spots.clone(), used }));
        spots
    }

    #[cfg(test)]
    pub fn entries(&self) -> usize {
        self.narrow_spots.lock().unwrap_or_else(PoisonError::into_inner).len() + self.text_shapes.read().unwrap_or_else(PoisonError::into_inner).len()
    }

    #[cfg(test)]
    pub fn held_bytes(&self) -> usize {
        fn shape_bytes(shape: &Shape) -> usize {
            std::mem::size_of::<Shape>()
                + match shape {
                    Shape::Compound(compound) => compound.shapes().iter().map(shape_bytes).sum(),
                    Shape::LineChain(chain) => chain.heap_bytes(),
                    Shape::PolySet(poly) => poly.heap_bytes(),
                    _ => 0,
                }
        }
        let spots: usize = self
            .narrow_spots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .map(|entry| std::mem::size_of::<NarrowSpots>() + entry.spots.capacity() * std::mem::size_of::<Spots>() + entry.spots.iter().map(|spots| spots.capacity() * std::mem::size_of::<(V2, V2)>()).sum::<usize>())
            .sum();
        let texts: usize = self.text_shapes.read().unwrap_or_else(PoisonError::into_inner).values().map(|entry| std::mem::size_of::<TextShape>() + entry.shown.capacity() + shape_bytes(&entry.shape)).sum();
        let slivers: usize = self.slivers.lock().unwrap_or_else(PoisonError::into_inner).values().map(|(_, found)| found.capacity() * std::mem::size_of::<V2>()).sum();
        spots + texts + slivers
    }

    pub fn clear(&self) {
        self.narrow_spots.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.text_shapes.write().unwrap_or_else(PoisonError::into_inner).clear();
        self.slivers.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    pub fn between_checks(&self, keep_narrow_spots: bool) {
        self.evict(false, keep_narrow_spots);
        self.text_shapes.write().unwrap_or_else(PoisonError::into_inner).clear();
    }

    pub fn evict(&self, keep_text_shapes: bool, keep_narrow_spots: bool) {
        let generation = self.generation.fetch_add(1, Ordering::Relaxed);
        let used = |stamp: &AtomicU64| stamp.load(Ordering::Relaxed) == generation;
        self.narrow_spots.lock().unwrap_or_else(PoisonError::into_inner).retain(|_, entry| keep_narrow_spots || used(&entry.used));
        self.text_shapes.write().unwrap_or_else(PoisonError::into_inner).retain(|_, entry| keep_text_shapes || used(&entry.used));
    }

    fn text_shape(&self, text: &Text, shown: String, in_footprint: bool, max_error: i32, draw: impl FnOnce() -> Shape) -> Arc<Shape> {
        let cached = self.text_shapes.read().unwrap_or_else(PoisonError::into_inner).get(&text.uuid).cloned();
        if let Some(cached) = cached
            && cached.in_footprint == in_footprint
            && cached.max_error == max_error
            && cached.shown == shown
            && cached.text == *text
        {
            cached.used.store(self.generation.load(Ordering::Relaxed), Ordering::Relaxed);
            return cached.shape.clone();
        }
        let shape = Arc::new(draw());
        let used = AtomicU64::new(self.generation.load(Ordering::Relaxed));
        let entry = TextShape { text: text.clone(), shown, in_footprint, max_error, shape: shape.clone(), used };
        self.text_shapes.write().unwrap_or_else(PoisonError::into_inner).insert(text.uuid, Arc::new(entry));
        shape
    }
}

const COPPER_ITEM_TYPES: [i32; 12] = [
    PCB_TRACE_T,
    PCB_ARC_T,
    PCB_VIA_T,
    PCB_PAD_T,
    PCB_SHAPE_T,
    PCB_FIELD_T,
    PCB_TEXT_T,
    PCB_TEXTBOX_T,
    PCB_TABLE_T,
    PCB_TABLECELL_T,
    PCB_DIMENSION_T,
    PCB_BARCODE_T,
];

pub fn biggest_clearance_value(engine: &DrcEngine, board: &ExprBoard) -> i32 {
    let design = board.design;
    let mut biggest = design.min_clearance.max(design.hole_clearance);
    biggest = biggest.max(design.hole_to_hole_min);
    biggest = biggest.max(design.copper_edge_clearance);
    for ty in [
        DrcConstraintType::Clearance,
        DrcConstraintType::PhysicalClearance,
        DrcConstraintType::PhysicalHoleClearance,
        DrcConstraintType::HoleClearance,
        DrcConstraintType::EdgeClearance,
        DrcConstraintType::HoleToHole,
    ] {
        if let Some(constraint) = engine.query_worst_constraint(ty, false) {
            biggest = biggest.max(constraint.value.min());
        }
    }
    biggest.min(maximum_clearance())
}

pub fn max_clearance_value(engine: &DrcEngine, board: &ExprBoard) -> i32 {
    let pcb = board.board;
    let mut worst = biggest_clearance_value(engine, board);
    let zone_clearance = |zone: &super::super::zone::Zone| if zone.is_rule_area { 0 } else { zone.clearance };
    for zone in &pcb.zones {
        worst = worst.max(zone_clearance(zone));
    }
    for (f, fp) in (0..).zip(pcb.footprints.iter()) {
        for pad in indices(&fp.pads) {
            if let Some((value, _)) = clearance_overrides(pcb, ItemId::Pad { footprint: f, pad }) {
                worst = worst.max(value);
            }
        }
        for zone in &fp.zones {
            worst = worst.max(zone_clearance(zone));
        }
    }
    worst
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaxClearances {
    pub clearance: i32,
    pub physical: i32,
}

pub fn max_clearances(engine: &DrcEngine, board: &ExprBoard) -> MaxClearances {
    let value = super::phase::phase("plan: max clearance");
    let clearance = max_clearance_value(engine, board);
    drop(value);
    let _physical = super::phase::phase("plan: max physical");
    MaxClearances { clearance, physical: max_physical_clearance_value(engine, board) }
}

fn max_physical_clearance_value(engine: &DrcEngine, board: &ExprBoard) -> i32 {
    let mut largest_physical = 0;
    if let Some(worst) = engine.query_worst_constraint(DrcConstraintType::PhysicalClearance, true) {
        largest_physical = worst.value.min();
    }
    if let Some(worst) = engine.query_worst_constraint(DrcConstraintType::PhysicalHoleClearance, true) {
        largest_physical = largest_physical.max(worst.value.min());
    }
    if largest_physical <= 0 {
        let mut conditional = 0;
        if let Some(worst) = engine.query_worst_constraint(DrcConstraintType::PhysicalClearance, false) {
            conditional = worst.value.min();
        }
        if let Some(worst) = engine.query_worst_constraint(DrcConstraintType::PhysicalHoleClearance, false) {
            conditional = conditional.max(worst.value.min());
        }
        if conditional > 0 {
            if engine.has_user_defined_physical_constraint() {
                largest_physical = conditional;
            } else {
                let pcb = board.board;
                let has_barcode = pcb.drawings.iter().zip(0..).any(|(drawing, index)| matches!(drawing, Drawing::Barcode(_)) && ItemId::Drawing(index).layer_set(pcb).any());
                if has_barcode {
                    largest_physical = conditional;
                }
            }
        }
    }
    largest_physical
}

impl DrcCaches {
    pub fn generate(engine: &DrcEngine, board: &ExprBoard) -> DrcCaches {
        let pcb = board.board;
        let measuring = super::phase::phase("caches: max clearances");
        let whole = engine.board_max_clearances().unwrap_or_else(|| max_clearances(engine, board));
        drop(measuring);
        let _listing = super::phase::phase("caches: zone lists");
        let largest_clearance = whole.clearance.min(i32::MAX / 3);
        let largest_physical = whole.physical.min(i32::MAX / 3);
        let copper = Lset::all_cu_mask(pcb.copper_layer_count);
        let mut zones = Vec::new();
        let mut copper_zones = Vec::new();
        let mut copper_zone_boxes = Vec::new();
        let mut zone_bboxes = HashMap::new();
        let board_zones = indices(&pcb.zones).map(ItemId::Zone);
        let footprint_zones = pcb
            .footprints
            .iter()
            .enumerate()
            .flat_map(|(f, fp)| indices(&fp.zones).map(move |zone| ItemId::FpZone { footprint: f as u32, zone }));
        for item in board_zones.chain(footprint_zones) {
            if matches!(item, ItemId::Zone(index) if board.zone_hidden(index as usize)) {
                continue;
            }
            let zone = zone_of(pcb, item).expect("a zone item names a zone");
            if zone.is_rule_area {
                continue;
            }
            zones.push(item);
            zone_bboxes.insert(item, zone_bbox(zone));
            if zone.layers.and(copper).any() {
                copper_zones.push(item);
                copper_zone_boxes.push((item, zone_bbox(zone)));
            }
        }
        DrcCaches {
            max_clearance: largest_clearance,
            max_physical_clearance: largest_physical,
            zones,
            copper_zones,
            copper_zone_boxes,
            item_clearance: OnceLock::new(),
            zone_bboxes,
            copper_items: OnceLock::new(),
            copper_zone_queries: OnceMap::default(),
            copper_slivers: OnceLock::new(),
            sliver_layers: engine.examined_layers(copper),
            run_caches: engine.run_caches(),
        }
    }

    pub fn item_clearance(&self, engine: &DrcEngine, board: &ExprBoard) -> i32 {
        *self.item_clearance.get_or_init(|| {
            let pcb = board.board;
            let design = board.design;
            let mut worst = design.min_clearance.max(design.hole_clearance);
            worst = worst.max(engine.worst_clearance_between_items(DrcConstraintType::Clearance));
            worst = worst.max(engine.worst_clearance_between_items(DrcConstraintType::HoleClearance));
            for (f, fp) in (0..).zip(pcb.footprints.iter()) {
                for pad in indices(&fp.pads) {
                    if let Some((value, _)) = clearance_overrides(pcb, ItemId::Pad { footprint: f, pad }) {
                        worst = worst.max(value);
                    }
                }
            }
            worst
        })
    }

    pub fn copper_zones_within(&self, item_bbox: Box2I) -> impl Iterator<Item = ItemId> + '_ {
        let mut reach = item_bbox;
        reach.inflate_by(self.max_clearance);
        self.copper_zone_boxes.iter().filter(move |(_, bbox)| reach.intersects(bbox)).map(|&(zone, _)| zone)
    }

    pub fn zone_bbox(&self, zone: ItemId) -> Box2I {
        self.zone_bboxes[&zone]
    }

    pub fn copper_slivers(&self, board: &ExprBoard) -> &Vec<Arc<Vec<V2>>> {
        if let Some(found) = self.copper_slivers.get() {
            return found;
        }
        let found = super::sliver_checker::find_slivers(board, self.sliver_layers, self.run_caches.as_deref());
        self.copper_slivers.get_or_init(|| found)
    }

    pub fn copper_item_tree(&self, board: &ExprBoard) -> Arc<DrcRtree> {
        self.copper_items
            .get_or_init(|| {
                let pcb = board.board;
                let copper = Lset::all_cu_mask(pcb.copper_layer_count);
                let mut tree = DrcRtree::new();
                for_each_geometry_item(board, &COPPER_ITEM_TYPES, copper, &mut |item| {
                    let mut layers = item.layer_set(pcb).and(copper);
                    if let crate::properties::ItemRef::Pad(pad) = item.view(pcb) {
                        if pad.padstack.drill.size.x > 0 && pad.padstack.drill.size.y > 0 {
                            layers = copper;
                        }
                    }
                    for layer in layers.seq() {
                        tree.insert(board, item, layer, self.max_clearance, false);
                    }
                    true
                });
                if pcb.kicad11.is_some() {
                    tree.pack_by_index();
                }
                Arc::new(tree)
            })
            .clone()
    }

    pub fn narrow_spots(&self, key: (i32, PcbLayerId), items: &[CopperRef], max_error: i32, widths: &[i32], epsilon: i32, find: impl FnOnce() -> Vec<Spots>) -> Arc<Vec<Spots>> {
        match &self.run_caches {
            Some(shared) => shared.narrow_spots(key, items, max_error, widths, epsilon, find),
            None => Arc::new(find()),
        }
    }

    pub fn text_shape(&self, board: &ExprBoard, item: ItemId, text: &Text) -> Arc<Shape> {
        let pcb = board.board;
        let footprint = item.parent_footprint().map(|index| &*pcb.footprints[index]);
        let max_error = board.design.max_error;
        let draw = || text_effective_shape(pcb, footprint, text, max_error);
        match &self.run_caches {
            Some(shared) => shared.text_shape(text, shown_text(pcb, footprint, text, 0), footprint.is_some(), max_error, draw),
            None => Arc::new(draw()),
        }
    }

    pub fn copper_zone(&self, board: &ExprBoard, zone: ItemId) -> Option<Arc<CopperZone>> {
        self.copper_zone_queries.get_or_init(zone, || {
            let data = zone_of(board.board, zone)?;
            if data.is_rule_area || !is_on_copper_layer(board.board, zone) {
                return None;
            }
            CopperZone::new(board, zone).map(Arc::new)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcb::layer::F_CU;
    use crate::pcb::track::Track;

    #[test]
    fn narrow_spots_are_found_again_when_any_copper_input_changes_and_reused_when_none_does() {
        let caches = RunCaches::default();
        let track = |width: i32, end_x: i32| BoardTrack::Track(Track { start: V2::new(0, 0), mid: None, end: V2::new(end_x, 0), width, layer: F_CU, has_solder_mask: false, local_solder_mask_margin: None, net: 1, locked: false, uuid: Kiid::NIL });
        let mut finds = 0;
        let mut spots = |track: &BoardTrack, widths: &[i32]| {
            caches.narrow_spots((1, F_CU), &[CopperRef::Track(track)], 5_000, widths, 10, || {
                finds += 1;
                vec![vec![(V2::new(finds, 0), V2::new(finds, 1))]]
            });
        };
        let (first, wider, longer) = (track(200_000, 1_000_000), track(250_000, 1_000_000), track(200_000, 2_000_000));
        spots(&first, &[100_000]);
        spots(&first.clone(), &[100_000]);
        spots(&wider, &[100_000]);
        spots(&longer, &[100_000]);
        spots(&longer, &[120_000]);
        assert_eq!(finds, 4, "an equal input reuses the spots; a changed width, end or minimum width finds them again");
    }
}
