use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use kelvin_engine::geom::V2;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::eeschema_settings::EeschemaSettings;
use kelvin_render::sch::{ItemHandles, SheetContext, SheetLayers};
use kelvin_render::{Handle, Scene};

use super::super::groups::Groups;
use super::super::{SHEET, State, View, sheet_scene};
use super::{Sheets, SubItem};
use crate::theme::schematic::sheet_colors;

const KEPT_PRIMITIVES: usize = 200_000;

#[derive(PartialEq)]
struct VisitKey {
    sheet: usize,
    revision: u64,
    painted_for: f64,
    colors: Vec<(i32, Color4d)>,
    cfg: EeschemaSettings,
}

struct Visit {
    key: VisitKey,
    scene: Scene,
    layers: SheetLayers,
    items: Vec<ItemHandles>,
    subs: Vec<SubItem>,
    owner: HashMap<u32, usize>,
    backgrounds: HashSet<Handle>,
    page_size: V2,
    groups: Groups,
}

#[derive(Default)]
pub(super) struct Visits {
    kept: Vec<Visit>,
    #[cfg(test)]
    pub(super) hits: usize,
}

impl Sheets {
    pub fn forget_visits(&mut self) {
        self.visits.kept.clear();
    }

    #[cfg(test)]
    pub fn revisits(&self) -> usize {
        self.visits.hits
    }

    fn keep_visit(&mut self, key: VisitKey, built: &Scene) {
        let (scene, layers) = self.layers.reissue(built);
        self.visits.kept.retain(|visit| visit.key.sheet != key.sheet);
        self.visits.kept.push(Visit {
            key,
            scene,
            layers,
            items: self.items.clone(),
            subs: self.subs.clone(),
            owner: self.owner.clone(),
            backgrounds: self.backgrounds.clone(),
            page_size: self.page_size,
            groups: self.groups.clone(),
        });
        let mut primitives = 0;
        let mut first = self.visits.kept.len();
        while first > 0 && primitives + self.visits.kept[first - 1].scene.primitive_count() <= KEPT_PRIMITIVES {
            first -= 1;
            primitives += self.visits.kept[first].scene.primitive_count();
        }
        self.visits.kept.drain(..first);
    }

    fn revisit(&mut self, key: &VisitKey, zoom: f64) -> Option<Scene> {
        let at = self.visits.kept.iter().position(|visit| visit.key == *key)?;
        let visit = self.visits.kept.remove(at);
        let (scene, layers) = visit.layers.reissue(&visit.scene);
        self.layers = layers;
        self.items = visit.items.clone();
        self.subs = visit.subs.clone();
        self.owner = visit.owner.clone();
        self.backgrounds = visit.backgrounds.clone();
        self.page_size = visit.page_size;
        self.groups = visit.groups.clone();
        self.zoom = zoom;
        self.visits.kept.push(visit);
        #[cfg(test)]
        {
            self.visits.hits += 1;
        }
        Some(scene)
    }
}

impl State {
    pub(in super::super) fn sheet_view(&self) -> Option<(PathBuf, ([f64; 2], f64))> {
        let canvas = &self.canvases[SHEET];
        let schematic = self.schematic()?;
        let screen = schematic.hierarchy.get(self.sheets.as_ref()?.current)?.screen;
        (canvas.viewport()[0] > 0.0).then(|| (schematic.screens[screen].file.clone(), canvas.destination()))
    }

    pub(in super::super) fn restore_sheet_view(&mut self) {
        let insets = self.panel_insets(View::Schematic);
        let (Some(engine), Some(sheets)) = (&self.engine, &self.sheets) else { return };
        let Some(schematic) = &engine.design().schematic else { return };
        let page = SheetContext::new(schematic, sheets.current, &sheets.settings.text_vars).page_size();
        let canvas = &mut self.canvases[SHEET];
        match sheets.views.get(&schematic.screens[schematic.hierarchy[sheets.current].screen].file) {
            Some(&view) => canvas.jump_to(view),
            None => canvas.fit(V2::ZERO, page, insets),
        }
    }

    pub(in super::super) fn arrive_at_sheet(&mut self) {
        let insets = self.panel_insets(View::Schematic);
        let ghost = self.ghost();
        let colors = sheet_colors(self.ui.layer_colors, &self.theme.c, self.ui.user_theme.as_deref());
        let (Some(engine), Some(sheets)) = (&self.engine, self.sheets.as_mut()) else { return };
        let Some(schematic) = &engine.design().schematic else { return };
        let page = SheetContext::new(schematic, sheets.current, &sheets.settings.text_vars).page_size();
        let canvas = &self.canvases[SHEET];
        let seen = sheets.views.get(&schematic.screens[schematic.hierarchy[sheets.current].screen].file).copied();
        let view = seen.or_else(|| (canvas.viewport()[0] > 0.0).then(|| canvas.framing(V2::ZERO, page, insets)));
        if !ghost {
            let zoom = view.map_or(canvas.points_per_nm, |(_, zoom)| zoom);
            sheets.pixels_per_point = canvas.pixels_per_point;
            let painted_for = if sheets.zoom_dependent(schematic) { zoom * canvas.pixels_per_point } else { 0.0 };
            let key = VisitKey { sheet: sheets.current, revision: engine.revision(), painted_for, colors, cfg: (*self.ui.eeschema).clone() };
            let scene = match sheets.revisit(&key, zoom) {
                Some(scene) => scene,
                None => {
                    let scene = sheet_scene(sheets, engine.design(), engine.project.as_ref(), zoom, key.colors.clone(), &self.ui.eeschema);
                    sheets.keep_visit(key, &scene);
                    scene
                }
            };
            self.canvases[SHEET].scene = scene;
        }
        match view {
            Some(view) => self.canvases[SHEET].jump_to(view),
            None => self.canvases[SHEET].fit(V2::ZERO, page, insets),
        }
        if !ghost {
            self.emphasize();
        }
    }
}

#[cfg(test)]
#[path = "visited_tests.rs"]
mod tests;
