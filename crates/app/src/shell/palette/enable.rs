use super::super::habits::Habits;
use super::super::keymap::{Action, Preset};
use super::super::open::Opening;
use super::super::{State, View, assembly, tools};
use super::Target;

fn has_carry_over_ledger() -> bool {
    kelvin_engine::project::user_settings_dir().is_some_and(|dir| dir.join("carry-over.json").exists())
}

fn has_elements(s: &State) -> bool {
    match (s.ui.view, &s.sheets, s.engine.as_ref().and_then(|e| e.design().board.as_ref())) {
        (View::Schematic, Some(sheets), _) => !sheets.items.is_empty(),
        (View::Symbol, ..) => !s.symbol_editor.parts.is_empty(),
        (View::Footprint, ..) => s.footprint_editor.board.as_ref().and_then(|board| board.footprints.first()).is_some_and(|footprint| !(footprint.pads.is_empty() && footprint.drawings.is_empty() && footprint.fields.is_empty() && footprint.zones.is_empty())),
        (View::Board, _, Some((_, b))) => !(b.footprints.is_empty() && b.drawings.is_empty() && b.tracks.is_empty() && b.zones.is_empty() && b.points.is_empty()),
        _ => false,
    }
}

pub fn reason_for_action(s: &State, action: Action) -> Option<&'static str> {
    disabled(s, &Target::Command(action))
}

pub fn disabled(s: &State, target: &Target) -> Option<&'static str> {
    if let Some(product) = s.product.as_ref().filter(|_| !s.manager.shown) {
        match target {
            Target::Command(Action::Save) => return None,
            Target::Command(Action::Undo) => return (!product.has_history(false)).then_some("Nothing to undo."),
            Target::Command(Action::Redo) => return (!product.has_history(true)).then_some("Nothing to redo."),
            Target::Command(action) if assembly::offers(*action) => {}
            Target::Language(_) => {}
            _ => return Some(assembly::NOT_HERE),
        }
    }
    let open = matches!(s.opening, Opening::Ready) && s.engine.is_some();
    let action = match target {
        Target::Command(action) if s.view_only() && super::super::view_only::needs_edit(*action) => return Some("View only"),
        Target::Native(_) | Target::Plugin(_) if s.view_only() => return Some("View only"),
        Target::Command(action) => *action,
        Target::Engine(_) if !open => return Some("Open a project first."),
        Target::Menu("pcbnew.EditorControl.rescueAutosave") => return Some("Kelvin offers to recover a newer autosave when you open the project."),
        Target::Menu(_) => return Some("Kelvin does not have this command yet."),
        Target::Layout(_) => return super::super::layouts::busy(s),
        Target::Plugin(_) if !open || s.engine.as_ref().is_none_or(|engine| engine.design().board.is_none()) => return Some("Open a board first."),
        Target::Native(_) if !open => return Some("Open a project first."),
        Target::Native(_) | Target::Plugin(_) if s.plugin_runs() => return Some("A plugin is running."),
        Target::Native(_) | Target::Plugin(_) if s.agents.pending.is_some() => return Some("Review the proposal first."),
        _ => return None,
    };
    let engine = s.engine.as_ref();
    let sheets = s.sheets.as_ref();
    match action {
        Action::EditAdvancedConfig if !crate::advanced_config_dialog::enabled() => Some("Set the environment variable KICAD_EDIT_ADVANCED_CFG to 1 to turn this command on."),
        Action::KicadImport if !has_carry_over_ledger() => Some("Nothing was brought over."),
        Action::EditValues => (!tools::inplace::values_available(s)).then_some("Select two or more symbols or unlocked footprints."),
        Action::Nudge(..) => tools::route::nudge::unavailable(s),
        Action::Undo if tools::undo_ends_gesture(s) => None,
        Action::Undo if s.ui.view == View::Gerber && s.ds.is_none() => (!s.gerbview.can_undo_clear()).then_some("Nothing to undo."),
        Action::Undo | Action::Redo | Action::Save | Action::SelectAll | Action::Delete | Action::RunErc | Action::RunDrc if !open => Some("Open a project first."),
        Action::WorkLikeKicad if s.keymap.preset == Preset::KiCad && s.ui.habits == Habits::KICAD => Some("Already on."),
        Action::WorkLikeKelvin if s.keymap.preset == Preset::Kelvin && s.ui.habits == Habits::KELVIN => Some("Already on."),
        Action::Revert if !open => Some("Open a project first."),
        Action::CloseProject if super::super::workspace::nothing_to_close(s) => Some("No project is open."),
        Action::ShowDatasheet if s.datasheet().is_none() => Some(if s.ui.view == View::Footprint { "Open a footprint first." } else { "Select a symbol first." }),
        Action::Revert if !super::super::workspace::shared::changed(s) && !engine.is_some_and(super::super::plot::unsaved) => Some("The project has no unsaved changes."),
        Action::Undo if !s.can_restore_marker() && !engine.is_some_and(|e| e.can_undo()) => Some("Nothing to undo."),
        Action::Redo if !engine.is_some_and(|e| e.can_redo()) => Some("Nothing to redo."),
        Action::SelectAll | Action::Delete if !has_elements(s) => Some("The document has no items."),
        Action::RunErc if engine.is_none_or(|e| e.design().schematic.is_none()) => Some("The project has no schematic."),
        Action::RescueSymbols | Action::RemapSymbols | Action::UpdateSymbols | Action::ChangeSymbols if sheets.is_none() => Some("The project has no schematic."),
        Action::RunDrc if engine.is_none_or(|e| e.design().board.is_none()) => Some("The project has no board."),
        Action::RunErc | Action::RunDrc if s.checks.running.is_some() => Some("A check is running. Cancel it or wait for it."),
        Action::CancelCheck if s.checks.running.is_none() && s.checks.fill.is_none() => Some("No check or zone fill is running."),
        Action::CancelAutoplace if s.autoplace_run.is_none() => Some("The autoplacer is not running."),
        Action::StopPlugin if !s.can_stop_plugin() => Some("No plugin is running."),
        Action::AutoplaceSelected | Action::AutoplaceOffboard if s.autoplace_run.is_some() => Some("The autoplacer is running."),
        Action::PrevMarker | Action::NextMarker if s.doc.violations.is_empty() => Some("The checks panel lists no marker. Run ERC or DRC first."),
        Action::ExcludeMarker if !super::super::checks::edit::can_exclude_selected(s) => Some("Select a marker of the checks panel that is not excluded yet."),
        Action::FindNextMarker if !(s.checks.shown == super::super::checks::Checker::Electrical && !s.doc.violations.is_empty()) => Some("Run the schematic checks first."),
        Action::RouteViaSizeNext | Action::RouteViaSizePrev if super::super::tools::via_tool(s) => None,
        Action::RouteWidthNext | Action::RouteWidthPrev | Action::RouteViaSizeNext | Action::RouteViaSizePrev if super::super::tools::steppable_selection(s) => None,
        Action::RoutePlaceVia
        | Action::RoutePlaceBlindVia
        | Action::RoutePlaceMicroVia
        | Action::RouteSelectLayerVia
        | Action::RouteSelectLayerBlindVia
        | Action::RouteSelectLayerMicroVia
        | Action::RouteSwitchPosture
        | Action::RouteCornerNext
        | Action::RouteCorner45
        | Action::RouteCorner90
        | Action::RouteCornerArc45
        | Action::RouteCornerArc90
        | Action::RouteUndoSegment
        | Action::RouteAttemptFinish
        | Action::RouteContinueFromEnd
        | Action::RouteFinish
        | Action::RouteWidthNext
        | Action::RouteWidthPrev
        | Action::RouteViaSizeNext
        | Action::RouteViaSizePrev
        | Action::RouteModeShove
        | Action::RouteModeHug
        | Action::RouteModeWalkaround
        | Action::RouteModeHighlight
        | Action::RouteModeCycle
            if !super::super::tools::routing_tool(s) =>
        {
            Some("Start the routing tool first.")
        }
        Action::FinishInteractive if !super::super::tools::finishing_tool(s) => Some("Start a tool that draws several points first."),
        Action::ToggleBottomDock if !super::super::dock::has_content(s, super::super::dock::Side::Bottom) => Some("This view has no bottom panel."),
        Action::ProjectFiles if !super::super::dock::files::available(s) => Some("Open the board or the schematic of a project first."),
        Action::ToggleLeftDock if !super::super::dock::has_content(s, super::super::dock::Side::Left) => Some("This view has no sidebar."),
        Action::ToggleInspector if !super::super::dock::has_content(s, super::super::dock::Side::Right) => Some("This view has no inspector."),
        Action::RouteAutoroute if !super::super::workspace::split::shows(s, View::Board) => Some("The board editor routes."),
        Action::SplitWithSchematic if !super::super::workspace::split::available(s, View::Schematic) => Some("This project has no schematic."),
        Action::SplitWithBoard if !super::super::workspace::split::available(s, View::Board) => Some("This project has no board."),
        Action::SplitWith3d if !super::super::workspace::split::available(s, View::Board3d) => Some("This project has no board."),
        Action::CloseSplit if !s.split.on => Some("No split is open."),
        Action::SwapSplitSides | Action::ToggleSplitLink if !super::super::workspace::split::active(s) => Some("No split is open."),
        Action::RouteSettings | Action::RouteOrthogonalPadEntry | Action::RoutePairDimensions if s.ui.view != View::Board => Some("The board editor sets up the router."),
        Action::DrawArcPosture | Action::DrawWidthUp | Action::DrawWidthDown | Action::DrawDeleteLastPoint | Action::DrawCloseOutline | Action::DrawDimensionArrows if !super::super::tools::drawing_tool(s) => Some("Start a drawing tool first."),
        Action::DrawRuleArea if s.ui.view == View::Footprint && s.footprint_editor.open.is_none() => Some("Open a footprint first."),
        Action::DrawTextBox | Action::DrawTable if !matches!(s.ui.view, View::Schematic | View::Board | View::Footprint) => Some("The schematic, board and footprint editors draw this."),
        Action::DrawReferenceImage if !matches!(s.ui.view, View::Board | View::Footprint) => Some("The board and footprint editors place this."),
        Action::DrawPoint if !matches!(s.ui.view, View::Board | View::Footprint) => Some("The board and footprint editors draw this."),
        Action::DrawCharacteristics | Action::DrawStackupTable if s.ui.view != View::Board => Some("The board editor draws this."),
        Action::DrawText | Action::DrawTextBox | Action::DrawTable | Action::DrawReferenceImage | Action::DrawPoint | Action::DrawAlignedDimension | Action::DrawOrthogonalDimension | Action::DrawCenterDimension | Action::DrawRadialDimension | Action::DrawLeader if s.ui.view == View::Footprint && s.footprint_editor.open.is_none() => Some("Open a footprint first."),
        Action::ImportGraphics if !matches!(s.ui.view, View::Board | View::Footprint) => Some("The board and footprint editors import graphics."),
        Action::ImportGraphics if s.ui.view == View::Footprint && s.footprint_editor.open.is_none() => Some("Open a footprint first."),
        Action::ImportSheetGraphics if s.ui.view == View::Symbol && s.symbol_editor.open.is_none() => Some("Open a symbol first."),
        Action::DrawZoneCutout | Action::DrawSimilarZone if s.ui.view != View::Board => Some("The board editor draws this."),
        Action::DrawZoneCutout | Action::DrawSimilarZone if super::super::tools::selected_zone(s).is_none() => Some("Select one zone first."),
        Action::TuneSpacingUp | Action::TuneSpacingDown | Action::TuneAmplitudeUp | Action::TuneAmplitudeDown if !super::super::tools::tuning_tool(s) => Some("Start a length tuning tool first."),
        Action::TuneSettings if s.ui.view != View::Board => Some("The board editor tunes tracks."),
        Action::TuneSingleTrack | Action::TuneDiffPair | Action::TuneDiffPairSkew if s.ui.view != View::Board => Some("The board editor tunes tracks."),
        Action::PlaceAnchor if s.ui.view != View::Footprint => Some("The footprint editor sets the anchor."),
        Action::PlaceAnchor if s.footprint_editor.open.is_none() => Some("Open a footprint first."),
        Action::PlaceFootprint if s.ui.view != View::Board => Some("The board editor places footprints."),
        Action::PlacePad | Action::EnumeratePads if s.ui.view != View::Footprint => Some("The footprint editor places and numbers pads."),
        Action::PlacePad | Action::EnumeratePads if s.footprint_editor.open.is_none() => Some("Open a footprint first."),
        Action::EnumeratePads if s.footprint_editor.board.as_ref().and_then(|board| board.footprints.first()).is_none_or(|footprint| footprint.pads.is_empty()) => Some("The footprint has no pad."),
        Action::ExplodePad | Action::RecombinePad if s.ui.view != View::Footprint => Some("The footprint editor edits pads as shapes."),
        Action::ExplodePad if super::super::tools::editable_pad(s).is_none() => Some("Select one custom-shaped pad first."),
        Action::RecombinePad if super::super::tools::entered_pad(s).is_none() => Some("No pad is open for editing."),
        Action::BreakTrack if s.ui.view != View::Board => Some("The board editor breaks tracks."),
        Action::BreakTrack if !super::super::tools::breakable_track(s) => Some("Point at a track segment or select one first."),
        Action::EditLibFpInFpEditor if s.ui.view == View::Footprint => Some("The open footprint is a library footprint."),
        Action::EditLibFpInFpEditor if s.selected_footprint().is_none() => Some("Select a footprint first."),
        Action::PlacePin | Action::SymbolLines | Action::SymbolPolygon | Action::SymbolTextBox | Action::SymbolAnchor | Action::PlaceText if s.ui.view != View::Symbol => Some("The symbol editor draws this."),
        Action::SymbolRectangle | Action::SymbolCircle | Action::SymbolArc if !matches!(s.ui.view, View::Symbol | View::Schematic) => Some("The schematic and symbol editors draw this."),
        Action::Rotate | Action::RotateCw | Action::MirrorH | Action::MirrorV if !matches!(s.ui.view, View::Symbol | View::Schematic) => Some("The schematic and symbol editors do this."),
        Action::PlaceDesignBlock if !matches!(s.ui.view, View::Schematic | View::Board) => Some("The schematic and board editors place design blocks."),
        Action::PlaceLinkedDesignBlock if !matches!(s.ui.view, View::Schematic | View::Board) => Some("The schematic and board editors place design blocks."),
        Action::PlaceLinkedDesignBlock if !super::super::design_blocks::has_linked_group(s) => Some("Select one group that is linked to a design block."),
        Action::DrawBezier if !matches!(s.ui.view, View::Schematic | View::Symbol | View::Board | View::Footprint) => Some("The schematic, symbol, board and footprint editors draw this."),
        Action::DrawWires | Action::DrawBuses | Action::DrawGraphicLines | Action::PlaceJunction | Action::PlaceNoConnect | Action::PlaceLabel | Action::PlaceGlobalLabel | Action::PlaceHierLabel | Action::DragKeep | Action::PlaceNextUnit | Action::PlaceSheetPin | Action::UnfoldBus | Action::DrawSheetFromBlock | Action::PlaceImage | Action::PlaceClassLabel | Action::PlaceSymbol | Action::PlacePower | Action::PlaceSchText | Action::DrawSheet | Action::PlaceBusEntry | Action::LineModeFree | Action::LineMode90 | Action::LineMode45 | Action::LineModeNext | Action::AnnotateAuto if s.ui.view != View::Schematic => Some("The schematic editor draws this."),
        Action::SymbolShowHiddenPins | Action::SymbolShowHiddenFields | Action::SymbolShowElectricalTypes | Action::SymbolShowPinNumbers | Action::SymbolSyncedPins | Action::SymbolPreviousSymbol | Action::SymbolNextSymbol if s.ui.view != View::Symbol => Some("The symbol editor changes this view."),
        Action::SymbolPreviousUnit | Action::SymbolNextUnit if s.ui.view != View::Symbol => Some("The symbol editor changes the unit."),
        Action::SymbolImportSymbol if s.ui.view != View::Symbol => Some("The symbol editor imports symbols."),
        Action::EditWithSymbolEditor if s.selected_library_symbol().is_none() => Some("Select a symbol first."),
        Action::SymbolUpdateFields if s.ui.view != View::Symbol => Some("The symbol editor updates the fields of a derived symbol."),
        Action::SymbolUpdateFields if s.symbol_editor.parent.is_empty() => Some("The open symbol has no parent symbol."),
        Action::LibraryTreeToggle | Action::LibraryTreeHide if !matches!(s.ui.view, View::Symbol | View::Footprint) => Some("The symbol and footprint editors have a library tree."),
        Action::LibraryTreeSearch | Action::LibraryPin | Action::LibraryUnpin if !matches!(s.ui.view, View::Symbol | View::Footprint) => Some("The symbol and footprint editors have this library tree."),
        Action::LibraryPin | Action::LibraryUnpin if s.library_target().is_none() => Some("Select a library first."),
        Action::LibraryPin if s.library_target_pinned() => Some("The library is pinned already."),
        Action::LibraryUnpin if !s.library_target_pinned() => Some("The library is not pinned."),
        Action::SymbolPreviousUnit | Action::SymbolNextUnit if s.symbol_editor.units < 2 => Some("The open symbol has one unit."),
        Action::PageSettings if !matches!(s.ui.view, View::Schematic | View::Board) => Some("The schematic and board editors set the page."),
        Action::AssignFootprints if s.ui.view != View::Schematic => Some("The schematic editor assigns footprints."),
        Action::ToggleDesignBlocks if !matches!(s.ui.view, View::Schematic | View::Board) => Some("The schematic and the board editors show this panel."),
        Action::SimProbe | Action::SimTune if s.ui.view != View::Schematic => Some("The schematic editor probes and tunes."),
        Action::ZoomInHorizontally | Action::ZoomOutHorizontally | Action::ZoomInVertically | Action::ZoomOutVertically | Action::ZoomUndo | Action::ZoomRedo
            if s.simulator.as_ref().is_none_or(|simulator| simulator.run.is_none()) =>
        {
            Some("Plot a simulation first.")
        }
        Action::ZoomUndo if s.simulator.as_ref().is_some_and(|simulator| simulator.zoom_undo.is_empty()) => Some("No zoom to undo."),
        Action::ZoomRedo if s.simulator.as_ref().is_some_and(|simulator| simulator.zoom_redo.is_empty()) => Some("No zoom to redo."),
        Action::SimProbe | Action::SimTune | Action::SimNewTab | Action::SimEditAnalysis | Action::SimSaveWorkbook | Action::SimSaveWorkbookAs if s.simulator.is_none() => Some("Open the simulator first."),
        Action::UnfoldBus if super::super::tools::find_bus(s).is_none() => Some("Select a bus, or point at one."),
        Action::PlaceNextUnit if !super::super::tools::selected_sheet_symbol(s) => Some("Select one symbol first."),
        Action::SheetUndoSegment | Action::SheetPosture | Action::SheetDeleteLastPoint | Action::SheetCloseOutline if !super::super::tools::sheet_drawing(s) => Some("Start the wire tool first."),
        Action::PlacePin | Action::SymbolRectangle | Action::SymbolCircle | Action::SymbolArc | Action::SymbolLines | Action::SymbolPolygon | Action::SymbolTextBox | Action::SymbolAnchor | Action::PlaceText if s.ui.view == View::Symbol && s.symbol_editor.open.is_none() => Some("Open a symbol first."),
        Action::PlacePin | Action::SymbolRectangle | Action::SymbolCircle | Action::SymbolArc | Action::SymbolLines | Action::PlaceText if s.ui.view == View::Symbol && s.symbol_drawing_locked().is_some() => Some("The open symbol derives from another; its drawing is the parent's."),
        Action::Rotate | Action::RotateCw | Action::MirrorH | Action::MirrorV if s.shown_selection().is_empty() => Some("Select something first."),
        Action::EditLibSymbol if s.ui.view == View::Symbol && s.symbol_editor.schematic_symbol.is_none() => Some("The open symbol is a library symbol."),
        Action::EditLibSymbol if s.selected_library_symbol().is_none() => Some("Select a symbol first."),
        Action::GerbZoomPage if !s.gerbview.page_sheet => Some("Show the page border first."),
        Action::GroupEnter if s.selected_group().is_none() => Some("Select one group first."),
        Action::GroupLeave if s.entered_group().is_none() => Some("No group is entered."),
        Action::ViewBoard if !s.board_drawn() => Some("The project has no board."),
        Action::ViewSchematic if sheets.is_none() => Some("The project has no schematic."),
        Action::LeaveSheet | Action::SheetUp if sheets.and_then(|x| x.parent()).is_none() => Some("The root sheet has no parent sheet."),
        Action::SheetBack if sheets.is_none_or(|x| x.back.is_empty()) => Some("The navigation history has no earlier sheet."),
        Action::SheetForward if sheets.is_none_or(|x| x.forward.is_empty()) => Some("The navigation history has no later sheet."),
        Action::KeepRoutes | Action::DiscardRoutes if !super::super::tools::autoroute_review_open(s) => Some("No autoroute review is open."),
        Action::AcceptProposal | Action::RejectProposal if s.doc.agent.proposal.is_none() => Some("No agent proposal waits."),
        Action::AcceptProposal if s.proposal_stale() => Some("The proposal no longer applies."),
        Action::FollowAgent if s.newest_cursor().is_none() => Some("No agent has edited yet."),
        Action::StopAgent if !s.agent_bar.busy() && s.agent_bar.warm.is_none() && s.agents.sessions.is_empty() && s.agents_at_work().is_none() => Some("No agent runs."),
        Action::KeepAgentRun | Action::UndoAgentRun if s.agents.run_card.is_none() => Some("No agent run to settle."),
        Action::AgentBar | Action::AgentMode if s.engine.is_none() => Some("Open a project first."),
        Action::ZoomSelection if s.ui.view == View::Board3d => Some("The 3D viewer has no selection."),
        Action::ZoomSelection if s.ui.view == View::Gerber => Some("The Gerber viewer has no selection."),
        Action::FootprintExportView if s.ui.view != View::Footprint => Some("Open a footprint in the footprint editor first."),
        Action::FootprintExportView if s.footprint_editor.open.is_none() => Some("Open a footprint first."),
        Action::LayerInner(n) if matches!(s.ui.view, View::Board | View::Footprint) && s.copper().len() < usize::from(n) + 2 => Some("The board has no such inner layer."),
        Action::Swap if s.ui.view != View::Symbol && s.shown_selection().len() < 2 => Some("Select two or more items first."),
        Action::DrawArcPosture if super::super::tools::draw_tool(s).is_some_and(|d| !d.is_arc()) => Some("Only the arc tool has a posture."),
        Action::DrawWidthUp | Action::DrawWidthDown if super::super::tools::draw_tool(s).is_some_and(|d| !d.has_width()) => Some("This shape has no line width."),
        Action::DrawCloseOutline if super::super::tools::draw_tool(s).is_some_and(|d| !d.can_close_outline()) => Some("Only the polygon, zone and rule area tools have an outline to close."),
        Action::DrawDimensionArrows if super::super::tools::draw_tool(s).is_some_and(|d| !d.has_arrows()) => Some("This dimension has no arrows to turn."),
        Action::DrawDeleteLastPoint if super::super::tools::draw_tool(s).is_some_and(|d| !d.can_undo_point()) => Some("This tool has no point to delete."),
        Action::HighlightNetSelection if s.shown_selection().is_empty() => Some("Select a pad, track, via or zone first."),
        Action::DiffFootprint if s.selected_footprint().is_none() => Some("Select a footprint first."),
        Action::BoardEdit(super::super::tools::edit_keys::Edit::AutoplaceFields) if s.ui.view == View::Schematic && s.shown_selection().is_empty() && s.ui.pointer.is_none() => Some("Select a symbol, sheet or label first."),
        Action::Properties if s.shown_selection().is_empty() && s.ui.pointer.is_none() => Some("Select an item first."),
        Action::DiffSymbol if s.compared_symbol().is_none() => Some("Select a symbol first."),
        Action::SheetDeleteLastPoint | Action::SheetCloseOutline if !matches!(super::super::tools::sheet_drawing_kind(s), Some(super::super::tools::SheetDrawKind::RuleArea)) => Some("The rule area tool has points to delete and an outline to close."),
        Action::Command(id) => super::super::kicad_action::disabled(s, id),
        _ => None,
    }
}
