use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use rayon::prelude::*;
use kelvin_engine::geom::V2;

use crate::encode::{self, GpuPrim, GpuTri, KIND_ARC, KIND_EDGE, KIND_SEGMENT};
use crate::hit::{self, HitIndex, join};

mod digest;
mod dim;
mod moving; mod overlay;
mod pool;
mod query;

pub(crate) use dim::{DIM_STRENGTH, dim, dim_ink};
use dim::emphasis_code;
pub(crate) use pool::Pool;
use pool::merge_dirty;

const CHUNK: usize = 32;
const PARALLEL_ENCODE_POINTS: usize = 20_000;
pub(crate) const TRIS: u32 = 1 << 31;
const DAMAGE_LIMIT: usize = 1 << 16;
const BOUNDS_SLACK: i32 = 2;
const LIT_RANGE_GAP: u32 = 256;
const LIT_RANGES: usize = 64;
const MOVING: u32 = 0x80;
const FEW_MOVING: usize = 32;
const BIG_SLOT: usize = 2 * CHUNK;
const ONE_PRIM: u32 = 1 << 30;
const ONE_TRI: u32 = 2 << 30;
const LISTED: u32 = 3 << 30;
const FORM: u32 = 3 << 30;

pub type Rgb = [f32; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerStyle {
    pub color: Rgb,
    pub opacity: f32,
    pub visible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayerId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Knockout {
    pub group: u32,
    pub clear: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Handle(pub u32);

pub struct Insert<'a> {
    pub layer: LayerId,
    pub image: Option<&'a Shape>,
    pub lod: f64,
    pub fade: f64,
    pub tint: u32,
}

#[derive(Default)]
pub struct Encoded {
    prims: Vec<GpuPrim>,
    tris: Vec<GpuTri>,
    ends: Vec<(usize, usize)>,
}

impl Encoded {
    pub fn extend<'a>(&mut self, shapes: impl ExactSizeIterator<Item = &'a Shape> + Clone) {
        self.extend_runs(shapes, &[]);
    }

    pub fn extend_runs<'a>(&mut self, shapes: impl ExactSizeIterator<Item = &'a Shape> + Clone, joined: &[bool]) {
        let len = shapes.len();
        let ends_here = |k: usize| k + 1 == len || !joined.get(k + 1).copied().unwrap_or(false);
        let points: usize = shapes.clone().map(|shape| if let Shape::Polygon { outline, holes } = shape { outline.len() + holes.iter().map(Vec::len).sum::<usize>() } else { 1 }).sum();
        if points < PARALLEL_ENCODE_POINTS || len < 2 {
            for (k, shape) in shapes.enumerate() {
                encode::encode(shape, 0, &mut self.prims, &mut self.tris);
                if ends_here(k) {
                    self.ends.push((self.prims.len(), self.tris.len()));
                }
            }
            return;
        }
        let shapes: Vec<&Shape> = shapes.collect();
        let parts: Vec<Encoded> = shapes
            .par_iter()
            .map(|shape| {
                let mut part = Encoded::default();
                part.push(shape);
                part
            })
            .collect();
        for (k, part) in parts.into_iter().enumerate() {
            self.prims.extend_from_slice(&part.prims);
            self.tris.extend_from_slice(&part.tris);
            if ends_here(k) {
                self.ends.push((self.prims.len(), self.tris.len()));
            }
        }
    }

    pub fn push(&mut self, shape: &Shape) {
        encode::encode(shape, 0, &mut self.prims, &mut self.tris);
        self.ends.push((self.prims.len(), self.tris.len()));
    }

    pub(crate) fn part(&self, k: usize) -> (&[GpuPrim], &[GpuTri]) {
        let (prims, tris) = self.ends[k];
        let (prims_start, tris_start) = if k == 0 { (0, 0) } else { self.ends[k - 1] };
        (&self.prims[prims_start..prims], &self.tris[tris_start..tris])
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Look {
    pub(crate) lod: [f32; 2],
    pub(crate) tint: u32,
    spare: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Emphasis {
    #[default]
    Normal,
    Highlight,
    Dim,
    Keep,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Corners(pub u8);

impl Corners {
    pub const TOP_LEFT: Corners = Corners(1);
    pub const TOP_RIGHT: Corners = Corners(2);
    pub const BOTTOM_LEFT: Corners = Corners(4);
    pub const BOTTOM_RIGHT: Corners = Corners(8);
    pub const ALL: Corners = Corners(15);
}

impl std::ops::BitOr for Corners {
    type Output = Corners;
    fn bitor(self, other: Corners) -> Corners {
        Corners(self.0 | other.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Segment { a: V2, b: V2, width: i32 },
    Arc { center: V2, radius: i32, start: V2, end: V2, width: i32 },
    Cross { center: V2 },
    Hairline { a: V2, b: V2 },
    HairlineArc { center: V2, radius: i32, start: V2, end: V2 },
    Circle { center: V2, radius: i32 },
    Ring { center: V2, radius: i32, width: i32 },
    Rect { center: V2, size: V2, rotation: f64 },
    RoundRect { center: V2, size: V2, radius: i32, rotation: f64 },
    Oval { center: V2, size: V2, rotation: f64 },
    ChamferRect { center: V2, size: V2, chamfer: i32, corners: Corners, radius: i32, rotation: f64 },
    Polygon { outline: Vec<V2>, holes: Vec<Vec<V2>> },
    Polyline { points: Vec<V2>, width: i32 },
    Image { min: V2, max: V2, image: Arc<Image> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone)]
pub(crate) struct PlacedImage {
    pub(crate) handle: u32,
    pub(crate) min: V2,
    pub(crate) max: V2,
    pub(crate) image: Arc<Image>,
}

const LIGHT_GROUND: f32 = 0.5;

pub struct Scene {
    pub background: Rgb,
    pub dim_normal: bool,
    pub dim_override: Option<f32>,
    pub dim_preview: bool,
    pub mirror: bool,
    pub lod_scale: f32,
    pub faint_alpha: f32,
    pub min_line_px: f32,
    pub(crate) layers: Vec<Layer>,
    order: Vec<u32>,
    slots: Arc<Vec<Slot>>,
    listed: Arc<HashMap<u32, (Range<u32>, Range<u32>)>>,
    big_bounds: Arc<HashMap<u32, (V2, V2)>>,
    free_slots: Vec<u32>,
    pub(crate) emphasis: Pool<u32>,
    lit_words: Vec<u32>,
    pub(crate) looks: Pool<Look>,
    pub(crate) look_of: Pool<u32>,
    look_ids: HashMap<[u32; 3], u32>,
    scratch_prims: Vec<GpuPrim>,
    scratch_tris: Vec<GpuTri>,
    scratch_boxes: Vec<(u32, (V2, V2))>,
    index: OnceLock<HitIndex>,
    damage: Option<Vec<(u32, (V2, V2))>>,
    moving: Option<Moving>,
    pub(crate) id: u64,
    pub(crate) staged: Option<crate::renderer::Staged>,
}

static SCENES_MADE: AtomicU64 = AtomicU64::new(1);

fn next_id() -> u64 {
    SCENES_MADE.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone)]
pub struct SlotsStamp(Arc<Vec<Slot>>);

impl PartialEq for SlotsStamp {
    fn eq(&self, other: &SlotsStamp) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone)]
struct Moving {
    ids: Vec<u32>,
    by: V2,
    boxes: Vec<(u32, (V2, V2))>,
    points: Vec<(u32, (V2, V2))>,
    chunks: Vec<(u32, u32, (V2, V2))>,
}

#[derive(Clone)]
pub(crate) struct Layer {
    pub(crate) style: LayerStyle,
    pub(crate) prims: Pool<GpuPrim>,
    pub(crate) tris: Pool<GpuTri>,
    pub(crate) images: Vec<PlacedImage>,
    pub(crate) images_dirty: bool,
    pub(crate) knockout: Option<Knockout>,
    pub(crate) diff: bool,
    pub(crate) backdrop: bool,
    pub(crate) palette: Vec<[f32; 4]>,
    pub(crate) palette_dirty: bool,
    pub(crate) highlighted: BTreeSet<u32>, pub(crate) overlay: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct Slot {
    code: u32,
    start: u32,
}

impl Slot {
    const EMPTY: Slot = Slot { code: 0, start: 0 };

    fn of(layer: u32, prims: &Range<u32>, tris: &Range<u32>) -> Slot {
        match (prims.len(), tris.len()) {
            (0, 0) => Slot { code: layer, start: 0 },
            (1, 0) => Slot { code: layer | ONE_PRIM, start: prims.start },
            (0, 1) => Slot { code: layer | ONE_TRI, start: tris.start },
            _ => Slot { code: layer | LISTED, start: 0 },
        }
    }

    fn layer(self) -> u32 {
        self.code & !FORM
    }

    fn listed(self) -> bool {
        self.code & FORM == LISTED
    }
}

struct Placed {
    layer: u32,
    prims: Range<u32>,
    tris: Range<u32>,
}

impl Placed {
    fn is_big(&self) -> bool {
        self.prims.len() + self.tris.len() > BIG_SLOT
    }
}

#[cfg(test)]
impl Scene {
    pub(crate) fn set_look_pred(&mut self, handle: Handle, pred: u32) {
        let look = self.look_of.items[handle.0 as usize];
        let mut entry = self.looks.items[look as usize];
        entry.spare = pred;
        self.looks.write(look, entry);
    }

    pub(crate) fn force_visible(&mut self, handle: Handle) {
        let word = handle.0 / 4;
        let value = self.emphasis.items[word as usize] | (0x40 << ((handle.0 % 4) * 8));
        self.emphasis.write(word, value);
    }
}

impl Scene {
    pub(crate) fn light_ground(&self) -> bool {
        let [r, g, b] = self.background;
        0.2126 * r + 0.7152 * g + 0.0722 * b > LIGHT_GROUND
    }

    pub fn new(background: Rgb) -> Scene {
        Scene {
            background,
            dim_normal: false,
            dim_override: None,
            dim_preview: false,
            mirror: false,
            lod_scale: 1.0,
            faint_alpha: 1.0,
            min_line_px: 1.0,
            layers: Vec::new(),
            order: Vec::new(),
            slots: Arc::default(),
            listed: Arc::default(),
            big_bounds: Arc::default(),
            free_slots: Vec::new(),
            emphasis: Pool::default(),
            lit_words: Vec::new(),
            looks: Pool::default(),
            look_of: Pool::default(),
            look_ids: HashMap::new(),
            scratch_prims: Vec::new(),
            scratch_tris: Vec::new(),
            scratch_boxes: Vec::new(),
            index: OnceLock::new(),
            damage: None,
            moving: None,
            id: next_id(),
            staged: None,
        }
    }

    pub fn add_layer(&mut self, style: LayerStyle) -> LayerId {
        self.layers.push(Layer { style, prims: Pool::default(), tris: Pool::default(), images: Vec::new(), images_dirty: true, knockout: None, diff: false, backdrop: false, palette: Vec::new(), palette_dirty: false, highlighted: BTreeSet::new(), overlay: false });
        LayerId(self.layers.len() as u32 - 1)
    }

    pub fn set_layer_knockout(&mut self, layer: LayerId, knockout: Option<Knockout>) {
        self.layers[layer.0 as usize].knockout = knockout;
    }

    pub fn set_layer_palette(&mut self, layer: LayerId, palette: Vec<[f32; 4]>) {
        let target = &mut self.layers[layer.0 as usize];
        let palette: Vec<_> = palette.into_iter().flat_map(|color| dim::tint_pair(color, self.background)).collect();
        if target.palette != palette {
            target.palette = palette;
            target.palette_dirty = true;
            self.damage = None;
        }
    }

    pub fn set_tint(&mut self, handle: Handle, tint: u32) {
        let look = self.look_at(handle.0);
        if look.tint != tint {
            self.set_look(handle.0, look.lod, tint);
            self.damage_slot(handle.0);
        }
    }

    pub fn set_layer_diff(&mut self, layer: LayerId, diff: bool) {
        self.layers[layer.0 as usize].diff = diff;
    }

    pub fn set_layer_order(&mut self, order: &[LayerId]) {
        self.order = order.iter().map(|l| l.0).collect();
    }

    pub(crate) fn draw_order(&self) -> Vec<usize> {
        let mut listed = vec![false; self.layers.len()];
        let mut out: Vec<usize> = Vec::with_capacity(self.layers.len());
        for &l in &self.order {
            if let Some(seen) = listed.get_mut(l as usize).filter(|s| !**s) {
                *seen = true;
                out.push(l as usize);
            }
        }
        out.extend((0..self.layers.len()).filter(|&i| !listed[i]));
        out
    }

    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn renew_id(&mut self) {
        self.id = next_id();
    }

    pub fn layer_style(&self, layer: LayerId) -> LayerStyle {
        self.layers[layer.0 as usize].style
    }

    pub fn set_layer_style(&mut self, layer: LayerId, style: LayerStyle) {
        self.layers[layer.0 as usize].style = style;
    }

    pub fn primitive_count(&self) -> usize {
        self.layers.iter().map(|l| l.prims.live + l.tris.live).sum()
    }

    pub fn insert(&mut self, layer: LayerId, shape: &Shape) -> Handle {
        let id = self.new_slot();
        self.encode(shape, id);
        self.place(layer, id, Some(shape))
    }

    fn new_slot(&mut self) -> u32 {
        match self.free_slots.pop() {
            Some(id) => id,
            None => {
                let slots = Arc::make_mut(&mut self.slots);
                pool::reserve_slowly(slots, 1);
                slots.push(Slot::EMPTY);
                let id = self.slots.len() as u32 - 1;
                if id % 4 == 0 {
                    self.emphasis.alloc(&[0]);
                }
                let plain = self.look_id([0.0; 2], 0);
                self.look_of.alloc(&[plain]);
                id
            }
        }
    }

    fn place(&mut self, layer: LayerId, id: u32, shape: Option<&Shape>) -> Handle {
        let target = &mut self.layers[layer.0 as usize];
        let prims = target.prims.alloc(&self.scratch_prims);
        let tris = target.tris.alloc(&self.scratch_tris);
        self.set_slot(id, layer.0, prims, tris);
        self.place_image(layer.0, id, shape);
        self.write_emphasis(id, Emphasis::Normal);
        let plain = self.look_id([0.0; 2], 0);
        self.look_of.write(id, plain);
        self.place_box(id);
        self.damage_slot(id);
        Handle(id)
    }

    pub fn insert_all(&mut self, parts: &[&Encoded], inserts: &[Insert]) {
        assert!(self.slots.is_empty() && self.layers.iter().all(|l| l.prims.items.is_empty() && l.tris.items.is_empty()), "insert_all fills an empty scene");
        let mut prim_ends = vec![0u32; self.layers.len()];
        let mut tri_ends = vec![0u32; self.layers.len()];
        let mut by_layer: Vec<Vec<u32>> = vec![Vec::new(); self.layers.len()];
        let mut sources: Vec<(u32, u32)> = Vec::with_capacity(inserts.len());
        let mut slots: Vec<Slot> = Vec::with_capacity(inserts.len());
        let mut listed: HashMap<u32, (Range<u32>, Range<u32>)> = HashMap::new();
        for (p, part) in parts.iter().enumerate() {
            for k in 0..part.ends.len() {
                let id = slots.len() as u32;
                let layer = inserts[id as usize].layer.0;
                let (prims, tris) = part.part(k);
                let take = |ends: &mut [u32], n: usize| {
                    let start = ends[layer as usize];
                    ends[layer as usize] += n as u32;
                    if n == 0 { 0..0 } else { start..start + n as u32 }
                };
                let prims = take(&mut prim_ends, prims.len());
                let tris = take(&mut tri_ends, tris.len());
                let slot = Slot::of(layer, &prims, &tris);
                if slot.listed() {
                    listed.insert(id, (prims, tris));
                }
                slots.push(slot);
                by_layer[layer as usize].push(id);
                sources.push((p as u32, k as u32));
            }
        }
        assert_eq!(slots.len(), inserts.len(), "one insert for each encoded shape");
        kelvin_engine::trace::mark("insert_all: slots planned");
        self.layers.par_iter_mut().zip(by_layer.par_iter().zip(prim_ends.par_iter().zip(tri_ends.par_iter()))).for_each(|(layer, (ids, (&prim_count, &tri_count)))| {
            let (prims_out, tris_out) = (Arc::make_mut(&mut layer.prims.items), Arc::make_mut(&mut layer.tris.items));
            prims_out.reserve_exact(prim_count as usize);
            tris_out.reserve_exact(tri_count as usize);
            for &id in ids {
                let (p, k) = sources[id as usize];
                let (prims, tris) = parts[p as usize].part(k as usize);
                prims_out.extend(prims.iter().map(|q| GpuPrim { shape: id, ..*q }));
                tris_out.extend(tris.iter().map(|t| GpuTri { shape: id, ..*t }));
                if let Some(Shape::Image { min, max, image }) = inserts[id as usize].image {
                    layer.images.push(PlacedImage { handle: id, min: *min, max: *max, image: image.clone() });
                    layer.images_dirty = true;
                }
            }
            layer.prims.append_marked(prim_count as usize);
            layer.tris.append_marked(tri_count as usize);
        });
        kelvin_engine::trace::mark("insert_all: layers filled");
        let layers = &self.layers;
        let big = listed.par_iter().filter(|(_, (prims, tris))| prims.len() + tris.len() > BIG_SLOT).filter_map(|(&id, (prims, tris))| {
            let layer = &layers[slots[id as usize].layer() as usize];
            let prims = &layer.prims.items[prims.start as usize..prims.end as usize];
            let tris = &layer.tris.items[tris.start as usize..tris.end as usize];
            Some((id, bounds_of(prims, tris)?))
        });
        self.big_bounds = Arc::new(big.collect());
        kelvin_engine::trace::mark("insert_all: big bounds");
        self.listed = Arc::new(listed);
        self.slots = Arc::new(slots);
        Arc::make_mut(&mut self.emphasis.items).resize(inserts.len().div_ceil(4), 0);
        self.emphasis.append_marked(inserts.len().div_ceil(4));
        let mut ids: Vec<u32> = Vec::with_capacity(inserts.len());
        let mut last: Option<([u32; 2], u32, u32)> = None;
        for insert in inserts {
            let lod = [insert.lod as f32, insert.fade as f32];
            let id = match last {
                Some((l, t, id)) if l == lod.map(f32::to_bits) && t == insert.tint => id,
                _ => self.look_id(lod, insert.tint),
            };
            last = Some((lod.map(f32::to_bits), insert.tint, id));
            ids.push(id);
        }
        Arc::make_mut(&mut self.look_of.items).extend(ids);
        self.look_of.append_marked(inserts.len());
        self.index.take();
        self.damage = None;
        kelvin_engine::trace::mark("insert_all: looks");
    }

    pub fn insert_lod(&mut self, layer: LayerId, shape: &Shape, lod: f64, fade: f64) -> Handle {
        let handle = self.insert(layer, shape);
        let tint = self.look_at(handle.0).tint;
        let look = self.look_id([lod as f32, fade as f32], tint);
        self.look_of.write(handle.0, look);
        handle
    }

    pub(crate) fn insert_more(&mut self, encoded: &Encoded, inserts: &[Insert], handles: &mut Vec<Handle>) {
        let fresh = inserts.len().saturating_sub(self.free_slots.len());
        if fresh > 0 {
            pool::reserve_slowly(Arc::make_mut(&mut self.slots), fresh);
        }
        for (k, insert) in inserts.iter().enumerate() {
            let id = self.new_slot();
            let (prims, tris) = encoded.part(k);
            self.scratch_prims.clear();
            self.scratch_prims.extend(prims.iter().map(|p| GpuPrim { shape: id, ..*p }));
            self.scratch_tris.clear();
            self.scratch_tris.extend(tris.iter().map(|t| GpuTri { shape: id, ..*t }));
            let layer = insert.layer.0;
            let target = &mut self.layers[layer as usize];
            let prims = target.prims.alloc(&self.scratch_prims);
            let tris = target.tris.alloc(&self.scratch_tris);
            let mut chunks = std::mem::take(&mut self.scratch_boxes);
            chunks.clear();
            chunks.extend(chunk_boxes_of(&self.scratch_prims, &self.scratch_tris));
            let bounds = chunks.iter().map(|&(_, b)| b).reduce(join);
            self.set_slot(id, layer, prims, tris);
            self.keep_bounds(id, bounds);
            if insert.image.is_some() {
                self.place_image(layer, id, insert.image);
            }
            if self.emphasis.items[id as usize / 4] >> ((id % 4) * 8) & 0xFF != 0 {
                self.write_emphasis(id, Emphasis::Normal);
            }
            let lod = [insert.lod as f32, insert.fade as f32];
            self.set_look(id, lod, insert.tint);
            self.index_boxes(id, &chunks);
            self.scratch_boxes = chunks;
            self.damage_slot(id);
            handles.push(Handle(id));
        }
    }

    pub(crate) fn shape_of(&self, handle: Handle) -> (LayerId, usize, usize) {
        let slot = self.slot(handle.0);
        (LayerId(slot.layer), slot.prims.len(), slot.tris.len())
    }

    pub(crate) fn rewrite_encoded(&mut self, handle: Handle, image: Option<&Shape>, encoded: &Encoded, k: usize, lod: f64, fade: f64, tint: u32) {
        let id = handle.0;
        let (prims, tris) = encoded.part(k);
        self.scratch_prims.clear();
        self.scratch_prims.extend(prims.iter().map(|p| GpuPrim { shape: id, ..*p }));
        self.scratch_tris.clear();
        self.scratch_tris.extend(tris.iter().map(|t| GpuTri { shape: id, ..*t }));
        let lod = [lod as f32, fade as f32];
        let slot = self.slot(id);
        let had_image = self.layers[slot.layer as usize].images.iter().any(|placed| placed.handle == id);
        let (old_prims, old_tris) = self.elements(id);
        let same = bytemuck::cast_slice::<GpuPrim, u8>(old_prims) == bytemuck::cast_slice::<GpuPrim, u8>(&self.scratch_prims)
            && bytemuck::cast_slice::<GpuTri, u8>(old_tris) == bytemuck::cast_slice::<GpuTri, u8>(&self.scratch_tris)
            && self.look_at(id).lod == lod
            && self.look_at(id).tint == tint
            && !had_image
            && image.is_none();
        if same {
            return;
        }
        self.settle();
        self.damage_slot(id);
        let target = &mut self.layers[slot.layer as usize];
        let prims = target.prims.rewrite(slot.prims.clone(), &self.scratch_prims);
        let tris = target.tris.rewrite(slot.tris.clone(), &self.scratch_tris);
        self.set_slot(id, slot.layer, prims, tris);
        if had_image || image.is_some() {
            self.place_image(slot.layer, id, image);
        }
        self.place_box(id);
        self.set_look(id, lod, tint);
        self.damage_slot(id);
    }

    pub(crate) fn holds_encoded(&self, handle: Handle, encoded: &Encoded, k: usize, lod: f64, fade: f64, tint: u32) -> bool {
        let id = handle.0;
        let (prims, tris) = encoded.part(k);
        let (old_prims, old_tris) = self.elements(id);
        let look = self.look_at(id);
        let layer = self.slot(id).layer;
        old_prims.len() == prims.len()
            && old_tris.len() == tris.len()
            && look.lod == [lod as f32, fade as f32]
            && look.tint == tint
            && !self.layers[layer as usize].images.iter().any(|placed| placed.handle == id)
            && old_prims.iter().zip(prims).all(|(old, new)| bytemuck::bytes_of(old) == bytemuck::bytes_of(&GpuPrim { shape: id, ..*new }))
            && old_tris.iter().zip(tris).all(|(old, new)| bytemuck::bytes_of(old) == bytemuck::bytes_of(&GpuTri { shape: id, ..*new }))
    }

    fn zoomed_out(&self, id: u32) -> bool {
        self.lod_scale <= self.look_at(id).lod[0]
    }

    pub(crate) fn look_at(&self, id: u32) -> Look {
        self.looks.items[self.look_of.items[id as usize] as usize]
    }

    fn look_id(&mut self, lod: [f32; 2], tint: u32) -> u32 {
        let key = [lod[0].to_bits(), lod[1].to_bits(), tint];
        if let Some(&id) = self.look_ids.get(&key) {
            return id;
        }
        let id = self.looks.alloc(&[Look { lod, tint, spare: 0 }]).start;
        self.look_ids.insert(key, id);
        id
    }

    fn set_look(&mut self, id: u32, lod: [f32; 2], tint: u32) {
        let look = self.look_id(lod, tint);
        if self.look_of.items[id as usize] != look {
            self.look_of.write(id, look);
        }
    }

    fn place_image(&mut self, layer: u32, id: u32, shape: Option<&Shape>) {
        let target = &mut self.layers[layer as usize];
        let before = target.images.len();
        target.images.retain(|placed| placed.handle != id);
        target.images_dirty |= target.images.len() != before;
        if let Some(Shape::Image { min, max, image }) = shape {
            target.images.push(PlacedImage { handle: id, min: *min, max: *max, image: image.clone() });
            target.images_dirty = true;
        }
    }

    pub fn replace(&mut self, handle: Handle, shape: &Shape) {
        if !self.knows(handle) {
            return;
        }
        self.settle();
        self.damage_slot(handle.0);
        self.encode(shape, handle.0);
        let slot = self.slot(handle.0);
        let target = &mut self.layers[slot.layer as usize];
        let prims = target.prims.rewrite(slot.prims, &self.scratch_prims);
        let tris = target.tris.rewrite(slot.tris, &self.scratch_tris);
        self.set_slot(handle.0, slot.layer, prims, tris);
        self.place_image(slot.layer, handle.0, Some(shape));
        self.place_box(handle.0);
        self.damage_slot(handle.0);
    }

    fn place_box(&mut self, id: u32) {
        let mut chunks = std::mem::take(&mut self.scratch_boxes);
        chunks.clear();
        let (prims, tris) = self.elements(id);
        chunks.extend(chunk_boxes_of(prims, tris));
        let bounds = chunks.iter().map(|&(_, b)| b).reduce(join);
        self.keep_bounds(id, bounds);
        self.index_boxes(id, &chunks);
        self.scratch_boxes = chunks;
    }

    fn slot(&self, id: u32) -> Placed {
        let Some(slot) = self.slots.get(id as usize).copied() else {
            return Placed { layer: 0, prims: 0..0, tris: 0..0 };
        };
        let (prims, tris) = match slot.code & FORM {
            0 => (0..0, 0..0),
            ONE_PRIM => (slot.start..slot.start + 1, 0..0),
            ONE_TRI => (0..0, slot.start..slot.start + 1),
            _ => self.listed[&id].clone(),
        };
        Placed { layer: slot.layer(), prims, tris }
    }

    fn set_slot(&mut self, id: u32, layer: u32, prims: Range<u32>, tris: Range<u32>) {
        let slot = Slot::of(layer, &prims, &tris);
        if slot.listed() {
            if self.listed.get(&id) != Some(&(prims.clone(), tris.clone())) {
                Arc::make_mut(&mut self.listed).insert(id, (prims, tris));
            }
        } else if self.listed.contains_key(&id) {
            Arc::make_mut(&mut self.listed).remove(&id);
        }
        if self.slots[id as usize] != slot {
            Arc::make_mut(&mut self.slots)[id as usize] = slot;
        }
    }

    fn keep_bounds(&mut self, id: u32, bounds: Option<(V2, V2)>) {
        let kept = bounds.filter(|_| self.slot(id).is_big());
        if self.big_bounds.get(&id).copied() != kept {
            let big = Arc::make_mut(&mut self.big_bounds);
            match kept {
                Some(b) => big.insert(id, b),
                None => big.remove(&id),
            };
        }
    }

    fn slot_bounds(&self, id: u32) -> Option<(V2, V2)> {
        if (id as usize) >= self.slots.len() {
            return None;
        }
        if self.slot(id).is_big() {
            return self.big_bounds.get(&id).copied();
        }
        let (prims, tris) = self.elements(id);
        bounds_of(prims, tris)
    }

    fn index_boxes(&mut self, id: u32, chunks: &[(u32, (V2, V2))]) {
        if let Some(index) = self.index.get_mut()
            && !chunks.iter().all(|&(chunk, b)| index.add((id, chunk), b))
        {
            self.index.take();
        }
    }

    fn elements(&self, id: u32) -> (&[GpuPrim], &[GpuTri]) {
        let slot = self.slot(id);
        let Some(layer) = self.layers.get(slot.layer as usize) else { return (&[], &[]) };
        (&layer.prims.items[slot.prims.start as usize..slot.prims.end as usize], &layer.tris.items[slot.tris.start as usize..slot.tris.end as usize])
    }

    fn chunk_boxes(&self, id: u32) -> impl Iterator<Item = (u32, (V2, V2))> + '_ {
        let (prims, tris) = self.elements(id);
        chunk_boxes_of(prims, tris)
    }

    fn chunk(&self, id: u32, chunk: u32) -> (&[GpuPrim], &[GpuTri]) {
        let (prims, tris) = self.elements(id);
        let part = |len: usize, k: u32| {
            let start = (k as usize * CHUNK).min(len);
            start..(start + CHUNK).min(len)
        };
        if chunk & TRIS == 0 { (&prims[part(prims.len(), chunk)], &[]) } else { (&[], &tris[part(tris.len(), chunk & !TRIS)]) }
    }

    pub fn remove(&mut self, handle: Handle) {
        if !self.knows(handle) {
            return;
        }
        self.settle();
        self.damage_slot(handle.0);
        let slot = self.slot(handle.0);
        let target = &mut self.layers[slot.layer as usize];
        target.prims.release(slot.prims);
        target.tris.release(slot.tris);
        self.place_image(slot.layer, handle.0, None);
        self.write_emphasis(handle.0, Emphasis::Normal);
        self.set_slot(handle.0, 0, 0..0, 0..0);
        self.keep_bounds(handle.0, None);
        let lod = self.look_at(handle.0).lod;
        self.set_look(handle.0, lod, 0);
        self.free_slots.push(handle.0);
    }

    pub fn serial(&self) -> u64 {
        self.id
    }

    pub fn emphasis(&self, handle: Handle) -> Emphasis {
        dim::decode_emphasis((self.emphasis.items.get(handle.0 as usize / 4).copied().unwrap_or(0) >> ((handle.0 % 4) * 8)) & 0xFF & !MOVING)
    }

    pub fn set_emphasis(&mut self, handle: Handle, emphasis: Emphasis) {
        self.write_emphasis(handle.0, emphasis);
    }

    pub fn set_emphasis_of_many(&mut self, changes: impl Iterator<Item = (Handle, Emphasis)>) {
        let words = Arc::make_mut(&mut self.emphasis.items);
        let mut touched: Vec<Vec<u32>> = vec![Vec::new(); self.layers.len()];
        let mut span: Option<(u32, u32)> = None;
        let mut newly_lit: Vec<u32> = Vec::new();
        for (Handle(id), emphasis) in changes {
            let (word, shift) = (id / 4, (id % 4) * 8);
            let Some(slot) = self.slots.get(id as usize).copied() else { continue };
            let Some(&old) = words.get(word as usize) else { continue };
            let was = (old >> shift) & 0xFF;
            let code = emphasis_code(emphasis);
            let value = (old & !(0xFF << shift)) | ((code | (was & MOVING)) << shift);
            if (was & !MOVING == 1) != (code == 1) {
                touched[slot.layer() as usize].push(id);
            }
            if value != old {
                if old == 0 {
                    newly_lit.push(word);
                }
                words[word as usize] = value;
                span = Some(span.map_or((word, word), |(lo, hi)| (lo.min(word), hi.max(word))));
            }
        }
        if let Some((lo, hi)) = span {
            self.damage = None;
            self.emphasis.mark(lo..hi + 1);
        }
        newly_lit.into_iter().for_each(|word| self.note_lit(word));
        let words = &self.emphasis.items;
        let lit = |id: u32| (words[(id / 4) as usize] >> ((id % 4) * 8)) & 0xFF & !MOVING == 1;
        for (layer, ids) in self.layers.iter_mut().zip(touched).filter(|(_, ids)| !ids.is_empty()) {
            layer.highlighted.retain(|&id| lit(id));
            layer.highlighted.append(&mut ids.into_iter().filter(|&id| lit(id)).collect());
        }
    }

    #[cfg(test)]
    pub(crate) fn emphasis_words(&self) -> &[u32] {
        &self.emphasis.items
    }

    #[cfg(test)]
    pub(crate) fn lit_words_cover_the_lit(&self) -> bool {
        let lit: std::collections::HashSet<u32> = self.lit_words.iter().copied().collect();
        self.emphasis.items.iter().enumerate().all(|(k, &word)| word == 0 || lit.contains(&(k as u32)))
    }

    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }

    fn note_lit(&mut self, word: u32) {
        self.lit_words.push(word);
        if self.lit_words.len() > self.emphasis.items.len() {
            self.lit_words.sort_unstable();
            self.lit_words.dedup();
        }
    }

    pub(crate) fn lod_of(&self, handle: Handle) -> f32 {
        self.look_at(handle.0).lod[0]
    }

    pub fn bounds(&self, handle: Handle) -> Option<(V2, V2)> {
        let (lo, hi) = self.slot_bounds(handle.0)?;
        let by = if self.is_moving(handle.0) { self.moved() } else { V2::ZERO };
        Some((lo + by, hi + by))
    }

    fn write_emphasis(&mut self, id: u32, emphasis: Emphasis) {
        let Some(slot) = self.slots.get(id as usize).copied() else { return };
        let code = emphasis_code(emphasis);
        let word = id / 4;
        let shift = (id % 4) * 8;
        let was = (self.emphasis.items[word as usize] >> shift) & 0xFF;
        let value = (self.emphasis.items[word as usize] & !(0xFF << shift)) | ((code | (was & MOVING)) << shift);
        if (was & !MOVING == 1) != (code == 1) {
            let layer = &mut self.layers[slot.layer() as usize];
            if code == 1 {
                layer.highlighted.insert(id);
            } else {
                layer.highlighted.remove(&id);
            }
        }
        if value != self.emphasis.items[word as usize] {
            if self.emphasis.items[word as usize] == 0 {
                self.note_lit(word);
            }
            self.emphasis.write(word, value);
            self.damage_slot(id);
        }
    }

    pub(crate) fn take_damage(&mut self) -> Option<Vec<(u32, (V2, V2))>> {
        self.damage.replace(Vec::new())
    }

    pub fn clear_emphasis(&mut self) {
        self.settle();
        let mut lit: Vec<(u32, u32)> = std::mem::take(&mut self.lit_words).into_iter().map(|k| (k, self.emphasis.items[k as usize])).filter(|&(_, word)| word != 0).collect();
        lit.sort_unstable_by_key(|&(k, _)| k);
        lit.dedup_by_key(|&mut (k, _)| k);
        for (k, word) in lit {
            self.emphasis.write(k, 0);
            (0..4).filter(|byte| (word >> (byte * 8)) & 0xFF != 0).for_each(|byte| self.damage_slot(k * 4 + byte));
        }
        self.layers.iter_mut().for_each(|layer| layer.highlighted.clear());
        self.dim_normal = false;
        self.dim_override = None;
    }

    pub fn share_with(&mut self, base: &Scene) {
        self.emphasis.share_with(&base.emphasis);
        self.looks.share_with(&base.looks);
        self.look_of.share_with(&base.look_of);
        self.layers.par_iter_mut().zip(base.layers.par_iter()).for_each(|(layer, old)| {
            layer.prims.share_with(&old.prims);
            layer.tris.share_with(&old.tris);
        });
    }

    pub(crate) fn mark_whole(&mut self, layers: impl Iterator<Item = usize>) {
        for i in layers {
            if let Some(layer) = self.layers.get_mut(i) {
                layer.prims.dirty = vec![0..layer.prims.items.len() as u32];
                layer.tris.dirty = vec![0..layer.tris.items.len() as u32];
                layer.palette_dirty = true;
            }
        }
    }

    pub(crate) fn staged_written(&mut self) {
        if let Some(staged) = &self.staged {
            for i in staged.layers() {
                let layer = &mut self.layers[i];
                layer.prims.dirty.clear();
                layer.tris.dirty.clear();
                layer.palette_dirty = false;
            }
        }
    }

    pub fn inherit_upload(&mut self, mut uploaded: Scene) {
        let mut exact = [self.emphasis.inherit(&mut uploaded.emphasis), self.looks.inherit(&mut uploaded.looks), self.look_of.inherit(&mut uploaded.look_of)].iter().all(|&kept| kept);
        exact &= self.layers.len() == uploaded.layers.len();
        for (layer, old) in self.layers.iter_mut().zip(&mut uploaded.layers) {
            exact &= layer.prims.inherit(&mut old.prims);
            exact &= layer.tris.inherit(&mut old.tris);
            let same = |a: &PlacedImage, b: &PlacedImage| (a.handle, a.min, a.max) == (b.handle, b.min, b.max) && Arc::ptr_eq(&a.image, &b.image);
            let same_images = layer.images.len() == old.images.len() && layer.images.iter().zip(&old.images).all(|(a, b)| same(a, b));
            layer.images_dirty = if same_images { old.images_dirty } else { true };
            layer.palette_dirty = if layer.palette == old.palette { old.palette_dirty } else { true };
            exact &= same_images && layer.palette == old.palette;
        }
        if let Some(lost) = uploaded.staged.take() {
            self.mark_whole(lost.layers());
        }
        self.staged_written();
        match (exact, self.damage.as_mut(), uploaded.damage.as_ref()) {
            (true, Some(list), Some(pending)) => {
                list.extend(pending.iter().copied());
                if list.len() > DAMAGE_LIMIT {
                    self.damage = None;
                }
            }
            _ => self.damage = None,
        }
        std::thread::spawn(move || drop(uploaded));
    }

    fn encode(&mut self, shape: &Shape, id: u32) {
        self.scratch_prims.clear();
        self.scratch_tris.clear();
        encode::encode(shape, id, &mut self.scratch_prims, &mut self.scratch_tris);
    }
}

fn chunk_boxes_of<'a>(prims: &'a [GpuPrim], tris: &'a [GpuTri]) -> impl Iterator<Item = (u32, (V2, V2))> + 'a {
    let prims = prims.chunks(CHUNK).enumerate().filter_map(|(k, c)| Some((k as u32, c.iter().map(hit::prim_bounds).reduce(join)?)));
    let tris = tris.chunks(CHUNK).enumerate().filter_map(|(k, c)| Some((TRIS | k as u32, c.iter().map(hit::tri_bounds).reduce(join)?)));
    prims.chain(tris)
}

fn bounds_of(prims: &[GpuPrim], tris: &[GpuTri]) -> Option<(V2, V2)> {
    prims.iter().map(hit::prim_bounds).chain(tris.iter().map(hit::tri_bounds)).reduce(join)
}

impl Clone for Scene {
    fn clone(&self) -> Scene {
        Scene {
            background: self.background,
            dim_normal: self.dim_normal,
            dim_override: self.dim_override,
            dim_preview: self.dim_preview,
            mirror: self.mirror,
            lod_scale: self.lod_scale,
            faint_alpha: self.faint_alpha,
            min_line_px: self.min_line_px,
            layers: self.layers.clone(),
            order: self.order.clone(),
            slots: self.slots.clone(),
            listed: self.listed.clone(),
            big_bounds: self.big_bounds.clone(),
            free_slots: self.free_slots.clone(),
            emphasis: self.emphasis.clone(),
            lit_words: self.lit_words.clone(),
            looks: self.looks.clone(),
            look_of: self.look_of.clone(),
            look_ids: self.look_ids.clone(),
            scratch_prims: Vec::new(),
            scratch_tris: Vec::new(),
            scratch_boxes: Vec::new(),
            index: OnceLock::new(),
            damage: self.damage.clone(),
            moving: self.moving.clone(),
            id: self.id,
            staged: None,
        }
    }
}

#[cfg(test)]
mod tests;
