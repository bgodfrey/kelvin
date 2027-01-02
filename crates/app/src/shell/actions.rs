use super::*;

impl State {
    pub fn run(&mut self, a: Action) {
        if !crate::ai_switch::visible(self, a) || self.tour_refuses(a) {
            return;
        }
        crate::usage::in_use(self);
        self.wake_next_frame();
        let before = self.ui.common.input_hotkey_feedback.then(|| status_flash::shown(self));
        self.ui.feedback.command = keymap::action_id(a); self.run_unflashed(a);
        tools::hold_view_only(self);
        if let Some(before) = before {
            status_flash::note(self, &before);
        }
    }

    pub(super) fn run_unflashed(&mut self, a: Action) {
        if self.product.is_some() {
            match a {
                Action::Save => { assembly::save(self); return; }
                Action::Undo | Action::Redo => { assembly::history(self,a==Action::Redo); return; }
                Action::ToggleChecks => { if let Some(p) = self.product.as_mut() { p.hide_checks = !p.hide_checks; } return; }
                _ => {}
            }
        }
        if self.view_only() {
            if a == Action::Properties {
                self.show_inspector();
                return;
            }
            if view_only::needs_edit(a) {
                self.refused_view_only("Editing is off");
                return;
            }
        }
        if tools::rotate_swallows(self, a) {
            return;
        }
        if self.vcs.compare.is_some() {
            if a != Action::QuitEditor {
                return;
            }
            self.compare_close();
        }
        if self.ds.is_some() && drawing_sheet_editor::run(self, a) {
            return;
        }
        if self.bom_shown() && crate::fields_table::keys::takes(self, a) {
            return;
        }
        if a == Action::RouteAutoroute { workspace::split::focus(self, View::Board); }
        let view = self.ui.view.canvas();
        if self.ui.view == View::Footprint && (tools::pad_action(self, a) || tools::draw_action(self, a)) {
            return;
        }
        if (self.ui.view == View::Board && (tools::draw_action(self, a) || tools::route_action(self, a))) || (self.ui.view == View::Schematic && tools::sheet_draw_action(self, a)) {
            return;
        }
        if (self.ui.view == View::Gerber && self.gerbview_takes(a)) || (self.ui.view == View::Board3d && self.run_3d(a)) {
            return;
        }
        if self.toggle_appearance(a) {
            return;
        }
        if matches!(a, Action::Delete | Action::Cut) && self.tools.select.picking() {
            return self.say(feedback::Kind::Refusal { near: None }, "Choose an item first", "Finish the selection or press Esc.");
        }
        if matches!(a, Action::Properties | Action::Copy | Action::Cut | Action::Delete) {
            tools::edit_keys::target(self);
        }
        match a {
            Action::Find
                if (self.ui.view == View::Schematic && self.sheets.is_some())
                    || (self.ui.view == View::Board && self.engine.as_ref().is_some_and(|engine| engine.design().board.is_some())) =>
            {
                find_bar::open(self);
            }
            Action::Palette | Action::Find => {
                if crate::dialogs::keep_draft(self, "Search or run a command") { return; }
                self.ui.palette_open = !self.ui.palette_open || a == Action::Find;
                self.ui.query = TextEdit::new(if a == Action::Find { "@" } else { "" });
                self.ui.palette_index = 0;
                crate::dialogs::remember(self);
                palette::change_form(self, |s| s.palette.form = None);
            }
            Action::TogglePanels => dock::toggle_focus(self, dock::via_of(self)),
            Action::ToggleLayers | Action::ToggleHierarchy => dock::files::in_design(self, true, |s| dock::toggle(s, dock::Side::Left, dock::via_of(s))),
            Action::ToggleInspector => dock::toggle(self, dock::Side::Right, dock::via_of(self)),
            Action::Properties if self.ui.view == View::Symbol => {
                if !crate::dialogs::sch::pin_properties::open(self) {
                    crate::dialogs::sch::lib_shape_properties::open(self);
                }
            }
            Action::Properties => {
                let dialog = self.doc.selection.as_ref().and_then(|selection| selection.actions.iter().copied().find(|action| action.is_properties_dialog()));
                if let Some(action) = dialog {
                    if !tools::inplace::properties(self, action) {
                        self.item_action(action);
                    }
                } else if !self.shown_selection().is_empty() {
                    dock::set_open(self, dock::Side::Right, true, dock::Via::Key);
                    self.ui.focus_properties = true;
                }
            }
            Action::ToggleChecks => {
                if self.versions_yield_to_checks() || self.xray_yields_to_checks() { return; } let opened = dock::toggle_checks(self);
                if opened && self.checks.running.is_none() {
                    match self.ui.view {
                        View::Board => self.show_checker(checks::Checker::Design),
                        View::Schematic => self.show_checker(checks::Checker::Electrical),
                        _ => {}
                    }
                }
            }
            Action::RunErc => self.run_erc(),
            Action::UseFootprintDefault => footprint_offer::use_default(self),
            Action::CancelCheck => self.cancel_check(),
            Action::CancelAutoplace => self.cancel_autoplace(),
            Action::StopPlugin => {
                self.stop_plugin();
            }
            Action::PrevMarker => self.step_marker(false),
            Action::NextMarker => self.step_marker(true),
            Action::ExcludeMarker => checks::edit::exclude_selected(self),
            Action::HighlightNet => self.highlight_net_under_pointer(),
            Action::ClearHighlight => self.clear_highlight(), Action::Focus(lens) => self.set_lens(lens), Action::ToggleXray => self.toggle_xray(), Action::Crosstalk => self.show_crosstalk(), Action::Panel(id) => self.open_plugin(id, &mut rune::Tx::default()), Action::CompareVersions => self.toggle_versions(), Action::ExportAllVersions => self.export_all_versions(),
            Action::HighlightNetSelection => self.highlight_net_selection(),
            Action::ToggleNetHighlight => self.toggle_net_highlight(),
            Action::ToggleLastNetHighlight => self.toggle_last_net_highlight(),
            Action::ShowRatsnest => self.toggle_ratsnest(),
            Action::RatsnestMode => self.cycle_ratsnest_mode(),
            Action::RatsnestCurved => self.toggle_curved_ratsnest(),
            Action::NetColorMode => self.cycle_net_color_mode(),
            Action::LocalRatsnest => tools::start_local_ratsnest(self),
            Action::DeleteTool => tools::start_delete_tool(self),
            Action::AppendBoard => self.request_append_board(),
            Action::RepairBoard => self.repair_board(),
            Action::RepairFootprint => self.repair_footprint(),
            Action::Migrate3DModels => crate::dialogs::open(self, &crate::dialogs::pcb::MIGRATE_3D_MODELS),
            Action::AutoplaceSelected => self.autoplace(true),
            Action::AutoplaceOffboard => self.autoplace(false),
            Action::ShowNetInRatsnest => self.net_in_ratsnest(false),
            Action::HideNetInRatsnest => self.net_in_ratsnest(true),
            Action::ToggleNetNavigator => dock::files::in_design(self, self.net_navigator.is_some(), net_navigator::toggle),
            Action::ToggleNetInspector => net_inspector::toggle(self),
            Action::ToggleSearch => search_pane::toggle(self),
            Action::TogglePartsPanel => parts_panel::toggle(self),
            Action::ToggleLeftDock => dock::toggle(self, dock::Side::Left, dock::via_of(self)),
            Action::ProjectFiles => dock::files::toggle(self),
            Action::ToggleBottomDock => dock::toggle(self, dock::Side::Bottom, dock::via_of(self)),
            Action::ShowAllBoardLayers => layers_panel::layer_menu::pick(self, layers_panel::layer_menu::LayerPick::ShowAll),
            Action::LayerPresetSwitcher => layers_panel::presets::open_switcher(self),
            Action::ViewportSwitcher => layers_panel::viewports::open_switcher(self),
            Action::V3dPresetSwitcher => self.open_switcher_3d(false),
            Action::V3dViewportSwitcher => self.open_switcher_3d(true),
            Action::SchHighlightNet => sch_highlight::highlight_net_under_pointer(self),
            Action::SchHighlightNets => tools::start_highlight_nets(self),
            Action::SchClearHighlight => sch_highlight::clear(self),
            Action::FindNetInNavigator => dock::files::in_design(self, false, net_navigator::find_net),
            Action::NextNetItem => net_navigator::step(self, true),
            Action::PreviousNetItem => net_navigator::step(self, false),
            Action::ToggleDesignBlocks => dock::files::in_design(self, self.design_blocks.is_some(), design_blocks::toggle),
            Action::AssignFootprints => self.open_footprint_assignment(),
            Action::PageSettings => {
                palette::open_form(self, if self.ui.view == View::Schematic { "schematic.set_page_settings" } else { "board.set_page_settings" });
                self.ui.palette_open = true;
                palette::form::check(self);
            }
            Action::SymbolAddToSchematic => {
                if let Some(lib_id) = self.symbol_editor.open.clone()
                    && self.sheets.is_some()
                {
                    self.set_view(View::Schematic);
                    tools::start_symbol_place(self, lib_id, false);
                }
            }
            Action::SymbolNewSymbol => crate::dialogs::sch::new_symbol::open(self),
            Action::SymbolSaveLibraryAs => {
                palette::open_form(self, "symbol_library.save_as");
                self.ui.palette_open = true;
                palette::form::check(self);
            }
            Action::Swap if self.ui.view == View::Symbol => {
                self.symbol_edit_selection("lib_item.swap", json!({}));
            }
            Action::Swap => {
                let ids: Vec<String> = self.shown_selection().iter().map(Kiid::to_string).collect();
                if ids.len() > 1 {
                    self.run_command("item.swap", json!({ "ids": ids }));
                }
            }
            Action::SymbolPreviousUnit => self.step_symbol_unit(-1),
            Action::SymbolNextUnit => self.step_symbol_unit(1),
            Action::SymbolShowHiddenPins | Action::SymbolShowHiddenFields => {
                let prefs = &mut self.ui.symbol_editor;
                let flag = if a == Action::SymbolShowHiddenPins { &mut prefs.show_hidden_lib_pins } else { &mut prefs.show_hidden_lib_fields };
                *flag = !*flag;
                crate::dialogs::save_app_settings(new_symbol_editor_settings, &self.ui.symbol_editor);
                self.rebuild_symbol(false);
            }
            Action::SymbolShowElectricalTypes => {
                self.symbol_editor.hide_electrical_types = !self.symbol_editor.hide_electrical_types;
                self.ui.symbol_editor.show_pin_electrical_type = !self.symbol_editor.hide_electrical_types;
                crate::dialogs::save_app_settings(new_symbol_editor_settings, &self.ui.symbol_editor);
                self.rebuild_symbol(false);
            }
            Action::SymbolShowPinNumbers => self.symbol_editor.pin_numbers_forced = !self.symbol_editor.pin_numbers_forced,
            Action::SymbolPreviousSymbol => self.step_symbol(-1),
            Action::SymbolNextSymbol => self.step_symbol(1),
            Action::SymbolSyncedPins => self.symbol_editor.synced_pins = Some(!self.synced_pins_on()),
            Action::LibraryTreeToggle | Action::LibraryTreeHide => dock::toggle(self, dock::Side::Left, dock::via_of(self)),
            Action::LibraryTreeSearch => {
                dock::set_open(self, dock::Side::Left, true, dock::Via::Key);
                if self.ui.view == View::Footprint {
                    self.footprint_editor.focus = true;
                    self.footprint_editor.layers_shown = false;
                } else {
                    self.symbol_editor.focus = true;
                }
            }
            Action::LibraryPin | Action::LibraryUnpin => {
                let pinned = a == Action::LibraryPin;
                if self.ui.view == View::Footprint {
                    self.footprint_pin_library(pinned);
                } else {
                    self.symbol_pin_library(pinned);
                }
            }
            Action::NewTab | Action::NextTab | Action::PreviousTab | Action::SplitView | Action::FocusLeftHalf | Action::FocusRightHalf | Action::SplitViewModel | Action::SplitSchematic3d | Action::SwapSplitSides | Action::ToggleSplitLink | Action::SplitWithSchematic | Action::SplitWithBoard | Action::SplitWith3d | Action::CloseSplit | Action::FullWidthPane | Action::ToggleBoardCheck | Action::ToggleBom | Action::CopyCircuit | Action::PasteCircuit => workspace::run(self, a),
            Action::ViewOnly => self.toggle_view_only(),
            Action::ViewBoard => self.set_view(View::Board),
            Action::ViewSchematic => self.set_view(View::Schematic),
            Action::FootprintEditor => self.show_footprint_editor(),
            Action::ExportFootprint | Action::InsertFootprint | Action::FootprintExportView if self.ui.view == View::Footprint && !self.commit_footprint_text() => {}
            Action::ExportFootprint if self.ui.view == View::Footprint => self.footprint_editor.export_requested = true,
            Action::InsertFootprint if self.ui.view == View::Footprint => self.save_footprint_to_board(true),
            Action::ImportSheetGraphics => self.open_sheet_import(),
            Action::SyncSheetPins => sheet_sync::open_selected(self),
            Action::SyncAllSheetsPins => sheet_sync::open_all(self),
            Action::SymbolEditor => self.show_symbol_editor(),
            Action::EditLibFpInFpEditor => self.edit_library_footprint(),
            Action::EditLibSymbol => self.edit_library_symbol(),
            Action::GroupEnter => self.enter_group(),
            Action::GroupLeave => self.leave_group(true),
            Action::ClearSelection => tools::cancel(self),
            Action::Measure => tools::start_measure(self),
            Action::DrawMicrowaveLine => tools::start_microwave_line(self),
            Action::SelectionTool if self.ui.view == View::Gerber => self.run_gerbview(Action::SelectionTool),
            Action::SelectionTool => tools::selection_tool(self),
            Action::SelectRect => tools::set_lasso_mode(self, false),
            Action::SelectLasso => tools::set_lasso_mode(self, true),
            Action::SelectNet => tools::select_net(self),
            Action::SelectConnection => tools::select_connection(self),
            Action::BoardEdit(edit) => tools::edit_keys::run(self, edit),
            Action::SelectNode => tools::select_node(self),
            Action::RepeatItem if self.ui.view == View::Symbol => self.symbol_repeat_pin(),
            Action::RepeatItem => repeat::repeat(self),
            Action::SelectOnSchematic => self.show_counterpart(View::Schematic),
            Action::SelectOnPcb => self.show_counterpart(View::Board),
            Action::SelectSameSheet => tools::select_same_sheet(self),
            Action::FindSimilar => self.find_similar(),
            Action::DeselectNet => tools::deselect_net(self),
            Action::SelectUnconnected => tools::select_unconnected(self),
            Action::GrabUnconnected => tools::grab_unconnected(self),
            Action::SelectionFilter => tools::toggle_filter(self),
            Action::Move => tools::start_move(self),
            Action::MoveIndividually => tools::start_move_individually(self),
            Action::MoveWithReference => tools::start_reference(self, false),
            Action::CopyWithReference => tools::start_reference(self, true),
            Action::Command(id) => self.run_kicad_action(id),
            Action::Skip => tools::skip(self),
            Action::PlacePin => tools::start_symbol_draw(self, tools::SymbolDrawKind::Pin),
            Action::SymbolRectangle if self.ui.view == View::Schematic => tools::start_sheet_draw(self, tools::SheetDrawKind::Rectangle),
            Action::SymbolCircle if self.ui.view == View::Schematic => tools::start_sheet_draw(self, tools::SheetDrawKind::Circle),
            Action::SymbolArc if self.ui.view == View::Schematic => tools::start_sheet_draw(self, tools::SheetDrawKind::Arc),
            Action::SymbolRectangle => tools::start_symbol_draw(self, tools::SymbolDrawKind::Rectangle),
            Action::SymbolCircle => tools::start_symbol_draw(self, tools::SymbolDrawKind::Circle),
            Action::SymbolArc => tools::start_symbol_draw(self, tools::SymbolDrawKind::Arc),
            Action::SymbolLines => tools::start_symbol_draw(self, tools::SymbolDrawKind::Polyline),
            Action::SymbolPolygon => tools::start_symbol_draw(self, tools::SymbolDrawKind::Polygon),
            Action::SymbolTextBox => tools::start_symbol_draw(self, tools::SymbolDrawKind::TextBox),
            Action::SymbolAnchor => tools::start_symbol_draw(self, tools::SymbolDrawKind::Anchor),
            Action::PlaceText => tools::start_symbol_draw(self, tools::SymbolDrawKind::Text),
            Action::DragKeep => tools::start_drag(self),
            Action::UnfoldBus => chooser::open_unfold(self),
            Action::PlaceDesignBlock => chooser::open_blocks(self, false),
            Action::PlaceLinkedDesignBlock => design_blocks::place_linked(self),
            Action::EditDesignBlockProperties => palette::open_form(self, "design_block.set_properties"),
            Action::DrawSheetFromBlock => chooser::open_blocks(self, true),
            Action::DrawBezier if self.ui.view == View::Symbol => tools::start_symbol_draw(self, tools::SymbolDrawKind::Bezier),
            Action::DrawBezier => tools::start_sheet_draw(self, tools::SheetDrawKind::Bezier),
            Action::DrawTextBox => tools::start_sheet_draw(self, tools::SheetDrawKind::TextBox),
            Action::DrawTable => tools::start_sheet_draw(self, tools::SheetDrawKind::Table),
            Action::DrawRuleArea => tools::start_sheet_draw(self, tools::SheetDrawKind::RuleArea),
            Action::PlaceImage => tools::start_sheet_draw(self, tools::SheetDrawKind::Image),
            Action::ImportSheet => tools::request_sheet_file(self, false),
            Action::DrawSheetFromFile => tools::request_sheet_file(self, true),
            Action::PlaceClassLabel => tools::start_sheet_draw(self, tools::SheetDrawKind::ClassLabel),
            Action::PlaceSheetPin => tools::start_sheet_draw(self, tools::SheetDrawKind::SheetPin),
            Action::PlaceNextUnit => tools::start_next_unit(self),
            Action::PlaceSymbol | Action::PlacePower if self.ui.common.input_immediate_actions => chooser::open(self, a == Action::PlacePower),
            Action::PlaceSymbol => tools::start_sheet_draw(self, tools::SheetDrawKind::Symbol),
            Action::PlaceSchText => tools::start_sheet_draw(self, tools::SheetDrawKind::Text),
            Action::DrawSheet => tools::start_sheet_draw(self, tools::SheetDrawKind::Sheet),
            Action::PlaceBusEntry => tools::start_sheet_draw(self, tools::SheetDrawKind::BusEntry),
            Action::PlacePower => tools::start_sheet_draw(self, tools::SheetDrawKind::Power),
            Action::DrawWires => tools::start_sheet_draw(self, tools::SheetDrawKind::Wire),
            Action::DrawBuses => tools::start_sheet_draw(self, tools::SheetDrawKind::Bus),
            Action::DrawGraphicLines => tools::start_sheet_draw(self, tools::SheetDrawKind::Line),
            Action::PlaceJunction => tools::start_sheet_draw(self, tools::SheetDrawKind::Junction),
            Action::PlaceNoConnect => tools::start_sheet_draw(self, tools::SheetDrawKind::NoConnect),
            Action::PlaceLabel => tools::start_sheet_draw(self, tools::SheetDrawKind::Label),
            Action::PlaceGlobalLabel => tools::start_sheet_draw(self, tools::SheetDrawKind::GlobalLabel),
            Action::PlaceHierLabel => tools::start_sheet_draw(self, tools::SheetDrawKind::HierLabel),
            Action::SheetUndoSegment => self.run(Action::Delete),
            Action::SheetPosture | Action::SheetDeleteLastPoint | Action::SheetCloseOutline => {}
            Action::AnnotateAuto => self.ui.eeschema.annotation_automatic = !self.ui.eeschema.annotation_automatic,
            Action::DrillOrigin => tools::start_drill_origin(self),
            Action::GridSetOrigin => tools::start_grid_origin(self),
            Action::ZoomTool => tools::start_zoom_area(self),
            Action::GridResetOrigin => tools::reset_grid_origin(self),
            Action::DrillResetOrigin => tools::set_drill_origin(self, kelvin_engine::geom::V2::ZERO),
            Action::MagneticSnapActiveLayer | Action::MagneticSnapAllLayers | Action::MagneticSnapToggle => self.change_snap_mode(a),
            Action::CycleArcEditMode => tools::cycle_arc_edit_mode(self),
            Action::ArcKeepCenter => tools::set_arc_edit_mode(self, 0),
            Action::ArcKeepEndpoint => tools::set_arc_edit_mode(self, 1),
            Action::ArcKeepRadius => tools::set_arc_edit_mode(self, 2),
            Action::BoardLineModeFree | Action::BoardLineMode90 | Action::BoardLineMode45 | Action::BoardLineModeNext => self.change_angle_snap_mode(a),
            Action::LineModeFree | Action::LineMode90 | Action::LineMode45 | Action::LineModeNext => {
                let mode = match a {
                    Action::LineModeFree => 0,
                    Action::LineMode90 => 1,
                    Action::LineMode45 => 2,
                    _ => (self.ui.eeschema.drawing_line_mode + 1) % 3,
                };
                self.ui.eeschema.drawing_line_mode = mode;
                tools::refresh_sheet_draw(self);
            }
            Action::Rotate | Action::RotateCw | Action::MirrorH | Action::MirrorV if self.ui.view == View::Schematic => {
                let ids: Vec<String> = self.shown_selection().iter().map(Kiid::to_string).collect();
                if !ids.is_empty() {
                    let (command, extra) = match a {
                        Action::Rotate => ("item.rotate", json!({ "clockwise": false })),
                        Action::RotateCw => ("item.rotate", json!({ "clockwise": true })),
                        Action::MirrorH => ("item.mirror", json!({ "flip": "left_right" })),
                        _ => ("item.mirror", json!({ "flip": "top_bottom" })),
                    };
                    if !tools::turn(self, command, extra.clone()) {
                        let mut args = extra;
                        args["ids"] = json!(ids);
                        self.run_command(command, args);
                    }
                }
            }
            Action::Rotate | Action::RotateCw | Action::MirrorH | Action::MirrorV if self.ui.view == View::Symbol => {
                let (command, extra) = match a {
                    Action::Rotate => ("lib_item.rotate", json!({ "direction": "ccw" })),
                    Action::RotateCw => ("lib_item.rotate", json!({ "direction": "cw" })),
                    Action::MirrorH => ("lib_item.mirror", json!({ "flip": "left_right" })),
                    _ => ("lib_item.mirror", json!({ "flip": "top_bottom" })),
                };
                if !tools::turn(self, command, extra.clone()) {
                    self.symbol_edit_selection(command, extra);
                }
            }
            Action::View3d if self.ui.view == View::Board3d => self.set_view(View::Board),
            Action::View3d => self.show_3d_view(),
            Action::ExportIdf | Action::ExportHyperlynx | Action::ExportVrml | Action::ExportSpecctraDsn => self.export_board(a),
            Action::GenerateGerbers => self.generate_gerbers(),
            Action::GenerateDrill | Action::GeneratePosition => self.fab_board(a),
            Action::GenerateD356 | Action::GenerateReport | Action::GeneratePcbBom | Action::ExportGencad | Action::ExportCmp => self.board_outputs(a),
            Action::ExportIpc2581 | Action::ExportOdb => self.board_files(a),
            Action::ExportStep => self.export_3d_model(),
            Action::CollectModels => self.collect_3d_models(),
            Action::Plot => self.plot(),
            Action::Print => self.print(),
            Action::GenerateBom => self.generate_bom(),
            Action::ExportNetlist => self.export_netlist(),
            Action::GenerateBomLegacy => self.open_bom_dialog(),
            Action::ImportNonKicadSchematic => self.import_non_kicad_schematic(),
            Action::OpenNonKicadBoard => self.open_non_kicad_board(),
            Action::SelectAll => {
                let ids = match (self.ui.view, &self.sheets) {
                    (View::Symbol, _) => self.symbol_editor.parts.iter().map(|p| p.id).collect(),
                    (View::Board | View::Footprint | View::Schematic, _) => {
                        let everything = tools::Area::Rect { lo: V2::new(i32::MIN / 2, i32::MIN / 2), hi: V2::new(i32::MAX / 2, i32::MAX / 2), touching: false };
                        tools::editor(self).area(self, &everything).into_iter().collect()
                    }
                    _ => self.doc.components.iter().filter_map(|c| c.footprint_id).collect(),
                };
                self.set_selection(ids);
            }
            Action::UnselectAll => self.set_selection(HashSet::new()),
            Action::HelpOnline | Action::GettingStarted | Action::GetInvolved | Action::Donate => self.open_help(a),
            Action::ReportBug => self.report_bug(),
            Action::Redo | Action::Cut | Action::Paste | Action::PasteSpecial if tools::moving(self) => bell::ring(),
            Action::Copy => self.request_clipboard(clipboard::Clip::Copy),
            Action::DrawSheetOnClipboard => self.request_clipboard(clipboard::Clip::SheetImage),
            Action::CopyAsText => self.request_clipboard(clipboard::Clip::CopyAsText),
            Action::Cut => self.request_clipboard(clipboard::Clip::Cut),
            Action::Paste => self.request_clipboard(clipboard::Clip::Paste),
            Action::PasteSpecial => self.request_clipboard(clipboard::Clip::PasteSpecial),
            Action::Delete if tools::moving(self) => tools::delete_moving(self),
            Action::Delete if self.ui.view == View::Symbol => {
                if self.symbol_edit_selection("lib_item.delete", json!({})) {
                    std::sync::Arc::make_mut(&mut self.selected).clear();
                }
            }
            Action::Delete => {
                let ids: Vec<String> = self.shown_selection().iter().map(Kiid::to_string).collect();
                if !ids.is_empty() {
                    std::sync::Arc::make_mut(&mut self.selected).clear();
                    let command = if self.ui.view == View::Footprint { "footprint_item.delete" } else { "item.delete" };
                    self.run_command(command, json!({ "ids": ids }));
                }
            }
            Action::Undo if tools::moving(self) || matches!(self.tools.active, Some(tools::Active::PointEdit(_))) => tools::cancel(self),
            Action::Undo => self.history(false),
            Action::Redo => self.history(true),
            Action::Save if self.ui.view == View::Footprint => self.save_open_footprint(),
            Action::Save if self.ui.view == View::Symbol => self.save_open_symbol(),
            Action::Save => project_less_save::save(self),
            Action::New => self.run(Action::NewProject),
            Action::Open => self.run(Action::OpenProject),
            Action::SaveAs => self.request_save_board(false),
            Action::SaveCopy => self.request_save_board(true),
            Action::QuitEditor => self.quit_editor(),
            Action::SaveAll => self.save_all(),
            Action::Components if self.engine.is_some() => crate::components::open(self),
            Action::ShowSymbolBrowser if self.engine.is_some() => self.open_symbol_viewer(),
            Action::ShowFootprintBrowser if self.engine.is_some() => self.open_footprint_viewer(),
            Action::FootprintExportView if self.ui.view == View::Footprint => self.footprint_editor.view_png_requested = true,
            Action::FootprintExportView => self.say(feedback::Kind::Refusal { near: None }, "Export View as PNG", "Open a footprint in the footprint editor first."),
            Action::PreviousFootprint => self.iterate_footprint(-1),
            Action::NextFootprint => self.iterate_footprint(1),
            Action::FootprintAutoZoom => self.toggle_footprint_autozoom(),
            Action::FinishInteractive => tools::finish_interactive(self),
            Action::ExpandAll => self.expand_all_libraries(true),
            Action::CollapseAll => self.expand_all_libraries(false),
            Action::Revert => self.revert(),
            Action::ZoomFit => self.fit(self.ui.view, !self.ui.by_key),
            Action::ZoomRedraw => self.refresh(if self.ui.view == View::Board { BoardChange::Whole } else { BoardChange::None }),
            Action::ZoomFitObjects => self.zoom_to_objects(!self.ui.by_key),
            Action::ZoomSelection => self.zoom_to_selection(!self.ui.by_key),
            Action::ZoomIn | Action::ZoomOut | Action::V3dZoomInCenter | Action::V3dZoomOutCenter => self.zoom_by_step(a),
            Action::ToggleUnits => {
                self.doc.cursor.units = if self.doc.cursor.units == Units::Mm { self.imperial_unit } else { Units::Mm };
            }
            Action::InchUnits | Action::MilUnits | Action::MetricUnits => {
                let unit = match a {
                    Action::InchUnits => Units::Inch,
                    Action::MilUnits => Units::Mil,
                    _ => Units::Mm,
                };
                if unit != Units::Mm {
                    self.imperial_unit = unit;
                }
                self.doc.cursor.units = unit;
            }
            Action::ShowDatasheet => self.show_datasheet(),
            Action::ShowContextMenu => tools::show_context_menu(self),
            Action::CursorSmallCrosshairs => tools::set_cursor_mode(self, 0),
            Action::CursorFullCrosshairs => tools::set_cursor_mode(self, 1),
            Action::Cursor45Crosshairs => tools::set_cursor_mode(self, 2),
            Action::ToggleCursor => tools::toggle_cursor(self),
            Action::ToggleBoundingBoxes => tools::toggle_bounding_boxes(self),
            Action::TogglePolarCoords => match self.ui.view {
                View::Board => self.ui.pcbnew.editing_polar_coords ^= true,
                View::Footprint => self.ui.footprint_editor.editing_polar_coords ^= true,
                _ => {}
            },
            Action::ResetLocalCoordinates => {
                if self.ui.view != View::Board3d
                    && let Some(at) = tools::pointer_snapped(self)
                {
                    self.local_origins[self.ui.view.canvas()] = at;
                }
            }
            Action::ToggleGrid => tools::toggle_grid(self),
            Action::ToggleGridOverrides => tools::toggle_grid_overrides(self),
            Action::GridFast1 | Action::GridFast2 | Action::GridFastCycle => {
                let index = grid_slot(self.ui.view);
                let (first, second) = tools::window(self).map_or((0, 0), |window| (window.grid.fast_grid_1.max(0) as usize, window.grid.fast_grid_2.max(0) as usize));
                let target = match a {
                    Action::GridFast1 => first,
                    Action::GridFast2 => second,
                    _ if self.ui.grid[index] == first => second,
                    _ => first,
                };
                self.ui.grid[index] = target.min(self.ui.grids[index].len() - 1);
            }
            Action::PanUp | Action::PanDown | Action::PanLeft | Action::PanRight if self.ui.view != View::Board3d => {
                let step = 10.0 * self.grid() as f64 / tools::editor(self).nm_per_iu();
                let canvas = &mut self.canvases[view];
                let [dx, dy] = canvas.world_direction(match a {
                    Action::PanUp => [0.0, -step],
                    Action::PanDown => [0.0, step],
                    Action::PanLeft => [-step, 0.0],
                    _ => [step, 0.0],
                });
                canvas.jump_to(([canvas.center[0] + dx, canvas.center[1] + dy], canvas.points_per_nm));
            }
            Action::EditValues => tools::inplace::edit_values(self),
            Action::Nudge(dx, dy, fine) => tools::route::nudge::run(self, dx, dy, fine),
            Action::CursorStep(dx, dy, fast) if self.ui.view != View::Board3d => {
                let step = self.grid() as f64 / tools::editor(self).nm_per_iu() * if fast { 10.0 } else { 1.0 };
                let [width, height] = self.canvases[view].viewport();
                let [point_x, point_y] = self.ui.pointer.unwrap_or([width as f32 / 2.0, height as f32 / 2.0]);
                let [dx, dy] = self.canvases[view].grid_direction(dx, dy);
                let (across, down) = (f64::from(dx) * step, f64::from(dy) * step);
                let from = self.canvases[view].world_at([f64::from(point_x), f64::from(point_y)]);
                let carried = tools::arrow_key(self, dx, dy, fast, V2::new(across.round() as i32, down.round() as i32));
                let to = carried.unwrap_or_else(|| {
                    let moved = V2::new((from[0] + across).round() as i32, (from[1] + down).round() as i32);
                    self.ui.pointer = Some(tools::screen(self, moved));
                    tools::pointer_snapped(self).unwrap_or(moved)
                });
                let mut at = tools::screen(self, to);
                if at[0] < 0.0 || at[1] < 0.0 || f64::from(at[0]) > width || f64::from(at[1]) > height {
                    let canvas = &mut self.canvases[view];
                    canvas.jump_to(([canvas.center[0] + across, canvas.center[1] + down], canvas.points_per_nm));
                    at = tools::screen(self, to);
                }
                self.place_pointer(at);
                self.tools.keyed = Some(at);
                tools::moved(self, at, &mut Tx::default());
            }
            Action::CursorClick | Action::CursorDblClick if self.ui.view != View::Board3d => tools::click_at_cursor(self, a == Action::CursorDblClick),
            Action::CenterOnCursor if self.ui.view != View::Board3d => {
                if let Some(at) = tools::pointer_snapped(self) {
                    let canvas = &mut self.canvases[view];
                    canvas.jump_to(([f64::from(at.x), f64::from(at.y)], canvas.points_per_nm));
                }
            }
            Action::CenterSelection if self.ui.view != View::Board3d => {
                if let Some((lo, hi)) = self.selection_bounds() {
                    let canvas = &mut self.canvases[view];
                    canvas.jump_to((
                        [(f64::from(lo.x) + f64::from(hi.x)) / 2.0, (f64::from(lo.y) + f64::from(hi.y)) / 2.0],
                        canvas.points_per_nm,
                    ));
                }
            }
            Action::GridNext | Action::GridPrev => {
                let n = self.ui.grids[view].len();
                let step = if a == Action::GridNext { 1 } else { n - 1 };
                self.ui.grid[view] = (self.ui.grid[view] + step) % n;
            }
            Action::LayerInner(n) => {
                let layer = LayerId(2 + 2 * n);
                if self.active_layer() != layer && self.copper().len() >= usize::from(n) + 2 {
                    self.set_active_layer(layer);
                    self.layer_changed();
                }
            }
            Action::TrackLayerNext => self.change_track_layer(1),
            Action::TrackLayerPrev => self.change_track_layer(-1),
            Action::LayerNext | Action::LayerPrev | Action::LayerTop | Action::LayerBottom | Action::LayerToggle => {
                match a {
                    Action::LayerNext => self.step_layer(1),
                    Action::LayerPrev => self.step_layer(-1),
                    Action::LayerTop => self.set_active_layer(LayerId::F_CU),
                    Action::LayerBottom => self.set_active_layer(LayerId::B_CU),
                    _ => {
                        let pair = self.engine.as_ref().map(|engine| engine.route_layer_pairs().current_layer_pair());
                        let (top, bottom) = pair.map_or((LayerId::F_CU, LayerId::B_CU), |pair| (LayerId(pair.layer_a.0 as u8), LayerId(pair.layer_b.0 as u8)));
                        self.set_active_layer(if self.active_layer() == top { bottom } else { top });
                    }
                }
                self.layer_changed();
            }
            Action::OpacityUp | Action::OpacityDown if self.ui.view == View::Footprint => {
                let layer = i32::from(self.active_layer().0);
                if let Some(pcb) = self.footprint_editor.pcb.as_mut() {
                    pcb.step_layer_alpha(&mut self.canvases[FOOTPRINT].scene, layer, a == Action::OpacityUp);
                }
                self.read_footprint_alphas();
            }
            Action::OpacityUp | Action::OpacityDown => {
                if self.rebuilding.is_some() {
                    self.finish_board_rebuild();
                }
                let layer = i32::from(self.doc.active_layer.0);
                let stepped = self.pcb.as_mut().is_some_and(|pcb| pcb.step_layer_alpha(&mut self.canvases[BOARD].scene, layer, a == Action::OpacityUp));
                if stepped {
                    self.read_layer_alphas();
                }
            }
            Action::CycleLayerColors => {
                let palettes = self.layer_palettes();
                let current = if self.ui.view == View::Gerber { self.gerber_palette() } else { self.ui.layer_colors };
                let i = palettes.iter().position(|&p| p == current).unwrap_or(0);
                self.set_layer_palette(palettes[(i + 1) % palettes.len()]);
                if self.ui.view != View::Gerber {
                    let name = self.ui.layer_colors.name();
                    self.say(feedback::Kind::Info, "Layer colors", format!("{name}. The interface colors stay the same."));
                }
            }
            Action::EnterSheet => {
                let target = match (&self.sheets, self.selected.iter().next()) {
                    (Some(sheets), Some(&id)) if self.selected.len() == 1 => sheets.child(id),
                    _ => None,
                };
                if let Some(index) = target {
                    self.go_to_sheet(index);
                }
            }
            Action::LeaveSheet | Action::SheetUp => {
                if let Some(index) = self.sheets.as_ref().and_then(Sheets::parent) {
                    self.go_to_sheet(index);
                }
            }
            Action::SheetBack => self.navigate(Sheets::back),
            Action::SheetForward => self.navigate(Sheets::forward),
            Action::SheetPrevious | Action::SheetNext => {
                let step = if a == Action::SheetNext { 1 } else { -1 };
                if let Some(index) = self.sheets.as_ref().and_then(|s| s.by_page(step)) {
                    self.go_to_sheet(index);
                }
            }
            Action::AcceptProposal if self.proposal_stale() => self.say(feedback::Kind::Refusal { near: None }, "This proposal no longer applies", "Dismiss it, or ask the agent to propose it again."),
            Action::AcceptProposal => agentbar::accept_or_review(self),
            Action::AgentWorkspace => agentbar::tasks::toggle(self),
            Action::AgentBar => agentbar::toggle(self), Action::AgentMode => agentbar::show_mode_menu(self), Action::WhatsNew => whats_new::open_list(self),
            Action::StopAgent => self.stop_agent(),
            Action::FollowAgent => self.toggle_follow(),
            Action::KeepAgentRun => self.keep_agent_run(),
            Action::UndoAgentRun => self.undo_agent_run(),
            Action::RejectProposal => self.settle_proposal(false),
            Action::ProjectManager
            | Action::NewProject
            | Action::CloneProject
            | Action::OpenProject
            | Action::NewAssembly
            | Action::CloseProject
            | Action::OpenDemoProject
            | Action::ArchiveProject
            | Action::ConvertOldProjects
            | Action::CheckOldFactoryFiles
            | Action::UnarchiveProject
            | Action::BrowseProject
            | Action::NewJobset
            | Action::OpenJobset
            | Action::ManagerSymbolEditor
            | Action::ManagerFootprintEditor
            | Action::OpenTextEditor
            | Action::EditDrawingSheet
            | Action::EditSchematic
            | Action::EditPcb
            | Action::ManagerCalculator => crate::project_manager::run(self, a),
            Action::DrcRuleEditor => self.open_rule_editor(),
            Action::SymbolFieldsTable => self.open_fields_table(),
            Action::ShowSimulator => self.show_simulator(),
            Action::ShowMultiBoard => self.open_multi_board(),
            Action::SimProbe => tools::start_probe(self),
            Action::SimTune => tools::start_tune(self),
            Action::SimNewTab => self.simulator_analysis_open(true),
            Action::ZoomInHorizontally => self.simulator_plot_zoom(true, false, true),
            Action::ZoomOutHorizontally => self.simulator_plot_zoom(true, false, false),
            Action::ZoomInVertically => self.simulator_plot_zoom(false, true, true),
            Action::ZoomOutVertically => self.simulator_plot_zoom(false, true, false),
            Action::ZoomUndo => self.simulator_zoom_undo(),
            Action::ZoomRedo => self.simulator_zoom_redo(),
            Action::SimEditAnalysis => self.simulator_analysis_open(false),
            Action::SimSaveWorkbook => self.simulator_save_workbook(),
            Action::SimSaveWorkbookAs => {
                if let Some(simulator) = self.simulator.as_mut() {
                    simulator.save_as_requested = true;
                }
            }
            Action::VersionControl | Action::LocalHistory | Action::RestoreLocalHistory => self.vcs_toggle(crate::vcs::Section::Changes),
            Action::RestoreDiscarded => self.restore_discarded(),
            Action::WorkLikeKicad => self.work_like(true, false),
            Action::WorkLikeKelvin => self.work_like(false, false),
            Action::SwitchKeymap => self.switch_keymap(),
            Action::PreviousKeymap => self.previous_keymap(),
            Action::RunDrc => self.run_drc(),
            Action::InspectClearance => self.inspect_clearance(),
            Action::InspectConstraints => self.inspect_constraints(),
            Action::DiffFootprint => self.diff_selected_footprint(),
            Action::BoardStatistics => self.open_board_statistics(),
            Action::EmbeddedFiles => self.open_embedded_files(),
            Action::ShowBusSyntaxHelp => self.show_bus_syntax_help(),
            Action::ConvertImage => self.open_image_converter(),
            Action::PluginContentManager | Action::ManagePlugins => self.open_pcm(),
            Action::OpenPluginDirectory => self.open_plugin_directory(),
            Action::RefreshPlugins => self.refresh_plugins(),
            Action::ShowPythonConsole => self.toggle_python_console(),
            Action::ToggleRemoteSymbols => dock::files::in_design(self, self.remote_panel.is_some(), State::toggle_remote_panel),
            Action::OpenPreferences => self.open_preferences(),
            Action::EditGrids => self.edit_grids(),
            Action::SelectLibTreeColumns => chooser_columns::open(self),
            Action::ManageSymbolLibraries => self.open_library_tables(kelvin_engine::library::LibraryKind::Symbol),
            Action::ManageFootprintLibraries => self.open_library_tables(kelvin_engine::library::LibraryKind::Footprint),
            Action::ManageDesignBlockLibraries => self.open_library_tables(crate::library_tables::TableKind::DesignBlock),
            Action::ConfigurePaths => self.open_configure_paths(),
            Action::EditAdvancedConfig => self.open_edit_advanced_config(),
            Action::ImportNetlist => crate::dialogs::open(self, &crate::dialogs::pcb::IMPORT_NETLIST),
            Action::UpdatePcbFromSchematic => crate::dialogs::open(self, &crate::dialogs::pcb::UPDATE_PCB),
            Action::UpdateSchematicFromPcb => crate::dialogs::open(self, &crate::dialogs::sch::UPDATE_FROM_PCB),
            Action::RescueSymbols => crate::dialogs::sch::open_rescue(self),
            Action::ToggleOverrideItemColors => self.toggle_override_item_colors(),
            Action::RemapSymbols => crate::dialogs::sch::open_remap(self),
            Action::DiffSymbol => self.diff_selected_symbol(),
            Action::ComingFromKicad => palette::hotkeys::open_differs(self), Action::TakeTour => self.start_tour(), Action::FirstBoard => self.start_tutorial(false), Action::RestartFirstBoard => self.start_tutorial(true),
            Action::BringKicadSettingsAgain => self.open_first_run_again(),
            Action::KicadImport => self.open_kicad_import(),
            Action::ShowFirstRun => self.show_first_run(),
            Action::TurnAiOn => crate::ai_switch::set(self, true),
            Action::TurnAiOff => crate::ai_switch::set(self, false),
            Action::ConnectAgentOutside => self.open_connect_agents(),
            Action::Hotkeys => palette::hotkeys::open(self),
            Action::About => palette::about::open(self),
            Action::AppearanceLight => self.set_appearance_of_app(crate::theme::Appearance::Porcelain),
            Action::AppearanceDark => self.set_appearance_of_app(crate::theme::Appearance::Cold),
            Action::HighContrastToggle => self.toggle_high_contrast(),
            Action::HighContrastCycle => self.cycle_high_contrast(),
            Action::FlipBoard => self.flip_shown(),
            Action::SketchPads
            | Action::SketchVias
            | Action::SketchTracks
            | Action::SketchGraphics
            | Action::SketchText
            | Action::ShowPadNumbers
            | Action::ZoneFilled
            | Action::ZoneFractured
            | Action::ZoneTriangulated => self.display_mode(a),
            Action::BoardSetup => self.open_setup(crate::setup::Kind::Board),
            Action::GridOrigin => crate::dialogs::open(self, &crate::dialogs::pcb::GRID_ORIGIN),
            Action::MoveExact => crate::dialogs::open(self, &crate::dialogs::pcb::MOVE_EXACT),
            Action::PositionRelative => crate::dialogs::open(self, &crate::dialogs::pcb::POSITION_RELATIVE),
            Action::InteractiveOffset => tools::start_offset(self),
            Action::CreateArray => crate::dialogs::open(self, &crate::dialogs::pcb::CREATE_ARRAY),
            Action::EditTextAndGraphics if self.ui.view == View::Footprint => crate::dialogs::open(self, &crate::dialogs::pcb::EDIT_TEXT_AND_GRAPHICS_FOOTPRINT),
            Action::EditTextAndGraphics => crate::dialogs::open(self, &crate::dialogs::pcb::EDIT_TEXT_AND_GRAPHICS),
            Action::DeleteItems => crate::dialogs::open(self, &crate::dialogs::pcb::DELETE_ITEMS),
            Action::SwapLayers => crate::dialogs::open(self, &crate::dialogs::pcb::SWAP_LAYERS),
            Action::EditTracksAndVias => crate::dialogs::open(self, &crate::dialogs::pcb::EDIT_TRACKS_AND_VIAS),
            Action::EditTeardrops => crate::dialogs::open(self, &crate::dialogs::pcb::TEARDROPS),
            Action::RemoveUnusedPads => crate::dialogs::open(self, &crate::dialogs::pcb::UNUSED_PADS),
            Action::UpdateFootprints => crate::dialogs::open(self, &crate::dialogs::pcb::UPDATE_FOOTPRINTS),
            Action::ChangeFootprints => crate::dialogs::open(self, &crate::dialogs::pcb::CHANGE_FOOTPRINTS),
            Action::FilterSelectedItems => crate::dialogs::open(self, &crate::dialogs::pcb::FILTER_SELECTION),
            Action::ConvertToZone => crate::dialogs::pcb::open_convert_to_zone(self),
            Action::ZoneManager => crate::dialogs::open(self, &crate::dialogs::pcb::ZONE_MANAGER),
            Action::GeneratorsManager => self.open_generators_dialog(),
            Action::Reannotate => crate::dialogs::open(self, &crate::dialogs::pcb::REANNOTATE),
            Action::FootprintAssociations => {
                crate::dialogs::open(self, &crate::dialogs::pcb::FOOTPRINT_ASSOCIATIONS);
                if self.palette.form.is_some() {
                    palette::form::apply(self);
                }
            }
            Action::CleanupGraphics if self.ui.view == View::Footprint => crate::dialogs::open(self, &crate::dialogs::pcb::CLEANUP_GRAPHICS_FOOTPRINT),
            Action::CleanupGraphics => crate::dialogs::open(self, &crate::dialogs::pcb::CLEANUP_GRAPHICS),
            Action::CleanupTracks => crate::dialogs::open(self, &crate::dialogs::pcb::CLEANUP_TRACKS_AND_VIAS),
            Action::OutsetItems => crate::dialogs::open(self, &crate::dialogs::pcb::OUTSET),
            Action::PushPadSettings => self.push_pad_settings(),
            Action::FootprintProperties => self.footprint_properties(),
            Action::FootprintChecker => self.footprint_checker(),
            Action::GetAndMoveFootprint => crate::dialogs::open(self, &crate::dialogs::pcb::GET_FOOTPRINT),
            Action::Annotate => crate::dialogs::open(self, &crate::dialogs::sch::ANNOTATE),
            Action::UpdateSymbols => crate::dialogs::open(self, &crate::dialogs::sch::UPDATE_SYMBOLS),
            Action::ChangeSymbols => crate::dialogs::open(self, &crate::dialogs::sch::CHANGE_SYMBOLS),
            Action::IncrementAnnotations => crate::dialogs::open(self, &crate::dialogs::sch::INCREMENT),
            Action::AssignNetclass | Action::BoardAssignNetclass => crate::dialogs::sch::assign_netclass::open(self),
            Action::SchEditTextAndGraphics => crate::dialogs::open(self, &crate::dialogs::sch::SCH_EDIT_TEXT_AND_GRAPHICS),
            Action::SymbolPinTable => self.open_pin_table(),
            Action::SymbolUpdateFields => crate::dialogs::sch::update_symbol_fields::open(self),
            Action::EditWithSymbolEditor => self.edit_schematic_symbol(),
            Action::SymbolChecker => self.open_symbol_checker(),
            Action::SymbolProperties => self.open_lib_properties(),
            Action::PadTable => self.open_pad_table(),
            Action::EditSymbolLibraryLinks => self.open_lib_links(),
            Action::SymbolLibraryFieldsTable => self.open_lib_fields(false),
            Action::SymbolRelatedLibraryFieldsTable => self.open_lib_fields(true),
            Action::GroupProperties => crate::dialogs::pcb::group_properties::open(self),
            Action::SymbolExportView => self.symbol_editor.view_png_requested = true,
            Action::SymbolExportSvg => self.symbol_editor.svg_requested = true,
            Action::SymbolImportSymbol => self.symbol_editor.import_requested = true,
            Action::FindAndReplace => find_bar::open_replacing(self),
            Action::FindNext if self.ui.view == View::Board => find_bar::step(self, true),
            Action::FindPrevious if self.ui.view == View::Board => find_bar::step(self, false),
            Action::FindNext => crate::dialogs::sch::find::next(self, false),
            Action::ReplaceAndFindNext => crate::dialogs::sch::find::replace_and_find_next(self),
            Action::ReplaceAll => crate::dialogs::sch::find::replace_all(self),
            Action::FindPrevious => crate::dialogs::sch::find::next(self, true),
            Action::FindNextMarker => crate::dialogs::sch::find::next_marker(self),
            Action::SchematicSetup => self.open_setup(crate::setup::Kind::Schematic),
            Action::DsInspector | Action::DsPreviewSettings | Action::DsNormalMode | Action::DsEditMode | Action::DsAppend => {}
            Action::ShowCalculator => {
                self.ui.palette_open = false;
                self.calculator = self.calculator.is_none().then(|| Box::new(crate::calculator::Calculator::new(None, false)));
            }
            gerber => self.run_gerbview(gerber),
        }
    }
}
