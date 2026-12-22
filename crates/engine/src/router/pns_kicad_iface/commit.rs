// Port of KiCad 10.0.8 pcbnew/router/pns_kicad_iface.cpp (PNS_KICAD_IFACE::AddItem, createBoardItem, RemoveItem,
// UpdateItem, modifyBoardItem and Commit), as changes for the caller's transaction, and of
// pcbnew/tools/generator_tool_pns_proxy.cpp (PNS_KICAD_IFACE_GENERATOR).

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::expr::item::ItemId as BoardId;
use crate::pcb::layer::{PcbLayerId, F_CU, UNDEFINED_LAYER};
use crate::pcb::padstack::{PostMachiningMode, UnconnectedLayerMode as PcbUnconnectedLayerMode};
use crate::pcb::track::{BoardTrack, Track, Via as PcbVia, ViaType as PcbViaType};
use crate::router::pns_item::{BoardItemKind, BoardItemRef, ItemRef, ARC_T, MK_LOCKED, SEGMENT_T, SOLID_T, VIA_T};
use crate::router::pns_node::RuleResolver;
use crate::router::pns_via::{PadDrillPostMachiningMode, UnconnectedLayerMode, Via, ViaType};

use super::{net_code, KicadIface};

#[derive(Clone, Debug, PartialEq)]
pub enum BoardChange {
    Add { item: BoardTrack, group: Option<Kiid> },
    Remove(Kiid),
    Modify(BoardTrack),
    MoveFootprint { uuid: Kiid, offset: V2 },
}

#[derive(Default)]
pub(super) struct Overlay {
    pub(super) tracks: BTreeMap<Kiid, BoardTrack>,
    removed: BTreeSet<Kiid>,
    groups: BTreeMap<Kiid, Kiid>,
}

#[derive(Default)]
pub struct BoardChanges {
    pending: Vec<BoardChange>,
    fp_offsets: BTreeMap<Kiid, (V2, V2)>,
    pub(super) committed: Vec<Vec<BoardChange>>,
    written: BTreeMap<Kiid, BoardTrack>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GeneratorChangeSet {
    pub added: Vec<Kiid>,
    pub removed: Vec<Kiid>,
}

#[derive(Debug, PartialEq)]
pub struct GeneratorChanges {
    pub sets: Vec<GeneratorChangeSet>,
    pub created: BTreeMap<Kiid, BoardTrack>,
}

impl Default for GeneratorChanges {
    fn default() -> GeneratorChanges {
        GeneratorChanges { sets: vec![GeneratorChangeSet::default()], created: BTreeMap::new() }
    }
}

fn insert_once(set: &mut Vec<Kiid>, uuid: Kiid) {
    if !set.contains(&uuid) {
        set.push(uuid);
    }
}

fn track_uuid(item: &BoardTrack) -> Kiid {
    match item {
        BoardTrack::Track(track) => track.uuid,
        BoardTrack::Via(via) => via.uuid,
    }
}

pub(in crate::router) fn board_via_type(via_type: ViaType) -> PcbViaType {
    match via_type {
        ViaType::Blind => PcbViaType::Blind,
        ViaType::Buried => PcbViaType::Buried,
        ViaType::Microvia => PcbViaType::Micro,
        ViaType::Through | ViaType::NotDefined => PcbViaType::Through,
    }
}

fn board_unconnected_layer_mode(mode: UnconnectedLayerMode) -> PcbUnconnectedLayerMode {
    match mode {
        UnconnectedLayerMode::KeepAll => PcbUnconnectedLayerMode::KeepAll,
        UnconnectedLayerMode::StartEndOnly => PcbUnconnectedLayerMode::StartEndOnly,
        UnconnectedLayerMode::RemoveAll => PcbUnconnectedLayerMode::RemoveAll,
        UnconnectedLayerMode::RemoveExceptStartAndEnd => PcbUnconnectedLayerMode::RemoveExceptStartAndEnd,
    }
}

fn board_post_machining(mode: Option<PadDrillPostMachiningMode>) -> Option<PostMachiningMode> {
    match mode {
        Some(PadDrillPostMachiningMode::Counterbore) => Some(PostMachiningMode::Counterbore),
        Some(PadDrillPostMachiningMode::Countersink) => Some(PostMachiningMode::Countersink),
        _ => None,
    }
}

impl KicadIface<'_> {
    fn board_layer_id(&self, pns_layer: i32) -> PcbLayerId {
        PcbLayerId(super::board_layer_from_pns(self.copper_layer_count(), pns_layer))
    }

    pub fn committed(&self, changes: &[BoardChange]) -> bool {
        if changes.is_empty() {
            return true;
        }
        let netless = |change: &BoardChange| matches!(change, BoardChange::Add { item, .. } | BoardChange::Modify(item) if item.net() == 0);
        if changes.iter().any(netless) {
            return false;
        }
        let mut overlay = self.overlay.borrow_mut();
        let tuning_ready = self.tuning_items.get().is_some();
        for change in changes {
            match change {
                BoardChange::Add { item, group } => {
                    let uuid = track_uuid(item);
                    if let Some(group) = group {
                        if self.board.generators.iter().any(|generator| generator.uuid == *group) {
                            return false;
                        }
                        overlay.groups.insert(uuid, *group);
                    }
                    if !self.follows(item, tuning_ready) {
                        return false;
                    }
                    overlay.tracks.insert(uuid, item.clone());
                }
                BoardChange::Modify(item) => {
                    let uuid = track_uuid(item);
                    let known = overlay.tracks.contains_key(&uuid) || !overlay.removed.contains(&uuid) && matches!(self.board_id(uuid), Some(BoardId::Track(_)));
                    if !known || !self.follows(item, tuning_ready) {
                        return false;
                    }
                    overlay.tracks.insert(uuid, item.clone());
                }
                BoardChange::Remove(uuid) => {
                    if overlay.tracks.remove(uuid).is_none() {
                        overlay.removed.insert(*uuid);
                    }
                    overlay.groups.remove(uuid);
                }
                BoardChange::MoveFootprint { .. } => return false,
            }
        }
        if self.rules.has_connectivity() || self.rules.has_explicit_rules() {
            self.rules.follow(changes, |uuid| match self.board_id(uuid) {
                Some(BoardId::Track(index)) => Some(index),
                _ => None,
            });
        }
        if changes.iter().any(|change| matches!(change, BoardChange::Modify(_) | BoardChange::Remove(_))) {
            self.resolver.clear_caches();
        }
        true
    }

    fn follows(&self, item: &BoardTrack, tuning_ready: bool) -> bool {
        match item {
            BoardTrack::Via(via) => !tuning_ready && (self.rules.has_connectivity() || !via.padstack.remove_unconnected()),
            BoardTrack::Track(_) => true,
        }
    }

    pub fn knows_track(&self, uuid: Kiid) -> bool {
        let overlay = self.overlay.borrow();
        overlay.tracks.contains_key(&uuid) || !overlay.removed.contains(&uuid) && matches!(self.board_id(uuid), Some(BoardId::Track(_)))
    }

    pub(super) fn committed_vias(&self, items: &mut crate::router::pns_topology_dp::TuningBoardItems) {
        let overlay = self.overlay.borrow();
        for uuid in &overlay.removed {
            items.vias.remove(uuid);
        }
        for (uuid, track) in &overlay.tracks {
            if let BoardTrack::Via(via) = track {
                items.vias.insert(*uuid, super::length::length_via(self.board, via, None));
            }
        }
    }

    fn parent_group(&self, uuid: Kiid) -> Option<Kiid> {
        if let Some(group) = self.overlay.borrow().groups.get(&uuid) {
            return Some(*group);
        }
        let groups = self.board.groups.iter().map(|g| (g.uuid, &g.members));
        let generators = self.board.generators.iter().map(|g| (g.uuid, &g.members));
        groups.chain(generators).find(|(_, members)| members.contains(&uuid)).map(|(group, _)| group)
    }

    fn board_track(&self, uuid: Kiid) -> Option<BoardTrack> {
        if let Some(track) = self.changes.borrow().written.get(&uuid) {
            return Some(track.clone());
        }
        {
            let overlay = self.overlay.borrow();
            if let Some(track) = overlay.tracks.get(&uuid) {
                return Some(track.clone());
            }
            if overlay.removed.contains(&uuid) {
                return None;
            }
        }
        match self.board_id(uuid)? {
            BoardId::Track(index) => self.board.tracks.get(index as usize).cloned(),
            _ => None,
        }
    }

    fn router_net_code(&self, item: ItemRef<'_>) -> i32 {
        net_code(item.net()).max(0)
    }

    fn apply_via(&self, board_via: &mut PcbVia, via: &Via) {
        let copper_count = self.copper_layer_count();
        board_via.pos = via.pos;
        let size = via.diameter(0);
        board_via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(size, size);
        board_via.padstack.drill.size = V2::new(via.drill, via.drill);
        board_via.via_type = board_via_type(via.via_type);
        board_via.sanitize_layers(copper_count);
        board_via.padstack.unconnected_layer_mode = board_unconnected_layer_mode(via.unconnected_layer_mode);
        board_via.is_free = via.is_free;
        board_via.padstack.drill.start = self.board_layer_id(via.base.layers.start());
        board_via.padstack.drill.end = self.board_layer_id(via.base.layers.end());
        board_via.sanitize_layers(copper_count);

        let hole = via.hole_layers;
        if hole.start() >= 0 && hole.end() >= 0 {
            board_via.padstack.drill.start = self.board_layer_id(hole.start());
            board_via.padstack.drill.end = self.board_layer_id(hole.end());
        }

        board_via.padstack.front_post_machining.mode = board_post_machining(via.primary_post_machining);
        let drill = via.secondary_drill.filter(|drill| *drill > 0).unwrap_or(0);
        board_via.padstack.secondary_drill.size = V2::new(drill, drill);
        let (start, end) = match via.secondary_hole_layers {
            Some(layers) => (self.board_layer_id(layers.start()), self.board_layer_id(layers.end())),
            None => (UNDEFINED_LAYER, UNDEFINED_LAYER),
        };
        board_via.padstack.secondary_drill.start = start;
        board_via.padstack.secondary_drill.end = end;
    }

    fn new_track(&self, item: ItemRef<'_>, start: V2, mid: Option<V2>, end: V2) -> Track {
        let source = item.base().source_item.and_then(|s| match self.board_track(s.uuid) {
            Some(BoardTrack::Track(track)) => Some(track),
            _ => None,
        });
        let (width, layer, net) = (item.width(), self.board_layer_id(item.layers().start()), self.router_net_code(item));
        Track {
            start,
            mid,
            end,
            width,
            layer,
            has_solder_mask: source.as_ref().is_some_and(|t| t.has_solder_mask),
            local_solder_mask_margin: source.as_ref().and_then(|t| t.local_solder_mask_margin),
            net,
            locked: false,
            uuid: self.unused_id(&format!("track {net} {} {width} {} {} {} {} {:?}", layer.0, start.x, start.y, end.x, end.y, mid.map(|mid| (mid.x, mid.y)))),
        }
    }

    fn unused_id(&self, content: &str) -> Kiid {
        let changes = self.changes.borrow();
        let overlay = self.overlay.borrow();
        let generator = self.generator.as_ref().map(|generator| generator.borrow());
        let used = |id: &Kiid| {
            self.board_id(*id).is_some()
                || overlay.tracks.contains_key(id)
                || changes.written.contains_key(id)
                || changes.pending.iter().any(|change| matches!(change, BoardChange::Add { item, .. } if track_uuid(item) == *id))
                || generator.as_ref().is_some_and(|generator| generator.created.contains_key(id))
        };
        (0u32..).map(|copy| Kiid::from_name(&format!("{content} {copy}"))).find(|id| !used(id)).expect("a board holds fewer than 2^32 equal items")
    }

    pub(in crate::router) fn create_board_item(&self, item: ItemRef<'_>) -> Option<BoardTrack> {
        let mut new_item = match item.kind() {
            ARC_T => {
                let arc = &item.as_arc().expect("an arc item is an arc").arc;
                BoardTrack::Track(self.new_track(item, arc.p0(), Some(arc.arc_mid()), arc.p1()))
            }
            SEGMENT_T => {
                let seg = *item.as_segment().expect("a segment item is a segment").seg();
                BoardTrack::Track(self.new_track(item, seg.a, None, seg.b))
            }
            VIA_T => {
                let via = item.as_via().expect("a via item is a via");
                let mut board_via = PcbVia::new();
                board_via.net = self.router_net_code(item);
                self.apply_via(&mut board_via, via);
                let source = item.base().source_item.and_then(|s| self.board_track(s.uuid));
                if let Some(BoardTrack::Via(source_via)) = source {
                    board_via.padstack.front_mask = source_via.padstack.front_mask;
                    board_via.padstack.back_mask = source_via.padstack.back_mask;
                }
                let drill = &board_via.padstack.drill;
                board_via.uuid = self.unused_id(&format!("via {} {} {} {} {} {} {}", board_via.net, board_via.pos.x, board_via.pos.y, via.diameter(0), drill.size.x, drill.start.0, drill.end.0));
                BoardTrack::Via(board_via)
            }
            SOLID_T => {
                let pos = item.as_solid().expect("a solid item is a solid").pos;
                if let Some(pad) = item.parent() {
                    self.changes.borrow_mut().fp_offsets.entry(pad.uuid).or_default().1 = pos;
                }
                return None;
            }
            _ => return None,
        };

        if item.base().marker & MK_LOCKED != 0 {
            match &mut new_item {
                BoardTrack::Track(track) => track.locked = true,
                BoardTrack::Via(via) => via.locked = true,
            }
        }

        Some(new_item)
    }

    pub fn track_parent(&self, new_item: &BoardTrack) -> BoardItemRef {
        match new_item {
            BoardTrack::Track(track) => {
                let mut parent = self.parent_ref(track.uuid, BoardItemKind::Other, track.layer, Some(track.net));
                parent.has_solder_mask = track.has_solder_mask;
                parent.local_solder_mask_margin = track.local_solder_mask_margin;
                parent
            }
            BoardTrack::Via(via) => self.parent_ref(via.uuid, BoardItemKind::Other, via.top_layer(), Some(via.net)),
        }
    }

    pub(super) fn record_add(&self, item: ItemRef<'_>) -> Option<BoardItemRef> {
        let new_item = self.create_board_item(item)?;
        let parent = self.track_parent(&new_item);
        if let Some(generator) = &self.generator {
            let mut generator = generator.borrow_mut();
            let uuid = track_uuid(&new_item);
            generator.created.insert(uuid, new_item);
            insert_once(&mut generator.sets.last_mut().expect("a generator session has an open change set").added, uuid);
            return Some(parent);
        }
        let group = item.base().source_item.and_then(|source| self.parent_group(source.uuid));
        self.changes.borrow_mut().pending.push(BoardChange::Add { item: new_item, group });
        Some(parent)
    }

    pub(super) fn record_remove(&self, item: ItemRef<'_>) {
        let Some(parent) = item.parent() else { return };
        if item.kind() == SOLID_T && matches!(self.board_id(parent.uuid), Some(BoardId::Pad { .. })) {
            let pos = item.as_solid().expect("a solid item is a solid").pos;
            self.changes.borrow_mut().fp_offsets.entry(parent.uuid).or_default().0 = pos;
            return;
        }
        if let Some(generator) = &self.generator {
            let mut generator = generator.borrow_mut();
            insert_once(&mut generator.sets.last_mut().expect("a generator session has an open change set").removed, parent.uuid);
            return;
        }
        self.changes.borrow_mut().pending.push(BoardChange::Remove(parent.uuid));
    }

    pub(super) fn record_update(&self, item: ItemRef<'_>) {
        let Some(parent) = item.parent() else { return };
        let modified = match (item.kind(), self.board_track(parent.uuid)) {
            (ARC_T, Some(BoardTrack::Track(track))) => {
                let arc = &item.as_arc().expect("an arc item is an arc").arc;
                let (start, mid, end) = (arc.p0(), Some(arc.arc_mid()), arc.p1());
                BoardTrack::Track(Track { start, mid, end, width: item.width(), ..track.clone() })
            }
            (SEGMENT_T, Some(BoardTrack::Track(track))) => {
                let seg = *item.as_segment().expect("a segment item is a segment").seg();
                BoardTrack::Track(Track { start: seg.a, end: seg.b, width: item.width(), ..track.clone() })
            }
            (VIA_T, Some(BoardTrack::Via(board_via))) => {
                let mut board_via = board_via.clone();
                board_via.net = self.router_net_code(item);
                self.apply_via(&mut board_via, item.as_via().expect("a via item is a via"));
                BoardTrack::Via(board_via)
            }
            (SOLID_T, _) => {
                if let Some(BoardId::Pad { footprint, pad }) = self.board_id(parent.uuid) {
                    let old = self.board.footprints[footprint as usize].pads[pad as usize].pos;
                    let new = item.as_solid().expect("a solid item is a solid").pos;
                    self.changes.borrow_mut().fp_offsets.insert(parent.uuid, (old, new));
                }
                return;
            }
            _ => return,
        };
        self.changes.borrow_mut().pending.push(BoardChange::Modify(modified));
    }

    pub(super) fn record_commit(&self) {
        if let Some(generator) = &self.generator {
            generator.borrow_mut().sets.push(GeneratorChangeSet::default());
            return;
        }
        self.record_erase_view();
        let mut changes = self.changes.borrow_mut();
        let mut commit = Vec::new();
        for (pad_uuid, (old, new)) in std::mem::take(&mut changes.fp_offsets) {
            let Some(BoardId::Pad { footprint, .. }) = self.board_id(pad_uuid) else { continue };
            let uuid = self.board.footprints[footprint as usize].uuid;
            if !commit.iter().any(|c| matches!(c, BoardChange::MoveFootprint { uuid: moved, .. } if *moved == uuid)) {
                commit.push(BoardChange::MoveFootprint { uuid, offset: new - old });
            }
        }
        commit.append(&mut changes.pending);
        for change in &commit {
            match change {
                BoardChange::Add { item, .. } | BoardChange::Modify(item) => {
                    changes.written.insert(track_uuid(item), item.clone());
                }
                BoardChange::Remove(uuid) => {
                    changes.written.remove(uuid);
                }
                BoardChange::MoveFootprint { .. } => {}
            }
        }
        changes.committed.push(commit);
    }
}
