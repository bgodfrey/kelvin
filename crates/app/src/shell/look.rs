use super::*;

pub(super) fn shown_color(c: &Color4d) -> Color {
    Color { r: color::srgb_decode(c.r as f32), g: color::srgb_decode(c.g as f32), b: color::srgb_decode(c.b as f32), a: c.a as f32 }
}

impl State {
    pub(crate) fn look(&self) -> Look {
        let viewport = self.canvases[BOARD].viewport();
        Look {
            appearance: self.theme.c.appearance,
            sheet_colors: sheet_colors(self.ui.layer_colors, &self.theme.c, self.ui.user_theme.as_deref()),
            palette: self.ui.layer_colors.board(self.theme.c.appearance),
            theme: self.board_theme(),
            viewport: if viewport[0] > 0.0 { viewport } else { DEFAULT_VIEWPORT },
            eeschema: (*self.ui.eeschema).clone(),
            display: self.board_display_options(),
            hi_contrast_factor: 1.0 - self.ui.common.appearance_hicontrast_dimming_factor,
            ratsnest_global: self.ui.pcbnew.pcb_display_ratsnest_global,
            ratsnest_curved: self.ui.pcbnew.pcb_display_ratsnest_curved,
        }
    }

    pub fn layer_changed(&mut self) {
        if matches!(self.tools.active, Some(tools::Active::Draw(_)))
            && let Some(row) = self.doc.layers.iter_mut().find(|row| row.id == self.doc.active_layer)
        {
            row.visible = true;
        }
        self.show_layers();
    }

    pub(crate) fn board_view_after_rebuild(&mut self) -> bool {
        self.board_view_replay |= self.rebuilding.is_some();
        self.rebuilding.is_some()
    }

    pub fn show_layers(&mut self) {
        if self.board_view_after_rebuild() || self.restyle_later() {
            return;
        }
        let theme = self.board_theme();
        let Some(pcb) = self.pcb.as_mut() else { return };
        let board = pcb.board().clone();
        let layers = visible_layers(&self.doc.layers);
        pcb.show(&mut self.canvases[BOARD].scene, &board, layers, i32::from(self.doc.active_layer.0), self.ui.layer_colors.board(self.theme.c.appearance), theme);
        self.read_layer_alphas();
    }

    pub(super) fn repaint_if_opened_in(&mut self, appearance: crate::theme::Appearance) {
        if appearance == self.theme.c.appearance {
            return;
        }
        self.canvases[BOARD].prepared = None;
        self.canvases[SHEET].prepared = None;
        self.show_layers();
        let colors = self.look();
        if let (Some(engine), Some(sheets)) = (&self.engine, self.sheets.as_mut())
            && engine.design().schematic.is_some()
        {
            self.canvases[SHEET].scene = sheets.build(engine.design(), colors.sheet_colors, &colors.eeschema);
            self.emphasize();
        }
    }

    pub(super) fn view_in_background(&self) -> bool {
        self.waker.is_some() && self.first_frame && !tools::any_active(self) && self.connecting.is_none() && self.rebuilding.is_none() && self.board_waiting.is_none() && self.pcb.is_some()
    }

    pub(crate) fn display_later(&mut self) -> bool {
        if !self.view_in_background() {
            return false;
        }
        let options = self.board_display_options();
        let Some(pcb) = self.pcb.as_deref() else { return false };
        let done = pcb::spawn_display(pcb.clone(), self.canvases[BOARD].scene.clone(), options, self.waker.clone());
        self.rebuilding = Some((done, self.ui.now));
        true
    }

    pub(crate) fn restyle_later(&mut self) -> bool {
        if !self.view_in_background() {
            return false;
        }
        let (net_color_mode, net_colors) = self.board_net_colors();
        let a = &self.appearance;
        let look = pcb::Look {
            layers: visible_layers(&self.doc.layers),
            active: i32::from(self.doc.active_layer.0),
            palette: self.ui.layer_colors.board(self.theme.c.appearance),
            theme: self.board_theme(),
            hidden: self.hidden_view_layers(),
            opacity: a.opacities(),
            mode: a.high_contrast,
            hi_contrast_factor: 1.0 - self.ui.common.appearance_hicontrast_dimming_factor,
            hidden_nets: self.hidden_net_codes(),
            rules: self.ratsnest_rules(),
            net_color_mode,
            net_colors,
        };
        let Some(pcb) = self.pcb.as_deref() else { return false };
        let scene = &self.canvases[BOARD].scene;
        let job = pcb::Restyle { pcb: pcb.clone(), scene: scene.clone(), uploaded: scene.clone(), look, stager: self.canvases[BOARD].stager.clone() };
        self.rebuilding = Some((pcb::spawn_restyle(job, self.waker.clone()), self.ui.now));
        true
    }

    pub(super) fn read_layer_alphas(&mut self) {
        let Some(pcb) = &self.pcb else { return };
        for row in &mut self.doc.layers {
            row.opacity = (pcb.layer_color(i32::from(row.id.0)).a * 100.0).round() as u8;
        }
    }

    pub fn layer_color(&self, id: LayerId) -> Color {
        let c = self.pcb.as_ref().map_or(Color4d::new(0.5, 0.5, 0.5, 1.0), |p| p.layer_color(i32::from(id.0)));
        shown_color(&c)
    }

    pub fn element_color(&self, layer: i32) -> Option<Color> {
        let pcb = self.pcb.as_ref().filter(|pcb| pcb.element_visible(layer))?;
        let c = pcb.layer_color(layer);
        Some(shown_color(&c))
    }

    pub(super) fn repaint_board_detail(&mut self) -> bool {
        if !workspace::split::shows(self, View::Board) {
            return false;
        }
        let Some(pcb) = self.pcb.as_mut() else { return false };
        let canvas = &mut self.canvases[BOARD];
        pcb.set_zoom(&mut canvas.scene, canvas.points_per_nm)
    }

    pub(super) fn repaint_sheet_detail(&mut self) -> bool {
        if !workspace::split::shows(self, View::Schematic) || self.sheet_ghost_shown() {
            return false;
        }
        let now = self.ui.now;
        let zoom = self.canvases[SHEET].points_per_nm;
        let scale = self.canvases[SHEET].pixels_per_point;
        let Some(sheets) = self.sheets.as_mut() else { return false };
        if (zoom / sheets.zoom_seen).ln().abs() > 1e-9 {
            sheets.zoom_seen = zoom;
            sheets.zoom_moved_at = now;
        }
        let first = sheets.zoom <= 0.0;
        let stale = first || scale != sheets.pixels_per_point || (zoom / sheets.zoom).ln().abs() >= sheets::REPAINT_ZOOM_STEP;
        if !stale || !self.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref()).is_some_and(|schematic| sheets.zoom_dependent(schematic)) {
            return false;
        }
        if !first && now - sheets.zoom_moved_at < sheets::ZOOM_SETTLE {
            return true;
        }
        self.paint_sheet();
        true
    }

    pub fn board_drawn(&self) -> bool {
        self.canvases[BOARD].scene.layer_count() > 0
    }
}
