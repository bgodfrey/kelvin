// Port of KiCad 10.0.8 pcbnew/router/pns_kicad_iface.cpp (StackupHeight, CalculateRoutedPathLength, CalculateRoutedPathDelay, CalculateLengthForDelay, CalculateDelayForShapeLineChain, getLengthDelayCalculationItems), pcbnew/length_delay_calculation/length_delay_calculation.cpp (GetLengthCalculationItem) and length_delay_calculation_item.cpp (CalculateViaLayers).

use std::collections::BTreeMap;

use crate::geom::shape::ErrorLoc;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{Item as BoardItem, ItemRef as BoardItemIndex};
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::{PCB_ARC_T, PCB_TRACE_T};
use crate::pcb::item_polygons::pad_effective_polygon;
use crate::pcb::layer::{Lset, PcbLayerId, F_CU, UNDEFINED_LAYER};
use crate::pcb::length_delay::length_delay_calculation::{LengthBoard, LengthDelayCalculation, PathOptimisations};
use crate::pcb::length_delay::length_delay_calculation_item::{LengthDelayCalculationItem, LengthPad, LengthVia};
use crate::pcb::length_delay::tuning_profile_parameters_user_defined::TuningProfileGeometryContext;
use crate::pcb::pad::Pad;
use crate::pcb::track::{BoardTrack, Via as PcbVia};
use crate::project::project_file::NetClass as ProjectNetClass;

use super::super::pns_item::{BoardItemRef, VIA_T};
use super::super::pns_itemset::ItemSet;
use super::super::pns_node::World;
use super::super::pns_router::RouterIface;
use super::super::pns_solid::Solid;
use super::super::pns_topology_dp::TuningBoardItems;
use super::{net_code, KicadIface};

const ROUTED_PATH_OPTIMISATIONS: PathOptimisations =
    PathOptimisations { optimise_vias: false, merge_tracks: false, optimise_traces_in_pads: false, infer_via_in_pad: true };

pub fn length_board(board: &Board, design: &BoardDesignSettings) -> LengthBoard {
    LengthBoard {
        use_height_for_length_calcs: design.use_height_for_length_calcs,
        has_stackup: board.design.has_stackup,
        stackup: board.design.stackup.clone(),
        enabled_layers: board.enabled_layers,
        copper_layer_count: board.copper_layer_count,
        board_thickness: board.design.board_thickness,
    }
}

fn length_pad(board: &Board, footprint: &Footprint, pad: &Pad, max_error: i32) -> LengthPad {
    let polygon = pad_effective_polygon(pad, F_CU, max_error, ErrorLoc::Inside);
    let copper = board.enabled_layers.cu_stack();

    LengthPad {
        position: pad.pos,
        effective_polygons: copper.iter().map(|&layer| (layer, polygon.clone())).collect(),
        flashed_layers: Lset::of(&copper.iter().copied().filter(|&layer| pad.padstack.layer_set.contains(layer)).collect::<Vec<_>>()),
        layer_set: pad.padstack.layer_set,
        attribute: pad.attribute,
        footprint_layer: footprint.layer,
        pad_to_die_length: pad.pad_to_die_length,
        pad_to_die_delay: pad.pad_to_die_delay,
    }
}

pub(super) fn length_via(board: &Board, via: &PcbVia, connected_pad: Option<LengthPad>) -> LengthVia {
    let start = via.padstack.drill.start;
    let end = via.padstack.drill.end;
    let diameter = via.padstack.copper_layer(F_CU).shape.size.x;
    let copper = via.layer_set(board.copper_layer_count, false, false).cu_stack();

    LengthVia {
        position: via.pos,
        layer: start,
        start_layer: start,
        end_layer: end,
        top_layer: start,
        bottom_layer: end,
        flashed_shapes: copper.into_iter().map(|layer| (layer, ShapeCircle::new(via.pos, diameter / 2))).collect(),
        unique_layer_widths: vec![diameter],
        connected_pad,
    }
}

pub fn tuning_board_items(board: &Board, connectivity: Option<&ConnectivityData>, max_error: i32) -> TuningBoardItems {
    crate::router::pns_counters::bump(crate::router::pns_counters::Counter::TuningItemsBuilt);
    let mut items = TuningBoardItems { pads: BTreeMap::new(), vias: BTreeMap::new() };

    for footprint in &board.footprints {
        for pad in &footprint.pads {
            items.pads.insert(pad.uuid, length_pad(board, footprint, pad, max_error));
        }
    }

    for (index, track) in board.tracks.iter().enumerate() {
        let BoardTrack::Via(via) = track else { continue };
        let connected_pad = connectivity.and_then(|c| c.connected_pads(BoardItemIndex::Track(index as u32)).into_iter().next()).map(|pad| {
            let BoardItemIndex::Pad { footprint, pad } = pad else { unreachable!("connected pads are pads") };
            let footprint = &board.footprints[footprint as usize];
            length_pad(board, footprint, &footprint.pads[pad as usize], max_error)
        });
        items.vias.insert(via.uuid, length_via(board, via, connected_pad));
    }

    items
}

pub fn timing_items(board: &Board, max_error: i32, items: &[BoardItemIndex]) -> TuningBoardItems {
    let mut found = TuningBoardItems::default();
    for &item in items {
        match (item, board.item(item)) {
            (BoardItemIndex::Pad { footprint, .. }, BoardItem::Pad(pad)) => drop(found.pads.insert(pad.uuid, length_pad(board, &board.footprints[footprint as usize], pad, max_error))),
            (_, BoardItem::Via(via)) => drop(found.vias.insert(via.uuid, length_via(board, via, None))),
            _ => {}
        }
    }
    found
}

impl KicadIface<'_> {
    pub fn length_calculation(&self) -> &LengthDelayCalculation {
        &self.length
    }

    pub fn tuning_items(&self) -> &TuningBoardItems {
        self.tuning_items.get_or_init(|| {
            let mut items = tuning_board_items(self.board, None, self.rules.design().max_error);
            self.committed_vias(&mut items);
            items
        })
    }

    fn project_net_class(&self, name: Option<&str>) -> Option<&ProjectNetClass> {
        let name = name?;
        self.project_net_classes.iter().find(|nc| nc.name == name)
    }

    fn net_class_of_net(&self, net: i32) -> Option<&ProjectNetClass> {
        let name = usize::try_from(net).ok().and_then(|n| self.net_class_names.get(n))?;
        self.project_net_class(Some(name))
    }

    pub fn tuning_profile_time_domain(&self, net: i32) -> Option<bool> {
        let profile = self.net_class_of_net(net)?.tuning_profile.as_deref().filter(|name| !name.is_empty())?;
        Some(self.time_domain_profiles.iter().any(|enabled| enabled == profile))
    }

    pub fn can_calculate_length_for_delay(&self, width: i32, is_diff_pair_coupled: bool, gap: i32, pns_layer: i32, net_class: Option<&str>) -> bool {
        let ctx = self.geometry_context(width, is_diff_pair_coupled, gap, pns_layer, net_class);
        self.length.can_calculate_length_for_delay(&ctx)
    }

    pub fn effective_net_class_name(&self, item: &BoardItemRef) -> Option<String> {
        let net = net_code(item.net?);
        usize::try_from(net).ok().and_then(|n| self.net_class_names.get(n)).cloned()
    }

    fn board_layer(&self, pns_layer: i32) -> PcbLayerId {
        PcbLayerId(self.get_board_layer_from_pns_layer(pns_layer))
    }

    fn get_length_delay_calculation_items(&self, world: &World<'_>, line: &ItemSet, net_class: Option<&str>) -> Vec<LengthDelayCalculationItem<'_>> {
        let net_class = self.project_net_class(net_class);
        let mut length_items = Vec::new();
        let size = line.items.len();

        for idx in 0..size {
            let line_item = line.items[idx].get(world);

            if let Some(l) = line_item.as_line() {
                let mut item = LengthDelayCalculationItem::default();
                item.set_line(l.line.clone());

                let layer = self.board_layer(line_item.layer());
                item.set_layers(layer, UNDEFINED_LAYER);
                item.set_effective_net_class(net_class);

                length_items.push(item);
            } else if line_item.of_kind(VIA_T) && idx > 0 && idx < size - 1 {
                let layer_prev = line.items[idx - 1].get(world).layer();
                let layer_next = line.items[idx + 1].get(world).layer();
                let pcb_layer_prev = self.board_layer(layer_prev);
                let pcb_layer_next = self.board_layer(layer_next);

                if layer_prev != layer_next {
                    let Some(via) = self.tuning_items().pcb_via(line_item.base().source_item) else { continue };
                    let mut item = LengthDelayCalculationItem::default();
                    item.set_via(via);
                    item.set_layers(pcb_layer_prev, pcb_layer_next);
                    item.set_effective_net_class(net_class);
                    length_items.push(item);
                }
            }
        }

        length_items
    }

    fn pad_of(&self, solid: Option<&Solid>) -> Option<&LengthPad> {
        self.tuning_items().pad(solid?.base.parent)
    }

    pub(super) fn routed_path_length(
        &self,
        world: &World<'_>,
        line: &ItemSet,
        start_pad: Option<&Solid>,
        end_pad: Option<&Solid>,
        net_class: Option<&str>,
    ) -> i64 {
        let mut length_items = self.get_length_delay_calculation_items(world, line, net_class);
        self.length.calculate_length(&mut length_items, ROUTED_PATH_OPTIMISATIONS, self.pad_of(start_pad), self.pad_of(end_pad))
    }

    pub(super) fn routed_path_delay(
        &self,
        world: &World<'_>,
        line: &ItemSet,
        start_pad: Option<&Solid>,
        end_pad: Option<&Solid>,
        net_class: Option<&str>,
    ) -> i64 {
        let mut length_items = self.get_length_delay_calculation_items(world, line, net_class);
        self.length.calculate_delay(&mut length_items, ROUTED_PATH_OPTIMISATIONS, self.pad_of(start_pad), self.pad_of(end_pad))
    }

    fn geometry_context(&self, width: i32, is_diff_pair_coupled: bool, gap: i32, pns_layer: i32, net_class: Option<&str>) -> TuningProfileGeometryContext<'_> {
        TuningProfileGeometryContext {
            net_class: self.project_net_class(net_class),
            width: width as i64,
            is_diff_pair_coupled,
            diff_pair_coupling_gap: gap as i64,
            layer: self.board_layer(pns_layer),
        }
    }

    pub(super) fn length_for_delay(
        &self,
        desired_delay: i64,
        width: i32,
        is_diff_pair_coupled: bool,
        gap: i32,
        pns_layer: i32,
        net_class: Option<&str>,
    ) -> i64 {
        let ctx = self.geometry_context(width, is_diff_pair_coupled, gap, pns_layer, net_class);
        self.length.calculate_length_for_delay(desired_delay, &ctx)
    }

    pub(super) fn delay_for_shape_line_chain(
        &self,
        shape: &ShapeLineChain,
        width: i32,
        is_diff_pair_coupled: bool,
        gap: i32,
        pns_layer: i32,
        net_class: Option<&str>,
    ) -> i64 {
        let ctx = self.geometry_context(width, is_diff_pair_coupled, gap, pns_layer, net_class);
        self.length.calculate_propagation_delay_for_shape_line_chain(shape, &ctx)
    }

    pub(super) fn pns_stackup_height(&self, first_layer: i32, second_layer: i32) -> i32 {
        self.length.stackup_height(self.board_layer(first_layer), self.board_layer(second_layer))
    }

    pub fn get_length_calculation_item<'a>(
        &'a self,
        items: &'a TuningBoardItems,
        connectivity: &ConnectivityData,
        board_item: BoardItemIndex,
    ) -> LengthDelayCalculationItem<'a> {
        let net_class = self.net_class_of_net(self.board.item_net(board_item));
        length_calculation_item(self.board, items, connectivity, board_item, net_class)
    }
}

pub fn length_calculation_item<'a>(
    board: &Board,
    items: &'a TuningBoardItems,
    connectivity: &ConnectivityData,
    board_item: BoardItemIndex,
    net_class: Option<&'a ProjectNetClass>,
) -> LengthDelayCalculationItem<'a> {
    let mut item = LengthDelayCalculationItem::default();

    match board.item(board_item) {
        BoardItem::Via(via) => {
            item.set_via(items.vias.get(&via.uuid).expect("every board via has a length record"));
            item.calculate_via_layers(board.enabled_layers, |layer| {
                connectivity.is_connected_on_layer(board, board_item, layer, &[PCB_TRACE_T, PCB_ARC_T])
            });
            item.set_effective_net_class(net_class);
        }
        BoardItem::Track(track) => {
            let chain = match track.mid {
                Some(mid) => {
                    let arc = ShapeArc::from_points(track.start, mid, track.end, track.width, board.kicad11.is_some());
                    ShapeLineChain::from_arc(&arc, false, None)
                }
                None => ShapeLineChain::from_points(&[track.start, track.end], false),
            };
            item.set_line(chain);
            item.set_layers(track.layer, UNDEFINED_LAYER);
            item.set_effective_net_class(net_class);
        }
        BoardItem::Pad(pad) => {
            item.set_pad(items.pads.get(&pad.uuid).expect("every board pad has a length record"));

            let mut first_layer = UNDEFINED_LAYER;
            let mut second_layer = UNDEFINED_LAYER;

            for layer in pad.padstack.layer_set.cu_stack() {
                if first_layer == UNDEFINED_LAYER {
                    first_layer = layer;
                } else {
                    second_layer = layer;
                }
            }

            item.set_layers(first_layer, second_layer);
            item.set_effective_net_class(net_class);
        }
        BoardItem::Zone(_) | BoardItem::Shape(_) => {}
    }

    item
}
