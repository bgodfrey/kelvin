// Port of KiCad 10.0.8 pcbnew/tools/pcb_control.cpp (TrackDisplayMode, ViaDisplayMode, ZoneDisplayMode) and pcbnew/tools/pcb_viewer_tools.cpp (ShowPadNumbers, PadDisplayMode, GraphicOutlines, TextOutlines): the display modes of the board and footprint views.

use std::collections::HashMap;

use kelvin_engine::core::Engine;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::legacy_settings::LegacySettings;
use kelvin_engine::settings::footprint_editor_settings::new_footprint_editor_settings;
use kelvin_engine::settings::layer_ids::LAYER_RATSNEST;
use kelvin_engine::settings::pcbnew_settings::new_pcbnew_settings;
use kelvin_render::pcb::{DisplayOptions, TrackClearanceMode, ZoneDisplayMode};

use super::keymap::Action;

use super::ratsnest;
use super::{BOARD, FOOTPRINT, State, View};
use crate::dialogs::save_app_settings;
use crate::shell::feedback::Kind;

const TOUR_RATSNEST_THICKNESS: f64 = 2.0;

fn track_clearance(mode: i32) -> TrackClearanceMode {
    match mode {
        0 => TrackClearanceMode::DoNotShow,
        1 => TrackClearanceMode::ShowWhileRouting,
        3 => TrackClearanceMode::ShowWithViaWhileRoutingOrDragging,
        4 => TrackClearanceMode::ShowWithViaAlways,
        _ => TrackClearanceMode::ShowWithViaWhileRouting,
    }
}

pub(crate) type NetColors = (NetColorInputs, HashMap<i32, [f32; 4]>);

type NetColorInputs = (Vec<String>, Option<serde_json::Value>, Box<LegacySettings>, bool);

fn net_colors(engine: &Engine, known: &mut Option<Box<NetColors>>) -> HashMap<i32, [f32; 4]> {
    let design = engine.design();
    let project = engine.project.as_ref().and_then(|project| project.file.get("net_settings").cloned());
    let inputs = design.board.as_ref().map(|(_, board)| (board.nets.clone(), project, board.legacy.clone(), design.connectivity().is_some()));
    if let (Some(inputs), Some((cached, colors))) = (&inputs, known.as_deref())
        && inputs == cached
    {
        return colors.clone();
    }
    let colors = query_net_colors(engine);
    *known = inputs.map(|inputs| Box::new((inputs, colors.clone())));
    colors
}

fn query_net_colors(engine: &Engine) -> HashMap<i32, [f32; 4]> {
    let Ok(reply) = engine.query("board.net_colors", &serde_json::json!({})) else { return HashMap::new() };
    let channel = |net: &serde_json::Value, at: usize| net["color"][at].as_f64().unwrap_or(0.0) as f32;
    reply["nets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|net| Some((i32::try_from(net["code"].as_i64()?).ok()?, [channel(net, 0), channel(net, 1), channel(net, 2), channel(net, 3)])))
        .collect()
}

impl State {
    pub fn board_display_options(&self) -> DisplayOptions {
        let p = &self.ui.pcbnew;
        DisplayOptions {
            net_names: if self.tour.is_some() { 0 } else { p.pcb_display_net_names_mode },
            pad_clearance: p.pcb_display_pad_clearance,
            track_clearance: track_clearance(p.pcb_display_track_clearance_mode),
            pad_fill: p.pcb_display_pad_fill,
            track_fill: p.pcb_display_track_fill,
            via_fill: p.pcb_display_via_fill,
            graphics_fill: p.pcb_display_graphics_fill,
            text_fill: p.pcb_display_text_fill,
            pad_numbers: p.pcb_display_pad_numbers,
            use_via_color_for_normal_th_padstacks: p.pcb_display_pad_use_via_color_for_normal_th_padstacks,
            force_show_fields_when_fp_selected: p.pcb_display_force_show_fields_when_fp_selected,
            zone_display: self.appearance.zone_display,
            show_page_limits: p.pcb_display_show_page_borders,
            ratsnest_thickness: if self.tour.is_some() { p.pcb_display_ratsnest_thickness.max(TOUR_RATSNEST_THICKNESS) } else { p.pcb_display_ratsnest_thickness },
            pad_keyline: self.tour.is_some(),
            legible_labels: !self.appearance.exact_labels,
            printing: false,
            plotting: false,
        }
    }

    pub fn footprint_display_options(&self) -> DisplayOptions {
        let f = &self.ui.footprint_editor;
        DisplayOptions {
            pad_fill: f.pcb_display_pad_fill,
            graphics_fill: f.pcb_display_graphics_fill,
            text_fill: f.pcb_display_text_fill,
            pad_numbers: f.pcb_display_pad_numbers,
            ..DisplayOptions::default()
        }
    }

    pub fn apply_board_display(&mut self) {
        if !self.display_later() {
            self.finish_board_rebuild();
            let options = self.board_display_options();
            if let (Some(pcb), Some((_, board))) = (self.pcb.as_mut(), self.engine.as_ref().and_then(|e| e.design().board.as_ref())) {
                pcb.display(&mut self.canvases[BOARD].scene, board, options);
            }
        }
        let options = self.footprint_display_options();
        let editor = &mut self.footprint_editor;
        if let (Some(pcb), Some(board)) = (editor.pcb.as_mut(), editor.board.as_ref()) {
            pcb.display(&mut self.canvases[FOOTPRINT].scene, board, options);
        }
        self.emphasize();
    }

    pub fn toggle_ratsnest(&mut self) {
        let shown = !self.ui.pcbnew.pcb_display_ratsnest_global;
        self.set_global_ratsnest(shown);
    }

    pub(crate) fn set_global_ratsnest(&mut self, shown: bool) {
        if self.tour.is_some() {
            return;
        }
        self.ui.pcbnew.pcb_display_ratsnest_global = shown;
        save_app_settings(new_pcbnew_settings, &self.ui.pcbnew);
        self.appearance.set_visible(LAYER_RATSNEST, shown);
        self.show_appearance();
    }

    pub fn cycle_ratsnest_mode(&mut self) {
        if self.ui.view != View::Board {
            return;
        }
        let rules = ratsnest::cycle(ratsnest::Rules { global: self.ui.pcbnew.pcb_display_ratsnest_global, mode: self.appearance.ratsnest_mode, curved: self.ui.pcbnew.pcb_display_ratsnest_curved });
        self.appearance.ratsnest_mode = rules.mode;
        self.set_global_ratsnest(rules.global);
    }

    pub fn toggle_curved_ratsnest(&mut self) {
        let p = &mut self.ui.pcbnew;
        p.pcb_display_ratsnest_curved = !p.pcb_display_ratsnest_curved;
        save_app_settings(new_pcbnew_settings, &self.ui.pcbnew);
        self.show_appearance();
    }

    pub fn refresh_net_colors(&mut self) {
        if self.pcb.is_none() || self.engine.as_ref().is_none_or(|engine| engine.design().board.is_none()) {
            return;
        }
        let (mode, colors) = self.board_net_colors();
        let Some(pcb) = self.pcb.as_mut() else { return };
        let board = pcb.board().clone();
        pcb.set_net_colors(&mut self.canvases[BOARD].scene, &board, mode, colors);
    }

    pub(crate) fn board_net_colors(&mut self) -> (ratsnest::NetColorMode, HashMap<i32, [f32; 4]>) {
        let mode = self.appearance.net_color_mode;
        let colors = match &self.engine {
            Some(engine) if mode != ratsnest::NetColorMode::Off => net_colors(engine, &mut self.net_colors),
            _ => HashMap::new(),
        };
        (mode, colors)
    }

    pub fn cycle_net_color_mode(&mut self) {
        if self.ui.view != View::Board {
            return;
        }
        self.appearance.net_color_mode = self.appearance.net_color_mode.cycle();
        if !self.board_view_after_rebuild() && !self.restyle_later() {
            self.refresh_net_colors();
        }
        self.say(Kind::Mode, "Net color mode", self.appearance.net_color_mode.name());
    }

    pub fn net_in_ratsnest(&mut self, hide: bool) {
        let Some(pcb) = &self.pcb else { return };
        let nets = pcb.selection_nets(pcb.board(), &self.selected);
        for net in self.doc.nets.iter().filter(|net| net.code > 0 && nets.contains(&net.code)) {
            if hide {
                self.appearance.hidden_nets.insert(net.name.clone());
            } else {
                self.appearance.hidden_nets.remove(&net.name);
            }
        }
        self.show_appearance();
    }

    pub fn local_ratsnest_click(&mut self, ids: &[kelvin_engine::kiid::Kiid]) {
        if let Some(pcb) = self.pcb.as_mut() {
            let board = pcb.board().clone();
            pcb.toggle_local_ratsnest(&mut self.canvases[BOARD].scene, &board, ids);
        }
    }

    pub fn local_ratsnest_end(&mut self) {
        if let Some(pcb) = self.pcb.as_mut() {
            pcb.end_local_ratsnest(&mut self.canvases[BOARD].scene);
        }
    }

    pub fn display_mode(&mut self, action: Action) {
        let in_footprint = self.ui.view == View::Footprint;
        let zone = match action {
            Action::ZoneFilled => Some(ZoneDisplayMode::ShowFilled),
            Action::ZoneOutline => Some(ZoneDisplayMode::ShowZoneOutline),
            Action::ZoneFractured => Some(ZoneDisplayMode::ShowFractureBorders),
            Action::ZoneTriangulated => Some(ZoneDisplayMode::ShowTriangulation),
            Action::ZoneToggle => Some(if self.appearance.zone_display == ZoneDisplayMode::ShowFilled { ZoneDisplayMode::ShowZoneOutline } else { ZoneDisplayMode::ShowFilled }),
            _ => None,
        };
        if let Some(mode) = zone {
            if in_footprint {
                return;
            }
            self.appearance.zone_display = mode;
        } else if in_footprint {
            let f = &mut self.ui.footprint_editor;
            let flag = match action {
                Action::SketchPads => &mut f.pcb_display_pad_fill,
                Action::SketchGraphics => &mut f.pcb_display_graphics_fill,
                Action::SketchText => &mut f.pcb_display_text_fill,
                Action::ShowPadNumbers => &mut f.pcb_display_pad_numbers,
                _ => return,
            };
            *flag = !*flag;
            save_app_settings(new_footprint_editor_settings, &self.ui.footprint_editor);
        } else {
            let p = &mut self.ui.pcbnew;
            let flag = match action {
                Action::SketchPads => &mut p.pcb_display_pad_fill,
                Action::SketchVias => &mut p.pcb_display_via_fill,
                Action::SketchTracks => &mut p.pcb_display_track_fill,
                Action::SketchGraphics => &mut p.pcb_display_graphics_fill,
                Action::SketchText => &mut p.pcb_display_text_fill,
                Action::ShowPadNumbers => &mut p.pcb_display_pad_numbers,
                _ => return,
            };
            *flag = !*flag;
            save_app_settings(new_pcbnew_settings, &self.ui.pcbnew);
        }
        self.apply_board_display();
    }

    pub fn angle_snap_mode(&self) -> i32 {
        if self.ui.view == View::Footprint { self.ui.footprint_editor.editing_fp_angle_snap_mode } else { self.ui.pcbnew.editing_pcb_angle_snap_mode }
    }

    pub fn change_angle_snap_mode(&mut self, action: Action) {
        let mode = match action {
            Action::BoardLineModeFree => 0,
            Action::BoardLineMode45 => 1,
            Action::BoardLineMode90 => 2,
            _ => (self.angle_snap_mode() + 1) % 3,
        };
        if self.ui.view == View::Footprint {
            self.ui.footprint_editor.editing_fp_angle_snap_mode = mode;
            save_app_settings(new_footprint_editor_settings, &self.ui.footprint_editor);
        } else {
            self.ui.pcbnew.editing_pcb_angle_snap_mode = mode;
            save_app_settings(new_pcbnew_settings, &self.ui.pcbnew);
        }
        super::tools::set_angle_snap_mode(self, mode);
    }

    pub fn snap_all_layers(&self) -> bool {
        if self.ui.view == View::Footprint { self.ui.footprint_editor.editing_magnetic_all_layers } else { self.ui.pcbnew.editing_magnetic_all_layers }
    }

    pub fn change_snap_mode(&mut self, action: Action) {
        let all = match action {
            Action::MagneticSnapActiveLayer => false,
            Action::MagneticSnapAllLayers => true,
            _ => !self.snap_all_layers(),
        };
        if self.ui.view == View::Footprint {
            self.ui.footprint_editor.editing_magnetic_all_layers = all;
            save_app_settings(new_footprint_editor_settings, &self.ui.footprint_editor);
        } else {
            self.ui.pcbnew.editing_magnetic_all_layers = all;
            save_app_settings(new_pcbnew_settings, &self.ui.pcbnew);
        }
    }

    pub fn board_display_checked(&self, action: Action) -> Option<bool> {
        let p = &self.ui.pcbnew;
        let f = &self.ui.footprint_editor;
        let in_footprint = self.ui.view == View::Footprint;
        let zone = self.appearance.zone_display;
        Some(match action {
            Action::SketchPads => !if in_footprint { f.pcb_display_pad_fill } else { p.pcb_display_pad_fill },
            Action::SketchGraphics => !if in_footprint { f.pcb_display_graphics_fill } else { p.pcb_display_graphics_fill },
            Action::SketchText => !if in_footprint { f.pcb_display_text_fill } else { p.pcb_display_text_fill },
            Action::ShowPadNumbers => {
                if in_footprint {
                    f.pcb_display_pad_numbers
                } else {
                    p.pcb_display_pad_numbers
                }
            }
            Action::BoardLineModeFree => self.angle_snap_mode() == 0,
            Action::BoardLineMode45 => self.angle_snap_mode() == 1,
            Action::BoardLineMode90 => self.angle_snap_mode() == 2,
            Action::SketchVias => !p.pcb_display_via_fill,
            Action::SketchTracks => !p.pcb_display_track_fill,
            Action::ZoneFilled => zone == ZoneDisplayMode::ShowFilled,
            Action::ZoneOutline => zone == ZoneDisplayMode::ShowZoneOutline,
            Action::ZoneFractured => zone == ZoneDisplayMode::ShowFractureBorders,
            Action::ZoneTriangulated => zone == ZoneDisplayMode::ShowTriangulation,
            _ => return None,
        })
    }

    pub fn change_track_layer(&mut self, delta: isize) {
        if self.ui.view != View::Board || super::tools::routing_tool(self) {
            return;
        }
        let tracks: Vec<String> = {
            let Some(engine) = self.engine.as_ref() else { return };
            let board = engine.design().pcb();
            let shown = self.shown_selection();
            board.tracks.iter().filter_map(|track| match track {
                kelvin_engine::pcb::track::BoardTrack::Track(track) if shown.contains(&track.uuid) => Some(track.uuid.to_string()),
                _ => None,
            }).collect()
        };
        let before = self.doc.active_layer;
        self.step_layer(delta);
        if self.doc.active_layer == before {
            return;
        }
        self.show_layers();
        let layer = kelvin_engine::pcb::layer::PcbLayerId(i32::from(self.doc.active_layer.0)).standard_name();
        if !tracks.is_empty() {
            self.run_command("board_item.set_track_via_properties", serde_json::json!({ "selection": tracks, "layer": layer }));
        }
    }

    pub fn drag_ratsnest_scene(&mut self) {
        self.ratsnest_scene(false);
        self.await_connected();
        self.ui.pcbnew.pcb_display_ratsnest_curved = false;
        let Some(footprint) = self.board().and_then(|board| board.footprints.iter().max_by_key(|footprint| footprint.pads.len()).map(|footprint| (footprint.uuid, footprint.pos))) else { return };
        self.set_selection(std::iter::once(footprint.0).collect());
        self.ui.pointer = Some(super::tools::screen(self, footprint.1));
        self.run(Action::DragTrack45);
        let target = super::tools::screen(self, footprint.1 + kelvin_engine::geom::V2::new(9_000_000, 5_000_000));
        super::tools::moved(self, target, &mut rune::Tx::default());
    }

    pub fn net_colors_scene(&mut self) {
        self.ratsnest_scene(false);
        self.assign_net_colors(false);
    }

    pub fn net_colors_highlight_scene(&mut self) {
        self.net_colors_scene();
        let code = self.board().and_then(|board| board.footprints.iter().flat_map(|footprint| footprint.pads.iter()).map(|pad| pad.net).find(|&net| net > 0));
        self.set_net(code);
    }

    pub fn net_colors_all_scene(&mut self) {
        self.set_view(View::Board);
        self.appearance.net_color_mode = ratsnest::NetColorMode::All;
        self.assign_net_colors(false);
    }

    pub fn net_colors_many_scene(&mut self) {
        self.set_view(View::Board);
        self.appearance.net_color_mode = ratsnest::NetColorMode::All;
        self.assign_net_colors(true);
    }

    pub fn net_colors_shape_scene(&mut self) {
        self.set_view(View::Board);
        let Some(board) = self.board() else { return };
        let Some((net, at)) = board.footprints.iter().flat_map(|footprint| &footprint.pads).find(|pad| pad.net > 0).map(|pad| (pad.net, pad.pos)) else { return };
        let Some(name) = self.doc.nets.iter().find(|row| row.code == net).map(|row| row.name.clone()) else { return };
        let layer = self.doc.layer(self.doc.active_layer).map(|row| row.name.clone()).unwrap_or_default();
        let to = [i64::from(at.x) + 6_000_000, i64::from(at.y)];
        self.run_command("board.add_line", serde_json::json!({ "layer": layer, "start": [at.x, at.y], "end": to, "width": 800_000 }));
        if let Some(line) = std::mem::take(&mut self.last_added).into_iter().next() {
            self.run_command("item.set", serde_json::json!({ "id": line.to_string(), "property": "Net", "value": name }));
            self.set_selection([line].into_iter().collect());
            self.zoom_to_selection(false);
            self.set_selection(Default::default());
        }
        self.appearance.net_color_mode = ratsnest::NetColorMode::All;
        self.assign_net_colors(false);
    }

    fn assign_net_colors(&mut self, distinct: bool) {
        const PALETTE: [&str; 6] = ["rgb(230, 60, 60)", "rgb(60, 180, 90)", "rgb(70, 130, 240)", "rgb(240, 180, 40)", "rgb(190, 90, 220)", "rgb(40, 200, 210)"];
        let color = |at: usize| -> String {
            if !distinct {
                return PALETTE[at % PALETTE.len()].to_owned();
            }
            let hue = (at as f64 * 0.618_033_988_75).fract() * 6.0;
            let channel = |shift: f64| ((((hue + shift) % 6.0 - 3.0).abs() - 1.0).clamp(0.0, 1.0) * 0.75 + 0.25) * 255.0;
            format!("rgb({}, {}, {})", channel(0.0).round(), channel(4.0).round(), channel(2.0).round())
        };
        let colors: serde_json::Map<String, serde_json::Value> =
            self.doc.nets.iter().filter(|net| net.code > 0 && !net.name.is_empty()).enumerate().map(|(at, net)| (net.name.clone(), color(at).into())).collect();
        if let Some(project) = self.engine.as_mut().and_then(|engine| engine.project.as_mut()) {
            project.file.set("net_settings.net_colors", serde_json::Value::Object(colors));
        }
        self.refresh_net_colors();
    }

    pub fn ratsnest_scene(&mut self, local: bool) {
        self.set_view(View::Board);
        let Some(board) = self.board() else { return };
        let ids: Vec<String> = board.tracks.iter().map(|track| track.uuid().to_string()).collect();
        let footprint = board.footprints.iter().max_by_key(|footprint| footprint.pads.len()).map(|footprint| footprint.uuid);
        self.run_command("item.delete", serde_json::json!({ "ids": ids }));
        self.ui.pcbnew.pcb_display_ratsnest_curved = !local;
        self.ui.pcbnew.pcb_display_ratsnest_global = !local;
        self.appearance.set_visible(LAYER_RATSNEST, !local);
        self.show_appearance();
        if let Some(footprint) = footprint.filter(|_| local) {
            self.local_ratsnest_click(&[footprint]);
        }
    }
}

pub fn force_show_fields_scene(s: &mut State, on: bool) {
    use kelvin_engine::pcb::text::FieldId;
    use kelvin_engine::settings::layer_ids::{LAYER_FP_REFERENCES, LAYER_FP_VALUES};
    s.set_view(View::Board);
    let Some((id, low, high)) = s.board().and_then(|b| {
        let fp = b.footprints.iter().find(|fp| fp.pads.len() >= 6 && fp.fields.iter().any(|f| f.id == FieldId::Reference && f.text.base.visible))?;
        Some((fp.uuid, V2::new(fp.pos.x - 9_000_000, fp.pos.y - 7_000_000), V2::new(fp.pos.x + 9_000_000, fp.pos.y + 7_000_000)))
    }) else { return };
    s.ui.pcbnew.pcb_display_force_show_fields_when_fp_selected = on;
    s.appearance.set_visible(LAYER_FP_REFERENCES, false);
    s.appearance.set_visible(LAYER_FP_VALUES, false);
    s.show_appearance();
    s.apply_board_display();
    s.set_selection(std::collections::HashSet::from([id]));
    s.zoom_to_area(low, high);
}

pub fn via_color_scene(s: &mut State, on: bool) {
    s.set_view(View::Board);
    let Some((low, high)) = s.board().and_then(|b| {
        use kelvin_engine::pcb::track::{BoardTrack, ViaType};
        let via = b.tracks.iter().find_map(|track| match track {
            BoardTrack::Via(via) if via.via_type == ViaType::Through => Some(via.pos),
            _ => None,
        })?;
        let pad = b.footprints.iter().flat_map(|fp| &fp.pads)
            .filter(|pad| pad.attribute == kelvin_engine::pcb::pad::PadAttrib::Pth)
            .min_by_key(|pad| pad.pos.squared_distance(via))?.pos;
        let margin = V2::new(5_000_000, 5_000_000);
        Some((V2::new(via.x.min(pad.x), via.y.min(pad.y)) - margin, V2::new(via.x.max(pad.x), via.y.max(pad.y)) + margin))
    }) else { return };
    s.ui.pcbnew.pcb_display_pad_use_via_color_for_normal_th_padstacks = on;
    s.apply_board_display();
    s.zoom_to_area(low, high);
}

