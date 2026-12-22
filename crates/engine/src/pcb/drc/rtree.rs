// Port of KiCad 10.0.8 pcbnew/drc/drc_rtree.h.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rayon::prelude::*;

use crate::geom::box2::Box2I;
use crate::geom::rtree::RTree;
use crate::geom::shape::{Shape, ShapeRef, ShapeType};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_line_chain_base::LineChainBase;
use crate::geom::shape_poly_set::TriRef;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::vector2d::V2;
use crate::properties::ItemRef;

use super::super::expr::item::ItemId;
use super::super::expr::ExprBoard;
use super::super::item::{PCB_FIELD_T, PCB_PAD_T};
use super::super::layer::{PcbLayerId, PCB_LAYER_ID_COUNT, UNDEFINED_LAYER};
use super::item_props::zone_of;

#[derive(Clone)]
pub enum ParentShape {
    Shape(Arc<Shape>),
    Poly(Arc<ShapePolySet>),
}

impl ParentShape {
    pub fn as_ref(&self) -> ShapeRef<'_> {
        match self {
            ParentShape::Shape(shape) => Shape::as_ref(shape),
            ParentShape::Poly(poly) => ShapeRef::PolySet(poly),
        }
    }
}

#[derive(Clone)]
enum Subshape {
    Whole,
    Compound(u32),
    Triangle { poly: i32, triangle: u32 },
    Hole(Box<ShapeSegment>),
}

#[derive(Clone)]
pub struct ItemWithShape {
    pub parent: ItemId,
    parent_shape: ParentShape,
    subshape: Subshape,
}

impl ItemWithShape {
    pub fn shape(&self) -> ShapeRef<'_> {
        match &self.subshape {
            Subshape::Whole => self.parent_shape.as_ref(),
            Subshape::Compound(index) => match self.parent_shape.as_ref() {
                ShapeRef::Compound(compound) => compound.shapes()[*index as usize].as_ref(),
                _ => unreachable!("a compound subshape has a compound parent"),
            },
            Subshape::Triangle { poly, triangle } => match self.parent_shape.as_ref() {
                ShapeRef::PolySet(set) => {
                    let tpoly = set.triangulated_polygon(*poly);
                    ShapeRef::Tri(TriRef { tri: tpoly.triangle(*triangle as usize), parent: tpoly })
                }
                _ => unreachable!("a triangle has a polygon parent"),
            },
            Subshape::Hole(hole) => ShapeRef::Segment(&**hole),
        }
    }

    pub fn parent_shape(&self) -> ShapeRef<'_> {
        self.parent_shape.as_ref()
    }

    pub fn subshape_key(&self) -> (u8, i32, u32) {
        match &self.subshape {
            Subshape::Whole => (0, 0, 0),
            Subshape::Compound(index) => (1, 0, *index),
            Subshape::Triangle { poly, triangle } => (2, *poly, *triangle),
            Subshape::Hole(_) => (3, 0, 0),
        }
    }
}

pub type LayerPair = (PcbLayerId, PcbLayerId);

pub struct DrcRtree {
    trees: Vec<RTree<u32, i32>>,
    items: Vec<ItemWithShape>,
}

type PendingRect = ([i32; 2], [i32; 2], u32);

pub struct Inserted {
    rects: Vec<Vec<PendingRect>>,
    reused: usize,
}

pub struct LayerTrees {
    items: usize,
    rects: Vec<Vec<PendingRect>>,
    trees: Vec<RTree<u32, i32>>,
    reused: usize,
}

impl LayerTrees {
    pub fn reused(&self) -> usize {
        self.reused
    }
}

impl Default for DrcRtree {
    fn default() -> DrcRtree {
        DrcRtree::new()
    }
}

fn rect(bbox: &Box2I) -> ([i32; 2], [i32; 2]) {
    ([bbox.x(), bbox.y()], [bbox.right(), bbox.bottom()])
}

pub fn effective_parent_shape(board: &ExprBoard, item: ItemId, layer: PcbLayerId) -> ParentShape {
    if let Some(zone) = zone_of(board.board, item) {
        if zone.is_rule_area {
            return ParentShape::Poly(board.zone_outline(item));
        }
        if zone.fills.contains_key(&layer) {
            return ParentShape::Poly(board.zone_fill(item, layer));
        }
        return ParentShape::Shape(Arc::new(Shape::Null));
    }
    ParentShape::Shape(Arc::new(board.effective_shape(item, layer)))
}

fn entries_of(
    board: &ExprBoard,
    item: ItemId,
    shape: ParentShape,
    worst_clearance: i32,
    atomic_tables: bool,
    mut emit: impl FnMut(Box2I, ItemWithShape),
) {
    let kicad_type = item.kicad_type(board.board);
    let parent = match item {
        ItemId::TableCell { table, .. } if atomic_tables => ItemId::Drawing(table),
        ItemId::FpTableCell { footprint, table, .. } if atomic_tables => ItemId::FpDrawing { footprint, drawing: table },
        _ => item,
    };
    let subshapes: Vec<Subshape> = match shape.as_ref() {
        whole if !whole.has_indexable_subshapes() => vec![Subshape::Whole],
        ShapeRef::Compound(compound) => (0..compound.shapes().len() as u32).map(Subshape::Compound).collect(),
        ShapeRef::PolySet(set) => (0..set.triangulated_poly_count() as i32)
            .flat_map(|poly| (0..set.triangulated_polygon(poly).get_triangle_count() as u32).map(move |triangle| Subshape::Triangle { poly, triangle }))
            .collect(),
        _ => vec![Subshape::Whole],
    };
    for subshape in subshapes {
        let entry = ItemWithShape { parent, parent_shape: shape.clone(), subshape };
        if entry.shape().shape_type() == ShapeType::Null {
            continue;
        }
        let mut bbox = entry.shape().bbox(0);
        bbox.inflate_by(worst_clearance);
        emit(bbox, entry);
    }
    if kicad_type == PCB_PAD_T && pad_has_hole(board, item) {
        if let Some(hole) = board.effective_hole_shape(item) {
            let mut bbox = hole.bbox(0);
            bbox.inflate_by(worst_clearance);
            emit(bbox, ItemWithShape { parent, parent_shape: shape, subshape: Subshape::Hole(Box::new(hole)) });
        }
    }
}

pub fn entry_shape(board: &ExprBoard, item: ItemId, ref_layer: PcbLayerId) -> Option<ParentShape> {
    if item.kicad_type(board.board) == PCB_FIELD_T {
        if let ItemRef::PcbField(field) = item.view(board.board) {
            if !field.text.base.visible {
                return None;
            }
        }
    }
    Some(effective_parent_shape(board, item, ref_layer))
}

fn pad_has_hole(board: &ExprBoard, item: ItemId) -> bool {
    match item.view(board.board) {
        ItemRef::Pad(pad) => pad.padstack.drill.size.x > 0 && pad.padstack.drill.size.y > 0,
        _ => false,
    }
}

impl DrcRtree {
    pub fn new() -> DrcRtree {
        DrcRtree { trees: (0..PCB_LAYER_ID_COUNT).map(|_| RTree::new()).collect(), items: Vec::new() }
    }

    fn tree(&self, layer: PcbLayerId) -> Option<&RTree<u32, i32>> {
        usize::try_from(layer.0).ok().and_then(|index| self.trees.get(index))
    }

    fn push(&mut self, layer: PcbLayerId, bbox: &Box2I, entry: ItemWithShape) {
        let (min, max) = rect(bbox);
        self.items.push(entry);
        let index = (self.items.len() - 1) as u32;
        self.trees[layer.0 as usize].insert(min, max, index);
    }

    pub fn insert(&mut self, board: &ExprBoard, item: ItemId, layer: PcbLayerId, worst_clearance: i32, atomic_tables: bool) {
        self.insert_on(board, item, layer, layer, worst_clearance, atomic_tables);
    }

    pub fn insert_on(
        &mut self,
        board: &ExprBoard,
        item: ItemId,
        ref_layer: PcbLayerId,
        target_layer: PcbLayerId,
        worst_clearance: i32,
        atomic_tables: bool,
    ) {
        assert!(target_layer != UNDEFINED_LAYER, "an R-tree entry has a layer");
        if let Some(shape) = entry_shape(board, item, ref_layer) {
            self.insert_shape(board, item, target_layer, shape, worst_clearance, atomic_tables);
        }
    }

    pub fn insert_shape(
        &mut self,
        board: &ExprBoard,
        item: ItemId,
        target_layer: PcbLayerId,
        shape: ParentShape,
        worst_clearance: i32,
        atomic_tables: bool,
    ) {
        entries_of(board, item, shape, worst_clearance, atomic_tables, |bbox, entry| self.push(target_layer, &bbox, entry));
    }

    pub fn insert_shapes(
        &mut self,
        board: &ExprBoard,
        shapes: Vec<(ItemId, PcbLayerId, ParentShape)>,
        worst_clearance: i32,
        atomic_tables: bool,
        base: Option<&LayerTrees>,
    ) -> Inserted {
        let mut pending: Vec<Vec<PendingRect>> = (0..self.trees.len()).map(|_| Vec::new()).collect();
        let items = &mut self.items;
        for (item, target_layer, shape) in shapes {
            let layer_pending = &mut pending[target_layer.0 as usize];
            entries_of(board, item, shape, worst_clearance, atomic_tables, |bbox, entry| {
                items.push(entry);
                let (min, max) = rect(&bbox);
                layer_pending.push((min, max, (items.len() - 1) as u32));
            });
        }
        let same_rects = |layer: usize, base: &LayerTrees| {
            let (old, new) = (&base.rects[layer], &pending[layer]);
            !new.is_empty() && old.len() == new.len() && old.iter().zip(new).all(|(old, new)| old.0 == new.0 && old.1 == new.1)
        };
        let reused: Vec<bool> = (0..pending.len()).map(|layer| base.is_some_and(|base| same_rects(layer, base))).collect();
        let mut remap = Vec::new();
        if let Some(base) = base.filter(|_| reused.contains(&true)) {
            remap = vec![u32::MAX; base.items];
            for layer in (0..pending.len()).filter(|&layer| reused[layer]) {
                for (old, new) in base.rects[layer].iter().zip(&pending[layer]) {
                    remap[old.2 as usize] = new.2;
                }
            }
        }
        self.trees.par_iter_mut().zip(&pending).enumerate().for_each(|(layer, (tree, entries))| match base.filter(|_| reused[layer]) {
            Some(base) => *tree = base.trees[layer].compacted(|old| remap[old as usize]),
            None => {
                for &(min, max, index) in entries {
                    tree.insert(min, max, index);
                }
            }
        });
        Inserted { reused: reused.iter().filter(|&&reused| reused).count(), rects: pending }
    }

    pub fn into_layer_trees(self, inserted: Inserted) -> LayerTrees {
        LayerTrees { items: self.items.len(), rects: inserted.rects, trees: self.trees, reused: inserted.reused }
    }

    pub fn clear(&mut self) {
        *self = DrcRtree::new();
    }

    fn search<'s>(&'s self, layer: PcbLayerId, min: [i32; 2], max: [i32; 2], mut visit: impl FnMut(&'s ItemWithShape) -> bool) {
        if let Some(tree) = self.tree(layer) {
            tree.search(min, max, |index| visit(&self.items[index as usize]));
        }
    }

    pub fn check_colliding(&self, ref_shape: ShapeRef, layer: PcbLayerId, clearance: i32, filter: Option<&dyn Fn(ItemId) -> bool>) -> bool {
        let mut bbox = ref_shape.bbox(0);
        bbox.inflate_by(clearance);
        let (min, max) = rect(&bbox);
        let mut count = 0;
        self.search(layer, min, max, |entry| {
            if filter.is_none_or(|filter| filter(entry.parent)) {
                let mut actual = 0;
                if ref_shape.collide(&entry.shape(), clearance, Some(&mut actual), None) {
                    count += 1;
                    return false;
                }
            }
            true
        });
        count > 0
    }

    pub fn check_colliding_resolved(
        &self,
        ref_shape: ShapeRef,
        layer: PcbLayerId,
        max_clearance: i32,
        mut resolver: impl FnMut(ItemId) -> Option<i32>,
    ) -> bool {
        let mut bbox = ref_shape.bbox(0);
        bbox.inflate_by(max_clearance);
        let (min, max) = rect(&bbox);
        let mut collision = false;
        let mut resolved: HashMap<ItemId, Option<i32>> = HashMap::new();
        self.search(layer, min, max, |entry| {
            let clearance = *resolved.entry(entry.parent).or_insert_with(|| resolver(entry.parent));
            let Some(clearance) = clearance else { return true };
            if ref_shape.collide(&entry.shape(), clearance, None, None) {
                collision = true;
                return false;
            }
            true
        });
        collision
    }

    #[allow(clippy::too_many_arguments)]
    pub fn query_colliding(
        &self,
        board: &ExprBoard,
        ref_item: ItemId,
        ref_layer: PcbLayerId,
        target_layer: PcbLayerId,
        mut filter: Option<&mut dyn FnMut(ItemId) -> bool>,
        mut visitor: Option<&mut dyn FnMut(ItemId) -> bool>,
        clearance: i32,
    ) -> i32 {
        let mut colliding: HashSet<ItemId> = HashSet::new();
        let mut filtered_out: HashMap<ItemId, bool> = HashMap::new();
        let mut bbox = board.bounding_box(ref_item);
        bbox.inflate_by(clearance);
        let (min, max) = rect(&bbox);
        let ref_shape = effective_parent_shape(board, ref_item, ref_layer);
        let mut count = 0;
        self.search(target_layer, min, max, |entry| {
            if entry.parent == ref_item || colliding.contains(&entry.parent) {
                return true;
            }
            let filtered = *filtered_out
                .entry(entry.parent)
                .or_insert_with(|| filter.as_mut().is_some_and(|filter| !filter(entry.parent)));
            if filtered {
                return true;
            }
            if ref_shape.as_ref().collide(&entry.shape(), clearance, None, None) {
                colliding.insert(entry.parent);
                count += 1;
                if let Some(visitor) = visitor.as_mut() {
                    return visitor(entry.parent);
                }
            }
            true
        });
        count
    }

    pub fn query_colliding_actual(&self, bbox: &Box2I, ref_shape: ShapeRef, layer: PcbLayerId, clearance: i32) -> Option<(i32, V2)> {
        let mut bbox = *bbox;
        bbox.inflate_by(clearance);
        let (min, max) = rect(&bbox);
        let mut collision = false;
        let mut actual = i32::MAX;
        let mut pos = V2::default();
        self.search(layer, min, max, |entry| {
            let mut current_actual = 0;
            let mut current_pos = V2::default();
            if ref_shape.collide(&entry.shape(), clearance, Some(&mut current_actual), Some(&mut current_pos)) {
                collision = true;
                if current_actual < actual {
                    actual = current_actual;
                    pos = current_pos;
                }
                if actual <= 0 {
                    return false;
                }
            }
            true
        });
        collision.then_some((actual.max(0), pos))
    }

    pub fn query_colliding_box(&self, bbox: &Box2I, ref_shape: ShapeRef, layer: PcbLayerId) -> bool {
        let (min, max) = rect(bbox);
        let outline = box_query_outline(ref_shape);
        let mut collision = false;
        self.search(layer, min, max, |entry| {
            collision = box_query_hits(outline, ref_shape, entry.shape());
            !collision
        });
        collision
    }

    pub fn objects_at(&self, point: V2, layer: PcbLayerId, clearance: i32) -> HashSet<ItemId> {
        let mut found = HashSet::new();
        self.search(layer, [point.x - clearance, point.y - clearance], [point.x + clearance, point.y + clearance], |entry| {
            found.insert(entry.parent);
            true
        });
        found
    }

    pub fn query_colliding_pairs<C>(
        &self,
        context: &mut C,
        ref_tree: &DrcRtree,
        layer_pairs: &[LayerPair],
        mut visitor: impl FnMut(&mut C, &LayerPair, &ItemWithShape, &ItemWithShape, &mut bool) -> bool,
        max_clearance: i32,
        mut progress_reporter: impl FnMut(&mut C, usize, usize) -> bool,
    ) {
        let pairs = self.colliding_pair_candidates(ref_tree, layer_pairs, max_clearance);
        let mut colliding: HashSet<(ItemId, ItemId)> = HashSet::new();
        let count = pairs.len();
        for (done, (pair, ref_index, test_index)) in pairs.into_iter().enumerate() {
            if !progress_reporter(context, done, count) {
                break;
            }
            let ref_entry = &ref_tree.items[ref_index as usize];
            let test_entry = &self.items[test_index as usize];
            let key = if ref_entry.parent <= test_entry.parent {
                (ref_entry.parent, test_entry.parent)
            } else {
                (test_entry.parent, ref_entry.parent)
            };
            if colliding.contains(&key) {
                continue;
            }
            let mut collision = false;
            if !visitor(context, &pair, ref_entry, test_entry, &mut collision) {
                break;
            }
            if collision {
                colliding.insert(key);
            }
        }
    }

    pub fn colliding_pair_candidates(&self, ref_tree: &DrcRtree, layer_pairs: &[LayerPair], max_clearance: i32) -> Vec<(LayerPair, u32, u32)> {
        let per_pair: Vec<Vec<(LayerPair, u32, u32)>> = layer_pairs
            .par_iter()
            .map(|&pair| {
                let (ref_layer, target_layer) = pair;
                let Some(tree) = self.tree(target_layer) else { return Vec::new() };
                let ref_indices = ref_tree.on_layer_indices(ref_layer);
                let found: Vec<Vec<(LayerPair, u32, u32)>> = ref_indices
                    .par_iter()
                    .map(|&ref_index| {
                        let ref_entry = &ref_tree.items[ref_index as usize];
                        let mut bbox = ref_entry.shape().bbox(0);
                        bbox.inflate_by(max_clearance);
                        let (min, max) = rect(&bbox);
                        let mut pairs = Vec::new();
                        tree.search(min, max, |test_index| {
                            if self.items[test_index as usize].parent != ref_entry.parent {
                                pairs.push((pair, ref_index, test_index));
                            }
                            true
                        });
                        pairs
                    })
                    .collect();
                found.concat()
            })
            .collect();
        per_pair.concat()
    }

    pub fn entry(&self, index: u32) -> &ItemWithShape {
        &self.items[index as usize]
    }

    pub fn layer_order(&self, layer: PcbLayerId) -> Vec<u32> {
        self.on_layer_indices(layer)
    }

    pub fn search_layer(&self, layer: PcbLayerId, bbox: &Box2I, mut visit: impl FnMut(u32)) {
        if let Some(tree) = self.tree(layer) {
            let (min, max) = rect(bbox);
            tree.search(min, max, |index| {
                visit(index);
                true
            });
        }
    }

    pub fn size(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn on_layer_indices(&self, layer: PcbLayerId) -> Vec<u32> {
        self.tree(layer).map(RTree::items).unwrap_or_default()
    }

    pub fn on_layer(&self, layer: PcbLayerId) -> impl Iterator<Item = &ItemWithShape> {
        self.on_layer_indices(layer).into_iter().map(|index| &self.items[index as usize])
    }

    pub fn overlapping(&self, layer: PcbLayerId, bbox: &Box2I) -> Vec<&ItemWithShape> {
        let (min, max) = rect(bbox);
        let mut found = Vec::new();
        self.search(layer, min, max, |entry| {
            found.push(entry);
            true
        });
        found
    }

}

pub fn box_query_outline<'a>(ref_shape: ShapeRef<'a>) -> Option<&'a ShapeLineChain> {
    match ref_shape {
        ShapeRef::PolySet(poly) if poly.outline_count() == 1 && poly.hole_count(0) == 0 => Some(poly.coutline(0)),
        _ => None,
    }
}

pub fn box_query_hits(outline: Option<&ShapeLineChain>, ref_shape: ShapeRef, entry: ShapeRef) -> bool {
    let Some(outline) = outline else { return ref_shape.collide(&entry, 0, None, None) };
    let ShapeRef::Tri(tri) = entry else { return false };
    (0..tri.get_segment_count() as i32).any(|index| outline.collide_seg(&tri.get_segment(index), 0, None, None)) || tri.point_inside(outline.cpoint(0), 0, false)
}

pub fn boxes_overlap(a: &Box2I, b: &Box2I) -> bool {
    let (a, b) = (rect(a), rect(b));
    (0..2).all(|axis| !(a.0[axis] > b.1[axis] || b.0[axis] > a.1[axis]))
}
