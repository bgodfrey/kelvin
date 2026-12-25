use super::*;

pub(super) fn idle_layer_event(iface: &KicadIface<'_>, state: &mut ToolState, event: LayerEvent) {
    let enabled = Lset::all_cu_mask(iface.board().copper_layer_count);
    let toggled = |state: &ToolState| {
        let pair = state.layer_pairs.current_layer_pair();
        if state.active_layer == pair.layer_a { pair.layer_b } else { pair.layer_a }
    };
    match event {
        LayerEvent::Direct(layer) if enabled.contains(layer) => state.active_layer = layer,
        LayerEvent::Direct(_) => {}
        LayerEvent::Toggle => state.active_layer = toggled(state),
        LayerEvent::Next | LayerEvent::Prev => {
            if let Some(layer) = cycled_layer(enabled, state.active_layer, event == LayerEvent::Next) {
                state.active_layer = layer;
            }
        }
        LayerEvent::Via { .. } => {
            state.start_with_via = true;
            state.active_layer = toggled(state);
        }
    }
}

pub(super) fn cycled_layer(enabled: Lset, current: PcbLayerId, next: bool) -> Option<PcbLayerId> {
    let layers = enabled.ui_order();
    if layers.len() < 2 {
        return None;
    }
    let index = layers.iter().position(|&layer| layer == current).unwrap_or(0);
    let target = if next { (index + 1) % layers.len() } else { (index + layers.len() - 1) % layers.len() };
    Some(layers[target])
}

pub(super) fn start_layer(iface: &KicadIface<'_>, router: &Router<'_>, state: &ToolState) -> PcbLayerId {
    let tl = state.active_layer;
    match state.start_item {
        Some(id) => {
            let layers = router.get_world().item(id).layers();
            if layers.overlaps_layer(iface.get_pns_layer_from_board_layer(tl.0)) {
                tl
            } else {
                PcbLayerId(iface.get_board_layer_from_pns_layer(layers.start()))
            }
        }
        None => tl,
    }
}

pub(super) fn prepare_interactive(iface: &KicadIface<'_>, router: &mut Router<'_>, state: &mut ToolState, start_position: V2) -> Result<(), RouteFailure> {
    let pcb_layer = start_layer(iface, router, state);
    let pns_layer = iface.get_pns_layer_from_board_layer(pcb_layer.0);
    if !pcb_layer.is_copper() {
        return Err(RouteFailure::new("Tracks on Copper layers only.", state.start_snap));
    }
    state.original_active_layer = state.active_layer;
    state.active_layer = pcb_layer;

    let mut sizes = router.sizes().clone();
    iface.set_start_layer_from_pcbnew(pcb_layer);
    iface.size_choice().temp_override_track_width = false;
    let start_item = state.start_item.map(|id| router.get_world().item(id));
    iface.import_sizes(router.get_world(), &mut sizes, start_item, V2D::from(start_position));
    sizes.add_layer_pair(
        iface.get_pns_layer_from_board_layer(state.layer_pairs.current_layer_pair().layer_a.0),
        iface.get_pns_layer_from_board_layer(state.layer_pairs.current_layer_pair().layer_b.0),
    );
    router.update_sizes(&sizes);

    if let Some(net) = state.start_item.map(|id| router.get_world().item(id).net()).filter(|net| !net.is_null()) {
        if router.mode() == RouterMode::RouteDiffPair {
            let coupled = router.get_rule_resolver().map_or(NetHandle::NULL, |resolver| resolver.dp_coupled_net(net));
            state.highlight = if coupled.is_null() { Vec::new() } else { vec![net, coupled] };
        } else {
            state.highlight = vec![net];
        }
    }

    if !router.start_routing(state.start_snap, state.start_item, pns_layer) {
        let failure = RouteFailure::new(router.failure_reason(), state.start_snap);
        state.active_layer = state.original_active_layer;
        state.highlight.clear();
        return Err(failure);
    }
    state.end_item = None;
    state.end_snap = state.start_snap;
    Ok(())
}

pub(super) fn update_end_item(iface: &KicadIface<'_>, router: &Router<'_>, state: &mut ToolState) {
    let nets = router.get_current_nets();
    if router.settings().mode() != PnsMode::MarkObstacles && nets.first().is_none_or(|net| net.is_null()) {
        state.end_item = None;
        state.end_snap = state.mouse;
        return;
    }

    let layer = if router.is_placing_via() { -1 } else { router.get_current_layer() };
    let top_layer = iface.get_pns_layer_from_board_layer(state.active_layer.0);
    let avoid: Vec<ItemId> = state.start_item.into_iter().collect();
    let end_item = nets.iter().find_map(|net| pick_single_item(router, state.mouse, *net, layer, top_layer, false, &avoid));
    if check_snap(router, state, end_item) {
        state.end_item = end_item;
        state.end_snap = snap_to_item(router, end_item, state.mouse);
    } else {
        state.end_item = None;
        state.end_snap = state.mouse;
    }
}

pub(super) fn check_snap(router: &Router<'_>, state: &ToolState, item: Option<ItemId>) -> bool {
    let Some(id) = item else { return false };
    if matches!(router.get_dragger(), Some(DragAlgo::Bundle(_))) {
        return false;
    }
    if state.start_item.is_some() && router.get_state() == RouterState::DragSegment {
        if let Some(DragAlgo::Dragger(dragger)) = router.get_dragger() {
            if dragger.get_original_line().contains_link(id) {
                return false;
            }
        }
    }
    let item = router.get_world().item(id);
    if item.of_kind(VIA_T | SEGMENT_T | ARC_T) {
        router.settings().snap_to_tracks
    } else if item.of_kind(SOLID_T) {
        router.settings().snap_to_pads
    } else {
        false
    }
}

pub(super) fn on_track_via_size_changed(iface: &KicadIface<'_>, router: &mut Router<'_>, state: &mut ToolState) {
    let mut sizes = router.sizes().clone();
    if !router.get_current_nets().is_empty() {
        let start_item = state.start_item.map(|id| router.get_world().item(id));
        iface.import_sizes(router.get_world(), &mut sizes, start_item, V2D::default());
    }
    router.update_sizes(&sizes);
    if router.routing_in_progress() {
        update_end_item(iface, router, state);
        router.move_to(state.end_snap, state.end_item);
    }
}

pub(super) fn switch_layer_on_via_placement(iface: &KicadIface<'_>, router: &mut Router<'_>, state: &mut ToolState) {
    let active_layer = iface.get_pns_layer_from_board_layer(state.active_layer.0);
    let current_layer = router.get_current_layer();
    if current_layer != active_layer {
        router.switch_layer(active_layer);
    }
    let new_layer = router.sizes().paired_layer(current_layer).unwrap_or_else(|| router.sizes().get_layer_top());
    router.switch_layer(new_layer);
    update_sizes_after_router_event(iface, router, new_layer, state.end_snap);
}

pub(super) fn update_sizes_after_router_event(iface: &KicadIface<'_>, router: &mut Router<'_>, target_layer: i32, pos: V2) {
    let nets = router.get_current_nets();
    let mut sizes = router.sizes().clone();
    let bds = iface.design_settings();
    let rules = iface.rules();
    let target = PcbLayerId(iface.get_board_layer_from_pns_layer(target_layer));
    let track_a = ToolItem::Track { layer: target, net: nets.first().map_or(-1, |n| net_code(*n)), pos };
    let (use_net_class_track, use_net_class_diff_pair) = {
        let choice = iface.size_choice();
        (choice.use_net_class_track(), choice.use_net_class_diff_pair())
    };

    let constraint = rules.eval_tool(DrcConstraintType::Clearance, track_a, None, target);
    if constraint.value.min() >= bds.min_clearance {
        sizes.clearance = constraint.value.min();
        sizes.clearance_source = constraint.name.clone();
    } else {
        sizes.clearance = bds.min_clearance;
        sizes.clearance_source = "board minimum clearance".to_string();
    }

    if use_net_class_track || !sizes.track_width_is_explicit {
        let constraint = rules.eval_tool(DrcConstraintType::TrackWidth, track_a, None, target);
        if !constraint.is_null() {
            let width = sizes.track_width;
            if use_net_class_track || width < bds.track_min_width || width < constraint.value.min() || width > constraint.value.max() {
                sizes.track_width = bds.track_min_width.max(constraint.value.opt());
            }
            sizes.width_source = if sizes.track_width == constraint.value.opt() {
                constraint.name.clone()
            } else if sizes.track_width == bds.track_min_width {
                "board minimum track width".to_string()
            } else {
                "existing track".to_string()
            };
        }
    }

    if nets.len() >= 2 && (use_net_class_diff_pair || !sizes.track_width_is_explicit) {
        let track_b = ToolItem::Track { layer: target, net: net_code(nets[1]), pos };
        let constraint = rules.eval_tool(DrcConstraintType::TrackWidth, track_a, Some(track_b), target);
        if !constraint.is_null() {
            let width = sizes.diff_pair_width;
            if use_net_class_diff_pair || width < bds.track_min_width || width < constraint.value.min() || width > constraint.value.max() {
                sizes.diff_pair_width = bds.track_min_width.max(constraint.value.opt());
            }
            sizes.diff_pair_width_source = if sizes.diff_pair_width == constraint.value.opt() {
                constraint.name.clone()
            } else {
                "board minimum track width".to_string()
            };
        }

        let constraint = rules.eval_tool(DrcConstraintType::DiffPairGap, track_a, Some(track_b), target);
        if !constraint.is_null() {
            let gap = sizes.diff_pair_gap;
            if use_net_class_diff_pair || gap < bds.min_clearance || gap < constraint.value.min() || gap > constraint.value.max() {
                sizes.diff_pair_gap = bds.min_clearance.max(constraint.value.opt());
            }
            sizes.diff_pair_gap_source = if sizes.diff_pair_gap == constraint.value.opt() {
                constraint.name.clone()
            } else {
                "board minimum clearance".to_string()
            };
        }
    }

    router.update_sizes(&sizes);
}

pub(super) fn board_via_type(via_type: ViaType) -> BoardViaType {
    match via_type {
        ViaType::Blind => BoardViaType::Blind,
        ViaType::Buried => BoardViaType::Buried,
        ViaType::Microvia => BoardViaType::Micro,
        ViaType::Through | ViaType::NotDefined => BoardViaType::Through,
    }
}

pub(super) fn handle_layer_switch(
    iface: &KicadIface<'_>,
    router: &mut Router<'_>,
    state: &mut ToolState,
    event: LayerEvent,
    force_via: bool,
) -> Result<(), RouteFailure> {
    let board = iface.board();
    let enabled_layers = Lset::all_cu_mask(board.copper_layer_count);
    let mut current_layer = PcbLayerId(iface.get_board_layer_from_pns_layer(router.get_current_layer()));
    let (pair_top, pair_bottom) = (state.layer_pairs.current_layer_pair().layer_a, state.layer_pairs.current_layer_pair().layer_b);

    let mut target_layer = match event {
        LayerEvent::Next | LayerEvent::Prev => match cycled_layer(enabled_layers, current_layer, event == LayerEvent::Next) {
            Some(layer) => Some(layer),
            None => return Ok(()),
        },
        LayerEvent::Toggle => Some(if current_layer == pair_top { pair_bottom } else { pair_top }),
        LayerEvent::Direct(layer) if !enabled_layers.contains(layer) => return Ok(()),
        LayerEvent::Direct(layer) => Some(layer),
        LayerEvent::Via { .. } => None,
    };

    if let Some(target) = target_layer {
        if target == current_layer {
            return Ok(());
        }
        let pns_target = iface.get_pns_layer_from_board_layer(target.0);
        if !force_via && router.switch_layer(pns_target) {
            update_end_item(iface, router, state);
            update_sizes_after_router_event(iface, router, pns_target, state.end_snap);
            router.move_to(state.end_snap, state.end_item);
            return Ok(());
        }
    }

    let bds = iface.design_settings();
    let mut sizes = router.sizes().clone();
    let mut via_type = ViaType::Through;

    if let (None, LayerEvent::Via { via_type: event_type, select_layer }) = (target_layer, event) {
        via_type = event_type;
        if let Some(selected) = select_layer {
            if !selected.is_copper() || (via_type != ViaType::Through && selected == current_layer) {
                return Ok(());
            }
            target_layer = Some(selected);
        }
    }

    sizes.clear_layer_pairs();

    if via_type != ViaType::Through
        && matches!(target_layer, Some(target) if (target == B_CU && current_layer == F_CU) || (target == F_CU && current_layer == B_CU))
    {
        via_type = ViaType::Through;
    }

    let target_layer = match target_layer {
        Some(target) => target,
        None if via_type == ViaType::Through => match router.get_nearest_ratnest_anchor() {
            None => {
                current_layer = pair_top;
                pair_bottom
            }
            Some((_, other_end_layers, other_end_item)) => {
                let other_end_layer = PcbLayerId(iface.get_board_layer_from_pns_layer(other_end_layers.start()));
                let paired_layer = router.sizes().paired_layer(router.get_current_layer());
                let all_copper_layers =
                    PnsLayerRange::new(iface.get_pns_layer_from_board_layer(F_CU.0), iface.get_pns_layer_from_board_layer(B_CU.0));
                let world = router.get_world();
                let item = world.item(other_end_item);
                let other_end_is_through = other_end_layers == all_copper_layers
                    || (item.has_hole() && item.hole().is_some_and(|hole| hole.layers() == all_copper_layers));
                if other_end_is_through {
                    if current_layer == pair_bottom {
                        pair_top
                    } else if current_layer == pair_top {
                        pair_bottom
                    } else {
                        pair_top
                    }
                } else if let Some(paired) = paired_layer.filter(|_| current_layer == other_end_layer) {
                    PcbLayerId(iface.get_board_layer_from_pns_layer(paired))
                } else {
                    other_end_layer
                }
            }
        },
        None => {
            let target = if current_layer == pair_top || current_layer == pair_bottom {
                current_layer = pair_top;
                pair_bottom
            } else {
                pair_top
            };
            if current_layer == target {
                return Err(RouteFailure::new("Via needs 2 different layers.", state.end_snap));
            }
            target
        }
    };

    sizes.via_diameter = bds.vias_min_size;
    sizes.via_drill = bds.min_through_drill;

    let (use_net_class_via, current_via_size, current_via_drill) = {
        let choice = iface.size_choice();
        let default = &iface.rules().net_settings().default_net_class;
        (choice.use_net_class_via(), choice.current_via_size(default), choice.current_via_drill(default))
    };
    if use_net_class_via || via_type == ViaType::Microvia {
        let net = router.get_current_nets().first().map_or(-1, |n| net_code(*n));
        let via = ToolItem::Via { via_type: board_via_type(via_type), top: current_layer, bottom: target_layer, net };
        let constraint = iface.rules().eval_tool(DrcConstraintType::ViaDiameter, via, None, current_layer);
        if !constraint.is_null() {
            sizes.via_diameter = constraint.value.opt();
        }
        let constraint = iface.rules().eval_tool(DrcConstraintType::HoleSize, via, None, current_layer);
        if !constraint.is_null() {
            sizes.via_drill = constraint.value.opt();
        }
    } else {
        sizes.via_diameter = current_via_size;
        sizes.via_drill = current_via_drill;
    }
    if state.vias_at_least_board_minimum {
        sizes.via_diameter = sizes.via_diameter.max(bds.vias_min_size);
        sizes.via_drill = sizes.via_drill.max(bds.min_through_drill);
    }

    sizes.via_type = via_type;
    sizes.add_layer_pair(iface.get_pns_layer_from_board_layer(current_layer.0), iface.get_pns_layer_from_board_layer(target_layer.0));
    router.update_sizes(&sizes);

    if !router.is_placing_via() {
        router.toggle_via_placement();
    }
    update_end_item(iface, router, state);
    router.move_to(state.end_snap, state.end_item);
    Ok(())
}

pub(super) fn blocking_item(router: &Router<'_>, obstacle: Option<ItemKey>, from: V2, to: V2, width: i32) -> Option<BoardItemRef> {
    let world = router.get_world();
    if let Some(ItemKey::Stored(id)) = obstacle {
        return world.item(id).parent();
    }
    let node = router.placer().and_then(|placer| placer.current_node(false))?;
    let mut probe = Segment::new(Seg::new(from, to), router.get_current_nets().first().copied().unwrap_or(NetHandle::NULL));
    probe.set_width(width);
    probe.base.layers = PnsLayerRange::new(router.get_current_layer(), router.get_current_layer());
    match world.check_colliding(node, ItemRef::from(&probe), ANY_T)?.item {
        ItemKey::Stored(id) => world.item(id).parent(),
        _ => None,
    }
}
