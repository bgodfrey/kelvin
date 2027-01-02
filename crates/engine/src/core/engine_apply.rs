use super::*;

impl Engine {
    pub fn interrupt(&self) -> Option<std::sync::Arc<crate::progress_reporter::ProgressReporter>> {
        self.interrupt.clone()
    }

    pub fn set_interrupt(&mut self, interrupt: Option<std::sync::Arc<crate::progress_reporter::ProgressReporter>>) {
        self.interrupt = interrupt;
    }

    pub fn poison(&mut self, why: String) {
        if self.poisoned.is_none() {
            self.poisoned = Some(why);
        }
    }

    pub fn poisoned(&self) -> Option<&str> {
        self.poisoned.as_deref()
    }

    #[cfg(any(test, debug_assertions))]
    pub fn set_panic_in_undo_for_test(&mut self, on: bool) {
        self.panic_in_undo = on;
    }

    pub fn apply_batch(&mut self, calls: &[Call]) -> Result<Applied, BatchError> {
        crate::frame_guard::touch("edit", || describe(calls));
        self.apply(Transaction { label: describe(calls), author: Author::Human, calls: calls.to_vec() })
    }

    pub fn apply_without_undo(&mut self, calls: &[Call]) -> Result<Applied, BatchError> {
        let depth = self.undo.len();
        let applied = self.apply_batch(calls)?;
        for entry in self.undo.drain(depth..) {
            for doc in entry.pickers.iter().filter_map(Picker::doc) {
                self.save_points.insert(doc, self.newest_revision);
            }
        }
        Ok(applied)
    }

    pub fn apply(&mut self, tx: Transaction) -> Result<Applied, BatchError> {
        self.apply_typed(tx, typed_items::Typed::default())
    }

    pub fn apply_appending(&mut self, calls: &[Call]) -> Result<Applied, BatchError> {
        self.apply_with(Transaction { label: describe(calls), author: Author::Human, calls: calls.to_vec() }, typed_items::Typed::default(), true)
    }

    pub fn apply_typed(&mut self, tx: Transaction, typed: typed_items::Typed) -> Result<Applied, BatchError> {
        if let Some((_, board)) = &self.design.board {
            for item in &typed.items {
                let lookup = |member: Kiid| {
                    self.design
                        .board_items()
                        .find(|(_, candidate)| candidate.uuid() == member)
                        .map(|(_, candidate)| candidate)
                        .or_else(|| (member == item.as_ref().uuid()).then(|| item.as_ref()))
                };
                let Some(extremes) = commit::board_item_extremes(board, item.as_ref(), &lookup) else { continue };
                if !extremes.beyond_range_without_stroke(item.as_ref()) {
                    continue;
                }
                let replaced = self.design.locate(DocId::Board, item.as_ref().uuid()).and_then(|slot| {
                    let old = self.design.board_ref(slot);
                    commit::board_item_extremes(board, old, &lookup).map(|extremes| (extremes, old))
                });
                if replaced.is_some_and(|(old, old_item)| old.beyond_range_without_stroke(old_item)) {
                    continue;
                }
                return Err(BatchError {
                    index: 0,
                    command: tx.calls.first().map_or_else(|| typed_items::ADD_TYPED.to_string(), |call| call.command.clone()),
                    error: CommandError::bad_argument("index", "the item would leave the board range of about 1 m"),
                });
            }
        }
        self.apply_with(tx, typed, false)
    }

    pub fn dirty_zones(&self) -> &BTreeSet<Kiid> {
        &self.dirty_zones
    }

    pub fn stale_pours(&self) -> impl Iterator<Item = Kiid> + '_ {
        draft::stale_pours(&self.design, &self.dirty_zones)
    }

    pub(super) fn apply_with(&mut self, mut tx: Transaction, typed: typed_items::Typed, append_undo: bool) -> Result<Applied, BatchError> {
        if self.drafting.is_some() {
            let command = tx.calls.first().map_or(String::new(), |call| call.command.clone());
            return Err(BatchError { index: 0, command, error: CommandError::Refused(draft::BUSY.to_string()) });
        }
        self.refuse_edit(&tx.calls)?;
        let lend = self.lends_route_tool(&tx.calls);
        if !lend {
            self.end_route();
        }
        let fills_dirty = tx.calls.iter().any(|call| call.command == "zone.fill_dirty");
        if fills_dirty && !self.dirty_zones.is_empty() {
            for call in tx.calls.iter_mut().filter(|call| call.command == "zone.fill_dirty") {
                if call.args.get("zones").is_none() {
                    call.args = serde_json::json!({ "zones": self.dirty_zones });
                }
            }
        }
        let (pickers, output, files) = self.run_with(&tx.calls, typed, lend, true, &|| false)?;
        let refuse = |error: String| {
            let command = tx.calls.last().map_or(String::new(), |call| call.command.clone());
            BatchError { index: tx.calls.len().saturating_sub(1), command, error: CommandError::Refused(error) }
        };
        if let Err(error) = self.write_files(&files) {
            self.put_back(pickers);
            return Err(refuse(error));
        }
        let dirty_before = self.dirty_zones.clone();
        settle_filled(&tx.calls, &output, &mut self.dirty_zones);
        if pickers.is_empty() {
            if tx.calls.last().is_some_and(|call| call.command == "board.autoroute")
                && let Some(report) = output.iter().rev().find(|row| row["run_id"].is_string() && row["connections"].is_number())
            {
                self.remember_route(report);
            }
            return Ok(Applied { revision: self.revision, description: tx.label, diff: Diff::default(), output });
        }
        let diff = self.diff(&pickers);
        let clean = self.record(&pickers, &diff);
        if tx.calls.last().is_some_and(|call| matches!(call.command.as_str(), "board.autoroute" | "board.merge_autorouted"))
            && let Some(report) = output.iter().rev().find(|row| row["run_id"].is_string() && row["connections"].is_number())
        {
            self.remember_route(report);
        }
        if !tx.calls.iter().all(|call| pcb_zone_damage::FILL_COMMANDS.contains(&call.command.as_str())) {
            let mut damaged = self.damaged_zones(&pickers);
            settle_filled(&tx.calls, &output, &mut damaged);
            self.dirty_zones.extend(damaged);
        }
        let dirty = runs::Dirty::between(dirty_before, self.dirty_zones.clone());
        self.edits.note(self.revision, Some(tx.author.clone()), &tx.label, &diff);
        let append = append_undo && self.append_at();
        match self.undo.last_mut().filter(|_| append) {
            Some(previous) => {
                previous.pickers.extend(pickers);
                previous.named.join(Named::of(&tx.calls));
                previous.dirty.then(dirty);
                previous.clean.then(clean);
                self.clear_redo_after();
                self.record_newest();
            }
            None => self.push_entry(tx.label.clone(), tx.author, pickers, Named::of(&tx.calls), dirty, clean),
        }
        Ok(Applied { revision: self.revision, description: tx.label, diff, output })
    }

    pub fn write_parts(&mut self, writes: Vec<crate::parts::FileWrite>) -> Result<(), String> {
        self.write_files(&[crate::design_block::FileOp::Parts(writes)])
    }

    pub(super) fn write_files(&mut self, files: &[crate::design_block::FileOp]) -> Result<(), String> {
        use crate::design_block::FileOp;
        if !files.is_empty() && (self.view_only || self.files_locked) {
            return Err(super::VIEW_ONLY.to_string());
        }
        let parts = files.iter().any(|op| matches!(op, FileOp::Parts(_)));
        if parts && self.parts_library_has_unsaved_edits() {
            return Err(format!("the library {} has unsaved edits; save or revert it first", crate::parts::LIBRARY_NICKNAME));
        }
        crate::design_block::apply(files)?;
        self.disk.renote(files.iter().filter_map(|op| match op {
            FileOp::Write { path, .. } | FileOp::WriteText { path, .. } => Some(path.as_path()),
            _ => None,
        }));
        if let Some(project_file) = self.created_project(files) {
            self.adopt_created_project_warn(&project_file);
        }
        let table_written = |op: &FileOp| {
            matches!(op, FileOp::Write { path, .. } | FileOp::WriteText { path, .. } if path.file_name().is_some_and(|name| name == "sym-lib-table" || name == "fp-lib-table"))
        };
        if files.iter().any(table_written) {
            self.design.library_manager.reload_tables();
        }
        if parts {
            self.reread_parts_library();
        }
        Ok(())
    }

    pub fn preview_batch(&mut self, calls: &[Call]) -> Result<Diff, BatchError> {
        self.preview_batch_with(calls, |_, _| ()).map(|(diff, ())| diff)
    }

    pub fn preview_batch_output(&mut self, calls: &[Call]) -> Result<(Diff, Vec<Value>, bool), BatchError> {
        let (pickers, output, files) = self.run(calls, typed_items::Typed::default())?;
        let diff = self.diff(&pickers);
        self.put_back(pickers);
        Ok((diff, output, !files.is_empty()))
    }

    pub fn preview_batch_with<R>(&mut self, calls: &[Call], look: impl FnOnce(&Design, &Diff) -> R) -> Result<(Diff, R), BatchError> {
        self.preview_batch_staged(calls, look).map(|(diff, seen, _)| (diff, seen))
    }

    pub fn history_items(&self, redo: bool) -> impl Iterator<Item = (DocId, Kiid, &'static str)> + '_ {
        let stack = if redo { &self.redo } else { &self.undo };
        self.newest_of_person(redo).map(|index| &stack[index]).into_iter().flat_map(|entry| &entry.pickers).filter_map(move |picker| {
            let (doc, id) = picker.target()?;
            self.design.holds_document(doc).then_some((doc, id, picker.kind()?))
        })
    }

    pub fn preview_typed_with<R>(&mut self, calls: &[Call], typed: typed_items::Typed, look: impl FnOnce(&Design) -> R) -> Result<R, BatchError> {
        let (pickers, _, _) = self.run(calls, typed)?;
        let seen = look(&self.design);
        self.put_back(pickers);
        Ok(seen)
    }

    pub(super) fn ready_to_step(&mut self, _undo: bool) -> Option<()> {
        #[cfg(any(test, debug_assertions))]
        if _undo && self.panic_in_undo {
            panic!("test: undo panics");
        }
        if self.drafting.is_some() || self.view_only {
            return None;
        }
        self.end_route();
        Some(())
    }

    pub fn undo(&mut self) -> Option<Applied> {
        self.ready_to_step(true)?;
        self.step(self.newest_of_person(false)?, false)
    }

    pub fn redo(&mut self) -> Option<Applied> {
        self.ready_to_step(false)?;
        self.step(self.newest_of_person(true)?, true)
    }

    pub fn project_modified(&self) -> bool {
        self.project_modified
    }

    pub fn drc_rules_modified(&self) -> bool {
        self.drc_rules_modified
    }

    pub fn has_unsaved_changes(&self) -> bool {
        !self.modified().is_empty() || self.settings_modified()
    }

    pub fn settings_modified(&self) -> bool {
        self.project_modified || self.drc_rules_modified
    }

    pub fn query(&self, name: &str, args: &Value) -> Result<Value, CommandError> {
        crate::frame_guard::touch("query", || name.to_owned());
        let def = find_query(name).ok_or_else(|| CommandError::UnknownCommand(name.to_string()))?;
        super::schematic_only::query(self.design(), name)?;
        super::board_required::query(self.design(), name)?;
        let mut value = (def.run)(self, &Args::parse(def.args, args)?)?;
        if let Some(key) = super::queries::page_rows(name)
            && let (Some(offset), Some(total), Some(rows)) = (value["offset"].as_u64(), value["total"].as_u64(), value[key].as_array())
            && !rows.is_empty() && offset + (rows.len() as u64) < total
        {
            value["next_offset"] = Value::from(offset + rows.len() as u64);
        }
        Ok(value)
    }

    pub(super) fn run(&mut self, calls: &[Call], typed: typed_items::Typed) -> Result<(Vec<Picker>, Vec<Value>, Vec<crate::design_block::FileOp>), BatchError> {
        self.run_with(calls, typed, false, false, &|| false)
    }

    pub(super) fn run_stopping(&mut self, calls: &[Call], typed: typed_items::Typed, stop: &dyn Fn() -> bool) -> Result<(Vec<Picker>, Vec<Value>, Vec<crate::design_block::FileOp>), BatchError> {
        self.run_with(calls, typed, false, true, stop)
    }

    pub(super) fn lends_route_tool(&mut self, calls: &[Call]) -> bool {
        if calls.is_empty() || !calls.iter().all(|call| pcb_route::REUSING_COMMANDS.contains(&call.command.as_str())) {
            return false;
        }
        if self.design.board.is_some() {
            self.route.expire(self.design.pcb());
        } else {
            self.route.reclaim();
        }
        let inputs = self.router_inputs();
        let known = self.route.inputs.as_ref().is_some_and(|known| known.same_rules(&inputs));
        known && self.route.tool.as_mut().is_some_and(|tool| tool.idle())
    }

    pub(super) fn run_with(&mut self, calls: &[Call], typed: typed_items::Typed, lend: bool, publish: bool, stop: &dyn Fn() -> bool) -> Result<(Vec<Picker>, Vec<Value>, Vec<crate::design_block::FileOp>), BatchError> {
        let current_track_width = self.route_sizes().chosen_track_width();
        let reuses = calls.iter().all(|call| pcb_route::REUSING_COMMANDS.contains(&call.command.as_str())) && !calls.is_empty();
        if !lend {
            self.route.drop_tool();
        }
        let mut lent = if lend { self.route.tool.take() } else { None };
        let saved = lent.as_mut().map(|tool| (tool.size_choice(), tool.layer_pairs(), tool.settings()));
        let shape = (reuses && self.design.board.is_some()).then(|| route_steps::BoardShape::of(self.design.pcb()));
        let stamp = self.stamp();
        if self.run_job.keeps_drafts() && calls.iter().any(|call| call.command == "board.autoroute") {
            super::pcb_route_auto::draft::begin(self, calls);
        }
        let mut commit = Commit::new(&mut self.design, self.project.as_ref()).with_typed(typed).with_autoplace_hooks(self.autoplace_hooks.clone()).with_current_track_width(current_track_width).with_free_pads(self.free_pads).with_pending_fill(self.pending_fill.take().map(|filled| *filled)).with_route_tool(lent.take()).with_run_job(self.run_job.clone()).with_interrupt(self.interrupt.clone());
        let can_resume = publish && calls.last().is_some_and(|call| call.command == "board.autoroute");
        if can_resume {
            commit.resume_at = Some((calls.len() - 1, stamp.revision));
            commit.route_resumes = self.autoroute_reports.resumes.clone();
        }
        if calls.len() == 1 {
            commit.pours_current = publish && self.dirty_zones.is_empty();
            commit.route_stamp = Some(stamp);
            commit.pending_autoroute = self.pending_autoroute.clone();
        }
        let ran = catch_unwind(AssertUnwindSafe(|| run_calls(&mut commit, calls, stop)));
        self.run_job.route_ended();
        match ran {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                commit.revert();
                self.route.generation += u64::from(saved.is_some());
                self.route.restore(saved);
                return Err(error);
            }
            Err(panic) => {
                let index = commit.current_call;
                let command = calls.get(index).map_or_else(String::new, |call| call.command.clone());
                let text = crate::threads::panic_message(&panic);
                eprintln!("kelvin: command {command} panicked: {text}");
                commit.revert();
                self.route.restore(saved);
                if self.drafting.is_some() {
                    self.poison(text.clone());
                }
                return Err(BatchError { index, command, error: CommandError::Internal(text) });
            }
        }
        if publish && calls.len() == 1 {
            self.pending_autoroute = commit.pending_autoroute.take();
        }
        if can_resume {
            self.autoroute_reports.resumes = std::mem::take(&mut commit.route_resumes);
        }
        let kept = commit.take_route_tool();
        let Finished { mut pickers, edited, outputs, files } = commit.finish();
        if saved.is_some() && kept.is_none() {
            self.route.generation += 1;
            self.route.restore(saved.clone());
        }
        if let (Some(mut tool), Some(shape)) = (kept, shape) {
            if shape == route_steps::BoardShape::of(self.design.pcb()) {
                let project = self.project.as_ref();
                let (sizes, pairs, settings) = saved.unwrap_or_else(|| {
                    let sizes = self.route.size_choice.clone().unwrap_or_else(|| pcb_route::default_sizes(project));
                    let pairs = self.route.layer_pairs.clone().unwrap_or_else(|| crate::project::layer_pairs::LayerPairSettings::from_project(project.map(|p| &p.file)));
                    (sizes, pairs, self.route.settings.take().unwrap_or_else(crate::router::router_tool::RouterTool::command_settings))
                });
                tool.reset_session(sizes, pairs, settings);
                self.route.inputs = Some(self.router_inputs());
                self.route.keep(tool, self.design.pcb());
            } else {
                self.route.retire(tool);
            }
        }
        let embedded_changed = embedded_files_changed(&pickers);
        let project_edited = edited.is_some();
        if let (Some(file), Some(project)) = (edited, self.project.as_mut()) {
            pickers.push(Picker::Project { other: std::mem::replace(&mut project.file, file) });
        }
        self.follow_project(project_edited, embedded_changed);
        if can_resume && let Some(newest) = self.autoroute_reports.resumes.front_mut().and_then(std::sync::Arc::get_mut) {
            newest.seal(&self.design, self.project.as_ref());
        }
        Ok((pickers, outputs, files))
    }

    fn follow_project(&mut self, settings_changed: bool, embedded_changed: bool) {
        let Some(project) = self.project.as_mut() else { return };
        if settings_changed {
            read_project_settings(&mut self.design, &project.file);
            sch_project::reload_bus_aliases(&mut self.design, &project.file);
        }
        if settings_changed || embedded_changed {
            embedded_sheets::sync_embedded_sheets(&self.design, project);
            self.load_errors.extend(reload_drawing_sheet(&mut self.design, project));
        }
    }

    pub(super) fn draft_settings(&mut self, draft: &mut Draft, settings: Vec<task_merge::Setting>) -> Result<(), String> {
        use task_merge::Setting;
        if self.view_only && !settings.is_empty() {
            return Err(super::VIEW_ONLY.to_string());
        }
        let mut pickers = Vec::new();
        for setting in settings {
            pickers.push(match setting {
                Setting::Project(file) => {
                    let project = self.project.as_mut().ok_or("The design has no project file for these settings.")?;
                    Picker::Project { other: std::mem::replace(&mut project.file, file) }
                }
                Setting::Rules(text) => Picker::DrcRules { other: std::mem::replace(&mut self.design.drc_rules, text) },
                Setting::Distances(kept) => Picker::Distances { other: std::mem::replace(&mut self.design.distances, kept) },
                Setting::BoardSettings(settings) => Picker::BoardSettings { other: self.design.swap_board_settings(settings) },
                Setting::ScreenSettings { index, settings } => Picker::ScreenSettings { index, other: self.design.swap_screen_settings(index, settings) },
                Setting::LibSymbol { doc, name, symbol } => {
                    let other = self.design.swap_lib_symbol(doc, &name, symbol);
                    Picker::LibSymbol { doc, name, other }
                },
            });
        }
        if pickers.is_empty() {
            return Ok(());
        }
        self.drop_route_tool();
        self.follow_project(pickers.iter().any(|picker| matches!(picker, Picker::Project { .. })), false);
        let diff = self.diff(&pickers);
        self.record(&pickers, &diff);
        draft.settings_changed(pcb_zone_damage::settings_damage(&self.design, self.project.as_ref().map(|project| &project.file), pickers.iter()), pickers);
        distances::check(&self.design).map_err(|error| error.to_string())
    }

    pub(super) fn put_back(&mut self, pickers: Vec<Picker>) -> Vec<Picker> {
        self.put_back_by(pickers, None)
    }

    fn put_back_by(&mut self, pickers: Vec<Picker>, place: Option<Place>) -> Vec<Picker> {
        self.drop_route_tool();
        let pickers = put_data_in_previous_state(&mut self.design, self.project.as_mut().map(|p| &mut p.file), pickers, place);
        self.follow_project(pickers.iter().any(|picker| matches!(picker, Picker::Project { .. })), embedded_files_changed(&pickers));
        pickers
    }

    pub(super) fn damaged_zones(&self, pickers: &[Picker]) -> BTreeSet<Kiid> {
        let mut damaged = pcb_zone_damage::settings_damage(&self.design, self.project.as_ref().map(|project| &project.file), pickers.iter());
        pcb_zone_damage::mark_dirty(&self.design, pickers, &mut damaged);
        damaged
    }

    pub(super) fn restore(&mut self, mut entry: Entry, verb: &str, redo: bool) -> Applied {
        let current = self.dirty_zones.clone();
        let place = self.mingled.then_some(coedit::placed as Place);
        let pickers = self.put_back_by(std::mem::take(&mut entry.pickers), place);
        if entry.dirty.expect.as_ref() == Some(&current) {
            self.dirty_zones = std::mem::take(&mut entry.dirty.restore);
        } else {
            let damaged = self.damaged_zones(&pickers);
            self.dirty_zones.extend(damaged);
            self.dirty_zones.append(&mut entry.dirty.restore);
        }
        entry.dirty = runs::Dirty::between(current, self.dirty_zones.clone());
        let diff = self.diff(&pickers);
        let clean = self.record(&pickers, &diff);
        if !self.mingled {
            entry.clean.restore(self);
        }
        entry.clean = clean;
        let description = format!("{verb} {}", entry.label);
        self.edits.note(self.revision, None, &description, &diff);
        let mut entry = Entry { pickers, ..entry };
        self.record_undone(&mut entry);
        if redo { self.undo.push(entry) } else { self.redo.push(entry) }
        Applied { revision: self.revision, description, diff, output: Vec::new() }
    }

    pub(super) fn next_revision(&mut self) {
        self.newest_revision += 1;
        self.revision = self.newest_revision;
    }

    pub(super) fn record(&mut self, pickers: &[Picker], diff: &Diff) -> runs::Clean {
        let from = self.revision;
        self.next_revision();
        let board = self.design.board.is_some().then(|| self.design.name(DocId::Board));
        let project = self.project.as_ref().and_then(|p| p.path.file_name().and_then(|n| n.to_str()));
        let touch = lookup_carry::touch_of(diff, board.as_deref(), project);
        self.board_lineage.note(from, self.revision, touch);
        self.mark_changed(pickers)
    }

    pub(super) fn mark_changed(&mut self, pickers: &[Picker]) -> runs::Clean {
        let clean = runs::Clean::mark(self.revision, &mut self.modified, pickers);
        let footprints = &self.design.library_footprints;
        self.modified.retain(|doc| !matches!(doc, DocId::Footprint(index) if footprint_edit::library::unchanged(&footprints[*index])));
        if pickers.iter().any(|picker| matches!(picker, Picker::Schematic { .. })) {
            let design = &self.design;
            self.modified.retain(|&doc| design.holds_document(doc));
        }
        self.drc_rules_modified |= pickers.iter().any(Picker::is_drc_rules);
        self.project_modified |= pickers.iter().any(Picker::changes_project);
        clean
    }

    pub(super) fn diff(&self, pickers: &[Picker]) -> Diff {
        let project = self.project.as_ref().map(|p| (p.path.file_name().and_then(|n| n.to_str()).unwrap_or_default(), &p.file));
        diff(&self.design, project, pickers)
    }
}

fn embedded_files_changed(pickers: &[Picker]) -> bool {
    pickers.iter().any(|picker| matches!(picker, Picker::BoardEmbeddedFiles { .. } | Picker::SchEmbeddedFiles { .. }))
}

pub(super) fn settle_filled(calls: &[Call], output: &[Value], stale: &mut BTreeSet<Kiid>) {
    let Some(last) = calls.last() else { return };
    let row = output.last();
    let listed = |ids: Option<&Value>| ids.and_then(Value::as_array).map(|ids| ids.iter().filter_map(|id| id.as_str().and_then(Kiid::parse)).collect::<Vec<_>>());
    let filled = match last.command.as_str() {
        "zone.fill" | "board.autoroute" | "board.autoroute_accept" | "board.merge_autorouted" => {
            if row.is_some_and(|row| row["zones"].is_u64() && row["refill_converged"] != false && row["refused"].as_array().is_some_and(Vec::is_empty)) {
                stale.clear();
            }
            return;
        }
        "zone.merge_filled" => return stale.clear(),
        "zone.fill_dirty" | "zone.fill_selected" => listed(row.map(|row| &row["filled"])),
        "zone.unfill" => match listed(last.args.get("zones")) {
            None => return stale.clear(),
            named => named,
        },
        _ => return,
    };
    for zone in filled.into_iter().flatten() {
        stale.remove(&zone);
    }
}

pub(super) fn run_calls(commit: &mut Commit, calls: &[Call], stop: &dyn Fn() -> bool) -> Result<(), BatchError> {
    let constrained = commit.design().board.as_ref().filter(|(_, board)| board.kicad11.is_some()).map(|(_, board)| board.clone());
    for (index, call) in calls.iter().enumerate() {
        commit.current_call = index;
        if stop() {
            return Err(BatchError { index, command: call.command.clone(), error: CommandError::Interrupted });
        }
        if call.command == "zone.unfill" {
            let flushed = pcb_teardrops::push_hook(commit).map(|()| commit.teardrops_are_current());
            if let Err(error) = flushed {
                return Err(BatchError { index, command: call.command.clone(), error });
            }
        }
        let result = match typed_items::run(commit, &call.command, &call.args) {
            Some(result) => result,
            None => match find_command(&call.command) {
                Some(def) => {
                    let staged = commit.staged_files();
                    let parsed = if def.name == "board.autoroute" {
                        super::pcb_route_contract::parse(&call.args)
                    } else {
                        Args::parse(def.args, &call.args)
                    };
                    let ran = super::schematic_only::command(commit.design(), def.name).and_then(|()| super::board_required::command(commit.design(), def.name, &call.args)).and_then(|()| parsed).and_then(|args| (def.run)(commit, &args));
                    debug_assert!(commit.staged_files() == staged || def.effects.contains(&Effect::StagesFiles), "{} stages files and does not declare Effect::StagesFiles", def.name);
                    ran
                }
                None => Err(CommandError::UnknownCommand(call.command.clone())),
            },
        };
        result.map_err(|error| BatchError { index, command: call.command.clone(), error })?;
    }
    sch_wire::push_hook(commit).and_then(|()| super::stitch_vias::refresh(commit)).and_then(|()| pcb_teardrops::push_hook(commit)).and_then(|()| {
        super::distances::check(commit.design())?;
        if let Some(before) = constrained && let Some((_, after)) = &commit.design().board && !std::sync::Arc::ptr_eq(&before, after) {
            crate::kicad11::length::validate(&before, after).map_err(CommandError::Refused)?;
        }
        Ok(())
    }).map_err(|error| {
        let index = calls.len().saturating_sub(1);
        BatchError { index, command: calls.last().map_or(String::new(), |call| call.command.clone()), error }
    })
}
