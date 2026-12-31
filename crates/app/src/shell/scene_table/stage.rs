use super::*;

pub fn bounding_boxes(s: &mut State, view: View) {
    s.set_view(view);
    s.ui.advanced.draw_bounding_boxes = true;
    s.run(Action::ToggleBoundingBoxes);
}

pub fn footprint_models(s: &mut State) {
    inspector::scene(s, "footprint", false);
    s.item_action(model::ItemAction::FootprintProperties);
    let ids = s.palette.form.as_ref().map(|form| form.ids.clone()).unwrap_or_default();
    s.open_footprint_models(&ids);
}

pub fn pad(s: &mut State, state: &str) {
    footprint_editor::scene(s, "open");
    tools::pad_scene(s, state);
}

pub fn update_footprints_report(s: &mut State) {
    dialog_scene(s, Action::UpdateFootprints, &[], &[]);
    palette::form::apply(s);
}

pub fn update_pcb(s: &mut State) {
    s.set_view(View::Board);
    crate::dialogs::open(s, &crate::dialogs::pcb::UPDATE_PCB);
}

pub fn update_pcb_report(s: &mut State) {
    update_pcb(s);
    (crate::dialogs::pcb::UPDATE_PCB.buttons[0].press)(s);
}

pub fn palette_commands(s: &mut State) {
    s.set_view(View::Schematic);
    s.ui.palette_open = true;
    s.ui.query = TextEdit::new(">sheet");
    s.ui.palette_index = 1;
}

fn two_plugins(s: &mut State) {
    let entry = |index: usize, name: &str| plugin_runner::Entry { index, name: name.to_owned(), category: String::new(), class_name: String::new(), description: String::new(), path: name.to_owned(), show_toolbar_button: true };
    s.plugins.entries = vec![entry(0, "Round Tracks"), entry(1, "Nudge R1")];
}

pub fn set_image_width_60mm(s: &mut State, png: &[u8]) {
    let header = kelvin_engine::drawing_sheet::PngHeader::read(png).expect("the reference image is a PNG");
    let scale = 60_000_000.0 * f64::from(header.ppi) / (25_400_000.0 * f64::from(header.width));
    let image = s.board().and_then(|board| board.drawings.iter().rev().find_map(|drawing| match drawing {
        kelvin_engine::pcb::item::Drawing::ReferenceImage(image) => Some(image.uuid),
        _ => None,
    }));
    if let Some(id) = image {
        s.run_command("image.edit", serde_json::json!({ "ids": [id.to_string()], "scale": scale }));
    }
}

pub fn plugins_menu(s: &mut State) {
    s.set_view(View::Board);
    two_plugins(s);
    palette::menu::toggle_bar(s, None);
    if let Some(menu) = s.palette.menu.as_mut() {
        let tools = menu.rows.iter().position(|row| matches!(row, palette::menu::Row::Submenu { title, .. } if *title == "Tools"));
        menu.open = tools;
        if let Some(tools) = tools
            && let Some(palette::menu::Row::Submenu { rows, .. }) = menu.rows.get(tools)
        {
            menu.open_sub = rows.iter().position(|row| matches!(row, palette::menu::Row::Submenu { title, .. } if *title == "External Plugins"));
        }
    }
}

pub fn plugins_toolbar(s: &mut State) {
    s.set_view(View::Board);
    s.ui.pcbnew.action_plugins = serde_json::json!([]);
    two_plugins(s);
    let file = std::env::temp_dir().join("kelvin-plugin-scene-icon.png");
    let picture = image::RgbaImage::from_fn(24, 24, |x, y| if (x / 6 + y / 6) % 2 == 0 { image::Rgba([232, 120, 90, 255]) } else { image::Rgba([90, 140, 232, 255]) });
    if picture.save(&file).is_ok() {
        s.plugins.set_icons(vec![("Round Tracks".to_owned(), file.clone()), ("Nudge R1".to_owned(), file)]);
    }
}

pub fn plugins_run(s: &mut State) {
    s.set_view(View::Board);
    s.ui.pcbnew.action_plugins = serde_json::json!([]);
    two_plugins(s);
    s.run_plugin(0);
    for _ in 0..600 {
        if s.take_plugin_run() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

pub fn dogbone_corners_no_slots(s: &mut State) {
    dogbone_corners(s);
    s.fill_form(|form| {
        form.toggle("add_slots", false);
    });
}

pub fn reference_image_carry(s: &mut State) {
    s.ui.view = View::Board;
    let (file, png) = reference_picture();
    tools::draw_action(s, Action::DrawReferenceImage);
    s.fill_form(|form| {
        form.fill("file", &file);
    });
    palette::form::apply(s);
    set_image_width_60mm(s, &png);
    tools::moved(s, [720.0, 420.0], &mut Tx::default());
}

pub fn reference_image_point_editor(s: &mut State) {
    s.set_view(View::Board);
    let (file, png) = reference_picture();
    s.run_command("board.add_reference_image", serde_json::json!({ "layer": "F.Fab", "at": [93_000_000, 52_000_000], "file": file }));
    let image = s.last_added.first().copied();
    set_image_width_60mm(s, &png);
    s.set_selection(image.into_iter().collect());
    s.ui.toasts.clear();
    let viewport = s.canvases[BOARD].viewport();
    s.canvases[BOARD].jump_to(([93_000_000.0, 52_000_000.0], viewport[0].max(1.0) / 80_000_000.0));
}

pub fn paste_image_carry(s: &mut State) {
    s.ui.view = View::Board;
    let (_, png) = reference_picture();
    s.ui.pointer = Some([720.0, 420.0]);
    s.paste_content("", Some(kelvin_engine::sch::items::base64_encode(&png)));
    tools::moved(s, [720.0, 420.0], &mut Tx::default());
    set_image_width_60mm(s, &png);
}

fn reference_picture() -> (String, Vec<u8>) {
    let file = tools::gradient_png().expect("the reference picture is written");
    let png = std::fs::read(&file).expect("the reference picture is read");
    (file.to_string_lossy().into_owned(), png)
}

fn select_board_outline(s: &mut State) {
    let ids = s.board().map(|board| board.drawings.iter().filter_map(|drawing| match drawing {
        kelvin_engine::pcb::item::Drawing::Shape(shape) if shape.layer == kelvin_engine::pcb::layer::EDGE_CUTS => Some(shape.uuid),
        _ => None,
    }).collect()).unwrap_or_default();
    s.set_selection(ids);
}

pub fn dogbone_corners(s: &mut State) {
    select_board_outline(s);
    fill_dialog(s, Action::Command("pcbnew.InteractiveEdit.dogboneCorners"), &[("radius", "0.4")], &[]);
}

pub fn pad_backdrill(s: &mut State) {
    s.set_view(View::Board);
    let pad = s.board().and_then(|board| board.footprints.iter().flat_map(|footprint| footprint.pads.iter()).find(|pad| pad.attribute == kelvin_engine::pcb::pad::PadAttrib::Pth && pad.padstack.drill.shape != kelvin_engine::pcb::padstack::DrillShape::Oblong).map(|pad| pad.uuid));
    s.set_selection(pad.into_iter().collect());
    s.item_action(model::ItemAction::PadProperties);
    s.fill_form(|form| {
        let changed = form.dialog.map(|dialog| dialog.changed);
        form.choose("backdrill", "both");
        changed.map(|changed| changed(form, "backdrill"));
        form.fill("top_backdrill_size", "1.4");
        form.fill("bottom_backdrill_size", "1.3");
        form.choose("top_post_machining", "counterbore");
        form.fill("top_post_machining_size", "1.8");
        form.fill("top_post_machining_depth", "0.3");
    });
}

pub fn item_colors_own(s: &mut State) {
    s.set_view(View::Schematic);
    if s.override_item_colors() {
        s.run(Action::ToggleOverrideItemColors);
    }
    crate::preferences::scenes::schematic_colors(s);
}

pub fn sheet_tool_wire(s: &mut State) {
    s.ui.eeschema.drawing_line_mode = 1;
    sheet_tool(s, tools::SheetDrawKind::Wire, &[(1_270_000, 1_016_000)], (2_286_000, 1_524_000), true);
    tools::wire_zoom(s);
    tools::sheet_draw_scene_cursor(s, (2_286_000, 1_524_000));
    tools::refresh_sheet_draw(s);
}

pub fn sheet_tool_wire_45(s: &mut State) {
    s.ui.eeschema.drawing_line_mode = 2;
    sheet_tool(s, tools::SheetDrawKind::Wire, &[(1_270_000, 1_016_000)], (2_286_000, 1_524_000), true);
    tools::wire_zoom(s);
    tools::sheet_draw_scene_cursor(s, (2_286_000, 1_524_000));
    tools::refresh_sheet_draw(s);
}

pub fn sheet_tool_wire_free(s: &mut State) {
    s.ui.eeschema.drawing_line_mode = 0;
    sheet_tool(s, tools::SheetDrawKind::Wire, &[(1_270_000, 1_016_000)], (2_286_000, 1_524_000), true);
    tools::wire_zoom(s);
    tools::sheet_draw_scene_cursor(s, (2_286_000, 1_524_000));
    tools::refresh_sheet_draw(s);
}

pub fn gerber_moved(s: &mut State) {
    if let Some(slot) = s.gerbview.roles().iter().find(|(_, role)| role.name == "F.Cu").map(|(slot, _)| *slot) {
        s.activate_gerber_slot(slot);
    }
    s.run(Action::GerbMoveUp);
}

pub fn gerber_page_limits(s: &mut State) {
    if s.gerbview_checked(Action::GerbBorderTitleBlock) == Some(true) {
        s.run(Action::GerbBorderTitleBlock);
    }
    if s.gerbview_checked(Action::GerbPageLimits) != Some(true) {
        s.run(Action::GerbPageLimits);
    }
    let page = kelvin_engine::drawing_sheet::PageInfo::standard(s.gerbview.page_size, false);
    let corner = V2::new((page.width_mils * 25_400.0) as i32, (page.height_mils * 25_400.0) as i32);
    let insets = s.panel_insets(View::Gerber);
    s.canvases[GERBER].fit(V2::ZERO, corner, insets);
}

pub fn gerber_page_sheet(s: &mut State) {
    if s.gerbview_checked(Action::GerbBorderTitleBlock) != Some(true) {
        s.run(Action::GerbBorderTitleBlock);
    }
    if s.gerbview_checked(Action::GerbPageLimits) == Some(true) {
        s.run(Action::GerbPageLimits);
    }
    s.run(Action::GerbZoomPage);
}

pub fn gerber_page_both(s: &mut State) {
    if s.gerbview_checked(Action::GerbBorderTitleBlock) != Some(true) {
        s.run(Action::GerbBorderTitleBlock);
    }
    if s.gerbview_checked(Action::GerbPageLimits) != Some(true) {
        s.run(Action::GerbPageLimits);
    }
    s.run(Action::GerbZoomPage);
}

pub fn select_connection_pins(s: &mut State) {
    s.set_view(View::Schematic);
    let (wires, pins): (Vec<Kiid>, HashSet<Kiid>) = {
        let Some(schematic) = s.schematic() else { return };
        let screen = s.sheets.as_ref().expect("sheets").screen(schematic);
        let wires = screen.items.iter().filter_map(|item| match item { kelvin_engine::sch::screen::SchItem::Line(line) if line.layer == kelvin_engine::sch::items::LineLayer::Wire => Some(item.uuid()), _ => None }).collect();
        let pins = screen.items.iter().filter_map(|item| match item { kelvin_engine::sch::screen::SchItem::Symbol(symbol) => Some(symbol.pins.iter().map(|pin| pin.uuid)), _ => None }).flatten().collect();
        (wires, pins)
    };
    for wire in wires {
        s.set_selection([wire].into_iter().collect());
        s.run(Action::SelectConnection);
        if s.selected.iter().any(|id| pins.contains(id)) {
            break;
        }
    }
    s.run(Action::ZoomSelection);
}

pub fn board_group_entered(s: &mut State) {
    s.set_view(View::Board);
    let mut ids = Vec::new();
    for (y, width) in [(90_000_000_i64, 250_000_i64), (93_000_000, 400_000)] {
        s.run_command("board.add_track", json!({ "layer": "F.Cu", "start": [150_000_000, y], "end": [160_000_000, y], "width": width }));
        ids.extend(std::mem::take(&mut s.last_added));
    }
    let ids: Vec<String> = ids.iter().map(ToString::to_string).collect();
    s.run_command("board_item.group", json!({ "ids": ids }));
    let group = s.engine.as_ref().and_then(|engine| engine.design().pcb().groups.last().map(|group| group.uuid));
    s.run_command("board_group.set", json!({ "id": group.map(|id| id.to_string()), "name": "Power stage" }));
    s.set_selection(group.into_iter().collect());
    s.run(Action::GroupEnter);
    s.zoom_to_selection(false);
}

fn speak(s: &mut State, wanted: &str) {
    s.select_language(language::languages().find(|(_, label)| *label == wanted).map_or(0, |(index, _)| index));
}

pub fn bom_spanish(s: &mut State) {
    speak(s, "Español");
    crate::fields_table::scenes::open(s);
}

pub fn language_german(s: &mut State) {
    speak(s, "Deutsch");
    s.ui.palette_open = true;
    s.ui.query = TextEdit::new("/Sprache");
}

pub fn dark(s: &mut State, stage: fn(&mut State)) {
    stage(s);
    s.show_appearance_of_app(crate::theme::Appearance::Cold);
}

pub fn panel_preview_dark(s: &mut State) {
    plugins::scenes::panel_preview(s);
    s.show_appearance_of_app(crate::theme::Appearance::Cold);
}

pub fn fab_written_dark(s: &mut State) {
    plugins::scenes::fab_written(s);
    s.show_appearance_of_app(crate::theme::Appearance::Cold);
}

pub fn assembly_dark(s: &mut State) {
    plugins::scenes::assembly(s);
    s.show_appearance_of_app(crate::theme::Appearance::Cold);
}

pub fn proposal_dark(s: &mut State) {
    plugins::scenes::proposal(s);
    s.show_appearance_of_app(crate::theme::Appearance::Cold);
}

pub fn form_dark(s: &mut State) {
    plugins::scenes::form(s);
    s.show_appearance_of_app(crate::theme::Appearance::Cold);
}

pub fn nets_scene(s: &mut State) {
    s.set_view(View::Board);
    s.appearance.tab = layers_panel::appearance::Tab::Nets;
    let hidden: Vec<String> = s.doc.nets.iter().filter(|net| !net.name.is_empty()).map(|net| net.name.clone()).skip(2).take(3).collect();
    for name in hidden {
        s.toggle_net_ratsnest(&name);
    }
}

pub fn move_ratsnest_scene(s: &mut State) {
    s.ui.view = View::Board;
    s.run_command("board.delete_items", json!({ "tracks": true, "zones": true }));
    s.await_connected();
    s.ui.toasts.clear();
    tools::courtyard_scene(s);
}

pub fn net_row_colors(s: &mut State) {
    s.set_view(View::Board);
    s.appearance.tab = layers_panel::appearance::Tab::Nets;
    let nets: Vec<i32> = s.doc.nets.iter().filter(|net| !net.name.is_empty()).map(|net| net.code).take(8).collect();
    for (code, css) in nets.iter().zip(["rgb(230, 60, 60)", "rgb(60, 120, 240)", "rgb(60, 200, 120)", "rgb(240, 180, 40)"]) {
        s.set_net_color(*code, css);
    }
    if let Some(power) = layers_panel::nets::class_names(s).iter().position(|name| name == "POWER") {
        s.ui.layer_picker = Some(Box::new(inspector::color::Picker::new(kelvin_engine::settings::color4d::Color4d::from_string("rgb(190, 90, 220)"), kelvin_engine::settings::color4d::Color4d::UNSPECIFIED, inspector::color::Host::Class(power))));
        s.apply_class_color();
    }
    s.appearance.net_color_mode = ratsnest::NetColorMode::All;
    s.refresh_net_colors();
    if let Some(&code) = nets.get(2) {
        s.press_net_color(code);
    }
}

pub fn paste_special(s: &mut State) {
    let path = std::path::Path::new(crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"));
    let Ok(opened) = open::open(path, s.look(), None) else { return };
    s.install(opened);
    s.set_view(View::Board);
    select_footprints(s, &["U1"]);
    if let Some(text) = s.selection_text_at(None) {
        s.open_paste_special(&text, None);
    }
}

pub fn paste_carry(s: &mut State) {
    s.ui.view = View::Board;
    select_footprints(s, &["U1"]);
    let reference = s.engine.as_ref().and_then(|engine| engine.design().pcb().footprints.iter().find(|footprint| footprint.reference() == "U1").map(|footprint| footprint.pos));
    if let Some(text) = s.selection_text_at(reference) {
        let [w, h] = s.canvases[BOARD].viewport();
        let point = [(w * 0.65) as f32, (h * 0.6) as f32];
        s.ui.pointer = Some(point);
        s.paste_text(&text);
        tools::moved(s, point, &mut Tx::default());
    }
}

pub fn board_fields_scene(s: &mut State, edited: bool) {
    select_footprints(s, &["U1"]);
    crate::dialogs::open(s, &crate::dialogs::pcb::BOARD_FOOTPRINT_PROPERTIES);
    s.open_board_fp_fields(&s.palette.form.as_ref().map(|form| form.ids.clone()).unwrap_or_default());
    if edited && s.fp_fields.is_some() {
        let mut tx = rune::Tx::default();
        let rows = s.fp_fields.as_ref().map_or(0, |table| table.rows.len());
        s.fp_fields_begin(1, 1, Some("74HC595"), &mut tx);
        s.fp_fields_commit(0, 0, &mut tx);
        s.fp_fields_add(&mut tx);
        s.fp_fields_commit(0, 1, &mut tx);
        s.fp_fields_begin(rows, 1, Some("Acme"), &mut tx);
        s.fp_fields_commit(0, 0, &mut tx);
        s.fp_fields_begin(rows, 3, None, &mut tx);
    }
}

pub fn zone_scene(s: &mut State, hatched: bool) {
    inspector::scene(s, "zone", false);
    s.item_action(model::ItemAction::ZoneProperties);
    if let Some(form) = s.palette.form.as_mut() {
        if hatched {
            form.choose("fill_mode", "hatched");
            let dialog = form.dialog.expect("a dialog form");
            (dialog.changed)(form, "fill_mode");
        }
        palette::form::check(s);
    }
}

pub fn sch_table_properties(s: &mut State, help: bool) {
    sheets::scene_inside(s, true);
    s.item_action(model::ItemAction::TableProperties);
    if help {
        s.open_syntax_help(crate::syntax_help::Document::SchText);
    }
}

pub fn database_settings_unreachable(s: &mut State) {
    s.open_library_tables(kelvin_engine::library::LibraryKind::Symbol);
    crate::database_settings::scenes::unreachable(s);
}

pub fn pcm_repositories(s: &mut State) {
    crate::preferences::scenes::data_sources(s);
    crate::pcm_dialog::scenes::repositories(s);
}

pub fn move_track_ratsnest_scene(s: &mut State) {
    s.ui.view = View::Board;
    s.await_connected();
    let Some(board) = s.engine.as_ref().map(|e| e.design().pcb()) else { return };
    let Some((track, from)) = board.tracks.iter().find_map(|track| if let kelvin_engine::pcb::track::BoardTrack::Track(t) = track { (t.net > 0 && t.mid.is_none() && (t.end - t.start).x.abs() > 2_000_000).then_some((t.uuid, t.start)) } else { None }) else { return };
    let away = from + V2::new(-14_000_000, 10_000_000);
    s.ui.pcbnew.pcb_display_ratsnest_footprint = true;
    s.set_selection(std::iter::once(track).collect());
    s.canvases[BOARD].jump_to(([f64::from(from.x) - 7_000_000.0, f64::from(from.y) + 5_000_000.0], 300.0 / 30_000_000.0));
    s.ui.pointer = Some(tools::screen(s, from));
    tools::start_move(s);
    let target = tools::screen(s, away);
    tools::moved(s, target, &mut rune::Tx::default());
}

pub fn propose_move(s: &mut State) {
    let current = s.sheets.as_ref().map_or(0, |x| x.current);
    let Some((reference, id)) = s.doc.components.iter().find_map(|c| c.symbols.iter().find(|r| r.sheet == current).map(|r| (&c.reference, r.id))) else { return };
    s.agents.seat(1, "Agent");
    let (reply, _) = std::sync::mpsc::channel();
    let asked = Call { command: "item.move".into(), args: json!({ "ids": [reference], "dx": 2.54 }) };
    s.propose(1, vec![Call { command: "item.move".into(), args: json!({ "ids": [id.to_string()], "dx": 2_540_000 }) }], Some(vec![asked]), None, reply.into());
    s.agent_status("item move".into());
}

pub fn agent_run_split(s: &mut State) {
    workspace::scenes::split_board(s);
    agentbar::scenes::run_card(s);
}

pub fn agent_run_history(s: &mut State) {
    agentbar::scenes::run_card(s);
    s.keep_agent_run();
    s.ui.feedback.history_open = true;
}

pub fn agent_run_dark(s: &mut State) {
    s.show_appearance_of_app(crate::theme::Appearance::Cold);
    agentbar::scenes::run_card(s);
}

pub fn agent_bar_dark(s: &mut State) {
    agentbar::scenes::bar(s);
    s.doc.agent.mode = crate::shell::model::AgentMode::ApplyThenReview;
    s.show_appearance_of_app(crate::theme::Appearance::Cold);
}

pub fn agent_ghost_dark(s: &mut State) {
    agentbar::scenes::ghost(s);
    s.show_appearance_of_app(crate::theme::Appearance::Cold);
}

pub fn hotkey_feedback(s: &mut State) {
    s.ui.common.input_hotkey_feedback = true;
    s.run(Action::MagneticSnapAllLayers);
}

pub fn parts_imported_3d(s: &mut State) {
    chooser_online::scene(s, "C900002", true, true);
    chooser::show_3d(s, true);
}

pub fn parts_search_dark(s: &mut State) {
    chooser_online::scene(s, "AMS1117-3.3", false, true);
    s.show_appearance_of_app(crate::theme::Appearance::Cold);
}

pub fn gerber_empty(s: &mut State) {
    s.manager.shown = false;
    s.ui.view = View::Gerber;
}

pub fn footprint_wizard_scene(s: &mut State, second_page: bool) {
    s.show_footprint_editor();
    s.run(Action::Command("pcbnew.ModuleEditor.createFootprint"));
    s.fill_form(|form| {
        form.choose("wizard", "QFN");
        if let Some(dialog) = form.dialog {
            (dialog.changed)(form, "wizard");
        }
        if second_page {
            form.fill("page", "1");
        }
    });
}

pub(super) fn turned_3d(s: &mut State, actions: &[Action]) {
    s.run(Action::View3d);
    for &action in actions {
        s.run(action);
    }
    for action in [Action::V3dRotateXccw, Action::V3dRotateXccw, Action::V3dRotateXccw, Action::V3dRotateZccw, Action::V3dRotateZccw] {
        s.run(action);
    }
}

pub(super) fn close_up_3d(s: &mut State) {
    turned_3d(s, &[]);
    for _ in 0..5 {
        s.run(Action::ZoomIn);
    }
}

pub(super) fn net_display_options(s: &mut State) {
    s.set_view(View::Board);
    s.appearance.tab = layers_panel::appearance::Tab::Nets;
    s.appearance.net_display_open = true;
    layers_panel::nets::pick_ratsnest(s, 1);
}

pub(super) fn layer_menu(s: &mut State) {
    s.set_view(View::Board);
    layers_panel::layer_menu::open(s, [110.0, 172.0]);
}

pub(super) fn nets_filtered(s: &mut State) {
    s.set_view(View::Board);
    s.appearance.tab = layers_panel::appearance::Tab::Nets;
    s.net_filter = TextEdit::new("v");
}

pub fn palette(s: &mut State) {
    s.ui.palette_open = true;
    s.ui.query = TextEdit::new("r1");
}

pub fn position_relative(s: &mut State) {
    dialog_scene(s, Action::PositionRelative, &[("x", "2.54"), ("y", "-1"), ("reference_x", "100"), ("reference_y", "80")], &[]);
    s.fill_form(|form| {
        form.choose("reference", "point");
    });
}

pub(super) fn panel_disclosures(s: &mut State, tab: layers_panel::appearance::Tab, all: bool) {
    s.set_view(View::Board);
    s.appearance.tab = tab;
    s.appearance.presets_open = true;
    s.appearance.viewports.open = all;
    s.appearance.options_open = all;
    s.appearance.net_display_open = all;
}

pub(super) fn compare_symbol(s: &mut State) {
    s.set_view(View::Schematic);
    s.selected = std::sync::Arc::new(s.doc.components.iter().flat_map(|c| c.symbols.iter()).map(|symbol| symbol.id).take(1).collect());
    s.diff_selected_symbol();
    if let Some(report) = s.checks.inspection.as_mut() {
        report.page = report.pages.len().saturating_sub(1);
    }
}

pub(super) fn compare_footprint(s: &mut State) {
    s.set_view(View::Board);
    let Some(engine) = s.engine.as_ref() else { return };
    let Some(id) = engine.design().pcb().footprints.iter().map(|footprint| footprint.uuid).find(|&id| engine.footprint_diff_pair(id).is_some()) else { return };
    s.selected = std::sync::Arc::new(std::iter::once(id).collect());
    s.diff_selected_footprint();
    if let Some(report) = s.checks.inspection.as_mut() {
        report.page = report.pages.len().saturating_sub(1);
    }
}

pub(super) fn technical(s: &mut State) {
    s.ui.view = View::Board;
    s.ui.technical_open = true;
}

pub(super) fn zone_corner(s: &mut State) {
    s.set_view(View::Board);
    let at = |x: i32, y: i32| json!([120_000_000 + x * 4_000_000, 90_000_000 + y * 4_000_000]);
    s.engine_apply(Call { command: "board.add_zone".into(), args: json!({ "layer": "F.Cu", "points": [at(0, 0), at(4, 0), at(4, 4), at(0, 4)] }) }).expect("scene point-editor-zone: board.add_zone");
    s.set_selection(std::collections::HashSet::from([s.last_added[0]]));
    s.canvases[crate::shell::BOARD].jump_to(([128_000_000.0, 98_000_000.0], 2e-5));
}

pub(in crate::shell) fn toolbar_icons_large(s: &mut State) {
    s.set_view(View::Board);
    s.ui.common.appearance_toolbar_icon_size = 32;
}
