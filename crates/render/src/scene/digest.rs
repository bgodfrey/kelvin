use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use super::*;
use crate::encode::KIND_RECT;

impl Scene {
    pub fn digest(&self) -> Vec<u64> {
        let floats = |h: &mut DefaultHasher, values: &[f32]| values.iter().for_each(|v| v.to_bits().hash(h));
        let mut out: Vec<u64> = self
            .layers
            .iter()
            .map(|layer| {
                let mut h = DefaultHasher::new();
                floats(&mut h, &layer.style.color);
                floats(&mut h, &[layer.style.opacity]);
                layer.style.visible.hash(&mut h);
                layer.palette.iter().for_each(|c| floats(&mut h, c));
                record_bytes(&layer.prims.items).as_slice().hash(&mut h);
                bytemuck::cast_slice::<GpuTri, u8>(&layer.tris.items).hash(&mut h);
                layer.prims.live.hash(&mut h);
                layer.tris.live.hash(&mut h);
                layer.prims.free.hash(&mut h);
                layer.tris.free.hash(&mut h);
                merge_dirty(layer.prims.dirty.clone()).hash(&mut h);
                merge_dirty(layer.tris.dirty.clone()).hash(&mut h);
                for placed in &layer.images {
                    (placed.handle, placed.min, placed.max, placed.image.width, placed.image.height, &placed.image.rgba).hash(&mut h);
                }
                layer.knockout.map(|k| (k.group, k.clear)).hash(&mut h);
                (layer.diff, layer.backdrop).hash(&mut h);
                h.finish()
            })
            .collect();
        let mut h = DefaultHasher::new();
        floats(&mut h, &self.background);
        floats(&mut h, &[self.lod_scale, self.faint_alpha, self.min_line_px]);
        (self.dim_normal, self.dim_preview, self.dim_override.map(f32::to_bits), self.mirror, &self.order, &self.free_slots).hash(&mut h);
        for id in 0..self.slots.len() as u32 {
            let slot = self.slot(id);
            (slot.layer, &slot.prims, &slot.tris, self.slot_bounds(id)).hash(&mut h);
        }
        self.emphasis.items.hash(&mut h);
        let looks: Vec<Look> = self.look_of.items.iter().map(|&k| self.looks[k]).collect();
        looks.iter().for_each(|l| floats(&mut h, &l.lod));
        looks.iter().map(|l| l.tint).collect::<Vec<u32>>().hash(&mut h);
        let looked = merge_dirty(self.look_of.dirty.clone());
        (merge_dirty(self.emphasis.dirty.clone()), &looked, &looked).hash(&mut h);
        out.push(h.finish());
        out
    }

    pub fn digest_drawn(&self) -> Vec<u64> {
        let mut drawn = self.clone();
        for pool in [&mut drawn.emphasis.dirty, &mut drawn.look_of.dirty] {
            pool.clear();
        }
        drawn.looks.dirty.clear();
        for layer in &mut drawn.layers {
            layer.prims.dirty.clear();
            layer.tris.dirty.clear();
        }
        drawn.digest()
    }

    pub(crate) fn slot_contents(&self) -> Vec<Option<(LayerId, u64)>> {
        let free: HashSet<u32> = self.free_slots.iter().copied().collect();
        (0..self.slots.len() as u32)
            .into_par_iter()
            .map(|id| {
                if free.contains(&id) {
                    return None;
                }
                let layer = self.slots[id as usize].layer();
                let (prims, tris) = self.elements(id);
                let mut h = DefaultHasher::new();
                prims.iter().for_each(|p| bytemuck::bytes_of(&GpuPrim { shape: 0, ..*p }).hash(&mut h));
                tris.iter().for_each(|t| bytemuck::bytes_of(&GpuTri { shape: 0, ..*t }).hash(&mut h));
                let look = self.look_at(id);
                look.lod.map(f32::to_bits).hash(&mut h);
                look.tint.hash(&mut h);
                EmphasisByte::of(id).read(&self.emphasis.items).hash(&mut h);
                let image = self.layers[layer.index()].images.iter().find(|placed| placed.handle == id);
                image.map(|placed| (placed.min, placed.max, placed.image.width, placed.image.height, &placed.image.rgba)).hash(&mut h);
                Some((layer, h.finish()))
            })
            .collect()
    }

    pub(crate) fn layer_look(&self, layer: usize) -> u64 {
        let layer = &self.layers[layer];
        let mut h = DefaultHasher::new();
        layer.style.color.map(f32::to_bits).hash(&mut h);
        (layer.style.opacity.to_bits(), layer.style.visible, layer.knockout.map(|k| (k.group, k.clear)), layer.diff, layer.backdrop).hash(&mut h);
        layer.palette.iter().for_each(|c| c.map(f32::to_bits).hash(&mut h));
        h.finish()
    }

    pub(crate) fn look(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.background.map(f32::to_bits).hash(&mut h);
        [self.lod_scale, self.faint_alpha, self.min_line_px].map(f32::to_bits).hash(&mut h);
        (self.dim_normal, self.dim_preview, self.dim_override.map(f32::to_bits), self.mirror).hash(&mut h);
        h.finish()
    }
}

fn record_bytes(prims: &[GpuPrim]) -> Vec<u8> {
    let record = |p: &GpuPrim| {
        let (center, turn) = if p.kind & 0xFF == KIND_RECT { ([0, 0], p.p2) } else { (p.p2, [0, 0]) };
        let ([x0, y0], [x1, y1], [cx, cy], [cos, sin]) = (p.p0, p.p1, center, turn);
        [x0, y0, x1, y1, cx, cy, p.i0, p.i1, cos, sin, p.kind as i32, p.shape as i32]
    };
    prims.iter().flat_map(|p| record(p).into_iter().flat_map(i32::to_ne_bytes)).collect()
}
