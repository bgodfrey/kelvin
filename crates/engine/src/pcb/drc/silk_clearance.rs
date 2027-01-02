// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_silk_clearance.cpp.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::sync::{Arc, OnceLock};

use rayon::prelude::*;

use crate::geom::box2::Box2I;
use crate::geom::shape::ShapeRef;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::{DrcConstraintType, Severity};
use crate::properties::ItemRef;
use super::super::text::Text;
use super::super::text_vars::shown_text;

use super::super::board_outline::update_board_outline;
use super::super::expr::item::ItemId;
use super::super::expr::sharded::OnceMap;
use super::super::expr::ExprBoard;
use super::super::item::{PCB_ARC_T, PCB_PAD_T, PCB_SHAPE_T, PCB_TRACE_T, PCB_VIA_T, PCB_ZONE_T};
use super::super::layer::{
    Lset, PcbLayerId, B_ADHES, B_CRTYD, B_CU, B_FAB, B_MASK, B_PASTE, B_SILKS, EDGE_CUTS, F_ADHES, F_CRTYD, F_CU, F_FAB, F_MASK, F_PASTE,
    F_SILKS, MARGIN,
};
use super::code::DrcCode;
use super::edge_clearance::ALL_BASIC_ITEMS;
use super::engine::{Constraint, DrcEngine};
use super::item_props::{has_hole, zone_of};
use super::off_board::Outline;
use super::provider::DrcRun;
use super::rtree::{boxes_overlap, entry_shape, DrcRtree, Inserted, ItemWithShape, LayerPair, LayerTrees, ParentShape};

const CLEARANCE_FORMAT: &str = "(%s clearance %s; actual %s)";

const LAYER_PAIRS: [(PcbLayerId, PcbLayerId); 18] = [
    (F_SILKS, F_SILKS),
    (F_SILKS, F_MASK),
    (F_SILKS, F_ADHES),
    (F_SILKS, F_PASTE),
    (F_SILKS, F_CRTYD),
    (F_SILKS, F_FAB),
    (F_SILKS, F_CU),
    (F_SILKS, EDGE_CUTS),
    (F_SILKS, MARGIN),
    (B_SILKS, B_SILKS),
    (B_SILKS, B_MASK),
    (B_SILKS, B_ADHES),
    (B_SILKS, B_PASTE),
    (B_SILKS, B_CRTYD),
    (B_SILKS, B_FAB),
    (B_SILKS, B_CU),
    (B_SILKS, EDGE_CUTS),
    (B_SILKS, MARGIN),
];

fn target_layers() -> Lset {
    Lset::of(&[F_CU, F_SILKS, F_MASK, F_ADHES, F_PASTE, F_CRTYD, F_FAB, B_CU, B_SILKS, B_MASK, B_ADHES, B_PASTE, B_CRTYD, B_FAB, EDGE_CUTS, MARGIN])
}

fn judged_layers(engine: &DrcEngine, check_individual_mask_items: bool) -> Lset {
    let mask = if check_individual_mask_items { Lset::of(&[F_MASK, B_MASK]) } else { Lset::of(&[]) };
    let rules = engine.constraints(DrcConstraintType::SilkClearance).iter().filter(|c| engine.rules[c.rule].severity != Severity::Ignore);
    rules.fold(mask, |set, c| set.or(c.layer_test)).and(target_layers())
}

pub fn is_tented(board: &ExprBoard, item: ItemId, layer: PcbLayerId) -> bool {
    let ItemRef::Via(via) = item.view(board.board) else { return false };
    if !layer.is_front() && !layer.is_back() {
        return true;
    }
    let front = layer.is_front();
    let flag = if front { via.padstack.front_mask } else { via.padstack.back_mask };
    flag.unwrap_or(if front { board.board.design.tent_vias_front } else { board.board.design.tent_vias_back })
}

struct Hit {
    ref_item: ItemId,
    test_item: ItemId,
    constraint: Constraint,
    actual: i32,
    pos: V2,
    path: Option<(V2, V2)>,
}

enum PairTest {
    Skip,
    Test { code: DrcCode, min_clearance: i32, hit: Option<Box<Hit>> },
}

struct PairContext<'c, 'a> {
    run: &'c DrcRun<'a>,
    tree: &'c DrcRtree,
    outline: Option<&'c ShapePolySet>,
    off_board: Option<&'c HashSet<ItemId>>,
    outline_bbox: Option<Box2I>,
    meets_outline_bbox: OnceMap<ItemId, bool>,
    entry_meets_outline_bbox: Vec<OnceLock<bool>>,
    outline_collisions: Vec<OnceLock<bool>>,
    check_individual_mask_items: bool,
}

impl PairContext<'_, '_> {
    fn test(&self, &(pair, ref_index, test_index): &(LayerPair, u32, u32)) -> PairTest {
        let run = self.run;
        let board = run.board;
        let pcb = board.board;
        let ref_entry = self.tree.entry(ref_index);
        let test_entry = self.tree.entry(test_index);
        let mut ref_item = ref_entry.parent;
        let mut test_item = test_entry.parent;
        if run.is_invisible_text(ref_item) || run.is_invisible_text(test_item) {
            return PairTest::Skip;
        }
        let silk = |layer| layer == F_SILKS || layer == B_SILKS;
        if self.off_board.is_some_and(|off| off.contains(&ref_item) && (!silk(pair.1) || off.contains(&test_item))) {
            return PairTest::Skip;
        }
        let hole;
        let mut ref_shape = ref_entry.shape();
        let mut test_shape = test_entry.shape();
        let mut test_is_entry = true;
        if is_tented(board, test_item, pair.0) {
            if !has_hole(pcb, test_item) {
                return PairTest::Skip;
            }
            hole = board.effective_hole_shape(test_item).expect("an item with a hole");
            test_shape = ShapeRef::Segment(&hole);
            test_is_entry = false;
        }
        if let (Some(outline), Some(outline_bbox)) = (self.outline, &self.outline_bbox) {
            let meets = *self.entry_meets_outline_bbox[test_index as usize].get_or_init(|| self.meets_outline_bbox.get_or_init(test_item, || board.bounding_box(test_item).intersects(outline_bbox)));
            if !meets {
                return PairTest::Skip;
            }
            let outline_shape = ShapeRef::PolySet(outline);
            let collides_outline = if test_is_entry {
                *self.outline_collisions[test_index as usize].get_or_init(|| test_shape.collide(&outline_shape, 0, None, None))
            } else {
                test_shape.collide(&outline_shape, 0, None, None)
            };
            if !collides_outline {
                return PairTest::Skip;
            }
        }
        let mut code = DrcCode::SilkClearance;
        let constraint = run.engine.eval_rules(board, DrcConstraintType::SilkClearance, Some(ref_item), Some(test_item), pair.1);
        let mut min_clearance = -1;
        if !constraint.is_null() && constraint.severity(run.engine) != Severity::Ignore {
            min_clearance = constraint.value.min();
        }
        if pair.1 == F_MASK || pair.1 == B_MASK {
            if self.check_individual_mask_items {
                min_clearance = min_clearance.max(0);
            }
            code = DrcCode::SilkMaskClearance;
        }
        if min_clearance < 0 {
            return PairTest::Skip;
        }
        if ref_item.kicad_type(pcb) == PCB_SHAPE_T
            && test_item.kicad_type(pcb) == PCB_SHAPE_T
            && ref_item.parent_footprint() == test_item.parent_footprint()
        {
            return PairTest::Test { code, min_clearance, hit: None };
        }
        if pair.0 == pair.1 && ref_item.uuid(pcb) > test_item.uuid(pcb) {
            std::mem::swap(&mut ref_item, &mut test_item);
            std::mem::swap(&mut ref_shape, &mut test_shape);
        }
        let mut actual = 0;
        let mut pos = V2::ZERO;
        if !ref_shape.collide(&test_shape, min_clearance, Some(&mut actual), Some(&mut pos)) {
            return PairTest::Test { code, min_clearance, hit: None };
        }
        let path = DrcRun::two_shape_path(pos, ref_shape, test_shape, actual);
        PairTest::Test { code, min_clearance, hit: Some(Box::new(Hit { ref_item, test_item, constraint, actual, pos, path })) }
    }
}

fn entry_shapes(run: &DrcRun, items: &[ItemId], layers: impl Fn(ItemId) -> Lset + Sync) -> Vec<Vec<(PcbLayerId, Option<ParentShape>)>> {
    let board = run.board;
    items
        .par_iter()
        .map(|&item| {
            if is_rule_area(board, item) {
                return Vec::new();
            }
            layers(item).seq().map(|layer| (layer, cached_entry_shape(run, item, layer))).collect()
        })
        .collect()
}

fn cached_text<'a>(run: &DrcRun<'a>, item: ItemId) -> Option<&'a Text> {
    match item.view(run.board.board) {
        ItemRef::PcbText(text) => Some(text),
        ItemRef::PcbField(field) if field.text.base.visible => Some(&field.text),
        _ => None,
    }
}

fn cached_entry_shape(run: &DrcRun, item: ItemId, layer: PcbLayerId) -> Option<ParentShape> {
    match cached_text(run, item) {
        Some(text) => Some(ParentShape::Shape(run.caches.text_shape(run.board, item, text))),
        None if (layer == F_MASK || layer == B_MASK) && matches!(item, ItemId::Pad { .. }) => {
            Some(ParentShape::Shape(Arc::new(super::solder_mask::aperture_shape(run, item, layer))))
        }
        None => entry_shape(run.board, item, layer),
    }
}

fn is_rule_area(board: &ExprBoard, item: ItemId) -> bool {
    item.kicad_type(board.board) == PCB_ZONE_T && zone_of(board.board, item).is_some_and(|zone| zone.is_rule_area)
}

pub fn run(run: &mut DrcRun) -> bool {
    let board = run.board;
    let pcb = board.board;
    let check_individual_mask_items = board.design.solder_mask_min_width <= 0;
    if run.is_error_limit_exceeded(DrcCode::SilkClearance) && run.is_error_limit_exceeded(DrcCode::SilkMaskClearance) {
        return true;
    }
    let largest = run.engine.query_worst_constraint(DrcConstraintType::SilkClearance, false).map_or(0, |worst| worst.value.min());
    let judged = judged_layers(run.engine, check_individual_mask_items);
    let indexed = judged.or(Lset::of(&[F_SILKS, B_SILKS]));
    let judged_pairs: Vec<LayerPair> = LAYER_PAIRS.into_iter().filter(|&(_, target)| judged.contains(target)).collect();
    let mut tree = DrcRtree::new();
    let mut items = Vec::new();
    run.for_each_geometry_item(&ALL_BASIC_ITEMS, indexed, |item| {
        items.push(item);
        true
    });
    let shapes = entry_shapes(run, &items, |item| item.layer_set(pcb).and(indexed));
    let mut entries = Vec::new();
    for (index, (&item, shapes)) in items.iter().zip(shapes).enumerate() {
        if !run.report_progress_every(index, items.len(), 500) {
            return false;
        }
        entries.extend(shapes.into_iter().filter_map(|(layer, shape)| Some((item, layer, shape?))));
    }
    let base_tree = run.engine.silk_carry().map(|carry| &carry.hits.tree);
    let rects = tree.insert_shapes(board, entries, 0, true, base_tree);
    let off_board: Option<HashSet<ItemId>> = Outline::of_kicad11(board).map(|outline| items.iter().copied().filter(|&item| outline.excludes(board, item)).collect());
    let outline = update_board_outline(pcb);
    let outline = (!outline.is_empty() && off_board.is_none()).then_some(outline);
    let layout = (run.engine.keeps_silk_hits() || run.engine.silk_carry().is_some()).then(|| Layout::of(run, &tree, indexed));
    let carried = run.engine.silk_carry().filter(|carry| carry.hits.largest == largest && carry.hits.check_individual_mask_items == check_individual_mask_items && carry.hits.judged == judged);
    let carried_pairs = match (carried, &layout) {
        (Some(carry), Some(layout)) => candidates_from(run, carry, &tree, layout, largest, &judged_pairs),
        _ => None,
    };
    let carried = carried_pairs.is_some();
    let mut pairs = carried_pairs.unwrap_or_else(|| tree.colliding_pair_candidates(&tree, &judged_pairs, largest));
    if pcb.kicad11.is_some() {
        rects.packed_order(&mut pairs, |id| !off_board.as_ref().is_some_and(|off| off.contains(&tree.entry(id).parent)));
    }
    let tests: Vec<PairTest> = {
        let context = PairContext {
            run: &*run,
            tree: &tree,
            outline: outline.as_ref(),
            outline_bbox: outline.as_ref().map(|outline| outline.bbox(0)),
            meets_outline_bbox: OnceMap::default(),
            entry_meets_outline_bbox: (0..tree.size()).map(|_| OnceLock::new()).collect(),
            outline_collisions: (0..tree.size()).map(|_| OnceLock::new()).collect(),
            check_individual_mask_items,
            off_board: off_board.as_ref(),
        };
        pairs.par_iter().map(|pair| context.test(pair)).collect()
    };
    let hits: Vec<(usize, u32, u32)> = match &layout {
        Some(_) => pairs.iter().zip(&tests).filter(|(_, test)| matches!(test, PairTest::Test { hit: Some(_), .. })).map(|(&(pair, ref_index, test_index), _)| (pair_index(pair), ref_index, test_index)).collect(),
        None => Vec::new(),
    };
    let mut colliding: HashSet<(ItemId, ItemId)> = HashSet::new();
    let count = pairs.len();
    for (done, (&(pair, ref_index, test_index), test)) in pairs.iter().zip(tests).enumerate() {
        if !run.report_progress_every(done, count, 500) {
            break;
        }
        let ref_parent = tree.entry(ref_index).parent;
        let test_parent = tree.entry(test_index).parent;
        let key = if ref_parent <= test_parent { (ref_parent, test_parent) } else { (test_parent, ref_parent) };
        if colliding.contains(&key) {
            continue;
        }
        if run.is_error_limit_exceeded(DrcCode::SilkClearance) && run.is_error_limit_exceeded(DrcCode::SilkMaskClearance) {
            break;
        }
        let PairTest::Test { code, min_clearance, hit } = test else { continue };
        if run.is_error_limit_exceeded(code) {
            continue;
        }
        let Some(hit) = hit else { continue };
        let mut violation = run.item(code, &[hit.ref_item, hit.test_item], hit.pos, pair.1);
        if min_clearance > 0 {
            let detail = run.format_msg(CLEARANCE_FORMAT, &hit.constraint.name(run.engine), f64::from(min_clearance), f64::from(hit.actual));
            violation.set_error_detail(&detail);
        }
        violation.rule = run.violating_rule(&hit.constraint);
        violation.path = hit.path;
        run.report_violation(violation);
        colliding.insert(key);
    }
    if let Some(layout) = &layout {
        let kept = SilkHits::of(run, (largest, check_individual_mask_items, carried, judged), hits, layout, tree, rects);
        run.engine.store_silk_hits(kept.map(Arc::new));
    }
    !run.cancelled
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct EntryKey {
    item: Kiid,
    layer: PcbLayerId,
    subshape: (u8, i32, u32),
}

pub struct SilkHits {
    largest: i32,
    check_individual_mask_items: bool,
    texts: HashMap<Kiid, u128>,
    hits: Vec<(usize, EntryKey, EntryKey)>,
    carried: bool,
    judged: Lset,
    tree: LayerTrees,
}

impl SilkHits {
    pub fn carried(&self) -> bool {
        self.carried
    }

    pub fn reused_tree_layers(&self) -> usize {
        self.tree.reused()
    }
}

pub struct SilkCarry {
    pub hits: Arc<SilkHits>,
    pub changed: Arc<HashSet<Kiid>>,
}

struct Layout {
    keys: Vec<Option<EntryKey>>,
    ranks: Vec<u32>,
    orders: Vec<(PcbLayerId, Vec<u32>)>,
}

impl Layout {
    fn of(run: &DrcRun, tree: &DrcRtree, layers: Lset) -> Layout {
        let pcb = run.board.board;
        let uuids = per_item(tree, |entry| entry.parent.uuid(pcb));
        let (mut keys, mut ranks) = (vec![None; tree.size()], vec![0; tree.size()]);
        let orders: Vec<(PcbLayerId, Vec<u32>)> = layers.seq().map(|layer| (layer, tree.layer_order(layer))).collect();
        for (layer, order) in &orders {
            for (rank, &index) in (0..).zip(order.iter()) {
                keys[index as usize] = Some(EntryKey { item: uuids[index as usize], layer: *layer, subshape: tree.entry(index).subshape_key() });
                ranks[index as usize] = rank;
            }
        }
        Layout { keys, ranks, orders }
    }

    fn order(&self, layer: PcbLayerId) -> &[u32] {
        self.orders.iter().find(|(on, _)| *on == layer).map_or(&[], |(_, order)| order)
    }

    fn unique(&self, wanted: &HashSet<&EntryKey>) -> Option<HashMap<EntryKey, u32>> {
        let items: HashSet<Kiid> = wanted.iter().map(|key| key.item).collect();
        let mut found: HashMap<EntryKey, u32> = HashMap::new();
        let mut last: Option<(Kiid, bool)> = None;
        for (index, key) in (0..).zip(self.keys.iter()) {
            let Some(key) = key else { continue };
            let held = match last {
                Some((item, held)) if item == key.item => held,
                _ => items.contains(&key.item),
            };
            last = Some((key.item, held));
            if held && wanted.contains(key) && found.insert(key.clone(), index).is_some() {
                return None;
            }
        }
        Some(found)
    }
}

fn per_item<T: Clone>(tree: &DrcRtree, mut of: impl FnMut(&ItemWithShape) -> T) -> Vec<T> {
    let mut last: Option<(ItemId, T)> = None;
    (0..tree.size() as u32)
        .map(|index| {
            let entry = tree.entry(index);
            let parent = entry.parent;
            match &last {
                Some((item, value)) if *item == parent => value.clone(),
                _ => {
                    let value = of(entry);
                    last = Some((parent, value.clone()));
                    value
                }
            }
        })
        .collect()
}

fn pair_index(pair: LayerPair) -> usize {
    LAYER_PAIRS.iter().position(|&known| known == pair).expect("a silk candidate pair is one of LAYER_PAIRS")
}

fn carried_kind(pcb: &crate::pcb::board::Board, item: ItemId) -> bool {
    matches!(item.kicad_type(pcb), PCB_TRACE_T | PCB_ARC_T | PCB_VIA_T | PCB_PAD_T | PCB_SHAPE_T | PCB_ZONE_T)
}

struct Stamp(u128);

impl Write for Stamp {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        for byte in text.bytes() {
            self.0 = (self.0 ^ u128::from(byte)).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013B);
        }
        Ok(())
    }
}

pub(super) fn shape_stamp(text: &Text, shown: &str, in_footprint: bool, max_error: i32) -> u128 {
    let mut stamp = Stamp(0x6C62_272E_07BB_0142_62B8_2175_6295_C58D);
    write!(stamp, "{text:?}\0{shown}\0{in_footprint}\0{max_error}").expect("a stamp takes every string");
    stamp.0
}

fn text_stamp(run: &DrcRun, item: ItemId, text: &Text) -> u128 {
    let pcb = run.board.board;
    let footprint = item.parent_footprint().map(|index| &*pcb.footprints[index]);
    shape_stamp(text, &shown_text(pcb, footprint, text, 0), footprint.is_some(), run.board.design.max_error)
}

fn text_stamps(run: &DrcRun, tree: &DrcRtree) -> HashMap<Kiid, u128> {
    let pcb = run.board.board;
    let mut stamps = HashMap::new();
    for index in 0..tree.size() as u32 {
        let item = tree.entry(index).parent;
        if let Some(text) = cached_text(run, item) {
            stamps.entry(item.uuid(pcb)).or_insert_with(|| text_stamp(run, item, text));
        }
    }
    stamps
}

impl SilkHits {
    fn of(run: &DrcRun, (largest, check_individual_mask_items, carried, judged): (i32, bool, bool, Lset), hits: Vec<(usize, u32, u32)>, layout: &Layout, tree: DrcRtree, rects: Inserted) -> Option<SilkHits> {
        let keyed: Vec<(usize, EntryKey, EntryKey)> = hits.into_iter().map(|(pair, ref_index, test_index)| Some((pair, layout.keys[ref_index as usize].clone()?, layout.keys[test_index as usize].clone()?))).collect::<Option<_>>()?;
        let (silk_wanted, target_wanted): (HashSet<&EntryKey>, HashSet<&EntryKey>) = (keyed.iter().map(|hit| &hit.1).collect(), keyed.iter().map(|hit| &hit.2).collect());
        layout.unique(&silk_wanted)?;
        layout.unique(&target_wanted)?;
        let texts = text_stamps(run, &tree);
        let tree = tree.into_layer_trees(rects);
        Some(SilkHits { largest, check_individual_mask_items, texts, hits: keyed, carried, judged, tree })
    }
}

fn candidates_from(run: &DrcRun, carry: &SilkCarry, tree: &DrcRtree, layout: &Layout, largest: i32, judged_pairs: &[LayerPair]) -> Option<Vec<(LayerPair, u32, u32)>> {
    let pcb = run.board.board;
    let base = &carry.hits;
    let fresh: Vec<bool> = per_item(tree, |entry| {
        let uuid = entry.parent.uuid(pcb);
        if carry.changed.contains(&uuid) {
            return true;
        }
        if let Some(text) = cached_text(run, entry.parent) {
            return base.texts.get(&uuid) != Some(&text_stamp(run, entry.parent, text));
        }
        !carried_kind(pcb, entry.parent)
    });
    let silk_at = layout.unique(&base.hits.iter().map(|hit| &hit.1).collect())?;
    let target_at = layout.unique(&base.hits.iter().map(|hit| &hit.2).collect())?;
    let carried = base.hits.iter().filter_map(|(pair, ref_key, test_key)| {
        let (ref_index, test_index) = (*silk_at.get(ref_key)?, *target_at.get(test_key)?);
        (!fresh[ref_index as usize] && !fresh[test_index as usize]).then_some((*pair, ref_index, test_index))
    });
    let around: Vec<(usize, u32, u32)> = judged_pairs
        .par_iter()
        .flat_map_iter(|&(ref_layer, target_layer)| {
            let pair = pair_index((ref_layer, target_layer));
            let mut found = Vec::new();
            for &ref_index in layout.order(ref_layer).iter().filter(|&&index| fresh[index as usize]) {
                let entry = tree.entry(ref_index);
                tree.search_layer(target_layer, &entry.shape().bbox(0).inflated_by(largest), |test_index| {
                    if tree.entry(test_index).parent != entry.parent {
                        found.push((pair, ref_index, test_index));
                    }
                });
            }
            for &test_index in layout.order(target_layer).iter().filter(|&&index| fresh[index as usize]) {
                let test = tree.entry(test_index);
                let test_bbox = test.shape().bbox(0);
                tree.search_layer(ref_layer, &test_bbox.inflated_by(largest.saturating_add(1)), |ref_index| {
                    let entry = tree.entry(ref_index);
                    if !fresh[ref_index as usize] && entry.parent != test.parent && boxes_overlap(&entry.shape().bbox(0).inflated_by(largest), &test_bbox) {
                        found.push((pair, ref_index, test_index));
                    }
                });
            }
            found
        })
        .collect();
    let mut pairs: Vec<(usize, u32, u32)> = carried.chain(around).collect();
    pairs.sort_unstable_by_key(|&(pair, ref_index, test_index)| (pair, layout.ranks[ref_index as usize], layout.ranks[test_index as usize]));
    Some(pairs.into_iter().map(|(pair, ref_index, test_index)| (LAYER_PAIRS[pair], ref_index, test_index)).collect())
}
