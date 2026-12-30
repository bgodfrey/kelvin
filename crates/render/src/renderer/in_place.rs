use kelvin_engine::geom::V2;

use super::*;
use crate::camera::Turn;

impl Renderer {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_in_place(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        camera: &Camera,
        size: (u32, u32),
        regions: &[[u32; 4]],
        changed: &[bool],
        visible: &[(usize, bool)],
        lit: &[Lit],
        slices: u32,
        hidden: &[bool],
        capacity: (u32, u32),
    ) {
        let base = lane_masks(visible.iter().enumerate().filter(|(_, v)| changed[v.0]).map(|(k, _)| k as u32));
        let lit_changed = lane_masks(lit.iter().filter(|l| changed[l.layer]).map(|l| l.slot));
        for mask in base.into_iter().chain(lit_changed) {
            if mask != 0 && self.pipelines.clear_masked[mask as usize].is_none() {
                self.pipelines.clear_masked[mask as usize] = Some(self.masked_clear_pipeline(device, mask));
            }
        }
        let base = *bytemuck::from_bytes::<View>(&self.key[..std::mem::size_of::<View>()]);
        if self.lit_whole {
            queue.write_buffer(&self.view, 0, bytemuck::bytes_of(&base));
            let none = vec![false; self.layers.len()];
            self.draw_lit(encoder, lit, hidden, &none, &[(0, None)], None);
            self.lit_whole = false;
        }
        let groups_limit = device.limits().max_compute_workgroups_per_dimension;
        let culled: Vec<bool> = self
            .layers
            .iter()
            .enumerate()
            .map(|(i, l)| changed[i] && l.prim_count + l.tri_count > 0 && [l.prim_count, l.tri_count].iter().all(|n| n.div_ceil(CULL_GROUP) <= groups_limit))
            .collect();
        let culling: Vec<usize> = visible.iter().map(|&(i, _)| i).filter(|&i| culled[i] && !hidden[i]).collect();
        let paint = self.painted.iter().any(|&i| changed[i]);
        for (k, &region) in regions.iter().enumerate() {
            let slot = 1 + k as u64;
            let clipped = View { clip: region.map(|v| v as f32), also: region.map(|v| v as f32), ..base };
            queue.write_buffer(&self.view, slot * VIEW_STRIDE, bytemuck::bytes_of(&clipped));
            let offset = (slot * VIEW_STRIDE) as u32;
            if !culling.is_empty() {
                self.cull(device, queue, encoder, &culling, offset, &[clipped]);
            }
            self.draw_coverage_of(encoder, visible, 0..slices, hidden, &culled, &[(offset, Some(region))], Some(changed));
            self.draw_lit(encoder, lit, hidden, &culled, &[(offset, Some(region))], Some(changed));
            if paint {
                self.render_paint(queue, encoder, camera, size, offset, Some(region));
            }
        }
        let (format, linear) = self.target.expect("a kept board has a target");
        let screen: Vec<[u32; 4]> = regions.iter().map(|&[x0, y0, x1, y1]| if self.mirror { [size.0 - x1, y0, size.0 - x0, y1] } else { [x0, y0, x1, y1] }).collect();
        self.compose_board(device, queue, encoder, format, linear, capacity, Some(&screen), false);
    }

    pub(super) fn masked_clear_pipeline(&self, device: &wgpu::Device, mask: u32) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("kelvin masked clear"),
            layout: Some(&self.pipelines.clear_layout),
            vertex: wgpu::VertexState { module: &self.pipelines.coverage_shader, entry_point: Some("clear_vertex"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &self.pipelines.coverage_shader,
                entry_point: Some("clear_fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: COVERAGE_FORMAT, blend: None, write_mask: wgpu::ColorWrites::from_bits_truncate(mask) })],
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn keep_overview(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, camera: &Camera, size: (u32, u32), extent: Extent, rest: Vec<u8>) {
        let Some(board) = self.board.as_ref().filter(|b| b.fresh && b.camera == *camera && b.used == size) else { return };
        let [half_x, half_y] = camera.world_half_span(size);
        let window = Extent { lo: [camera.center[0] - half_x, camera.center[1] - half_y], hi: [camera.center[0] + half_x, camera.center[1] + half_y] };
        let inside = extent.area() > 0.0 && (0..2).all(|k| extent.lo[k] >= window.lo[k] && extent.hi[k] <= window.hi[k]);
        let wider = self.overview.as_ref().is_none_or(|o| camera.pixels_per_nm <= o.camera.pixels_per_nm);
        if inside || wider {
            let (format, linear, capacity) = (board.format, board.linear, board.size);
            if self.overview.as_ref().is_none_or(|o| o.format != format || o.linear != linear || o.size != capacity) {
                self.overview = Some(self.make_board(device, format, linear, capacity));
            }
            let board = self.board.as_ref().expect("checked above");
            let overview = self.overview.as_mut().expect("made above");
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo { texture: &board.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyTextureInfo { texture: &overview.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            );
            overview.camera = *camera;
            overview.used = size;
            overview.fresh = true;
            self.overview_rest = rest;
            self.overview_outdated = false;
            return;
        }
        if !self.overview_outdated {
            return;
        }
        self.overview_outdated = false;
        let Some(overview) = self.overview.as_ref().filter(|o| o.format == board.format && o.linear == board.linear) else { return };
        let to_board = warp(board, &overview.camera, overview.used, self.mirror);
        let k = f64::from(to_board[0]);
        let span = |axis: usize, have: u32, room: u32| {
            let t = f64::from(to_board[1 + axis]);
            let (a, b) = ((1.0 - t) / k, (f64::from(have) - 1.0 - t) / k);
            (a.min(b).max(0.0).ceil() as u32, a.max(b).min(f64::from(room)).floor() as u32)
        };
        let (x0, x1) = span(0, board.used.0, overview.used.0);
        let (y0, y1) = span(1, board.used.1, overview.used.1);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let format = overview.format;
        let target = CompositeTarget { format, linear: overview.linear, size: [overview.size.0, overview.size.1] };
        let rect = [0.0, 0.0, overview.size.0 as f32, overview.size.1 as f32];
        let used = board.used;
        if !self.pipelines.board_pipelines.iter().any(|(f, _)| *f == format) {
            let pipeline = self.board_pipeline(device, format);
            self.pipelines.board_pipelines.push((format, pipeline));
        }
        let offset = self.place_warped(queue, target, rect, to_board, used, None, 0);
        let board = self.board.as_ref().expect("checked above");
        let overview = self.overview.as_ref().expect("checked above");
        let mut pass = color_pass(encoder, "kelvin overview patch", &overview.view, wgpu::LoadOp::Load, self.render_stamps());
        pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
        pass.set_pipeline(&self.pipelines.board_pipelines.iter().find(|(f, _)| *f == format).expect("pipeline made above").1);
        pass.set_bind_group(0, &board.bind, &[offset]);
        pass.draw(0..4, 0..1);
    }
}

pub(super) fn lane_masks(lanes: impl Iterator<Item = u32>) -> Vec<u32> {
    let mut masks: Vec<u32> = Vec::new();
    for lane in lanes {
        let slice = (lane / 4) as usize;
        if masks.len() <= slice {
            masks.resize(slice + 1, 0);
        }
        masks[slice] |= 1 << (lane % 4);
    }
    masks
}

pub(super) fn damage_regions(damage: &[(LayerId, (V2, V2))], view: &View, size: (u32, u32), visible: &[(usize, bool)], changed: &mut [bool]) -> Vec<[u32; 4]> {
    let mut drawn = vec![false; changed.len()];
    for &(i, _) in visible {
        drawn[i] = true;
    }
    let scale = f64::from(view.scale);
    let point_px = scale / (f64::from(view.lod_scale) * POINTS_PER_VIEW_SCALE);
    let margin = DAMAGE_MARGIN_PX + (CROSS_ARM * point_px + 1.5).min(f64::from(size.0.max(size.1)));
    let turn = Turn { cos: f64::from(view.turn[0]), sin: f64::from(view.turn[1]) };
    let px = |x: i32, y: i32| {
        let [x, y] = turn.apply([(f64::from(x) - f64::from(view.center[0])) * scale, (f64::from(y) - f64::from(view.center[1])) * scale]);
        [x + f64::from(view.anchor[0]), y + f64::from(view.anchor[1])]
    };
    let mut rects: Vec<[u32; 4]> = Vec::new();
    for &(layer, (lo, hi)) in damage {
        let layer = layer.index();
        if !drawn.get(layer).copied().unwrap_or(false) {
            continue;
        }
        changed[layer] = true;
        let clamp = |v: f64, n: u32| v.clamp(0.0, f64::from(n)) as u32;
        let corners = [px(lo.x, lo.y), px(hi.x, lo.y), px(hi.x, hi.y), px(lo.x, hi.y)];
        let [left, top] = corners.into_iter().fold([f64::INFINITY; 2], |a, b| [a[0].min(b[0]), a[1].min(b[1])]);
        let [right, bottom] = corners.into_iter().fold([f64::NEG_INFINITY; 2], |a, b| [a[0].max(b[0]), a[1].max(b[1])]);
        let (x0, y0) = (clamp((left - margin).floor(), size.0), clamp((top - margin).floor(), size.1));
        let (x1, y1) = (clamp((right + margin).ceil(), size.0), clamp((bottom + margin).ceil(), size.1));
        if x1 > x0 && y1 > y0 {
            rects.push([x0, y0, x1, y1]);
        }
    }
    merge_regions(rects)
}

pub(super) fn merge_regions(mut rects: Vec<[u32; 4]>) -> Vec<[u32; 4]> {
    let area = |[x0, y0, x1, y1]: [u32; 4]| u64::from(x1 - x0) * u64::from(y1 - y0);
    let meet = |[ax0, ay0, ax1, ay1]: [u32; 4], [bx0, by0, bx1, by1]: [u32; 4]| ax0 <= bx1 && bx0 <= ax1 && ay0 <= by1 && by0 <= ay1;
    if rects.len() > 64 {
        return rects.into_iter().reduce(chunks::union).into_iter().collect();
    }
    loop {
        let mut best: Option<(u64, usize, usize, bool)> = None;
        for a in 0..rects.len() {
            for b in a + 1..rects.len() {
                let touching = meet(rects[a], rects[b]);
                let cost = area(chunks::union(rects[a], rects[b])).saturating_sub(area(rects[a]) + area(rects[b]));
                if best.is_none_or(|(c, _, _, t)| (touching && !t) || (touching == t && cost < c)) {
                    best = Some((cost, a, b, touching));
                }
            }
        }
        match best {
            Some((_, a, b, touching)) if touching || rects.len() > MAX_REGIONS => {
                let merged = chunks::union(rects[a], rects[b]);
                rects.swap_remove(b);
                rects[a] = merged;
            }
            _ => return rects,
        }
    }
}

pub(super) fn assign_lit_slots(slots: &mut Vec<Option<usize>>, lit_layers: &[usize]) -> Vec<u32> {
    for slot in slots.iter_mut() {
        if slot.is_some_and(|i| !lit_layers.contains(&i)) {
            *slot = None;
        }
    }
    let mut fresh = Vec::new();
    for &i in lit_layers {
        if slots.contains(&Some(i)) {
            continue;
        }
        let at = slots.iter().position(Option::is_none).unwrap_or_else(|| {
            slots.push(None);
            slots.len() - 1
        });
        slots[at] = Some(i);
        fresh.push(at as u32);
    }
    fresh
}
