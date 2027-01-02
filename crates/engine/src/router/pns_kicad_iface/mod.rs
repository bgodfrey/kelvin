// Port of KiCad 10.0.8 pcbnew/router/pns_kicad_iface.cpp (PNS_KICAD_IFACE_BASE and PNS_KICAD_IFACE).

mod commit;
mod length;
mod places;
mod preview;
mod rule_resolver;
mod rules;
mod sizes;
mod sync;

use crate::kicad11::blocks_route;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::fmt;

use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::vector2d::V2D;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef as CnItemRef;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::expr::item::ItemId as BoardId;
use crate::pcb::layer::{PcbLayerId, B_CU, F_CU, UNDEFINED_LAYER};
use crate::pcb::length_delay::length_delay_calculation::LengthDelayCalculation;
use crate::pcb::length_delay::tuning_profiles::read_tuning_profiles;
use crate::project::project_file::{NetClass as ProjectNetClass, ProjectFile};

use super::pns_debug_decorator::DebugDecorator;
use super::pns_item::{BoardItemRef, ItemRef, NetHandle};
use super::pns_itemset::ItemSet;
use super::pns_layerset::PnsLayerRange;
use super::pns_node::{NodeId, RuleResolver, World};
use super::pns_router::RouterIface;
use super::pns_sizes_settings::SizesSettings;
use super::pns_solid::Solid;
use super::pns_topology_dp::TuningBoardItems;

pub(in crate::router) use commit::board_via_type;
pub use commit::{BoardChange, BoardChanges, GeneratorChangeSet, GeneratorChanges};
pub use preview::{Preview, PreviewItem, PreviewShape};
pub use length::{length_board, length_calculation_item, timing_items, tuning_board_items};
pub use rule_resolver::PcbnewRuleResolver;
pub(crate) use rules::needs_connectivity;
pub use rules::{BoardRules, DummyKind, DummyUpdate, RuleItem, ToolItem};
pub use sizes::{DiffPairSize, SizeChoice, ViaSize};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KicadIfaceError {
    Unsupported { feature: &'static str, uuid: Kiid },
    Unread(String),
}

impl fmt::Display for KicadIfaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KicadIfaceError::Unsupported { feature, uuid } => write!(f, "the router adapter does not support {feature} (item {uuid})"),
            KicadIfaceError::Unread(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for KicadIfaceError {}

pub fn net_code(net: NetHandle) -> i32 {
    match net.0 {
        0 => -1,
        1 => 0,
        h => h as i32 - 2,
    }
}

pub fn net_handle(code: i32) -> NetHandle {
    NetHandle((code + 2) as usize)
}

pub fn board_layer_from_pns(copper_count: i32, layer: i32) -> i32 {
    if layer < 0 || layer >= copper_count {
        return UNDEFINED_LAYER.0;
    }
    if layer == 0 {
        return F_CU.0;
    }
    if layer == copper_count - 1 {
        return B_CU.0;
    }
    (layer + 1) * 2
}

pub fn pns_layer_from_board(copper_count: i32, layer: i32) -> i32 {
    if layer < 0 {
        return -1;
    }
    if layer == F_CU.0 {
        return 0;
    }
    if layer == B_CU.0 {
        return copper_count - 1;
    }
    (layer / 2) - 1
}

pub struct KicadIface<'b> {
    board: &'b Board,
    rules: &'b BoardRules,
    resolver: PcbnewRuleResolver<'b>,
    start_layer: Cell<i32>,
    length: LengthDelayCalculation,
    tuning_items: std::cell::OnceCell<TuningBoardItems>,
    project_net_classes: Vec<ProjectNetClass>,
    time_domain_profiles: Vec<String>,
    net_class_names: Vec<String>,
    generator_members: BTreeSet<Kiid>,
    size_choice: RefCell<SizeChoice>,
    changes: RefCell<BoardChanges>,
    generator: Option<RefCell<GeneratorChanges>>,
    preview: RefCell<Preview>,
    overlay: RefCell<commit::Overlay>,
}

impl<'b> KicadIface<'b> {
    pub fn new(
        board: &'b Board,
        rules: &'b BoardRules,
        project: Option<&ProjectFile>,
        use_connected_track_width: bool,
    ) -> Result<KicadIface<'b>, KicadIfaceError> {
        if let Some(message) = blocks_route(&board.unread()) {
            return Err(KicadIfaceError::Unread(message));
        }
        let net_class_names = board.nets.iter().map(|name| rules.net_settings().effective_net_class(name).name()).collect();
        let length_span = crate::router::pns_counters::span(crate::router::pns_counters::Counter::NsLength);
        let mut length = LengthDelayCalculation::new(length::length_board(board, rules.design()));
        if let Some(project) = project {
            length.synchronize_tuning_profile_properties(&read_tuning_profiles(project));
        }
        drop(length_span);
        let resolver_span = crate::router::pns_counters::span(crate::router::pns_counters::Counter::NsResolver);
        let resolver = PcbnewRuleResolver::new(rules, board);
        drop(resolver_span);
        Ok(KicadIface {
            board,
            rules,
            resolver,
            start_layer: Cell::new(-1),
            length,
            tuning_items: std::cell::OnceCell::new(),
            project_net_classes: project.map(|p| p.net_settings().classes.clone()).unwrap_or_default(),
            time_domain_profiles: project
                .map(|p| read_tuning_profiles(p).into_iter().filter(|profile| profile.enable_time_domain_tuning).map(|profile| profile.profile_name).collect())
                .unwrap_or_default(),
            net_class_names,
            generator_members: board.generators.iter().flat_map(|g| g.members.iter().copied()).collect(),
            size_choice: RefCell::new(SizeChoice::new(project, use_connected_track_width)),
            changes: RefCell::default(),
            generator: None,
            preview: RefCell::default(),
            overlay: RefCell::default(),
        })
    }

    pub fn into_generator(mut self, in_edit: Kiid) -> KicadIface<'b> {
        let members = self.board.generators.iter().filter(|g| g.uuid != in_edit).flat_map(|g| g.members.iter().copied());
        self.generator_members = members.collect();
        self.generator = Some(RefCell::default());
        self
    }

    pub fn generator_changes(&self) -> std::cell::Ref<'_, GeneratorChanges> {
        self.generator.as_ref().expect("a generator adapter").borrow()
    }

    pub fn clear_generator_changes(&self) {
        *self.generator.as_ref().expect("a generator adapter").borrow_mut() = GeneratorChanges::default();
    }

    pub fn size_choice(&self) -> std::cell::RefMut<'_, SizeChoice> {
        self.size_choice.borrow_mut()
    }

    pub fn set_start_layer_from_pns(&self, layer: i32) {
        self.start_layer.set(layer);
    }

    pub fn set_start_layer_from_pcbnew(&self, layer: PcbLayerId) {
        self.start_layer.set(self.pns_layer(layer));
    }

    pub fn design_settings(&self) -> &BoardDesignSettings {
        self.rules.design()
    }

    pub fn board(&self) -> &'b Board {
        self.board
    }

    pub fn rules(&self) -> &'b BoardRules {
        self.rules
    }

    pub fn has_commits(&self) -> bool {
        !self.changes.borrow().committed.is_empty()
    }

    pub fn take_commits(&self) -> Vec<Vec<BoardChange>> {
        std::mem::take(&mut self.changes.borrow_mut().committed)
    }

    fn copper_layer_count(&self) -> i32 {
        self.board.copper_layer_count
    }

    fn pns_layer(&self, layer: PcbLayerId) -> i32 {
        pns_layer_from_board(self.copper_layer_count(), layer.0)
    }

    fn set_layers_from_pcbnew(&self, start: PcbLayerId, end: PcbLayerId) -> PnsLayerRange {
        PnsLayerRange::new(self.pns_layer(start), self.pns_layer(end))
    }

    fn board_id(&self, uuid: Kiid) -> Option<BoardId> {
        self.resolver.item_of(uuid)
    }

    pub fn min_clearance(&self) -> i32 {
        self.rules.design().min_clearance
    }

    pub fn hole_to_hole_min(&self) -> i32 {
        self.rules.design().hole_to_hole_min
    }

    fn flashing_parent(&self, item: ItemRef<'_>) -> Option<CnItemRef> {
        let uuid = item.parent()?.uuid;
        let id = self.rules.appended_track(uuid).map(BoardId::Track).or_else(|| self.board_id(uuid))?;
        match id {
            BoardId::Pad { footprint, pad } => Some(CnItemRef::Pad { footprint, pad }),
            BoardId::Track(index) if self.rules.is_via(index) => Some(CnItemRef::Track(index)),
            _ => None,
        }
    }

    fn flash_layer(&self, parent: CnItemRef, layer: i32) -> bool {
        self.rules.flash_layer(parent, PcbLayerId(layer))
    }
}

impl RouterIface for KicadIface<'_> {
    fn sync_world(&self, world: &mut World<'_>, node: NodeId) {
        self.sync(world, node);
    }

    fn add_item(&self, item: ItemRef<'_>) -> Option<BoardItemRef> {
        self.record_add(item)
    }

    fn update_item(&self, item: ItemRef<'_>) {
        self.record_update(item);
    }

    fn remove_item(&self, item: ItemRef<'_>) {
        self.record_remove(item);
    }

    fn is_any_layer_visible(&self, _layer: &PnsLayerRange) -> bool {
        true
    }

    fn is_item_visible(&self, _item: ItemRef<'_>) -> bool {
        true
    }

    fn is_flashed_on_layer(&self, item: ItemRef<'_>, layer: i32) -> bool {
        if layer < 0 {
            return true;
        }
        if let Some(parent) = self.flashing_parent(item) {
            return self.flash_layer(parent, self.get_board_layer_from_pns_layer(layer));
        }
        if let Some(via) = item.as_via() {
            return via.connects_layer(layer);
        }
        item.layers().overlaps_layer(layer)
    }

    fn is_flashed_on_layer_range(&self, item: ItemRef<'_>, layer: &PnsLayerRange) -> bool {
        let test = item.layers().intersection(layer);

        if let Some(parent) = self.flashing_parent(item) {
            return (test.start()..=test.end()).any(|l| self.flash_layer(parent, self.get_board_layer_from_pns_layer(l)));
        }

        if let Some(via) = item.as_via() {
            return (test.start()..=test.end()).any(|l| via.connects_layer(l));
        }

        test.start() <= test.end()
    }

    fn is_pns_copper_layer(&self, pns_layer: i32) -> bool {
        PcbLayerId(self.get_board_layer_from_pns_layer(pns_layer)).is_copper()
    }

    fn display_item(&self, item: ItemRef<'_>, clearance: i32, edit: bool, flags: i32) {
        self.record_display(item, clearance, edit, flags);
    }

    fn display_path_line(&self, _line: &ShapeLineChain, _importance: i32) {}

    fn display_ratline(&self, _ratline: &ShapeLineChain, _net: NetHandle) {}

    fn hide_item(&self, item: ItemRef<'_>) {
        self.record_hide(item);
    }

    fn commit(&self) {
        self.record_commit();
    }

    fn import_sizes(
        &self,
        world: &World<'_>,
        sizes: &mut SizesSettings,
        start_item: Option<ItemRef<'_>>,
        _net: NetHandle,
        start_position: V2D,
    ) -> bool {
        KicadIface::import_sizes(self, world, sizes, start_item, start_position)
    }

    fn stackup_height(&self, first_layer: i32, second_layer: i32) -> i32 {
        self.pns_stackup_height(first_layer, second_layer)
    }

    fn erase_view(&self) {
        self.record_erase_view();
    }

    fn get_net_code(&self, net: NetHandle) -> i32 {
        net_code(net)
    }

    fn get_net_name(&self, net: NetHandle) -> String {
        self.resolver.net_name(net)
    }

    fn update_net(&self, _net: NetHandle) {}

    fn get_orphaned_net_handle(&self) -> NetHandle {
        NetHandle(1)
    }

    fn get_rule_resolver(&self) -> Option<&dyn RuleResolver> {
        Some(&self.resolver)
    }

    fn get_debug_decorator(&self) -> Option<&dyn DebugDecorator> {
        None
    }

    fn calculate_routed_path_length(
        &self,
        world: &World<'_>,
        line: &ItemSet,
        start_pad: Option<&Solid>,
        end_pad: Option<&Solid>,
        net_class: Option<&str>,
    ) -> i64 {
        self.routed_path_length(world, line, start_pad, end_pad, net_class)
    }

    fn calculate_routed_path_delay(
        &self,
        world: &World<'_>,
        line: &ItemSet,
        start_pad: Option<&Solid>,
        end_pad: Option<&Solid>,
        net_class: Option<&str>,
    ) -> i64 {
        self.routed_path_delay(world, line, start_pad, end_pad, net_class)
    }

    fn calculate_length_for_delay(
        &self,
        desired_delay: i64,
        width: i32,
        is_diff_pair_coupled: bool,
        diff_pair_coupling_gap: i32,
        pns_layer: i32,
        net_class: Option<&str>,
    ) -> i64 {
        self.length_for_delay(desired_delay, width, is_diff_pair_coupled, diff_pair_coupling_gap, pns_layer, net_class)
    }

    fn calculate_delay_for_shape_line_chain(
        &self,
        shape: &ShapeLineChain,
        width: i32,
        is_diff_pair_coupled: bool,
        diff_pair_coupling_gap: i32,
        pns_layer: i32,
        net_class: Option<&str>,
    ) -> i64 {
        self.delay_for_shape_line_chain(shape, width, is_diff_pair_coupled, diff_pair_coupling_gap, pns_layer, net_class)
    }

    fn get_effective_net_class(&self, item: &BoardItemRef) -> Option<String> {
        self.effective_net_class_name(item)
    }

    fn tuning_board_items(&self) -> &TuningBoardItems {
        self.tuning_items()
    }

    fn get_board_layer_from_pns_layer(&self, layer: i32) -> i32 {
        board_layer_from_pns(self.copper_layer_count(), layer)
    }

    fn get_pns_layer_from_board_layer(&self, layer: i32) -> i32 {
        pns_layer_from_board(self.copper_layer_count(), layer)
    }

    fn get_zone_name(&self, zone: &BoardItemRef) -> String {
        let zones = self.board.zones.iter().map(|zone| &**zone).chain(self.board.footprints.iter().flat_map(|fp| fp.zones.iter()));
        zones.into_iter().find(|z| z.uuid == zone.uuid).map_or_else(String::new, |z| z.name.clone())
    }
}
