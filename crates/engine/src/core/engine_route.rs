use super::*;

impl Engine {
    pub fn route_step(&mut self, name: &str, args: &Value) -> Result<RouteStep, CommandError> {
        if self.view_only() {
            return Err(CommandError::Refused(super::VIEW_ONLY.to_string()));
        }
        let def = find_route_step(name).ok_or_else(|| CommandError::UnknownCommand(name.to_string()))?;
        if self.drafting.is_some() {
            return Err(CommandError::Refused(draft::BUSY.to_string()));
        }
        let args = Args::parse(def.args, args)?;
        self.route_tool()?;
        let tool = self.route.tool.as_mut().expect("the tool was made above");
        let note = (def.run)(tool, self.design.pcb(), &args)?;
        self.route_stepped(name, note)
    }

    pub(super) fn route_stepped(&mut self, name: &str, note: Option<String>) -> Result<RouteStep, CommandError> {
        let tool = self.route.tool.as_mut().expect("a step ran on the tool");
        let status = tool.status();
        let nets = tool.highlight();
        let changes = tool.take_changes();
        if name == "route.set_layer_pairs"
            && let Some(project) = self.project.as_mut()
        {
            project.file.set("board.layer_pairs", tool.layer_pairs().layer_pairs_json());
            self.project_modified = true;
        }
        let applied = if changes.is_empty() { None } else { Some(self.commit_route(changes)?) };
        Ok(RouteStep {
            applied,
            routing: status.routing && self.route.tool.is_some(),
            corner_mode: route_steps::corner_mode_name(status.corner_mode),
            nets,
            layer: self.design.pcb().layer_name(status.active_layer),
            start: [status.start.x, status.start.y],
            end: [status.end.x, status.end.y],
            placing_via: status.placing_via && self.route.tool.is_some(),
            note,
        })
    }

    pub(super) fn route_tool(&mut self) -> Result<&mut crate::router::router_tool::RouterTool, CommandError> {
        if self.design.board.is_some() {
            self.route.expire(self.design.pcb());
        } else {
            self.route.reclaim();
        }
        if self.route.tool.as_mut().is_some_and(|tool| tool.dirty() && !tool.routing_in_progress()) {
            self.route.drop_tool();
        }
        if self.route.tool.as_mut().is_some_and(|tool| !tool.routing_in_progress()) {
            let now = self.router_inputs();
            if !self.route.inputs.as_ref().is_some_and(|known| known.same_rules(&now)) {
                self.route.drop_tool();
            }
        }
        if self.route.tool.is_none() {
            let inputs = self.router_inputs();
            self.route.inputs = Some(inputs.clone());
            let tool = match self.design.board.as_ref().map(|(_, board)| board.clone()) {
                Some(board) => self.route.make(&board, inputs).tool(&board)?,
                None => inputs.build(self.design.pcb())?,
            };
            self.route.tool = Some(tool);
            if self.design.board.is_some() {
                self.route.stamp(self.design.pcb());
            }
        }
        let tool = self.route.tool.as_mut().expect("the tool was made above");
        if let Some(settings) = self.route.settings.take() {
            tool.change_settings(|current| *current = settings);
        }
        Ok(tool)
    }

    #[cfg(test)]
    pub(super) fn route_world_digests(&mut self) -> Option<(u64, u64)> {
        self.route.tool.as_ref()?;
        let fresh = self.router_inputs().build(self.design.pcb()).ok()?.world_digest();
        Some((self.route.tool.as_mut()?.world_digest(), fresh))
    }

    pub fn route_allows_drc_violations(&mut self) -> bool {
        if let Some(pending) = self.route.settings.as_ref().or(self.route.lent_settings.as_ref()) {
            return pending.allow_drc_violations();
        }
        self.route.tool.as_mut().is_some_and(|tool| tool.settings().allow_drc_violations())
    }

    pub fn route_settings(&mut self) -> Result<serde_json::Value, CommandError> {
        Ok(route_steps::settings_json(self.route_tool()?))
    }

    pub fn tuning_defaults(&self, mode: &str) -> serde_json::Value {
        let mode = match mode {
            "diff_pair" => crate::pcb::generator::TuningMode::DiffPair,
            "diff_pair_skew" => crate::pcb::generator::TuningMode::DiffPairSkew,
            _ => crate::pcb::generator::TuningMode::Single,
        };
        crate::router::pcb_tuning_pattern::defaults_json(self.project.as_ref().map(|project| &project.file), mode)
    }

    pub fn route_layer_pairs(&self) -> crate::project::layer_pairs::LayerPairSettings {
        match (&self.route.tool, &self.route.layer_pairs) {
            (Some(tool), _) => tool.layer_pairs(),
            (None, Some(settings)) => settings.clone(),
            (None, None) => crate::project::layer_pairs::LayerPairSettings::from_project(self.project.as_ref().map(|p| &p.file)),
        }
    }

    pub fn route_sizes(&self) -> crate::router::pns_kicad_iface::SizeChoice {
        match (&self.route.tool, &self.route.size_choice) {
            (Some(tool), _) => tool.size_choice(),
            (None, Some(choice)) => choice.clone(),
            (None, None) => pcb_route::default_sizes(self.project.as_ref()),
        }
    }

    pub fn via_size(&self) -> (i32, i32) {
        match self.route_sizes().chosen_via_size() {
            Some(size) if size.drill > 0 => (size.diameter, size.drill),
            Some(size) => (size.diameter, -1),
            None => pcb_via::current_via_size(self.project.as_ref()),
        }
    }

    pub fn chosen_via_size(&self) -> Option<(i32, i32)> {
        self.route_sizes().chosen_via_size().filter(|size| size.drill > 0 && size.diameter > size.drill).map(|size| (size.diameter, size.drill))
    }

    pub fn zone_template(&self, layer: crate::pcb::layer::PcbLayerId, rule_area: bool) -> Option<crate::pcb::zone::Zone> {
        let board = self.design.board.as_ref().map(|(_, board)| board)?;
        Some(pcb_zone_create::zone_template(self.project.as_ref(), board, layer, rule_area))
    }

    pub fn via_snap_position(&self, mouse: crate::geom::V2, helper: &crate::action::grid_helper::GridHelper, magnetic: ViaMagnetic) -> Option<crate::geom::V2> {
        self.design.board.as_ref()?;
        pcb_via::via_snap(&self.design, self.project.as_ref(), self.chosen_via_size(), mouse, helper, magnetic)
    }

    pub fn via_zone_nets(&self, at: crate::geom::V2) -> Vec<String> {
        self.design.board.as_ref().map_or_else(Vec::new, |(_, board)| pcb_via::ambiguous_zone_nets(board, self.project.as_ref(), at))
    }

    pub fn board_table_preview(&self, command: &str, args: &serde_json::Value) -> Result<crate::pcb::table::Table, CommandError> {
        pcb_table_board::board_table_preview(&self.design, self.project.as_ref(), command, args)
    }

    pub fn create_array_preview(&self, args: &serde_json::Value, pos: crate::geom::V2) -> Result<Vec<crate::geom::V2>, CommandError> {
        let parsed = Args::parse(pcb_array::CREATE_ARRAY.args, args)?;
        let options = pcb_array::options(&parsed)?;
        let mut offsets = Vec::new();
        for n in 0..options.array_size().min(1000) {
            offsets.push(options.transform(n, pos)?.0);
        }
        Ok(offsets)
    }

    pub fn import_graphics_preview(&self, args: &serde_json::Value) -> Result<pcb_import_graphics::Imported, CommandError> {
        pcb_import_graphics::import_preview(&self.design, args)
    }

    pub fn dimension_preview(&self, command: &str, args: &serde_json::Value) -> Result<crate::pcb::dimension::Dimension, CommandError> {
        pcb_dimension::dimension_preview(&self.design, self.project.as_ref(), command, args)
    }

    pub fn table_preview(&self, args: &serde_json::Value) -> Result<crate::pcb::table::Table, CommandError> {
        pcb_table_create::table_preview(&self.design, self.project.as_ref(), args)
    }

    pub fn route_preview(&self) -> Option<crate::router::pns_kicad_iface::Preview> {
        self.route.tool.as_ref().map(|tool| tool.preview())
    }

    pub fn route_ghost(&mut self) -> crate::router::pns_kicad_iface::Preview {
        self.route.tool.as_mut().map(|tool| tool.ghost_preview()).unwrap_or_default()
    }

    pub fn route_unfinished(&mut self) -> bool {
        self.route.tool.as_mut().is_some_and(|tool| tool.is_unfinished())
    }

    pub fn route_part_could_move(&mut self) -> bool {
        self.route.tool.as_mut().is_some_and(|tool| tool.could_push_part())
    }

    pub fn route_meter(&mut self) -> Option<crate::router::router_tool::RouteMeter> {
        self.route.tool.as_mut().and_then(|tool| tool.meter())
    }

    pub fn courtyard_conflicts(&self, items: &[Kiid], offset: crate::geom::V2, highlight_moved: bool) -> Result<Vec<Conflict>, Kiid> {
        pcb_courtyard_conflicts::moving_conflicts(self, items, offset, highlight_moved)
    }

    pub fn route_part_offset(&self) -> Option<crate::geom::V2> {
        self.route.tool.as_ref().and_then(|tool| tool.footprint_drag()).map(|(_, offset)| offset)
    }

    pub fn route_moved_parts(&self) -> Vec<(Kiid, crate::geom::V2)> {
        self.route.tool.as_ref().map(|tool| tool.moved_parts()).unwrap_or_default()
    }

    pub fn route_courtyard_conflicts(&self) -> Result<Vec<Kiid>, CommandError> {
        let Some((moved, offset)) = self.route.tool.as_ref().and_then(|tool| tool.footprint_drag()) else {
            return Ok(Vec::new());
        };
        Ok(checks::DrcInput::new(self)?.footprint_move_conflicts(moved, offset))
    }

    pub fn route_dynamic_ratsnest(&mut self) -> Vec<RnDynamicLine> {
        let dragged = self.route.tool.as_ref().and_then(|tool| tool.footprint_drag()).map(|(moved, offset)| (moved.to_vec(), offset));
        let Some((moved, offset)) = dragged else {
            self.clear_route_ratsnest();
            return Vec::new();
        };
        self.dynamic_ratsnest(&moved, offset)
    }

    pub fn dynamic_ratsnest(&mut self, moved: &[Kiid], offset: crate::geom::V2) -> Vec<RnDynamicLine> {
        let Some((connectivity, board)) = self.design.live() else { return Vec::new() };
        let moving: Vec<ItemRef> = board
            .footprints
            .iter()
            .enumerate()
            .filter(|(_, footprint)| moved.contains(&footprint.uuid))
            .flat_map(|(footprint, moving)| (0..moving.pads.len()).map(move |pad| ItemRef::Pad { footprint: footprint as u32, pad: pad as u32 }))
            .collect();
        let mut pads: Vec<ItemRef> = moving
            .iter()
            .zip(connectivity.ratsnest_for_pads(board, &moving))
            .filter(|(_, edges)| !edges.is_empty())
            .map(|(pad, _)| *pad)
            .collect();
        pads.extend(board.tracks.iter().enumerate().filter(|(_, track)| moved.contains(&track.uuid())).map(|(index, _)| ItemRef::Track(index as u32)));
        if pads.is_empty() {
            return Vec::new();
        }
        let mut shared = crate::pcb::connectivity::algo::ReadOnly { board, wrote: false };
        let mut dynamic = ConnectivityData::local_build(&mut shared, &pads);
        if shared.wrote {
            let (board, _) = self.design.board_and_connectivity_mut().expect("the board and its connectivity were just read");
            dynamic = ConnectivityData::local_build(board, &pads);
        }
        let (connectivity, board) = self.design.live().expect("the board and its connectivity were just read");
        dynamic.move_by(offset);
        connectivity.block_ratsnest_items(&pads);
        connectivity.compute_local_ratsnest(board, &pads, &dynamic, offset);
        self.route.ratsnest_blocked = true;
        connectivity.local_ratsnest().to_vec()
    }

    pub fn clear_dynamic_ratsnest(&mut self) {
        self.clear_route_ratsnest();
    }

    pub(super) fn clear_route_ratsnest(&mut self) {
        if std::mem::take(&mut self.route.ratsnest_blocked)
            && let Some((connectivity, _)) = self.design.live()
        {
            connectivity.clear_local_ratsnest();
        }
    }

    pub(super) fn drop_route_tool(&mut self) {
        self.route.drop_tool();
        self.clear_route_ratsnest();
    }

    pub(super) fn end_route(&mut self) {
        self.route.reclaim();
        let Some(tool) = self.route.tool.as_mut() else { return };
        if tool.routing_in_progress() {
            tool.cancel();
        }
        let changes = tool.take_changes();
        self.drop_route_tool();
        if !changes.is_empty() {
            self.commit_route(changes).expect("the router's changes name items of the board it was made from");
        }
    }

    pub(super) fn commit_route(&mut self, changes: Vec<crate::router::pns_kicad_iface::BoardChange>) -> Result<Applied, CommandError> {
        let kept = self.route.take_for_commit();
        self.clear_route_ratsnest();
        let shape = route_steps::BoardShape::of(self.design.pcb());
        let replay = kept.map(|tool| (tool, changes.clone()));
        if !self.design.knows_board_children()
            && let Some(children) = self.board_children.take(self.revision)
        {
            self.design.adopt_board_children(std::sync::Arc::unwrap_or_clone(children));
        }
        let mut commit = Commit::new(&mut self.design, self.project.as_ref());
        if let Err(error) = pcb_route::apply(&mut commit, changes).and_then(|()| pcb_teardrops::push_hook(&mut commit)) {
            commit.revert();
            if let Some((tool, _)) = replay {
                self.route.retire(tool);
            }
            return Err(error);
        }
        let Finished { pickers, outputs: output, .. } = commit.finish();
        if let Some((mut tool, changes)) = replay {
            let routing = tool.routing_in_progress();
            let reusable = !tool.dirty() && shape == route_steps::BoardShape::of(self.design.pcb());
            if !(routing || reusable) || !tool.committed(&changes) {
                self.route.retire(tool);
            } else if routing {
                if !reusable {
                    tool.retire_when_idle();
                }
                self.route.go_on(tool, self.design.pcb());
            } else {
                self.route.keep(tool, self.design.pcb());
            }
        }
        let label = "Routing".to_string();
        let diff = self.diff(&pickers);
        let clean = self.record(&pickers, &diff);
        let before = self.dirty_zones.clone();
        pcb_zone_damage::mark_dirty(&self.design, &pickers, &mut self.dirty_zones);
        let dirty = runs::Dirty::between(before, self.dirty_zones.clone());
        self.push_entry(label.clone(), Author::Human, pickers, Named::default(), dirty, clean);
        self.edits.note(self.revision, Some(Author::Human), &label, &diff);
        Ok(Applied { revision: self.revision, description: label, diff, output })
    }
}
