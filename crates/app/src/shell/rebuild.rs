use super::*;

impl State {
    pub(super) fn take_connected(&mut self) -> bool {
        let Some(result) = &self.connecting else { return false };
        let received = if self.loads_wait { result.recv().map_err(|_| TryRecvError::Disconnected) } else { result.try_recv() };
        let connected = match received {
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => None,
            Ok(connected) => Some(connected),
        };
        self.connecting = None;
        self.withdraw_typed_place();
        let rules = self.ratsnest_rules();
        let (Some(connected), Some(pcb)) = (connected, self.pcb.as_mut()) else { return false };
        if !pcb.holds_board(&connected.board) {
            return false;
        }
        let board = connected.board.clone();
        pcb.set_ratsnest_rules(&mut self.canvases[BOARD].scene, rules);
        pcb.connect(&mut self.canvases[BOARD].scene, &board, connected);
        self.refresh_net_colors();
        true
    }

    pub(super) fn await_connected(&mut self) {
        while self.connecting.is_some() {
            self.take_connected();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    pub(super) fn ratsnest_rules(&self) -> ratsnest::Rules {
        ratsnest::Rules { global: self.ui.pcbnew.pcb_display_ratsnest_global, mode: self.appearance.ratsnest_mode, curved: self.ui.pcbnew.pcb_display_ratsnest_curved }
    }

    pub(crate) fn rebuilding_board(&self) -> bool {
        self.rebuilding.is_some()
    }

    pub(super) fn take_rebuilt(&mut self) -> bool {
        let Some((done, since)) = &self.rebuilding else { return false };
        let received = match (rune::is_headless(), self.ui.now >= since + HEADLESS_REBUILD_WAIT) {
            (true, false) => return false,
            (true, true) => {
                let started = std::time::Instant::now();
                let received = done.recv().map_err(|_| TryRecvError::Disconnected);
                eprintln!("kelvin: headless rebuild wait {:.3} ms at {:.3} ms", started.elapsed().as_secs_f64() * 1000.0, self.ui.now * 1000.0);
                received
            }
            (false, _) => done.try_recv(),
        };
        match received {
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.rebuilding = None;
                self.board_waiting = None;
                self.rebuild_board(BoardChange::Whole);
                true
            }
            Ok(built) => {
                self.rebuilding = None;
                self.install_board(built);
                true
            }
        }
    }

    pub(crate) fn finish_board_rebuild(&mut self) {
        loop {
            if let Some((done, _)) = self.rebuilding.take() {
                match done.recv() {
                    Ok(built) => self.install_board(built),
                    Err(_) => {
                        self.board_waiting = None;
                        self.rebuild_board(BoardChange::Whole);
                    }
                }
            }
            match self.board_waiting.take() {
                Some(change) => self.rebuild_board(change),
                None if self.rebuilding.is_none() => return,
                None => {}
            }
        }
    }

    pub(super) fn install_board(&mut self, (pcb, mut scene): (Pcb, Scene)) {
        self.withdraw_typed_place();
        let canvas = &mut self.canvases[BOARD].scene;
        scene.inherit_upload(std::mem::replace(canvas, Scene::new([0.0; 3])));
        *canvas = scene;
        let awaited = self.board_awaits_rebuild();
        drop_later(self.pcb.replace(Box::new(pcb)));
        self.read_layer_alphas();
        self.mark_board();
        self.emphasize();
        if awaited && !self.selected.is_empty() {
            self.doc.selection = self.describe_selection();
            self.sync_inspector_drafts();
        }
        let codes = self.hidden_net_codes();
        if let Some(pcb) = self.pcb.as_mut() {
            pcb.hide_nets(&mut self.canvases[BOARD].scene, codes);
        }
        let replay = self.board_view_replay && self.board_waiting.is_none();
        if replay {
            self.board_view_replay = false;
        }
        if !(replay && self.restyle_later()) {
            self.refresh_net_colors();
            if replay {
                self.show_layers();
                self.show_appearance();
            }
        }
        if let Some(change) = self.board_waiting.take() {
            self.rebuild_board(change);
        }
        let settled = self.rebuilding.is_none();
        tools::route::board_installed(self, settled);
    }

    pub(crate) fn refresh(&mut self, board: BoardChange) {
        self.refresh_parts(board, true);
    }

    pub(crate) fn refresh_after(&mut self, diff: &Diff) {
        let board = self.board_change(diff);
        let sheets = !self.leaves_sheets(diff);
        self.refresh_parts(board, sheets);
    }

    pub(super) fn sheet_alone(&self, diff: &Diff) -> bool {
        self.board_change(diff) == BoardChange::None && !self.leaves_sheets(diff)
    }

    pub(super) fn refresh_sheet_alone(&mut self) {
        self.refresh_parts(BoardChange::None, true);
    }

    pub(super) fn leaves_sheets(&self, diff: &Diff) -> bool {
        self.engine.as_ref().is_some_and(|engine| leaves_sheets(engine, diff))
    }

    pub(super) fn refresh_parts(&mut self, board: BoardChange, sheets: bool) {
        self.finish_edit();
        self.sheet_waits &= !sheets;
        tools::route::put_back(self);
        let mut rebuild = None;
        let mut documents = Some(move |s: &mut State| s.refresh_documents(sheets));
        if board != BoardChange::None {
            rebuild = self.prepare_board_rebuild_beside(board, &mut documents);
            self.viewer3d.board_changed();
            tools::autoroute_follow_board(self);
            if workspace::split::shows(self, View::Board3d) && self.ui.pcbnew.pcb_display_live_3d_refresh {
                self.start_3d_build(false);
            }
        }
        let refreshed = match documents.take() {
            Some(documents) => documents(self),
            None => self.engine.is_some(),
        };
        if !refreshed {
            return;
        }
        if sheets {
            self.rebuild_sheet();
        }
        self.rebuild_footprint(false);
        self.rebuild_symbol(false);
        self.reselect_existing();
        self.sync_check_settings();
        net_navigator::refresh(self);
        net_inspector::refresh(self);
        search_pane::refresh(self);
        if let Some(job) = rebuild {
            self.start_board_rebuild(job);
        }
        self.returned = None;
    }

    pub(super) fn refresh_documents(&mut self, sheets: bool) -> bool {
        if let Some(returned) = self.returned.as_mut().filter(|returned| returned.sheet.is_some() == sheets)
            && let Some(built) = returned.document.take()
        {
            if let (Some(sheet), Some(old)) = (returned.sheet.as_mut(), self.sheets.as_mut()) {
                std::mem::swap(old, &mut sheet.sheets);
            }
            self.adopt_document(built);
            return true;
        }
        let Some(engine) = &self.engine else { return false };
        if let (true, Some(schematic), Some(old)) = (sheets, engine.design().schematic.as_ref(), self.sheets.as_mut()) {
            *old = fresh_sheets(old, schematic, engine.project.as_ref());
        }
        let paths = self.sheet_paths();
        let (components, nets) = if sheets { (Vec::new(), Vec::new()) } else { (std::mem::take(&mut self.doc.components), std::mem::take(&mut self.doc.nets)) };
        let built = built_document(engine, &paths, self.doc_board.as_deref().filter(|_| !sheets), components, nets, &mut self.net_classes);
        self.adopt_document(built);
        true
    }

    pub(super) fn adopt_document(&mut self, (mut doc, board_now): (Document, Option<std::sync::Arc<kelvin_engine::pcb::board::Board>>)) {
        self.doc_board = board_now;
        for layer in &mut doc.layers {
            if let Some(old) = self.doc.layer(layer.id) {
                layer.visible = old.visible;
                layer.opacity = old.opacity;
            }
        }
        doc.active_layer = self.doc.active_layer;
        doc.cursor = self.doc.cursor;
        doc.agent = std::mem::take(&mut self.doc.agent);
        doc.violations = std::mem::take(&mut self.doc.violations);
        doc.selection = self.doc.selection.take();
        self.doc = doc;
    }

    pub(super) fn rebuild_board(&mut self, change: BoardChange) {
        if let Some(job) = self.prepare_board_rebuild(change) {
            self.start_board_rebuild(job);
        }
    }

    pub(super) fn start_board_rebuild(&mut self, job: Rebuild) {
        self.rebuilding = Some((spawn_rebuild(job, self.waker.clone()), self.ui.now));
        if let Some(engine) = &self.engine {
            engine.prepare_board_lookups_later();
        }
    }

    pub(super) fn prepare_board_rebuild(&mut self, change: BoardChange) -> Option<Rebuild> {
        self.prepare_board_rebuild_beside(change, &mut None::<fn(&mut State) -> bool>)
    }

    pub(super) fn prepare_board_rebuild_beside(&mut self, change: BoardChange, beside: &mut Option<impl FnOnce(&mut State) -> bool>) -> Option<Rebuild> {
        let in_background = self.waker.is_some() && self.first_frame && (!tools::any_active(self) || tools::route::rebuilds_beside(self));
        if in_background && self.rebuilding.is_some() {
            self.board_waiting = Some(self.board_waiting.take().unwrap_or(BoardChange::None).and(change));
            return None;
        }
        self.finish_board_rebuild(); self.xray_unpaint(); self.withdraw_typed_place();
        let board = &self.ghost_board().or_else(|| self.engine.as_ref().and_then(|e| e.design().board.as_ref()).map(|(_, board)| board.clone()))?;
        let (drawing_sheet, file_name) = self.engine.as_ref().map(pcb::board_page_source).unwrap_or_default();
        let a = &self.appearance;
        let visibility = Visibility { layers: visible_layers(&self.doc.layers), hidden_elements: a.hidden.iter().copied().filter(|&layer| layer != kelvin_engine::settings::layer_ids::LAYER_RATSNEST).collect() };
        let active_layer = i32::from(self.doc.active_layer.0);
        let view = ViewOptions { visibility, active_layer, palette: self.ui.layer_colors.board(self.theme.c.appearance), high_contrast: a.high_contrast, flipped: a.flipped, display: self.board_display_options(), opacity: a.opacities(), hi_contrast_factor: 1.0 - self.ui.common.appearance_hicontrast_dimming_factor, theme: self.board_theme(), drawing_sheet, file_name, stepped_alphas: self.pcb.as_ref().map(|pcb| pcb.stepped_alphas()).unwrap_or_default(), ..ViewOptions::default() };
        let rules = self.ratsnest_rules();
        let hidden_nets = self.hidden_net_codes();
        let emphasis = self.board_emphasis();
        if in_background {
            let board = board.clone();
            let carried = self.returned.as_mut().and_then(|returned| returned.carried.take()).filter(|carried| carried.change == change && std::sync::Arc::ptr_eq(&carried.board, &board));
            let mut connected = None;
            let carry = match carried {
                Some(carried) => {
                    if let Some(beside) = beside.take() {
                        beside(self);
                    }
                    connected = carried.connected;
                    carried.carry
                }
                None => {
                    let mut scene = std::mem::replace(&mut self.canvases[BOARD].scene, Scene::new([0.0; 3]));
                    let pcb = self.pcb.take();
                    let (pcb, carry) = std::thread::scope(|scope| {
                        let carrying = scope.spawn(|| carry_over(pcb, &mut scene, &board, &change, |_, _| {}));
                        if let Some(beside) = beside.take() {
                            beside(self);
                        }
                        carrying.join().expect("the carry of the shown board ends")
                    });
                    self.pcb = pcb;
                    self.canvases[BOARD].scene = scene;
                    carry
                }
            };
            let canvas = &mut self.canvases[BOARD];
            let job = Rebuild { snapshot: board, view, viewport: canvas.viewport(), carry, connected, rules, hidden_nets, emphasis, uploaded: canvas.scene.clone(), stager: canvas.stager.clone() };
            self.connecting = None;
            return Some(job);
        }
        let canvas = &mut self.canvases[BOARD];
        let carried = match (change, self.pcb.take()) {
            (BoardChange::Items(ids), Some(mut old)) => {
                let carry = old.carry(board, &ids, &mut canvas.scene).unwrap_or_else(|| old.hand_over(&mut canvas.scene, board, &ids));
                drop_later(old);
                Some(carry)
            }
            (_, old) => {
                drop_later(old);
                None
            }
        };
        let (mut pcb, mut scene) = Pcb::rebuilt(board, view, canvas.viewport(), carried);
        pcb.hide_nets(&mut scene, hidden_nets);
        drop_later(std::mem::replace(&mut canvas.scene, scene));
        self.pcb = Some(Box::new(pcb));
        self.connecting = Some(spawn_connectivity(board.clone(), self.waker.clone()));
        if let Some(engine) = &self.engine {
            engine.prepare_board_lookups_later();
        }
        self.read_layer_alphas();
        self.mark_board(); self.xray_paint(); self.crosstalk_refresh(); super::signals::follow(self);
        None
    }

    pub(super) fn board_change(&self, diff: &Diff) -> BoardChange {
        self.engine.as_ref().map_or(BoardChange::None, |engine| board_change(engine, diff))
    }

    pub(super) fn sheet_paths(&self) -> Vec<String> {
        self.sheets.as_ref().map(|s| s.entries.iter().map(|e| e.path.clone()).collect()).unwrap_or_default()
    }

    pub(crate) fn rebuild_sheet(&mut self) {
        let mut displaced = false;
        if let Some(sheets) = self.sheets.as_mut() {
            sheets.forget_visits();
            displaced = std::mem::take(&mut sheets.displaced);
        }
        if displaced {
            self.restore_sheet_view();
        }
        self.paint_sheet();
    }

    pub(super) fn paint_sheet(&mut self) {
        if self.ghost() {
            return;
        }
        let (Some(engine), Some(sheets)) = (&self.engine, self.sheets.as_mut()) else { return };
        if engine.design().schematic.is_none() {
            return;
        }
        let zoom = self.canvases[SHEET].points_per_nm;
        sheets.pixels_per_point = self.canvases[SHEET].pixels_per_point;
        let prepared = self.returned.as_mut().and_then(|returned| returned.sheet.as_mut()).filter(|sheet| sheet.zoom == zoom).and_then(|sheet| sheet.scene.take());
        self.canvases[SHEET].scene = match prepared {
            Some(scene) => scene,
            None => sheet_scene(sheets, engine.design(), engine.project.as_ref(), zoom, sheet_colors(self.ui.layer_colors, &self.theme.c, self.ui.user_theme.as_deref()), &self.ui.eeschema),
        };
        self.emphasize();
    }
}

pub(super) fn leaves_sheets(engine: &Engine, diff: &Diff) -> bool {
    let design = engine.design();
    let kept: Vec<String> = design.documents().into_iter().filter(|doc| matches!(doc, DocId::Board | DocId::Footprint(_))).map(|doc| design.name(doc)).collect();
    diff.added.iter().chain(&diff.removed).chain(&diff.modified).all(|change| kept.contains(&change.document))
}

pub(super) fn board_change(engine: &Engine, diff: &Diff) -> BoardChange {
    let design = engine.design();
    let Some(_) = &design.board else { return BoardChange::None };
    let name = design.name(DocId::Board);
    let project = engine.project.as_ref().and_then(|project| project.path.file_name()).map(|name| name.to_string_lossy().into_owned());
    let all = || diff.added.iter().chain(&diff.removed).chain(&diff.modified);
    if !all().any(|change| change.document == name || project.as_deref() == Some(change.document.as_str())) {
        return BoardChange::None;
    }
    if project.as_deref().is_some_and(|project| all().any(|change| change.document == project)) {
        return BoardChange::Whole;
    }
    let ids: Option<Vec<Kiid>> = all().filter(|change| change.document == name).map(|change| Kiid::parse(&change.id)).collect();
    ids.map_or(BoardChange::Whole, BoardChange::Items)
}

pub(super) fn built_document(engine: &Engine, paths: &[String], shown: Option<&kelvin_engine::pcb::board::Board>, components: Vec<model::ComponentEntry>, nets: Vec<model::NetEntry>, classes: &mut Option<model::NetClassCache>) -> (Document, Option<std::sync::Arc<kelvin_engine::pcb::board::Board>>) {
    let board_now = engine.design().board_snapshot();
    let (kept, kept_nets) = match (shown, &board_now) {
        (Some(old), Some(new)) => (model::kept_components(old, new, components), model::kept_nets(old, new, nets)),
        _ => (None, None),
    };
    (Document::from_engine_keeping(engine, paths, kept, kept_nets, classes), board_now)
}

pub(super) fn fresh_sheets(old: &mut Sheets, schematic: &kelvin_engine::sch::hierarchy::Schematic, project: Option<&kelvin_engine::project::Project>) -> Sheets {
    let mut fresh = Sheets::new(schematic, project);
    let path = &old.entries[old.current].path;
    let kept = fresh.entries.iter().position(|e| e.path == *path);
    fresh.current = kept.unwrap_or(0);
    fresh.displaced = old.displaced || kept.is_none();
    if fresh.entries == old.entries {
        fresh.back = std::mem::take(&mut old.back);
        fresh.forward = std::mem::take(&mut old.forward);
    }
    fresh.markers = std::mem::take(&mut old.markers);
    fresh.status_text = old.status_text.take();
    fresh.bus_members = old.bus_members;
    fresh.views = std::mem::take(&mut old.views);
    fresh.pixels_per_point = old.pixels_per_point;
    fresh.highlight(schematic, std::mem::take(&mut old.highlighted));
    fresh.set_operating_points(schematic, std::mem::take(&mut old.op_values));
    fresh
}

pub(super) fn sheet_scene(sheets: &mut Sheets, design: &kelvin_engine::core::Design, project: Option<&kelvin_engine::project::Project>, zoom: f64, colors: Vec<(i32, Color4d)>, eeschema: &EeschemaSettings) -> Scene {
    sheets.zoom = zoom;
    let file = project.and_then(|project| project.schematic_drawing_sheet_file.clone());
    if file != sheets.drawing_sheet_file {
        sheets.drawing_sheet = design.drawing_sheet.clone();
        sheets.drawing_sheet_file = file;
    }
    sheets.build(design, colors, eeschema)
}

pub(super) fn carry_over(mut pcb: Option<Box<Pcb>>, scene: &mut Scene, board: &std::sync::Arc<kelvin_engine::pcb::board::Board>, change: &BoardChange, carried: impl FnOnce(&mut Pcb, &mut Scene)) -> (Option<Box<Pcb>>, Option<pcb::Carry>) {
    if let Some(old) = &pcb {
        old.stop_fill();
    }
    let carry = match (change, pcb.as_mut()) {
        (BoardChange::Items(ids), Some(old)) => old.carry(board, ids, scene),
        _ => None,
    };
    match (carry, pcb) {
        (Some(carry), mut old) => {
            if let Some(shown) = old.as_mut() {
                carried(shown, scene);
            }
            (old, Some(carry))
        }
        (None, Some(mut old)) => {
            let carry = match change {
                BoardChange::Items(ids) => Some(old.hand_over(scene, board, ids)),
                _ => {
                    old.hide_removed(scene, board);
                    None
                }
            };
            carried(&mut old, scene);
            drop_later(old);
            (None, carry)
        }
        (None, None) => (None, None),
    }
}
