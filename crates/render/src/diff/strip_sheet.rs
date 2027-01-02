use kelvin_engine::geom::V2;
use kelvin_engine::project::drawing_sheet::DrawingSheet;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::sch::eeschema_helpers::LoadedSchematic;
use kelvin_engine::vcs::diff::{Diff, Entry};

use super::strip::{compose, Document, StripOptions, Which};
use super::{sheet_overlay, DiffColors, Overlay, SheetSide};
use crate::sch::{build_sheet_scene, kelvin_sheet_theme, sheet_nets, Connectivity, SchRenderSettings, SchematicSettings, SheetContext, SheetScene};
use crate::{Camera, Headless};

struct Loaded<'a> {
    loaded: &'a LoadedSchematic,
    settings: SchematicSettings,
    render: SchRenderSettings,
}

impl<'a> Loaded<'a> {
    fn new(loaded: &'a LoadedSchematic, palette: &[(i32, Color4d)]) -> Loaded<'a> {
        let settings = loaded.project.as_ref().map_or_else(SchematicSettings::default, SchematicSettings::from_project);
        let mut render = SchRenderSettings::editor(&settings);
        render.layer_colors = palette.iter().cloned().collect();
        Loaded { loaded, settings, render }
    }

    fn with<T>(&self, screen: Option<usize>, use_side: impl FnOnce(Option<&SheetSide>) -> T) -> T {
        let schematic = &self.loaded.schematic;
        let Some(index) = screen.and_then(|screen| schematic.hierarchy.iter().position(|sheet| sheet.screen == screen)) else {
            return use_side(None);
        };
        let mut context = SheetContext::new(schematic, index, &self.settings.text_vars);
        context.drawing_sheet = DrawingSheet::default_sheet();
        let mut connectivity = Connectivity::defaults(&self.settings);
        if let Some(nets) = sheet_nets(schematic, self.loaded.project.as_ref(), &self.settings).get(index) {
            nets.apply(&mut connectivity);
        }
        use_side(Some(&SheetSide { context: &context, settings: &self.render, schematic: &self.settings, connectivity: &connectivity }))
    }

    fn scene(&self, screen: Option<usize>) -> Option<SheetScene> {
        self.with(screen, |side| side.map(|side| build_sheet_scene(side.context, side.settings, side.schematic, side.connectivity)))
    }
}

pub struct SheetView {
    pub sheet: usize,
    pub title: String,
    pub before: Option<SheetScene>,
    pub after: Option<SheetScene>,
    pub changes: SheetScene,
    pub overlay: Overlay,
}

pub fn sheet_views(before: &LoadedSchematic, after: &LoadedSchematic, diff: &Diff, colors: DiffColors, palette: &[(i32, Color4d)]) -> Vec<SheetView> {
    let (old, new) = (Loaded::new(before, palette), Loaded::new(after, palette));
    let mut wanted: Vec<usize> = (0..diff.sheets.len()).filter(|&sheet| diff.entries.iter().any(|entry| entry.sheet == sheet && entry.area.is_some())).collect();
    if wanted.is_empty() && !diff.sheets.is_empty() {
        wanted.push(0);
    }
    wanted
        .into_iter()
        .filter_map(|sheet| {
            let pair = &diff.sheets[sheet];
            let mut changes = new.scene(pair.after).or_else(|| old.scene(pair.before))?;
            let overlay = old.with(pair.before, |old_side| new.with(pair.after, |new_side| sheet_overlay(&mut changes, old_side, new_side, diff, sheet, colors)));
            Some(SheetView { sheet, title: pair.title.clone(), before: old.scene(pair.before), after: new.scene(pair.after), changes, overlay })
        })
        .collect()
}

struct SchematicDocument {
    views: Vec<SheetView>,
}

impl Document for SchematicDocument {
    fn views(&self) -> usize {
        self.views.len()
    }

    fn title(&self, view: usize) -> String {
        self.views[view].title.clone()
    }

    fn view_of(&self, entry: &Entry) -> Option<usize> {
        self.views.iter().position(|view| view.sheet == entry.sheet)
    }

    fn extent(&self, view: usize) -> (V2, V2) {
        (V2::ZERO, self.views[view].changes.page_size)
    }

    fn smallest_crop(&self) -> i32 {
        300_000
    }

    fn cluster_gap(&self) -> i32 {
        100_000
    }

    fn depth(&self, _: usize, _: &Diff) -> Option<i32> {
        None
    }

    fn focus_layer(&mut self, _: &[usize], _: &Diff) -> [Option<String>; 2] {
        [None, None]
    }

    fn render(&mut self, gpu: &mut Headless, view: usize, which: Which, camera: &Camera, size: (u32, u32)) -> Result<Option<Vec<u8>>, String> {
        let view = &mut self.views[view];
        let scene = match which {
            Which::Before => match view.before.as_mut() { Some(built) => &mut built.scene, None => return Ok(None) },
            Which::After => match view.after.as_mut() { Some(built) => &mut built.scene, None => return Ok(None) },
            Which::Changes => {
                view.overlay.decorate(&mut view.changes.scene, camera.pixels_per_nm, None);
                &mut view.changes.scene
            }
        };
        gpu.rgba(scene, camera, size, true).map(Some)
    }
}

pub fn schematic_strip(before: &LoadedSchematic, after: &LoadedSchematic, diff: &Diff, title: &str, options: &StripOptions) -> Result<Vec<u8>, String> {
    let views = sheet_views(before, after, diff, options.colors(), &kelvin_sheet_theme(options.dark));
    compose(&mut SchematicDocument { views }, diff, title, options)
}
