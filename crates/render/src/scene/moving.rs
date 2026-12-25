use super::*;

impl Scene {
    pub(super) fn knows(&self, handle: Handle) -> bool {
        handle.index() < self.slots.len()
    }

    pub fn translate(&mut self, handle: Handle, by: V2) {
        if !self.knows(handle) {
            return;
        }
        self.settle();
        self.damage_slot(handle.0);
        self.shift_slot(handle.0, by);
        self.damage_slot(handle.0);
    }

    pub fn translate_all(&mut self, handles: &[Handle], by: V2) {
        if by == V2::ZERO {
            return;
        }
        if handles.iter().any(|&handle| !self.knows(handle)) {
            return;
        }
        let same = self.moving.as_ref().is_some_and(|m| m.ids.len() == handles.len() && m.ids.iter().zip(handles).all(|(&id, h)| id == h.0));
        if !same {
            self.settle();
            if !self.start_moving(handles) {
                handles.iter().for_each(|&h| self.translate(h, by));
                return;
            }
        }
        let moving = self.moving.as_mut().expect("a moving set exists here");
        let before = moving.by;
        moving.by += by;
        self.damage_moving(before);
    }

    pub(super) fn start_moving(&mut self, handles: &[Handle]) -> bool {
        if handles.iter().any(|&handle| !self.knows(handle)) {
            return false;
        }
        for (k, h) in handles.iter().enumerate() {
            if self.is_moving(h.0) {
                handles[..k].iter().for_each(|h| self.set_moving(h.0, false));
                return false;
            }
            self.set_moving(h.0, true);
        }
        if self.layers.iter().flat_map(|l| &l.images).any(|placed| self.is_moving(placed.handle)) {
            handles.iter().for_each(|h| self.set_moving(h.0, false));
            return false;
        }
        let mut boxes: Vec<Option<(V2, V2)>> = vec![None; self.layers.len()];
        let mut points: Vec<Option<(V2, V2)>> = vec![None; self.layers.len()];
        let mut chunks = Vec::new();
        for h in handles {
            let layer = self.slots[h.index()].layer().index();
            if let Some(b) = self.slot_bounds(h.0) {
                boxes[layer] = Some(boxes[layer].map_or(b, |known| join(known, b)));
            }
            let (prims, tris) = self.elements(h.0);
            let firsts = prims.iter().filter(|p| p.kind & 0xFF != 0).map(|p| p.p0).chain(tris.iter().map(|t| t.v[0])).map(|p| (V2::new(p[0], p[1]), V2::new(p[0], p[1])));
            if let Some(b) = firsts.reduce(join) {
                points[layer] = Some(points[layer].map_or(b, |known| join(known, b)));
            }
            chunks.extend(self.chunk_boxes(h.0).map(|(chunk, b)| (h.0, chunk, b)));
        }
        let listed = |all: Vec<Option<(V2, V2)>>| all.into_iter().enumerate().filter_map(|(layer, b)| Some((LayerId::at(layer), b?))).collect();
        self.moving = Some(Moving { ids: handles.iter().map(|h| h.0).collect(), by: V2::ZERO, boxes: listed(boxes), points: listed(points), chunks });
        true
    }

    pub fn settle(&mut self) {
        let Some(moving) = self.moving.take() else { return };
        for &id in &moving.ids {
            self.set_moving(id, false);
            self.shift_slot(id, moving.by);
        }
    }

    pub(super) fn damage_moving(&mut self, before: V2) {
        let (Some(moving), Some(_)) = (&self.moving, &self.damage) else { return };
        let shift = |(lo, hi): (V2, V2), by: V2| (lo + by, hi + by);
        let few: Vec<(LayerId, (V2, V2))> = if moving.ids.len() <= FEW_MOVING { moving.ids.iter().filter_map(|&id| Some((self.slots[id as usize].layer(), self.slot_bounds(id)?))).collect() } else { Vec::new() };
        let list = self.damage.as_mut().expect("damage is listed here");
        if moving.ids.len() <= FEW_MOVING {
            for (layer, b) in few {
                list.push((layer, shift(b, before)));
                list.push((layer, shift(b, moving.by)));
            }
        } else if let Some(all) = moving.boxes.iter().map(|&(_, b)| b).reduce(join) {
            let union = join(shift(all, before), shift(all, moving.by));
            list.extend(moving.boxes.iter().map(|&(layer, _)| (layer, union)));
        }
        if list.len() > DAMAGE_LIMIT {
            self.damage = None;
        }
    }

    pub fn moved(&self) -> V2 {
        self.moving.as_ref().map_or(V2::ZERO, |m| m.by)
    }

    pub fn moving_handles(&self) -> &[u32] {
        self.moving.as_ref().map_or(&[], |m| &m.ids)
    }

    pub fn handle_moves(&self, handle: Handle) -> bool {
        self.is_moving(handle.0)
    }

    pub fn slots_stamp(&self) -> SlotsStamp {
        SlotsStamp(self.slots.clone())
    }

    pub(crate) fn moving_points(&self) -> impl Iterator<Item = (LayerId, (V2, V2))> + '_ {
        self.moving.iter().flat_map(|m| m.points.iter().map(move |&(layer, (lo, hi))| (layer, (lo + m.by, hi + m.by))))
    }

    pub(super) fn shift_slot(&mut self, id: u32, by: V2) {
        let slot = self.slot(id);
        let Some(layer) = self.layers.get_mut(slot.layer.index()) else { return };
        let shift = |[x, y]: &mut [i32; 2]| {
            *x = x.saturating_add(by.x);
            *y = y.saturating_add(by.y);
        };
        for prim in layer.prims.slice_mut(&slot.prims) {
            match prim.kind & 0xFF {
                KIND_SEGMENT | KIND_EDGE => [&mut prim.p0, &mut prim.p1].into_iter().for_each(shift),
                KIND_ARC => [&mut prim.p0, &mut prim.p1, &mut prim.p2].into_iter().for_each(shift),
                _ => shift(&mut prim.p0),
            }
        }
        for tri in layer.tris.slice_mut(&slot.tris) {
            tri.v.iter_mut().for_each(shift);
        }
        if !slot.prims.is_empty() {
            layer.prims.mark(slot.prims);
        }
        if !slot.tris.is_empty() {
            layer.tris.mark(slot.tris);
        }
        for placed in layer.images.iter_mut().filter(|p| p.handle == id) {
            placed.min += by;
            placed.max += by;
            layer.images_dirty = true;
        }
        self.place_box(id);
    }

    pub(super) fn is_moving(&self, id: u32) -> bool {
        EmphasisByte::of(id).read(&self.emphasis.items) & MOVING != 0
    }

    fn set_moving(&mut self, id: u32, on: bool) {
        let EmphasisByte { word, shift } = EmphasisByte::of(id);
        let bit = MOVING << shift;
        let Some(&current) = self.emphasis.items.get(word as usize) else { return };
        let value = if on { current | bit } else { current & !bit };
        if value != current {
            if current == 0 {
                self.note_lit(word);
            }
            self.emphasis.write(word, value);
        }
    }

    pub(super) fn damage_slot(&mut self, id: u32) {
        let Some(slot) = self.slots.get(id as usize).copied() else { return };
        let (layer, bounds) = (slot.layer(), self.bounds(Handle(id)));
        if let (Some(list), Some(bounds)) = (self.damage.as_mut(), bounds) {
            list.push((layer, bounds));
            if list.len() > DAMAGE_LIMIT {
                self.damage = None;
            }
        }
    }
}
