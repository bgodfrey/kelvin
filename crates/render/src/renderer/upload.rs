use super::*;

impl Renderer {
    pub fn sync(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &mut Scene) {
        if let Some(staged) = scene.staged.take() {
            self.scene_id = scene.id;
            self.adopt(device, staged, scene);
        } else if scene.id != self.scene_id {
            self.scene_id = scene.id;
            self.upload(device, queue, scene);
            scene.take_damage();
            scene.emphasis.take_dirty();
            scene.looks.take_dirty();
            scene.look_of.take_dirty();
            for layer in &mut scene.layers {
                layer.prims.take_dirty();
                layer.tris.take_dirty();
                layer.images_dirty = false;
                layer.palette_dirty = false;
            }
            return;
        }
        match (scene.take_damage(), &mut self.damage) {
            (Some(list), Some(mine)) => mine.extend(list),
            _ => self.damage = None,
        }
        let dirty = scene.emphasis.take_dirty();
        self.changed |= !dirty.is_empty();
        if self.emphasis.write(device, queue, &scene.emphasis.items, Some(dirty)) {
            self.shared = None;
        }
        let dirty = scene.looks.take_dirty();
        self.changed |= !dirty.is_empty();
        if self.looks.write(device, queue, &scene.looks.items, Some(dirty)) {
            self.shared = None;
        }
        let dirty = scene.look_of.take_dirty();
        self.changed |= !dirty.is_empty();
        if self.look_of.write(device, queue, &scene.look_of.items, Some(dirty)) {
            self.shared = None;
        }
        let lods = (&scene.look_of.items[..], &scene.looks.items[..]);
        for (i, layer) in scene.layers.iter_mut().enumerate() {
            let prims = layer.prims.take_dirty();
            let tris = layer.tris.take_dirty();
            let images = std::mem::take(&mut layer.images_dirty).then_some(&layer.images[..]);
            let palette = std::mem::take(&mut layer.palette_dirty).then_some(&layer.palette[..]);
            if images.is_some() || palette.is_some() {
                self.damage = None;
            }
            if i < self.layers.len() && prims.is_empty() && tris.is_empty() && images.is_none() && palette.is_none() {
                continue;
            }
            self.changed |= !prims.is_empty() || !tris.is_empty() || images.is_some() || palette.is_some();
            self.write_layer(device, queue, i, &layer.prims.items, &layer.tris.items, Some((prims, tris)), images, palette, lods);
        }
        self.write_moved(queue, scene, false);
    }

    fn write_moved(&mut self, queue: &wgpu::Queue, scene: &Scene, always: bool) {
        let by = scene.moved();
        if always || [by.x, by.y] != self.moved_by {
            self.moved_by = [by.x, by.y];
            self.changed = true;
            queue.write_buffer(&self.moved, 0, bytemuck::cast_slice(&[by.x, by.y, i32::from(by != V2::ZERO), 0]));
        }
        for (layer, (lo, hi)) in scene.moving_points() {
            if let Some(layer) = self.layers.get_mut(layer.index()) {
                layer.extent = layer.extent.add([lo.x, lo.y]).add([hi.x, hi.y]);
            }
        }
    }

    pub(crate) fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene) {
        self.changed = true;
        self.damage = None;
        if self.emphasis.write(device, queue, &scene.emphasis.items, None) {
            self.shared = None;
        }
        if self.looks.write(device, queue, &scene.looks.items, None) {
            self.shared = None;
        }
        if self.look_of.write(device, queue, &scene.look_of.items, None) {
            self.shared = None;
        }
        for (i, layer) in scene.layers.iter().enumerate() {
            self.write_layer(device, queue, i, &layer.prims.items, &layer.tris.items, None, Some(&layer.images), Some(&layer.palette), (&scene.look_of.items, &scene.looks.items));
        }
        self.write_moved(queue, scene, true);
    }

    fn write_layer(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        index: usize,
        prims: &[GpuPrim],
        tris: &[GpuTri],
        dirty: Option<(Vec<Range<u32>>, Vec<Range<u32>>)>,
        images: Option<&[PlacedImage]>,
        palette: Option<&[[f32; 4]]>,
        lods: (&[u32], &[Look]),
    ) {
        self.grow_layers(device, index + 1);
        if let Some(images) = images {
            let uploaded = images.iter().map(|placed| self.upload_image(device, queue, placed)).collect();
            self.layers[index].images = uploaded;
        }
        let layer = &mut self.layers[index];
        let whole = [0..u32::MAX];
        (layer.lod_floor, layer.extent) = match &dirty {
            Some((p, t)) if layer.scanned => {
                let (floor, extent) = scan_layer(prims, tris, p, t, lods);
                (layer.lod_floor.min(floor), layer.extent.join(extent))
            }
            _ => scan_layer(prims, tris, &whole, &whole, lods),
        };
        layer.scanned = true;
        let sorted = match &dirty {
            Some((p, _)) => layer.lean.of.len() == prims.len() && p.iter().all(|r| layer.lean.holds(prims, r)),
            None => false,
        };
        let (prim_dirty, tri_dirty) = match dirty {
            Some((p, t)) => (Some(p), Some(t)),
            None => (None, None),
        };
        let prim_room = (self.max_binding / std::mem::size_of::<GpuPrim>() as u64) as usize;
        let tri_room = (self.max_binding / std::mem::size_of::<GpuTri>() as u64) as usize;
        let roomed = (&prims[..prims.len().min(prim_room)], &tris[..tris.len().min(tri_room)]);
        layer.chunks.write(roomed.0, roomed.1, prim_dirty.as_deref().zip(tri_dirty.as_deref()));
        let grew_prims = layer.prims.write(device, queue, prims, prim_dirty);
        let grew_tris = layer.tris.write(device, queue, tris, tri_dirty);
        if grew_prims || grew_tris {
            (layer.lod_floor, layer.extent) = scan_layer(prims, tris, &whole, &whole, lods);
        }
        let mut grew_palette = false;
        if let Some(palette) = palette {
            grew_palette = layer.palette.write(device, queue, palette, None);
            layer.tinted = !palette.is_empty();
        }
        if grew_prims || grew_tris || grew_palette {
            layer.bind = layer_bind(device, &self.pipelines.layer_layout, [&layer.prims, &layer.tris, &layer.palette, &layer.pages]);
        }
        layer.prim_count = prims.len().min(prim_room) as u32;
        layer.tri_count = tris.len().min(tri_room) as u32;
        if !sorted || grew_prims {
            layer.lean.sort(device, queue, &self.pipelines.list_layout, &prims[..layer.prim_count as usize]);
        }
        if prims.len() > prim_room || tris.len() > tri_room {
            let room = if prims.len() > prim_room { prim_room } else { tri_room };
            let primitives = if prims.len() > prim_room { prims.len() } else { tris.len() };
            self.overflow = Some(Overflow { layer: index, primitives, room });
        }
    }

    pub(super) fn grow_layers(&mut self, device: &wgpu::Device, count: usize) {
        while self.layers.len() < count {
            let prims = Grown::empty(&self.empty, "kelvin prims", 64 * std::mem::size_of::<GpuPrim>() as u64, self.max_binding);
            let tris = Grown::empty(&self.empty, "kelvin tris", 64 * std::mem::size_of::<GpuTri>() as u64, self.max_binding);
            let palette = Grown::empty(&self.empty, "kelvin palette", 16 * std::mem::size_of::<[f32; 4]>() as u64, self.max_binding);
            let pages = Grown::empty(&self.empty, "kelvin pages", 16, self.max_binding);
            let chunks = Chunks::default();
            let bind = layer_bind(device, &self.pipelines.layer_layout, [&prims, &tris, &palette, &pages]);
            let lean = Lists::new(device, &self.pipelines.list_layout, self.max_binding, &self.empty);
            self.layers.push(LayerBuffers { prims, tris, palette, pages, chunks, tinted: false, bind, prim_count: 0, tri_count: 0, images: Vec::new(), lod_floor: f32::INFINITY, extent: Extent::EMPTY, scanned: false, lean });
        }
    }

    fn upload_image(&self, device: &wgpu::Device, queue: &wgpu::Queue, placed: &PlacedImage) -> GpuImage {
        let image = &placed.image;
        let size = wgpu::Extent3d { width: image.width, height: image.height, depth_or_array_layers: 1 };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("kelvin image"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: PAINT_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &image.rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(image.width * 4), rows_per_image: None },
            size,
        );
        let quad = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kelvin image quad"),
            size: std::mem::size_of::<Quad>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("kelvin image"),
            layout: &self.pipelines.image_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: quad.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
            ],
        });
        let corner = |p: kelvin_engine::geom::V2| [f64::from(p.x), f64::from(p.y)];
        GpuImage { quad, bind, min: corner(placed.min), max: corner(placed.max) }
    }
}
