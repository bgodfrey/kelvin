use kelvin_engine::core::{Engine, VIEW_ONLY};
use rune::{Cursor, El, el, icon, row, text};
use rune_kit::glyphs;

use super::chrome::pressable;
use super::feedback::Kind;
use super::keymap::Action;
use super::{State, tools};
use crate::theme::{motion, radius, space, step, text as ty};

const UNFINISHED: &str = "Finish or cancel the current edit, then turn on View only.";

pub(super) fn needs_edit(action: Action) -> bool {
    use Action::*;
    match action {
        BoardEdit(tools::edit_keys::Edit::EditInFootprintEditor) => false,
        Command(id) => tools::edit_keys::of_id(id).is_some() || matches!(id, "kelvin.Board.snapToGrid" | "common.Interactive.duplicate" | "kelvin.Edit.rotateByAngle" | "pcbnew.EditorControl.unlock" | "pcbnew.EditorControl.lock"),
        BoardEdit(_) | Nudge(..) | EditValues | Cut | Paste | PasteSpecial | PasteCircuit | Delete | DeleteTool | DeleteItems | Rotate | RotateCw | MirrorH | MirrorV | Swap | RepeatItem
        | Move | MoveIndividually | MoveWithReference | MoveExact | GetAndMoveFootprint | PositionRelative | InteractiveOffset | DragKeep | DragTrack45 | DragTrackFree | BreakTrack
        | PlaceFootprint | PlaceSymbol | PlacePower | PlacePad | PlacePin | PlaceDesignBlock | PlaceLinkedDesignBlock | PlaceSheetPin | PlaceNextUnit | PlaceImage
        | DrawWires | DrawBuses | DrawVia | DrawSheet | DrawZone | DrawRuleArea | PlaceJunction | PlaceNoConnect | PlaceLabel | PlaceGlobalLabel | PlaceHierLabel | PlaceClassLabel
        | RouteSingleTrack | RouteDiffPair | RouteAutoroute | RouteSelected | RouteSelectedFromEnd | TuneSingleTrack | TuneDiffPair | TuneDiffPairSkew | CreateArray
        | UnarchiveProject | ConvertOldProjects | NewJobset | Undo | Redo | Save | SaveAs | SaveCopy | SaveAll | Revert | RestoreLocalHistory | UndoAgentRun | UpdatePcbFromSchematic | UpdateSchematicFromPcb
        | AppendBoard | ImportNetlist | ImportGraphics | ImportSheetGraphics | ChangeFootprints | UpdateFootprints | CleanupTracks | CleanupGraphics
        | Annotate | UpdateSymbols | ReplaceAll | ReplaceAndFindNext | AssignFootprints | AssignNetclass | BoardAssignNetclass | InsertFootprint | SymbolAddToSchematic
        | AutoplaceSelected | AutoplaceOffboard | GridSetOrigin | GridResetOrigin | DrillOrigin | DrillResetOrigin | ShowPythonConsole => true,
        _ => false,
    }
}

pub(super) fn carry(old: Option<&Engine>, opened: &mut Engine) {
    fn files(engine: &Engine) -> impl Iterator<Item = &std::path::PathBuf> {
        let design = engine.design();
        let project = engine.project.iter().map(|p| &p.path);
        let board = design.board.iter().map(|(file, _)| file);
        let roots = design.schematic.iter().flat_map(|sch| sch.top_levels.iter().map(|top| &sch.screens[top.screen].file));
        std::iter::once(&design.dir).chain(project).chain(board).chain(roots)
    }
    if old.is_some_and(|old| old.view_only() && files(old).eq(files(opened))) {
        opened.set_view_only(true).expect("a design that was just opened holds no draft");
    }
}

impl State {
    pub fn view_only(&self) -> bool {
        self.engine.as_ref().map_or_else(|| self.away.as_ref().is_some_and(|away| away.view_only), |engine| engine.view_only())
    }

    pub(crate) fn refused_view_only(&mut self, title: &str) -> bool {
        let refused = self.view_only();
        if refused {
            self.ui.toasts.retain(|toast| toast.detail != VIEW_ONLY);
            self.say(Kind::Info, title, VIEW_ONLY);
        }
        refused
    }

    pub(crate) fn toggle_view_only(&mut self) {
        let on = !self.view_only();
        if let Err(why) = self.set_view_only(on) {
            self.say(Kind::Refusal { near: None }, "View only is off", why);
        }
    }

    pub(crate) fn set_view_only(&mut self, on: bool) -> Result<(), &'static str> {
        if on {
            self.finish_edit();
            self.take_saved();
            if let Some(why) = self.still_writing() {
                return Err(why);
            }
        }
        let Some(engine) = self.engine.as_mut() else { return Err("No project is open.") };
        engine.set_view_only(on)?;
        if on && tools::edits(self) {
            tools::end_active(self);
        }
        self.ui.toasts.retain(|toast| toast.detail != VIEW_ONLY && toast.title != "View only is off");
        Ok(())
    }

    fn still_writing(&self) -> Option<&'static str> {
        if self.away.is_some() || self.saving.is_some() || self.checks.fill.is_some() || self.waits_for_the_backup() || self.after_backup.is_some()
            || self.autosave.writing_project() || self.vcs.busy.is_some() || self.xray.saving() || self.manager.jobs_running() || self.manager.old_files.is_some()
        {
            return Some("Kelvin is still writing project files. Try again when it finishes.");
        }
        if let Some(why) = self.board_lock() {
            return Some(why);
        }
        if self.plugin_runs() {
            return Some("A plugin is running. Stop it, then turn on View only.");
        }
        let typing = self.title_draft.is_some() || self.footprint_editor.draft.is_some() || self.symbol_editor.edit.is_some() || self.ui.inspect.row.is_some() || tools::inplace::editing(self);
        (typing || tools::gesture_active(self) && tools::edits(self)).then_some(UNFINISHED)
    }
}

pub(super) const CHIP_W: f32 = 132.0;

pub(super) fn control(s: &State) -> El {
    let c = &s.theme.c;
    let press = |s: &mut State, tx: &mut rune::Tx| {
        tx.instant();
        s.run(Action::ViewOnly);
    };
    pressable(row().key("view-only").w(CHIP_W).h(space::ROW_H).px(space::ROW_PAD).gap(step::S1H).items_center().radius(radius::CHIP).fill(c.active), c)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .focusable(true)
        .role("switch")
        .checked(true)
        .label("View only. Turn off to edit")
        .help("Edit this design again")
        .help_keys(s.keymap.caps(Action::ViewOnly))
        .on_press_tx(press)
        .child(icon(&glyphs::LOCK, 16.0).color(c.ink))
        .child(text("View only").font(ty::BODY_MEDIUM).color(c.ink))
        .child(el().w(0.5).h(14.0).fill(c.edge))
        .child(text("Edit").font(ty::BODY_MEDIUM).color(c.ink))
}
