use std::ops::Range;

use super::*;

pub(super) struct Grown {
    pub(super) buffer: wgpu::Buffer,
    pub(super) bytes: u64,
    pub(super) label: &'static str,
    pub(super) limit: u64,
    pub(super) floor: u64,
}

pub(super) struct Lists {
    pub(super) of: Vec<bool>,
    pub(super) rest: Grown,
    pub(super) counts: [u32; 2],
    pub(super) bind: wgpu::BindGroup,
}

pub(super) struct Coverage {
    pub(super) texture: wgpu::Texture,
    pub(super) sample: wgpu::TextureView,
    pub(super) slices: Vec<wgpu::TextureView>,
    pub(super) size: (u32, u32),
}

impl Grown {
    pub(super) fn new(device: &wgpu::Device, label: &'static str, bytes: u64, limit: u64) -> Grown {
        Grown { buffer: storage_buffer(device, label, bytes.min(limit)), bytes: bytes.min(limit), label, limit, floor: 0 }
    }

    pub(super) fn empty(empty: &wgpu::Buffer, label: &'static str, floor: u64, limit: u64) -> Grown {
        Grown { buffer: empty.clone(), bytes: 0, label, limit, floor: floor.min(limit) }
    }

    pub(super) fn write<T: Pod>(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, items: &[T], dirty: Option<Vec<Range<u32>>>) -> bool {
        let item = std::mem::size_of::<T>() as u64;
        let items = &items[..items.len().min((self.limit / item) as usize)];
        let needed = items.len() as u64 * item;
        let grew = needed > self.bytes;
        if grew {
            let slack = if self.bytes == 0 { needed / 64 } else { needed / 8 };
            self.bytes = (needed + slack).max(self.bytes + self.bytes / 8).max(self.floor).next_multiple_of(16).min(self.limit);
            self.buffer = storage_buffer(device, self.label, self.bytes);
        }
        match dirty {
            Some(ranges) if !grew => {
                for r in joined(ranges, (WRITE_GAP / item) as u32) {
                    let end = (r.end as usize).min(items.len());
                    if (r.start as usize) < end {
                        queue.write_buffer(&self.buffer, u64::from(r.start) * item, bytemuck::cast_slice(&items[r.start as usize..end]));
                    }
                }
            }
            _ => {
                if !items.is_empty() {
                    queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(items));
                }
            }
        }
        grew
    }
}

const WRITE_GAP: u64 = 64 << 10;

fn joined(ranges: Vec<Range<u32>>, gap: u32) -> Vec<Range<u32>> {
    let mut spans: Vec<Range<u32>> = Vec::with_capacity(ranges.len());
    for r in ranges {
        match spans.last_mut() {
            Some(last) if r.start >= last.start && r.start <= last.end.saturating_add(gap) => last.end = last.end.max(r.end),
            _ => spans.push(r),
        }
    }
    spans
}

pub(super) fn is_lean(kind: u32) -> bool {
    matches!(kind & 0xFF, KIND_SEGMENT | KIND_EDGE)
}

impl Lists {
    pub(super) fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, limit: u64, empty: &wgpu::Buffer) -> Lists {
        let rest = Grown::empty(empty, "kelvin rest list", 64 * 4, limit);
        let bind = list_bind(device, layout, &rest);
        Lists { of: Vec::new(), rest, counts: [0; 2], bind }
    }

    pub(super) fn holds(&self, prims: &[GpuPrim], range: &Range<u32>) -> bool {
        let end = (range.end as usize).min(prims.len());
        let start = (range.start as usize).min(end);
        prims[start..end].iter().zip(&self.of[start..end]).all(|(p, &lean)| p.kind & 0xFF == 0 || is_lean(p.kind) == lean)
    }

    pub(super) fn sort(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, layout: &wgpu::BindGroupLayout, prims: &[GpuPrim]) {
        self.of = prims.iter().map(|p| is_lean(p.kind)).collect();
        let rest: Vec<u32> = (0..prims.len() as u32).filter(|&k| !self.of[k as usize]).collect();
        if self.rest.write(device, queue, &rest, None) {
            self.bind = list_bind(device, layout, &self.rest);
        }
        self.counts = [(prims.len() - rest.len()) as u32, rest.len() as u32];
    }
}

pub(super) fn list_bind(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, list: &Grown) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("kelvin list"), layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: list.buffer.as_entire_binding() }] })
}

impl Coverage {
    pub(super) fn new(device: &wgpu::Device, size: (u32, u32), slices: u32, format: wgpu::TextureFormat, label: &'static str) -> Coverage {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: slices },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let sample = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let slices = (0..slices)
            .map(|k| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: k,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        Coverage { texture, sample, slices, size }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Extent {
    pub(super) lo: [f64; 2],
    pub(super) hi: [f64; 2],
}

impl Extent {
    pub(super) const EMPTY: Extent = Extent { lo: [f64::INFINITY; 2], hi: [f64::NEG_INFINITY; 2] };

    pub(super) fn join(self, other: Extent) -> Extent {
        let ([ax0, ay0], [ax1, ay1], [bx0, by0], [bx1, by1]) = (self.lo, self.hi, other.lo, other.hi);
        Extent { lo: [ax0.min(bx0), ay0.min(by0)], hi: [ax1.max(bx1), ay1.max(by1)] }
    }

    pub(super) fn add(self, p: [i32; 2]) -> Extent {
        let p = p.map(f64::from);
        self.join(Extent { lo: p, hi: p })
    }

    pub(super) fn area(self) -> f64 {
        let ([x0, y0], [x1, y1]) = (self.lo, self.hi);
        (x1 - x0).max(0.0) * (y1 - y0).max(0.0)
    }
}

pub(super) fn scan_layer(prims: &[GpuPrim], tris: &[GpuTri], prim_ranges: &[Range<u32>], tri_ranges: &[Range<u32>], (look_of, looks): (&[u32], &[Look])) -> (f32, Extent) {
    let shape_lod = |shape: u32| look_of.get(shape as usize).map_or(f32::NEG_INFINITY, |&k| looks[k as usize].lod[0]);
    let clip = |len: usize, r: &Range<u32>| (r.start as usize).min(len)..(r.end as usize).min(len);
    let live_prims = prim_ranges.iter().flat_map(|r| &prims[clip(prims.len(), r)]).filter(|p| p.kind & 0xFF != 0).map(|p| (shape_lod(p.shape), p.p0));
    let all_tris = tri_ranges.iter().flat_map(|r| &tris[clip(tris.len(), r)]).map(|t| (shape_lod(t.shape), t.v[0]));
    live_prims.chain(all_tris).fold((f32::INFINITY, Extent::EMPTY), |(floor, extent), (lod, at)| (floor.min(lod), extent.add(at)))
}

pub(super) fn storage_buffer(device: &wgpu::Device, label: &'static str, bytes: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.max(16),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

pub(super) fn layer_bind(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, buffers: [&Grown; 4]) -> wgpu::BindGroup {
    let entries: Vec<wgpu::BindGroupEntry> = buffers.into_iter().zip(0..).map(|(b, binding)| wgpu::BindGroupEntry { binding, resource: b.buffer.as_entire_binding() }).collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("kelvin layer"), layout, entries: &entries })
}
