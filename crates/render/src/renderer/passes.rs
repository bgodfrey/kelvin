use std::ops::Range;


use super::*;

impl Renderer {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_coverage(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        visible: &[(usize, bool)],
        slices: Range<u32>,
        hidden: &[bool],
        culled: &[bool],
        regions: &[(u32, Option<[u32; 4]>)],
    ) {
        self.draw_coverage_of(encoder, visible, slices, hidden, culled, regions, None);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_coverage_of(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        visible: &[(usize, bool)],
        slices: Range<u32>,
        hidden: &[bool],
        culled: &[bool],
        regions: &[(u32, Option<[u32; 4]>)],
        only: Option<&[bool]>,
    ) {
        let coverage = self.coverage.as_ref().expect("coverage target made in render_layers");
        let whole = only.is_none() && matches!(regions, [(_, None)]);
        let load = if whole { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) } else { wgpu::LoadOp::Load };
        let views = coverage.slices.iter().chain(self.more_coverage.iter().flat_map(|c| &c.slices));
        for (slice, view) in views.enumerate().take(slices.end as usize).skip(slices.start as usize) {
            let lanes = slice * 4..(slice * 4 + 4).min(visible.len());
            let items: Vec<(usize, usize)> = lanes.map(|k| (visible[k].0, k % 4)).filter(|&(i, _)| only.is_none_or(|only| only[i])).collect();
            let clear = match only {
                Some(_) => match items.iter().fold(0, |m, &(_, lane)| m | 1 << lane) {
                    0 => continue,
                    mask => self.clear_masked[mask as usize].as_ref().expect("masked clear made before the draw"),
                },
                None => &self.clear_pipeline,
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("kelvin coverage"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: self.render_stamps(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_viewport(0.0, 0.0, self.used.0 as f32, self.used.1 as f32, 0.0, 1.0);
            for &(offset, scissor) in regions {
                if let Some([x0, y0, x1, y1]) = scissor {
                    pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                }
                if !whole {
                    pass.set_pipeline(clear);
                    pass.draw(0..3, 0..1);
                }
                pass.set_bind_group(0, self.shared.as_ref(), &[offset]);
                for &(index, pipeline) in &items {
                    if hidden[index] {
                        continue;
                    }
                    let layer = &self.layers[index];
                    pass.set_bind_group(1, &layer.bind, &[]);
                    if let Some(culls) = self.culls.as_ref().filter(|_| culled[index]) {
                        if layer.prim_count > 0 {
                            pass.set_pipeline(&self.listed_pipelines[pipeline]);
                            pass.set_bind_group(2, &culls.binds[index][0].1, &[]);
                            pass.draw_indirect(culls.arguments(), draw_slot(index, 0));
                        }
                        if layer.tri_count > 0 {
                            pass.set_pipeline(&self.listed_tri_pipelines[pipeline]);
                            pass.set_bind_group(2, &culls.binds[index][1].1, &[]);
                            pass.draw_indirect(culls.arguments(), draw_slot(index, 1));
                        }
                        continue;
                    }
                    let [lean, rest] = layer.lean.counts;
                    if lean > 0 {
                        pass.set_pipeline(&self.lean_pipelines[pipeline]);
                        pass.set_bind_group(2, &layer.lean.bind, &[]);
                        pass.draw(0..PRIM_VERTICES, 0..layer.prim_count);
                    }
                    if rest > 0 {
                        pass.set_pipeline(&self.listed_pipelines[pipeline]);
                        pass.set_bind_group(2, &layer.lean.bind, &[]);
                        pass.draw(0..PRIM_VERTICES, 0..rest);
                    }
                    if layer.tri_count > 0 {
                        pass.set_pipeline(&self.tri_pipelines[pipeline]);
                        pass.draw(0..layer.tri_count * 3, 0..1);
                    }
                }
            }
        }
    }

    pub(super) fn clear_lanes(&self, encoder: &mut wgpu::CommandEncoder, masks: &[u32]) {
        let Some(target) = self.lit.as_ref() else { return };
        for (view, &mask) in target.slices.iter().zip(masks) {
            if mask == 0 {
                continue;
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("kelvin lit clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: self.render_stamps(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(self.clear_masked[mask as usize].as_ref().expect("masked clear made before the draw"));
            pass.draw(0..3, 0..1);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_lit(&self, encoder: &mut wgpu::CommandEncoder, lit: &[Lit], hidden: &[bool], culled: &[bool], regions: &[(u32, Option<[u32; 4]>)], only: Option<&[bool]>) {
        let Some(target) = self.lit.as_ref() else { return };
        let whole = regions.iter().all(|r| r.1.is_none()) && only.is_none();
        for (slice, view) in target.slices.iter().enumerate() {
            let items: Vec<&Lit> = lit.iter().filter(|l| l.slot as usize / 4 == slice && only.is_none_or(|only| only[l.layer])).collect();
            if items.is_empty() {
                continue;
            }
            let load = if whole { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) } else { wgpu::LoadOp::Load };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("kelvin lit"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: self.render_stamps(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_viewport(0.0, 0.0, self.used.0 as f32, self.used.1 as f32, 0.0, 1.0);
            for &(offset, scissor) in regions {
                if let Some([x0, y0, x1, y1]) = scissor {
                    pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                }
                if !whole {
                    let clear = match only {
                        Some(_) => self.clear_masked[items.iter().fold(0, |m, l| m | 1 << (l.slot % 4)) as usize].as_ref().expect("masked clear made before the draw"),
                        None => &self.clear_pipeline,
                    };
                    pass.set_pipeline(clear);
                    pass.draw(0..3, 0..1);
                }
                pass.set_bind_group(0, self.shared.as_ref(), &[offset]);
                for &lit in &items {
                    let (index, lane) = (lit.layer, lit.slot as usize % 4);
                    let layer = &self.layers[index];
                    if hidden[index] {
                        continue;
                    }
                    pass.set_bind_group(1, &layer.bind, &[]);
                    if let Some(culls) = self.culls.as_ref().filter(|_| culled[index]) {
                        if layer.prim_count > 0 {
                            pass.set_pipeline(&self.lit_pipelines[1][lane]);
                            pass.set_bind_group(2, &culls.binds[index][0].1, &[]);
                            pass.draw_indirect(culls.arguments(), draw_slot(index, 0));
                        }
                        if layer.tri_count > 0 {
                            pass.set_pipeline(&self.lit_pipelines[3][lane]);
                            pass.set_bind_group(2, &culls.binds[index][1].1, &[]);
                            pass.draw_indirect(culls.arguments(), draw_slot(index, 1));
                        }
                        continue;
                    }
                    pass.set_pipeline(&self.lit_pipelines[0][lane]);
                    for range in &lit.ranges[0] {
                        let end = range.end.min(layer.prim_count);
                        if range.start < end {
                            pass.draw(0..PRIM_VERTICES, range.start..end);
                        }
                    }
                    pass.set_pipeline(&self.lit_pipelines[2][lane]);
                    for range in &lit.ranges[1] {
                        let end = range.end.min(layer.tri_count);
                        if range.start < end {
                            pass.draw(range.start * 3..end * 3, 0..1);
                        }
                    }
                }
            }
        }
    }

    pub(super) fn cull(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, layers: &[usize], offset: u32, views: &[View]) {
        let counts: Vec<[u32; 2]> = self.layers.iter().map(|l| [l.prim_count, l.tri_count]).collect();
        let grown = self.culls.as_ref().is_none_or(|c| c.caps.len() != counts.len() || counts.iter().zip(&c.caps).any(|(n, cap)| n[0] > cap[0] || n[1] > cap[1]));
        if grown {
            self.cull_allocations += 1;
            let caps: Vec<[u32; 2]> = counts.iter().map(|c| c.map(|n| (n + n / 8).next_multiple_of(CULL_GROUP * 16).max(CULL_GROUP * 16))).collect();
            let rooms: Vec<[u64; 2]> = caps.iter().map(|c| c.map(|n| u64::from(n) * 4)).collect();
            let list = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("kelvin cull list"),
                size: rooms.iter().flatten().sum::<u64>().max(4),
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            });
            let draws_size = (counts.len().max(1) as u64) * 2 * DRAW_STRIDE;
            let draws = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("kelvin cull draws"),
                size: draws_size,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            let copied = self.copy_cull_draws.then(|| {
                device.create_buffer(&wgpu::BufferDescriptor { label: Some("kelvin cull arguments"), size: draws_size, usage: wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
            });
            let mut start_words = vec![0u32; (draws_size / 4) as usize];
            for (i, count) in counts.iter().enumerate() {
                for (kind, (&n, vertices)) in count.iter().zip([PRIM_VERTICES, 3]).enumerate() {
                    let at = (draw_slot(i, kind) / 4) as usize;
                    start_words[at] = vertices;
                    start_words[at + 4] = n;
                }
            }
            let start = device.create_buffer(&wgpu::BufferDescriptor { label: Some("kelvin cull start"), size: draws_size, usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST, mapped_at_creation: true });
            start.slice(..).get_mapped_range_mut().expect("the cull start buffer is mapped at creation").copy_from_slice(bytemuck::cast_slice(&start_words));
            start.unmap();
            let align = u64::from(device.limits().min_storage_buffer_offset_alignment);
            let mut slot_bytes = 0;
            let windows: Vec<[u64; 2]> = caps
                .iter()
                .map(|c| {
                    c.map(|n| {
                        let at = slot_bytes;
                        slot_bytes += (u64::from(n.div_ceil(CULL_GROUP)) * 4).max(4).next_multiple_of(align);
                        at
                    })
                })
                .collect();
            let near = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("kelvin cull near"),
                size: slot_bytes.max(align) * VIEW_SLOTS,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let mut at = 0;
            let binds = rooms
                .iter()
                .enumerate()
                .map(|(i, room)| {
                    [0, 1].map(|kind| {
                        let region = wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &list, offset: at, size: wgpu::BufferSize::new(room[kind]) });
                        let draw = wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &draws, offset: draw_slot(i, kind), size: wgpu::BufferSize::new(32) });
                        let window = wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &near, offset: 0, size: wgpu::BufferSize::new((u64::from(caps[i][kind].div_ceil(CULL_GROUP)) * 4).max(4)) });
                        at += room[kind];
                        let cull = device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("kelvin cull"),
                            layout: &self.cull_layout,
                            entries: &[wgpu::BindGroupEntry { binding: 1, resource: region.clone() }, wgpu::BindGroupEntry { binding: 2, resource: draw }, wgpu::BindGroupEntry { binding: 3, resource: window }],
                        });
                        let listed = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("kelvin list"), layout: &self.list_layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: region }] });
                        (cull, listed)
                    })
                })
                .collect();
            self.culls = Some(Culls { counts: counts.clone(), caps, start, draws, copied, near, windows, slot_bytes: slot_bytes.max(align), binds });
        }
        if let Some(culls) = self.culls.as_mut().filter(|c| c.counts != counts) {
            for (i, now) in counts.iter().enumerate() {
                for kind in 0..2 {
                    if culls.counts[i][kind] != now[kind] {
                        queue.write_buffer(&culls.start, draw_slot(i, kind) + 16, bytemuck::bytes_of(&now[kind]));
                    }
                }
            }
            culls.counts = counts;
        }
        let culls = self.culls.as_ref().expect("cull buffers made above");
        let moving = self.moved_by != [0, 0];
        let mut words: Vec<u32> = Vec::new();
        let mut dispatches = Vec::new();
        let mut ascending = layers.to_vec();
        ascending.sort_unstable();
        for i in ascending {
            for kind in 0..2 {
                let room = culls.counts[i][kind].div_ceil(CULL_GROUP) as usize;
                let at = (culls.windows[i][kind] / 4) as usize;
                words.resize(at, 0);
                let chunks = &self.layers[i].chunks;
                match moving || chunks.count(kind) != room {
                    true => words.extend(0..room as u32),
                    false => chunks.near(kind, views, &mut words),
                }
                if words.len() > at {
                    dispatches.push((i, kind, (words.len() - at) as u32));
                }
            }
        }
        let slot_at = u64::from(offset) / VIEW_STRIDE * culls.slot_bytes;
        if !words.is_empty() {
            queue.write_buffer(&culls.near, slot_at, bytemuck::cast_slice(&words));
        }
        encoder.copy_buffer_to_buffer(&culls.start, 0, &culls.draws, 0, culls.draws.size());
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("kelvin cull"), timestamp_writes: self.compute_stamps() });
        pass.set_bind_group(0, self.shared.as_ref(), &[offset]);
        for (i, kind, groups) in dispatches {
            pass.set_pipeline([&self.cull_pipeline, &self.cull_tri_pipeline][kind]);
            pass.set_bind_group(1, &self.layers[i].bind, &[]);
            pass.set_bind_group(2, &culls.binds[i][kind].0, &[(slot_at + culls.windows[i][kind]) as u32]);
            pass.dispatch_workgroups(groups, 1, 1);
        }
        drop(pass);
        if let Some(copied) = &culls.copied {
            encoder.copy_buffer_to_buffer(&culls.draws, 0, copied, 0, copied.size());
        }
    }

    pub(super) fn make_board(&self, device: &wgpu::Device, format: wgpu::TextureFormat, linear: bool, size: (u32, u32)) -> Board {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("kelvin board"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("kelvin board"),
            layout: &self.board_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &self.placements, offset: 0, size: wgpu::BufferSize::new(std::mem::size_of::<Placement>() as u64) }),
                },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&view) },
            ],
        });
        Board { texture, view, bind, format, linear, size, fresh: false, camera: Camera { center: [0.0; 2], pixels_per_nm: 1.0 }, used: (1, 1) }
    }

    pub(super) fn shift_board(&mut self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, moved: [i32; 2]) {
        let old = self.board.take().expect("a pan reuses a kept board");
        let spare = match self.spare.take() {
            Some(b) if b.format == old.format && b.linear == old.linear && b.size == old.size => b,
            _ => self.make_board(device, old.format, old.linear, old.size),
        };
        let shift = [if self.mirror { -moved[0] } else { moved[0] }, moved[1]];
        let origin = |d: [i32; 2]| wgpu::Origin3d { x: d[0].max(0) as u32, y: d[1].max(0) as u32, z: 0 };
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo { texture: &old.texture, mip_level: 0, origin: origin([-shift[0], -shift[1]]), aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyTextureInfo { texture: &spare.texture, mip_level: 0, origin: origin(shift), aspect: wgpu::TextureAspect::All },
            wgpu::Extent3d { width: self.used.0 - shift[0].unsigned_abs(), height: self.used.1 - shift[1].unsigned_abs(), depth_or_array_layers: 1 },
        );
        self.board = Some(spare);
        self.spare = Some(old);
    }

    pub(super) fn compose_board(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        format: wgpu::TextureFormat,
        linear: bool,
        capacity: (u32, u32),
        regions: Option<&[[u32; 4]]>,
        spare: bool,
    ) {
        let mismatched = |b: &Option<Board>| b.as_ref().is_none_or(|b| b.format != format || b.linear != linear || b.size != capacity);
        if spare && mismatched(&self.spare) {
            self.spare = Some(self.make_board(device, format, linear, capacity));
        }
        if !spare && mismatched(&self.board) {
            self.board = Some(self.make_board(device, format, linear, capacity));
        }
        let view = if spare { &self.spare } else { &self.board }.as_ref().expect("board made above").view.clone();
        let load = if regions.is_some() { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::BLACK) };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("kelvin board"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: self.render_stamps(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let target = CompositeTarget { format, linear, size: [capacity.0, capacity.1] };
        let rect = [0.0, 0.0, self.used.0 as f32, self.used.1 as f32];
        match regions {
            Some(regions) => {
                for (k, &[x0, y0, x1, y1]) in regions.iter().enumerate() {
                    pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                    match k {
                        0 => self.draw_composite(device, queue, &mut pass, target, rect, self.visible),
                        _ => pass.draw(0..4, 0..1),
                    }
                }
            }
            None => self.draw_composite(device, queue, &mut pass, target, rect, self.visible),
        }
        drop(pass);
        if let Some(board) = self.board.as_mut().filter(|_| !spare) {
            board.fresh = true;
        }
    }

    pub(super) fn render_paint(&self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, camera: &Camera, size: (u32, u32), offset: u32, scissor: Option<[u32; 4]>) {
        let paint = self.paint.as_ref().expect("paint target made in render_layers");
        let half = [f64::from(size.0) / 2.0, f64::from(size.1) / 2.0];
        let pixel = |world: [f64; 2], k: usize| ((world[k] - camera.center[k]) * camera.pixels_per_nm + half[k]) as f32;
        let load = if scissor.is_some() { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) };
        for (slice, &index) in self.painted.iter().enumerate() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("kelvin paint"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &paint.slices[slice],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: self.render_stamps(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_viewport(0.0, 0.0, size.0 as f32, size.1 as f32, 0.0, 1.0);
            if let Some([x0, y0, x1, y1]) = scissor {
                pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                pass.set_pipeline(&self.clear_pipeline);
                pass.draw(0..3, 0..1);
            }
            let layer = &self.layers[index];
            if layer.tinted {
                pass.set_bind_group(0, self.shared.as_ref(), &[offset]);
                pass.set_bind_group(1, &layer.bind, &[]);
                if layer.prim_count > 0 {
                    pass.set_pipeline(&self.tint_pipelines[0]);
                    pass.draw(0..PRIM_VERTICES, 0..layer.prim_count);
                }
                if layer.tri_count > 0 {
                    pass.set_pipeline(&self.tint_pipelines[1]);
                    pass.draw(0..layer.tri_count * 3, 0..1);
                }
                continue;
            }
            pass.set_pipeline(&self.image_pipeline);
            for image in &layer.images {
                let quad = Quad {
                    rect: [pixel(image.min, 0), pixel(image.min, 1), pixel(image.max, 0), pixel(image.max, 1)],
                    target_size: [size.0 as f32, size.1 as f32],
                    pad: [0.0; 2],
                };
                queue.write_buffer(&image.quad, 0, bytemuck::bytes_of(&quad));
                pass.set_bind_group(0, &image.bind, &[]);
                pass.draw(0..4, 0..1);
            }
        }
    }
}

