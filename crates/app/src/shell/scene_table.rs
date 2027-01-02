use super::{feedback::Kind, *};

mod stage;
mod steps;
pub(super) use steps::*;
use stage::{bounding_boxes, close_up_3d, footprint_models, turned_3d};
pub const SCENES: &[(&str, fn(&mut State))] = &bots::scenes::joined::<{ OWN.len() + bots::scenes::TABLE.len() + assembly::SCENES.len() }>(OWN); const OWN: &[(&str, fn(&mut State))] = &[
    ("default", |_| {}), ("tour-review", tour::scenes::review), ("tour-drawing", tour::scenes::drawing), ("tour-board", tour::scenes::board), ("tour-from-tabs", tour::scenes::from_tabs), ("tour-origin", tour::scenes::origin), ("tour-restore", tour::scenes::restore), ("tour-invite", tour::scenes::invite), ("tour-prepare", tour::scenes::prepare), ("tour-failed", tour::scenes::failed),
    ("window-focus", |s| s.ui.panels = false),
    ("console-open", console::scene),
    ("workspace-tabs", workspace::scenes::tabs),
    ("project-menu", workspace::scenes::project_menu), ("layout-one", super::layouts::scenes::one), ("layout-title", super::layouts::scenes::title), ("layout-menu", super::layouts::scenes::many), ("layout-menu-long", super::layouts::scenes::long), ("layout-title-long", super::layouts::scenes::long_title), ("layout-manage", super::layouts::scenes::manage), ("layout-new", super::layouts::scenes::new_layout), ("layout-rename", super::layouts::scenes::rename), ("layout-delete", super::layouts::scenes::delete_unsaved), ("layout-agent", super::layouts::scenes::agent_running), ("layout-palette", super::layouts::scenes::palette), ("layout-menu-dark", |s| stage::dark(s, super::layouts::scenes::many)), ("layout-new-dark", |s| stage::dark(s, super::layouts::scenes::new_layout)), ("layout-manage-dark", |s| stage::dark(s, super::layouts::scenes::manage)),
    ("workspace-split", workspace::scenes::split_view),
    ("workspace-split-full", workspace::scenes::split_full),
    ("workspace-split-board", workspace::scenes::split_board),
    ("workspace-split-model", workspace::scenes::split_model),
    ("workspace-split-model-selected", workspace::scenes::split_model_selected),
    ("workspace-split-schematic-3d", workspace::scenes::split_schematic_3d),
    ("workspace-split-3d-focused", workspace::scenes::split_3d_focused),
    ("workspace-split-swapped", workspace::scenes::split_swapped), ("workspace-split-checks", workspace::scenes::split_checks), ("split-menu", workspace::scenes::split_menu),
    ("split-schematic-board", workspace::scenes::split_view),
    ("split-board-3d", workspace::scenes::split_model),
    ("workspace-sync-off", workspace::scenes::sync_off),
    ("workspace-sync-off-open", workspace::scenes::sync_off_open),
    ("workspace-sync-off-checked", workspace::scenes::sync_off_checked),
    ("workspace-sync", workspace::scenes::sync_badge),
    ("workspace-sync-open", workspace::scenes::sync_open),
    ("workspace-sync-split", workspace::scenes::sync_split),
    ("workspace-bom", workspace::scenes::bom_page),
    ("workspace-circuit", workspace::scenes::circuit_pasted),
    ("workspace-edit", workspace::scenes::board_edits),
    ("plugin-consent-js", plugins::scenes::consent_js),
    ("plugin-consent-python", plugins::scenes::consent_python),
    ("plugin-project-trusted", plugins::scenes::project_trusted),
    ("plugin-palette", plugins::scenes::palette),
    ("plugin-form", plugins::scenes::form),
    ("plugin-suggestions", plugins::scenes::suggestions),
    ("plugin-proposal", plugins::scenes::proposal),
    ("plugin-aligned", plugins::scenes::aligned),
    ("plugin-failed", plugins::scenes::failed),
    ("plugin-proposal-sheet", plugins::scenes::sheet),
    ("plugin-running", plugins::scenes::running),
    ("plugin-fence-proposal", plugins::scenes::fence_proposal),
    ("plugin-fence-preview", plugins::scenes::fence_preview),
    ("plugin-stitch-preview", plugins::scenes::stitch_preview),
    ("plugin-panel-preview", plugins::scenes::panel_preview), ("plugin-trace-shape", plugins::scenes::trace_preview),
    ("plugin-panel-scored", plugins::scenes::panel_scored),
    ("plugin-panel-written", plugins::scenes::panel_written),
    ("plugin-fab-written", plugins::scenes::fab_written),
    ("plugin-part-form", plugins::scenes::part_form), ("plugin-order-pcbway", plugins::scenes::order_pcbway), ("plugin-order-jlcpcb", plugins::scenes::order_jlcpcb),
    ("assembly", plugins::scenes::assembly),
    ("assembly-search", plugins::scenes::assembly_search),
    ("assembly-nothing", plugins::scenes::assembly_nothing),
    ("plugin-panel-preview-dark", stage::panel_preview_dark),
    ("plugin-fab-written-dark", stage::fab_written_dark),
    ("assembly-dark", stage::assembly_dark),
    ("plugin-proposal-dark", stage::proposal_dark),
    ("plugin-form-dark", stage::form_dark),
    ("background-jobs", background_jobs::scene),
    ("zone-fill-jobs", background_jobs::fill_scene),
    ("pf-ux-notices", background_jobs::notices_scene),
    ("nets", stage::nets_scene),
    ("net-row-colors", stage::net_row_colors),
    ("net-display-options", stage::net_display_options),
    ("produce-pcb", plot_board::scenes::produce),
    ("report-html", crate::report_dialog::scenes::html),
    ("report-book", crate::report_dialog::scenes::book),
    ("layer-menu", stage::layer_menu),
    ("nets-filtered", stage::nets_filtered),
    ("panel-layers-presets", |s| stage::panel_disclosures(s, layers_panel::appearance::Tab::Layers, false)),
    ("panel-objects-presets", |s| stage::panel_disclosures(s, layers_panel::appearance::Tab::Objects, false)),
    ("panel-nets-presets", |s| stage::panel_disclosures(s, layers_panel::appearance::Tab::Nets, false)),
    ("panel-nets-all-open", |s| stage::panel_disclosures(s, layers_panel::appearance::Tab::Nets, true)),
    ("panel-layers-all-open", |s| stage::panel_disclosures(s, layers_panel::appearance::Tab::Layers, true)),
    ("palette", stage::palette),
    ("language-german", stage::language_german),
    ("point-editor", tools::point_edit_scene),
    ("move-corner-to", tools::move_corner_scene),
    ("point-editor-angles", tools::polygon_point_edit_scene),
    ("point-editor-fixed-length", tools::fixed_length_point_edit_scene),
    ("point-editor-arc-keep-center", |s| tools::point_edit_arc_scene(s, 0)),
    ("point-editor-arc-keep-endpoints", |s| tools::point_edit_arc_scene(s, 1)),
    ("point-editor-arc-keep-radius", |s| tools::point_edit_arc_scene(s, 2)),
    ("point-editor-snap-lines", tools::point_edit_snap_lines_scene),
    ("point-editor-anchors-debug", tools::point_edit_anchors_debug_scene),
    ("point-editor-extension-snaps", tools::point_edit_extension_snap_scene),
    ("sheet-point-editor", tools::sheet_point_edit_scene),
    ("sheet-image-point-editor", tools::sheet_image_point_edit_scene),
    ("sheet-line-point-editor", tools::sheet_line_point_edit_scene),
    ("symbol-point-editor", tools::symbol_point_edit_scene),
    ("sheet-resize-editor", tools::hierarchical_sheet_point_edit_scene),
    ("plugins-menu", stage::plugins_menu),
    ("plugins-toolbar", stage::plugins_toolbar),
    ("plugins-run", stage::plugins_run),
    ("control-states", |s| s.ui.control_states = true),
    ("palette-empty", |s| s.ui.palette_open = true),
    ("palette-kicad-word", palette::scenes::kicad_word),
    ("palette-key-search", palette::scenes::key_search),
    ("palette-work-like", palette::scenes::work_like),
    ("palette-commands", stage::palette_commands),
    ("selection", select_first_component),
    ("edit-grids", |s| s.run(Action::EditGrids)),
    ("snap-to-grid", tools::snap_grid_scene),
    ("grid-menu", |s| palette::menu::open_grid_menu(s, [40.0, 1040.0])),
    ("chooser-header", |s| chooser::scene(s, "resistor", false)),
    ("parts-offer", |s| chooser_online::scene(s, "C25804", false, false)),
    ("parts-imported", |s| chooser_online::scene(s, "C900001", false, true)),
    ("parts-imported-footprint", |s| chooser_online::scene(s, "C900002", true, true)),
    ("parts-imported-3d", stage::parts_imported_3d),
    ("parts-waiting", chooser_online::waiting_scene), ("part-zip", |s| super::import_sheet::part_zip::scene(s, false)), ("part-zip-placing", |s| super::import_sheet::part_zip::scene(s, true)), ("palette-lcsc", chooser_online::palette_scene),
    ("parts-search", |s| chooser_online::scene(s, "AMS1117-3.3", false, true)),
    ("parts-offline", |s| chooser_online::scene(s, "C7777777", false, true)),
    ("parts-search-dark", stage::parts_search_dark),
    ("parts-offline-dark", |s| stage::dark(s, |s| chooser_online::scene(s, "C7777777", false, true))),
    ("parts-imported-dark", |s| stage::dark(s, |s| chooser_online::scene(s, "C900001", false, true))), ("parts-panel", parts_panel::scene_found), ("parts-panel-idle", |s| parts_panel::scene(s, "", parts_panel::Stage::Idle)), ("parts-panel-waiting", |s| parts_panel::scene(s, "AMS1117", parts_panel::Stage::Waiting)), ("parts-panel-dark", parts_panel::scene_dark),
    ("chooser-columns", |s| {
        chooser::scene(s, "resistor", false);
        s.run(Action::SelectLibTreeColumns);
    }),
    ("grid-origin", |s| dialog_scene(s, Action::GridOrigin, &[("x", "12.5"), ("y", "-3")], &[])),
    ("move-exact", |s| dialog_scene(s, Action::MoveExact, &[("x", "2.54"), ("rotate", "90")], &[])),
    ("move-exact-polar", |s| dialog_scene(s, Action::MoveExact, &[("x", "1"), ("y", "2")], &["polar"])),
    ("position-relative", stage::position_relative),
    ("move-exact-error", |s| dialog_scene(s, Action::MoveExact, &[("x", "2.54 +"), ("y", "-1")], &[])),
    ("create-array", |s| dialog_scene(s, Action::CreateArray, &[], &[])),
    ("create-array-circular", |s| dialog_scene(s, Action::CreateArray, &[("centre_x", "100"), ("centre_y", "80")], &["kind", "full_circle"])),
    ("pick-tool", |s| pick_scene(s, false)),
    ("pick-tool-done", |s| pick_scene(s, true)),
    ("create-array-error", |s| dialog_scene(s, Action::CreateArray, &[("nx", "five")], &[])),
    ("dogbone-corners", stage::dogbone_corners),
    ("dogbone-corners-no-slots", stage::dogbone_corners_no_slots),
    ("edit-text-graphics", |s| dialog_scene(s, Action::EditTextAndGraphics, &[("filter_reference", "U*"), ("text_height", "1.2")], &["selected_only"])),
    ("edit-text-graphics-defaults", |s| dialog_scene(s, Action::EditTextAndGraphics, &[], &["action"])),
    ("delete-items", |s| dialog_scene(s, Action::DeleteItems, &[], &["graphics", "layer_scope"])),
    ("swap-layers", |s| dialog_scene(s, Action::SwapLayers, &[("to_0", "bottom_layer"), ("to_31", "top_layer")], &[])),
    ("edit-tracks-vias", |s| dialog_scene(s, Action::EditTracksAndVias, &[("track_width", "0.3")], &[])),
    ("teardrops", |s| dialog_scene(s, Action::EditTeardrops, &[], &[])),
    ("teardrops-specified", |s| {
        dialog_scene(s, Action::EditTeardrops, &[("length_percent", "80"), ("max_length", "2.5")], &[]);
        if let Some(form) = s.palette.form.as_mut() {
            form.choose("action", "specified");
            form.choose("curved_edges", "yes");
        }
    }),
    ("zone-properties", |s| stage::zone_scene(s, false)),
    ("zone-properties-hatched", |s| stage::zone_scene(s, true)),
    ("convert-to-zone", convert_zone_scene),
    ("filter-selection", filter_selection_scene), ("find-similar", |s| super::similar::scene(s, "parts")), ("find-similar-tracks", |s| super::similar::scene(s, "tracks")), ("find-similar-edit", |s| super::similar::scene(s, "edit")), ("find-similar-symbols", |s| super::similar::scene(s, "symbols")),
    ("schematic-selection-filter", tools::filter::schematic_scene),
    ("selection-filter-docked", tools::filter::docked_scene),
    ("selection-filter-collapsed", tools::filter::collapsed_scene),
    ("board-bounding-boxes", |s| bounding_boxes(s, View::Board)),
    ("hierarchy-collapsed", |s| {
        s.set_view(View::Schematic);
        s.run(Action::CollapseAll);
    }),
    ("sheet-bounding-boxes", |s| bounding_boxes(s, View::Schematic)),
    ("board-tools-flyout", board_tools_flyout_scene),
    ("schematic-tools-flyout", sheet_tools_flyout_scene),
    ("rule-area-properties", |s| rule_area_scene(s, false)),
    ("rule-area-properties-placement", |s| rule_area_scene(s, true)),
    ("board-footprint-properties", |s| {
        inspector::scene(s, "footprint", false);
        s.item_action(model::ItemAction::FootprintProperties);
    }),
    ("ratsnest-curved", |s| s.ratsnest_scene(false)),
    ("net-colors", |s| s.net_colors_scene()),
    ("net-colors-all", |s| s.net_colors_all_scene()),
    ("net-colors-many", |s| s.net_colors_many_scene()),
    ("toolbar-icons-large", stage::toolbar_icons_large),
    ("net-colors-shape", |s| s.net_colors_shape_scene()),
    ("net-colors-highlight", |s| s.net_colors_highlight_scene()),
    ("ratsnest-local", |s| s.ratsnest_scene(true)),
    ("route-drag-ratsnest", |s| s.drag_ratsnest_scene()),
    ("move-individually", |s| tools::individually_scene(s)),
    ("bench-drag", tools::bench_drag_scene),
    ("move-free-pad", tools::free_pad_scene),
    ("move-tracks-stay", tools::tracks_stay_scene),
    ("move-reference", |s| tools::reference_scene(s)),
    ("layer-presets", |s| layers_panel::presets::scene(s, false)),
    ("update-notice", crate::update_notice::ready_scene),
    ("update-available", crate::update_notice::manual_scene),
    ("update-welcome", crate::update_notice::welcome_scene),
    ("update-downloading", crate::update_notice::downloading_scene),
    ("update-stopped", crate::update_notice::stopped_scene),
    ("update-notice-dark", |s| stage::dark(s, crate::update_notice::ready_scene)),
    ("update-available-dark", |s| stage::dark(s, crate::update_notice::manual_scene)),
    ("layer-preset-switcher", |s| layers_panel::presets::scene(s, true)),
    ("layer-viewports", |s| layers_panel::viewports::scene(s, false)),
    ("layer-viewport-switcher", |s| layers_panel::viewports::scene(s, true)),
    ("net-inspector", |s| net_inspector::scene(s, false)),
    ("net-inspector-classes", |s| net_inspector::scene(s, true)),
    ("search-pane", |s| search_pane::scene(s, View::Board, 0)),
    ("search-pane-zones", |s| search_pane::scene(s, View::Board, 1)),
    ("search-pane-drills", |s| {
        search_pane::scene(s, View::Board, 6);
        search_pane::click(s, 0, search_pane::Click::Replace);
        search_pane::click(s, 2, search_pane::Click::Toggle);
    }),
    ("search-pane-symbols", |s| search_pane::scene(s, View::Schematic, 0)),
    ("search-pane-labels", |s| search_pane::scene(s, View::Schematic, 3)),
    ("footprint-3d-models", footprint_models),
    ("select-3d-model", |s| {
        footprint_models(s);
        viewer3d::select_model::scene(s);
    }),
    ("unused-pads", |s| dialog_scene(s, Action::RemoveUnusedPads, &[], &["selected_only"])),
    ("update-footprints", |s| dialog_scene(s, Action::UpdateFootprints, &[], &[])),
    ("migrate-3d-models", |s| dialog_scene(s, Action::Migrate3DModels, &[], &[])),
    ("migrate-3d-models-rows", |s| {
        use crate::dialogs::pcb::migrate_3d_models::{Missing, show_rows};
        dialog_scene(s, Action::Migrate3DModels, &[], &[]);
        let rows = [
            Missing { name: "R_0805.wrl".into(), candidates: vec![("R_0805_2012Metric.step   -   0.93".into(), "C:/m/R_0805_2012Metric.step".into()), ("R_0603_1608Metric.step   -   0.71".into(), "C:/m/R_0603_1608Metric.step".into())] },
            Missing { name: "LED_D5.0mm.wrl".into(), candidates: vec![("LED_D5.0mm.step   -   1.00".into(), "C:/m/LED_D5.0mm.step".into())] },
            Missing { name: "Mystery.wrl".into(), candidates: Vec::new() },
        ];
        if let Some(form) = s.palette.form.as_mut() {
            show_rows(form, &rows);
        }
        s.migrate_3d_external_file("D:/models/my_led.step");
    }),
    ("update-footprints-report", stage::update_footprints_report),
    ("cleanup-graphics", |s| {
        for _ in 0..2 {
            s.run_command("board.add_line", json!({ "start": [100_000_000, 90_000_000], "end": [105_000_000, 90_000_000], "layer": "F.Silkscreen" }));
        }
        dialog_scene(s, Action::CleanupGraphics, &[], &["merge_rects", "delete_redundant"]);
        (crate::dialogs::pcb::CLEANUP_GRAPHICS.buttons[0].press)(s);
    }),
    ("cleanup-tracks", |s| {
        for _ in 0..2 {
            s.run_command("board.add_track", json!({ "layer": "F.Cu", "start": [100_000_000, 90_000_000], "end": [105_000_000, 90_000_000], "width": 250_000 }));
        }
        dialog_scene(s, Action::CleanupTracks, &[], &[]);
        (crate::dialogs::pcb::CLEANUP_TRACKS_AND_VIAS.buttons[0].press)(s);
    }),
    ("toast-long-title", |s| s.say(Kind::HiddenEdit { undo: true }, "Update or change footprints from the library", "2 items changed.")),
    ("toast-action", |s| s.say_with_action("Fabrication files written", "12 files in fab/.", ("Open project folder", keymap::Action::BrowseProject))),
    ("hotkey-feedback", stage::hotkey_feedback),
    ("dialog-applying", palette::form_apply::scene_applying),
    ("zone-manager", |s| {
        overlapping_zones(s);
        s.run(Action::ZoneManager);
        let rows = s.palette.form.as_ref().map(|form| crate::dialogs::pcb::zone_manager::order(s, form)).unwrap_or_default();
        if let Some(&row) = rows.get(1) {
            crate::dialogs::pcb::zone_manager::select(s, row);
        }
    }),
    ("reannotate", |s| {
        fill_dialog(s, Action::Reannotate, &[], &[]);
        (crate::dialogs::pcb::REANNOTATE.buttons[0].press)(s);
    }),
    ("footprint-associations", |s| dialog_scene(s, Action::FootprintAssociations, &[], &[])),
    ("find", |s| {
        s.set_view(View::Board);
        s.run(Action::Find);
        if let Some(bar) = s.find_bar.as_mut() {
            bar.edit = TextEdit::new("R18");
        }
        find_bar::search(s, true);
    }),
    ("find-options", |s| {
        s.set_view(View::Board);
        s.run(Action::Find);
        if let Some(bar) = s.find_bar.as_mut() {
            bar.edit = TextEdit::new("R18");
            bar.more = true;
        }
        find_bar::search(s, true);
    }),
    ("import-netlist", |s| {
        s.set_view(View::Board);
        let file = std::env::temp_dir().join("kelvin-scene-import.net");
        let netlist = r#"(export (version "E") (components (comp (ref "R1") (value "4k7") (footprint "") (libsource (lib "Device") (part "R")) (sheetpath (names "/") (tstamps "/")) (tstamps "00000000-0000-0000-0000-000000000000"))))"#;
        if std::fs::write(&file, netlist).is_ok() {
            crate::dialogs::open(s, &crate::dialogs::pcb::IMPORT_NETLIST);
            if let Some(form) = s.palette.form.as_mut() {
                form.fill("netlist", &file.to_string_lossy());
                form.choose("match", "reference");
            }
            (crate::dialogs::pcb::IMPORT_NETLIST.buttons[0].press)(s);
        }
    }),
    ("import-netlist-browse", |s| {
        s.set_view(View::Board);
        crate::dialogs::open(s, &crate::dialogs::pcb::IMPORT_NETLIST);
        if let Some(form) = s.palette.form.as_mut() {
            palette::form_import::show_browse(form);
        }
    }),
    ("find-schematic", |s| {
        s.set_view(View::Schematic);
        s.run(Action::Find);
        if let Some(bar) = s.find_bar.as_mut() {
            bar.edit = TextEdit::new("BAT43");
            bar.replace = TextEdit::new("BAT54");
            bar.replacing = true;
            bar.more = true;
        }
        find_bar::search(s, true);
    }),
    ("find-net-names", |s| {
        s.set_view(View::Schematic);
        s.run(Action::Find);
        if let Some(bar) = s.find_bar.as_mut() {
            bar.edit = TextEdit::new("GND");
            bar.options.net_names = true;
            bar.more = true;
        }
        find_bar::search(s, true);
    }),
    ("find-regex", |s| {
        s.set_view(View::Schematic);
        s.run(Action::Find);
        if let Some(bar) = s.find_bar.as_mut() {
            bar.edit = TextEdit::new("BAT[0-9]+");
            bar.options.regex = true;
        }
        find_bar::search(s, true);
    }),
    ("get-footprint", |s| {
        s.set_view(View::Board);
        s.run(Action::GetAndMoveFootprint);
        s.fill_form(|form| {
            form.fill("reference", "R1");
            form.picker = Some(0);
        });
    }),
    ("generators-empty", |s| {
        s.set_view(View::Board);
        s.run(Action::GeneratorsManager);
    }),
    ("generators", crate::generators_dialog::scenes::open),
    ("generators-selected", crate::generators_dialog::scenes::selected),
    ("change-footprints", |s| dialog_scene(s, Action::ChangeFootprints, &[("footprint", "Resistor_SMD:R_0603_1608Metric")], &[])),
    ("outset", |s| dialog_scene(s, Action::OutsetItems, &[], &[])),
    ("footprint-pinned-library", |s| {
        open_footprint(s, "footprints:TO-92");
        s.run(Action::LibraryPin);
        palette::menu::open_tree_menu(s, [330.0, 150.0], None, Some((kelvin_engine::library::LibraryKind::Footprint, "footprints".into())));
    }),
    ("push-pad-properties", |s| {
        open_footprint(s, "footprints:TO-92");
        let odd = s.footprint_editor.board.as_ref().and_then(|board| board.footprints[0].pads.first()).map(|pad| pad.uuid);
        s.selected = std::sync::Arc::new(odd.into_iter().collect());
        s.run(Action::PushPadSettings);
    }),
    ("footprint-properties", |s| {
        open_footprint(s, "footprints:TO-92");
        s.run(Action::FootprintProperties);
    }),
    ("footprint-properties-layers", |s| {
        open_footprint(s, "footprints:TO-92");
        s.run(Action::FootprintProperties);
        s.fill_form(|form| {
            form.toggle("custom_stackup", true);
            form.choose("copper_layers", "4");
            form.fill("user_layers", "User.1, User.2");
            form.fill("private_layers", "Dwgs.User");
        });
    }),
    ("board-group-entered", stage::board_group_entered),
    ("footprint-wizard", |s| stage::footprint_wizard_scene(s, false)),
    ("footprint-wizard-page-2", |s| stage::footprint_wizard_scene(s, true)),
    ("footprint-checker", footprint_editor::scenes::checker),
    ("footprint-checker-chosen", footprint_editor::scenes::checker_chosen),
    ("outset-error", |s| dialog_scene(s, Action::OutsetItems, &[("width", "0")], &["round_to_grid"])),
    ("outset-presets", |s| {
        dialog_scene(s, Action::OutsetItems, &[], &["round_to_grid"]);
        if let Some(form) = s.palette.form.as_mut() {
            form.picker = form.fields.iter().position(|f| f.def.name == "outset");
        }
    }),
    ("outset-layer", |s| {
        dialog_scene(s, Action::OutsetItems, &[], &[]);
        s.fill_form(|form| {
            if let Some(field) = form.fields.iter_mut().find(|f| f.def.name == "copy_layers") {
                field.input = palette::form::Input::Toggle(Some(false));
            }
            form.fill("layer", "F.Silkscreen");
            let dialog = form.dialog.expect("a dialog form");
            (dialog.changed)(form, "copy_layers");
        });
    }),
    ("update-pcb", stage::update_pcb),
    ("update-pcb-report", stage::update_pcb_report),
    ("annotate", |s| sch_dialog_scene(s, Action::Annotate, &[], &[])),
    ("sch-edit-text-graphics", |s| sch_dialog_scene(s, Action::SchEditTextAndGraphics, &[("filter_reference", "R*"), ("text_size", "1.5")], &[])),
    ("update-symbols", |s| sch_dialog_scene(s, Action::UpdateSymbols, &[], &[])),
    ("update-symbols-fields", |s| {
        s.set_view(View::Schematic);
        let symbol = s.engine.as_ref().and_then(|engine| {
            engine.design().schematic().screens.iter().flat_map(|loaded| loaded.screen.items.iter()).find_map(|item| match item {
                kelvin_engine::sch::screen::SchItem::Symbol(symbol) if !symbol.prefix.starts_with('#') => Some(symbol.uuid),
                _ => None,
            })
        });
        for name in ["MPN", "Supplier", "Tolerance"] {
            s.run_command("symbol.field_add", json!({ "id": symbol.map(|id| id.to_string()), "name": name }));
        }
        sch_dialog_scene(s, Action::UpdateSymbols, &[], &[]);
        if let Some(form) = s.palette.form.as_mut() {
            form.tick("user_field_names", "Supplier", false);
        }
    }),
    ("update-symbols-match", |s| {
        sch_dialog_scene(s, Action::UpdateSymbols, &[], &[]);
        s.fill_form(|form| {
            form.choose("scope", "reference");
            form.fill("reference", "R*");
        });
    }),
    ("update-symbols-messages", |s| {
        sch_dialog_scene(s, Action::UpdateSymbols, &[], &[]);
        if let Some(form) = s.palette.form.as_mut() {
            form.choose("scope", "reference");
            form.fill("reference", "R1*");
        }
        palette::form::apply(s);
    }),
    ("change-symbols", |s| sch_dialog_scene(s, Action::ChangeSymbols, &[("reference", "R*"), ("new_lib_id", "Device:R_Small")], &[])),
    ("annotate-messages", |s| {
        sch_dialog_scene(s, Action::Annotate, &[], &[]);
        palette::form::apply(s);
    }),
    ("annotate-cleared", |s| {
        sch_dialog_scene(s, Action::Annotate, &[], &[]);
        (crate::dialogs::sch::ANNOTATE.buttons[0].press)(s);
    }),
    ("annotate-reset", |s| sch_dialog_scene(s, Action::Annotate, &[], &["options", "order"])),
    ("annotate-error", |s| sch_dialog_scene(s, Action::Annotate, &[("start_number", "ten")], &[])),
    ("assign-netclass", crate::dialogs::sch::assign_netclass::scene),
    ("assign-netclass-wide", crate::dialogs::sch::assign_netclass::scene_wide),
    ("assign-netclass-board", crate::dialogs::sch::assign_netclass::scene_board),
    ("text-item-properties", crate::dialogs::sch::field_properties::scene),
    ("text-item-properties-unit", crate::dialogs::sch::field_properties::scene_unit),
    ("text-item-properties-footprint", crate::dialogs::sch::field_properties::scene_footprint_chooser),
    ("migrate-buses", crate::dialogs::sch::bus_migration::scene),
    ("pin-alternates", crate::dialogs::sch::pin_alternates::scene),
    ("migrate-buses-accepted", crate::dialogs::sch::bus_migration::scene_accepted),
    ("sheet-import-graphics", |s| import_sheet::scene(s, "form")), ("old-files-check", super::old_files::scene),
    ("sheet-import-graphics-placed", |s| import_sheet::scene(s, "placed")),
    ("sheet-import-graphics-follow", |s| import_sheet::scene(s, "follow")),
    ("symbol-import-graphics", |s| import_sheet::symbol_scene(s, false)),
    ("symbol-import-graphics-follow", |s| import_sheet::symbol_scene(s, true)),
    ("increment", |s| sch_dialog_scene(s, Action::IncrementAnnotations, &[("first", "U1")], &["sheets"])),
    ("increment-error", |s| sch_dialog_scene(s, Action::IncrementAnnotations, &[("first", "U")], &[])),
    ("python-console", console::scene),
    ("find-replace", |s| find_replace_scene(s, "BAT43", "idle")),
    ("find-replace-found", |s| find_replace_scene(s, "BAT43", "found")),
    ("find-replace-done", |s| find_replace_scene(s, "BAT43", "all")),
    ("find-replace-none", |s| find_replace_scene(s, "QQQ", "found")),
    ("proposal", stage::propose_move),
    ("agent-bar-working", agentbar::scenes::working), ("agent-bar-details", agentbar::scenes::details),
    ("agent-bar-provider-menu", agentbar::scenes::provider_menu), ("agent-bar-mode-menu", agentbar::scenes::mode_menu),
    ("agent-bar-mode-menu-read-only", agentbar::scenes::mode_menu_read_only),
    ("agent-bar-history", agentbar::scenes::history), ("agent-bar-save-command", agentbar::scenes::save_command), ("agent-bar-save-command-name", agentbar::scenes::save_command_name), ("agent-bar-save-command-done", agentbar::scenes::save_command_done),
    ("bots-idea", agentbar::scenes::tasks_idea), ("bots-brief", agentbar::scenes::tasks_brief), ("bots-report", agentbar::scenes::tasks_report), ("bots-firmware", agentbar::scenes::tasks_firmware), ("bots-case", agentbar::scenes::tasks_case), ("bots-case-files", agentbar::scenes::tasks_case_files), ("bots-disconnected", agentbar::scenes::tasks_disconnected), ("bots-contacts", agentbar::scenes::tasks_contacts), ("bots-journal", agentbar::scenes::tasks_journal), ("bots-focus", agentbar::scenes::tasks_focus),
    ("agent-bar", agentbar::scenes::bar), ("agent-chat", agentbar::scenes::chat), ("agent-chat-top", agentbar::scenes::chat_top), ("agent-chat-narrow", agentbar::scenes::chat_narrow), ("agent-chat-empty", agentbar::scenes::chat_empty), ("agent-chat-working", agentbar::scenes::chat_working), ("agent-chat-review", agentbar::scenes::chat_review), ("agent-chat-review-narrow", agentbar::scenes::chat_review_narrow), ("agent-chat-review-details", agentbar::scenes::chat_review_details), ("agent-chat-menu", agentbar::scenes::chat_menu), ("agent-chat-mode-menu", agentbar::scenes::chat_mode_menu), ("agent-chat-failed", agentbar::scenes::chat_failed), ("agent-chat-none", agentbar::scenes::chat_none), ("agent-chat-dark", agentbar::scenes::chat_dark),
    ("agent-bar-empty", agentbar::scenes::empty), ("agent-bar-none", agentbar::scenes::none),
    ("agent-bar-first-use", agentbar::scenes::first_use),
    ("agent-offer-toast", agentbar::scenes::offer),
    ("agent-bar-no-project", agentbar::scenes::no_project),
    ("agent-ghost", agentbar::scenes::ghost),
    ("agent-ghost-fields", agentbar::scenes::ghost_fields),
    ("agent-ghost-edits", agentbar::scenes::ghost_edits),
    ("agent-bar-waiting", agentbar::scenes::waiting),
    ("agent-bar-waiting-stale", agentbar::scenes::waiting_stale),
    ("agent-ghost-added", agentbar::scenes::added),
    ("agent-ghost-removed", agentbar::scenes::removed),
    ("agent-ghost-stale", agentbar::scenes::stale), ("agent-show-part", attach::show_scenes::part), ("agent-show-net", attach::show_scenes::net), ("agent-show-sheet", attach::show_scenes::sheet), ("agent-show-dismissed", attach::show_scenes::dismissed), ("agent-cursor", attach::show_scenes::cursor), ("agent-cursor-follow", attach::show_scenes::cursor_follow), ("agent-cursor-sheet", attach::show_scenes::cursor_sheet), ("agent-outside-proposal", attach::show_scenes::outside_proposal),
    ("agent-ghost-stale-unplaced", agentbar::scenes::stale_before_the_ghost),
    ("agent-presence", agentbar::scenes::presence_why),
    ("agent-run", agentbar::scenes::run_card),
    ("agent-run-stale", agentbar::scenes::run_card_stale),
    ("agent-run-split", stage::agent_run_split),
    ("agent-run-history", stage::agent_run_history),
    ("agent-run-dark", stage::agent_run_dark),
    ("agent-bar-dark", stage::agent_bar_dark),
    ("agent-ghost-dark", stage::agent_ghost_dark),
    ("collapsed", |s| {
        s.ui.hierarchy_open = false;
        s.ui.layers_open = false;
    }),
    ("kicad-colors", |s| s.run(Action::CycleLayerColors)),
    ("kicad-classic", |s| {
        s.run(Action::CycleLayerColors);
        s.run(Action::CycleLayerColors);
    }),
    ("board", |s| s.ui.view = View::Board),
    ("board-dark", |s| {
        s.ui.view = View::Board;
        s.show_appearance_of_app(crate::theme::Appearance::Cold);
    }),
    ("old-skool-via-color", |s| board_display::via_color_scene(s, true)),
    ("old-skool-via-color-off", |s| board_display::via_color_scene(s, false)),
    ("force-show-fields", |s| board_display::force_show_fields_scene(s, true)),
    ("force-show-fields-off", |s| board_display::force_show_fields_scene(s, false)),
    ("board-display-origin", |s| {
        s.ui.view = View::Board;
        s.run_command("board.set_origin", json!({ "type": "grid", "point": [100_000_000, 80_000_000] }));
        s.ui.pcbnew.pcb_display_origin_mode = 2;
        s.ui.pcbnew.pcb_display_origin_invert_x_axis = true;
        s.ui.pointer = Some([700.0, 400.0]);
        s.update_readouts();
    }),
    ("board-page-limits", |s| {
        s.ui.view = View::Board;
        let Some(board) = s.board() else { return };
        let mils_to_nm = 25_400.0;
        let corner = V2::new((board.page.width_mils * mils_to_nm) as i32, (board.page.height_mils * mils_to_nm) as i32);
        let insets = s.panel_insets(View::Board);
        s.canvases[BOARD].fit(V2::ZERO, corner, insets);
    }),
    ("move-courtyard-conflict", tools::courtyard_scene),
    ("craft-guides", |s| tools::guides_scene(s, [95.0, 115.0], 18.0)),
    ("craft-guides-short", |s| tools::gap_guides_scene(s, 1_000_000, 0, 24.0)),
    ("craft-guides-long", |s| tools::gap_guides_scene(s, 100_250_000, 0, 3.0)),
    ("craft-guides-rows", |s| tools::gap_guides_scene(s, 1_000_000, 1, 24.0)), ("craft-guides-45", |s| tools::slant_guides_scene(s, 18.0, false)), ("craft-guides-pins", |s| tools::slant_guides_scene(s, 18.0, true)),
    ("craft-rubber", |s| tools::sheet_scene_at(s, [129.54, 129.54], 12.0)),
    ("move-ratsnest", stage::move_ratsnest_scene),
    ("move-track-ratsnest", stage::move_track_ratsnest_scene),
    ("clarify-highlight", tools::clarify_highlight_scene),
    ("route-tool-idle", |s| tools::route_scene(s, "idle")),
    ("route-tool", |s| tools::route_scene(s, "head")),
    ("route-selected", |s| tools::route_scene(s, "selected")),
    ("route-autoroute-read-collapsed", |s| tools::route_scene(s, "autoroute-read-collapsed")),
    ("route-autoroute-intent", |s| tools::route_scene(s, "autoroute-intent")),
    ("route-autoroute-intent-changed", |s| tools::route_scene(s, "autoroute-intent-changed")),
    ("route-autoroute-hv-banner", |s| tools::route_scene(s, "autoroute-hv-banner")),
    ("route-autoroute-running-preview", |s| tools::route_scene(s, "autoroute-running-preview")),
    ("route-autoroute-review-fix", |s| tools::route_scene(s, "autoroute-review-fix")),
    ("route-autoroute-keep-area", |s| tools::route_scene(s, "autoroute-keep-area")),
    ("route-autoroute-repair-toast", |s| tools::route_scene(s, "autoroute-repair-toast")),
    ("route-autoroute-setup", |s| tools::route_scene(s, "autoroute-setup")),
    ("route-autoroute-setup-pairs", |s| tools::route_scene(s, "autoroute-setup-pairs")),
    ("route-autoroute-setup-nothing-selected", |s| tools::route_scene(s, "autoroute-setup-nothing")),
    ("route-autoroute-setup-nets", |s| tools::route_scene(s, "autoroute-setup-nets")),
    ("route-autoroute-setup-reading", |s| tools::route_scene(s, "autoroute-setup-reading")),
    ("route-autoroute-running", |s| tools::route_scene(s, "autoroute-running")),
    ("route-autoroute-checking", |s| tools::route_scene(s, "autoroute-checking")),
    ("route-autoroute-stopping", |s| tools::route_scene(s, "autoroute-stopping")),
    ("route-autoroute-review", |s| tools::route_scene(s, "autoroute-review")),
    ("route-autoroute-review-open", |s| tools::route_scene(s, "autoroute-review-open")),
    ("route-autoroute-review-stopped", |s| tools::route_scene(s, "autoroute-review-stopped")),
    ("route-autoroute-review-shoved", |s| tools::route_scene(s, "autoroute-review-shoved")),
    ("route-autoroute-open", |s| tools::route_scene(s, "autoroute")),
    ("route-shove", |s| tools::route_scene(s, "shove")), ("route-hug", |s| tools::route_scene(s, "hug")),
    ("route-pair", |s| tools::route_scene(s, "pair")),
    ("route-highlight", |s| tools::route_scene(s, "highlight")),
    ("highlight-two-nets", |s| {
        s.set_view(View::Board);
        let Some(board) = s.board() else { return };
        let mut seen = HashSet::new();
        let pads: Vec<Kiid> = board.footprints.iter().flat_map(|f| f.pads.iter()).filter(|pad| pad.net > 0 && seen.insert(pad.net)).take(2).map(|pad| pad.uuid).collect();
        s.selected = std::sync::Arc::new(pads.into_iter().collect());
        s.run(Action::HighlightNetSelection);
    }),
    ("route-sizes", |s| tools::sizes_scene(s, "open")),
    ("route-sizes-error", |s| tools::sizes_scene(s, "error")), ("route-sizes-walk", |s| tools::sizes_scene(s, "walk")),
    ("route-via-layer", tools::via_scene),
    ("hold-distance", tools::measure::scene), ("rotate-angle", |s| tools::rotate_scene(s, "U1", "45")),
    ("rotate-angle-invalid", |s| tools::rotate_scene(s, "U1", "4x")), ("view-angle-25", |s| tools::view_angle::scene(s, 25.0)), ("view-angle-negative", |s| tools::view_angle::scene(s, -90.0)),
    ("break-track-locked", tools::break_scene),
    ("inspect-pick-clearance", tools::inspect_pick_scene),
    ("layer-pair", |s| tools::pair_scene(s, "open")),
    ("layer-pair-inner", |s| tools::pair_scene(s, "inner")),
    ("layer-pair-presets", |s| tools::pair_scene(s, "presets")),
    ("route-drag", |s| tools::route_scene(s, "drag")),
    ("route-drag-free", |s| tools::route_scene(s, "drag-free")),
    ("route-drag-footprint", |s| tools::route_scene(s, "drag-footprint")),
    ("route-drag-pair", |s| tools::route_scene(s, "drag-pair")),
    ("route-ghost", |s| tools::route_scene(s, "ghost")),
    ("route-ribbon", |s| tools::route_scene(s, "ribbon")),
    ("route-ribbon-via", |s| tools::route_scene(s, "ribbon-via")),
    ("route-pad-exit", |s| tools::route_scene(s, "pad-exit")),
    ("draw-idle", |s| tools::draw_scene(s, "line", "idle")),
    ("draw-line", |s| tools::draw_scene(s, "line", "started")),
    ("draw-snap-line", |s| tools::draw_scene(s, "line", "snap-line")),
    ("draw-line-commit", |s| tools::draw_scene(s, "line", "commit")),
    ("draw-rectangle", |s| tools::draw_scene(s, "rectangle", "started")),
    ("draw-rectangle-commit", |s| tools::draw_scene(s, "rectangle", "commit")),
    ("draw-circle", |s| tools::draw_scene(s, "circle", "started")),
    ("draw-arc-radius", |s| tools::draw_scene(s, "arc", "arc-radius")),
    ("draw-arc", |s| tools::draw_scene(s, "arc", "started")),
    ("draw-arc-commit", |s| tools::draw_scene(s, "arc", "commit")),
    ("draw-textbox-idle", |s| tools::draw_scene(s, "textbox", "idle")),
    ("draw-textbox", |s| tools::draw_scene(s, "textbox", "started")),
    ("draw-textbox-form", |s| tools::draw_scene(s, "textbox", "commit")),
    ("draw-point", |s| tools::draw_scene(s, "point", "started")),
    ("draw-image-idle", |s| tools::draw_scene(s, "image", "idle")),
    ("draw-barcode-idle", |s| tools::draw_scene(s, "barcode", "idle")),
    ("draw-barcode-placed", |s| tools::draw_scene(s, "barcode", "commit")),
    ("draw-characteristics", |s| tools::draw_scene(s, "characteristics", "started")),
    ("draw-stackup", |s| tools::draw_scene(s, "stackup", "started")),
    ("draw-characteristics-idle", |s| tools::draw_scene(s, "characteristics", "idle")),
    ("draw-stackup-idle", |s| tools::draw_scene(s, "stackup", "idle")),
    ("draw-characteristics-commit", |s| tools::draw_scene(s, "characteristics", "commit")),
    ("draw-stackup-commit", |s| tools::draw_scene(s, "stackup", "commit")),
    ("long-command-form", |s| {
        palette::open_form(s, "board_defaults.set");
        s.ui.palette_open = true;
    }),
    ("history-open", |s| history::scene_open(s)),
    ("paste-carry", stage::paste_carry),
    ("duplicate-carry", |s| {
        s.ui.view = View::Board;
        select_footprints(s, &["U1"]);
        s.ui.pointer = Some([700.0, 400.0]);
        s.run(Action::Command("common.Interactive.duplicate"));
        tools::moved(s, [980.0, 560.0], &mut Tx::default());
    }),
    ("draw-via-track", |s| {
        s.ui.view = View::Board;
        tools::via_track_scene(s);
    }),
    ("rehatch", |s| {
        s.ui.view = View::Board;
        s.run_command("board.add_rectangle", serde_json::json!({ "layer": "F.Silkscreen", "start": [100_000_000, 60_000_000], "end": [125_000_000, 75_000_000], "width": 300_000 }));
        let Some(id) = s.engine.as_ref().and_then(|engine| engine.design().pcb().drawings.last().map(|drawing| drawing.uuid())) else { return };
        s.run_command("item.set", serde_json::json!({ "id": id.to_string(), "property": "Fill", "value": "Cross-hatch" }));
        s.run_command("item.move", serde_json::json!({ "ids": [id.to_string()], "dx": 10_000_000, "dy": 8_000_000 }));
    }),
    ("offset-tool", |s| {
        s.ui.view = View::Board;
        select_footprints(s, &["U1"]);
        tools::offset_scene(s, [620.0, 440.0], [760.0, 400.0]);
    }),
    ("microwave-line-preview", |s| {
        s.ui.view = View::Board;
        tools::start_microwave_line(s);
        tools::microwave_line_scene(s, [600.0, 430.0], [860.0, 380.0]);
    }),
    ("microwave-gap-carry", |s| {
        s.ui.palette_open = true;
        palette::open_form(s, "board.add_microwave_gap");
        s.fill_form(|form| {
            form.fill_length("size", 2_000_000);
            form.fill_length("track_width", 1_500_000);
        });
        palette::form::apply(s);
        tools::moved(s, [720.0, 380.0], &mut Tx::default());
    }),
    ("reference-image-carry", stage::reference_image_carry),
    ("reference-image-point-editor", stage::reference_image_point_editor),
    ("paste-image-carry", stage::paste_image_carry),
    ("table-cells-selected", tools::table_cells_scene),
    ("table-cell-point-editor", tools::table_cell_point_editor_scene),
    ("group-point-editor", |s| {
        s.set_view(View::Board);
        let mut ids = Vec::new();
        for (start, end) in [([100_000_000, 60_000_000], [125_000_000, 60_000_000]), ([100_000_000, 75_000_000], [125_000_000, 75_000_000]), ([100_000_000, 60_000_000], [112_000_000, 78_000_000])] {
            s.run_command("board.add_line", serde_json::json!({ "layer": "F.Silkscreen", "start": start, "end": end, "width": 400_000 }));
            ids.extend(s.last_added.first().map(|id| id.to_string()));
        }
        s.run_command("board_item.group", serde_json::json!({ "ids": ids }));
        s.set_selection(s.last_added.first().copied().into_iter().collect());
    }),
    ("edit-vertices", |s| {
        s.set_view(View::Board);
        let Some(id) = s.board().and_then(|board| board.zones.first().map(|zone| zone.uuid)) else { return };
        s.set_selection(std::iter::once(id).collect());
        s.run_kicad_action("pcbnew.InteractiveEdit.editVertices");
    }),
    ("footprint-dimensions", |s| {
        let Some(document) = open_footprint(s, "footprints:TO-92") else { return };
        let call = |command: &str, args: serde_json::Value| kelvin_engine::core::Call { command: command.into(), args };
        s.engine_call(call("board.add_dimension_aligned", serde_json::json!({ "document": document, "layer": "F.Fab", "start": [-2_540_000, 0], "end": [2_540_000, 0], "height": 4_500_000 })));
        s.engine_call(call("board.add_dimension_radial", serde_json::json!({ "document": document, "layer": "F.Fab", "center": [0, 0], "end": [2_540_000, 2_540_000] })));
        s.engine_call(call("board.add_point", serde_json::json!({ "document": document, "layer": "F.Fab", "at": [0, -3_000_000] })));
    }),
    ("footprint-point-editor", |s| {
        let Some(document) = open_footprint(s, "footprints:TO-92") else { return };
        s.run_command("board.add_arc", serde_json::json!({ "document": document, "layer": "F.SilkS", "center": [0, 0], "start": [2_000_000, 0], "end": [0, 2_000_000], "clockwise": true }));
        s.set_selection(s.last_added.first().copied().into_iter().collect());
        let canvas = &mut s.canvases[FOOTPRINT];
        canvas.jump_to(([0.0, 0.0], canvas.viewport()[0].max(1.0) / 12_000_000.0));
    }),
    ("footprint-pad-point-editor", |s| {
        let Some(document) = open_footprint(s, "footprints:TO-92") else { return };
        let pad = s.engine.as_ref().and_then(|engine| {
            let doc = engine.design().document(&document).ok()?;
            engine.design().footprint(doc).pads.iter().find(|pad| pad.number == "2").map(|pad| pad.uuid)
        });
        s.set_selection(pad.into_iter().collect());
    }),
    ("footprint-text-box-point-editor", |s| {
        let Some(document) = open_footprint(s, "footprints:TO-92") else { return };
        s.run_command("board.add_text_box", serde_json::json!({ "document": document, "layer": "F.Fab", "start": [-3_000_000, 1_200_000], "end": [3_000_000, 4_400_000], "text": "TO-92 pin 1 left" }));
        let text_box = s.last_added.first().copied();
        s.set_selection(text_box.into_iter().collect());
    }),
    ("footprint-dimension-point-editor", |s| {
        let Some(document) = open_footprint(s, "footprints:TO-92") else { return };
        s.run_command("board.add_dimension_aligned", serde_json::json!({ "document": document, "layer": "F.Fab", "start": [-2_540_000, 0], "end": [2_540_000, 0], "height": 6_000_000 }));
        let dimension = s.last_added.first().copied();
        s.set_selection(dimension.into_iter().collect());
    }),
    ("footprint-rule-area", |s| {
        let Some(document) = open_footprint(s, "footprints:TO-92") else { return };
        s.run_command("board.add_rule_area", serde_json::json!({ "document": document, "layer": "F.Cu", "points": [[-4_000_000, -4_000_000], [4_000_000, -4_000_000], [4_000_000, 4_000_000], [-4_000_000, 4_000_000]] }));
    }),
    ("footprint-text-table", |s| {
        let Some(document) = open_footprint(s, "footprints:TO-92") else { return };
        s.run_command("board.add_text", serde_json::json!({ "document": document, "layer": "F.SilkS", "at": [0, 2_500_000], "text": "TO-92" }));
        s.run_command("board.add_table", serde_json::json!({ "document": document, "layer": "F.Fab", "start": [-4_000_000, 4_000_000], "end": [4_000_000, 7_000_000] }));
        let table = s.engine.as_ref().and_then(|engine| {
            let doc = engine.design().document(&document).ok()?;
            engine.design().footprint(doc).drawings.iter().find_map(|drawing| if let kelvin_engine::pcb::item::Drawing::Table(table) = drawing { Some(table.uuid) } else { None })
        });
        s.set_selection(table.into_iter().collect());
        s.zoom_to_area(V2::new(-8_000_000, -8_000_000), V2::new(8_000_000, 9_000_000));
    }),
    ("page-settings-schematic", |s| {
        s.set_view(View::Schematic);
        crate::dialogs::open(s, &crate::dialogs::page_settings::SCHEMATIC);
    }),
    ("board-page-fit", |s| {
        s.set_view(View::Board);
        s.zoom_to_area(V2::ZERO, V2::new(297_000_000, 210_000_000));
    }),
    ("page-settings-board", |s| {
        s.set_view(View::Board);
        crate::dialogs::open(s, &crate::dialogs::page_settings::BOARD);
        s.fill_form(|form| {
            form.choose("paper", "User");
        });
    }),
    ("microwave-polygon-file", |s| {
        s.ui.view = View::Board;
        s.ui.palette_open = true;
        palette::open_form(s, "board.add_microwave_polygon");
        if let Some(form) = s.palette.form.as_mut() {
            palette::form_import::show_browse(form);
        }
    }),
    ("draw-import-form", |s| tools::import_scene(s, "form")),
    ("draw-import-dxf", |s| tools::import_scene(s, "dxf")),
    ("draw-import-error", |s| tools::import_scene(s, "error")),
    ("draw-import-browse", |s| tools::import_scene(s, "browse")),
    ("draw-import-position", |s| tools::import_scene(s, "position")),
    ("draw-import", |s| tools::import_scene(s, "started")),
    ("draw-import-commit", |s| tools::import_scene(s, "commit")),
    ("draw-table", |s| tools::draw_scene(s, "table", "started")),
    ("draw-table-commit", |s| tools::draw_scene(s, "table", "commit")),
    ("table-properties", |s| tools::table_properties_scene(s, true)),
    ("group-properties", tools::group_properties_scene),
    ("image-properties", tools::image_properties_scene),
    ("table-properties-empty", |s| tools::table_properties_scene(s, false)),
    ("footprint-context-menu", |s| {
        open_footprint(s, "Package_SO:SOIC-8_3.9x4.9mm_P1.27mm");
        let ids = s.footprint_editor.board.as_ref().map(|board| board.footprints[0].pads.iter().take(3).map(|pad| pad.uuid).collect()).unwrap_or_default();
        s.set_selection(ids);
        palette::menu::open(s, [640.0, 260.0]);
    }),
    ("footprint-tools-menu", |s| {
        open_footprint(s, "Package_SO:SOIC-8_3.9x4.9mm_P1.27mm");
        palette::menu::toggle_flyout(s, "board-tool-more", &board_strip::FLYOUT);
        if let Some(menu) = s.palette.menu.as_mut() {
            menu.open = Some(3);
        }
    }),
    ("autoplace-progress", autoplace::progress_scene),
    ("autoplace-selected", |s| {
        let ids = s.engine.as_ref().map(|engine| engine.design().pcb().footprints.iter().take(6).map(|footprint| footprint.uuid).collect()).unwrap_or_default();
        s.set_selection(ids);
        s.run(keymap::Action::AutoplaceSelected);
    }),
    ("table-properties-syntax-help", |s| {
        tools::table_properties_scene(s, true);
        crate::dialogs::pcb::table_syntax_help(s);
    }),
    ("draw-via", |s| tools::draw_scene(s, "via", "started")),
    ("draw-via-nets", tools::via_nets_scene),
    ("draw-via-commit", |s| tools::draw_scene(s, "via", "commit")),
    ("draw-dim-aligned", |s| tools::draw_scene(s, "aligned", "started")),
    ("draw-dim-orthogonal", |s| tools::draw_scene(s, "orthogonal", "started")),
    ("draw-dim-center", |s| tools::draw_scene(s, "center", "started")),
    ("draw-dim-radial", |s| tools::draw_scene(s, "radial", "started")),
    ("draw-leader-idle", |s| tools::draw_scene(s, "leader", "idle")),
    ("draw-leader", |s| tools::draw_scene(s, "leader", "started")),
    ("draw-dim-aligned-commit", |s| tools::draw_scene(s, "aligned", "commit")),
    ("draw-bezier-control", |s| tools::draw_scene(s, "bezier", "control")),
    ("draw-bezier", |s| tools::draw_scene(s, "bezier", "started")),
    ("draw-bezier-commit", |s| tools::draw_scene(s, "bezier", "commit")),
    ("draw-polygon", |s| tools::draw_scene(s, "polygon", "started")),
    ("draw-polygon-commit", |s| tools::draw_scene(s, "polygon", "commit")),
    ("draw-zone-idle", |s| tools::draw_scene(s, "zone", "idle")),
    ("draw-zone", |s| tools::draw_scene(s, "zone", "started")),
    ("draw-zone-commit", |s| tools::draw_scene(s, "zone", "commit")),
    ("draw-rule-area", |s| tools::draw_scene(s, "rule-area", "started")),
    ("tune-hover", |s| tools::tune_scene(s, "hover")),
    ("tune-preview", |s| tools::tune_scene(s, "preview")),
    ("tune-commit", |s| tools::tune_scene(s, "commit")),
    ("tune-drag", |s| tools::tune_scene(s, "drag")),
    ("tune-click", |s| tools::tune_scene(s, "click")),
    ("tune-settings", |s| tools::tuning_settings_scene(s, false)),
    ("tune-settings-target", |s| tools::tuning_settings_scene(s, true)),
    ("tune-settings-delay", tools::tuning_settings_delay_scene),
    ("place-footprint-chooser", |s| tools::footprint_place_scene(s, "chooser")),
    ("place-footprint-chooser-3d", |s| tools::footprint_place_scene(s, "chooser3d")),
    ("place-footprint", |s| tools::footprint_place_scene(s, "follow")),
    ("place-footprint-chooser-browse", |s| tools::footprint_place_scene(s, "browse")),
    ("place-footprint-chooser-recent", |s| tools::footprint_place_scene(s, "recent")),
    ("place-footprint-chooser-unselected", |s| tools::footprint_place_scene(s, "unselected")),
    ("tune-pair-preview", |s| tools::tune_scene(s, "pair-preview")),
    ("tune-skew-preview", |s| tools::tune_scene(s, "skew-preview")),
    ("draw-zone-settings", |s| tools::draw_scene(s, "zone", "settings")),
    ("draw-rule-area-settings", |s| tools::draw_scene(s, "rule-area", "settings")),
    ("technical", stage::technical),
    ("point-editor-zone", stage::zone_corner),
    ("checks", |s| s.run(Action::RunErc)), ("checks-price-cliffs", checks::price_cliffs::scene), ("checks-datasheets-no-agent", |s| checks::datasheets_scene::scene(s, "no-agent")), ("checks-datasheets-ready", |s| checks::datasheets_scene::scene(s, "ready")), ("checks-datasheets-running", |s| checks::datasheets_scene::scene(s, "running")), ("checks-datasheets-findings", |s| checks::datasheets_scene::scene(s, "findings")), ("checks-datasheets-unproven", |s| checks::datasheets_scene::scene(s, "unproven")), ("checks-datasheets-stale", |s| checks::datasheets_scene::scene(s, "stale")), ("checks-datasheets-nothing", |s| checks::datasheets_scene::scene(s, "nothing")), ("checks-datasheets-schematic", |s| checks::datasheets_scene::scene(s, "schematic")), ("checks-datasheets-listed", |s| checks::datasheets_scene::scene(s, "listed")), ("checks-datasheets-not-checked", |s| checks::datasheets_scene::scene(s, "not-checked")), ("checks-datasheets-all-checked", |s| checks::datasheets_scene::scene(s, "all-checked")),
    ("compare-symbol", stage::compare_symbol),
    ("compare-footprint", stage::compare_footprint),
    ("compare-footprint-blend", |s| {
        OWN.iter().find(|(name, _)| *name == "compare-footprint").map(|(_, build)| build(s));
        s.set_visual_blend(25);
    }),
    ("bare", |s| s.ui.panels = false),
    ("ds-grid", |s| {
        let grid = &mut s.ui.pl_editor.base.window.inner.grid;
        (grid.show, grid.style) = (true, 1);
        drawing_sheet_editor::scene(s, "Line");
    }),
    ("ds-crosshair", |s| {
        let cursor = &mut s.ui.pl_editor.base.window.inner.cursor;
        (cursor.always_show_cursor, cursor.cross_hair_mode) = (true, 1);
        s.ui.pointer = Some([700.0, 450.0]);
        drawing_sheet_editor::scene(s, "Line");
    }),
    ("ds-item", |s| drawing_sheet_editor::scene(s, "Text")),
    ("ds-user-theme", |s| drawing_sheet_editor::scene(s, "user-theme")),
    ("ds-line", |s| drawing_sheet_editor::scene(s, "Line")),
    ("ds-rect", |s| drawing_sheet_editor::scene(s, "Rectangle")),
    ("ds-polygon", |s| drawing_sheet_editor::scene(s, "Imported Shape")),
    ("ds-bitmap", |s| drawing_sheet_editor::scene(s, "Image")),
    ("ds-all", |s| drawing_sheet_editor::scene(s, "all")),
    ("ds-empty", |s| drawing_sheet_editor::scene(s, "empty")),
    ("ds-error", |s| drawing_sheet_editor::scene(s, "error")),
    ("ds-choice", |s| drawing_sheet_editor::scene(s, "choice")),
    ("ds-options", |s| drawing_sheet_editor::scene(s, "options")),
    ("ds-page", |s| drawing_sheet_editor::scene(s, "page")),
    ("ds-light", |s| drawing_sheet_editor::scene(s, "palette")),
    ("ds-keywords", |s| drawing_sheet_editor::scene(s, "keywords")),
    ("ds-append", |s| drawing_sheet_editor::scene(s, "append")),
    ("kicad-keys", |s| {
        s.keymap = Keymap::new(keymap::Preset::KiCad);
        s.ui.palette_open = true;
        s.ui.query = TextEdit::new(">zoom");
    }),
    ("drc", |s| {
        s.set_view(View::Board);
        s.run(Action::RunDrc);
    }),
    ("drc-path", |s| checks::scene(s, "drc-path")),
    ("checks-not-run", |s| checks::scene(s, "not-run")),
    ("checks-refill", |s| checks::scene(s, "refill")),
    ("checks-filtered", |s| checks::scene(s, "filtered")),
    ("checks-parity", |s| checks::scene(s, "parity")),
    ("checks-ignored", |s| checks::scene(s, "ignored")),
    ("checks-detail", |s| checks::scene(s, "detail")),
    ("checks-comment", |s| checks::scene(s, "comment")),
    ("checks-excluded", |s| checks::scene(s, "excluded")),
    ("checks-inspect-violation", |s| checks::scene(s, "inspect-violation")),
    ("checks-inspect-clearance", |s| checks::scene(s, "inspect-clearance")),
    ("checks-inspect-constraints", |s| checks::scene(s, "inspect-constraints")),
    ("checks-inspect-diff", |s| checks::scene(s, "inspect-diff")),
    ("checks-inspect-symbol", |s| checks::scene(s, "inspect-symbol")),
    ("checks-inspect-empty", |s| checks::scene(s, "inspect-empty")),
    ("checks-menu", |s| checks::scene(s, "menu")),
    ("checks-power-flag-menu", |s| checks::scene(s, "power-flag-menu")),
    ("checks-power-flag-added", |s| checks::scene(s, "power-flag-added")),
    ("checks-power-flag-left", |s| checks::flag_direction(s, -1, 0)),
    ("checks-power-flag-right", |s| checks::flag_direction(s, 1, 0)),
    ("checks-power-flag-up", |s| checks::flag_direction(s, 0, -1)),
    ("checks-power-flag-down", |s| checks::flag_direction(s, 0, 1)),
    ("footprint-offer", footprint_offer::scene),
    ("board_silk_before", |s| checks::silk_scene(s, false)),
    ("board_silk_after", |s| checks::silk_scene(s, true)),
    ("checks-drc", |s| checks::scene(s, "drc")),
    ("checks-problem", |s| checks::scene(s, "problem")),
    ("checks-drc-selected", |s| checks::scene(s, "drc-selected")),
    ("checks-stale", |s| checks::scene(s, "stale")), ("crosstalk", crosstalk::scene), ("signal-type", |s| signals::scene(s, None)), ("signal-type-usb", |s| signals::scene(s, Some("usb2"))), ("checks-signals", signals::marks_scene), ("signal-type-routing", signals::routing_scene), ("xray", xray::scenes::found), ("xray-dark", xray::scenes::found_dark), ("xray-narrowest", xray::scenes::narrowest), ("xray-heat", xray::scenes::heat), ("xray-heat-dark", xray::scenes::heat_dark), ("xray-3d", xray::scenes::found_3d), ("xray-3d-dark", xray::scenes::found_3d_dark), ("xray-3d-bottom", xray::scenes::bottom_3d), ("xray-3d-heat", xray::scenes::heat_3d), ("xray-stale", xray::scenes::stale), ("xray-running", xray::scenes::running), ("xray-supply", xray::scenes::supply), ("xray-supply-dark", xray::scenes::supply_dark), ("versions-board", super::versions::scenes::board), ("versions-board-dark", super::versions::scenes::board_dark), ("versions-sch", super::versions::scenes::schematic), ("versions-sch-dark", super::versions::scenes::schematic_dark), ("versions-export", super::factory_versions::scenes::open), ("versions-export-run", super::factory_versions::scenes::run), ("versions-zoom", super::versions::scenes::zoom),
    ("palette-recent", palette::scenes::recent),
    ("palette-engine", palette::scenes::engine),
    ("palette-disabled", palette::scenes::disabled),
    ("palette-form", palette::scenes::form),
    ("palette-form-error", palette::scenes::form_error),
    ("palette-form-missing", palette::scenes::form_missing),
    ("palette-form-failed", palette::scenes::form_failed),
    ("about", palette::about::scene),
    ("about-version", palette::about::scene_version),
    ("about-license", palette::about::scene_license), ("whats-new-row", whats_new::scene), ("whats-new-list", whats_new::scene_list), ("whats-new-help", whats_new::scene_help), ("whats-new-search", whats_new::scene_search), ("whats-new-unavailable", whats_new::scene_unavailable), ("report-form", palette::report::scenes::form), ("report-facts", palette::report::scenes::facts), ("report-drafting", palette::report::scenes::drafting), ("report-draft", palette::report::scenes::draft), ("report-draft-manual", palette::report::scenes::draft_manual), ("report-draft-no-gh", palette::report::scenes::draft_no_gh), ("report-confirm", palette::report::scenes::confirm), ("report-confirm-browser", palette::report::scenes::confirm_browser), ("report-filed", palette::report::scenes::filed), ("report-failed", palette::report::scenes::failed), ("report-unknown", palette::report::scenes::unknown), ("report-quarantined", palette::report::scenes::quarantined),
    ("hotkeys", palette::hotkeys::scene), ("shortcut-second-key", sequence::scene), ("preferences-shortcuts-altium", sequence::scene_settings),
    ("hotkey-differs", palette::hotkeys::scene_differs),
    ("hotkeys-conflict", palette::hotkeys::scene_conflict),
    ("hotkeys-capture", palette::hotkeys::scene_capture),
    ("hotkeys-changed", palette::hotkeys::scene_changed),
    ("context-menu", palette::scenes::context_menu),
    ("show-context-menu", palette::scenes::show_context_menu_action),
    ("context-zoom", palette::scenes::context_zoom),
    ("context-select", palette::scenes::context_select),
    ("context-footprint", palette::scenes::context_footprint),
    ("context-zone", palette::scenes::context_zone),
    ("context-footprint-editor-pad", palette::scenes::context_footprint_editor_pad),
    ("context-footprint-editor-zoom", palette::scenes::context_footprint_editor_zoom),
    ("context-symbol", palette::scenes::context_symbol),
    ("context-symbol-units", palette::scenes::context_symbol_units),
    ("context-table-cell", palette::scenes::context_table_cell),
    ("context-pins", palette::scenes::context_pins),
    ("probe-pin", palette::scenes::probe_pin),
    ("edit-symbol-copy", palette::scenes::edit_symbol_copy),
    ("wire-tool-menu", palette::scenes::wire_tool_menu),
    ("symbol-context-menu", palette::scenes::symbol_context_menu),
    ("symbol-context-zoom", palette::scenes::symbol_context_zoom),
    ("symbol-actions-flyout", |s| {
        open_symbol(s, "Device:R");
        s.symbol_editor.actions_open = true;
    }),
    ("lib-shape-properties", |s| {
        open_symbol(s, "Amplifier_Operational:LM2904");
        let shape = s.symbol_editor.parts.iter().find(|part| part.shape).map(|part| part.id);
        s.set_selection(shape.into_iter().collect());
        s.run(Action::Properties);
        if let Some(form) = s.palette.form.as_mut() {
            form.fill_length("stroke_width", 250_000);
            form.choose("fill", "color");
            form.fill("fill_color", "#c8e0ff");
        }
    }),
    ("symbol-editor-colors", |s| {
        open_symbol(s, "Device:R");
        s.ui.symbol_editor.use_eeschema_color_settings = false;
        s.ui.symbol_editor.base.params.appearance_color_theme = "_builtin_classic".into();
        s.rebuild_symbol(true);
    }),
    ("welcome-newer-kicad", crate::first_run::newer::scene),
    ("preferences-first-run", crate::preferences::scenes::first_run),
    ("board-empty", |s| super::stage::empty_scene(s, false)),
    ("board-empty-with-schematic", |s| super::stage::empty_scene(s, true)),
    ("chooser-no-results", |s| chooser::scene(s, "xyz-no-library-result", false)),
    ("ai-off-main", crate::ai_switch::off_scene),
    ("ai-on-main", |s| {
        s.ui.palette_open = true;
        s.ui.query = TextEdit::new("agent");
    }),
    ("ai-off-preferences", crate::ai_switch::preferences_scene),
    ("ai-turn-off-confirm", crate::ai_switch::confirm_scene),
    ("preferences-agents", crate::connect_agents::scene),
    ("preferences-symbol-colors", crate::preferences::scenes::symbol_colors),
    ("preferences-theme-files", crate::preferences::scenes::theme_files),
    ("new-symbol", |s| {
        open_symbol(s, "Amplifier_Operational:LM358");
        s.run(Action::SymbolNewSymbol);
    }),
    ("new-symbol-derived", |s| {
        open_symbol(s, "Amplifier_Operational:LM358");
        s.run(Action::SymbolNewSymbol);
        if let Some(form) = s.palette.form.as_mut() {
            form.fill("parent", "LM358");
        }
        crate::shell::palette::form::changed(s, "parent");
    }),
    ("update-schematic-from-pcb", |s| s.run(Action::UpdateSchematicFromPcb)),
    ("rescue-symbols", |s| s.run(Action::RescueSymbols)),
    ("remap-symbols", |s| s.run(Action::RemapSymbols)),
    ("select-connection-pins", stage::select_connection_pins),
    ("item-colors-own", stage::item_colors_own),
    ("item-colors-theme", |s| {
        s.set_view(View::Schematic);
        s.run(Action::ToggleOverrideItemColors);
    }),
    ("pin-properties", |s| {
        open_symbol(s, "Device:R");
        let pin = s.symbol_view("Device", "R").ok().and_then(|view| view.items.iter().find_map(|item| match item {
            kelvin_engine::sch::lib_symbol::LibItem::Pin(pin) if pin.unit == 1 => Some(pin.uuid),
            _ => None,
        }));
        if let Some(pin) = pin {
            s.set_selection([pin].into_iter().collect());
            s.run(Action::Properties);
        }
    }),
    ("pin-properties-alternates", crate::shell::palette::form_alternates::scenes::open),
    ("import-symbols", |s| {
        open_symbol(s, "Amplifier_Operational:LM358");
        s.choose_symbols_to_import("Amplifier_Operational".into(), crate::test_ref::corpus("kicad/qa/data/eeschema/spice_netlists/tlines/Transmission_Line.kicad_sym").into());
        confirm::mark_rows(s, None, false);
    }),
    ("update-symbol-fields", |s| {
        open_symbol(s, "Amplifier_Operational:LM358");
        s.run(Action::SymbolUpdateFields);
        if let Some(form) = s.palette.form.as_mut() {
            form.tick("fields", "Reference", false);
        }
    }),
    ("draw-menu", palette::scenes::draw_menu),
    ("tune-menu", palette::scenes::tune_menu),
    ("via-menu", palette::scenes::via_menu),
    ("draw-zone-cutout", |s| tools::draw_scene(s, "zone-cutout", "started")),
    ("draw-zone-cutout-commit", |s| tools::draw_scene(s, "zone-cutout", "commit")),
    ("draw-zone-similar", |s| tools::draw_scene(s, "zone-similar", "started")),
    ("route-menu", palette::scenes::route_menu),
    ("route-menu-corners", palette::scenes::route_menu_corners),
    ("context-grid", palette::scenes::context_grid),
    ("palette-menus", palette::scenes::menus),
    ("palette-menus-search", palette::scenes::menus_search),
    ("footprint-dialog-display-origin", |s| {
        s.set_view(View::Board);
        s.run_command("board.set_origin", json!({ "type": "grid", "point": [100_000_000, 80_000_000] }));
        s.ui.pcbnew.pcb_display_origin_mode = 2;
        s.ui.pcbnew.pcb_display_origin_invert_x_axis = true;
        select_footprints(s, &["U1"]);
        crate::dialogs::open(s, &crate::dialogs::pcb::BOARD_FOOTPRINT_PROPERTIES);
    }),
    ("footprint-editor-display-origin", |s| {
        open_footprint(s, "footprints:TO-92");
        s.ui.footprint_editor.origin_invert_x_axis = true;
        s.ui.footprint_editor.origin_invert_y_axis = true;
        s.ui.pointer = Some([700.0, 400.0]);
        s.update_readouts();
    }),
    ("inspect-via-display-origin", |s| {
        s.run_command("board.set_origin", json!({ "type": "grid", "point": [100_000_000, 80_000_000] }));
        s.ui.pcbnew.pcb_display_origin_mode = 2;
        s.ui.pcbnew.pcb_display_origin_invert_x_axis = true;
        inspector::scene(s, "via", false);
    }),
    ("inspect-track", |s| inspector::scene(s, "track", false)), ("inplace-value", |s| tools::inplace_scene(s, "value")), ("inplace-values", |s| tools::inplace_scene(s, "values")), ("inplace-board-values", |s| tools::inplace_scene(s, "board-values")), ("inplace-footprint-field", |s| tools::inplace_scene(s, "footprint-field")), ("inplace-label", |s| tools::inplace_scene(s, "label")), ("inplace-track", |s| tools::inplace_scene(s, "track")), ("inplace-pad", |s| tools::inplace_scene(s, "pad")), ("inplace-footprint", |s| tools::inplace_scene(s, "footprint")), ("inplace-value-dark", |s| stage::dark(s, |s| tools::inplace_scene(s, "value"))), ("inplace-track-dark", |s| stage::dark(s, |s| tools::inplace_scene(s, "track"))),
    ("inspect-track-edit", |s| inspector::scene(s, "track", true)), ("inspect-track-typed", |s| inspector::typed_place(s, "track", "End Y", "+1.5")), ("inspect-footprint-typed", |s| inspector::typed_place(s, "footprint", "Position X", "+12")), ("inspect-symbol-typed", |s| inspector::typed_place(s, "symbol", "Position X", "+10")),
    ("inspect-via", |s| inspector::scene(s, "via", false)),
    ("inspect-via-edit", |s| inspector::scene(s, "via", true)),
    ("inspect-footprint", |s| inspector::scene(s, "footprint", false)),
    ("inspect-footprint-edit", |s| inspector::scene(s, "footprint", true)),
    ("inspect-pad", |s| inspector::scene(s, "pad", false)),
    ("pad-properties", |s| {
        inspector::scene(s, "pad", false);
        s.item_action(model::ItemAction::PadProperties);
    }),
    ("pad-custom", |s| {
        inspector::scene(s, "pad", false);
        s.item_action(model::ItemAction::PadProperties);
        if let Some(form) = s.palette.form.as_mut() {
            form.choose("shape", "custom_circle");
            form.fill("primitives", "circle 0 0 0.5 0 0 filled; segment 0 0 2 0 0.2; poly 0.1 outline 0 0 1 0 0 1");
        }
    }),
    ("pad-backdrill", stage::pad_backdrill),
    ("pad-padstack", |s| {
        inspector::scene(s, "pad", false);
        s.item_action(model::ItemAction::PadProperties);
        if let Some(form) = s.palette.form.as_mut() {
            let changed = form.dialog.map(|dialog| dialog.changed);
            form.choose("padstack_mode", "front_inner_back");
            changed.map(|changed| changed(form, "padstack_mode"));
            form.choose("edit_layer", "Inner Layers");
            changed.map(|changed| changed(form, "edit_layer"));
        }
    }),
    ("track-properties", |s| crate::dialogs::pcb::track_via_properties::scene(s, 1, 0)),
    ("via-properties", |s| crate::dialogs::pcb::track_via_properties::scene(s, 0, 1)),
    ("track-via-properties", |s| crate::dialogs::pcb::track_via_properties::scene(s, 2, 2)),
    ("via-padstack", crate::dialogs::pcb::track_via_properties::scene_padstack),
    ("track-net-change", crate::dialogs::pcb::track_via_properties::scene_net_change),
    ("inspect-zone", |s| inspector::scene(s, "zone", false)),
    ("inspect-zone-edit", |s| inspector::scene(s, "zone", true)),
    ("inspect-dimension", |s| inspector::scene(s, "dimension", false)),
    ("inspect-dimension-edit", |s| inspector::scene(s, "dimension", true)),
    ("inspect-text", |s| inspector::scene(s, "text", false)),
    ("inspect-text-edit", |s| inspector::scene(s, "text", true)),
    ("inspect-symbol", |s| inspector::scene(s, "symbol", false)),
    ("inspect-symbol-edit", |s| inspector::scene(s, "symbol", true)),
    ("inspect-symbol-field", |s| inspector::scene(s, "symbol-field", true)),
    ("inspect-label", |s| inspector::scene(s, "label", false)),
    ("inspect-note", |s| inspector::scene(s, "note", false)),
    ("inspect-label-edit", |s| inspector::scene(s, "label", true)),
    ("inspect-sheet", |s| inspector::scene(s, "sheet", false)),
    ("inspect-sheet-edit", |s| inspector::scene(s, "sheet", true)),
    ("inspect-sheet-path", inspector::long_sheet_path),
    ("sheet-fields-dialog", |s| {
        inspector::scene(s, "sheet", false);
        for _ in 0..2 {
            s.run_command("symbol.field_add", json!({ "id": s.shown_selection()[0].to_string() }));
        }
        s.item_action(model::ItemAction::FieldProperties);
        if let Some(form) = s.palette.form.as_mut() {
            form.choose("field", "Sheetname");
        }
    }),
    ("inspect-mixed", |s| inspector::scene(s, "mixed", false)),
    ("inspect-mixed-edit", |s| inspector::scene(s, "mixed", true)),
    ("inspect-error", |s| inspector::scene(s, "error", true)),
    ("board-setup", |s| s.run(Action::BoardSetup)),
    ("board-setup-constraints", |s| setup_page(s, Action::BoardSetup, "Constraints")),
    ("board-setup-sizes", |s| setup_page(s, Action::BoardSetup, "Pre-defined Sizes")),
    ("board-setup-netclasses", |s| setup_page(s, Action::BoardSetup, "Net Classes")),
    ("board-setup-netclass-picker", |s| {
        setup_page(s, Action::BoardSetup, "Net Classes");
        s.press_netclass_color(0, false);
    }),
    ("board-setup-severities", |s| setup_page(s, Action::BoardSetup, "Violation Severity")),
    ("board-setup-error", crate::setup::scene_error),
    ("board-setup-removed-layer-items", crate::setup::scene_removed_layer_items),
    ("board-setup-import", crate::setup::scene_import),
    ("schematic-setup-import", |s| {
        setup_page(s, Action::SchematicSetup, "Formatting");
        crate::setup::scene_import_sheet(s);
    }),
    ("schematic-setup", |s| s.run(Action::SchematicSetup)),
    ("schematic-setup-netclasses", |s| setup_page(s, Action::SchematicSetup, "Net Classes")),
    ("schematic-setup-textvars", |s| setup_page(s, Action::SchematicSetup, "Text Variables")),
    ("schematic-setup-embedded", |s| {
        let file = s.engine.as_ref().and_then(|engine| engine.project.as_ref()).map(|project| project.dir().join("pic_programmer.kicad_pro"));
        if let Some(file) = file {
            s.engine_apply(Call { command: "sch.add_embedded_file".into(), args: serde_json::json!({ "file": file.to_string_lossy() }) }).expect("scene schematic-setup-embedded: sch.add_embedded_file");
        }
        setup_page(s, Action::SchematicSetup, "Embedded Files")
    }),
    ("board-setup-maskpaste", |s| setup_page(s, Action::BoardSetup, "Solder Mask/Paste")),
    ("board-setup-teardrops", |s| setup_page(s, Action::BoardSetup, "Teardrops")),
    ("board-setup-teardrops-error", crate::setup::scene_teardrops_error),
    ("board-setup-tuning", |s| setup_page(s, Action::BoardSetup, "Length-tuning Patterns")),
    ("board-setup-formatting", |s| setup_page(s, Action::BoardSetup, "Formatting")),
    ("board-setup-classes", crate::setup::scene_component_classes),
    ("board-setup-layers", |s| setup_page(s, Action::BoardSetup, "Board Editor Layers")),
    ("board-setup-rules", |s| setup_page(s, Action::BoardSetup, "Custom Rules")),
    ("board-setup-rules-complete", crate::setup::scene_rules_complete),
    ("board-setup-defaults", |s| setup_page(s, Action::BoardSetup, "Defaults")),
    ("board-setup-stackup", |s| setup_page(s, Action::BoardSetup, "Physical Stackup")),
    ("board-setup-stackup-color", |s| {
        setup_page(s, Action::BoardSetup, "Physical Stackup");
        s.press_stackup_user_color(4, 0, "#336699D4", "#808080D4");
    }),
    ("board-setup-finish", |s| setup_page(s, Action::BoardSetup, "Board Finish")),
    ("board-setup-hatch", |s| setup_page(s, Action::BoardSetup, "Zone Hatch Offsets")),
    ("board-setup-profiles", |s| setup_page(s, Action::BoardSetup, "Tuning Profiles")),
    ("board-setup-tuning-profile", crate::setup::scene_tuning_profiles),
    ("schematic-setup-formatting", |s| setup_page(s, Action::SchematicSetup, "Formatting")),
    ("schematic-setup-annotation", |s| setup_page(s, Action::SchematicSetup, "Annotation")),
    ("schematic-setup-fieldnames", |s| {
        setup_page(s, Action::SchematicSetup, "Field Name Templates");
        crate::setup::scene_field_names(s);
    }),
    ("schematic-setup-pinmap", |s| setup_page(s, Action::SchematicSetup, "Pin Conflicts Map")),
    ("schematic-setup-bom", |s| {
        setup_page(s, Action::SchematicSetup, "BOM Presets");
        crate::setup::scene_bom_presets(s);
    }),
    ("schematic-setup-buses", |s| {
        setup_page(s, Action::SchematicSetup, "Bus Alias Definitions");
        crate::setup::scene_buses(s);
    }),
    ("schematic-setup-fieldnames-space", |s| {
        setup_page(s, Action::SchematicSetup, "Field Name Templates");
        crate::setup::scene_field_names_space(s);
    }),
    ("appearance-dark", |s| stage::dark(s, |s| s.ui.view = View::Board)),
    ("appearance-dark-sheet", |s| stage::dark(s, |s| s.set_view(View::Schematic))),
    ("appearance-dark-dialog", |s| stage::dark(s, crate::board_statistics::scenes::open)),
    ("appearance-dark-3d", |s| stage::dark(s, |s| { s.run(Action::View3d); })),
    ("welcome-dark", |s| stage::dark(s, crate::project_manager::welcome::scene)),
    ("welcome", crate::project_manager::welcome::scene),
    ("welcome-first-run", crate::project_manager::welcome::scene_first_run),
    ("welcome-first-run-bare", crate::project_manager::welcome::scene_bare),
    ("manager", |s| crate::project_manager::scene(s, "manager")),
    ("manager-jobset-unsaved", |s| crate::project_manager::scene(s, "jobset-unsaved")),
    ("manager-files", |s| crate::project_manager::scene(s, "files")),
    ("manager-tree-menu", |s| crate::project_manager::scene(s, "tree-menu")),
    ("manager-tree-rename", |s| crate::project_manager::scene(s, "tree-rename")),
    ("manager-tree-folder", |s| crate::project_manager::scene(s, "tree-folder")),
    ("manager-tree-select", |s| crate::project_manager::scene(s, "tree-select")),
    ("manager-jobset", |s| crate::project_manager::scene(s, "jobset")),
    ("manager-jobset-plot", |s| crate::project_manager::scene(s, "jobset-plot")),
    ("manager-jobset-drill", |s| crate::project_manager::scene(s, "jobset-drill")),
    ("manager-jobset-pos", |s| crate::project_manager::scene(s, "jobset-pos")),
    ("manager-jobset-log", |s| crate::project_manager::scene(s, "jobset-log")),
    ("manager-tree-jobs", |s| crate::project_manager::scene(s, "tree-jobs")),
    ("manager-tree-editor", |s| crate::project_manager::scene(s, "tree-editor")),
    ("manager-locked", |s| crate::project_manager::scene(s, "locked")),
    ("manager-overwrite", |s| crate::project_manager::scene(s, "overwrite")),
    ("manager-error", |s| crate::project_manager::scene(s, "error")),
    ("manager-template", |s| crate::project_manager::scene(s, "template")),
    ("manager-template-recent", |s| crate::project_manager::scene(s, "template-recent")),
    ("manager-template-search", |s| crate::project_manager::scene(s, "template-search")),
    ("manager-new-fab", |s| crate::project_manager::scene(s, "new-fab")),
    ("manager-new-fab-user", |s| crate::project_manager::scene(s, "new-fab-user")),
    ("manager-calculator", |s| crate::project_manager::scene(s, "calculator")),
    ("manager-vcs-menu", |s| crate::project_manager::scene(s, "vcs-menu")),
    ("manager-clone", |s| crate::project_manager::scene(s, "clone")),
    ("manager-clone-ssh", |s| crate::project_manager::scene(s, "clone-ssh")),
    ("manager-clone-local", |s| crate::project_manager::scene(s, "clone-local")),
    ("manager-clone-error", |s| crate::project_manager::scene(s, "clone-error")),
    ("checks-sheet", |s| checks::scene(s, "sheet")),
    ("gerber-empty", stage::gerber_empty),
    ("collect-3d-models", |s| s.run(Action::CollectModels)),
    ("sheet-markers", |s| {
        s.set_view(View::Schematic);
        checks::seed_erc_error(s, "sheet-markers");
        s.run(Action::RunErc);
        checks::erc_scene_finish(s, true, true, "sheet-markers");
    }),
    ("sheet-markers-errors", |s| {
        s.set_view(View::Schematic);
        s.run(Action::SchShowErcWarnings);
        checks::seed_erc_error(s, "sheet-markers-errors");
        s.run(Action::RunErc);
        checks::erc_scene_finish(s, false, true, "sheet-markers-errors");
    }),
    ("sheet-sim-marked", |s| sheets::sim_exclusion_scene(s, true)),
    ("sheet-sim-unmarked", |s| sheets::sim_exclusion_scene(s, false)),
    ("sheet-hidden", |s| {
        s.set_view(View::Schematic);
        s.run(Action::SchShowHiddenPins);
        s.run(Action::SchShowHiddenFields);
    }),
    ("sheet-net-probe", |s| {
        let net = s.doc.nets.iter().filter(|n| n.code > 0).max_by_key(|n| n.pads).map(|n| n.code);
        if let Some(code) = net {
            s.travel_to_net(code);
        }
        s.set_view(View::Schematic);
    }),
    ("sheet-plain", |s| s.set_view(View::Schematic)),
    ("sheet-chooser", |s| chooser::scene(s, "lm358", false)),
    ("sheet-chooser-blocks", chooser::blocks_scene),
    ("sheet-design-blocks", design_blocks::scene),
    ("sheet-design-blocks-recent", design_blocks::recent_scene),
    ("board-design-blocks", design_blocks::board_scene),
    ("design-block-properties", design_blocks::properties_scene),
    ("board-design-block-ghost", design_blocks::board_ghost_scene),
    ("sheet-chooser-many", |s| chooser::scene(s, "stm32f407vg", false)),
    ("sheet-chooser-empty", |s| chooser::scene(s, "", false)),
    ("sheet-chooser-tree", |s| chooser::tree_scene(s, "Device")),
    ("sheet-chooser-units", chooser::units_scene),
    ("sheet-chooser-footprint", |s| chooser::scene(s, "NE555P", false)),
    ("sheet-chooser-none", |s| chooser::scene(s, "zzzzqq", false)),
    ("sheet-chooser-power", |s| chooser::scene(s, "power gnd", true)),
    ("sheet-tool-symbol", |s| chooser::place_scene(s, "Device:R", (1_905_000, 1_397_000))),
    ("sheet-tool-rectangle", |s| sheet_tool(s, tools::SheetDrawKind::Rectangle, &[(1_270_000, 1_016_000)], (1_905_000, 1_397_000), false)),
    ("sheet-tool-circle", |s| sheet_tool(s, tools::SheetDrawKind::Circle, &[(1_270_000, 1_016_000)], (1_524_000, 1_270_000), false)),
    ("sheet-tool-arc", |s| sheet_tool(s, tools::SheetDrawKind::Arc, &[(1_270_000, 1_016_000), (1_524_000, 889_000)], (1_778_000, 1_016_000), false)),
    ("sheet-tool-bezier", |s| sheet_tool(s, tools::SheetDrawKind::Bezier, &[(1_270_000, 1_016_000), (1_524_000, 635_000), (1_778_000, 1_397_000)], (2_032_000, 1_016_000), false)),
    ("sheet-tool-rule-area", |s| sheet_tool(s, tools::SheetDrawKind::RuleArea, &[(1_270_000, 1_016_000), (1_905_000, 1_016_000), (1_905_000, 1_397_000)], (1_270_000, 1_397_000), false)),
    ("sheet-tool-table", |s| sheet_tool(s, tools::SheetDrawKind::Table, &[(1_270_000, 1_016_000)], (1_905_000, 1_397_000), false)),
    ("sheet-tool-text-box", |s| sheet_tool(s, tools::SheetDrawKind::TextBox, &[(1_270_000, 1_016_000)], (1_905_000, 1_397_000), false)),
    ("sheet-tool-sheet", |s| sheet_tool(s, tools::SheetDrawKind::Sheet, &[(1_270_000, 1_016_000)], (1_905_000, 1_397_000), false)),
    ("sheet-form", |s| tools::sheet_form_scene(s, false)),
    ("label-staged", tools::label_staged_scene),
    ("image-staged", tools::image_staged_scene),
    ("sheet-from-file-corner", tools::sheet_from_file_scene),
    ("sheet-import-staged", tools::sheet_import_staged_scene),
    ("symbol-text-follows", tools::symbol_text_follows_scene),
    ("sheet-form-browse", |s| tools::sheet_form_scene(s, true)),
    ("sheet-tool-bus-entry", |s| sheet_tool(s, tools::SheetDrawKind::BusEntry, &[], (1_905_000, 1_397_000), false)),
    ("sheet-tool-wire-start", |s| sheet_tool(s, tools::SheetDrawKind::Wire, &[], (1_905_000, 1_397_000), false)),
    ("sheet-tool-wire", stage::sheet_tool_wire),
    ("sheet-wire-near-miss", tools::near_miss_scene),
    ("sheet-tool-wire-bent", |s| sheet_tool(s, tools::SheetDrawKind::Wire, &[(1_270_000, 1_016_000), (1_905_000, 1_397_000)], (2_286_000, 1_905_000), false)),
    ("sheet-tool-wire-45", stage::sheet_tool_wire_45),
    ("sheet-tool-wire-free", stage::sheet_tool_wire_free),
    ("sheet-tool-bus", |s| sheet_tool(s, tools::SheetDrawKind::Bus, &[(1_270_000, 1_016_000)], (1_905_000, 1_397_000), false)),
    ("sheet-tool-junction", |s| sheet_tool(s, tools::SheetDrawKind::Junction, &[], (1_905_000, 1_397_000), true)),
    ("sheet-tool-no-connect", |s| sheet_tool(s, tools::SheetDrawKind::NoConnect, &[], (1_905_000, 1_397_000), true)),
    ("sheet-tool-label", |s| sheet_tool(s, tools::SheetDrawKind::Label, &[], (1_905_000, 1_397_000), false)),
    ("class-label-form", tools::class_label_form_scene),
    ("sheet-unfold-menu", |s| tools::unfold_scene(s, false, "D[0..7]")),
    ("sheet-unfold-group", |s| tools::unfold_scene(s, false, "USB{DP[0..1] DM CLK}")),
    ("sheet-tool-unfold", |s| tools::unfold_scene(s, true, "D[0..7]")),
    ("sheet-tool-next-unit", tools::next_unit_scene),
    ("sheet-tool-drag", tools::drag_scene),
    ("sheet-tool-drag-collision", tools::drag_collision_scene),
    ("sheet-tool-drop", tools::drop_scene),
    ("sheet-pin-form", |s| tools::sheet_pin_scene(s, true, "")),
    ("sheet-sync", sheet_sync::scene),
    ("sheet-sync-placing", tools::sheet_pin_template_scene),
    ("sheet-pin-selected", |s| {
        sheets::scene_inside(s, false);
        s.probe_to(V2::ZERO, V2::new(600_000, 600_000), false);
    }),
    ("sheet-pin-font-list", |s| {
        sheets::scene_inside(s, false);
        s.begin_edit("Font", &mut rune::Tx::default());
        s.probe_to(V2::ZERO, V2::new(600_000, 600_000), false);
    }),
    ("table-cell-selected", |s| {
        sheets::scene_inside(s, true);
        s.probe_to(V2::new(350_000, 650_000), V2::new(1_250_000, 1_350_000), false);
    }),
    ("sch-table-properties-syntax-help", |s| stage::sch_table_properties(s, true)),
    ("sch-table-properties", |s| stage::sch_table_properties(s, false)),
    ("table-cell-selected-notes", |s| sheets::scene_inside(s, true)),
    ("sheet-pin-form-none", |s| tools::sheet_pin_scene(s, false, "")),
    ("sheet-pin-form-new", |s| tools::sheet_pin_scene(s, true, "CLK")),
    ("sheet-net-navigator", |s| net_navigator::scene(s, false)),
    ("sheet-net-highlight", |s| sch_highlight::scene(s, false)),
    ("sheet-net-highlight-thick", |s| {
        s.ui.eeschema.selection_highlight_thickness = 12;
        sch_highlight::scene(s, false);
    }),
    ("sheet-net-highlight-members", |s| sch_highlight::scene(s, true)),
    ("sheet-net-navigator-find", |s| net_navigator::scene(s, true)),
    ("sheet-group-selected", |s| groups::scene(s, false, false)),
    ("sheet-group-entered", |s| groups::scene(s, false, true)),
    ("sheet-group-inner", |s| groups::scene(s, true, false)),
    ("sheet-directive", |s| sheets::directive_scene(s, false)),
    ("sheet-directive-hidden", |s| sheets::directive_scene(s, true)),
    ("sheet-alt-icons", |s| sheets::alt_pins_scene(s, true)),
    ("sheet-alt-icons-off", |s| sheets::alt_pins_scene(s, false)),
    ("sheet-exclusions", |s| {
        s.set_view(View::Schematic);
        s.run(Action::SchShowErcExclusions);
        s.run(Action::RunErc);
        checks::erc_scene_finish(s, false, false, "sheet-exclusions");
    }),
    ("sheet-errors-hidden", |s| {
        s.set_view(View::Schematic);
        s.run(Action::SchShowErcErrors);
        checks::seed_erc_error(s, "sheet-errors-hidden");
        s.run(Action::RunErc);
        checks::erc_scene_finish(s, true, true, "sheet-errors-hidden");
    }),
    ("sheet-view-palette", |s| {
        s.set_view(View::Schematic);
        s.run(Action::SchShowHiddenPins);
        s.ui.palette_open = true;
        s.ui.query = TextEdit::new(">show");
    }),
    ("3d", |s| s.run(Action::View3d)),
    ("3d-front", |s| {
        s.run(Action::View3d);
        s.run(Action::V3dViewFront);
    }),
    ("3d-bottom", |s| {
        s.run(Action::View3d);
        s.run(Action::V3dViewBottom);
    }),
    ("3d-turned", |s| turned_3d(s, &[])),
    ("3d-appearance", |s| {
        s.viewer3d.presets_open = true;
        s.run(Action::View3d);
        s.viewer3d.presets_open = true;
    }),
    ("3d-filled", |s| {
        s.run(Action::View3d);
        s.run(Action::V3dClassicLook);
        s.show_synthesized_parts();
    }),
    ("3d-parts-hidden", |s| {
        s.run(Action::View3d);
        s.set_missing_model_parts(crate::shell::viewer3d::Parts { hide_synthesized: true, ..Default::default() });
    }),
    ("3d-switcher", |s| {
        s.run(Action::View3d);
        s.use_preset_3d("legacy colors");
        s.run(Action::V3dPresetSwitcher);
    }),
    ("3d-appearance-presets", |s| {
        s.run(Action::View3d);
        s.viewer3d.presets_open = true;
    }),
    ("3d-viewports", |s| {
        turned_3d(s, &[]);
        s.viewer3d.viewports_open = true;
        s.viewer3d.scene_viewports = true;
    }),
    ("3d-appearance-collapsed", |s| {
        s.run(Action::View3d);
        s.run(Action::V3dShowLayersManager);
    }),
    ("3d-grid", |s| turned_3d(s, &[Action::V3dClassicLook, Action::V3dGrid10mm])),
    ("3d-bboxes", |s| turned_3d(s, &[Action::V3dShowBboxes])),
    ("3d-cad", |s| turned_3d(s, &[Action::V3dMaterialCad])),
    ("3d-diffuse", |s| turned_3d(s, &[Action::V3dClassicLook, Action::V3dMaterialDiffuse])),
    ("3d-no-tht", |s| turned_3d(s, &[Action::V3dShowTht])),
    ("3d-no-navigator", |s| turned_3d(s, &[Action::V3dShowNavigator])),
    ("3d-menu", |s| {
        s.run(Action::View3d);
        s.run(Action::V3dGrid5mm);
        s.ui.palette_open = true;
        s.ui.query = TextEdit::new("/grid");
    }),
    ("3d-raytraced", |s| turned_3d(s, &[Action::V3dToggleRaytracing])),
    ("3d-classic", |s| turned_3d(s, &[Action::V3dClassicLook])),
    ("3d-dark-lab", |s| turned_3d(s, &[Action::V3dLightingDarkLab])),
    ("3d-warm-desk", |s| turned_3d(s, &[Action::V3dLightingWarmDesk])),
    ("3d-capture", |s| turned_3d(s, &[Action::V3dCaptureStill])),
    ("3d-capture-progress", |s| {
        turned_3d(s, &[]);
        s.capture_scene(viewer3d::studio::Shot::Turntable, 37, false);
    }),
    ("3d-capture-still", |s| {
        turned_3d(s, &[]);
        s.capture_scene(viewer3d::studio::Shot::Still, 0, false);
    }),
    ("3d-capture-cancelling", |s| {
        turned_3d(s, &[]);
        s.capture_scene(viewer3d::studio::Shot::Turntable, 71, true);
    }),
    ("3d-export", |s| turned_3d(s, &[Action::V3dExportImage])),
    ("3d-export-dialog", |s| {
        s.run(Action::View3d);
        s.viewer3d.camera.window_size = [1200, 700];
        s.open_export_dialog();
    }),
    ("3d-aa-off", |s| {
        s.viewer3d.scene_options(|cfg| cfg.render_opengl_aa_mode = 0, false);
        close_up_3d(s);
    }),
    ("3d-aa-on", |s| {
        s.viewer3d.scene_options(|cfg| cfg.render_opengl_aa_mode = 2, false);
        close_up_3d(s);
    }),
    ("3d-aa-2x", |s| {
        s.viewer3d.scene_options(|cfg| cfg.render_opengl_aa_mode = 1, false);
        close_up_3d(s);
    }),
    ("3d-aa-8x", |s| {
        s.viewer3d.scene_options(|cfg| cfg.render_opengl_aa_mode = 3, false);
        close_up_3d(s);
    }),
    ("3d-while-moving", |s| {
        s.viewer3d.scene_options(
            |cfg| {
                cfg.render_opengl_aa_disable_on_move = true;
                cfg.render_opengl_thickness_disable_on_move = true;
                cfg.render_opengl_holes_disable_on_move = true;
                cfg.render_opengl_vias_disable_on_move = true;
            },
            true,
        );
        close_up_3d(s);
    }),
    ("3d-hover-model", |s| {
        turned_3d(s, &[]);
        s.viewer3d.scene_aim = Some((false, "C1"));
    }),
    ("3d-selected-model", |s| {
        turned_3d(s, &[]);
        s.viewer3d.scene_aim = Some((true, "C2"));
    }),
    ("3d-raytraced-top", |s| {
        s.run(Action::View3d);
        s.run(Action::V3dToggleRaytracing);
    }),
    ("3d-context-menu", |s| {
        s.run(Action::View3d);
        palette::menu::open(s, [720.0, 300.0]);
        if let Some(menu) = s.palette.menu.as_mut() {
            menu.open = Some(10);
        }
    }),
    ("3d-ortho", |s| {
        s.run(Action::View3d);
        s.run(Action::V3dToggleOrtho);
        s.run(Action::V3dViewFront);
    }),
    ("3d-zoomed", |s| {
        s.run(Action::View3d);
        s.run(Action::ZoomIn);
        s.run(Action::ZoomIn);
        s.run(Action::V3dMoveLeft);
    }),
    ("3d-palette", |s| {
        s.run(Action::View3d);
        s.ui.palette_open = true;
        s.ui.query = TextEdit::new(">view");
    }),
    ("gerber-ghost", |s| s.run(Action::GerbNegative)),
    ("gerber-grid-cursor", |s| {
        s.ui.pointer = Some([640.0, 360.0]);
        s.run(Action::CursorFullCrosshairs);
    }),
    ("gerber-select", gerbview::select_middle_item),
    ("gerber-highlight", gerbview::highlight_middle_net),
    ("gerber-context-menu", gerbview::context_menu_scene),
    ("gerber-high-contrast", |s| s.run(Action::HighContrastCycle)),
    ("gerber-zoom-menu", |s| {
        gerbview::context_menu_scene(s);
        if let Some(menu) = s.palette.menu.as_mut() {
            menu.open = Some(2);
        }
    }),
    ("gerber-menu", |s| {
        s.ui.palette_open = true;
        s.ui.query = TextEdit::new("/");
    }),
    ("gerber-dcode", gerbview::highlight_middle_dcode),
    ("gerber-highlight-component", gerbview::highlight_middle_component),
    ("gerber-highlight-attribute", gerbview::highlight_middle_attribute),
    ("gerber-highlight-cleared", |s| {
        gerbview::highlight_middle_net(s);
        s.run(Action::GerbHighlightClear);
    }),
    ("gerber-reload", |s| s.run(Action::GerbReload)),
    ("gerber-hidden", gerbview::hide_every_other),
    ("gerber-active", |s| {
        s.run(Action::GerbLayerPrev);
        s.run(Action::GerbLayerPrev);
    }),
    ("gerber-front", |s| s.show_gerber_side(gerbview::Side::Front)),
    ("gerber-back", |s| s.show_gerber_side(gerbview::Side::Back)),
    ("gerber-other", |s| s.gerbview.other_open = true),
    ("gerber-options", |s| s.gerbview.options_open = true),
    ("gerber-alone", |s| {
        s.show_gerber_side(gerbview::Side::Front);
        let copper = s.gerbview.roles().iter().find(|(_, role)| role.name == "F.Cu").map(|(slot, _)| *slot);
        if let Some(file) = copper.and_then(|slot| s.gerbview.slots[slot]) {
            s.activate_gerber_slot(copper.unwrap_or_default());
            s.show_only_gerber_file(file);
        }
    }),
    ("gerber-moved", stage::gerber_moved),
    ("gerber-collapsed", |s| s.ui.layers_open = false),
    ("gerber-measure", gerbview::measure_across),
    ("gerber-export", |s| s.run(Action::GerbExportToPcbnew)),
    ("gerber-export-stored", gerbview::export::stored_choice_scene),
    ("gerber-draw-params", gerbview::draw_params_scene),
    ("gerber-print", gerbview::print_scene),
    ("gerber-export-pick", |s| {
        s.run(Action::GerbExportToPcbnew);
        gerbview::pick_first_export_layer(s);
    }),
    ("gerber-dcodes", |s| {
        gerbview::select_middle_item(s);
        s.run(Action::GerbShowDCodes);
    }),
    ("gerber-xor", |s| s.run(Action::GerbXor)),
    ("board-sketch-all", |s| {
        s.set_view(View::Board);
        for action in [Action::SketchPads, Action::SketchVias, Action::SketchTracks, Action::SketchGraphics, Action::SketchText, Action::ZoneFilled] {
            s.run(action);
        }
    }),
    ("board-sketch-none", |s| s.set_view(View::Board)),
    ("board-new", |s| s.set_view(View::Board)),
    ("sheet-new", |s| s.set_view(View::Schematic)),
    ("symbol-new", |s| s.show_symbol_editor()),
    ("footprint-new", |s| s.show_footprint_editor()),
    ("board-dense", |s| s.set_view(View::Board)),
    ("project-long-name", |s| s.set_view(View::Board)),
    ("board-zone-fractured", |s| {
        s.set_view(View::Board);
        s.run(Action::ZoneFractured);
    }),
    ("board-zone-triangulated", |s| {
        s.set_view(View::Board);
        s.run(Action::ZoneTriangulated);
    }),
    ("gerber-sketch-lines", |s| s.run(Action::GerbSketchLines)),
    ("gerber-sketch-flashed", |s| s.run(Action::GerbSketchFlashed)),
    ("gerber-sketch-polygons", |s| s.run(Action::GerbSketchPolygons)),
    ("gerber-sketch-all", |s| {
        s.run(Action::GerbSketchLines);
        s.run(Action::GerbSketchFlashed);
        s.run(Action::GerbSketchPolygons);
    }),
    ("gerber-dcode-text", |s| s.run(Action::GerbDcodeDisplay)),
    ("gerber-flip", |s| s.run(Action::GerbFlipView)),
    ("gerber-flip-dcode-text", |s| {
        s.run(Action::GerbFlipView);
        s.run(Action::GerbDcodeDisplay);
    }),
    ("gerber-cleared", |s| s.run(Action::GerbClearLayer)),
    ("gerber-cleared-undo", |s| {
        s.run(Action::GerbClearLayer);
        s.run(Action::Undo);
    }),
    ("gerber-cleared-all", |s| s.run(Action::GerbClearAll)),
    ("gerber-cleared-all-undo", |s| {
        s.run(Action::GerbClearAll);
        s.run(Action::Undo);
    }),
    ("gerber-show-source", |s| s.run(Action::GerbShowSource)),
    ("gerber-view-palette", |s| {
        s.run(Action::GerbSketchFlashed);
        s.run(Action::GerbDcodeDisplay);
        s.run(Action::Palette);
        s.ui.query = TextEdit::new(">sketch");
    }),
    ("gerber-page-limits", stage::gerber_page_limits),
    ("gerber-page-sheet", stage::gerber_page_sheet),
    ("gerber-page-both", stage::gerber_page_both),
    ("gerber-page-zoom", |s| {
        s.run(Action::GerbBorderTitleBlock);
        s.run(Action::GerbZoomPage);
    }),
    ("gerber-page-a4", |s| {
        s.run(Action::GerbBorderTitleBlock);
        s.run(Action::GerbPageLimits);
        s.run(Action::GerbPageA4);
        s.run(Action::GerbZoomPage);
    }),
    ("gerber-page-a3", |s| {
        s.run(Action::GerbBorderTitleBlock);
        s.run(Action::GerbPageA3);
        s.run(Action::GerbZoomPage);
    }),
    ("gerber-page-flip", |s| {
        s.run(Action::GerbBorderTitleBlock);
        s.run(Action::GerbPageLimits);
        s.run(Action::GerbPageA4);
        s.run(Action::GerbFlipView);
        s.run(Action::GerbZoomPage);
    }),
    ("gerber-page-needs-sheet", |s| {
        s.run(Action::Palette);
        s.ui.query = TextEdit::new(">zoom to page");
    }),
    ("gerber-page-kicad", |s| {
        s.run(Action::CycleLayerColors);
        s.run(Action::GerbBorderTitleBlock);
        s.run(Action::GerbPageLimits);
        s.run(Action::GerbPageA4);
        s.run(Action::GerbZoomPage);
    }),
    ("gerber-page-palette", |s| {
        s.run(Action::GerbBorderTitleBlock);
        s.run(Action::Palette);
        s.ui.query = TextEdit::new(">page");
    }),
    ("gerber-opacity", |s| s.run(Action::GerbForceOpacity)),
    ("gerber-kicad", |s| s.run(Action::CycleLayerColors)),
    ("gerber-palette", |s| {
        s.ui.palette_open = true;
        s.ui.query = TextEdit::new(">layer");
    }),
    ("preferences", crate::preferences::scenes::open),
    ("preferences-not-saved", crate::preferences::scenes::not_saved),
    ("preferences-hotkey-options", crate::preferences::scenes::hotkey_options),
    ("preferences-dimming", crate::preferences::scenes::dimming),
    ("preferences-mouse", crate::preferences::scenes::mouse),
    ("preferences-version-control", crate::preferences::scenes::version_control),
    ("preferences-version-control-own-author", crate::preferences::scenes::version_control_own_author),
    ("preferences-mouse-resets", crate::preferences::scenes::mouse_resets),
    ("preferences-spacemouse", crate::preferences::scenes::spacemouse),
    ("preferences-pcb", crate::preferences::scenes::pcb),
    ("preferences-footprint-defaults", crate::preferences::scenes::footprint_defaults),
    ("preferences-footprint-field-defaults", crate::preferences::scenes::footprint_field_defaults),
    ("preferences-hotkeys", crate::preferences::scenes::hotkeys),
    ("preferences-sheet-toolbars", crate::preferences::scenes::sheet_toolbars),
    ("preferences-footprint-layer-names", crate::preferences::scenes::footprint_layer_names),
    ("preferences-footprint-text-items", crate::preferences::scenes::footprint_text_items),
    ("preferences-toolbars", crate::preferences::scenes::toolbars),
    ("preferences-symbol-toolbars", crate::preferences::scenes::symbol_toolbars),
    ("preferences-field-names", crate::preferences::scenes::field_names),
    ("preferences-data-sources", crate::preferences::scenes::data_sources),
    ("preferences-display", crate::preferences::scenes::display),
    ("preferences-editing", crate::preferences::scenes::editing),
    ("preferences-symbol-display", crate::preferences::scenes::symbol_display),
    ("preferences-symbol-editing", crate::preferences::scenes::symbol_editing),
    ("preferences-invalid", crate::preferences::scenes::invalid),
    ("preferences-simulator", crate::preferences::scenes::simulator),
    ("preferences-packages", crate::preferences::scenes::packages),
    ("preferences-maintenance", crate::preferences::scenes::maintenance),
    ("preferences-maintenance-cleared", crate::preferences::scenes::maintenance_cleared),
    ("preferences-maintenance-confirm", crate::preferences::scenes::maintenance_confirm),
    ("preferences-search", crate::preferences::scenes::search),
    ("preferences-pcb-display", crate::preferences::scenes::pcb_display),
    ("preferences-cross-probing", crate::preferences::scenes::cross_probing),
    ("preferences-pcb-origin", crate::preferences::scenes::pcb_origin),
    ("preferences-pcb-grids", crate::preferences::scenes::pcb_grids),
    ("preferences-footprint-editing", crate::preferences::scenes::footprint_editing),
    ("preferences-footprint-origin", crate::preferences::scenes::footprint_origin),
    ("preferences-footprint-grids", crate::preferences::scenes::footprint_grids),
    ("preferences-pcb-colors", crate::preferences::scenes::pcb_colors),
    ("preferences-action-plugins", crate::preferences::scenes::action_plugins),
    ("preferences-schematic-colors", crate::preferences::scenes::schematic_colors),
    ("preferences-footprint-colors", crate::preferences::scenes::footprint_colors),
    ("preferences-gerber-colors", crate::preferences::scenes::gerber_colors),
    ("preferences-sheet-colors", crate::preferences::scenes::sheet_colors),
    ("preferences-sheet-grids", crate::preferences::scenes::sheet_grids),
    ("preferences-grid-list", crate::preferences::scenes::grid_list),
    ("preferences-gerbview-excellon", crate::preferences::scenes::gerbview_excellon),
    ("preferences-gerbview-display", crate::preferences::scenes::gerbview_display),
    ("preferences-footprint-display", crate::preferences::scenes::footprint_display),
    ("preferences-drawing-sheet-display", crate::preferences::scenes::drawing_sheet_display),
    ("preferences-plugins", crate::preferences::scenes::plugins),
    ("preferences-3d-general", crate::preferences::scenes::viewer3d_general),
    ("preferences-3d-opengl", crate::preferences::scenes::viewer3d_opengl),
    ("preferences-3d-raytracing", crate::preferences::scenes::viewer3d_raytracing),
    ("preferences-3d-lights", crate::preferences::scenes::viewer3d_lights),
    ("preferences-3d-swatch", crate::preferences::scenes::viewer3d_swatch),
    ("symbol-libraries", crate::library_tables::scenes::symbols),
    ("symbol-libraries-project", crate::library_tables::scenes::project),
    ("design-block-libraries", crate::library_tables::scenes::design_blocks),
    ("symbol-libraries-error", crate::library_tables::scenes::error),
    ("symbol-libraries-bad-row", crate::library_tables::scenes::bad_row),
    ("symbol-libraries-migrate", crate::library_tables::scenes::migrate),
    ("symbol-library-options", crate::library_tables::scenes::symbol_options),
    ("footprint-library-options", crate::library_tables::scenes::options),
    ("symbol-libraries-nested", crate::library_tables::scenes::nested),
    ("symbol-libraries-filter", crate::library_tables::scenes::filter),
    ("footprint-libraries", crate::library_tables::scenes::footprints),
    ("configure-paths", crate::configure_paths::scenes::open),
    ("configure-paths-striped", crate::configure_paths::scenes::striped),
    ("edit-advanced-config", crate::advanced_config_dialog::scenes::open),
    ("edit-advanced-config-filtered", crate::advanced_config_dialog::scenes::changed),
    ("bom-dialog", crate::bom_dialog::scenes::open),
    ("bom-dialog-run", crate::bom_dialog::scenes::run),
    ("bom-dialog-missing", crate::bom_dialog::scenes::missing),
    ("bom-dialog-help", crate::bom_dialog::scenes::help),
    ("bom-dialog-duplicate-sheets", crate::bom_dialog::scenes::duplicate_sheets),
    ("bom-dialog-unannotated", crate::bom_dialog::scenes::unannotated),
    ("sim-model-editor-button", crate::sim_model_dialog::scenes::selected),
    ("sim-model-editor", crate::sim_model_dialog::scenes::open),
    ("sim-model-editor-bjt", crate::sim_model_dialog::scenes::transistor),
    ("sim-model-editor-library", crate::sim_model_dialog::scenes::library),
    ("sim-model-editor-ibis", crate::sim_model_dialog::scenes::ibis),
    ("sim-model-editor-embedded", crate::sim_model_dialog::scenes::embedded),
    ("configure-paths-error", crate::configure_paths::scenes::error),
    ("syntax-help-bus", crate::syntax_help::scenes::bus),
    ("board-statistics", crate::board_statistics::scenes::open),
    ("embedded-files", crate::embedded_files::scenes::open),
    ("embedded-files-error", crate::embedded_files::scenes::error),
    ("database-settings", crate::database_settings::scenes::open),
    ("database-settings-unreachable", stage::database_settings_unreachable),
    ("footprint-embedded-files", crate::embedded_files::scenes::footprint),
    ("board-statistics-options", crate::board_statistics::scenes::options),
    ("multiboard-empty", crate::multiboard::scenes::empty),
    ("multiboard-system", crate::multiboard::scenes::system),
    ("multiboard-connection", crate::multiboard::scenes::connection),
    ("multiboard-checks", crate::multiboard::scenes::checks),
    ("multiboard-connect", crate::multiboard::scenes::connect),
    ("multiboard-changes", crate::multiboard::scenes::changes),
    ("multiboard-assembly", crate::multiboard::scenes::assembly),
    ("multiboard-mate", crate::multiboard::scenes::mate),
    ("image-converter", crate::image_converter::scenes::open),
    ("image-converter-loaded", crate::image_converter::scenes::loaded),
    ("image-converter-footprint", crate::image_converter::scenes::footprint),
    ("image-converter-greyscale", crate::image_converter::scenes::greyscale),
    ("pcm", crate::pcm_dialog::scenes::open),
    ("pcm-details", crate::pcm_dialog::scenes::details),
    ("pcm-pending", crate::pcm_dialog::scenes::pending),
    ("pcm-progress", crate::pcm_dialog::scenes::progress),
    ("pcm-progress-failed", crate::pcm_dialog::scenes::progress_failed),
    ("pcm-progress-download", crate::pcm_dialog::scenes::progress_download), ("pcm-setup", crate::pcm_dialog::scenes::setup), ("pcm-trust", crate::pcm_dialog::scenes::trust),
    ("pcm-repositories", stage::pcm_repositories),
    ("destination-folder", crate::destination_dialog::scenes::folder),
    ("destination-archive", crate::destination_dialog::scenes::archive),
    ("destination-relative", crate::destination_dialog::scenes::relative),
    ("job-copy-files", crate::job_settings::scenes::copy),
    ("job-execute", crate::job_settings::scenes::execute),
    ("job-execute-complete", crate::job_settings::scenes::execute_completing),
    ("check-job-drc", crate::check_job::scenes::drc),
    ("check-job-erc", crate::check_job::scenes::erc),
    ("check-job-stats", crate::check_job::scenes::stats),
    ("check-job-nothing", crate::check_job::scenes::nothing),
    ("render-job", crate::render_job::scenes::open),
    ("render-job-invalid", crate::render_job::scenes::invalid),
    ("remote-panel", crate::remote_panel::scenes::empty),
    ("remote-panel-providers", crate::remote_panel::scenes::providers),
    ("remote-panel-showing", crate::remote_panel::scenes::showing),
    ("remote-panel-preparing", crate::remote_panel::scenes::preparing),
    ("remote-panel-failed", crate::remote_panel::scenes::failed),
    ("first-run-intro", crate::first_run::scenes::intro),
    ("first-run-1", crate::first_run::scenes::kicad),
    ("first-run-1-choose-parts", crate::first_run::scenes::choose_parts),
    ("first-run-1-two-versions", crate::first_run::scenes::two_versions),
    ("first-run-1-old-format", crate::first_run::scenes::old_format),
    ("first-run-2", crate::first_run::scenes::ai), ("first-run-2-editor-only", crate::first_run::scenes::editor_only), ("first-run-talk-new", crate::first_run::scenes::talk_new), ("first-run-talk", crate::first_run::scenes::talk), ("first-run-talk-expert", crate::first_run::scenes::talk_expert),
    ("first-run-2-no-ai", crate::first_run::scenes::no_ai),
    ("first-run-3", crate::first_run::scenes::board_list),
    ("first-run-3-second-board", crate::first_run::scenes::second_board),
    ("first-run-failed-part", crate::first_run::scenes::failed_part),
    ("first-run-2-no-agent-found", crate::first_run::scenes::no_agent_found),
    ("first-run-2-replaces-entry", crate::first_run::scenes::replaces_entry),
    ("first-run-3-no-board", crate::first_run::scenes::no_board),
    ("first-run-opened", crate::first_run::scenes::opened),
    ("first-run-opened-receipt", crate::first_run::scenes::opened_receipt),
    ("first-run-checks-receipt", crate::first_run::scenes::checks_receipt),
    ("open-slow", |s| super::stage::slow_scene(s, 3.0)),
    ("open-slower", |s| super::stage::slow_scene(s, 12.0)),
    ("open-old-format-notice", crate::receipt::old_format_scene),
    ("first-run-opened-no-ai", crate::first_run::scenes::opened_no_ai),
    ("first-run-none", crate::first_run::scenes::none),
    ("first-run-none-installed", crate::first_run::scenes::none_installed),
    ("first-run-unreadable", crate::first_run::scenes::unreadable),
    ("first-run-too-new", crate::first_run::scenes::too_new),
    ("first-run-again", crate::first_run::scenes::again),
    ("first-run-report", crate::first_run::scenes::report),
    ("support-prompt", crate::support::scene), ("crash-notice", crate::crash::scene), ("viewer3d-stopped", crate::crash::scene_3d), ("workspace-tabs-many", workspace::scenes::many_tabs), ("workspace-tabs-start", workspace::scenes::tabs_start),
    ("remote-symbols", crate::remote_symbols::scenes::open),
    ("remote-symbols-empty", crate::remote_symbols::scenes::empty),
    ("remote-symbols-invalid", crate::remote_symbols::scenes::invalid),
    ("remote-symbols-failed", crate::remote_symbols::scenes::failed),
    ("remote-symbols-signing-in", crate::remote_symbols::scenes::signing_in),
    ("footprint-viewer", crate::footprint_viewer::scenes::open),
    ("footprint-viewer-filtered", crate::footprint_viewer::scenes::filtered),
    ("footprint-viewer-3d", crate::footprint_viewer::scenes::three_d),
    ("component-library", crate::components::open), ("symbol-viewer", crate::symbol_viewer::scenes::open),
    ("symbol-viewer-filtered", crate::symbol_viewer::scenes::filtered),
    ("symbol-viewer-units", crate::symbol_viewer::scenes::units),
    ("footprint-assignment", crate::footprint_assignment::scenes::open),
    ("footprint-assignment-loading", crate::footprint_assignment::scenes::loading),
    ("footprint-assignment-equ", crate::footprint_assignment::scenes::equ),
    ("footprint-assignment-filtered", crate::footprint_assignment::scenes::filtered),
    ("footprint-assignment-assigned", crate::footprint_assignment::scenes::assigned),
    ("footprint-assignment-3d", crate::footprint_assignment::scenes::three_d),
    ("footprint-assignment-pins", crate::footprint_assignment::scenes::pin_functions),
    ("simulator", crate::simulator::scenes::open),
    ("simulator-run", crate::simulator::scenes::run),
    ("simulator-dock", crate::simulator::scenes::dock), ("simulator-guide-dock", crate::simulator::scenes::guide_dock),
    ("simulator-op", crate::simulator::scenes::op),
    ("simulator-op-zoom", crate::simulator::scenes::op_zoom),
    ("simulator-op-pins", crate::simulator::scenes::op_pins),
    ("simulator-tabs", crate::simulator::scenes::tabs),
    ("simulator-cursors", crate::simulator::scenes::cursors),
    ("simulator-probe", crate::simulator::scenes::probe),
    ("simulator-tune", crate::simulator::scenes::tune),
    ("simulator-tune-multi", crate::simulator::scenes::tune_multi),
    ("simulator-tune-wide", crate::simulator::scenes::tune_wide),
    ("simulator-tran", crate::simulator::scenes::tran),
    ("simulator-power", crate::simulator::scenes::power),
    ("simulator-ac", crate::simulator::scenes::ac),
    ("simulator-failed", crate::simulator::scenes::failed), ("simulator-failed-model", crate::simulator::scenes::failed_model), ("simulator-failed-ground", crate::simulator::scenes::failed_ground), ("simulator-split", crate::simulator::scenes::split),
    ("simulator-dark", crate::simulator::scenes::dark),
    ("simulator-missing", crate::simulator::scenes::missing),
    ("simulator-focus", crate::simulator::scenes::focus),
    ("simulator-measure", crate::simulator::scenes::measure),
    ("simulator-cursor-format", crate::simulator::scenes::cursor_format),
    ("simulator-analysis", crate::simulator::scenes::analysis),
    ("simulator-analysis-new", crate::simulator::scenes::analysis_new),
    ("simulator-fixed-scale", crate::simulator::scenes::fixed_scale),
    ("simulator-wheel", crate::simulator::scenes::wheel),
    ("simulator-zoom", crate::simulator::scenes::zoom),
    ("kiway-lib-edit", super::palette::scenes::symbol_library),
    ("simulator-signal-menu", crate::simulator::scenes::signal_menu),
    ("simulator-format", crate::simulator::scenes::format),
    ("simulator-user-signal", crate::simulator::scenes::user_signal),
    ("simulator-user-signal-help", crate::simulator::scenes::user_signal_help),
    ("simulator-user-signal-edit", crate::simulator::scenes::user_signal_edit),
    ("simulator-user-signal-complete", crate::simulator::scenes::user_signal_complete),
    ("symbol-fields-table", crate::fields_table::scenes::open),
    ("symbol-fields-table-grouped", crate::fields_table::scenes::grouped),
    ("symbol-fields-table-expanded", crate::fields_table::scenes::expanded), ("bom-prices", crate::fields_table::scenes::prices), ("bom-search", crate::fields_table::scenes::finding), ("bom-spanish", stage::bom_spanish), ("symbol-fields-table-inherited", crate::fields_table::scenes::inherited),
    ("symbol-fields-table-probe", crate::fields_table::scenes::probe),
    ("symbol-fields-table-variants", crate::fields_table::scenes::variants),
    ("symbol-fields-table-preset-name", crate::fields_table::scenes::preset_naming),
    ("symbol-fields-table-export", crate::fields_table::scenes::export),
    ("symbol-fields-table-export-tsv", crate::fields_table::scenes::export_tsv),
    ("symbol-fields-table-export-name", crate::fields_table::scenes::export_naming),
    ("symbol-fields-table-filter", crate::fields_table::scenes::filter),
    ("symbol-fields-table-edit", crate::fields_table::scenes::edit),
    ("symbol-fields-table-edited", crate::fields_table::scenes::edited),
    ("symbol-fields-table-field", crate::fields_table::scenes::field),
    ("symbol-fields-table-mandatory", crate::fields_table::scenes::mandatory),
    ("symbol-fields-table-none", crate::fields_table::scenes::none),
    ("plot-schematic", plot::scenes::open),
    ("plot-schematic-current", plot::scenes::current),
    ("plot-board", plot_board::scenes::open),
    ("print-board", print_board::scenes::open),
    ("print-board-scale", print_board::scenes::custom_scale), ("print-board-printers", print_board::scenes::printers),
    ("print-schematic", print_sch::scenes::open),
    ("autosave-recovery", crate::autosave::scenes::recovery),
    ("cancel-open", crate::autosave::scenes::cancel_open),
    ("autosave-recovery-none", crate::autosave::scenes::recovery_none_checked),
    ("recover-unsaved", crate::autosave::scenes::unsaved_after_crash),
    ("recover-unsaved-newer-files", crate::autosave::scenes::unsaved_over_newer_files),
    ("plot-board-pdf", plot_board::scenes::pdf),
    ("plot-board-dxf", plot_board::scenes::dxf),
    ("plot-board-none", plot_board::scenes::none),
    ("plot-board-drc", plot_board::scenes::drc),
    ("plot-board-mask", plot_board::scenes::mask),
    ("generate-bom", crate::fields_table::scenes::generate),
    ("import-non-kicad", import::scenes::open),
    ("import-non-kicad-refused", import::scenes::refused),
    ("import-non-kicad-choose", import::scenes::choose),
    ("import-non-kicad-report", import::scenes::report),
    ("import-non-kicad-done", import::scenes::done),
    ("import-non-kicad-board", import_board::scenes::open),
    ("import-non-kicad-board-ready", import_board::scenes::eagle),
    ("import-non-kicad-board-layers", import_board::scenes::layers),
    ("drill-files", fab_board::scenes::drill),
    ("drill-files-gerber", fab_board::scenes::drill_gerber),
    ("placement-files", fab_board::scenes::position),
    ("export-ipc2581", board_files::scenes::ipc2581),
    ("export-odb", board_files::scenes::odb),
    ("export-gencad", |s| {
        s.set_view(View::Board);
        s.run(Action::ExportGencad);
    }),
    ("export-netlist", netlist::scenes::open),
    ("export-netlist-spice", netlist::scenes::spice),
    ("export-netlist-plugin", netlist::scenes::plugin),
    ("export-idf", export::scenes::idf),
    ("export-vrml", export::scenes::vrml),
    ("export-3d-model", export_3d::scenes::open),
    ("export-empty", export::scenes::empty),
    ("export-failed", export::scenes::failed),
    ("confirm-is-ok", |s| confirm::scene(s, "is-ok")),
    ("confirm-error", |s| confirm::scene(s, "error")),
    ("confirm-override-lock", |s| confirm::scene(s, "override-lock")),
    ("confirm-revert", |s| confirm::scene(s, "revert")),
    ("confirm-disk-changed", |s| confirm::scene(s, "disk-changed")),
    ("confirm-unsaved", |s| confirm::scene(s, "unsaved")),
    ("confirm-select", |s| confirm::scene(s, "select")),
    ("confirm-text-entry", |s| confirm::scene(s, "text-entry")),
    ("confirm-list", |s| confirm::scene(s, "list")),
    ("confirm-reorder", |s| confirm::scene(s, "reorder")),
    ("confirm-html-message", |s| confirm::scene(s, "html-message")),
    ("confirm-do-not-show", |s| confirm::scene(s, "do-not-show")),
    ("engine-failed", |s| confirm::scene(s, "engine-failed")),
    ("rule-editor", crate::setup::rule_editor::scenes::open),
    ("rule-editor-syntax-help", crate::setup::rule_editor::scenes::syntax_help),
    ("rule-editor-net-selector", crate::setup::rule_editor::scenes::net_selector),
    ("rule-editor-group", crate::setup::rule_editor::scenes::group),
    ("rule-editor-first-rule", crate::setup::rule_editor::scenes::first_rule),
    ("rule-editor-hole-size", crate::setup::rule_editor::scenes::hole_size),
    ("rule-editor-filter", crate::setup::rule_editor::scenes::filter),
    ("rule-editor-matches", crate::setup::rule_editor::scenes::matches),
    ("rule-editor-error", crate::setup::rule_editor::scenes::error),
    ("rule-editor-delete", crate::setup::rule_editor::scenes::delete),
    ("rule-editor-unsaved", crate::setup::rule_editor::scenes::unsaved),
    ("rule-editor-new-clearance", crate::setup::rule_editor::scenes::new_clearance),
    ("rule-editor-overlay-via-style", |s| crate::setup::rule_editor::scenes::new_numeric(s, "ViaStyle")),
    ("rule-editor-overlay-text-height", |s| crate::setup::rule_editor::scenes::new_numeric(s, "MinimumTextHeightAndThickness")),
    ("rule-editor-overlay-matched-length", |s| crate::setup::rule_editor::scenes::new_numeric(s, "MatchedLengthDiffPair")),
    ("rule-editor-overlay-diff-pair", |s| crate::setup::rule_editor::scenes::new_numeric(s, "RoutingDiffPair")),
    ("rule-editor-overlay-routing-width", |s| crate::setup::rule_editor::scenes::new_numeric(s, "RoutingWidth")),
    ("rule-editor-overlay-absolute-length", |s| crate::setup::rule_editor::scenes::new_numeric(s, "AbsoluteLength")),
    ("rule-editor-overlay-permitted-layers", |s| crate::setup::rule_editor::scenes::new_numeric(s, "PermittedLayers")),
    ("rule-editor-overlay-orientation", |s| crate::setup::rule_editor::scenes::new_numeric(s, "AllowedOrientation")),
    ("rule-editor-overlay-vias-under-smd", |s| crate::setup::rule_editor::scenes::new_numeric(s, "ViasUnderSmd")),
    ("rule-editor-overlay-copper-to-edge", |s| crate::setup::rule_editor::scenes::new_numeric(s, "CopperToEdgeClearance")),
    ("rule-editor-overlay-courtyard", |s| crate::setup::rule_editor::scenes::new_numeric(s, "CourtyardClearance")),
    ("rule-editor-overlay-physical", |s| crate::setup::rule_editor::scenes::new_numeric(s, "PhysicalClearance")),
    ("rule-editor-overlay-creepage", |s| crate::setup::rule_editor::scenes::new_numeric(s, "CreepageDistance")),
    ("rule-editor-overlay-connection-width", |s| crate::setup::rule_editor::scenes::new_numeric(s, "MinimumConnectionWidth")),
    ("rule-editor-overlay-copper-to-hole", |s| crate::setup::rule_editor::scenes::new_numeric(s, "CopperToHoleClearance")),
    ("rule-editor-overlay-spoke-count", |s| crate::setup::rule_editor::scenes::new_numeric(s, "MinimumThermalReliefSpokeCount")),
    ("rule-editor-overlay-annular-width", |s| crate::setup::rule_editor::scenes::new_numeric(s, "MinimumAnnularWidth")),
    ("rule-editor-overlay-drill-size", |s| crate::setup::rule_editor::scenes::new_numeric(s, "MinimumDrillSize")),
    ("rule-editor-overlay-hole-to-hole", |s| crate::setup::rule_editor::scenes::new_numeric(s, "HoleToHoleDistance")),
    ("rule-editor-overlay-silk-to-silk", |s| crate::setup::rule_editor::scenes::new_numeric(s, "SilkToSilkClearance")),
    ("rule-editor-overlay-silk-to-mask", |s| crate::setup::rule_editor::scenes::new_numeric(s, "SilkToSoldermaskClearance")),
    ("rule-editor-overlay-mask-sliver", |s| crate::setup::rule_editor::scenes::new_numeric(s, "MinimumSoldermaskSliver")),
    ("rule-editor-overlay-mask-expansion", |s| crate::setup::rule_editor::scenes::new_numeric(s, "SoldermaskExpansion")),
    ("rule-editor-overlay-paste-expansion", |s| crate::setup::rule_editor::scenes::new_numeric(s, "SolderpasteExpansion")),
    ("rule-editor-overlay-via-count", |s| crate::setup::rule_editor::scenes::new_numeric(s, "MaximumViaCount")),
    ("rule-editor-new-custom", crate::setup::rule_editor::scenes::new_custom),
    ("rule-editor-menu", crate::setup::rule_editor::scenes::menu),
    ("files-tab", |s| dock::files::scene(s, View::Board)), ("files-tab-sheet", |s| dock::files::scene(s, View::Schematic)), ("vcs-changes", crate::vcs::scenes::changes),
    ("vcs-ready", crate::vcs::scenes::ready),
    ("vcs-clean", crate::vcs::scenes::clean),
    ("vcs-amend", crate::vcs::scenes::amend), ("vcs-pull-first", crate::vcs::scenes::pull_first), ("vcs-clash", crate::vcs::scenes::pull_clash), ("vcs-clash-joined", crate::vcs::scenes::pull_joined), ("vcs-force-push", crate::vcs::scenes::force_push),
    ("vcs-branches", crate::vcs::scenes::branches), ("vcs-branch-new", crate::vcs::scenes::branch_new),
    ("vcs-branches-chosen", crate::vcs::scenes::branches_chosen),
    ("vcs-history-selected", crate::vcs::scenes::history_selected),
    ("vcs-remote", crate::vcs::scenes::remote),
    ("vcs-remote-https", crate::vcs::scenes::remote_https),
    ("vcs-remote-https-user-missing", crate::vcs::scenes::remote_https_user_missing),
    ("vcs-remote-ssh", crate::vcs::scenes::remote_ssh),
    ("vcs-remote-ssh-missing-key", crate::vcs::scenes::remote_ssh_missing_key),
    ("vcs-remote-ssh-encrypted", crate::vcs::scenes::remote_ssh_encrypted_key),
    ("vcs-remote-local", crate::vcs::scenes::remote_local),
    ("vcs-prefs", crate::vcs::scenes::preferences),
    ("vcs-prefs-own-author", crate::vcs::scenes::preferences_own_author),
    ("vcs-repository-edit", crate::vcs::scenes::repository_edit),
    ("vcs-repository-add-problem", crate::vcs::scenes::repository_add_problem),
    ("vcs-prefs-bad-interval", crate::vcs::scenes::preferences_bad_interval),
    ("vcs-tracking-off", crate::vcs::scenes::tracking_off),
    ("vcs-integration-off", crate::vcs::scenes::integration_off),
    ("vcs-none", crate::vcs::scenes::none),
    ("vcs-error", crate::vcs::scenes::error),
    ("vcs-dirty", crate::vcs::scenes::dirty),
    ("compare-board", crate::vcs::scenes::compare_board),
    ("compare-board-focus", crate::vcs::scenes::compare_board_focus),
    ("compare-board-swipe", crate::vcs::scenes::compare_board_swipe),
    ("compare-board-before", crate::vcs::scenes::compare_board_before),
    ("compare-board-buried", crate::vcs::scenes::compare_board_buried),
    ("compare-board-menu", crate::vcs::scenes::compare_board_menu),
    ("compare-board-pins", crate::vcs::scenes::compare_board_pins),
    ("compare-board-draft", crate::vcs::scenes::compare_board_draft),
    ("compare-schematic", crate::vcs::scenes::compare_schematic),
    ("compare-schematic-focus", crate::vcs::scenes::compare_schematic_focus),
    ("compare-board-dark", |s| {
        s.show_appearance_of_app(crate::theme::Appearance::Cold);
        crate::vcs::scenes::compare_board_focus(s);
    }),
    ("compare-board-swipe-dark", |s| {
        s.show_appearance_of_app(crate::theme::Appearance::Cold);
        crate::vcs::scenes::compare_board_swipe(s);
    }),
    ("compare-board-pins-dark", |s| {
        s.show_appearance_of_app(crate::theme::Appearance::Cold);
        crate::vcs::scenes::compare_board_pins(s);
    }),
    ("compare-schematic-dark", |s| {
        s.show_appearance_of_app(crate::theme::Appearance::Cold);
        crate::vcs::scenes::compare_schematic_focus(s);
    }),
    ("footprint-empty", |s| footprint_editor::scene(s, "empty")),
    ("footprint-open", |s| footprint_editor::scene(s, "open")),
    ("footprint-3d", |s| footprint_editor::scene(s, "3d")),
    ("footprint-filter", |s| footprint_editor::scene(s, "filter")),
    ("footprint-no-match", |s| footprint_editor::scene(s, "no-match")),
    ("footprint-edited", |s| footprint_editor::scene(s, "edited")),
    ("footprint-draw", |s| footprint_editor::scene(s, "draw")),
    ("footprint-import-graphics", |s| footprint_editor::scene(s, "import")),
    ("footprint-import-graphics-placed", |s| footprint_editor::scene(s, "import-placed")),
    ("footprint-menu", |s| footprint_editor::scene(s, "menu")),
    ("footprint-menu-file", |s| footprint_editor::scene(s, "menu-file")),
    ("symbol-empty", |s| symbol_editor::scene(s, "empty")),
    ("symbol-open", |s| symbol_editor::scene(s, "open")),
    ("symbol-export-view", |s| symbol_editor::scene(s, "export-view")),
    ("symbol-library-fields", crate::lib_fields::scenes::open),
    ("symbol-library-fields-related", crate::lib_fields::scenes::related),
    ("symbol-library-fields-edited", crate::lib_fields::scenes::edited),
    ("symbol-library-fields-field", crate::lib_fields::scenes::field),
    ("symbol-library-fields-grouped", crate::lib_fields::scenes::grouped),
    ("symbol-library-references", crate::lib_links::scenes::open),
    ("symbol-library-references-orphans", crate::lib_links::scenes::orphans),
    ("symbol-library-references-edited", crate::lib_links::scenes::edited),
    ("symbol-library-references-invalid", crate::lib_links::scenes::invalid),
    ("footprint-pad-table", crate::pad_table::scenes::open),
    ("footprint-pad-table-edited", crate::pad_table::scenes::edited),
    ("footprint-pad-table-duplicate", crate::pad_table::scenes::duplicate),
    ("footprint-fields", crate::fp_fields::scenes::open),
    ("footprint-cleanup-graphics", crate::fp_fields::scenes::cleanup),
    ("footprint-edit-text-graphics", crate::fp_fields::scenes::edit_text_graphics),
    ("repeat-multichannel-layout", repeat_layout_scene),
    ("paste-special", stage::paste_special),
    ("generate-multichannel-rule-areas", generate_rule_areas_scene),
    ("board-footprint-fields", |s| stage::board_fields_scene(s, false)),
    ("board-footprint-fields-edited", |s| stage::board_fields_scene(s, true)),
    ("footprint-fields-edited", crate::fp_fields::scenes::edited),
    ("footprint-fields-layers", crate::fp_fields::scenes::layers),
    ("footprint-fields-orientation", crate::fp_fields::scenes::orientations),
    ("symbol-pin-table", crate::pin_table::scenes::open),
    ("symbol-checker-warnings", crate::symbol_checker::scenes::warnings),
    ("symbol-checker-clean", crate::symbol_checker::scenes::clean),
    ("symbol-pin-table-striped", crate::pin_table::scenes::striped),
    ("symbol-pin-table-unit", crate::pin_table::scenes::unit_only),
    ("symbol-pin-table-edited", crate::pin_table::scenes::edited),
    ("symbol-pin-table-duplicate", crate::pin_table::scenes::duplicate),
    ("symbol-pin-table-grouped", crate::pin_table::scenes::grouped_by_name),
    ("symbol-pin-table-selected", crate::pin_table::scenes::grouped_selected),
    ("symbol-pin-table-import-errors", crate::pin_table::scenes::import_errors),
    ("symbol-properties", crate::lib_properties::scenes::general),
    ("symbol-properties-fields", crate::lib_properties::scenes::fields),
    ("symbol-properties-units", crate::lib_properties::scenes::units),
    ("symbol-properties-derived", crate::lib_properties::scenes::derived),
    ("symbol-properties-sim-model", crate::lib_properties::scenes::sim_model),
    ("symbol-units", |s| symbol_editor::scene(s, "units")),
    ("symbol-hidden-shown", |s| symbol_editor::scene(s, "hidden-shown")),
    ("symbol-hidden-pins", |s| symbol_editor::scene(s, "hidden-pins")),
    ("symbol-filter", |s| symbol_editor::scene(s, "filter")),
    ("symbol-no-match", |s| symbol_editor::scene(s, "no-match")),
    ("symbol-missing", |s| symbol_editor::scene(s, "missing")),
    ("symbol-broken", |s| symbol_editor::scene(s, "broken")),
    ("symbol-edited", |s| symbol_editor::scene(s, "edited")),
    ("symbol-field", |s| symbol_editor::scene(s, "field")),
    ("symbol-field-error", |s| symbol_editor::scene(s, "field-error")),
    ("symbol-selected", |s| symbol_editor::scene(s, "selected")),
    ("symbol-selected-field", |s| symbol_editor::scene(s, "selected-field")),
    ("symbol-selected-all", |s| symbol_editor::scene(s, "selected-all")),
    ("symbol-tool-pin", |s| symbol_editor::scene(s, "tool-pin")),
    ("symbol-tool-rectangle", |s| symbol_editor::scene(s, "tool-rectangle")),
    ("symbol-tool-circle", |s| symbol_editor::scene(s, "tool-circle")),
    ("symbol-tool-arc", |s| symbol_editor::scene(s, "tool-arc")),
    ("symbol-tool-lines", |s| symbol_editor::scene(s, "tool-lines")),
    ("symbol-tool-polygon", |s| symbol_editor::scene(s, "tool-polygon")),
    ("symbol-tool-textbox", |s| symbol_editor::scene(s, "tool-textbox")),
    ("symbol-tool-anchor", |s| symbol_editor::scene(s, "tool-anchor")),
    ("symbol-de-morgan", |s| symbol_editor::scene(s, "de-morgan")),
    ("symbol-derived", |s| symbol_editor::scene(s, "derived")),
    ("symbol-many-pins", |s| symbol_editor::scene(s, "many-pins")),
    ("footprint-pad-place", |s| stage::pad(s, "place")),
    ("footprint-pad-renumber-dialog", |s| stage::pad(s, "dialog")),
    ("footprint-pad-renumber", |s| stage::pad(s, "renumber")),
    ("route-settings", |s| tools::route_settings_scene(s, "walkaround")),
    ("route-settings-shove", |s| tools::route_settings_scene(s, "shove")),
    ("route-pair-dimensions", tools::pair_dimensions_scene),
    ("footprint-pad-edit", |s| stage::pad(s, "edit")),
    ("footprint-anchor", |s| stage::pad(s, "anchor")),
    ("footprint-edit-library", |s| footprint_editor::scene(s, "edit-library")),
    ("footprint-pad-inspector", |s| footprint_editor::scene(s, "pad-selected")),
    ("footprint-pad-form", |s| { footprint_editor::scene(s, "pad-selected"); s.item_action(model::ItemAction::PadProperties); }),
];
