// Port of KiCad 10.0.8 pcbnew/pcb_view.cpp and pcbnew/pcb_draw_panel_gal.cpp (layer order, visibility, high contrast,
// flip), with the board scene that holds each item's primitives.

pub mod color;
pub mod kelvin;
pub mod layers;
mod page;
pub mod paint;
#[cfg(test)]
mod run_tests;
mod rebuild;

pub use rebuild::footprint_items;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rayon::prelude::*;

use kelvin_engine::kiid::Kiid;

use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::{Lset, PcbLayerId};
use kelvin_engine::settings::color4d::Color4d;

pub use color::{HighContrastMode, ItemClass, Opacities, Paint, Palette, RenderSettings};
pub use layers::Visibility;
use layers::is_physical_layer;
pub use page::BoardPage;
pub use paint::{board_item_iter, board_items, flash_reads_connectivity, DisplayOptions, Inputs, ItemId, TrackClearanceMode, ZoneDisplayMode};

use crate::gerber::Page;
use crate::encode::encodes_to_one_primitive;
use crate::scene::{Corners, Emphasis, Encoded, Handle, Insert, LayerId, LayerStyle, Scene, Shape};
use paint::gal::Prim;
use paint::{deps, view_scale, PaintState, Painter};

#[derive(Clone, Debug, PartialEq)]
pub struct ViewOptions {
    pub display: DisplayOptions,
    pub visibility: Visibility,
    pub active_layer: i32,
    pub high_contrast: HighContrastMode,
    pub flipped: bool,
    pub palette: Palette,
    pub opacity: Opacities,
    pub hi_contrast_factor: f64,
    pub theme: Option<std::sync::Arc<HashMap<i32, Color4d>>>,
    pub net_color_index: std::sync::Arc<HashMap<i32, u16>>,
    pub drawing_sheet: Option<std::sync::Arc<kelvin_engine::project::drawing_sheet::DrawingSheet>>,
    pub file_name: String,
    pub selected_footprints: std::sync::Arc<HashSet<Kiid>>,
    pub forced_transparency: std::sync::Arc<Vec<u8>>,
    pub footprint_tints: std::sync::Arc<Vec<u32>>,
    pub stepped_alphas: std::sync::Arc<HashMap<i32, f64>>,
}

impl Default for ViewOptions {
    fn default() -> ViewOptions {
        ViewOptions {
            display: DisplayOptions::default(),
            visibility: Visibility::all(),
            active_layer: kelvin_engine::settings::layer_ids::F_CU,
            high_contrast: HighContrastMode::Normal,
            flipped: false,
            palette: Palette::Kelvin,
            opacity: Opacities::default(),
            hi_contrast_factor: 1.0 - 0.8,
            theme: None,
            net_color_index: std::sync::Arc::new(HashMap::new()),
            drawing_sheet: None,
            file_name: String::new(),
            selected_footprints: std::sync::Arc::new(HashSet::new()),
            forced_transparency: std::sync::Arc::new(Vec::new()),
            footprint_tints: std::sync::Arc::new(Vec::new()),
            stepped_alphas: std::sync::Arc::new(HashMap::new()),
        }
    }
}

#[derive(Clone)]
struct Entry {
    handles: Handles,
    deps: u8,
    layers: Lset,
    anys: [Lset; 2],
    bounds: Option<(V2, V2)>,
}

#[derive(Clone)]
enum Handles {
    One(Handle),
    Many(Box<[Handle]>),
}

impl From<Vec<Handle>> for Handles {
    fn from(handles: Vec<Handle>) -> Handles {
        match *handles.as_slice() {
            [one] => Handles::One(one),
            _ => Handles::Many(handles.into_boxed_slice()),
        }
    }
}

impl std::ops::Deref for Handles {
    type Target = [Handle];
    fn deref(&self) -> &[Handle] {
        match self {
            Handles::One(one) => std::slice::from_ref(one),
            Handles::Many(many) => many,
        }
    }
}

impl PartialEq for Handles {
    fn eq(&self, other: &Handles) -> bool {
        **self == **other
    }
}

struct PaintedPrim {
    layer: i32,
    paint: Paint,
    lod: f64,
    fade: f64,
}

#[derive(Default)]
struct Painted {
    prims: Vec<PaintedPrim>,
    images: Vec<(usize, Shape)>,
    encoded: Encoded,
    items: Vec<(usize, u8, Option<(V2, V2)>)>,
    reads: Vec<Lset>,
    anys: Vec<[Lset; 2]>,
    bounds: Option<(V2, V2)>,
}

const RUN_ITEMS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Owner(u64);

const MANY_ITEMS: usize = 1 << 12;

impl Owner {
    const NONE: Owner = Owner(0);

    fn of(item: ItemId) -> Owner {
        let (kind, a, b) = match item {
            ItemId::Track(a) => (1, a, 0),
            ItemId::Drawing(a) => (2, a, 0),
            ItemId::Zone(a) => (3, a, 0),
            ItemId::Point(a) => (4, a, 0),
            ItemId::Footprint(a) => (5, a, 0),
            ItemId::FpPad(a, b) => (6, a, b),
            ItemId::FpDrawing(a, b) => (7, a, b),
            ItemId::FpField(a, b) => (8, a, b),
            ItemId::FpZone(a, b) => (9, a, b),
            ItemId::FpPoint(a, b) => (10, a, b),
            ItemId::BoardOutline => (11, 0, 0),
        };
        assert!(a < 1 << 30 && b < 1 << 30, "an item index fits in 30 bits");
        Owner(kind | (a as u64) << 4 | (b as u64) << 34)
    }

    fn id(self) -> ItemId {
        self.item().expect("an item key names an item")
    }

    fn item(self) -> Option<ItemId> {
        let (a, b) = ((self.0 >> 4 & ((1 << 30) - 1)) as usize, (self.0 >> 34) as usize);
        Some(match self.0 & 15 {
            0 => return None,
            1 => ItemId::Track(a),
            2 => ItemId::Drawing(a),
            3 => ItemId::Zone(a),
            4 => ItemId::Point(a),
            5 => ItemId::Footprint(a),
            6 => ItemId::FpPad(a, b),
            7 => ItemId::FpDrawing(a, b),
            8 => ItemId::FpField(a, b),
            9 => ItemId::FpZone(a, b),
            10 => ItemId::FpPoint(a, b),
            _ => ItemId::BoardOutline,
        })
    }
}

#[derive(Clone)]
pub struct BoardScene {
    pub scene: Scene,
    view: ViewOptions,
    settings: RenderSettings,
    pixels_per_nm: f64,
    layers: HashMap<(i32, Paint), LayerId>,
    items: Arc<HashMap<Owner, Entry>>,
    owners: Arc<Vec<Owner>>,
    bounds: Option<(V2, V2)>,
    net_labels: Arc<HashSet<Kiid>>,
    board_page: BoardPage,
    page: Page,
    built: rebuild::Built,
    repainted: HashSet<ItemId>,
    catch_ups: u32,
    #[cfg(test)]
    unjoined: bool,
}

fn rgb(c: &Color4d) -> [f32; 3] {
    [c.r as f32, c.g as f32, c.b as f32]
}

pub fn mirror(shape: &Shape) -> Shape {
    let m = |p: V2| V2::new(-p.x, p.y);
    let swap_lr = |c: Corners| {
        let b = c.0;
        Corners(((b & 1) << 1) | ((b & 2) >> 1) | ((b & 4) << 1) | ((b & 8) >> 1))
    };
    match shape {
        Shape::Segment { a, b, width } => Shape::Segment { a: m(*a), b: m(*b), width: *width },
        Shape::Arc { center, radius, start, end, width } => Shape::Arc { center: m(*center), radius: *radius, start: m(*end), end: m(*start), width: *width },
        Shape::Cross { center } => Shape::Cross { center: m(*center) },
        Shape::Hairline { a, b } => Shape::Hairline { a: m(*a), b: m(*b) },
        Shape::HairlineArc { center, radius, start, end } => Shape::HairlineArc { center: m(*center), radius: *radius, start: m(*end), end: m(*start) },
        Shape::Circle { center, radius } => Shape::Circle { center: m(*center), radius: *radius },
        Shape::Ring { center, radius, width } => Shape::Ring { center: m(*center), radius: *radius, width: *width },
        Shape::Rect { center, size, rotation } => Shape::Rect { center: m(*center), size: *size, rotation: -rotation },
        Shape::RoundRect { center, size, radius, rotation } => Shape::RoundRect { center: m(*center), size: *size, radius: *radius, rotation: -rotation },
        Shape::Oval { center, size, rotation } => Shape::Oval { center: m(*center), size: *size, rotation: -rotation },
        Shape::ChamferRect { center, size, chamfer, corners, radius, rotation } => Shape::ChamferRect {
            center: m(*center),
            size: *size,
            chamfer: *chamfer,
            corners: swap_lr(*corners),
            radius: *radius,
            rotation: -rotation,
        },
        Shape::Polygon { outline, holes } => Shape::Polygon { outline: outline.iter().map(|&p| m(p)).collect(), holes: holes.iter().map(|h| h.iter().map(|&p| m(p)).collect()).collect() },
        Shape::Polyline { points, width } => Shape::Polyline { points: points.iter().map(|&p| m(p)).collect(), width: *width },
        Shape::Image { min, max, image } => {
            let (a, b) = (m(*min), m(*max));
            let mut flipped = image.rgba.clone();
            for row in flipped.chunks_exact_mut(image.width as usize * 4) {
                let mut pixels: Vec<[u8; 4]> = row.chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect();
                pixels.reverse();
                for (target, pixel) in row.chunks_exact_mut(4).zip(pixels) {
                    target.copy_from_slice(&pixel);
                }
            }
            Shape::Image {
                min: V2::new(a.x.min(b.x), a.y),
                max: V2::new(a.x.max(b.x), b.y),
                image: std::sync::Arc::new(crate::scene::Image { width: image.width, height: image.height, rgba: flipped }),
            }
        }
    }
}

fn join_bounds(bounds: Option<(V2, V2)>, b: (V2, V2)) -> (V2, V2) {
    match bounds {
        None => b,
        Some((lo, hi)) => (V2::new(lo.x.min(b.0.x), lo.y.min(b.0.y)), V2::new(hi.x.max(b.1.x), hi.y.max(b.1.y))),
    }
}

pub(crate) fn shape_bounds(shape: &Shape) -> (V2, V2) {
    let mut lo = V2::new(i32::MAX, i32::MAX);
    let mut hi = V2::new(i32::MIN, i32::MIN);
    let mut add = |p: V2, r: i32| {
        lo = V2::new(lo.x.min(p.x.saturating_sub(r)), lo.y.min(p.y.saturating_sub(r)));
        hi = V2::new(hi.x.max(p.x.saturating_add(r)), hi.y.max(p.y.saturating_add(r)));
    };
    match shape {
        Shape::Segment { a, b, width } => {
            add(*a, width / 2);
            add(*b, width / 2);
        }
        Shape::Cross { center } => add(*center, 0),
        Shape::Hairline { a, b } => {
            add(*a, 0);
            add(*b, 0);
        }
        Shape::Arc { center, radius, width, .. } => add(*center, radius.saturating_add(width / 2)),
        Shape::HairlineArc { center, radius, .. } | Shape::Circle { center, radius } => add(*center, *radius),
        Shape::Ring { center, radius, width } => add(*center, radius.saturating_add(width / 2)),
        Shape::Rect { center, size, .. } | Shape::RoundRect { center, size, .. } | Shape::Oval { center, size, .. } | Shape::ChamferRect { center, size, .. } => {
            add(*center, (size.x.max(size.y) / 2).saturating_add(1))
        }
        Shape::Polygon { outline, .. } => outline.iter().for_each(|&p| add(p, 0)),
        Shape::Polyline { points, width } => points.iter().for_each(|&p| add(p, width / 2)),
        Shape::Image { min, max, .. } => {
            add(*min, 0);
            add(*max, 0);
        }
    }
    (lo, hi)
}

fn runs_on(before: &Prim, after: &Prim) -> bool {
    let one_prim = |shape: &Shape| encodes_to_one_primitive(shape) && !matches!(shape, Shape::Image { .. });
    before.layer == after.layer
        && before.paint == after.paint
        && before.lod.to_bits() == after.lod.to_bits()
        && before.fade.to_bits() == after.fade.to_bits()
        && one_prim(&before.shape)
        && one_prim(&after.shape)
}

impl BoardScene {
    pub fn build(board: &Board, inputs: &Inputs, view: ViewOptions, pixels_per_nm: f64) -> BoardScene {
        BoardScene::built_from(board, inputs, view, pixels_per_nm, true)
    }

    fn built_from(board: &Board, inputs: &Inputs, view: ViewOptions, pixels_per_nm: f64, _joined: bool) -> BoardScene {
        let settings = BoardScene::settings_for(&view);
        let board_page = BoardPage::of(board, view.drawing_sheet.clone(), &view.file_name);
        let built = rebuild::Built::of(board, &view, pixels_per_nm);
        let mut bs = BoardScene {
            scene: Scene::new(rgb(&settings.background)),
            view,
            settings,
            pixels_per_nm,
            layers: HashMap::new(),
            items: Arc::default(),
            owners: Arc::default(),
            bounds: None,
            net_labels: Arc::new(paint::track::net_label_tracks(board)),
            board_page,
            page: Page::default(),
            built,
            repainted: HashSet::new(),
            catch_ups: 0,
            #[cfg(test)]
            unjoined: !_joined,
        };
        bs.scene.lod_scale = view_scale(pixels_per_nm) as f32;
        bs.scene.faint_alpha = bs.settings.faint_text_alpha as f32;
        let items = board_items(board);
        kelvin_engine::trace::mark("scene: items listed");
        let mut runs = bs.paint_runs(board, inputs, &items);
        if kelvin_engine::trace::enabled() {
            kelvin_engine::trace::mark(&format!(
                "scene: painted ({} of {} shapes hidden at this scale; earcut: {} calls, {} points, {:.0} ms of thread time)",
                crate::encode::PRIMS_HIDDEN.load(std::sync::atomic::Ordering::Relaxed),
                crate::encode::PRIMS_ALL.load(std::sync::atomic::Ordering::Relaxed),
                crate::encode::EARCUT_CALLS.load(std::sync::atomic::Ordering::Relaxed),
                crate::encode::EARCUT_POINTS.load(std::sync::atomic::Ordering::Relaxed),
                crate::encode::EARCUT_NS.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e6
            ));
        }
        bs.commit_all(&items, &mut runs);
        kelvin_engine::trace::mark("scene: committed");
        bs.restyle();
        kelvin_engine::trace::mark("scene: restyled");
        bs
    }

    fn settings_for(view: &ViewOptions) -> RenderSettings {
        let mut s = match &view.theme {
            Some(theme) => RenderSettings::load(view.palette, theme),
            None => RenderSettings::new(view.palette),
        };
        s.set_active_layer(view.active_layer, view.high_contrast);
        s.opacity = view.opacity;
        s.hi_contrast_factor = view.hi_contrast_factor;
        for (layer, &alpha) in view.stepped_alphas.iter() {
            if let Some(color) = s.colors.get_mut(layer) {
                color.a = alpha;
            }
        }
        s
    }

    pub fn view(&self) -> &ViewOptions {
        &self.view
    }

    pub fn settings(&self) -> &RenderSettings {
        &self.settings
    }

    pub fn pixels_per_nm(&self) -> f64 {
        self.pixels_per_nm
    }

    pub fn bounds(&self) -> Option<(V2, V2)> {
        self.bounds
    }

    pub fn layers(&self) -> impl Iterator<Item = (i32, Paint, LayerId)> + '_ {
        self.layers.iter().map(|(&(l, p), &id)| (l, p, id))
    }

    pub fn handles(&self, item: ItemId) -> &[Handle] {
        self.items.get(&Owner::of(item)).map_or(&[], |e| &e.handles)
    }

    pub fn item_of(&self, handle: Handle) -> Option<ItemId> {
        self.owners.get(handle.index()).and_then(|owner| owner.item())
    }

    pub fn handle_count(&self, item: ItemId) -> usize {
        self.items.get(&Owner::of(item)).map_or(0, |e| e.handles.len())
    }

    pub fn digest(&self) -> Vec<u64> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut out = self.scene.digest();
        let mut h = DefaultHasher::new();
        let mut layers: Vec<_> = self.layers.iter().collect();
        layers.sort_unstable();
        layers.hash(&mut h);
        let mut items: Vec<_> = self.items.iter().map(|(item, e)| (item.id(), &*e.handles, e.deps)).collect();
        items.sort_unstable();
        items.hash(&mut h);
        (&self.owners, self.bounds).hash(&mut h);
        out.push(h.finish());
        out
    }

    pub fn drawn_digest(&self) -> Vec<u64> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let contents = self.scene.slot_contents();
        let mut by_layer: Vec<Vec<u64>> = vec![Vec::new(); self.scene.layer_count()];
        contents.iter().flatten().for_each(|&(layer, h)| by_layer[layer.index()].push(h));
        let drawn: Vec<bool> = by_layer.iter().map(|shapes| !shapes.is_empty()).collect();
        let mut names: HashMap<LayerId, (i32, Option<Paint>)> = self.layers.iter().map(|(&(layer, paint), &id)| (id, (layer, Some(paint)))).collect();
        names.extend(self.page.layers().into_iter().filter(|id| drawn[id.index()]).enumerate().map(|(k, id)| (id, (k as i32, None))));
        let name = |layer: LayerId| names.get(&layer).copied().expect("a drawn layer belongs to the board or the page");
        let mut layers: Vec<((i32, Option<Paint>), u64, Vec<u64>)> = by_layer
            .into_iter()
            .enumerate()
            .filter(|(_, shapes)| !shapes.is_empty())
            .map(|(i, mut shapes)| {
                shapes.sort_unstable();
                (name(LayerId::at(i)), self.scene.layer_look(i), shapes)
            })
            .collect();
        layers.sort_unstable();
        let order: Vec<(i32, Option<Paint>)> = self.scene.draw_order().into_iter().filter(|&i| drawn[i]).map(|i| name(LayerId::at(i))).collect();
        let shape = |h: &Handle| contents[h.index()].map(|(layer, content)| (name(layer), content));
        let mut items: Vec<_> = self.items.iter().map(|(item, e)| (item.id(), e.handles.iter().map(shape).collect::<Vec<_>>(), e.deps, e.bounds)).collect();
        items.sort_unstable();
        let hash = |value: &dyn Fn(&mut DefaultHasher)| {
            let mut h = DefaultHasher::new();
            value(&mut h);
            h.finish()
        };
        let mut reads: Vec<_> = self.items.iter().map(|(item, e)| (item.id(), e.layers.0, e.anys[0].0, e.anys[1].0)).collect();
        reads.sort_unstable();
        vec![hash(&|h| layers.hash(h)), hash(&|h| order.hash(h)), hash(&|h| items.hash(h)), hash(&|h| reads.hash(h)), hash(&|h| self.bounds.hash(h)), self.scene.look()]
    }

    pub fn set_emphasis_all(&mut self, changes: &[(ItemId, Emphasis)]) {
        if changes.len() < MANY_ITEMS {
            changes.iter().for_each(|&(item, emphasis)| self.set_emphasis(item, emphasis));
            return;
        }
        let items = &self.items;
        let handles = changes.iter().flat_map(|&(item, emphasis)| items.get(&Owner::of(item)).into_iter().flat_map(move |entry| entry.handles.iter().map(move |&handle| (handle, emphasis))));
        self.scene.set_emphasis_of_many(handles);
    }

    pub fn set_emphasis(&mut self, item: ItemId, emphasis: Emphasis) {
        if let Some(e) = self.items.get(&Owner::of(item)) {
            for &h in e.handles.iter() {
                self.scene.set_emphasis(h, emphasis);
            }
        }
    }

    fn state<'a>(&self, board: &'a Board, inputs: &'a Inputs, view: &'a ViewOptions) -> PaintState<'a> {
        PaintState {
            board,
            inputs,
            display: &view.display,
            visibility: &view.visibility,
            active_layer: view.active_layer,
            high_contrast: view.high_contrast,
            flipped: view.flipped,
            net_color_index: &view.net_color_index,
            selected_footprints: &view.selected_footprints,
            forced_transparency: &view.forced_transparency,
            footprint_tints: &view.footprint_tints,
            world_per_pixel: if self.pixels_per_nm > 0.0 { 1.0 / self.pixels_per_nm } else { 0.0 },
            net_labels: self.net_labels.clone(),
            translucent_tracks: view.opacity.track < 1.0,
        }
    }

    fn layer_for(&mut self, view_layer: i32, paint: Paint) -> LayerId {
        if let Some(&id) = self.layers.get(&(view_layer, paint)) {
            return id;
        }
        let id = self.scene.add_layer(LayerStyle { color: [1.0; 3], opacity: 1.0, visible: false });
        self.scene.layers[id.index()].backdrop = view_layer == kelvin_engine::settings::layer_ids::LAYER_BOARD_OUTLINE_AREA;
        self.layers.insert((view_layer, paint), id);
        self.restyle_layer(id, view_layer, paint);
        id
    }

    fn restyle_layer(&mut self, id: LayerId, view_layer: i32, paint: Paint) {
        let layer_visible = self.view.visibility.is_view_layer_visible(view_layer);
        if paint.net_color == 0 {
            let c = self.settings.get_color(paint);
            self.scene.set_layer_style(id, LayerStyle { color: rgb(&c), opacity: c.a as f32, visible: c.a > 0.0 && layer_visible });
            return;
        }
        let mut palette = vec![[0.0; 4]];
        for k in 1..=self.settings.net_color_table.len() {
            let c = self.settings.get_color(Paint { net_color: k as u16, ..paint });
            let a = c.a as f32;
            palette.push([c.r as f32 * a, c.g as f32 * a, c.b as f32 * a, a]);
        }
        let visible = layer_visible && palette.iter().any(|c| c[3] > 0.0);
        self.scene.set_layer_palette(id, palette);
        self.scene.set_layer_style(id, LayerStyle { color: [1.0; 3], opacity: 1.0, visible });
    }

    pub fn update_items(&mut self, board: &Board, inputs: &Inputs, items: &[ItemId]) {
        let painted: Vec<Painted> = items.par_iter().map(|&item| self.painted(board, inputs, item)).collect();
        let layers = self.layers.len();
        for (&item, painted) in items.iter().zip(painted) {
            self.repainted.insert(item);
            match self.items.get(&Owner::of(item)).cloned() {
                Some(entry) if self.fits(&entry, &painted) => self.rewrite(item, &entry, painted),
                _ => {
                    self.release(item);
                    self.commit(item, painted);
                }
            }
        }
        if self.layers.len() != layers {
            self.restyle();
        }
    }

    fn release(&mut self, item: ItemId) {
        if let Some(old) = Arc::make_mut(&mut self.items).remove(&Owner::of(item)) {
            let owners = Arc::make_mut(&mut self.owners);
            for &h in old.handles.iter() {
                self.scene.remove(h);
                owners[h.index()] = Owner::NONE;
            }
        }
    }

    fn paint_runs(&self, board: &Board, inputs: &Inputs, items: &[ItemId]) -> Vec<Painted> {
        let is_zone = |item: &ItemId| matches!(item, ItemId::Zone(_) | ItemId::FpZone(..));
        let runs: Vec<&[ItemId]> = items.chunk_by(|a, b| !is_zone(a) && !is_zone(b)).flat_map(|run| run.chunks(RUN_ITEMS)).collect();
        let (zones, rest): (Vec<&[ItemId]>, Vec<&[ItemId]>) = runs.iter().partition(|run| is_zone(&run[0]));
        let paint = |runs: &[&[ItemId]]| {
            runs.par_iter()
                .map(|run| {
                    let mut out = Painted::default();
                    run.iter().for_each(|&item| self.paint_into(board, inputs, item, &mut out));
                    out
                })
                .collect::<Vec<Painted>>()
        };
        let (zones, rest) = rayon::join(
            || {
                let done = paint(&zones);
                kelvin_engine::trace::mark("scene: zones painted");
                done
            },
            || {
                let done = paint(&rest);
                kelvin_engine::trace::mark("scene: rest painted");
                done
            },
        );
        let (mut zones, mut rest) = (zones.into_iter(), rest.into_iter());
        runs.iter().map(|run| if is_zone(&run[0]) { zones.next() } else { rest.next() }.expect("one painted run for each run")).collect()
    }

    fn painted(&self, board: &Board, inputs: &Inputs, item: ItemId) -> Painted {
        let mut out = Painted::default();
        self.paint_into(board, inputs, item, &mut out);
        out
    }

    #[cfg(not(test))]
    fn joins(&self) -> bool {
        true
    }

    #[cfg(test)]
    fn joins(&self) -> bool {
        !self.unjoined
    }

    fn paint_into(&self, board: &Board, inputs: &Inputs, item: ItemId, out: &mut Painted) {
        let st = self.state(board, inputs, &self.view);
        let mut painter = Painter::new(&st);
        let (mut prims, deps) = paint::paint_item(&mut painter, item);
        let deps = if painter.physical.get() { deps | deps::PHYSICAL } else { deps };
        out.reads.push(painter.read.get());
        out.anys.push(painter.anys.get());
        if self.view.flipped {
            prims.iter_mut().for_each(|prim| prim.shape = mirror(&prim.shape));
        }
        assert!(!prims.iter().any(|prim| matches!(prim.shape, Shape::Polyline { .. })), "a board painter emits no polyline: Scene::hit_test_by_prim reads a slot of several primitives and no triangle as a run of shapes");
        let joined: Vec<bool> = (0..prims.len()).map(|k| k > 0 && self.joins() && runs_on(&prims[k - 1], &prims[k])).collect();
        out.encoded.extend_runs(prims.iter().map(|prim| &prim.shape), &joined);
        let count = joined.iter().filter(|&&joins| !joins).count();
        let scale = view_scale(self.pixels_per_nm);
        let mut bounds = None;
        if kelvin_engine::trace::enabled() {
            crate::encode::PRIMS_ALL.fetch_add(count as u64, std::sync::atomic::Ordering::Relaxed);
            crate::encode::PRIMS_HIDDEN.fetch_add(prims.iter().filter(|prim| prim.lod >= scale).count() as u64, std::sync::atomic::Ordering::Relaxed);
        }
        for (k, Prim { layer, paint, lod, fade, shape }) in prims.into_iter().enumerate() {
            if lod < scale {
                bounds = Some(join_bounds(bounds, shape_bounds(&shape)));
            }
            if joined[k] {
                continue;
            }
            if matches!(shape, Shape::Image { .. }) {
                out.images.push((out.prims.len(), shape));
            }
            out.prims.push(PaintedPrim { layer, paint, lod, fade });
        }
        out.items.push((count, deps, bounds));
        if let Some(b) = bounds {
            out.bounds = Some(join_bounds(out.bounds, b));
        }
    }

    fn commit_all(&mut self, items: &[ItemId], runs: &mut [Painted]) {
        let prim_count: usize = runs.iter().map(|run| run.prims.len()).sum();
        let run_items: Vec<Vec<(usize, u8, Option<(V2, V2)>)>> = runs.iter_mut().map(|run| std::mem::take(&mut run.items)).collect();
        let run_reads: Vec<_> = runs.iter_mut().map(|run| std::mem::take(&mut run.reads)).collect();
        let run_anys: Vec<_> = runs.iter_mut().map(|run| std::mem::take(&mut run.anys)).collect();
        let entries = || {
            let mut all: HashMap<Owner, Entry> = HashMap::with_capacity(items.len());
            let mut owners: Vec<Owner> = Vec::with_capacity(prim_count);
            let mut next = 0u32;
            let reads = run_reads.iter().flatten().zip(run_anys.iter().flatten());
            for ((&item, &(count, deps, bounds)), (&layers, &anys)) in items.iter().zip(run_items.iter().flatten()).zip(reads) {
                let count = count as u32;
                let handles = if count == 1 { Handles::One(Handle(next)) } else { Handles::Many((next..next + count).map(Handle).collect()) };
                all.insert(Owner::of(item), Entry { handles, deps, layers, anys, bounds });
                owners.extend(std::iter::repeat_n(Owner::of(item), count as usize));
                next += count;
            }
            kelvin_engine::trace::mark("commit_all: entries built");
            (all, owners)
        };
        let ((), (all, owners)) = rayon::join(|| self.insert_runs(runs), entries);
        self.items = Arc::new(all);
        self.owners = Arc::new(owners);
    }

    fn insert_runs(&mut self, runs: &mut [Painted]) {
        let capacity: usize = runs.iter().map(|run| run.prims.len()).sum();
        let mut inserts: Vec<Insert> = Vec::with_capacity(capacity);
        let mut last: Option<((i32, Paint), LayerId)> = None;
        let run_prims: Vec<Vec<PaintedPrim>> = runs.iter_mut().map(|run| std::mem::take(&mut run.prims)).collect();
        for (run, prims) in runs.iter().zip(run_prims) {
            if let Some(b) = run.bounds {
                self.bounds = Some(join_bounds(self.bounds, b));
            }
            let mut images = run.images.iter().peekable();
            for (k, prim) in prims.iter().enumerate() {
                let tint = u32::from(prim.paint.net_color);
                let key = (prim.layer, Paint { net_color: u16::from(tint != 0), ..prim.paint });
                let layer = match last {
                    Some((known, id)) if known == key => id,
                    _ => {
                        let id = self.layer_for(key.0, key.1);
                        last = Some((key, id));
                        id
                    }
                };
                let image = images.next_if(|(at, _)| *at == k).map(|(_, shape)| shape);
                inserts.push(Insert { layer, image, lod: prim.lod, fade: prim.fade, tint });
            }
        }
        kelvin_engine::trace::mark("insert_runs: inserts listed");
        let parts: Vec<&Encoded> = runs.iter().map(|run| &run.encoded).collect();
        self.scene.insert_all(&parts, &inserts);
    }

    fn insert_painted(&mut self, painted: &Painted, handles: &mut Vec<Handle>) {
        let mut images = painted.images.iter().peekable();
        let mut last: Option<((i32, Paint), LayerId)> = None;
        let inserts: Vec<Insert> = painted
            .prims
            .iter()
            .enumerate()
            .map(|(k, prim)| {
                let tint = u32::from(prim.paint.net_color);
                let key = (prim.layer, Paint { net_color: u16::from(tint != 0), ..prim.paint });
                let layer = match last {
                    Some((known, id)) if known == key => id,
                    _ => {
                        let id = self.layer_for(key.0, key.1);
                        last = Some((key, id));
                        id
                    }
                };
                let image = images.next_if(|(at, _)| *at == k).map(|(_, shape)| shape);
                Insert { layer, image, lod: prim.lod, fade: prim.fade, tint }
            })
            .collect();
        self.scene.insert_more(&painted.encoded, &inserts, handles);
    }

    pub fn show_items(&mut self, board: &Board, inputs: &Inputs, items: &[ItemId]) -> Vec<Handle> {
        let painted: Vec<Painted> = items.par_iter().map(|&item| self.painted(board, inputs, item)).collect();
        let mut handles = Vec::with_capacity(painted.iter().map(|painted| painted.prims.len()).sum());
        painted.iter().for_each(|painted| self.insert_painted(painted, &mut handles));
        handles
    }

    fn commit(&mut self, item: ItemId, painted: Painted) {
        let mut handles = Vec::with_capacity(painted.prims.len());
        self.insert_painted(&painted, &mut handles);
        let owners = Arc::make_mut(&mut self.owners);
        if let Some(&last) = handles.iter().max()
            && owners.len() <= last.index()
        {
            owners.resize(last.index() + 1, Owner::NONE);
        }
        handles.iter().for_each(|h| owners[h.index()] = Owner::of(item));
        if let Some(b) = painted.bounds {
            self.bounds = Some(join_bounds(self.bounds, b));
        }
        Arc::make_mut(&mut self.items).insert(Owner::of(item), Entry { handles: handles.into(), deps: painted.items[0].1, layers: painted.reads[0], anys: painted.anys[0], bounds: painted.items[0].2 });
    }

    fn repaint_where(&mut self, board: &Board, inputs: &Inputs, keep: impl Fn(&Entry) -> bool) {
        let items: Vec<ItemId> = self.items.iter().filter(|(_, e)| keep(e)).map(|(i, _)| i.id()).collect();
        let changed: Vec<(ItemId, Painted)> = items
            .par_iter()
            .filter_map(|&item| {
                let painted = self.painted(board, inputs, item);
                (!self.drawn_as(&self.items[&Owner::of(item)], &painted)).then_some((item, painted))
            })
            .collect();
        for (item, painted) in changed {
            self.repainted.insert(item);
            self.release(item);
            self.commit(item, painted);
        }
    }

    fn drawn_as(&self, entry: &Entry, painted: &Painted) -> bool {
        let (_, deps, bounds) = painted.items[0];
        painted.images.is_empty()
            && (entry.deps, entry.bounds, entry.layers, entry.anys) == (deps, bounds, painted.reads[0], painted.anys[0])
            && self.fits(entry, painted)
            && entry.handles.iter().zip(&painted.prims).enumerate().all(|(k, (&h, prim))| self.scene.holds_encoded(h, &painted.encoded, k, prim.lod, prim.fade, u32::from(prim.paint.net_color)))
    }

    fn restyle(&mut self) {
        self.scene.background = rgb(&self.settings.background);
        let look = self.board_page.look(&self.view.visibility, self.view.display.show_page_limits, self.view.flipped, &self.settings);
        self.page.update(&mut self.scene, look);
        let keys: Vec<((i32, Paint), LayerId)> = self.layers.iter().map(|(&k, &v)| (k, v)).collect();
        for &((view_layer, paint), id) in &keys {
            self.restyle_layer(id, view_layer, paint);
        }
        let order = layers::rendering_order(self.view.active_layer);
        let mut sorted = keys;
        sorted.sort_by_key(|&((l, p), id)| (std::cmp::Reverse(order.get(&l).copied().unwrap_or(i32::MAX)), p, id));
        let ids: Vec<LayerId> = self.page.layers().into_iter().chain(sorted.into_iter().map(|(_, id)| id)).collect();
        self.scene.set_layer_order(&ids);
    }

    pub fn set_zoom(&mut self, pixels_per_nm: f64) {
        self.pixels_per_nm = pixels_per_nm;
        self.scene.lod_scale = view_scale(pixels_per_nm) as f32;
    }

    pub fn set_visibility(&mut self, board: &Board, inputs: &Inputs, visibility: Visibility) {
        if visibility == self.view.visibility {
            return;
        }
        let elements = visibility.hidden_elements != self.view.visibility.hidden_elements;
        let enabled = board.enabled_layers;
        let changed = (visibility.layers.0 ^ self.view.visibility.layers.0) & enabled.0;
        let (now, before) = (visibility.layers.and(enabled), self.view.visibility.layers.and(enabled));
        let physical = now.seq().any(|l| is_physical_layer(l.0)) != before.seq().any(|l| is_physical_layer(l.0));
        let flips = |set: Lset| set.any() && now.and(set).any() != before.and(set).any();
        self.view.visibility = visibility;
        self.repaint_where(board, inputs, |e| (elements && e.deps & (deps::VISIBILITY | deps::ELEMENTS) != 0) || e.layers.0 & changed != 0 || e.anys.iter().any(|&set| flips(set)) || (physical && e.deps & deps::PHYSICAL != 0));
        self.restyle();
    }

    pub fn set_active_layer(&mut self, board: &Board, inputs: &Inputs, layer: i32, mode: HighContrastMode) {
        if layer == self.view.active_layer && mode == self.view.high_contrast {
            return;
        }
        let repaint = mode != HighContrastMode::Normal || self.view.high_contrast != HighContrastMode::Normal;
        let labelled = Lset::of(&[PcbLayerId(layer), PcbLayerId(self.view.active_layer)]);
        self.view.active_layer = layer;
        self.view.high_contrast = mode;
        self.settings.set_active_layer(layer, mode);
        if repaint {
            self.repaint_where(board, inputs, |e| e.deps & deps::ACTIVE_LAYER != 0);
        } else if self.view.display.legible_labels {
            let label = deps::ACTIVE_LAYER | deps::SELECTION;
            self.repaint_where(board, inputs, |e| e.deps & label == label && e.layers.0 & labelled.0 != 0);
        }
        self.restyle();
    }

    pub fn restyle_for_active_layer(&mut self, layer: i32, mode: HighContrastMode) {
        self.view.active_layer = layer;
        self.view.high_contrast = mode;
        self.settings.set_active_layer(layer, mode);
        self.restyle();
    }

    pub fn fork(&self) -> BoardScene {
        let mut copy = self.clone();
        copy.scene.renew_id();
        copy
    }

    pub fn set_net_colors(&mut self, board: &Board, inputs: &Inputs, colors: &HashMap<i32, Color4d>) {
        let mut nets: Vec<i32> = colors.keys().copied().collect();
        nets.sort_unstable();
        let mut table: Vec<Color4d> = Vec::new();
        let mut index: HashMap<i32, u16> = HashMap::new();
        for net in nets {
            let color = &colors[&net];
            let at = table.iter().position(|known| known == color).unwrap_or_else(|| {
                table.push(color.clone());
                table.len() - 1
            });
            index.insert(net, u16::try_from(at + 1).unwrap_or(u16::MAX));
        }
        let repaint = *self.view.net_color_index != index;
        self.view.net_color_index = std::sync::Arc::new(index);
        self.settings.net_color_table = table;
        if repaint {
            self.repaint_where(board, inputs, |e| e.deps & deps::NET_COLORS != 0);
        }
        self.restyle();
    }

    pub fn set_selected_footprints(&mut self, board: &Board, inputs: &Inputs, selected: HashSet<Kiid>) {
        if *self.view.selected_footprints == selected {
            return;
        }
        let changed: HashSet<Kiid> = self.view.selected_footprints.symmetric_difference(&selected).copied().collect();
        self.view.selected_footprints = std::sync::Arc::new(selected);
        let st = self.state(board, inputs, &self.view);
        let painter = Painter::new(&st);
        let labels: Vec<ItemId> = board
            .footprints
            .iter()
            .enumerate()
            .filter(|(_, fp)| changed.contains(&fp.uuid))
            .flat_map(|(f, fp)| {
                let (items, painter) = (&self.items, &painter);
                let fields = fp.fields.iter().enumerate().map(move |(i, field)| (ItemId::FpField(f, i), &field.text, Some(field.id)));
                let drawings = fp.drawings.iter().enumerate().filter_map(move |(i, drawing)| match drawing {
                    Drawing::Text(text) => Some((ItemId::FpDrawing(f, i), text.as_ref(), None)),
                    _ => None,
                });
                fields.chain(drawings).filter_map(move |(item, text, field)| {
                    let held = items.get(&Owner::of(item))?.deps;
                    (held & deps::SELECTION != 0 && painter.selection_changes_label(text, fp, field)).then_some(item)
                })
            })
            .collect();
        self.update_items(board, inputs, &labels);
    }

    pub fn set_palette(&mut self, palette: Palette, theme: Option<std::sync::Arc<HashMap<i32, Color4d>>>) {
        self.view.palette = palette;
        self.view.theme = theme;
        self.view.stepped_alphas = std::sync::Arc::default();
        let table = std::mem::take(&mut self.settings.net_color_table);
        self.settings = BoardScene::settings_for(&self.view);
        self.settings.net_color_table = table;
        self.restyle();
    }

    pub fn set_opacity(&mut self, board: &Board, inputs: &Inputs, opacity: Opacities) {
        let borders_change = (self.view.opacity.track < 1.0) != (opacity.track < 1.0);
        self.view.opacity = opacity;
        self.settings.opacity = opacity;
        if borders_change {
            self.repaint_where(board, inputs, |e| e.deps & deps::TRACK_OPACITY != 0);
        }
        self.restyle();
    }

    pub fn set_hi_contrast_factor(&mut self, factor: f64) {
        self.view.hi_contrast_factor = factor;
        self.settings.hi_contrast_factor = factor;
        self.restyle();
    }

    pub fn step_layer_alpha(&mut self, layer: i32, up: bool) -> bool {
        const ALPHA_MIN: f64 = 0.20;
        const ALPHA_MAX: f64 = 1.00;
        const ALPHA_STEP: f64 = 0.05;
        let Some(color) = self.settings.colors.get_mut(&layer) else { return false };
        if up && color.a <= ALPHA_MAX - ALPHA_STEP {
            color.a += ALPHA_STEP;
        } else if !up && color.a >= ALPHA_MIN + ALPHA_STEP {
            color.a -= ALPHA_STEP;
        } else {
            return false;
        }
        let alpha = color.a;
        std::sync::Arc::make_mut(&mut self.view.stepped_alphas).insert(layer, alpha);
        self.restyle();
        true
    }

    pub fn set_view(&mut self, board: &Board, inputs: &Inputs, view: ViewOptions) {
        let table = std::mem::take(&mut self.settings.net_color_table);
        let zoom = self.pixels_per_nm;
        let paint_zoom = if self.view.flipped != view.flipped { self.built.pixels_per_nm } else { zoom };
        *self = BoardScene::build(board, inputs, view, paint_zoom);
        self.set_zoom(zoom);
        self.settings.net_color_table = table;
        self.restyle();
    }
}
