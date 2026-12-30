use super::*;

impl Renderer {
    pub fn render_layers(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        scene: &Scene,
        camera: &Camera,
        size: (u32, u32),
    ) {
        let size = (size.0.max(1), size.1.max(1));
        let turned = self.camera.is_some_and(|c| c.rotation_deg != camera.rotation_deg);
        if turned {
            self.board = None;
            self.overview = None;
            self.base = None;
            self.pending = None;
        }
        let normal = View { visible_layers: self.visible_layers, elements: self.visible_elements, ..camera.view(size, scene) };
        let still = self.camera == Some(*camera) && self.used == size;
        self.still_frames = if still { self.still_frames + 1 } else { 0 };
        let exact = self.needs_exact_frame() && (self.still_frames >= REST_FRAMES || (still && self.base.is_none()));
        let mut new_targets = false;
        let shift = self.base.as_ref().filter(|_| !exact).and_then(|base| pan_shift(base, camera, size));
        let view = match (&self.base, shift) {
            (Some(base), Some(k)) => View { center: base.view.center, anchor: [base.view.anchor[0] + k[0] as f32, base.view.anchor[1] + k[1] as f32], ..normal },
            _ => normal,
        };
        let order: Vec<usize> = scene
            .draw_order()
            .into_iter()
            .filter(|&i| i < self.layers.len())
            .filter(|&i| {
                let style = scene.layers[i].style;
                let gpu = &self.layers[i];
                style.visible && style.opacity > 0.0 && gpu.prim_count + gpu.tri_count > 0
            })
            .collect();
        let hidden: Vec<bool> = self.layers.iter().map(|l| scene.lod_scale <= l.lod_floor).collect();
        let painted = |i: usize| !self.layers[i].images.is_empty() || self.layers[i].tinted;
        let group = |index: Option<&usize>| index.and_then(|&j| scene.layers[j].knockout).map(|k| k.group);
        let visible: Vec<(usize, bool)> = order
            .iter()
            .enumerate()
            .map(|(k, &i)| {
                let knockout = scene.layers[i].knockout;
                (i, knockout.is_some() && group(order.get(k + 1)) != knockout.map(|k| k.group))
            })
            .filter(|&(i, _)| !(hidden[i] && scene.layers[i].knockout.is_none() && !painted(i)))
            .collect();
        let capacity = target_capacity(self.coverage.as_ref().map(|c| c.size), size);
        self.used = size;
        new_targets |= self.coverage.as_ref().is_none_or(|c| c.size != capacity);
        self.painted = visible.iter().map(|&(i, _)| i).filter(|&i| painted(i)).collect();
        let paint_size = if self.painted.is_empty() { (1, 1) } else { capacity };
        let paint_slices = self.painted.len().max(1) as u32;
        if self.paint.as_ref().is_none_or(|p| p.size != paint_size || (p.slices.len() as u32) < paint_slices) {
            self.paint = Some(Coverage::new(device, paint_size, paint_slices, PAINT_FORMAT, "kelvin paint"));
            self.composite_bind = None;
            new_targets = true;
        }
        let (toward, amount) = if scene.light_ground() { (0.0, HIGHLIGHT_SINK) } else { (1.0, HIGHLIGHT_LIFT) };
        let tinted: Vec<bool> = self.layers.iter().map(|l| l.tinted).collect();
        let painted_layers = self.painted.clone();
        let tone = |channel: usize, i: usize, last: bool, slot: i32| {
            let channel = channel as u32;
            let style = scene.layers[i].style;
            let lift = |c: f32| c + (toward - c) * amount;
            let [r, g, b] = style.color;
            let paint = painted_layers.iter().position(|&p| p == i).map_or(-1, |k| k as i32);
            let [color_r, color_g, color_b] = if view.dim_normal != 0 && paint < 0 && !scene.layers[i].backdrop {
                crate::scene::dim_ink(style.color, scene.background)
            } else {
                style.color
            };
            let mode = scene.layers[i].knockout.map_or(0, |k| if k.clear { 2 } else { 1 });
            let (slice, lane) = ((channel / 4) as i32, (channel % 4) as i32);
            Tone {
                head: [slice, lane, slot, mode],
                run: [0; 4],
                color: [color_r, color_g, color_b, style.opacity.clamp(0.0, 1.0)],
                bright: [lift(r), lift(g), lift(b), 1.0],
                paint: [paint, i32::from(tinted[i]), i32::from(last), i32::from(scene.layers[i].diff)],
            }
        };
        let mut key = bytemuck::bytes_of(&view).to_vec();
        for (channel, &(i, last)) in visible.iter().enumerate() {
            key.extend_from_slice(bytemuck::bytes_of(&tone(channel, i, last, 0)));
        }
        key.extend_from_slice(bytemuck::cast_slice(&scene.background));
        key.extend_from_slice(bytemuck::cast_slice(&[u32::from(scene.mirror), size.0, size.1]));
        key.extend(visible.iter().map(|&(i, _)| u8::from(hidden[i])));
        let view_bytes = std::mem::size_of::<View>();
        let same_rest = key.len() == self.key.len() && key[view_bytes..] == self.key[view_bytes..];
        let edited = std::mem::take(&mut self.changed);
        let damage = self.damage.replace(Vec::new());
        let changed = edited || exact || new_targets;
        let unchanged = !changed && key == self.key;
        self.key = key;
        let same_frame = self.pending.as_ref().is_some_and(|p| p.key == self.key);
        let continuing = self.pending.as_ref().is_some_and(|p| only_panned(&p.view, &view)) && !exact && !new_targets && same_rest && shift.is_some() && (!edited || (damage.is_some() && same_frame));
        if !continuing {
            self.pending = None;
        }
        if let (true, Some(pending), Some(damage)) = (edited, self.pending.as_mut(), &damage) {
            pending.damage.extend_from_slice(damage);
        }
        let same_scale = self.camera.is_some_and(|c| c.pixels_per_nm == camera.pixels_per_nm);
        let channels = match &self.pending {
            Some(pending) => pending.channels.clone(),
            None => {
                let reach = chunks::Reach::new(camera, size, &view, self.moved_by);
                let forced: Vec<bool> = visible.iter().map(|&(i, _)| scene.layers[i].knockout.is_some() || painted(i) || self.keeps_every_channel()).collect();
                let held = std::mem::take(&mut self.channels);
                let mut reaches = |k: usize, i: usize| {
                    let (shown, layer) = (&scene.layers[i], &mut self.layers[i]);
                    forced[k] || layer.chunks.reaches(&shown.prims.items, &shown.tris.items, &reach)
                };
                let keep = !exact && same_scale && visible.iter().enumerate().all(|(k, &(i, _))| held.contains(&i) || !reaches(k, i));
                let channels = match keep {
                    true => held.clone(),
                    false => visible.iter().enumerate().filter(|&(k, &(i, _))| reaches(k, i)).map(|(_, &(i, _))| i).collect(),
                };
                self.channels = held;
                channels
            }
        };
        let all_slices = (visible.len() as u32).div_ceil(4).max(1);
        let visible: Vec<(usize, bool)> = visible.into_iter().filter(|(i, _)| channels.contains(i)).collect();
        let channels: Vec<usize> = visible.iter().map(|&(i, _)| i).collect();
        if channels != self.channels {
            self.slices_key = None;
            self.channels = channels;
        }
        let slices = (visible.len() as u32).div_ceil(4).max(1);
        self.fit_coverage(device, capacity, slices, all_slices, same_scale, exact);
        let lit_layers: Vec<usize> = visible.iter().map(|&(i, _)| i).filter(|&i| !scene.layers[i].highlighted.is_empty()).collect();
        let had_lit = self.lit_slots.iter().any(Option::is_some);
        let fresh = assign_lit_slots(&mut self.lit_slots, &lit_layers);
        let lit_slots: Vec<(usize, u32)> = self.lit_slots.iter().enumerate().filter_map(|(slot, layer)| layer.map(|i| (i, slot as u32))).collect();
        let lit_need = (self.lit_slots.len() as u32).div_ceil(4);
        let lit_size = (!lit_slots.is_empty()).then_some(capacity);
        let remake_lit = match (&self.lit, lit_size) {
            (None, _) => true,
            (Some(l), Some(cap)) => l.size != cap || (l.slices.len() as u32) < lit_need,
            (Some(_), None) => false,
        };
        if remake_lit {
            let made = Coverage::new(device, lit_size.unwrap_or((1, 1)), lit_need.max(1).next_power_of_two(), COVERAGE_FORMAT, "kelvin lit");
            match self.lit.as_ref().filter(|old| had_lit && old.size == made.size) {
                Some(old) => encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo { texture: &old.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    wgpu::TexelCopyTextureInfo { texture: &made.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    wgpu::Extent3d { width: old.size.0, height: old.size.1, depth_or_array_layers: old.slices.len() as u32 },
                ),
                None => self.lit_whole |= had_lit,
            }
            self.lit = Some(made);
            self.composite_bind = None;
        }
        let fresh = lane_masks(fresh.into_iter());
        for &mask in &fresh {
            if mask != 0 && self.pipelines.clear_masked[mask as usize].is_none() {
                self.pipelines.clear_masked[mask as usize] = Some(self.masked_clear_pipeline(device, mask));
            }
        }
        self.clear_lanes(encoder, &fresh);
        let mut tones: Vec<Tone> = visible
            .iter()
            .enumerate()
            .map(|(channel, &(i, last))| tone(channel, i, last, lit_slots.iter().find(|l| l.0 == i).map_or(-1, |l| l.1 as i32)))
            .collect();
        let mut first = 0;
        while first < tones.len() {
            let slice = tones[first].head[0];
            let count = tones[first..].iter().take_while(|t| t.head[0] == slice).count();
            let plain = tones[first..first + count].iter().all(|t| t.head[3] == 0);
            tones[first].run = [count as i32, i32::from(plain), 0, 0];
            first += count;
        }
        let main = self.coverage.as_ref().map_or(0, |c| c.slices.len() as i32);
        for tone in &mut tones {
            if tone.head[0] >= main {
                tone.head[0] = main - 1 - tone.head[0];
            }
        }
        if self.tones.write(device, queue, &tones, None) {
            self.composite_bind = None;
        }
        self.visible = visible.len() as u32;
        self.background = scene.background;
        self.mirror = scene.mirror;
        self.placement_cursor = 0;
        let previous = self.base.as_ref().map(|b| b.shift);
        match (&mut self.base, shift) {
            (Some(_), Some(_)) if continuing => {}
            (Some(base), Some(k)) => base.shift = k,
            _ => self.base = Some(Base { camera: *camera, view: normal, shift: [0, 0] }),
        }
        self.camera = Some(*camera);
        self.share = 0.0;
        let kept = self.board.as_ref().is_some_and(|b| b.fresh && b.size == capacity && self.target == Some((b.format, b.linear)));
        if unchanged && kept && !continuing {
            return;
        }
        let lit: Vec<Lit> = lit_slots.iter().map(|&(layer, slot)| Lit { layer, slot, ranges: scene.highlighted_ranges(layer) }).collect();
        if self.shared.is_none() {
            self.shared = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("kelvin shared"),
                layout: &self.pipelines.shared_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &self.view, offset: 0, size: wgpu::BufferSize::new(std::mem::size_of::<View>() as u64) }),
                    },
                    wgpu::BindGroupEntry { binding: 1, resource: self.emphasis.buffer.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: self.looks.buffer.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: self.look_of.buffer.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: self.moved.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: self.vis_preds.as_entire_binding() },
                ],
            }));
        }
        let mut colours = self.key[view_bytes..].to_vec();
        colours.extend_from_slice(bytemuck::cast_slice(&[view.dim_normal, scene.dim_override.unwrap_or(-1.0).to_bits(), scene.faint_alpha.to_bits(), scene.min_line_px.to_bits()]));
        if colours != self.overview_colours {
            self.overview_outdated = true;
            self.overview_colours = colours;
        }
        let rest = vec![u8::from(scene.mirror)];
        if rest != self.overview_rest {
            self.overview = None;
        }
        self.overview_outdated |= edited;
        let extent = order.iter().filter(|&&i| !hidden[i]).fold(Extent::EMPTY, |e, &i| e.join(self.layers[i].extent));
        let mut units: Vec<f64> = vec![CLEAR_UNITS; slices as usize];
        for (channel, &(i, _)) in visible.iter().enumerate() {
            if !hidden[i] {
                units[channel / 4] += f64::from(self.layers[i].prim_count + self.layers[i].tri_count);
            }
        }
        let composite_units = f64::from(size.0) * f64::from(size.1) * visible.len() as f64 / LAYER_PIXELS_PER_UNIT;
        let total = units.iter().sum::<f64>() + composite_units;
        let full_ms = self.full_ms.unwrap_or((total * self.guess_ms_per_unit) as f32);
        let budget_ms = self.part_budget_ms();
        let in_place = edited
            && !exact
            && !new_targets
            && kept
            && self.slices_key.as_deref() == Some(&self.key[..])
            && self.board.as_ref().is_some_and(|b| b.camera == *camera && b.used == size);
        if let (true, Some(damage)) = (in_place, &damage) {
            let mut changed = vec![false; self.layers.len()];
            let regions = damage_regions(damage, &view, size, &visible, &mut changed);
            if in_place_fits(&regions, size, full_ms, budget_ms) {
                if !regions.is_empty() {
                    self.draw_in_place(device, queue, encoder, camera, size, &regions, &changed, &visible, &lit, slices, &hidden, capacity);
                }
                self.keep_overview(device, queue, encoder, camera, size, extent, rest);
                return;
            }
        }
        if !changed && !kept && !continuing && self.slices_key.as_deref() == Some(&self.key[..]) && let Some((format, linear)) = self.target {
            self.compose_board(device, queue, encoder, format, linear, capacity, None, false);
            if let Some(board) = &mut self.board {
                board.camera = *camera;
                board.used = size;
            }
            self.keep_overview(device, queue, encoder, camera, size, extent, rest);
            return;
        }
        let moved = shift.zip(previous).map(|(k, p)| [k[0] - p[0], k[1] - p[1]]);
        let reuse = moved.filter(|d| kept && !changed && !continuing && same_rest && *d != [0, 0] && d[0].unsigned_abs() < size.0 && d[1].unsigned_abs() < size.1);
        let parts = (full_ms / budget_ms).ceil().max(1.0) as u32;
        let preview = self.target.is_some() && self.board.as_ref().is_some_and(|b| b.fresh && self.target == Some((b.format, b.linear)));
        let opening = self.board.is_none();
        let split = continuing || (!turned && reuse.is_none() && parts > 1 && (preview || opening));
        let over = reuse.is_none() && full_ms > budget_ms;
        if (split || over) && !continuing && !still && preview {
            self.base = None;
            self.exact_due = true;
            return;
        }
        if !split && let Some(board) = &mut self.board {
            board.fresh = false;
        }
        let groups_limit = device.limits().max_compute_workgroups_per_dimension;
        let [half_x, half_y] = camera.world_half_span(size);
        let window = Extent { lo: [camera.center[0] - half_x, camera.center[1] - half_y], hi: [camera.center[0] + half_x, camera.center[1] + half_y] };
        let mostly_off_screen = |extent: Extent| {
            let seen = Extent { lo: [extent.lo[0].max(window.lo[0]), extent.lo[1].max(window.lo[1])], hi: [extent.hi[0].min(window.hi[0]), extent.hi[1].min(window.hi[1])] };
            seen.area() < extent.area() * CULL_WHEN_SEEN_BELOW
        };
        let culled: Vec<bool> = self
            .layers
            .iter()
            .map(|layer| {
                let fits = [layer.prim_count, layer.tri_count].iter().all(|n| n.div_ceil(CULL_GROUP) <= groups_limit);
                layer.prim_count + layer.tri_count > 0 && fits && (reuse.is_some() || mostly_off_screen(layer.extent))
            })
            .collect();
        let culling: Vec<usize> = visible.iter().map(|&(i, _)| i).filter(|&i| culled[i] && !hidden[i]).collect();
        if split {
            if self.pending.is_none() {
                self.exact_due = false;
                let budget = total / f64::from(parts);
                let bands = (composite_units / budget).ceil().clamp(1.0, f64::from(size.1)) as u32;
                self.pending = Some(Pending { key: self.key.clone(), view, camera: *camera, channels: self.channels.clone(), culled: culled.clone(), damage: Vec::new(), left: total, total, bands, slices_done: 0, bands_done: 0 });
                self.slices_key = None;
                queue.write_buffer(&self.view, 0, bytemuck::bytes_of(&view));
                if !culling.is_empty() {
                    self.cull(device, queue, encoder, &culling, 0, &[view]);
                }
                self.draw_lit(encoder, &lit, &hidden, &culled, &[(0, None)], None);
                self.lit_whole = false;
                self.render_paint(queue, encoder, camera, size, 0, None);
            }
            let mut pending = self.pending.take().expect("a split draw has its pending frame");
            queue.write_buffer(&self.view, 0, bytemuck::bytes_of(&pending.view));
            let mut spent = 0.0;
            let parts_left = (pending.left / pending.total * f64::from(full_ms) / f64::from(budget_ms)).ceil().max(1.0);
            let budget = if parts_left > 1.0 { pending.left / parts_left } else { f64::INFINITY };
            let first = pending.slices_done;
            while pending.slices_done < slices && (spent == 0.0 || spent + units[pending.slices_done as usize] / 2.0 <= budget) {
                spent += units[pending.slices_done as usize];
                pending.slices_done += 1;
            }
            self.draw_coverage(encoder, &visible, first..pending.slices_done, &hidden, &pending.culled, &[(0, None)]);
            if pending.slices_done == slices && let Some((format, linear)) = self.target {
                let band = composite_units / f64::from(pending.bands);
                let first = pending.bands_done;
                while pending.bands_done < pending.bands && (spent == 0.0 || spent + band / 2.0 <= budget) {
                    spent += band;
                    pending.bands_done += 1;
                }
                let rows = |k: u32| (u64::from(size.1) * u64::from(k) / u64::from(pending.bands)) as u32;
                let bands: Vec<[u32; 4]> = (first..pending.bands_done).map(|k| [0, rows(k), size.0, rows(k + 1)]).filter(|r| r[3] > r[1]).collect();
                self.compose_board(device, queue, encoder, format, linear, capacity, Some(&bands), true);
            }
            self.share = (spent / pending.total) as f32;
            pending.left -= spent;
            if pending.bands_done < pending.bands {
                self.pending = Some(pending);
                return;
            }
            std::mem::swap(&mut self.board, &mut self.spare);
            if let Some(board) = &mut self.board {
                board.fresh = true;
                board.camera = pending.camera;
                board.used = size;
            }
            self.exact_due = pending.camera != *camera || self.holds_spare_slices(slices);
            self.slices_key = Some(pending.key);
            if !pending.damage.is_empty() {
                self.damage = Some(pending.damage);
                self.changed = true;
            }
            self.keep_overview(device, queue, encoder, &pending.camera, size, extent, rest);
            return;
        }
        let regions = match reuse {
            Some(d) => strips(d, size),
            None => vec![[0, 0, size.0, size.1]],
        };
        let mut drawn = Vec::with_capacity(regions.len());
        let mut clips = Vec::with_capacity(regions.len());
        for (k, &region) in regions.iter().enumerate() {
            let slot = k as u64 + u64::from(reuse.is_some());
            let clipped = View { clip: region.map(|v| v as f32), also: region.map(|v| v as f32), ..view };
            queue.write_buffer(&self.view, slot * VIEW_STRIDE, bytemuck::bytes_of(&clipped));
            drawn.push(((slot * VIEW_STRIDE) as u32, reuse.map(|_| region)));
            clips.push(clipped);
        }
        if !culling.is_empty() {
            let covering = View { also: clips[clips.len() - 1].clip, ..clips[0] };
            let mut cull_at = drawn[0].0;
            if regions.len() > 1 {
                let slot = regions.len() as u64 + u64::from(reuse.is_some());
                queue.write_buffer(&self.view, slot * VIEW_STRIDE, bytemuck::bytes_of(&covering));
                cull_at = (slot * VIEW_STRIDE) as u32;
            }
            self.cull(device, queue, encoder, &culling, cull_at, &clips);
        }
        self.draw_coverage(encoder, &visible, 0..slices, &hidden, &culled, &drawn);
        self.draw_lit(encoder, &lit, &hidden, &culled, &drawn, None);
        for &(offset, scissor) in &drawn {
            self.render_paint(queue, encoder, camera, size, offset, scissor);
        }
        if let Some((format, linear)) = self.target {
            if let Some(d) = reuse {
                self.shift_board(device, encoder, d);
            }
            let screen: Vec<[u32; 4]> = regions.iter().map(|&[x0, y0, x1, y1]| if self.mirror { [size.0 - x1, y0, size.0 - x0, y1] } else { [x0, y0, x1, y1] }).collect();
            self.compose_board(device, queue, encoder, format, linear, capacity, reuse.map(|_| &screen[..]), false);
            if let Some(board) = &mut self.board {
                board.camera = *camera;
                board.used = size;
            }
        }
        self.lit_whole &= reuse.is_some();
        self.share = if reuse.is_some() { 0.0 } else { 1.0 };
        self.exact_due = reuse.is_some() || self.holds_spare_slices(slices);
        self.slices_key = reuse.is_none().then(|| self.key.clone());
        if reuse.is_none() {
            self.keep_overview(device, queue, encoder, camera, size, extent, rest);
        }
    }
}

impl Renderer {
    fn fit_coverage(&mut self, device: &wgpu::Device, capacity: (u32, u32), slices: u32, all_slices: u32, same_scale: bool, exact: bool) {
        let array = |count| Coverage::new(device, capacity, count, COVERAGE_FORMAT, "kelvin coverage");
        let main = self.coverage.as_ref().filter(|c| c.size == capacity).map(|c| c.slices.len() as u32);
        let held = self.coverage_slices();
        match main {
            None => {
                self.coverage = Some(array(slices));
                self.more_coverage = None;
            }
            Some(main) if held < slices => {
                let wanted = if same_scale { slices + 1 } else { all_slices };
                self.more_coverage = Some(array(wanted.min(all_slices) - main));
            }
            Some(main) if exact && held >= slices + SPARE_SLICES => {
                if main >= slices + SPARE_SLICES {
                    self.coverage = Some(array(slices));
                    self.more_coverage = None;
                } else {
                    self.more_coverage = (slices > main).then(|| array(slices - main));
                }
            }
            Some(_) => return,
        }
        self.composite_bind = None;
        self.slices_key = None;
    }

    pub(super) fn coverage_slices(&self) -> u32 {
        [&self.coverage, &self.more_coverage].into_iter().flatten().map(|c| c.slices.len() as u32).sum()
    }

    fn holds_spare_slices(&self, slices: u32) -> bool {
        self.coverage_slices() >= slices + SPARE_SLICES
    }

    #[cfg(not(test))]
    fn keeps_every_channel(&self) -> bool {
        false
    }

    #[cfg(test)]
    fn keeps_every_channel(&self) -> bool {
        self.keep_all
    }
}

fn only_panned(from: &View, to: &View) -> bool {
    bytemuck::bytes_of(&View { anchor: from.anchor, ..*to }) == bytemuck::bytes_of(from)
}

pub(super) fn in_place_fits(regions: &[[u32; 4]], size: (u32, u32), full_ms: f32, budget_ms: f32) -> bool {
    let area: u64 = regions.iter().map(|r| u64::from(r[2] - r[0]) * u64::from(r[3] - r[1])).sum();
    let screen = u64::from(size.0) * u64::from(size.1);
    f64::from(full_ms) * area as f64 <= f64::from(budget_ms) * screen as f64
}

pub(super) fn target_capacity(current: Option<(u32, u32)>, size: (u32, u32)) -> (u32, u32) {
    let axis = |have: Option<u32>, need: u32| {
        let fit = need.div_ceil(TARGET_STEP) * TARGET_STEP;
        match have {
            Some(have) if have >= need && have <= fit + SHRINK_SLACK => have,
            Some(_) => fit + TARGET_STEP,
            None => need,
        }
    };
    (axis(current.map(|c| c.0), size.0), axis(current.map(|c| c.1), size.1))
}

pub(super) fn pan_shift(base: &Base, camera: &Camera, size: (u32, u32)) -> Option<[i32; 2]> {
    if base.camera.pixels_per_nm != camera.pixels_per_nm || base.camera.rotation_deg != camera.rotation_deg || base.view.size != [size.0 as f32, size.1 as f32] {
        return None;
    }
    let mut shift = [0; 2];
    let moved = camera.turn().apply([base.camera.center[0] - camera.center[0], base.camera.center[1] - camera.center[1]]);
    for k in 0..2 {
        let whole = (moved[k] * camera.pixels_per_nm).round();
        let anchor = f64::from(base.view.anchor[k]) + whole;
        if whole.abs() > PAN_REBASE_PX || f64::from(anchor as f32) != anchor {
            return None;
        }
        shift[k] = whole as i32;
    }
    Some(shift)
}

pub(super) fn strips(moved: [i32; 2], size: (u32, u32)) -> Vec<[u32; 4]> {
    let (w, h) = (size.0 as i32, size.1 as i32);
    let span = |d: i32, n: i32| if d > 0 { (0, d) } else { (n + d, n) };
    let mut out = Vec::new();
    let (mut x0, mut x1) = (0, w);
    if moved[0] != 0 {
        let (a, b) = span(moved[0], w);
        out.push([a, 0, b, h]);
        (x0, x1) = if moved[0] > 0 { (b, w) } else { (0, a) };
    }
    if moved[1] != 0 {
        let (a, b) = span(moved[1], h);
        out.push([x0, a, x1, b]);
    }
    out.into_iter().map(|r| r.map(|v| v as u32)).collect()
}
