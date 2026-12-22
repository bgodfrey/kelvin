// Port of Backplane KiCad bp.17.3 pcbnew/router/pns_sketch_router.cpp (SKETCH_FIELD).

use std::collections::BTreeSet;

use rustc_hash::FxHashMap;

use crate::geom::box2::Box2I;
use crate::geom::seg::Seg;
use crate::geom::shape::ShapeRef;
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::V2;
use crate::router::pns_item::{collision_candidate, collision_clearance, ItemId, ItemRef, NetHandle, HOLE_T, SOLID_T, VIA_T};
use crate::router::pns_node::{CollisionSearchOptions, Constraint, ConstraintType, NodeId, RuleResolver, World};
use crate::router::pns_segment::Segment;
use crate::router::pns_via::Via;

const TILE_SHIFT: i32 = 20;
const TILE_SIZE: i32 = 1 << TILE_SHIFT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    Free = 1,
    Blocked = 2,
    Soft = 3,
}

type Tile = (i32, i32, i32);
type Clearances = FxHashMap<(ItemId, i32), i32>;

struct Neighbour {
    item: ItemId,
    layer: i32,
    reach: Box2I,
    distance: i32,
    head_radius: i32,
    castellation: bool,
    net_tie: bool,
}

#[derive(Clone, Copy)]
pub(super) struct ViaQuestion<'a> {
    pub kind: usize,
    pub proto: &'a Via,
    pub hole_to_hole: i32,
    pub in_own_pad: bool,
}

pub(super) struct SketchField {
    net: NetHandle,
    width: i32,
    tiles: FxHashMap<Tile, Vec<Neighbour>>,
    via_tiles: FxHashMap<Tile, Vec<Neighbour>>,
    root_clearance: Clearances,
    branch_clearance: Clearances,
    root_via_clearance: Clearances,
    branch_via_clearance: Clearances,
    via_reach: i32,
    places: Vec<i32>,
}

fn tile_box(tx: i32, ty: i32) -> Box2I {
    Box2I::from_size(V2::new(tx * TILE_SIZE, ty * TILE_SIZE), V2::new(TILE_SIZE - 1, TILE_SIZE - 1))
}

fn tile_points(tile: &Box2I) -> [V2; 5] {
    [tile.centre(), tile.origin(), tile.end(), V2::new(tile.right(), tile.top()), V2::new(tile.left(), tile.bottom())]
}

fn tile_range(area: &Box2I) -> [i32; 4] {
    [area.left() >> TILE_SHIFT, area.top() >> TILE_SHIFT, area.right() >> TILE_SHIFT, area.bottom() >> TILE_SHIFT]
}

fn within(tile: &Tile, range: &[i32; 4]) -> bool {
    tile.1 >= range[0] && tile.1 <= range[2] && tile.2 >= range[1] && tile.2 <= range[3]
}

fn resolver<'r>(world: &World<'r>) -> &'r dyn RuleResolver {
    world.get_rule_resolver().expect("the sketch router needs a rule resolver")
}

pub(super) fn track(net: NetHandle, width: i32, a: V2, b: V2, layer: i32) -> Segment {
    let mut segment = Segment::new(Seg::new(a, b), net);
    segment.set_width(width);
    segment.base.set_layer(layer);
    segment
}

pub(super) fn own_copper_options(in_own_pad: bool) -> CollisionSearchOptions<'static> {
    CollisionSearchOptions {
        different_nets_only: false,
        override_clearance: 0,
        override_positive_only: true,
        limit_count: 1,
        kind_mask: if in_own_pad { VIA_T } else { SOLID_T | VIA_T },
        ..CollisionSearchOptions::default()
    }
}

pub(super) fn hole_options(hole_to_hole: i32) -> CollisionSearchOptions<'static> {
    CollisionSearchOptions {
        different_nets_only: false,
        override_clearance: hole_to_hole,
        override_positive_only: true,
        limit_count: 1,
        kind_mask: HOLE_T,
        use_clearance_epsilon: false,
        ..CollisionSearchOptions::default()
    }
}

fn neighbour(world: &World<'_>, item: ItemRef<'_>, layer: i32, reach: Box2I, clearance: i32, head_radius: i32) -> Option<Neighbour> {
    let rules = resolver(world);
    Some(Neighbour {
        item: item.id?,
        layer,
        reach,
        distance: clearance - 1,
        head_radius,
        castellation: item.base().parent.is_some_and(|parent| parent.layer == crate::settings::layer_ids::EDGE_CUTS) || rules.is_non_plated_slot(item),
        net_tie: rules.is_in_net_tie(item),
    })
}

struct ViaTile<'a> {
    node: NodeId,
    layer: i32,
    area: Box2I,
    place: Option<i32>,
    out: &'a mut Vec<Neighbour>,
}

impl SketchField {
    pub fn new(net: NetHandle, width: i32) -> SketchField {
        SketchField {
            net,
            width,
            tiles: FxHashMap::default(),
            via_tiles: FxHashMap::default(),
            root_clearance: FxHashMap::default(),
            branch_clearance: FxHashMap::default(),
            root_via_clearance: FxHashMap::default(),
            branch_via_clearance: FxHashMap::default(),
            via_reach: 0,
            places: Vec::new(),
        }
    }

    pub fn node_changed(&mut self) {
        self.branch_clearance.clear();
        self.branch_via_clearance.clear();
    }

    pub fn changed(&mut self, max_clearance: i32, area: &Box2I, layers: (i32, i32)) {
        self.node_changed();
        if !self.via_tiles.is_empty() {
            let range = tile_range(&area.inflated_by(max_clearance + self.via_reach));
            self.via_tiles.retain(|tile, _| !within(tile, &range));
        }
        if !self.tiles.is_empty() {
            let range = tile_range(&area.inflated_by(max_clearance + self.width));
            self.tiles.retain(|tile, _| !(tile.0 >= layers.0 && tile.0 <= layers.1 && within(tile, &range)));
        }
    }

    fn hit(
        &self,
        world: &World<'_>,
        node: NodeId,
        candidate: &Neighbour,
        head: ShapeRef<'_>,
        excluded: impl FnOnce(V2, ItemRef<'_>) -> bool,
        soft: Option<&BTreeSet<ItemId>>,
    ) -> State {
        let item = world.item(candidate.item);
        let Some(shape) = item.shape(candidate.layer) else { return State::Free };
        if !candidate.castellation && !candidate.net_tie {
            if !head.collide(&shape, candidate.distance, None, None) {
                return State::Free;
            }
            return if soft.is_some_and(|soft| soft.contains(&candidate.item)) { State::Soft } else { State::Blocked };
        }
        let (mut actual, mut pos) = (0, V2::ZERO);
        if !head.collide(&shape, candidate.distance, Some(&mut actual), Some(&mut pos))
            || (candidate.castellation && world.query_edge_exclusions(node, pos))
            || (candidate.net_tie && excluded(pos, item))
        {
            return State::Free;
        }
        State::Blocked
    }

    pub fn via_state(
        &mut self,
        world: &World<'_>,
        node: NodeId,
        question: &ViaQuestion<'_>,
        pos: V2,
        soft: Option<&BTreeSet<ItemId>>,
        hits: &mut Vec<ItemId>,
    ) -> Option<State> {
        let key = (question.kind as i32, pos.x >> TILE_SHIFT, pos.y >> TILE_SHIFT);
        if !self.via_tiles.contains_key(&key) {
            let tile = self.build_via_tile(world, node, question, key)?;
            self.via_tiles.insert(key, tile);
        }

        let mut state = State::Free;
        for candidate in &self.via_tiles[&key] {
            if !candidate.reach.contains(pos) {
                continue;
            }
            let circle = ShapeCircle::new(pos, candidate.head_radius);
            let excluded = |at: V2, item: ItemRef<'_>| {
                let mut via = question.proto.clone();
                via.set_pos(pos);
                resolver(world).is_net_tie_exclusion(ItemRef::from(&via), at, item)
            };
            match self.hit(world, node, candidate, ShapeRef::Circle(&circle), excluded, soft) {
                State::Free => {}
                State::Blocked => return Some(State::Blocked),
                State::Soft => {
                    state = State::Soft;
                    hits.push(candidate.item);
                }
            }
        }
        Some(state)
    }

    pub fn segment_state(
        &mut self,
        world: &World<'_>,
        node: NodeId,
        ends: (V2, V2),
        layer: i32,
        soft: Option<&BTreeSet<ItemId>>,
        hits: &mut Vec<ItemId>,
    ) -> State {
        let (a, b) = ends;
        let mut head_box = Box2I::from_size(a, V2::ZERO);
        head_box.merge_point(b);
        let x = (a.x.min(b.x) >> TILE_SHIFT)..=(a.x.max(b.x) >> TILE_SHIFT);
        let y = (a.y.min(b.y) >> TILE_SHIFT)..=(a.y.max(b.y) >> TILE_SHIFT);

        if (x.end() - x.start() + 1) * (y.end() - y.start() + 1) > 9 {
            let segment = track(self.net, self.width, a, b, layer);
            let blocked = world.check_colliding(node, ItemRef::from(&segment), -1).is_some();
            return if blocked { State::Blocked } else { State::Free };
        }

        let head = ShapeSegment::new(a, b, self.width);
        let mut state = State::Free;
        for ty in y {
            for tx in x.clone() {
                let key = (layer, tx, ty);
                if !self.tiles.contains_key(&key) {
                    let tile = self.build_tile(world, node, key);
                    self.tiles.insert(key, tile);
                }
                for candidate in &self.tiles[&key] {
                    if !candidate.reach.intersects(&head_box) {
                        continue;
                    }
                    let excluded = |at: V2, item: ItemRef<'_>| {
                        let segment = track(self.net, self.width, a, b, layer);
                        resolver(world).is_net_tie_exclusion(ItemRef::from(&segment), at, item)
                    };
                    match self.hit(world, node, candidate, ShapeRef::Segment(&head), excluded, soft) {
                        State::Free => {}
                        State::Blocked => return State::Blocked,
                        State::Soft => {
                            state = State::Soft;
                            hits.push(candidate.item);
                        }
                    }
                }
            }
        }
        state
    }

    fn collect(
        &mut self,
        world: &World<'_>,
        item: ItemRef<'_>,
        head: ItemRef<'_>,
        options: &CollisionSearchOptions<'_>,
        question: i32,
        tile: &mut ViaTile<'_>,
        depth: i32,
    ) {
        if depth > 3 || !collision_candidate(&item, &head) {
            return;
        }
        let physical = resolver(world).has_user_defined_physical_constraint();

        if let Some(hole) = head.hole().filter(|hole| head.has_hole() && collision_candidate(&item, hole)) {
            if item.kind() == HOLE_T || item.net() != hole.net() || physical {
                self.collect(world, item, hole, options, question, tile, depth + 1);
            }
        }
        if let Some(hole) = item.hole().filter(|hole| item.has_hole() && collision_candidate(hole, &head)) {
            self.collect(world, hole, head, options, question, tile, depth + 1);
        }

        if !item.layers().overlaps(&head.layers()) {
            return;
        }
        let (Some(shape), Some(ShapeRef::Circle(circle)), Some(id)) = (item.shape(tile.layer), head.shape(tile.layer), item.id) else {
            return;
        };

        let branch = world.belongs_to(id, tile.node) && !world.is_root(tile.node);
        let cache = if branch { &mut self.branch_via_clearance } else { &mut self.root_via_clearance };
        let resolve = || collision_clearance(item, head, world, options);
        let clearance = match tile.place {
            Some(place) => {
                let asked = (question * 2 + i32::from(head.kind() == HOLE_T)) * 64 + place;
                *cache.entry((id, asked)).or_insert_with(resolve)
            }
            None => resolve(),
        };
        if clearance < 0 {
            return;
        }

        let radius = circle.radius();
        let reach = shape.bbox(0).inflated_by(clearance + radius + 1);
        if reach.intersects(&tile.area) {
            tile.out.extend(neighbour(world, item, tile.layer, reach, clearance, radius));
        }
    }

    fn build_via_tile(&mut self, world: &World<'_>, node: NodeId, question: &ViaQuestion<'_>, key: Tile) -> Option<Vec<Neighbour>> {
        let area = tile_box(key.1, key.2);
        let mut via = question.proto.clone();
        via.set_pos(area.centre());
        let head = ItemRef::from(&via);
        let layers = head.layers();

        let mut radius = 0;
        for layer in layers.start()..=layers.end() {
            let Some(ShapeRef::Circle(circle)) = head.shape(layer) else { return None };
            radius = radius.max(circle.radius());
        }
        let hole = head.hole();
        if hole.is_some_and(|hole| !matches!(hole.shape(-1), Some(ShapeRef::Circle(_)))) {
            return None;
        }
        self.via_reach = self.via_reach.max(radius + 1);

        let any = CollisionSearchOptions { limit_count: 1, ..CollisionSearchOptions::default() };
        let own = own_copper_options(question.in_own_pad);
        let holes = hole_options(question.hole_to_hole);
        let asked = question.kind as i32 * 4;
        let place = self.place(world, layers.start(), &area);
        let max_clearance = world.max_clearance(node);

        let mut out = Vec::new();
        for layer in layers.start()..=layers.end() {
            let mut tile = ViaTile { node, layer, area, place, out: &mut out };
            for id in world.items_nearby(node, layer, &area, max_clearance + radius + 1) {
                let item = world.item(id);
                self.collect(world, item, head, &any, asked, &mut tile, 0);
                if item.of_kind(own.kind_mask) && item.net() == self.net {
                    self.collect(world, item, head, &own, asked + 1, &mut tile, 0);
                }
                if let Some(hole) = hole.filter(|hole| hole.layers().overlaps_layer(layer)) {
                    if question.hole_to_hole > 0 && item.of_kind(HOLE_T) {
                        self.collect(world, item, hole, &holes, asked + 2, &mut tile, 0);
                    }
                }
            }
        }
        Some(out)
    }

    fn place(&mut self, world: &World<'_>, layer: i32, area: &Box2I) -> Option<i32> {
        let mut value = None;
        for point in tile_points(area) {
            let probe = track(self.net, self.width, point, point, layer);
            let mut constraint = Constraint::default();
            let found = resolver(world).query_constraint(ConstraintType::Clearance, Some(ItemRef::from(&probe)), None, layer, &mut constraint);
            let here = if found { constraint.value.min() } else { 0 };
            if *value.get_or_insert(here) != here {
                return None;
            }
        }
        let value = value?;
        let index = self.places.iter().position(|place| *place == value).unwrap_or_else(|| {
            self.places.push(value);
            self.places.len() - 1
        });
        Some(index as i32)
    }

    fn clearance(&mut self, world: &World<'_>, node: NodeId, id: ItemId, layer: i32, place: Option<i32>, area: &Box2I) -> i32 {
        let item = world.item(id);
        let options = CollisionSearchOptions { limit_count: 1, ..CollisionSearchOptions::default() };
        let ask = |at: V2| {
            let probe = track(self.net, self.width, at, at, layer);
            collision_clearance(item, ItemRef::from(&probe), world, &options)
        };
        let Some(place) = place else {
            return tile_points(area).into_iter().map(ask).fold(-1, i32::max);
        };
        let branch = world.belongs_to(id, node) && !world.is_root(node);
        let cache = if branch { &mut self.branch_clearance } else { &mut self.root_clearance };
        *cache.entry((id, layer * 64 + place)).or_insert_with(|| ask(area.centre()))
    }

    fn build_tile(&mut self, world: &World<'_>, node: NodeId, key: Tile) -> Vec<Neighbour> {
        let layer = key.0;
        let area = tile_box(key.1, key.2);
        let middle = area.centre();
        let proto = track(self.net, self.width, middle, middle, layer);
        let place = self.place(world, layer, &area);

        let mut out = Vec::new();
        for id in world.items_nearby(node, layer, &area, world.max_clearance(node) + self.width / 2 + 1) {
            let item = world.item(id);
            if !collision_candidate(&item, &ItemRef::from(&proto)) || !item.layers().overlaps_layer(layer) {
                continue;
            }
            let clearance = self.clearance(world, node, id, layer, place, &area);
            let Some(shape) = item.shape(layer).filter(|_| clearance >= 0) else { continue };
            let reach = shape.bbox(0).inflated_by(clearance + self.width / 2 + 1);
            if reach.intersects(&area) {
                out.extend(neighbour(world, item, layer, reach, clearance, 0));
            }
        }
        out
    }
}
