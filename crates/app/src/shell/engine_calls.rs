use super::*;
use kelvin_engine::core::VIEW_ONLY;

const FOOTPRINT_EDITS: [&str; 9] = ["explode_pad", "recombine_pad", "renumber_pads", "set_anchor", "place_pad", "set_pad_properties", "paste", "cleanup_graphics", "repair_footprint"];

fn edits_footprint(command: &str) -> bool {
    command.starts_with("footprint_item.") || command.strip_prefix("footprint.").is_some_and(|name| FOOTPRINT_EDITS.contains(&name))
}

impl State {
    pub(crate) fn engine_apply(&mut self, call: Call) -> Result<Option<(String, usize)>, String> {
        self.engine_apply_calls(&[call], false)
    }

    pub(crate) fn engine_apply_with(&mut self, call: Call, append_undo: bool) -> Result<Option<(String, usize)>, String> {
        self.engine_apply_calls(&[call], append_undo)
    }

    pub(crate) fn engine_apply_all(&mut self, calls: &[Call]) -> Result<Option<(String, usize)>, String> {
        self.engine_apply_calls(calls, false)
    }

    pub(super) fn engine_apply_calls(&mut self, calls: &[Call], append_undo: bool) -> Result<Option<(String, usize)>, String> {
        let command = self.engine_command(calls, append_undo)?;
        let Some(engine) = self.engine.as_mut() else { return Ok(None) };
        let started = std::time::Instant::now();
        let applied = command.run(engine);
        eprintln!("kelvin: engine command {:.1} ms on the frame ({})", started.elapsed().as_secs_f64() * 1000.0, calls.first().map_or("", |call| call.command.as_str()));
        self.engine_applied(calls, applied)
    }

    pub(super) fn engine_command(&mut self, calls: &[Call], append_undo: bool) -> Result<engine_away::EngineCommand, String> {
        tools::cancel_rotate(self);
        self.finish_edit();
        if let Some(why) = self.board_lock() {
            return Err(why.to_owned());
        }
        if self.footprint_3d_shown() && calls.iter().any(|call| edits_footprint(&call.command)) {
            return Err("Switch to 2D to edit the footprint.".to_owned());
        }
        tools::autoroute_repair::prepare(self,calls);
        self.last_added.clear();
        let auto_fill = self.ui.pcbnew.editing_auto_fill_zones && self.ui.view != View::Footprint;
        let sent: Vec<Call> = calls
            .iter()
            .map(|call| match call.command.as_str() {
                "item.rotate" | "field.set" | "symbol.set_unit" if !self.ui.eeschema.autoplace_fields_enable => {
                    let mut args = call.args.clone();
                    args["autoplace_fields"] = false.into();
                    Call { command: call.command.clone(), args }
                }
                "item.align" | "item.align_to_grid" | "label.convert" if self.ui.view == View::Schematic && call.args.get("grid_current").is_none() => {
                    Call { command: call.command.clone(), args: tools::grid::with_sheet_grids(self, call.args.clone()) }
                }
                _ => call.clone(),
            })
            .collect();
        Ok(engine_away::EngineCommand {
            sent,
            append_undo,
            free_pads: self.ui.pcbnew.editing_allow_free_pads,
            autoplace: (self.ui.eeschema.autoplace_fields_allow_rejustify, self.ui.eeschema.autoplace_fields_align_to_grid),
            fills: auto_fill && !calls.iter().any(|call| call.command.starts_with("zone.fill") || call.command == "zone.unfill" || call.command == "zone.merge_filled"),
        })
    }

    pub(super) fn engine_applied(&mut self, calls: &[Call], applied: Result<kelvin_engine::core::Applied, kelvin_engine::core::BatchError>) -> Result<Option<(String, usize)>, String> {
        match applied {
            Ok(applied) if applied.diff.is_empty() => {
                self.last_changed = 0;
                self.last_output = applied.output.first().cloned().unwrap_or_default();
                if let [call] = calls
                    && let Some(title) = words::no_op_title(&call.command).filter(|_| call.args["dry_run"] != true)
                {
                    self.say(feedback::Kind::HiddenEdit { undo: false }, title, words::NOTHING_CHANGED);
                }
                Ok(None)
            }
            Ok(applied) => {
                self.last_output = applied.output.first().cloned().unwrap_or_default();
                self.last_added = applied.diff.added.iter().filter_map(|change| kelvin_engine::kiid::Kiid::parse(&change.id)).collect();
                repeat::remember(self, calls, &applied.diff);
                if calls.iter().any(|call| call.command == "board.update_from_schematic") {
                    self.updated_footprints = self.last_added.clone();
                }
                let count = applied.diff.removed.len() + applied.diff.modified.len() + applied.diff.added.len();
                self.last_changed = count;
                self.refresh_later(applied.diff);
                tools::autoroute_repair::committed(self);
                Ok(Some((applied.description, count)))
            }
            Err(error) => Err(self.command_error_words(&error.command, &error.error)),
        }
    }

    pub(crate) fn run_command(&mut self, command: &str, args: serde_json::Value) {
        self.engine_call(Call { command: command.into(), args });
    }

    pub(crate) fn engine_call(&mut self, call: Call) {
        let blocks = call.command.starts_with("design_block.");
        let name = call.command.clone();
        let is_apply_layout = call.command == "design_block.apply_layout";
        if !blocks && !is_apply_layout && self.send_call_away(&call) {
            return;
        }
        let applied = self.engine_apply(call);
        if blocks {
            design_blocks::reload(self);
        }
        if is_apply_layout {
            return self.apply_layout_summary(applied);
        }
        self.say_applied(&[name.as_str()], applied);
    }

    pub(crate) fn history_apply(&mut self, redo: bool) -> Result<String, &'static str> {
        self.history_ready()?;
        let Some(engine) = self.engine.as_mut() else { return Err("No project is open.") };
        let applied = if redo { engine.redo() } else { engine.undo() };
        self.history_applied(applied)
    }

    pub(super) fn history_ready(&mut self) -> Result<(), &'static str> {
        tools::cancel_rotate(self);
        self.finish_edit();
        if self.view_only() {
            return Err(VIEW_ONLY);
        }
        if let Some(why) = self.board_lock() {
            return Err(why);
        }
        Ok(())
    }

    pub(super) fn history_applied(&mut self, applied: Option<kelvin_engine::core::Applied>) -> Result<String, &'static str> {
        let Some(applied) = applied else { return Err("The history has no step in that direction.") };
        self.refresh_later(applied.diff);
        Ok(applied.description)
    }

    pub(super) fn history(&mut self, redo: bool) {
        let nothing = self.engine.as_ref().is_some_and(|engine| if redo { !engine.can_redo() } else { !engine.can_undo() });
        if !redo && self.restore_marker() {
            return;
        }
        if nothing {
            self.note_history_message(if redo { "Nothing to redo" } else { "Nothing to undo" }.to_owned());
            return;
        }
        self.ui.feedback.history_before = self.history_before(redo);
        if self.send_history_away(redo) {
            return;
        }
        let applied = self.history_apply(redo);
        self.say_history(redo, applied);
    }

    pub(super) fn revert(&mut self) {
        if workspace::shared::changed(self) {
            workspace::shared::ask(self);
            return;
        }
        if self.refused_view_only("Not reverted") {
            return;
        }
        if !self.engine.as_ref().is_some_and(plot::unsaved) {
            self.say(feedback::Kind::Info, "Nothing to revert", "The project has no unsaved changes.");
            return;
        }
        let name = workspace::opened_file(self).and_then(|file| file.file_name().map(|name| name.to_string_lossy().into_owned())).unwrap_or_else(|| self.doc.project.clone());
        confirm::confirm_revert(self, &format!("Revert \"{name}\" to the last saved state?"), |s, ok| {
            if !ok {
                return;
            }
            s.keep_view = Some(s.ui.view);
            s.reopen();
            s.say(feedback::Kind::HiddenEdit { undo: false }, "Reverted", "The project is back to its last saved version.");
        });
    }
}
