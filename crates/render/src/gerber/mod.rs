// Port of KiCad 10.0.8 gerbview/gerbview_painter.cpp (GERBVIEW_PAINTER::draw, GERBVIEW_RENDER_SETTINGS::GetColor), gerbview/gerbview_draw_panel_gal.cpp (SetTopLayer) and gerbview/gerber_draw_item.cpp (GetTextD_CodePrms, ViewGetLOD).

mod page;
mod shapes;

use std::ops::Range;

use kelvin_engine::font::attributes::{HAlign, Metrics, TextAttributes, VAlign};
use kelvin_engine::font::geometry::Angle;
use kelvin_engine::font::{Glyph, get_font};
use kelvin_engine::core::sch_label_orientation::normalize90;
use kelvin_engine::geom::V2;
use kelvin_engine::gerber::{Aperture, ApertureKind, DrawItem, GerberImage, IU_PER_MM, Shape as Item};

use crate::encode::{ARC_WIDE, KIND_ARC, KIND_SEGMENT};
use crate::scene::{Emphasis, Handle, Knockout, LayerId, LayerStyle, Rgb, Scene, Shape};

pub use page::{Page, PageLook, SheetVars};

const LOD_HIDE: f64 = f64::MAX;
const DCODE_TEXT_THRESHOLD_MM: f64 = 3.0;
const SCREEN_DPI: f64 = 91.0;
const MM_PER_INCH: f64 = 25.4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayOptions {
    pub flashed_items_fill: bool,
    pub lines_fill: bool,
    pub polygons_fill: bool,
}

impl Default for DisplayOptions {
    fn default() -> DisplayOptions {
        DisplayOptions { flashed_items_fill: true, lines_fill: true, polygons_fill: true }
    }
}

impl DisplayOptions {
    fn filled(&self, item: &DrawItem) -> bool {
        match item.shape {
            Item::Flash { .. } => self.flashed_items_fill,
            Item::Region { .. } => self.polygons_fill,
            Item::Line { .. } | Item::Arc { .. } => self.lines_fill,
        }
    }
}

pub struct Run {
    pub layer: LayerId,
    pub clear: bool,
}

struct Label {
    lod: f64,
    text: String,
    position: V2,
    size: i32,
    angle: f64,
}

pub struct Drawn {
    pub runs: Vec<Run>,
    pub items: Vec<Range<u32>>,
    pub bounds: Option<(V2, V2)>,
    dcode_layer: LayerId,
    labels: Vec<Label>,
    label_handles: Vec<Vec<Handle>>,
}

impl Drawn {
    fn has_clear(&self) -> bool {
        self.runs.iter().any(|r| r.clear)
    }
}

pub struct Look<'a> {
    pub colors: &'a [Rgb],
    pub opacity: f32,
    pub visible: &'a [bool],
    pub diff: &'a [bool],
    pub order: &'a [usize],
    pub ghost: Option<Rgb>,
    pub dcodes: Option<Rgb>,
    pub page: &'a [LayerId],
}

pub struct Gerbers {
    pub images: Vec<Drawn>,
    owners: Vec<(u32, u32)>,
    labels_mirrored: bool,
    sketch_stroke: Option<(usize, i32)>,
}

pub fn view_scale(points_per_iu: f64) -> f64 {
    points_per_iu / (SCREEN_DPI / IU_PER_MM / MM_PER_INCH)
}

pub fn build(images: &[&GerberImage], background: Rgb, options: &DisplayOptions) -> (Scene, Gerbers) {
    let mut scene = Scene::new(background);
    let mut owners = Vec::new();
    let mut drawn = Vec::with_capacity(images.len());
    let style = LayerStyle { color: [1.0; 3], opacity: 1.0, visible: true };
    for (number, image) in images.iter().enumerate() {
        let mut runs: Vec<Run> = Vec::new();
        let mut items = Vec::with_capacity(image.items.len());
        let mut bounds: Option<(V2, V2)> = None;
        let mut out = Vec::new();
        for (index, item) in image.items.iter().enumerate() {
            let first = owners.len() as u32;
            out.clear();
            if let Some(geo) = image.prepare(item) {
                if options.filled(item) {
                    shapes::of(&geo, &mut out);
                } else {
                    let polygon_aperture = image.apertures.get(&item.dcode).is_some_and(|a| a.kind == ApertureKind::Polygon);
                    shapes::outline(&geo, polygon_aperture, &mut out);
                }
            }
            if !out.is_empty() && runs.last().is_none_or(|r| r.clear != item.clear) {
                runs.push(Run { layer: scene.add_layer(style), clear: item.clear });
            }
            for shape in &out {
                let handle = scene.insert(runs.last().expect("a run holds every drawn item").layer, shape);
                owners.push((number as u32, index as u32));
                if let Some((lo, hi)) = scene.bounds(handle) {
                    bounds = Some(match bounds {
                        Some((a, b)) => (V2::new(a.x.min(lo.x), a.y.min(lo.y)), V2::new(b.x.max(hi.x), b.y.max(hi.y))),
                        None => (lo, hi),
                    });
                }
            }
            items.push(first..owners.len() as u32);
        }
        let mut labels: Vec<Label> = image.items.iter().filter_map(|item| label(image, item)).collect();
        labels.sort_by(|a, b| a.lod.total_cmp(&b.lod));
        let dcode_layer = scene.add_layer(style);
        drawn.push(Drawn { runs, items, bounds, dcode_layer, labels, label_handles: Vec::new() });
    }
    (scene, Gerbers { images: drawn, owners, labels_mirrored: false, sketch_stroke: None })
}

fn macro_bounds_size(image: &GerberImage, aperture: &Aperture) -> (f64, f64) {
    let shape = image.prepare_flash(aperture, V2::ZERO, &|p| [f64::from(p.x), f64::from(p.y)]);
    shape.map_or((0.0, 0.0), |geo| {
        let b = geo.bounds();
        (b.max_x - b.min_x, b.max_y - b.min_y)
    })
}

fn shape_dim(image: &GerberImage, aperture: &Aperture) -> i32 {
    match aperture.kind {
        ApertureKind::Circle => aperture.size.x,
        ApertureKind::Rect | ApertureKind::Oval | ApertureKind::Polygon => aperture.size.x.min(aperture.size.y),
        ApertureKind::Macro => {
            let (width, height) = macro_bounds_size(image, aperture);
            width.min(height) as i32
        }
    }
}

fn label(image: &GerberImage, item: &DrawItem) -> Option<Label> {
    if item.dcode <= 0 {
        return None;
    }
    let aperture = image.apertures.get(&item.dcode);
    let flashed = matches!(item.shape, Item::Flash { .. });
    let (anchor, chord) = match item.shape {
        Item::Flash { position } => (position, V2::ZERO),
        Item::Arc { start, end, .. } => (start, V2::new(start.x - end.x, start.y - end.y)),
        Item::Line { start, end } => (V2::new((start.x + end.x) / 2, (start.y + end.y) / 2), V2::new(start.x - end.x, start.y - end.y)),
        Item::Region { .. } => return None,
    };
    let position = image.ab_position(&image.params_of(item), anchor);
    let dim = aperture.map_or(item.size.x.min(item.size.y), |a| shape_dim(image, a));
    let (size, angle) = if flashed { (dim / 3, 0.0) } else { (dim / 2, normalize90(f64::from(chord.y).atan2(f64::from(chord.x)).to_degrees())) };
    let lod_size = match (&item.shape, aperture) {
        (Item::Flash { .. }, Some(a)) if a.kind == ApertureKind::Macro => macro_bounds_size(image, a).0 as i32,
        (Item::Arc { start, center, .. }, _) => f64::from(start.x - center.x).hypot(f64::from(start.y - center.y)) as i32,
        _ => item.size.x,
    };
    let lod = if lod_size == 0 { LOD_HIDE } else { DCODE_TEXT_THRESHOLD_MM * IU_PER_MM / f64::from(lod_size) };
    Some(Label { lod, text: format!("D{}", item.dcode), position, size, angle })
}

fn label_shapes(label: &Label, mirrored: bool) -> Vec<Shape> {
    let pen = label.size / 10;
    let attrs = TextAttributes {
        font_name: String::new(),
        halign: HAlign::Center,
        valign: VAlign::Center,
        angle: Angle::from_degrees(label.angle),
        line_spacing: 1.0,
        stroke_width: pen,
        italic: false,
        bold: false,
        underlined: false,
        mirrored,
        multiline: false,
        size: V2::new(label.size, label.size),
        keep_upright: false,
    };
    let glyphs = get_font("", false, false, &[]).draw(&label.text, label.position, V2::ZERO, &attrs, &Metrics::DEFAULT);
    let width = pen.max(1);
    glyphs
        .iter()
        .filter_map(|glyph| match glyph {
            Glyph::Stroke(g) => Some(&g.strokes),
            Glyph::Outline(_) => None,
        })
        .flatten()
        .map(|stroke| {
            let points: Vec<V2> = stroke.iter().map(|p| V2::new(p.x.round() as i32, p.y.round() as i32)).collect();
            match points.as_slice() {
                [only] => Shape::Segment { a: *only, b: *only, width },
                _ => Shape::Polyline { points, width },
            }
        })
        .collect()
}

impl Gerbers {
    pub fn show(&self, scene: &mut Scene, look: &Look) {
        let mut order = Vec::new();
        for &number in look.order {
            let Some(drawn) = self.images.get(number) else { continue };
            let knockout = look.ghost.is_none() && drawn.has_clear();
            for run in &drawn.runs {
                let color = match (run.clear, look.ghost) {
                    (true, Some(ghost)) => ghost,
                    _ => look.colors[number],
                };
                scene.set_layer_style(run.layer, LayerStyle { color, opacity: look.opacity, visible: look.visible[number] });
                scene.set_layer_knockout(run.layer, knockout.then_some(Knockout { group: number as u32, clear: run.clear }));
                scene.set_layer_diff(run.layer, look.diff[number]);
                order.push(run.layer);
            }
            let dcodes = LayerStyle { color: look.dcodes.unwrap_or([1.0; 3]), opacity: 1.0, visible: look.dcodes.is_some() && look.visible[number] };
            scene.set_layer_style(drawn.dcode_layer, dcodes);
            order.push(drawn.dcode_layer);
        }
        order.extend_from_slice(look.page);
        scene.set_layer_order(&order);
    }

    pub fn dim_sketch_layers(&self, scene: &mut Scene, active: Option<usize>) {
        for (index, image) in self.images.iter().enumerate() {
            if Some(index) != active {
                for layer in image.runs.iter().map(|run| run.layer).chain([image.dcode_layer]) {
                    scene.set_layer_style(layer, LayerStyle { opacity: 0.25, ..scene.layer_style(layer) });
                }
            }
        }
    }

    pub fn set_sketch_stroke(&mut self, scene: &mut Scene, active: Option<usize>, width: i32) -> bool {
        let next = active.map(|file| (file, width));
        if next == self.sketch_stroke {
            return false;
        }
        let previous = self.sketch_stroke.take().filter(|&(file, _)| Some(file) != active);
        for (file, width) in previous.map(|(file, _)| (file, 0)).into_iter().chain(next) {
            let runs = &self.images[file].runs;
            for run in runs {
                let prims = &mut scene.layers[run.layer.index()].prims;
                for prim in std::sync::Arc::make_mut(&mut prims.items) {
                    debug_assert!(matches!(prim.kind & !ARC_WIDE, KIND_SEGMENT | KIND_ARC));
                    prim.i0 = width;
                }
            }
            scene.mark_whole(runs.iter().map(|run| run.layer.index()));
        }
        self.sketch_stroke = next;
        true
    }

    pub fn show_dcodes(&mut self, scene: &mut Scene, scale: Option<f64>, mirrored: bool) -> bool {
        let mut changed = false;
        if mirrored != self.labels_mirrored {
            self.labels_mirrored = mirrored;
            for drawn in &mut self.images {
                changed |= !drawn.label_handles.is_empty();
                for handle in drawn.label_handles.drain(..).flatten() {
                    scene.remove(handle);
                }
            }
        }
        for drawn in &mut self.images {
            let wanted = scale.map_or(0, |scale| drawn.labels.partition_point(|l| l.lod < scale));
            while drawn.label_handles.len() > wanted {
                for handle in drawn.label_handles.pop().into_iter().flatten() {
                    scene.remove(handle);
                }
                changed = true;
            }
            while drawn.label_handles.len() < wanted {
                let label = &drawn.labels[drawn.label_handles.len()];
                let handles = label_shapes(label, mirrored).iter().map(|shape| scene.insert(drawn.dcode_layer, shape)).collect();
                drawn.label_handles.push(handles);
                changed = true;
            }
        }
        changed
    }

    pub fn owner(&self, handle: Handle) -> Option<(usize, usize)> {
        self.owners.get(handle.index()).map(|&(image, item)| (image as usize, item as usize))
    }

    pub fn handles(&self, image: usize, item: usize) -> impl Iterator<Item = Handle> + '_ {
        self.images[image].items[item].clone().map(Handle)
    }

    pub fn emphasize(&self, scene: &mut Scene, bright: impl Fn(usize, usize) -> bool) {
        for (handle, &(image, item)) in self.owners.iter().enumerate() {
            let emphasis = if bright(image as usize, item as usize) { Emphasis::Highlight } else { Emphasis::Normal };
            scene.set_emphasis(Handle(handle as u32), emphasis);
        }
    }

    pub fn bounds(&self, images: impl IntoIterator<Item = usize>) -> Option<(V2, V2)> {
        images.into_iter().filter_map(|i| self.images.get(i).and_then(|d| d.bounds)).reduce(|(a, b), (lo, hi)| (V2::new(a.x.min(lo.x), a.y.min(lo.y)), V2::new(b.x.max(hi.x), b.y.max(hi.y))))
    }
}
