// Port of KiCad 10.0.8 pcbnew/tools/multichannel_tool.cpp (copyRuleAreaContents, findRoutingInRuleArea, findOtherItemsInRuleArea, fixupNet).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::geom::V2;
use crate::geom::shape::{ErrorLoc, ShapeRef};
use crate::geom::shape_poly_set::ShapePolySet;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::expr::ExprBoard;
use crate::pcb::expr::item::ItemId;
use crate::pcb::footprint::Footprint;
use crate::pcb::footprint_flip::flip_footprint;
use crate::pcb::footprint_rotate::set_footprint_orientation;
use crate::pcb::item_hit::track_hit_poly;
use crate::pcb::shape_geom::geom_chain;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{Lset, PcbLayerId};
use crate::pcb::polyline::LineChain;
use crate::pcb::text::Text;
use crate::pcb::track::BoardTrack;
use crate::pcb::trigo::{ANGLE_0, EdaAngle};
use crate::pcb::zone::{PlacementSource, Zone};

use super::pcb_edit::reset_uuids;
use super::pcb_item::{BoardItem, move_footprint, move_item};
use super::pcb_multichannel_areas::{Compat, RuleArea, matching_items};
use super::pcb_transform::rotate_item;

const ORIGIN: V2 = V2 { x: 0, y: 0 };

#[derive(Clone, Copy)]
pub(super) struct Options {
    pub copy_routing: bool,
    pub connected_routing_only: bool,
    pub copy_placement: bool,
    pub copy_other_items: bool,
    pub group_items: bool,
    pub include_locked: bool,
    pub anchor: Option<usize>,
}

#[derive(Default)]
pub(super) struct Plan {
    pub removed: Vec<Kiid>,
    pub added: Vec<BoardItem>,
    pub footprints: BTreeMap<usize, Footprint>,
    pub zones: BTreeMap<usize, Zone>,
    pub new_groups: Vec<BoardItem>,
    pub leaving_groups: Vec<(Kiid, Kiid)>,
    pub joining_groups: Vec<(Kiid, Kiid)>,
    pub dropped_groups: Vec<Kiid>,
}

#[derive(Default)]
pub(super) struct Copied {
    pub affected: BTreeSet<Kiid>,
    pub groupable: Vec<Kiid>,
}

fn contains_all(layers: Lset, wanted: Lset) -> bool {
    layers.and(wanted) == wanted
}

pub(super) fn parent_group(board: &Board, id: Kiid) -> Option<Kiid> {
    board.groups.iter().find(|group| group.members.contains(&id)).map(|group| group.uuid)
}

fn net_of(board: &Board, id: Kiid) -> Option<i32> {
    if let Some(track) = board.tracks.iter().find(|track| track.uuid() == id) {
        return Some(match track {
            BoardTrack::Track(track) => track.net,
            BoardTrack::Via(via) => via.net,
        });
    }
    if let Some(Drawing::Shape(shape)) = board.drawings.iter().find(|drawing| drawing_id(drawing) == id) {
        return Some(shape.net);
    }
    board.zones.iter().find(|zone| zone.uuid == id).map(|zone| zone.net)
}

pub(super) fn drawing_id(drawing: &Drawing) -> Kiid {
    match drawing {
        Drawing::Shape(shape) => shape.uuid,
        Drawing::Text(text) => text.uuid,
        Drawing::Dimension(dimension) => dimension.text.uuid,
        Drawing::Target(target) => target.uuid,
        Drawing::TextBox(text_box) => text_box.uuid,
        Drawing::ReferenceImage(image) => image.uuid,
        Drawing::Table(table) => table.uuid,
        Drawing::Barcode(barcode) => barcode.uuid,
    }
}

pub(super) fn set_net(item: &mut BoardItem, net: i32) {
    match item {
        BoardItem::Track(BoardTrack::Track(track)) => track.net = net,
        BoardItem::Track(BoardTrack::Via(via)) => via.net = net,
        BoardItem::Drawing(Drawing::Shape(shape)) => shape.net = net,
        BoardItem::Zone(zone) => zone.net = net,
        _ => {}
    }
}

fn item_net(item: &BoardItem) -> i32 {
    match item {
        BoardItem::Track(BoardTrack::Track(track)) => track.net,
        BoardItem::Track(BoardTrack::Via(via)) => via.net,
        BoardItem::Drawing(Drawing::Shape(shape)) => shape.net,
        _ => 0,
    }
}

fn is_copper_shape(drawing: &Drawing) -> bool {
    matches!(drawing, Drawing::Shape(shape) if shape.layer.is_copper())
}

struct Env<'a> {
    expr: &'a ExprBoard<'a>,
    locked: HashSet<Kiid>,
    skip: BTreeSet<Kiid>,
    parents: HashMap<Kiid, Kiid>,
    generated: HashSet<Kiid>,
}

impl Env<'_> {
    fn board(&self) -> &Board {
        self.expr.board
    }

    fn is_locked(&self, item: &BoardItem) -> bool {
        let id = item.as_ref().uuid();
        let own = match item {
            BoardItem::Track(BoardTrack::Track(track)) => track.locked,
            BoardItem::Track(BoardTrack::Via(via)) => via.locked,
            BoardItem::Drawing(Drawing::Shape(shape)) => shape.locked,
            BoardItem::Drawing(Drawing::Text(text)) => text.locked,
            BoardItem::Zone(zone) => zone.locked,
            BoardItem::Footprint(footprint) => footprint.locked,
            _ => false,
        };
        own || self.locked.contains(&id)
    }

    fn item(&self, id: ItemId) -> Option<BoardItem> {
        let board = self.board();
        match id {
            ItemId::Track(at) => board.tracks.get(at as usize).map(|track| BoardItem::Track(track.clone())),
            ItemId::Drawing(at) => board.drawings.get(at as usize).map(|drawing| BoardItem::Drawing(drawing.clone())),
            ItemId::Zone(at) => board.zones.get(at as usize).map(|zone| BoardItem::Zone(Zone::clone(zone))),
            _ => None,
        }
    }

    fn routing_in(&self, area: &RuleArea) -> Vec<BoardItem> {
        let board = self.board();
        let zone = &board.zones[area.zone];
        let candidates = (0..board.tracks.len())
            .map(|at| ItemId::Track(at as u32))
            .chain(board.drawings.iter().enumerate().filter(|(_, drawing)| is_copper_shape(drawing)).map(|(at, _)| ItemId::Drawing(at as u32)))
            .filter(|id| {
                let uuid = id.uuid(board);
                !self.generated.contains(&uuid) && area.design_block.as_ref().map_or(!self.skip.contains(&uuid), |items| items.contains(&uuid))
            });
        if area.design_block.is_some() {
            return candidates.filter_map(|id| self.item(id)).collect();
        }
        if area.scratch && area.source == PlacementSource::GroupPlacement {
            let outline = self.expr.zone_outline(ItemId::Zone(area.zone as u32));
            let max_error = self.expr.design.max_error;
            return candidates
                .filter(|id| {
                    let Some(item) = self.item(*id) else { return false };
                    if !zone.layers.and(id.layer_set(board)).any() {
                        return false;
                    }
                    let mut shape = ShapePolySet::new();
                    self.expr.transform_shape_to_polygon(*id, &mut shape, item_layer(&item), 0, max_error, ErrorLoc::Outside);
                    if shape.is_empty() {
                        return false;
                    }
                    shape.boolean_subtract(&outline);
                    shape.is_empty()
                })
                .filter_map(|id| self.item(id))
                .collect();
        }
        matching_items(self.expr, &format!("A.enclosedByArea('{}')", zone.uuid), candidates).into_iter().filter_map(|id| self.item(id)).collect()
    }

    fn other_items_in(&self, area: &RuleArea) -> Vec<BoardItem> {
        let board = self.board();
        let zone = &board.zones[area.zone];
        if let Some(items) = &area.design_block {
            return self.listed_other_items(items.iter().copied());
        }
        if area.scratch {
            let members = area.group.map(|group| board.groups[group].members.clone()).unwrap_or_default();
            return self.listed_other_items(members.into_iter());
        }
        let candidates = (0..board.zones.len())
            .filter(|at| *at != area.zone)
            .map(|at| ItemId::Zone(at as u32))
            .chain(board.drawings.iter().enumerate().filter(|(_, drawing)| !is_copper_shape(drawing)).map(|(at, _)| ItemId::Drawing(at as u32)))
            .filter(|id| !self.skip.contains(&id.uuid(board)));
        matching_items(self.expr, &format!("A.enclosedByArea('{}')", zone.uuid), candidates).into_iter().filter_map(|id| self.item(id)).collect()
    }

    fn generators_of(&self, ref_area: &RuleArea, target: &RuleArea) -> (Vec<usize>, Vec<usize>) {
        let board = self.board();
        if let Some(items) = &ref_area.design_block {
            let reference = board.generators.iter().enumerate().filter(|(_, generator)| items.contains(&generator.uuid)).map(|(at, _)| at).collect();
            let group = target.group.map(|group| board.groups[group].uuid).or_else(|| target.components.iter().next().and_then(|&at| parent_group(board, board.footprints[at].uuid)));
            let members = group.and_then(|group| board.groups.iter().find(|candidate| candidate.uuid == group)).map(|group| group.members.as_slice()).unwrap_or_default();
            let owned = board.generators.iter().enumerate().filter(|(_, generator)| members.contains(&generator.uuid)).map(|(at, _)| at).collect();
            return (reference, owned);
        }
        let outline = |area: &RuleArea| geom_chain(&LineChain { closed: true, ..board.zones[area.zone].outline.first().cloned().unwrap_or_default() });
        let (ref_outline, target_outline) = (outline(ref_area), outline(target));
        let hits = |generator: &crate::pcb::generator::Generator, poly: &crate::geom::shape_line_chain::ShapeLineChain| {
            generator.members.iter().filter_map(|member| board.tracks.iter().find(|track| track.uuid() == *member)).any(|track| track_hit_poly(board, track, poly, false))
        };
        let (mut reference, mut owned) = (Vec::new(), Vec::new());
        for (at, generator) in board.generators.iter().enumerate() {
            if hits(generator, &ref_outline) {
                reference.push(at);
            } else if hits(generator, &target_outline) {
                owned.push(at);
            }
        }
        (reference, owned)
    }

    fn listed_other_items(&self, ids: impl Iterator<Item = Kiid>) -> Vec<BoardItem> {
        let board = self.board();
        let wanted: BTreeSet<Kiid> = ids.collect();
        let zones = board.zones.iter().filter(|zone| wanted.contains(&zone.uuid)).map(|zone| BoardItem::Zone(Zone::clone(zone)));
        let drawings = board
            .drawings
            .iter()
            .filter(|drawing| !is_copper_shape(drawing) && wanted.contains(&drawing_id(drawing)))
            .map(|drawing| BoardItem::Drawing(drawing.clone()));
        zones.chain(drawings).collect()
    }
}

fn item_layer(item: &BoardItem) -> PcbLayerId {
    match item {
        BoardItem::Track(track) => track.layer(),
        BoardItem::Drawing(drawing) => drawing.layer(),
        _ => crate::pcb::layer::UNDEFINED_LAYER,
    }
}

fn fixup_net(board: &Board, ref_net: i32, matching: &BTreeMap<usize, usize>) -> Option<i32> {
    if matching.is_empty() {
        return Some(0);
    }
    for (fp_at, footprint) in board.footprints.iter().enumerate() {
        for pad in footprint.pads.iter().filter(|pad| pad.net == ref_net) {
            let Some(&target) = matching.get(&fp_at) else { continue };
            if let Some(target_pad) = board.footprints[target].pads.iter().find(|candidate| candidate.number == pad.number) {
                return Some(target_pad.net);
            }
        }
    }
    None
}

fn group_nets(board: &Board, group: usize) -> HashSet<i32> {
    let mut nets = HashSet::new();
    for member in &board.groups[group].members {
        if let Some(footprint) = board.footprints.iter().find(|footprint| footprint.uuid == *member) {
            nets.extend(footprint.pads.iter().map(|pad| pad.net));
        } else if let Some(net) = net_of(board, *member) {
            nets.insert(net);
        }
    }
    nets
}

fn text_attributes_from(target: &mut Text, source: &Text) {
    let (to, from) = (&mut target.base, &source.base);
    to.font_name = from.font_name.clone();
    to.line_spacing = from.line_spacing;
    to.size = from.size;
    to.stroke_width = from.stroke_width;
    to.angle = from.angle;
    to.h_align = from.h_align;
    to.v_align = from.v_align;
    to.italic = from.italic;
    to.bold = from.bold;
    to.mirrored = from.mirrored;
    to.multiline = from.multiline;
    to.keep_upright = from.keep_upright;
    to.visible = from.visible;
    to.pos = from.pos;
    target.layer = source.layer;
    target.knockout = source.knockout;
}

fn place_text(target: &mut Text, source: &Text, rot: EdaAngle, disp: V2) {
    text_attributes_from(target, source);
    target.rotate(ORIGIN, rot);
    target.base.pos += disp;
}

pub(super) fn placed_footprint(board: &Board, max_error: i32, reference: &Footprint, target: &Footprint, rot: EdaAngle, disp: V2) -> Footprint {
    let mut placed = target.clone();
    if placed.layer != reference.layer {
        flip_footprint(board, &mut placed);
    }
    set_footprint_orientation(&mut placed, reference.orient, max_error);
    let delta = reference.pos - placed.pos;
    move_footprint(&mut placed, delta);
    let mut item = BoardItem::Footprint(placed);
    rotate_item(&mut item, ORIGIN, rot, max_error);
    move_item(&mut item, disp);
    let BoardItem::Footprint(mut placed) = item else { unreachable!("a footprint stays a footprint") };

    for ref_field in &reference.fields {
        if let Some(at) = placed.field_by_name(&ref_field.name()) {
            place_text(&mut placed.fields[at].text, &ref_field.text, rot, disp);
        }
    }
    let mut consumed: HashSet<usize> = HashSet::new();
    for ref_drawing in &reference.drawings {
        let Drawing::Text(ref_text) = ref_drawing else { continue };
        let mut found = None;
        for (at, drawing) in placed.drawings.iter().enumerate() {
            let Drawing::Text(candidate) = drawing else { continue };
            if consumed.contains(&at) || candidate.base.text != ref_text.base.text {
                continue;
            }
            found = Some(at);
            if candidate.layer == ref_text.layer {
                break;
            }
        }
        let Some(at) = found else { continue };
        consumed.insert(at);
        if let Drawing::Text(target_text) = &mut placed.drawings[at] {
            place_text(target_text, ref_text, rot, disp);
        }
    }
    placed.models = reference.models.clone();
    let mut consumed_pads: HashSet<usize> = HashSet::new();
    for ref_pad in &reference.pads {
        let Some(at) = placed.pads.iter().enumerate().position(|(at, pad)| !consumed_pads.contains(&at) && pad.number == ref_pad.number) else { continue };
        consumed_pads.insert(at);
        let orientation = ref_pad.padstack.orientation - reference.orient + placed.orient;
        crate::pcb::footprint_editor::import_settings_from(&mut placed.pads[at], ref_pad);
        placed.pads[at].set_orientation(orientation);
    }
    placed
}

fn target_anchor(options: &Options, board: &Board, compat: &Compat) -> Option<(usize, usize)> {
    let anchor = options.anchor?;
    let anchor_reference = board.footprints[anchor].reference();
    let mut found = None;
    for (&ref_fp, &target_fp) in &compat.matching {
        if board.footprints[ref_fp].reference() == anchor_reference {
            found = Some((anchor, target_fp));
        }
    }
    found.or_else(|| compat.matching.iter().next().map(|(_, &target_fp)| (anchor, target_fp)))
}

pub(super) struct Context<'a> {
    env: Env<'a>,
    max_error: i32,
}

impl<'a> Context<'a> {
    pub fn new(expr: &'a ExprBoard<'a>) -> Context<'a> {
        let board = expr.board;
        let locked = board.group_locked_items();
        let mut parents = HashMap::new();
        for group in &board.groups {
            for &member in &group.members {
                parents.entry(member).or_insert(group.uuid);
            }
        }
        let generated = board.generators.iter().flat_map(|generator| generator.members.iter().copied()).collect();
        Context { env: Env { expr, locked, skip: BTreeSet::new(), parents, generated }, max_error: expr.design.max_error }
    }

    pub fn skipping(mut self, items: BTreeSet<Kiid>) -> Context<'a> {
        self.env.skip = items;
        self
    }

    pub fn copy_rule_area_contents(&self, ref_area: &RuleArea, target: &RuleArea, options: &Options, compat: &Compat, plan: &mut Plan, copied: &mut Copied) {
        let env = &self.env;
        let board = env.board();
        let (ref_zone, target_zone) = (&board.zones[ref_area.zone], &board.zones[target.zone]);
        let ref_outline = ref_zone.outline.first().cloned().unwrap_or_default();
        let mut disp = target.center - ref_area.center;
        let mut rot = ANGLE_0;
        if let Some((anchor, target_fp)) = target_anchor(options, board, compat) {
            let anchor_fp = &board.footprints[anchor];
            let target_fp = &board.footprints[target_fp];
            rot = EdaAngle(target_fp.orient.degrees() - anchor_fp.orient.degrees());
            let rotated = crate::pcb::trigo::rotate_point_about(anchor_fp.pos, ORIGIN, rot);
            disp = target_fp.pos - rotated;
        }
        let mut new_outline: LineChain = ref_outline;
        new_outline.rotate(rot, ORIGIN);
        new_outline.translate(disp);
        new_outline.set_closed(true);

        let preserve_groups = target.source != PlacementSource::GroupPlacement && !options.group_items;
        let mut copy = AreaCopy { context: self, ref_area, target, options, compat, rot, disp, preserve_groups, group_pairs: Vec::new(), reproduced: HashSet::new() };
        if !target.scratch {
            copied.affected.insert(target_zone.uuid);
            copied.groupable.push(target_zone.uuid);
            copy.reproduce(ref_zone.uuid, target_zone.uuid);
        }
        if options.copy_routing {
            copy.copy_routing(plan, copied);
        }
        if options.copy_other_items {
            copy.copy_other_items(plan, copied);
        }
        if options.copy_placement {
            copy.copy_placement(plan, copied);
        }
        if preserve_groups {
            self.rebuild_groups(&copy.group_pairs, &copy.reproduced, plan);
        }

        if !target.scratch {
            let mut zone = Zone::clone(target_zone);
            zone.outline = vec![new_outline];
            plan.zones.insert(target.zone, zone);
        }
    }

    fn rebuild_groups(&self, pairs: &[(Kiid, Kiid)], reproduced: &HashSet<Kiid>, plan: &mut Plan) {
        let board = self.env.board();
        let mut group_map: BTreeMap<Kiid, usize> = BTreeMap::new();
        for &(source, dest) in pairs {
            let Some(&parent) = self.env.parents.get(&source) else { continue };
            let Some(group) = board.groups.iter().find(|group| group.uuid == parent) else { continue };
            if !group.members.iter().all(|member| reproduced.contains(member)) {
                continue;
            }
            let at = *group_map.entry(parent).or_insert_with(|| {
                let mut fresh = group.clone();
                fresh.uuid = Kiid::random();
                fresh.members.clear();
                plan.new_groups.push(BoardItem::Group(fresh));
                plan.new_groups.len() - 1
            });
            if let Some(&old) = self.env.parents.get(&dest) {
                plan.leaving_groups.push((old, dest));
            }
            if let BoardItem::Group(fresh) = &mut plan.new_groups[at] {
                fresh.members.push(dest);
            }
        }
    }
}

struct AreaCopy<'a> {
    context: &'a Context<'a>,
    ref_area: &'a RuleArea,
    target: &'a RuleArea,
    options: &'a Options,
    compat: &'a Compat,
    rot: EdaAngle,
    disp: V2,
    preserve_groups: bool,
    group_pairs: Vec<(Kiid, Kiid)>,
    reproduced: HashSet<Kiid>,
}

impl AreaCopy<'_> {
    fn reproduce(&mut self, source: Kiid, copy: Kiid) {
        if self.preserve_groups {
            if self.context.env.parents.contains_key(&source) {
                self.group_pairs.push((source, copy));
            }
            self.reproduced.insert(source);
        }
    }

    fn transformed(&self, item: &BoardItem, net: Option<i32>) -> BoardItem {
        let mut copy = item.clone();
        reset_uuids(&mut copy);
        if let Some(net) = net {
            set_net(&mut copy, net);
        }
        rotate_item(&mut copy, ORIGIN, self.rot, self.context.max_error);
        move_item(&mut copy, self.disp);
        copy
    }

    fn copy_routing(&mut self, plan: &mut Plan, copied: &mut Copied) {
        let (env, options) = (&self.context.env, self.options);
        let board = env.board();
        let (ref_area, target) = (self.ref_area, self.target);
        let (ref_zone, target_zone) = (&board.zones[ref_area.zone], &board.zones[target.zone]);
        let ref_nets: HashSet<i32> = self.compat.matching.keys().flat_map(|&at| board.footprints[at].pads.iter().map(|pad| pad.net)).collect();
        let target_nets: HashSet<i32> = self.compat.matching.values().flat_map(|&at| board.footprints[at].pads.iter().map(|pad| pad.net)).collect();
        let target_routing = env.routing_in(target);
        let ref_routing = env.routing_in(ref_area);
        let target_group_nets = target.group.map(|group| group_nets(board, group));
        let target_group = target.group.map(|group| board.groups[group].uuid);
        for item in &target_routing {
            let id = item.as_ref().uuid();
            let net = item_net(item);
            if let Some(group) = target_group
                && env.parents.get(&id) != Some(&group)
            {
                if env.parents.contains_key(&id) || env.is_locked(item) {
                    continue;
                }
                if net <= 0 || !target_group_nets.as_ref().is_some_and(|nets| nets.contains(&net)) {
                    continue;
                }
            }
            if env.is_locked(item) && !options.include_locked {
                continue;
            }
            if options.connected_routing_only && !target_nets.contains(&net) {
                continue;
            }
            if plan.removed.contains(&id) {
                continue;
            }
            if !target_zone.layers.contains(item_layer(item)) {
                continue;
            }
            copied.affected.insert(id);
            plan.removed.push(id);
        }
        for item in &ref_routing {
            let id = item.as_ref().uuid();
            let net = item_net(item);
            if env.is_locked(item) && !options.include_locked {
                continue;
            }
            if options.connected_routing_only && !ref_nets.contains(&net) {
                continue;
            }
            let layer = item_layer(item);
            if !ref_zone.layers.contains(layer) || !target_zone.layers.contains(layer) {
                continue;
            }
            let copy = self.transformed(item, fixup_net(board, net, &self.compat.matching));
            let copy_id = copy.as_ref().uuid();
            self.reproduce(id, copy_id);
            copied.groupable.push(copy_id);
            plan.added.push(copy);
        }
        let (ref_generators, target_generators) = env.generators_of(ref_area, target);
        for &at in &target_generators {
            let generator = &board.generators[at];
            plan.removed.extend(generator.members.iter().copied());
            plan.removed.push(generator.uuid);
        }
        for &at in &ref_generators {
            let generator = &board.generators[at];
            if generator.locked && !options.include_locked {
                continue;
            }
            let mut members = Vec::new();
            for member in &generator.members {
                let Some(track) = board.tracks.iter().find(|track| track.uuid() == *member) else { continue };
                let item = BoardItem::Track(track.clone());
                let net = item_net(&item);
                let copy = self.transformed(&item, fixup_net(board, net, &self.compat.matching));
                members.push(copy.as_ref().uuid());
                plan.added.push(copy);
            }
            let mut clone = BoardItem::Generator(generator.clone());
            reset_uuids(&mut clone);
            rotate_item(&mut clone, ORIGIN, self.rot, self.context.max_error);
            move_item(&mut clone, self.disp);
            if let BoardItem::Generator(clone) = &mut clone {
                clone.members = members;
            }
            copied.groupable.push(clone.as_ref().uuid());
            plan.added.push(clone);
        }
    }

    fn copy_other_items(&mut self, plan: &mut Plan, copied: &mut Copied) {
        let (env, options) = (&self.context.env, self.options);
        let board = env.board();
        let (ref_area, target) = (self.ref_area, self.target);
        let (ref_zone, target_zone) = (&board.zones[ref_area.zone], &board.zones[target.zone]);
        let skip_layer_filter = ref_area.design_block.is_some() && target.source == PlacementSource::GroupPlacement;
        let source_items = env.other_items_in(ref_area);
        let target_items = env.other_items_in(target);
        for item in &target_items {
            let id = item.as_ref().uuid();
            if env.is_locked(item) && !options.include_locked {
                continue;
            }
            if plan.removed.contains(&id) {
                continue;
            }
            let fits = skip_layer_filter
                || match item {
                    BoardItem::Zone(zone) => contains_all(target_zone.layers, zone.layers),
                    other => target_zone.layers.contains(item_layer(other)),
                };
            if fits {
                copied.affected.insert(id);
                plan.removed.push(id);
            }
        }
        for item in &source_items {
            let id = item.as_ref().uuid();
            if env.is_locked(item) && !options.include_locked {
                continue;
            }
            let copy = match item {
                BoardItem::Zone(zone) => {
                    if !skip_layer_filter && !contains_all(ref_zone.layers.and(target_zone.layers), zone.layers) {
                        continue;
                    }
                    self.transformed(item, fixup_net(board, zone.net, &self.compat.matching))
                }
                other => {
                    let layer = item_layer(other);
                    if !skip_layer_filter && (!ref_zone.layers.contains(layer) || !target_zone.layers.contains(layer)) {
                        continue;
                    }
                    self.transformed(item, None)
                }
            };
            let copy_id = copy.as_ref().uuid();
            self.reproduce(id, copy_id);
            copied.groupable.push(copy_id);
            plan.added.push(copy);
        }
    }

    fn copy_placement(&mut self, plan: &mut Plan, copied: &mut Copied) {
        let (env, options) = (&self.context.env, self.options);
        let board = env.board();
        let (ref_area, target) = (self.ref_area, self.target);
        let (ref_zone, target_zone) = (&board.zones[ref_area.zone], &board.zones[target.zone]);
        let ref_poly = env.expr.zone_outline(ItemId::Zone(ref_area.zone as u32));
        for (&ref_at, &target_at) in &self.compat.matching {
            let (ref_fp, target_fp) = (&board.footprints[ref_at], &board.footprints[target_at]);
            if !ref_zone.layers.contains(ref_fp.layer) || !target_zone.layers.contains(ref_fp.layer) {
                continue;
            }
            let shape = env.expr.effective_shape(ItemId::Footprint(ref_at as u32), ref_fp.layer);
            if ref_area.design_block.is_none() && !shape.as_ref().collide(&ShapeRef::PolySet(&ref_poly), 0, None, None) {
                continue;
            }
            if (target_fp.locked || env.locked.contains(&target_fp.uuid)) && !options.include_locked {
                continue;
            }
            plan.footprints.insert(target_at, placed_footprint(board, self.context.max_error, ref_fp, target_fp, self.rot, self.disp));
            copied.affected.insert(target_fp.uuid);
            copied.groupable.push(target_fp.uuid);
            self.reproduce(ref_fp.uuid, target_fp.uuid);
        }
    }
}
