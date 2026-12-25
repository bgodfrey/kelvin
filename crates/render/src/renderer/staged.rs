use std::sync::atomic::{AtomicU64, Ordering};

use rayon::prelude::*;

use super::*;
use crate::scene::Layer;

const STAGED_ITEMS: u64 = 32_768;

static SERIALS: AtomicU64 = AtomicU64::new(1);

pub(super) fn next_serial() -> u64 {
    SERIALS.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone)]
pub struct Stager {
    serial: u64,
    device: wgpu::Device,
    queue: wgpu::Queue,
    layer_layout: wgpu::BindGroupLayout,
    list_layout: wgpu::BindGroupLayout,
    empty: wgpu::Buffer,
    max_binding: u64,
}

pub struct Staged {
    serial: u64,
    layers: Vec<(usize, LayerBuffers)>,
}

impl Staged {
    pub(crate) fn layers(&self) -> impl Iterator<Item = usize> + '_ {
        self.layers.iter().map(|&(i, _)| i)
    }
}

fn changed_items(layer: &Layer) -> u64 {
    layer.prims.unshared() + layer.tris.unshared()
}

impl Stager {
    pub fn stage(&self, scene: &mut Scene) {
        self.stage_from(scene, STAGED_ITEMS);
    }

    pub fn stage_whole(&self, scene: &mut Scene) {
        self.stage_from(scene, 1);
        scene.staged_written();
    }

    fn stage_from(&self, scene: &mut Scene, least: u64) {
        let lods = (&scene.look_of.items[..], &scene.looks.items[..]);
        let prim_room = (self.max_binding / std::mem::size_of::<GpuPrim>() as u64) as usize;
        let tri_room = (self.max_binding / std::mem::size_of::<GpuTri>() as u64) as usize;
        let layers: Vec<(usize, LayerBuffers)> = scene
            .layers
            .par_iter()
            .enumerate()
            .filter(|(_, layer)| layer.images.is_empty() && layer.prims.items.len() <= prim_room && layer.tris.items.len() <= tri_room && changed_items(layer) >= least)
            .map(|(i, layer)| (i, self.layer(&layer.prims.items, &layer.tris.items, &layer.palette, lods)))
            .collect();
        if !layers.is_empty() {
            scene.staged = Some(Staged { serial: self.serial, layers });
        }
    }

    fn layer(&self, prims: &[GpuPrim], tris: &[GpuTri], palette: &[[f32; 4]], lods: (&[u32], &[Look])) -> LayerBuffers {
        let (device, queue) = (&self.device, &self.queue);
        let mut prim_buffer = Grown::empty(&self.empty, "kelvin prims", 64 * std::mem::size_of::<GpuPrim>() as u64, self.max_binding);
        let mut tri_buffer = Grown::empty(&self.empty, "kelvin tris", 64 * std::mem::size_of::<GpuTri>() as u64, self.max_binding);
        let mut palette_buffer = Grown::empty(&self.empty, "kelvin palette", 16 * std::mem::size_of::<[f32; 4]>() as u64, self.max_binding);
        let pages = Grown::empty(&self.empty, "kelvin pages", 16, self.max_binding);
        prim_buffer.write(device, queue, prims, None);
        tri_buffer.write(device, queue, tris, None);
        palette_buffer.write(device, queue, palette, None);
        let whole = [0..u32::MAX];
        let (lod_floor, extent) = scan_layer(prims, tris, &whole, &whole, lods);
        let mut lean = Lists::new(device, &self.list_layout, self.max_binding, &self.empty);
        lean.sort(device, queue, &self.list_layout, prims);
        let mut chunks = Chunks::default();
        chunks.write(prims, tris, None);
        let bind = layer_bind(device, &self.layer_layout, [&prim_buffer, &tri_buffer, &palette_buffer, &pages]);
        LayerBuffers {
            prims: prim_buffer,
            tris: tri_buffer,
            palette: palette_buffer,
            pages,
            chunks,
            tinted: !palette.is_empty(),
            bind,
            prim_count: prims.len() as u32,
            tri_count: tris.len() as u32,
            images: Vec::new(),
            lod_floor,
            extent,
            scanned: true,
            lean,
        }
    }
}

impl Renderer {
    pub fn stager(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Stager {
        Stager {
            serial: self.serial,
            device: device.clone(),
            queue: queue.clone(),
            layer_layout: self.pipelines.layer_layout.clone(),
            list_layout: self.pipelines.list_layout.clone(),
            empty: self.empty.clone(),
            max_binding: self.max_binding,
        }
    }

    pub fn makes(&self, stager: &Stager) -> bool {
        stager.serial == self.serial
    }

    pub(super) fn adopt(&mut self, device: &wgpu::Device, staged: Staged, scene: &mut Scene) {
        if staged.serial != self.serial {
            scene.mark_whole(staged.layers());
            return;
        }
        let mut replaced = Vec::with_capacity(staged.layers.len());
        for (index, layer) in staged.layers {
            self.grow_layers(device, index + 1);
            replaced.push(std::mem::replace(&mut self.layers[index], layer));
        }
        std::thread::spawn(move || drop(replaced));
        self.changed = true;
        self.damage = None;
    }
}
