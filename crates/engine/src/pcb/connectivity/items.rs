// Port of KiCad 10.0.8 pcbnew/connectivity/connectivity_items.cpp, connectivity_items.h and connectivity_rtree.h.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::geom::box2::Box2I;
use crate::geom::rtree::RTree;
use crate::geom::shape::{Shape as GeomShape, ShapeRef};
use crate::geom::shape_compound::ShapeCompound;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::TriRef;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;

use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{Item, ItemRef};
use crate::pcb::item::{PCB_ARC_T, PCB_PAD_T, PCB_SHAPE_T, PCB_TRACE_T, PCB_VIA_T, PCB_ZONE_T};
use crate::pcb::layer::*;
use crate::pcb::pad::PadAttrib;
use crate::pcb::pad_geom::{PadEffectiveShape, PadShapes};

pub type ItemId = usize;
pub type AnchorId = usize;

#[derive(Debug, Clone)]
pub struct CnAnchor {
    pub pos: V2,
    pub item: Option<ItemId>,
    pub tag: i32,
    pub noline: bool,
    pub cluster: Option<u64>,
}

impl CnAnchor {
    pub const TAG_UNCONNECTED: i32 = -1;

    fn new(pos: V2, item: ItemId) -> CnAnchor {
        CnAnchor { pos, item: Some(item), tag: -1, noline: false, cluster: None }
    }
}

#[derive(Debug, Clone)]
pub enum ItemGeometry {
    None,
    Pad(Box<PadShapes>),
    Shape(Box<ShapeCompound>),
}

pub struct ZoneLayer {
    pub layer: PcbLayerId,
    pub subpoly_index: i32,
    fill: Arc<ShapePolySet>,
    teardrop: bool,
    polys: Vec<(u32, u32)>,
    index: TriangleIndex,
}

const INDEX_FANOUT: usize = 16;

#[derive(Default)]
struct TriangleIndex {
    upper: Vec<Vec<[i32; 4]>>,
    ids: Vec<u32>,
}

fn boxes_overlap(a: &[i32; 4], b: &[i32; 4]) -> bool {
    !(a[0] > b[2] || b[0] > a[2] || a[1] > b[3] || b[1] > a[3])
}

impl TriangleIndex {
    #[cfg(test)]
    fn heap_bytes(&self) -> usize {
        self.upper.capacity() * std::mem::size_of::<Vec<[i32; 4]>>() + self.upper.iter().map(|level| level.capacity() * std::mem::size_of::<[i32; 4]>()).sum::<usize>() + self.ids.capacity() * 4
    }

    fn new(mut entries: Vec<([i32; 4], u32)>) -> TriangleIndex {
        let leaves = entries.len().div_ceil(INDEX_FANOUT);
        let slice = (leaves as f64).sqrt().ceil().max(1.0) as usize * INDEX_FANOUT;
        entries.sort_unstable_by_key(|(b, id)| (b[0] as i64 + b[2] as i64, *id));
        for part in entries.chunks_mut(slice) {
            part.sort_unstable_by_key(|(b, id)| (b[1] as i64 + b[3] as i64, *id));
        }
        let ids = entries.iter().map(|(_, id)| *id).collect();
        let mut levels = vec![entries.into_iter().map(|(b, _)| b).collect::<Vec<_>>()];
        while levels.last().is_some_and(|level| level.len() > INDEX_FANOUT) {
            let next = levels[levels.len() - 1]
                .chunks(INDEX_FANOUT)
                .map(|group| group.iter().fold(group[0], |c, b| [c[0].min(b[0]), c[1].min(b[1]), c[2].max(b[2]), c[3].max(b[3])]))
                .collect();
            levels.push(next);
        }
        levels.remove(0);
        TriangleIndex { upper: levels, ids }
    }

    fn level_len(&self, level: usize) -> usize {
        if level == 0 { self.ids.len() } else { self.upper[level - 1].len() }
    }

    fn box_at(&self, level: usize, i: usize, leaf: &impl Fn(u32) -> [i32; 4]) -> [i32; 4] {
        if level == 0 { leaf(self.ids[i]) } else { self.upper[level - 1][i] }
    }

    fn top_overlaps(&self, query: &[i32; 4], leaf: &impl Fn(u32) -> [i32; 4]) -> bool {
        let top = self.upper.len();
        (0..self.level_len(top)).any(|i| boxes_overlap(&self.box_at(top, i, leaf), query))
    }

    fn any(&self, query: [i32; 4], leaf: &impl Fn(u32) -> [i32; 4], mut hit: impl FnMut(u32) -> bool) -> bool {
        let top = self.upper.len();
        self.any_in(top, 0..self.level_len(top), &query, leaf, &mut hit)
    }

    fn any_in(&self, level: usize, range: std::ops::Range<usize>, query: &[i32; 4], leaf: &impl Fn(u32) -> [i32; 4], hit: &mut impl FnMut(u32) -> bool) -> bool {
        for i in range {
            if !boxes_overlap(&self.box_at(level, i, leaf), query) {
                continue;
            }
            let found = if level == 0 {
                hit(self.ids[i])
            } else {
                let below = self.level_len(level - 1);
                self.any_in(level - 1, i * INDEX_FANOUT..((i + 1) * INDEX_FANOUT).min(below), query, leaf, hit)
            };
            if found {
                return true;
            }
        }
        false
    }
}

impl ZoneLayer {
    #[cfg(test)]
    pub(crate) fn heap_bytes(&self) -> usize {
        std::mem::size_of::<ZoneLayer>() + self.polys.capacity() * std::mem::size_of::<(u32, u32)>() + self.index.heap_bytes()
    }

    pub fn new(fill: &Arc<ShapePolySet>, layer: PcbLayerId, subpoly_index: i32, teardrop: bool) -> ZoneLayer {
        let mut zl = ZoneLayer { layer, subpoly_index, fill: fill.clone(), teardrop, polys: Vec::new(), index: TriangleIndex::default() };
        if teardrop {
            return zl;
        }
        let mut count = 0u32;
        for ii in 0..fill.triangulated_poly_count() {
            let tri_poly = fill.triangulated_polygon(ii as i32);
            if tri_poly.get_source_outline_index() == subpoly_index {
                zl.polys.push((count, ii));
                count = u32::try_from(count as usize + tri_poly.get_triangle_count()).expect("a fill outline holds fewer than 2^32 triangles");
            }
        }
        let mut entries = Vec::with_capacity(count as usize);
        for &(_, ii) in &zl.polys {
            for tri in fill.triangulated_polygon(ii as i32).tri_refs() {
                let bbox = tri.bbox(0);
                entries.push(([bbox.x(), bbox.y(), bbox.right(), bbox.bottom()], entries.len() as u32));
            }
        }
        zl.polys.shrink_to_fit();
        zl.index = TriangleIndex::new(entries);
        zl
    }

    fn tri(&self, id: u32) -> TriRef<'_> {
        let (first, ii) = self.polys[self.polys.partition_point(|&(first, _)| first <= id) - 1];
        let poly = self.fill.triangulated_polygon(ii as i32);
        TriRef { tri: poly.triangle((id - first) as usize), parent: poly }
    }

    fn tri_box(&self, id: u32) -> [i32; 4] {
        let bbox = self.tri(id).bbox(0);
        [bbox.x(), bbox.y(), bbox.right(), bbox.bottom()]
    }

    pub fn fill(&self) -> &Arc<ShapePolySet> {
        &self.fill
    }

    pub fn indexed_triangles(&self) -> Option<usize> {
        (!self.teardrop).then_some(self.index.ids.len())
    }

    pub fn any_triangle(&self, query: [i32; 4], mut hit: impl FnMut(TriRef<'_>) -> bool) -> bool {
        self.index.any(query, &|id| self.tri_box(id), |id| hit(self.tri(id)))
    }

    pub fn may_touch_track(&self, track_bbox: Box2I) -> bool {
        let query = [track_bbox.x(), track_bbox.y(), track_bbox.right(), track_bbox.bottom()];
        self.teardrop || self.index.top_overlaps(&query, &|id| self.tri_box(id))
    }

    pub fn outline(&self) -> &ShapeLineChain {
        self.fill.coutline(self.subpoly_index)
    }

    pub fn has_valid_outline(&self) -> bool {
        self.outline().point_count() > 0
    }

    pub fn contains_point(&self, p: V2) -> bool {
        if self.outline().point_count() == 0 {
            return false;
        }
        if self.teardrop {
            return self.outline().collide_point(p, 0, None, None);
        }
        self.index.any([p.x, p.y, p.x, p.y], &|id| self.tri_box(id), |id| ShapeRef::Tri(self.tri(id)).collide_point(p, 0, None, None))
    }

    pub fn collide(&self, shape: ShapeRef<'_>) -> bool {
        if self.outline().point_count() == 0 {
            return false;
        }
        if self.teardrop {
            return shape.collide(&ShapeRef::LineChain(self.outline()), 0, None, None);
        }
        let bbox = shape.bbox(0);
        self.index.any([bbox.x(), bbox.y(), bbox.right(), bbox.bottom()], &|id| self.tri_box(id), |id| shape.collide(&ShapeRef::Tri(self.tri(id)), 0, None, None))
    }
}

pub struct CnItem {
    pub parent: ItemRef,
    pub zone: Option<Arc<ZoneLayer>>,
    pub geometry: ItemGeometry,
    pub kicad_type: i32,
    can_change_net: bool,
    net: i32,
    valid: bool,
    dirty: bool,
    start_layer: i32,
    end_layer: i32,
    bbox: Box2I,
    connected: Vec<ItemId>,
    anchors: Vec<AnchorId>,
}

fn z_layer(layer: PcbLayerId) -> i32 {
    if layer == B_CU { i32::MAX } else { layer.0 }
}

impl CnItem {
    fn new(board: &Board, parent: ItemRef, kicad_type: i32, can_change_net: bool) -> CnItem {
        CnItem {
            parent,
            zone: None,
            geometry: ItemGeometry::None,
            kicad_type,
            can_change_net,
            net: board.item_net(parent),
            valid: true,
            dirty: true,
            start_layer: 0,
            end_layer: i32::MAX,
            bbox: Box2I::default(),
            connected: Vec::with_capacity(8),
            anchors: Vec::new(),
        }
    }

    fn set_layers(&mut self, start: PcbLayerId, end: PcbLayerId) {
        self.start_layer = z_layer(start);
        self.end_layer = z_layer(end);
    }

    pub fn valid(&self) -> bool {
        self.valid
    }

    pub fn set_valid(&mut self, valid: bool) {
        self.valid = valid;
    }

    pub fn dirty(&self) -> bool {
        self.dirty
    }

    pub fn set_dirty(&mut self, dirty: bool) {
        self.dirty = dirty;
    }

    pub fn start_layer(&self) -> i32 {
        self.start_layer
    }

    pub fn end_layer(&self) -> i32 {
        self.end_layer
    }

    pub fn layer(&self) -> i32 {
        self.start_layer
    }

    pub fn board_layer(&self) -> PcbLayerId {
        if self.start_layer == i32::MAX { B_CU } else { PcbLayerId(self.start_layer) }
    }

    pub fn bbox(&self) -> Box2I {
        self.bbox
    }

    pub fn connected_items(&self) -> &[ItemId] {
        &self.connected
    }

    pub fn can_change_net(&self) -> bool {
        self.can_change_net
    }

    pub fn connect(&mut self, other: ItemId) {
        if let Err(at) = self.connected.binary_search(&other) {
            self.connected.insert(at, other);
        }
    }

    pub fn anchors(&self) -> &[AnchorId] {
        &self.anchors
    }

    pub fn net(&self) -> i32 {
        if !self.valid { -1 } else { self.net }
    }

    pub fn set_net(&mut self, net: i32) {
        self.net = net;
    }

    pub fn anchor_count(&self) -> usize {
        if !self.valid {
            return 0;
        }
        if let Some(zone) = &self.zone {
            return if zone.has_valid_outline() && zone.outline().point_count() > 0 { 1 } else { 0 };
        }
        match self.kicad_type {
            PCB_TRACE_T | PCB_ARC_T => 2,
            PCB_SHAPE_T => self.anchors.len(),
            _ => 1,
        }
    }

    pub fn get_anchor(&self, n: usize, board: &Board, anchors: &[CnAnchor]) -> V2 {
        if !self.valid {
            return V2::default();
        }
        if let Some(zone) = &self.zone {
            return if zone.has_valid_outline() { zone.outline().cpoint(0) } else { V2::default() };
        }
        match board.item(self.parent) {
            Item::Pad(pad) => pad.pos,
            Item::Track(track) => {
                if n == 0 {
                    track.start
                } else {
                    track.end
                }
            }
            Item::Via(via) => via.pos,
            Item::Shape(_) => self.anchors.get(n).map(|&a| anchors[a].pos).unwrap_or_default(),
            Item::Zone(_) => V2::default(),
        }
    }

    pub fn has_single_connection(&self, items: &[CnItem]) -> bool {
        let mut count = 0;
        for &c in &self.connected {
            if items[c].valid {
                count += 1;
            }
            if count > 1 {
                break;
            }
        }
        count == 1
    }

    pub fn remove_invalid_refs(&mut self, valid: &[bool]) {
        self.connected.retain(|&c| valid[c]);
    }
}

pub enum EffectiveShape<'a> {
    Owned(GeomShape),
    Borrowed(&'a ShapeCompound),
    Null,
}

impl EffectiveShape<'_> {
    pub fn as_ref(&self) -> Option<ShapeRef<'_>> {
        match self {
            EffectiveShape::Owned(shape) => Some(shape.as_ref()),
            EffectiveShape::Borrowed(compound) => Some(ShapeRef::Compound(compound)),
            EffectiveShape::Null => None,
        }
    }

    pub fn collide(&self, other: &EffectiveShape<'_>) -> bool {
        match (self.as_ref(), other.as_ref()) {
            (Some(a), Some(b)) => a.collide(&b, 0, None, None),
            _ => false,
        }
    }
}

impl CnItem {
    pub fn effective_shape<'a>(&'a self, board: &Board, layer: PcbLayerId, flash: bool) -> EffectiveShape<'a> {
        match board.item(self.parent) {
            Item::Pad(pad) => {
                let ItemGeometry::Pad(shapes) = &self.geometry else { unreachable!("a pad item caches its shapes") };
                match pad.effective_shape(shapes, layer, flash, board) {
                    PadEffectiveShape::Null => EffectiveShape::Null,
                    PadEffectiveShape::Hole(hole) => EffectiveShape::Owned(GeomShape::Segment(hole)),
                    PadEffectiveShape::Circle(circle) => EffectiveShape::Owned(GeomShape::Circle(circle)),
                    PadEffectiveShape::Layer(l) => EffectiveShape::Borrowed(&shapes.layers[&l]),
                }
            }
            Item::Track(track) => EffectiveShape::Owned(track.effective_shape(layer, board)),
            Item::Via(via) => EffectiveShape::Owned(GeomShape::Circle(via.effective_shape(layer, flash, board))),
            Item::Shape(_) => {
                let ItemGeometry::Shape(compound) = &self.geometry else { unreachable!("a shape item caches its shapes") };
                EffectiveShape::Borrowed(compound)
            }
            Item::Zone(_) => EffectiveShape::Null,
        }
    }
}

#[derive(Default)]
pub struct CnList {
    pub items: Vec<CnItem>,
    pub order: Vec<ItemId>,
    pub anchors: Vec<CnAnchor>,
    dirty: bool,
    has_invalid: bool,
    index: RTree<usize, i32>,
    deleted_items: usize,
    deleted_anchors: usize,
}

impl CnList {
    pub(crate) fn shrink_to_fit(&mut self) {
        for item in &mut self.items {
            item.connected.shrink_to_fit();
            item.anchors.shrink_to_fit();
        }
        self.items.shrink_to_fit();
        self.order.shrink_to_fit();
        self.anchors.shrink_to_fit();
        self.index.shrink_to_fit();
    }

    #[cfg(test)]
    pub(crate) fn heap_bytes(&self) -> usize {
        let item = |item: &CnItem| item.connected.capacity() * std::mem::size_of::<ItemId>() + item.anchors.capacity() * std::mem::size_of::<AnchorId>() + match &item.geometry { ItemGeometry::Pad(_) => std::mem::size_of::<PadShapes>(), ItemGeometry::Shape(_) => std::mem::size_of::<ShapeCompound>(), ItemGeometry::None => 0 };
        self.items.capacity() * std::mem::size_of::<CnItem>() + self.items.iter().map(item).sum::<usize>() + self.order.capacity() * std::mem::size_of::<ItemId>() + self.anchors.capacity() * std::mem::size_of::<CnAnchor>() + self.index.heap_bytes()
    }
}

impl CnCluster {
    pub(crate) fn shrink_to_fit(&mut self) {
        self.items.shrink_to_fit();
        self.net_ranks.shrink_to_fit();
    }

    #[cfg(test)]
    pub(crate) fn heap_bytes(&self) -> usize {
        std::mem::size_of::<CnCluster>() + self.items.capacity() * std::mem::size_of::<ItemId>() + self.net_ranks.capacity() * std::mem::size_of::<(i32, i32)>()
    }
}

pub struct Renumbered {
    pub items: Vec<Option<ItemId>>,
    pub anchors: Vec<Option<AnchorId>>,
}

impl CnList {
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn set_dirty(&mut self, dirty: bool) {
        self.dirty = dirty;
    }

    pub fn set_has_invalid(&mut self, invalid: bool) {
        self.has_invalid = invalid;
    }

    pub fn size(&self) -> usize {
        self.order.len()
    }

    fn add_anchor(&mut self, item: ItemId, pos: V2) -> AnchorId {
        self.anchors.push(CnAnchor::new(pos, item));
        let id = self.anchors.len() - 1;
        self.items[item].anchors.push(id);
        id
    }

    fn push_item(&mut self, item: CnItem) -> ItemId {
        self.items.push(item);
        let id = self.items.len() - 1;
        self.order.push(id);
        id
    }

    fn add_item_to_tree(&mut self, id: ItemId) {
        let bbox = self.items[id].bbox;
        self.index.insert([bbox.x(), bbox.y()], [bbox.right(), bbox.bottom()], id);
        self.items[id].dirty = true;
        self.dirty = true;
    }

    pub fn find_nearby(&self, id: ItemId, mut visit: impl FnMut(ItemId)) {
        let item = &self.items[id];
        let (bbox, start, end) = (item.bbox, item.start_layer, item.end_layer);
        self.index.search([bbox.x(), bbox.y()], [bbox.right(), bbox.bottom()], |candidate| {
            let c = &self.items[candidate];
            if c.end_layer >= start && c.start_layer <= end {
                visit(candidate);
            }
            true
        });
    }

    pub fn add_pad(&mut self, board: &Board, parent: ItemRef) -> Option<ItemId> {
        let Item::Pad(pad) = board.item(parent) else { unreachable!() };
        if !pad.is_on_copper_layer() {
            return None;
        }
        let shapes = pad.build_effective_shapes(board.design.max_error);
        self.add_pad_shapes(board, parent, shapes)
    }

    pub fn add_pad_shapes(&mut self, board: &Board, parent: ItemRef, shapes: PadShapes) -> Option<ItemId> {
        let Item::Pad(pad) = board.item(parent) else { unreachable!() };
        let mut item = CnItem::new(board, parent, PCB_PAD_T, false);
        item.bbox = shapes.bbox;
        item.geometry = ItemGeometry::Pad(Box::new(shapes));
        item.set_layers(F_CU, B_CU);
        if matches!(pad.attribute, PadAttrib::Smd | PadAttrib::Npth | PadAttrib::Conn) {
            if let Some(&first) = pad.padstack.layer_set.cu_stack().first() {
                item.set_layers(first, first);
            }
        }
        let unique: BTreeSet<V2> = pad.padstack.unique_layers().into_iter().map(|l| pad.shape_pos(l)).collect();
        let id = self.push_item(item);
        for anchor in unique {
            self.add_anchor(id, anchor);
        }
        self.add_item_to_tree(id);
        Some(id)
    }

    pub fn add_track(&mut self, board: &Board, parent: ItemRef) -> ItemId {
        let Item::Track(track) = board.item(parent) else { unreachable!() };
        let mut item = CnItem::new(board, parent, if track.is_arc() { PCB_ARC_T } else { PCB_TRACE_T }, true);
        item.bbox = track.bounding_box(board);
        item.set_layers(track.layer, track.layer);
        let id = self.push_item(item);
        self.add_anchor(id, track.start);
        self.add_anchor(id, track.end);
        self.add_item_to_tree(id);
        id
    }

    pub fn add_via(&mut self, board: &Board, parent: ItemRef) -> ItemId {
        let Item::Via(via) = board.item(parent) else { unreachable!() };
        let mut item = CnItem::new(board, parent, PCB_VIA_T, !via.is_free);
        item.bbox = via.bounding_box();
        item.set_layers(via.top_layer(), via.bottom_layer());
        let id = self.push_item(item);
        self.add_anchor(id, via.pos);
        self.add_item_to_tree(id);
        id
    }

    pub fn add_zone_layer(&mut self, board: &Board, parent: ItemRef, zone_layer: Arc<ZoneLayer>) -> ItemId {
        let id = self.add_zone_layer_slot(board, parent, zone_layer.layer);
        self.items[id].zone = Some(zone_layer);
        id
    }

    pub fn add_zone_layer_slot(&mut self, board: &Board, parent: ItemRef, layer: PcbLayerId) -> ItemId {
        let Item::Zone(zone) = board.item(parent) else { unreachable!() };
        let mut item = CnItem::new(board, parent, PCB_ZONE_T, false);
        item.bbox = zone_poly_bbox(zone);
        item.set_layers(layer, layer);
        let id = self.push_item(item);
        self.add_item_to_tree(id);
        id
    }

    pub fn add_zone_layer_anchors(&mut self, id: ItemId) {
        let points: Vec<V2> = self.items[id].zone.as_ref().map(|z| z.outline().cpoints().to_vec()).unwrap_or_default();
        for p in points {
            self.add_anchor(id, p);
        }
    }

    pub fn add_shape(&mut self, board: &Board, parent: ItemRef) -> ItemId {
        let Item::Shape(shape) = board.item(parent) else { unreachable!() };
        let max_error = board.design.max_error;
        let mut item = CnItem::new(board, parent, PCB_SHAPE_T, true);
        item.bbox = shape.base.bounding_box(max_error);
        item.geometry = ItemGeometry::Shape(Box::new(shape.effective_shape(max_error)));
        item.set_layers(shape.layer, shape.layer);
        let id = self.push_item(item);
        for p in shape.connection_points(max_error) {
            self.add_anchor(id, p);
        }
        self.add_item_to_tree(id);
        id
    }

    pub fn remove_invalid_items(&mut self) {
        if !self.has_invalid {
            return;
        }
        let items = &self.items;
        let mut garbage = Vec::new();
        self.order.retain(|&id| {
            let valid = items[id].valid;
            if !valid {
                garbage.push(id);
            }
            valid
        });
        for id in garbage {
            let bbox = self.items[id].bbox;
            self.index.remove([bbox.x(), bbox.y()], [bbox.right(), bbox.bottom()], id);
            self.delete(id);
        }
        self.has_invalid = false;
    }

    fn delete(&mut self, id: ItemId) {
        let item = &mut self.items[id];
        item.zone = None;
        item.geometry = ItemGeometry::None;
        item.connected = Vec::new();
        let anchors = std::mem::take(&mut item.anchors);
        self.deleted_anchors += anchors.len();
        for anchor in anchors {
            self.anchors[anchor].item = None;
        }
        self.deleted_items += 1;
    }

    pub fn renumber_when_mostly_deleted(&mut self) -> Option<Renumbered> {
        if self.deleted_items * 2 <= self.items.len() && self.deleted_anchors * 2 <= self.anchors.len() {
            return None;
        }
        Some(self.renumber_in(self.order.clone()))
    }

    pub fn renumber_in(&mut self, order: Vec<ItemId>) -> Renumbered {
        let mut item_to = vec![None; self.items.len()];
        for (new, &old) in order.iter().enumerate() {
            item_to[old] = Some(new);
        }
        let mut slots: Vec<Option<CnItem>> = std::mem::take(&mut self.items).into_iter().map(Some).collect();
        let mut items: Vec<CnItem> = order.iter().map(|&old| slots[old].take().expect("an item is in the order once")).collect();
        let mut anchor_to = vec![None; self.anchors.len()];
        let mut anchors = Vec::with_capacity(self.anchors.len() - self.deleted_anchors);
        for (old, mut anchor) in std::mem::take(&mut self.anchors).into_iter().enumerate() {
            if let Some(item) = anchor.item.and_then(|item| item_to[item]) {
                anchor.item = Some(item);
                anchor_to[old] = Some(anchors.len());
                anchors.push(anchor);
            }
        }
        for item in &mut items {
            item.connected = item.connected.iter().filter_map(|&id| item_to[id]).collect();
            item.connected.sort_unstable();
            item.anchors = item.anchors.iter().filter_map(|&id| anchor_to[id]).collect();
        }
        self.items = items;
        self.anchors = anchors;
        self.order = (0..order.len()).collect();
        self.index = self.index.compacted(|id| item_to[id].expect("the index holds only items in order"));
        self.deleted_items = 0;
        self.deleted_anchors = 0;
        Renumbered { items: item_to, anchors: anchor_to }
    }

    pub fn clear_dirty_flags(&mut self) {
        for &id in &self.order {
            self.items[id].dirty = false;
        }
        self.dirty = false;
    }

    pub fn valid_flags(&self) -> Vec<bool> {
        self.items.iter().map(|i| i.valid).collect()
    }
}

fn zone_poly_bbox(zone: &crate::pcb::zone::Zone) -> Box2I {
    let mut bbox = Box2I::default();
    if let Some(main) = zone.outline.first() {
        bbox.compute(&main.points);
    }
    bbox
}

pub fn zone_bbox(zone: &crate::pcb::zone::Zone) -> Box2I {
    let mut bbox = Box2I::default();
    for p in zone.outline.iter().flat_map(|c| c.points.iter()) {
        bbox.merge_point(*p);
    }
    bbox
}

#[derive(Debug, Clone)]
pub struct CnCluster {
    pub serial: u64,
    conflicting: bool,
    origin_net: i32,
    origin_pad: Option<ItemId>,
    items: Vec<ItemId>,
    net_ranks: Vec<(i32, i32)>,
}

impl CnCluster {
    pub fn new(serial: u64) -> CnCluster {
        CnCluster {
            serial,
            conflicting: false,
            origin_net: -1,
            origin_pad: None,
            items: Vec::new(),
            net_ranks: Vec::new(),
        }
    }

    pub fn has_valid_net(&self) -> bool {
        self.origin_net > 0
    }

    pub fn origin_net(&self) -> i32 {
        self.origin_net
    }

    pub fn size(&self) -> usize {
        self.items.len()
    }

    pub fn is_orphaned(&self) -> bool {
        self.origin_pad.is_none()
    }

    pub fn is_conflicting(&self) -> bool {
        self.conflicting
    }

    pub fn renumber(&mut self, items: &[Option<ItemId>]) {
        self.items = self.items.iter().filter_map(|&id| items[id]).collect();
        self.origin_pad = self.origin_pad.and_then(|id| items[id]);
    }

    pub fn items(&self) -> &[ItemId] {
        &self.items
    }

    pub fn contains_parent(&self, items: &[CnItem], parent: ItemRef) -> bool {
        self.items.iter().any(|&i| items[i].valid && items[i].parent == parent)
    }

    fn rank(&mut self, net: i32) -> &mut i32 {
        let at = match self.net_ranks.iter().position(|(n, _)| *n == net) {
            Some(at) => at,
            None => {
                self.net_ranks.push((net, 0));
                self.net_ranks.len() - 1
            }
        };
        &mut self.net_ranks[at].1
    }

    pub fn add(&mut self, id: ItemId, net_code: i32, items: &[CnItem], board: &Board) {
        self.items.push(id);
        let item = &items[id];
        if net_code <= 0 {
            return;
        }
        if self.origin_net <= 0 {
            self.origin_net = net_code;
            *self.rank(net_code) = 0;
        }
        if item.kicad_type != PCB_PAD_T {
            return;
        }
        if let Item::Pad(pad) = board.item(item.parent) {
            if pad.is_free_pad(board.net_name(net_code)) {
                return;
            }
            let rank = {
                let r = self.rank(net_code);
                *r += 1;
                *r
            };
            let origin_rank = *self.rank(self.origin_net);
            if self.origin_pad.is_none() || rank > origin_rank {
                self.origin_pad = Some(id);
                self.origin_net = net_code;
            }
            if self.origin_pad.is_some() && net_code != self.origin_net {
                self.conflicting = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::shape_poly_set::{Tri, TriangulatedPolygon};
    use crate::pcb::layer::F_CU;

    #[test]
    fn a_flat_triangle_id_finds_its_triangle_across_polygons_with_empty_and_foreign_ones() {
        let polygon = |source: i32, triangles: i32, x: i32| {
            let vertices = (0..triangles).flat_map(|t| [V2::new(x + t * 100, 0), V2::new(x + t * 100 + 50, 0), V2::new(x + t * 100, 50)]).collect();
            let tris = (0..triangles).map(|t| Tri { a: t * 3, b: t * 3 + 1, c: t * 3 + 2 }).collect();
            TriangulatedPolygon::from_parts(source, tris, vertices)
        };
        let mut fill = ShapePolySet::default();
        fill.new_outline();
        for p in [V2::new(0, 0), V2::new(9000, 0), V2::new(0, 9000)] {
            fill.append(p, -1, -1);
        }
        fill.install_triangulation(vec![polygon(0, 0, 0), polygon(0, 2, 1000), polygon(1, 3, 2000), polygon(0, 0, 0), polygon(0, 40, 3000), polygon(0, 0, 0)]);
        let layer = ZoneLayer::new(&Arc::new(fill), F_CU, 0, false);
        let xs: Vec<i32> = (0..42).map(|id| layer.tri_box(id)[0]).collect();
        assert_eq!(xs, (0..2).map(|t| 1000 + t * 100).chain((0..40).map(|t| 3000 + t * 100)).collect::<Vec<_>>());
        assert!(xs.iter().all(|&x| layer.contains_point(V2::new(x + 10, 10))));
        assert!(!layer.contains_point(V2::new(2010, 10)));
    }
}
