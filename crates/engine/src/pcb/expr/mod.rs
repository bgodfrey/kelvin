// Port of KiCad 10.0.8 pcbnew/pcbexpr_evaluator.h and pcbnew/pcbexpr_evaluator.cpp (PCBEXPR_CONTEXT, the board
// side of rule expressions) and pcbnew/drc/drc_rule_condition.cpp (EvaluateFor).

pub mod functions;
pub mod item;
pub mod memo;
pub mod resolver;
pub mod sharded;
#[cfg(test)]
mod tests;

use crate::pcb::board::indices;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use rayon::prelude::*;

use crate::libeval::drc_rule::{DrcRuleCondition, ExprHost};
use crate::libeval::units::wild_compare_string;
use crate::geom::rtree::RTree;
use crate::geom::shape::Shape;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::kiid::Kiid;
use crate::libeval::vm::{Context, EnvFamily, Resolver};

use super::board::Board;
use super::component_class::ComponentClass;
use super::connectivity::from_to_cache::{FromToCache, FtPath};
use super::connectivity::ConnectivityData;
use super::design_settings::BoardDesignSettings;
use super::drc::geometry::Courtyard;
use super::drc::item_props::NetTieCache;
use super::drc::provider::cn_item;
use super::item::{PCB_TRACE_T, PCB_ZONE_T};
use super::layer::{Lset, PcbLayerId, F_CU, PCB_LAYER_ID_COUNT};
use super::net_settings::NetSettings;
use super::netclass::NetClass;
use super::pad_geom::PadShapes;
use super::zone::TeardropType;

use item::ItemId;

pub struct LayerChoices(Vec<(String, PcbLayerId)>);

impl LayerChoices {
    pub fn new(board: &Board) -> LayerChoices {
        let mut choices = Vec::new();
        for id in 0..PCB_LAYER_ID_COUNT {
            let layer = PcbLayerId(id);
            choices.push((layer.name(), layer));
            choices.push((board.layer_name(layer), layer));
        }
        LayerChoices(choices)
    }

    pub fn matching(&self, pattern: &str) -> Lset {
        let mut mask = Lset::EMPTY;
        for (name, layer) in &self.0 {
            if wild_compare_string(pattern, name, true) {
                mask.set(*layer);
            }
        }
        mask
    }

    pub fn any_match(&self, pattern: &str) -> bool {
        self.0.iter().any(|(name, _)| wild_compare_string(pattern, name, true))
    }

    pub fn names(&self) -> impl Iterator<Item = (String, i32)> + '_ {
        self.0.iter().map(|(name, layer)| (name.clone(), layer.0))
    }

    pub fn layer_id(&self, name: &str) -> Option<PcbLayerId> {
        self.0.iter().find(|(n, _)| n == name).map(|(_, layer)| *layer)
    }
}

pub struct ExprBoard<'a> {
    pub board: &'a Board,
    pub(crate) zone_names: Option<&'a HashMap<String, Vec<ItemId>>>,
    pub(crate) zone_name_index: OnceLock<HashMap<String, Vec<ItemId>>>,
    pub design: &'a BoardDesignSettings,
    pub net_settings: &'a NetSettings,
    pub connectivity: &'a ConnectivityData,
    pub net_classes: Vec<Arc<NetClass>>,
    default_net_class: Arc<NetClass>,
    pub component_classes: Vec<Arc<ComponentClass>>,
    pub layer_choices: Arc<LayerChoices>,
    pub courtyards: Vec<Arc<Courtyard>>,
    pub(crate) pad_shapes: Vec<Vec<OnceLock<PadShapes>>>,
    pub(crate) zone_outlines: sharded::OnceMap<ItemId, Arc<ShapePolySet>>,
    pub(crate) deflated_outlines: sharded::OnceMap<ItemId, Arc<ShapePolySet>>,
    pub(crate) zone_fills: sharded::OnceMap<(ItemId, PcbLayerId), Arc<ShapePolySet>>,
    pub(crate) net_ties: Vec<OnceLock<NetTieCache>>,
    pub(crate) memo: memo::FunctionMemo,
    pub(crate) courtyard_index: OnceLock<RTree<u32, i32>>,
    items_by_uuid: OnceLock<HashMap<Kiid, ItemId>>,
    item_layers: OnceLock<Arc<ItemLayers>>,
    hidden_zones: Vec<bool>,
    from_to: Mutex<Option<FromToCache>>,
    track_mask_margins: RwLock<HashMap<ItemId, i32>>,
    transient_tracks_from: usize,
    pub untriangulated_teardrops: bool,
}

pub struct ItemLayers {
    pub tracks: Vec<Lset>,
    pub drawings: Vec<Lset>,
    pub zones: Vec<Lset>,
    pub footprints: Vec<Arc<FootprintLayers>>,
}

pub struct FootprintLayers {
    pub fields: Vec<Lset>,
    pub pads: Vec<Lset>,
    pub drawings: Vec<Lset>,
    pub zones: Vec<Lset>,
}

pub struct ExprState {
    net_classes: Vec<Arc<NetClass>>,
    default_net_class: Arc<NetClass>,
    component_classes: Vec<Arc<ComponentClass>>,
    layer_choices: Arc<LayerChoices>,
    courtyards: Vec<Arc<Courtyard>>,
    pad_shapes: Vec<Vec<OnceLock<PadShapes>>>,
    zone_outlines: sharded::OnceMap<ItemId, Arc<ShapePolySet>>,
    deflated_outlines: sharded::OnceMap<ItemId, Arc<ShapePolySet>>,
    zone_fills: sharded::OnceMap<(ItemId, PcbLayerId), Arc<ShapePolySet>>,
    net_ties: Vec<OnceLock<NetTieCache>>,
    memo: memo::FunctionMemo,
    courtyard_index: OnceLock<RTree<u32, i32>>,
    items_by_uuid: OnceLock<HashMap<Kiid, ItemId>>,
    transient_tracks_from: usize,
    from_to: Mutex<Option<FromToCache>>,
    track_mask_margins: RwLock<HashMap<ItemId, i32>>,
}

impl ExprState {
    pub(crate) fn invalidate_track_caches(&mut self, modified: bool) {
        self.items_by_uuid = OnceLock::new();
        if modified {
            self.memo = memo::FunctionMemo::default();
        }
    }
}

impl<'a> ExprBoard<'a> {
    pub fn new(
        board: &'a Board,
        design: &'a BoardDesignSettings,
        net_settings: &'a NetSettings,
        connectivity: &'a ConnectivityData,
    ) -> ExprBoard<'a> {
        let courtyards = board.footprints.par_iter().map(|fp| Arc::new(Courtyard::build_for(fp, design.max_error, board.kicad11.is_some()))).collect();
        ExprBoard::with_courtyards(board, design, net_settings, connectivity, courtyards)
    }

    pub fn carrying_courtyards(board: &'a Board, design: &'a BoardDesignSettings, net_settings: &'a NetSettings, connectivity: &'a ConnectivityData, carried: &[Option<Arc<Courtyard>>]) -> ExprBoard<'a> {
        let courtyards = board.footprints.par_iter().enumerate().map(|(index, fp)| carried.get(index).cloned().flatten().unwrap_or_else(|| Arc::new(Courtyard::build_for(fp, design.max_error, board.kicad11.is_some())))).collect();
        ExprBoard::with_courtyards(board, design, net_settings, connectivity, courtyards)
    }

    pub fn with_courtyards(
        board: &'a Board,
        design: &'a BoardDesignSettings,
        net_settings: &'a NetSettings,
        connectivity: &'a ConnectivityData,
        courtyards: Vec<Arc<Courtyard>>,
    ) -> ExprBoard<'a> {
        let net_classes = net_settings.synchronize(&board.nets).into_iter().map(Arc::new).collect();
        ExprBoard {
            board,
            zone_names: None,
            zone_name_index: OnceLock::new(),
            design,
            net_settings,
            connectivity,
            net_classes,
            default_net_class: Arc::new(net_settings.default_net_class.clone()),
            component_classes: board
                .footprints
                .iter()
                .map(|fp| Arc::new(ComponentClass::of(fp.component_classes.iter().map(String::as_str))))
                .collect(),
            layer_choices: Arc::new(LayerChoices::new(board)),
            courtyards,
            pad_shapes: board.footprints.iter().map(|fp| fp.pads.iter().map(|_| OnceLock::new()).collect()).collect(),
            zone_outlines: Default::default(),
            deflated_outlines: Default::default(),
            zone_fills: Default::default(),
            net_ties: board.footprints.iter().map(|_| OnceLock::new()).collect(),
            memo: Default::default(),
            courtyard_index: OnceLock::new(),
            items_by_uuid: OnceLock::new(),
            item_layers: OnceLock::new(),
            hidden_zones: Vec::new(),
            transient_tracks_from: usize::MAX,
            untriangulated_teardrops: false,
            from_to: Default::default(),
            track_mask_margins: Default::default(),
        }
    }

    pub fn set_transient_tracks_from(&mut self, index: usize) {
        self.transient_tracks_from = index;
    }

    pub fn is_transient(&self, item: ItemId) -> bool {
        matches!(item, ItemId::Track(index) if index as usize >= self.transient_tracks_from)
    }

    pub fn into_state(self) -> ExprState {
        ExprState {
            net_classes: self.net_classes,
            default_net_class: self.default_net_class,
            component_classes: self.component_classes,
            layer_choices: self.layer_choices,
            courtyards: self.courtyards,
            pad_shapes: self.pad_shapes,
            zone_outlines: self.zone_outlines,
            deflated_outlines: self.deflated_outlines,
            zone_fills: self.zone_fills,
            net_ties: self.net_ties,
            memo: self.memo,
            courtyard_index: self.courtyard_index,
            items_by_uuid: self.items_by_uuid,
            transient_tracks_from: self.transient_tracks_from,
            from_to: self.from_to,
            track_mask_margins: self.track_mask_margins,
        }
    }

    pub fn with_state(
        board: &'a Board,
        design: &'a BoardDesignSettings,
        net_settings: &'a NetSettings,
        connectivity: &'a ConnectivityData,
        state: ExprState,
    ) -> ExprBoard<'a> {
        ExprBoard {
            board,
            zone_names: None,
            zone_name_index: OnceLock::new(),
            design,
            net_settings,
            connectivity,
            net_classes: state.net_classes,
            default_net_class: state.default_net_class,
            component_classes: state.component_classes,
            layer_choices: state.layer_choices,
            courtyards: state.courtyards,
            pad_shapes: state.pad_shapes,
            zone_outlines: state.zone_outlines,
            deflated_outlines: state.deflated_outlines,
            zone_fills: state.zone_fills,
            net_ties: state.net_ties,
            memo: state.memo,
            courtyard_index: state.courtyard_index,
            items_by_uuid: state.items_by_uuid,
            item_layers: OnceLock::new(),
            hidden_zones: Vec::new(),
            transient_tracks_from: state.transient_tracks_from,
            untriangulated_teardrops: false,
            from_to: state.from_to,
            track_mask_margins: state.track_mask_margins,
        }
    }

    pub fn footprint_changed(&mut self, index: usize, courtyard: Courtyard) {
        let in_footprint = |item: &ItemId| item.parent_footprint() == Some(index);
        self.courtyards[index] = Arc::new(courtyard);
        self.pad_shapes[index] = self.board.footprints[index].pads.iter().map(|_| OnceLock::new()).collect();
        self.net_ties[index] = OnceLock::new();
        self.courtyard_index = OnceLock::new();
        self.item_layers = OnceLock::new();
        self.memo = memo::FunctionMemo::default();
        self.zone_outlines.retain(|item| !in_footprint(item));
        self.deflated_outlines.retain(|item| !in_footprint(item));
        self.zone_fills.retain(|(item, _)| !in_footprint(item));
    }

    pub fn set_track_mask_margins(&self, margins: HashMap<ItemId, i32>) {
        *self.track_mask_margins.write().expect("the lock is not poisoned") = margins;
    }

    pub fn track_mask_margin(&self, item: ItemId) -> Option<i32> {
        self.track_mask_margins.read().expect("the lock is not poisoned").get(&item).copied()
    }

    pub fn rebuild_from_to_cache(&self) {
        let mut cache = FromToCache::default();
        cache.rebuild(self.board);
        *self.from_to.lock().expect("the lock is not poisoned") = Some(cache);
    }

    pub(crate) fn cached_paths(&mut self, net: i32) -> impl Iterator<Item = &mut FtPath> {
        self.from_to.get_mut().expect("the lock is not poisoned").iter_mut().flat_map(move |cache| cache.paths_mut(net))
    }

    pub fn plan_from_to_paths(&self) {
        let mut cache = FromToCache::default();
        cache.rebuild(self.board);
        cache.take_nets_as_routed();
        *self.from_to.lock().expect("the lock is not poisoned") = Some(cache);
    }

    pub fn is_on_from_to_path(&self, item: ItemId, from: &str, to: &str) -> bool {
        let Some(item) = cn_item(item) else { return false };
        FromToCache::is_on_from_to_path(&self.from_to, self.board, self.connectivity, item, from, to)
    }

    pub fn hide_zones(&mut self, hidden: Vec<bool>) {
        self.hidden_zones = hidden;
        self.item_layers = OnceLock::new();
    }

    pub fn zone_hidden(&self, index: usize) -> bool {
        self.hidden_zones.get(index).copied().unwrap_or(false)
    }

    pub(crate) fn item_layers(&self) -> &ItemLayers {
        self.item_layers.get_or_init(|| Arc::new(self.layers_of(None, &[], &[])))
    }

    pub fn shared_item_layers(&self) -> Arc<ItemLayers> {
        self.item_layers();
        self.item_layers.get().expect("the item layers are built").clone()
    }

    pub fn carry_item_layers(&self, previous: &ItemLayers, same_drawings: bool, tracks: &[usize], footprints: &[usize]) {
        let board = self.board;
        if previous.tracks.len() == board.tracks.len() && previous.footprints.len() == board.footprints.len() && (!same_drawings || previous.drawings.len() == board.drawings.len()) {
            let _ = self.item_layers.set(Arc::new(self.layers_of(Some((previous, same_drawings)), tracks, footprints)));
        }
    }

    fn layers_of(&self, previous: Option<(&ItemLayers, bool)>, tracks: &[usize], footprints: &[usize]) -> ItemLayers {
        let board = self.board;
        let sets = |count: usize, item: &dyn Fn(u32) -> ItemId| -> Vec<Lset> { (0..count as u32).map(|index| item(index).layer_set(board)).collect() };
        let footprint_layers = |footprint: u32| {
            let fp = board.footprint(footprint);
            Arc::new(FootprintLayers {
                fields: sets(fp.fields.len(), &|field| ItemId::Field { footprint, field }),
                pads: sets(fp.pads.len(), &|pad| ItemId::Pad { footprint, pad }),
                drawings: sets(fp.drawings.len(), &|drawing| ItemId::FpDrawing { footprint, drawing }),
                zones: sets(fp.zones.len(), &|zone| ItemId::FpZone { footprint, zone }),
            })
        };
        let zones = (0..board.zones.len()).map(|index| if self.zone_hidden(index) { Lset::EMPTY } else { ItemId::Zone(index as u32).layer_set(board) }).collect();
        match previous {
            Some((previous, same_drawings)) => {
                let mut layers = ItemLayers {
                    tracks: previous.tracks.clone(),
                    drawings: if same_drawings { previous.drawings.clone() } else { sets(board.drawings.len(), &ItemId::Drawing) },
                    zones,
                    footprints: previous.footprints.clone(),
                };
                for &index in tracks {
                    layers.tracks[index] = ItemId::Track(index as u32).layer_set(board);
                }
                for &index in footprints {
                    layers.footprints[index] = footprint_layers(index as u32);
                }
                layers
            }
            None => ItemLayers {
                tracks: sets(board.tracks.len(), &ItemId::Track),
                drawings: sets(board.drawings.len(), &ItemId::Drawing),
                zones,
                footprints: indices(&board.footprints).map(footprint_layers).collect(),
            },
        }
    }

    pub fn item_by_uuid(&self, uuid: &Kiid) -> Option<ItemId> {
        let map = self.items_by_uuid.get_or_init(|| {
            let mut map = HashMap::new();
            let mut keep_last = |item: ItemId| {
                map.insert(item.uuid(self.board), item);
            };
            (0..self.board.footprints.len()).for_each(|index| item::each_footprint_item(self.board, index, &mut keep_last));
            item::each_board_item(self.board, &mut keep_last);
            map
        });
        map.get(uuid).copied()
    }

    pub(crate) fn net_chain(&self, net: i32) -> Option<&str> {
        self.board.kicad11.as_ref()?.net_chains.get(self.board.net_name(net)).map(String::as_str).filter(|name| !name.is_empty())
    }

    pub fn effective_net_class(&self, item: ItemId) -> &Arc<NetClass> {
        item.net(self.board).and_then(|code| self.net_classes.get(usize::try_from(code).ok()?)).unwrap_or(&self.default_net_class)
    }

    pub fn set_component_classes(&mut self, classes: Vec<ComponentClass>) {
        self.component_classes = classes.into_iter().map(Arc::new).collect();
    }

    pub fn component_class(&self, footprint: usize) -> Arc<ComponentClass> {
        self.component_classes[footprint].clone()
    }

    pub fn drc_epsilon(&self) -> i32 {
        500
    }
}

pub struct PcbExpr;

impl EnvFamily for PcbExpr {
    type Env<'a> = PcbExprEnv<'a>;
}

#[derive(Clone)]
pub enum Proxy {
    Hole(ItemId),
    ThinEdge(Vec<(ItemId, Arc<Shape>)>),
}

pub struct PcbExprEnv<'a> {
    pub board: Option<&'a ExprBoard<'a>>,
    pub items: [Option<ItemId>; 2],
    pub layer: PcbLayerId,
    pub constraint: i32,
    pub type_overrides: [Option<(ItemId, i32)>; 2],
    pub proxy: Option<Proxy>,
}

impl<'a> PcbExprEnv<'a> {
    pub fn new(board: Option<&'a ExprBoard<'a>>, constraint: i32, layer: PcbLayerId) -> PcbExprEnv<'a> {
        PcbExprEnv { board, items: [None, None], layer, constraint, type_overrides: [None, None], proxy: None }
    }

    pub fn is_hole_proxy(&self, item: ItemId) -> bool {
        matches!(self.proxy, Some(Proxy::Hole(hole)) if hole == item)
    }

    pub fn thin_edge(&self, item: ItemId) -> Option<Arc<Shape>> {
        match &self.proxy {
            Some(Proxy::ThinEdge(replaced)) => replaced.iter().find(|(replaced, _)| *replaced == item).map(|(_, shape)| shape.clone()),
            _ => None,
        }
    }

    pub fn item(&self, index: usize) -> Option<ItemId> {
        self.items[index]
    }

    pub fn effective_type(&self, item: ItemId, board: &Board) -> i32 {
        self.type_overrides
            .iter()
            .flatten()
            .find(|(overridden, _)| *overridden == item)
            .map_or_else(|| item.kicad_type(board), |(_, ty)| *ty)
    }
}

pub type PcbContext<'a> = Context<'a, PcbExpr>;

pub struct PcbExprHost;

impl ExprHost<PcbExpr> for PcbExprHost {
    fn resolver(&self) -> Box<dyn Resolver<PcbExpr>> {
        Box::new(resolver::PcbUcode::default())
    }

    fn preflight_env(&self) -> PcbExprEnv<'_> {
        PcbExprEnv::new(None, 0, F_CU)
    }
}

fn is_teardrop_area(board: &Board, item: ItemId) -> bool {
    match item.view(board) {
        crate::properties::ItemRef::Zone(zone) => zone.teardrop_type != TeardropType::None,
        _ => false,
    }
}

pub fn evaluate_for(
    condition: &DrcRuleCondition<PcbExpr>,
    board: &ExprBoard,
    a: Option<ItemId>,
    b: Option<ItemId>,
    constraint: i32,
    layer: PcbLayerId,
    proxy: Option<&Proxy>,
) -> bool {
    evaluate_condition(condition, board, a, b, constraint, layer, proxy, None, true)
}

pub fn evaluate_for_report(
    condition: &DrcRuleCondition<PcbExpr>,
    board: &ExprBoard,
    a: Option<ItemId>,
    b: Option<ItemId>,
    constraint: i32,
    layer: PcbLayerId,
    proxy: Option<&Proxy>,
    report: &mut Vec<String>,
) -> bool {
    if condition.expression().is_empty() {
        return true;
    }
    if condition.ucode().is_none() {
        report.push("ERROR in expression.".to_string());
        return false;
    }
    let errors = Arc::new(Mutex::new(Vec::new()));
    let matched = evaluate_condition(condition, board, a, b, constraint, layer, proxy, Some(errors.clone()), true);
    report.append(&mut errors.lock().expect("the lock is not poisoned"));
    matched
}

pub(crate) fn matches_in_order(condition: &DrcRuleCondition<PcbExpr>, board: &ExprBoard, a: ItemId, b: ItemId, constraint: i32, layer: PcbLayerId) -> bool {
    evaluate_condition(condition, board, Some(a), Some(b), constraint, layer, None, None, false)
}

fn evaluate_condition(
    condition: &DrcRuleCondition<PcbExpr>,
    board: &ExprBoard,
    a: Option<ItemId>,
    b: Option<ItemId>,
    constraint: i32,
    layer: PcbLayerId,
    proxy: Option<&Proxy>,
    errors: Option<Arc<Mutex<Vec<String>>>>,
    symmetric: bool,
) -> bool {
    if condition.expression().is_empty() {
        return true;
    }
    let Some(ucode) = condition.ucode() else { return false };
    let mut env = PcbExprEnv::new(Some(board), constraint, layer);
    for (slot, item) in [a, b].into_iter().enumerate() {
        if let Some(item) = item.filter(|&item| item.kicad_type(board.board) == PCB_ZONE_T && is_teardrop_area(board.board, item)) {
            env.type_overrides[slot] = Some((item, PCB_TRACE_T));
        }
    }
    env.items = [a, b];
    env.proxy = proxy.cloned();
    let mut ctx = Context::new(env);
    if let Some(errors) = errors {
        ctx.set_error_callback(Box::new(move |message, _| errors.lock().expect("the lock is not poisoned").push(format!("ERROR: {message}"))));
    }
    if ucode.run(&mut ctx).as_double() != 0.0 {
        return true;
    }
    if symmetric && b.is_some() {
        ctx.env.items = [b, a];
        ctx.reset();
        if ucode.run(&mut ctx).as_double() != 0.0 {
            return true;
        }
    }
    false
}
