// Port of KiCad 10.0.8 pcbnew/router/pns_item.h and pns_item.cpp.

use std::collections::BTreeSet;

use crate::geom::shape::ShapeRef;
use crate::geom::shape_index::box_gap;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::settings::layer_ids::EDGE_CUTS;

use super::pns_arc::Arc;
use super::pns_hole::Hole;
use super::pns_layerset::PnsLayerRange;
use super::pns_line::Line;
use super::pns_node::{CollisionSearchContext, CollisionSearchOptions, NodeId, Obstacle, World};
use super::pns_router::RouterIface;
use super::pns_segment::Segment;
use super::pns_solid::Solid;
use super::pns_via::Via;

pub const INVALID_T: i32 = 0;
pub const SOLID_T: i32 = 1;
pub const LINE_T: i32 = 2;
pub const JOINT_T: i32 = 4;
pub const SEGMENT_T: i32 = 8;
pub const ARC_T: i32 = 16;
pub const VIA_T: i32 = 32;
pub const DIFF_PAIR_T: i32 = 64;
pub const HOLE_T: i32 = 128;
pub const ANY_T: i32 = 0xffff;
pub const LINKED_ITEM_MASK_T: i32 = SOLID_T | SEGMENT_T | ARC_T | VIA_T | HOLE_T;

pub const MK_HEAD: i32 = 1 << 0;
pub const MK_VIOLATION: i32 = 1 << 3;
pub const MK_LOCKED: i32 = 1 << 4;
pub const MK_DP_COUPLED: i32 = 1 << 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NetHandle(pub usize);

impl NetHandle {
    pub const NULL: NetHandle = NetHandle(0);

    pub fn is_null(self) -> bool {
        self.0 == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoardItemKind {
    Pad { npth: bool },
    Zone { keepout: bool },
    Text,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoardItemRef {
    pub uuid: Kiid,
    pub kind: BoardItemKind,
    pub layer: i32,
    pub net: Option<NetHandle>,
    pub has_solder_mask: bool,
    pub local_solder_mask_margin: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemId(pub u32);

#[derive(Clone, Debug)]
pub struct ItemBase {
    pub parent: Option<BoardItemRef>,
    pub source_item: Option<BoardItemRef>,
    pub layers: PnsLayerRange,
    pub movable: bool,
    pub net: NetHandle,
    pub marker: i32,
    pub rank: i32,
    pub routable: bool,
    pub is_virtual: bool,
    pub is_free_pad: bool,
    pub is_compound_shape_primitive: bool,
}

impl Default for ItemBase {
    fn default() -> ItemBase {
        ItemBase {
            parent: None,
            source_item: None,
            layers: PnsLayerRange::default(),
            movable: true,
            net: NetHandle::NULL,
            marker: 0,
            rank: -1,
            routable: true,
            is_virtual: false,
            is_free_pad: false,
            is_compound_shape_primitive: false,
        }
    }
}

impl ItemBase {
    pub fn set_parent(&mut self, parent: Option<BoardItemRef>) {
        self.parent = parent;
        if parent.is_some() {
            self.source_item = parent;
        }
    }

    pub fn set_layer(&mut self, layer: i32) {
        self.layers = PnsLayerRange::new(layer, layer);
    }

    pub fn mark(&mut self, marker: i32) {
        self.marker = marker;
    }

    pub fn unmark(&mut self, marker: i32) {
        self.marker &= !marker;
    }
}

#[derive(Clone, Debug)]
pub enum Item {
    Solid(Solid),
    Segment(Segment),
    Arc(Arc),
    Via(Via),
    Line(Line),
}

impl Item {
    pub fn as_ref(&self) -> ItemRef<'_> {
        self.as_stored(None)
    }

    pub fn as_stored(&self, id: Option<ItemId>) -> ItemRef<'_> {
        let view = match self {
            Item::Solid(s) => ItemView::Solid(s),
            Item::Segment(s) => ItemView::Segment(s),
            Item::Arc(a) => ItemView::Arc(a),
            Item::Via(v) => ItemView::Via(v),
            Item::Line(l) => ItemView::Line(l),
        };
        ItemRef { id, view }
    }

    pub fn base(&self) -> &ItemBase {
        match self {
            Item::Solid(s) => &s.base,
            Item::Segment(s) => &s.base,
            Item::Arc(a) => &a.base,
            Item::Via(v) => &v.base,
            Item::Line(l) => &l.base,
        }
    }

    pub fn base_mut(&mut self) -> &mut ItemBase {
        match self {
            Item::Solid(s) => &mut s.base,
            Item::Segment(s) => &mut s.base,
            Item::Arc(a) => &mut a.base,
            Item::Via(v) => &mut v.base,
            Item::Line(l) => &mut l.base,
        }
    }

    pub fn kind(&self) -> i32 {
        self.as_ref().kind()
    }

    pub fn clone_item(&self) -> Item {
        match self {
            Item::Solid(s) => Item::Solid(s.clone()),
            Item::Segment(s) => Item::Segment(s.clone()),
            Item::Arc(a) => Item::Arc(a.clone_item()),
            Item::Via(v) => Item::Via(v.clone_item()),
            Item::Line(l) => Item::Line(l.clone()),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum PadVia<'a> {
    Solid(&'a Solid),
    Via(&'a Via),
}

#[derive(Clone, Copy, Debug)]
pub enum ItemView<'a> {
    Solid(&'a Solid),
    Segment(&'a Segment),
    Arc(&'a Arc),
    Via(&'a Via),
    Hole(&'a Hole, Option<PadVia<'a>>),
    Line(&'a Line),
}

#[derive(Clone, Copy, Debug)]
pub struct ItemRef<'a> {
    pub id: Option<ItemId>,
    pub view: ItemView<'a>,
}

impl<'a> From<&'a Solid> for ItemRef<'a> {
    fn from(s: &'a Solid) -> ItemRef<'a> {
        ItemRef { id: None, view: ItemView::Solid(s) }
    }
}

impl<'a> From<&'a Segment> for ItemRef<'a> {
    fn from(s: &'a Segment) -> ItemRef<'a> {
        ItemRef { id: None, view: ItemView::Segment(s) }
    }
}

impl<'a> From<&'a Arc> for ItemRef<'a> {
    fn from(a: &'a Arc) -> ItemRef<'a> {
        ItemRef { id: None, view: ItemView::Arc(a) }
    }
}

impl<'a> From<&'a Via> for ItemRef<'a> {
    fn from(v: &'a Via) -> ItemRef<'a> {
        ItemRef { id: None, view: ItemView::Via(v) }
    }
}

impl<'a> From<&'a Line> for ItemRef<'a> {
    fn from(l: &'a Line) -> ItemRef<'a> {
        ItemRef { id: None, view: ItemView::Line(l) }
    }
}

impl<'a> From<&'a Item> for ItemRef<'a> {
    fn from(i: &'a Item) -> ItemRef<'a> {
        i.as_ref()
    }
}

impl<'a> ItemRef<'a> {
    pub fn kind(&self) -> i32 {
        match self.view {
            ItemView::Solid(_) => SOLID_T,
            ItemView::Segment(_) => SEGMENT_T,
            ItemView::Arc(_) => ARC_T,
            ItemView::Via(_) => VIA_T,
            ItemView::Hole(..) => HOLE_T,
            ItemView::Line(_) => LINE_T,
        }
    }

    pub fn of_kind(&self, kind_mask: i32) -> bool {
        kind_mask & self.kind() != 0
    }

    pub fn kind_str(&self) -> &'static str {
        kind_str(self.kind())
    }

    pub fn base(&self) -> &'a ItemBase {
        match self.view {
            ItemView::Solid(s) => &s.base,
            ItemView::Segment(s) => &s.base,
            ItemView::Arc(a) => &a.base,
            ItemView::Via(v) => &v.base,
            ItemView::Hole(h, _) => &h.base,
            ItemView::Line(l) => &l.base,
        }
    }

    pub fn same(&self, other: &ItemRef<'_>) -> bool {
        match (self.id, other.id) {
            (Some(a), Some(b)) => a == b,
            _ => std::ptr::eq(self.data_ptr(), other.data_ptr()),
        }
    }

    fn data_ptr(&self) -> *const () {
        match self.view {
            ItemView::Solid(s) => s as *const Solid as *const (),
            ItemView::Segment(s) => s as *const Segment as *const (),
            ItemView::Arc(a) => a as *const Arc as *const (),
            ItemView::Via(v) => v as *const Via as *const (),
            ItemView::Hole(h, _) => h as *const Hole as *const (),
            ItemView::Line(l) => l as *const Line as *const (),
        }
    }

    pub fn parent(&self) -> Option<BoardItemRef> {
        self.base().parent
    }

    pub fn board_item(&self) -> Option<BoardItemRef> {
        if let ItemView::Hole(h, parent) = self.view {
            if h.base.parent.is_some() {
                return h.base.parent;
            }
            return parent.and_then(|p| p.as_item_ref(None).base().parent);
        }
        self.base().parent
    }

    pub fn net(&self) -> NetHandle {
        if let ItemView::Hole(_, Some(parent)) = self.view {
            return parent.as_item_ref(None).net();
        }
        self.base().net
    }

    pub fn layers(&self) -> PnsLayerRange {
        self.base().layers
    }

    pub fn layer(&self) -> i32 {
        self.layers().start()
    }

    pub fn layers_overlap(&self, other: &ItemRef<'_>) -> bool {
        self.layers().overlaps(&other.layers())
    }

    pub fn marker(&self) -> i32 {
        self.base().marker
    }

    pub fn is_virtual(&self) -> bool {
        self.base().is_virtual
    }

    pub fn is_routable(&self) -> bool {
        self.base().routable
    }

    pub fn is_compound_shape_primitive(&self) -> bool {
        self.base().is_compound_shape_primitive
    }

    pub fn is_free_pad(&self) -> bool {
        self.base().is_free_pad || self.parent_pad_via().is_some_and(|p| p.base().is_free_pad)
    }

    pub fn shape(&self, layer: i32) -> Option<ShapeRef<'a>> {
        match self.view {
            ItemView::Solid(s) => s.shape.as_ref().map(|sh| sh.as_ref()),
            ItemView::Segment(s) => Some(ShapeRef::Segment(&s.seg)),
            ItemView::Arc(a) => Some(ShapeRef::Arc(&a.arc)),
            ItemView::Via(v) => v.shape(layer),
            ItemView::Hole(h, _) => Some(h.shape.as_ref()),
            ItemView::Line(l) => Some(ShapeRef::LineChain(&l.line)),
        }
    }

    pub fn unique_shape_layers(&self) -> Vec<i32> {
        match self.view {
            ItemView::Via(v) => v.unique_shape_layers(),
            _ => vec![-1],
        }
    }

    pub fn has_unique_shape_layers(&self) -> bool {
        matches!(self.view, ItemView::Via(_))
    }

    pub fn relevant_shape_layers(&self, other: &ItemRef<'_>) -> BTreeSet<i32> {
        let my_layers = self.unique_shape_layers();
        let other_layers = other.unique_shape_layers();
        if !self.has_unique_shape_layers() && !other.has_unique_shape_layers() {
            return BTreeSet::from([-1]);
        }
        my_layers.into_iter().chain(other_layers).collect()
    }

    pub fn hull(&self, clearance: i32, walkaround_thickness: i32, layer: i32, iface: Option<&dyn RouterIface>) -> ShapeLineChain {
        match self.view {
            ItemView::Solid(s) => s.hull(clearance, walkaround_thickness),
            ItemView::Segment(s) => s.hull(clearance, walkaround_thickness),
            ItemView::Arc(a) => a.hull(clearance, walkaround_thickness),
            ItemView::Via(v) => v.hull(clearance, walkaround_thickness, layer, iface),
            ItemView::Hole(h, _) => h.hull(clearance, walkaround_thickness),
            ItemView::Line(_) => ShapeLineChain::new(),
        }
    }

    pub fn anchor(&self, n: i32) -> V2 {
        match self.view {
            ItemView::Solid(s) => s.anchor(n),
            ItemView::Segment(s) => s.anchor(n),
            ItemView::Arc(a) => a.anchor(n),
            ItemView::Via(v) => v.pos,
            ItemView::Hole(..) => V2::ZERO,
            ItemView::Line(l) => l.anchor(n),
        }
    }

    pub fn anchor_count(&self) -> i32 {
        match self.view {
            ItemView::Solid(s) => s.anchor_count(),
            ItemView::Segment(_) | ItemView::Arc(_) => 2,
            ItemView::Via(_) => 1,
            ItemView::Hole(..) => 0,
            ItemView::Line(l) => l.anchor_count(),
        }
    }

    pub fn width(&self) -> i32 {
        match self.view {
            ItemView::Segment(s) => s.width(),
            ItemView::Arc(a) => a.width(),
            ItemView::Line(l) => l.width(),
            _ => 0,
        }
    }

    pub fn uid(&self) -> u64 {
        match self.view {
            ItemView::Segment(s) => s.uid,
            ItemView::Arc(a) => a.uid,
            ItemView::Via(v) => v.uid,
            _ => 0,
        }
    }

    pub fn has_hole(&self) -> bool {
        match self.view {
            ItemView::Solid(s) => s.hole.is_some(),
            ItemView::Via(v) => v.has_hole(),
            _ => false,
        }
    }

    pub fn hole(&self) -> Option<ItemRef<'a>> {
        let (hole, parent) = match self.view {
            ItemView::Solid(s) => (s.hole.as_deref()?, PadVia::Solid(s)),
            ItemView::Via(v) => (&v.hole, PadVia::Via(v)),
            _ => return None,
        };
        let id = if self.has_hole() { self.id.map(|id| ItemId(id.0 + 1)) } else { None };
        Some(ItemRef { id, view: ItemView::Hole(hole, Some(parent)) })
    }

    pub fn parent_pad_via(&self) -> Option<ItemRef<'a>> {
        let ItemView::Hole(_, Some(parent)) = self.view else { return None };
        Some(parent.as_item_ref(self.id.map(|id| ItemId(id.0 - 1))))
    }

    pub fn as_via(&self) -> Option<&'a Via> {
        if let ItemView::Via(v) = self.view { Some(v) } else { None }
    }

    pub fn as_segment(&self) -> Option<&'a Segment> {
        if let ItemView::Segment(s) = self.view { Some(s) } else { None }
    }

    pub fn as_arc(&self) -> Option<&'a Arc> {
        if let ItemView::Arc(a) = self.view { Some(a) } else { None }
    }

    pub fn as_solid(&self) -> Option<&'a Solid> {
        if let ItemView::Solid(s) = self.view { Some(s) } else { None }
    }

    pub fn as_line(&self) -> Option<&'a Line> {
        if let ItemView::Line(l) = self.view { Some(l) } else { None }
    }

    pub fn to_item(&self) -> Option<Item> {
        Some(match self.view {
            ItemView::Solid(s) => Item::Solid(s.clone()),
            ItemView::Segment(s) => Item::Segment(s.clone()),
            ItemView::Arc(a) => Item::Arc(a.clone()),
            ItemView::Via(v) => Item::Via(v.clone()),
            ItemView::Line(l) => Item::Line(l.clone()),
            ItemView::Hole(..) => return None,
        })
    }

    pub fn format(&self, iface: Option<&dyn RouterIface>) -> String {
        let mut ss = format!("{} ", self.kind_str());
        if let Some(iface) = iface {
            ss += &format!("net {} ", iface.get_net_name(self.net()));
        }
        ss += &format!("layers {} {}", self.layers().start(), self.layers().end());
        match self.view {
            ItemView::Segment(s) => format!("{} {}", ss, s.seg.format(false)),
            ItemView::Via(v) => match v.shape(0) {
                Some(shape) => format!("{} drill {} {}", ss, v.drill, shape.format(false)),
                None => format!("{} drill {} ", ss, v.drill),
            },
            _ => ss,
        }
    }

    pub fn owning_node(&self, world: &World<'_>) -> Option<NodeId> {
        match self.parent_pad_via() {
            Some(p) => p.id.and_then(|id| world.owner(id)),
            None => self.id.and_then(|id| world.owner(id)),
        }
    }

    pub fn collide(&self, head: ItemRef<'_>, world: &World<'_>, node: NodeId, layer: i32) -> bool {
        let this = Probe { item: *self, key: ItemKey::Head };
        let head = Probe { item: head, key: ItemKey::Head };
        collide_simple(this, head, world, node, layer, 0, &mut None, None)
    }

    pub fn collide_ctx(
        &self,
        head: ItemRef<'_>,
        world: &World<'_>,
        node: NodeId,
        layer: i32,
        ctx: &mut CollisionSearchContext<'_, '_>,
    ) -> bool {
        let this = Probe { item: *self, key: ItemKey::Head };
        let head = Probe { item: head, key: ItemKey::Head };
        collide_simple(this, head, world, node, layer, 0, &mut Some(ctx), None)
    }
}

impl<'a> PadVia<'a> {
    pub fn as_item_ref(self, id: Option<ItemId>) -> ItemRef<'a> {
        match self {
            PadVia::Solid(s) => ItemRef { id, view: ItemView::Solid(s) },
            PadVia::Via(v) => ItemRef { id, view: ItemView::Via(v) },
        }
    }
}

pub fn kind_str(kind: i32) -> &'static str {
    match kind {
        ARC_T => "arc",
        LINE_T => "line",
        SEGMENT_T => "segment",
        VIA_T => "via",
        JOINT_T => "joint",
        SOLID_T => "solid",
        DIFF_PAIR_T => "diff-pair",
        HOLE_T => "hole",
        _ => "unknown",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemKey {
    Stored(ItemId),
    Head,
    HeadHole,
    HeadVia,
    HeadViaHole,
}

impl ItemKey {
    pub fn stored(self) -> Option<ItemId> {
        if let ItemKey::Stored(id) = self { Some(id) } else { None }
    }

    fn hole(self) -> ItemKey {
        match self {
            ItemKey::Stored(id) => ItemKey::Stored(ItemId(id.0 + 1)),
            ItemKey::Head => ItemKey::HeadHole,
            ItemKey::HeadVia => ItemKey::HeadViaHole,
            other => other,
        }
    }

    fn line_via(self, line: &Line) -> ItemKey {
        match line.via_id {
            Some(id) => ItemKey::Stored(id),
            None if self == ItemKey::Head => ItemKey::HeadVia,
            None => self,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Probe<'a> {
    pub item: ItemRef<'a>,
    pub key: ItemKey,
}

impl<'a> Probe<'a> {
    fn hole(&self) -> Option<Probe<'a>> {
        Some(Probe { item: self.item.hole()?, key: self.key.hole() })
    }

    fn line_via(&self) -> Option<Probe<'a>> {
        let line = self.item.as_line()?;
        let via = line.via.as_deref()?;
        Some(Probe { item: ItemRef { id: line.via_id, view: ItemView::Via(via) }, key: self.key.line_via(line) })
    }
}

fn should_we_consider_hole_collisions(item: &ItemRef<'_>, head: &ItemRef<'_>) -> bool {
    let item_is_hole = item.kind() == HOLE_T;
    let head_is_hole = head.kind() == HOLE_T;
    if item_is_hole && head_is_hole {
        let (Some(parent_i), Some(parent_h)) = (item.parent_pad_via(), head.parent_pad_via()) else { return true };
        if let (Some(via_i), Some(via_h)) = (parent_i.as_via(), parent_h.as_via()) {
            if via_i.pos == via_h.pos
                && via_i.padstack_matches(via_h)
                && parent_i.net() == parent_h.net()
                && via_i.drill == via_h.drill
            {
                return false;
            }
        }
        return !parent_i.same(&parent_h);
    }
    if item_is_hole {
        !item.parent_pad_via().is_some_and(|p| p.same(head))
    } else if head_is_hole {
        !head.parent_pad_via().is_some_and(|p| p.same(item))
    } else {
        true
    }
}

pub(super) type ViaClearances = rustc_hash::FxHashMap<(ItemId, ItemKey), i32>;

pub(super) fn collision_candidate(item: &ItemRef<'_>, head: &ItemRef<'_>) -> bool {
    !item.same(head) && should_we_consider_hole_collisions(item, head)
}

pub(super) fn collision_clearance(item: ItemRef<'_>, head: ItemRef<'_>, world: &World<'_>, options: &CollisionSearchOptions<'_>) -> i32 {
    let resolver = world.get_rule_resolver();
    let iface = world.iface();
    let run_physical_only = resolver.is_some_and(|r| r.has_user_defined_physical_constraint());
    let different_nets_only = options.different_nets_only && !(item.kind() == HOLE_T && head.kind() == HOLE_T);
    let mut enforce = false;
    let is_keepout = |a: &ItemRef<'_>, b: &ItemRef<'_>, enforce: &mut bool| resolver.is_some_and(|r| r.is_keepout(*a, *b, enforce));

    if different_nets_only && item.net() == head.net() && !head.net().is_null() && !run_physical_only {
        -1
    } else if different_nets_only && (item.is_free_pad() || head.is_free_pad()) && !run_physical_only {
        -1
    } else if is_keepout(&item, &head, &mut enforce) || is_keepout(&head, &item, &mut enforce) {
        if enforce { 0 } else { -1 }
    } else if iface.is_some_and(|i| !i.is_flashed_on_layer_range(item, &head.layers()) || !i.is_flashed_on_layer_range(head, &item.layers())) {
        -1
    } else if options.override_clearance >= 0 && !options.override_positive_only {
        options.override_clearance
    } else {
        let own = world.get_clearance(item, head, options.use_clearance_epsilon);
        if options.override_clearance >= 0 && own > 0 { options.override_clearance } else { own }
    }
}

const GAP_ROUNDING: i64 = 4;

fn probe_gap(a: &Probe<'_>, b: &Probe<'_>, layer: i32) -> i64 {
    match (a.item.shape(layer), b.item.shape(layer)) {
        (Some(a), Some(b)) => box_gap(&a.bbox(0), &b.bbox(0)),
        _ => 0,
    }
}

fn is_beyond(item: &ItemRef<'_>, head: &ItemRef<'_>, layer: i32, widest: i32) -> bool {
    matches!((item.shape(layer), head.shape(layer)), (Some(item), Some(head)) if !head.collide(&item, widest, None, None))
}

pub(super) fn collide_simple(
    this: Probe<'_>,
    head: Probe<'_>,
    world: &World<'_>,
    node: NodeId,
    layer: i32,
    gap: i64,
    ctx: &mut Option<&mut CollisionSearchContext<'_, '_>>,
    mut via_clearances: Option<&mut ViaClearances>,
) -> bool {
    super::pns_counters::bump(super::pns_counters::Counter::CollisionPairs);
    let item = this.item;
    let hitem = head.item;
    let hole_h = head.hole();
    let hole_i = this.hole();
    let mut line_width_i = 0;
    let mut line_width_h = 0;
    let mut collisions_found = false;

    if item.same(&hitem) {
        return false;
    }
    if !should_we_consider_hole_collisions(&item, &hitem) {
        return false;
    }

    let resolver = world.get_rule_resolver();
    let run_physical_only = resolver.is_some_and(|r| r.has_user_defined_physical_constraint());

    if let Some(via) = this.line_via() {
        collisions_found |= collide_simple(via, head, world, node, layer, probe_gap(&via, &head, layer), ctx, None);
    }
    if let Some(via) = head.line_via() {
        collisions_found |= collide_simple(via, this, world, node, layer, probe_gap(&via, &this, layer), ctx, None);
    }
    if let Some(hole_h) = hole_h.filter(|h| hitem.has_hole() && should_we_consider_hole_collisions(&item, &h.item)) {
        if item.kind() == HOLE_T || item.net() != hole_h.item.net() || run_physical_only {
            collisions_found |= collide_simple(this, hole_h, world, node, layer, probe_gap(&this, &hole_h, layer), ctx, via_clearances.as_deref_mut());
        }
    }
    if let Some(hole_i) = hole_i.filter(|h| item.has_hole() && should_we_consider_hole_collisions(&h.item, &hitem)) {
        collisions_found |= collide_simple(hole_i, head, world, node, layer, probe_gap(&hole_i, &head, layer), ctx, via_clearances.as_deref_mut());
    }

    if let Some(l) = item.as_line() {
        line_width_i = l.width() / 2;
    }
    if let Some(l) = hitem.as_line() {
        line_width_h = l.width() / 2;
    }

    if !item.layers().overlaps(&hitem.layers()) {
        return false;
    }

    let iface = world.iface();
    let mut different_nets_only = true;
    let mut enforce = false;
    let clearance;

    if let Some(ctx) = ctx.as_ref() {
        different_nets_only = ctx.options.different_nets_only;
    }
    if item.kind() == HOLE_T && hitem.kind() == HOLE_T {
        different_nets_only = false;
    }

    let ceiling = resolver.and_then(|r| r.clearance_ceiling()).filter(|_| ctx.as_ref().is_none_or(|c| c.options.override_clearance < 0));
    let mut resolved = None;
    let mut reach = |ctx: &Option<&mut CollisionSearchContext<'_, '_>>| {
        *resolved.get_or_insert_with(|| {
            if let Some(cl) = ctx.as_ref().map(|c| c.options.override_clearance).filter(|cl| *cl >= 0) {
                return cl;
            }
            let use_epsilon = ctx.as_ref().is_some_and(|c| c.options.use_clearance_epsilon);
            let rounding = ctx.as_ref().map_or(0, |c| c.options.rounding);
            let resolve = || match world.get_clearance(item, hitem, use_epsilon) {
                gap if gap > rounding => gap - rounding,
                gap => gap,
            };
            match (via_clearances.take(), item.id, head.key) {
                (Some(cache), Some(id), ItemKey::Head | ItemKey::HeadHole) if this.key == ItemKey::Stored(id) => {
                    *cache.entry((id, head.key)).or_insert_with(resolve)
                }
                _ => resolve(),
            }
        })
    };
    let is_keepout = |a: &ItemRef<'_>, b: &ItemRef<'_>, enforce: &mut bool| {
        resolver.is_some_and(|r| r.is_keepout(*a, *b, enforce))
    };

    if different_nets_only && item.net() == hitem.net() && !hitem.net().is_null() && !run_physical_only {
        clearance = -1;
    } else if different_nets_only && (item.is_free_pad() || hitem.is_free_pad()) && !run_physical_only {
        clearance = -1;
    } else if ceiling.is_some_and(|ceiling| gap > i64::from(ceiling + line_width_h + line_width_i) + GAP_ROUNDING) {
        clearance = -1;
    } else if ceiling.is_some_and(|ceiling| is_beyond(&item, &hitem, layer, ceiling + line_width_h + line_width_i)) {
        clearance = -1;
    } else if gap > GAP_ROUNDING && gap > i64::from(reach(ctx).max(0) + line_width_h + line_width_i) + GAP_ROUNDING {
        clearance = -1;
    } else if is_keepout(&item, &hitem, &mut enforce) || is_keepout(&hitem, &item, &mut enforce) {
        clearance = if enforce { 0 } else { -1 };
    } else if iface.is_some_and(|i| !i.is_flashed_on_layer_range(item, &hitem.layers())) {
        clearance = -1;
    } else if iface.is_some_and(|i| !i.is_flashed_on_layer_range(hitem, &item.layers())) {
        clearance = -1;
    } else {
        clearance = reach(ctx);
    }

    if clearance < 0 {
        return collisions_found;
    }

    let check_castellation = item.base().parent.is_some_and(|p| p.layer == EDGE_CUTS)
        || resolver.is_some_and(|r| r.is_non_plated_slot(item));
    let check_net_tie = resolver.is_some_and(|r| r.is_in_net_tie(item));

    let (Some(shape_i), Some(shape_h)) = (item.shape(layer), hitem.shape(layer)) else { return false };

    let min_clearance = clearance + line_width_h + line_width_i - 1;
    let collided = if check_castellation || check_net_tie {
        let mut actual = 0;
        let mut pos = V2::ZERO;
        if !shape_h.collide(&shape_i, min_clearance, Some(&mut actual), Some(&mut pos)) {
            return collisions_found;
        }
        if check_castellation && world.query_edge_exclusions(node, pos) {
            return false;
        }
        if check_net_tie && resolver.is_some_and(|r| r.is_net_tie_exclusion(hitem, pos, item)) {
            return false;
        }
        true
    } else {
        shape_h.collide(&shape_i, min_clearance, None, None)
    };

    if collided {
        match ctx {
            Some(ctx) => {
                collisions_found = true;
                ctx.obstacles.insert(Obstacle {
                    head: head.key,
                    item: this.key,
                    clearance,
                    dist_first: 0,
                    max_fanout_width: 0,
                    ..Obstacle::default()
                });
            }
            None => return true,
        }
    }
    collisions_found
}
