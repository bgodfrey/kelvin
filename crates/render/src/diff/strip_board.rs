use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::connectivity::ConnectivityData;
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::settings::layer_ids::{B_CU, F_CU};
use kelvin_engine::vcs::diff::{layer_name, Change, Diff, Entry};

use super::strip::{compose, Document, StripOptions, Which};
use super::{board_overlay, DiffColors, Overlay};
use crate::pcb::layers::{is_copper_layer, BACK_TECH};
use crate::pcb::paint::{board_outline_loops, view_scale};
use crate::pcb::{BoardScene, DisplayOptions, HighContrastMode, Inputs, Palette, ViewOptions};
use crate::{Camera, Headless};

pub fn inputs(board: &Board) -> Inputs {
    let mut connected = board.clone();
    let connectivity = ConnectivityData::build(&mut connected);
    Inputs::from_connectivity(&connected, &connectivity)
}

pub fn view_options(dark: bool) -> ViewOptions {
    let theme = if dark { crate::pcb::kelvin::theme() } else { crate::pcb::kelvin::porcelain_theme() };
    ViewOptions {
        palette: if dark { Palette::Kelvin } else { Palette::Porcelain },
        theme: Some(Arc::new(theme)),
        display: DisplayOptions { net_names: 0, ..DisplayOptions::default() },
        ..ViewOptions::default()
    }
}

pub struct BoardViews {
    pub before: BoardScene,
    pub after: BoardScene,
    pub changes: BoardScene,
    pub overlay: Overlay,
    pub extent: (V2, V2),
}

fn bounds(board: &Board) -> Option<(V2, V2)> {
    board_outline_loops(board, board.design.max_error)
        .into_iter()
        .flatten()
        .map(|point| (point, point))
        .reduce(union)
}

fn union((a, b): (V2, V2), (c, d): (V2, V2)) -> (V2, V2) {
    (V2::new(a.x.min(c.x), a.y.min(c.y)), V2::new(b.x.max(d.x), b.y.max(d.y)))
}

impl BoardViews {
    pub fn build(before: (&Board, &Inputs), after: (&Board, &Inputs), diff: &Diff, view: &ViewOptions, colors: DiffColors, pixels_per_nm: f64) -> BoardViews {
        let built = |(board, inputs): (&Board, &Inputs)| BoardScene::build(board, inputs, view.clone(), pixels_per_nm);
        let (old, new) = rayon::join(|| built(before), || built(after));
        let mut changes = new.fork();
        let overlay = board_overlay(&mut changes, before, after, diff, colors);
        let changed = diff.entries.iter().filter_map(|entry| entry.area).map(|area| (V2::new(area.left(), area.top()), V2::new(area.right(), area.bottom())));
        let outline = bounds(before.0).into_iter().chain(bounds(after.0)).reduce(union);
        let drawn = || old.bounds().into_iter().chain(new.bounds()).reduce(union);
        let extent = outline.or_else(drawn).into_iter().chain(changed).reduce(union).unwrap_or((V2::ZERO, V2::new(100_000_000, 80_000_000)));
        BoardViews { before: old, after: new, changes, overlay, extent }
    }
}

pub fn buried_layers(board: &Board, entries: &[usize], diff: &Diff) -> [Option<PcbLayerId>; 2] {
    let names: HashMap<String, PcbLayerId> = board.enabled_layers.seq().map(|layer| (layer_name(board, layer), layer)).collect();
    let changes: Vec<&Change> = entries.iter().flat_map(|&at| diff.entries[at].changes.iter()).map(|&change| &diff.changes[change]).filter(|change| !change.layer.is_empty()).collect();
    [true, false].map(|before| {
        let ids: Option<Vec<PcbLayerId>> = changes
            .iter()
            .map(|change| {
                let layer = *names.get(change.layer.as_str())?;
                Some(if before && change.motion.is_some_and(|motion| motion.flipped) { other_face(layer) } else { layer })
            })
            .collect();
        only_buried(&ids?)
    })
}

fn other_face(layer: PcbLayerId) -> PcbLayerId {
    match layer.0 {
        F_CU => PcbLayerId(B_CU),
        B_CU => PcbLayerId(F_CU),
        _ => layer,
    }
}

fn only_buried(layers: &[PcbLayerId]) -> Option<PcbLayerId> {
    let behind = |layer: &PcbLayerId| (is_copper_layer(layer.0) && layer.0 != F_CU) || BACK_TECH.contains(&layer.0);
    if layers.is_empty() || !layers.iter().all(behind) {
        return None;
    }
    let copper: BTreeSet<i32> = layers.iter().map(|layer| if is_copper_layer(layer.0) { layer.0 } else { B_CU }).collect();
    (copper.len() == 1).then(|| PcbLayerId(*copper.first().expect("one layer")))
}

pub fn bring_forward(drawing: &mut BoardScene, view: &ViewOptions, layer: Option<PcbLayerId>) {
    let (active, mode) = layer.map_or((view.active_layer, view.high_contrast), |layer| (layer.0, HighContrastMode::Dimmed));
    drawing.restyle_for_active_layer(active, mode);
}

struct BoardDocument<'a> {
    after: &'a Board,
    views: BoardViews,
    view: ViewOptions,
}

impl Document for BoardDocument<'_> {
    fn views(&self) -> usize {
        1
    }

    fn title(&self, _: usize) -> String {
        String::new()
    }

    fn view_of(&self, _: &Entry) -> Option<usize> {
        Some(0)
    }

    fn extent(&self, _: usize) -> (V2, V2) {
        self.views.extent
    }

    fn smallest_crop(&self) -> i32 {
        9_000_000
    }

    fn cluster_gap(&self) -> i32 {
        2_500_000
    }

    fn depth(&self, entry: usize, diff: &Diff) -> Option<i32> {
        let layers = buried_layers(self.after, &[entry], diff);
        let [before, after] = layers.map(|layer| layer.map_or(-1, |layer| layer.0));
        layers.iter().any(Option::is_some).then(|| (before + 1) * 1000 + after + 1)
    }

    fn focus_layer(&mut self, entries: &[usize], diff: &Diff) -> [Option<String>; 2] {
        let [before, after] = buried_layers(self.after, entries, diff);
        bring_forward(&mut self.views.before, &self.view, before);
        bring_forward(&mut self.views.after, &self.view, after);
        [before, after].map(|layer| layer.map(|layer| layer_name(self.after, layer)))
    }

    fn render(&mut self, gpu: &mut Headless, _: usize, which: Which, camera: &Camera, size: (u32, u32)) -> Result<Option<Vec<u8>>, String> {
        let views = &mut self.views;
        let scene = match which {
            Which::Before => &mut views.before.scene,
            Which::After => &mut views.after.scene,
            Which::Changes => {
                views.overlay.decorate(&mut views.changes.scene, camera.pixels_per_nm, None);
                &mut views.changes.scene
            }
        };
        scene.lod_scale = view_scale(camera.pixels_per_nm) as f32;
        gpu.rgba(scene, camera, size, true).map(Some)
    }
}

pub fn board_strip(before: &Board, after: &Board, diff: &Diff, title: &str, options: &StripOptions) -> Result<Vec<u8>, String> {
    let view = view_options(options.dark);
    let views = BoardViews::build((before, &inputs(before)), (after, &inputs(after)), diff, &view, options.colors(), 1600.0 / 100_000_000.0);
    compose(&mut BoardDocument { after, views, view }, diff, title, options)
}
