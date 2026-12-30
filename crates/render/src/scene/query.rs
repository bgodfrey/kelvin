use super::*;

impl Scene {
    pub(super) fn entries(&self, lo: V2, hi: V2) -> Vec<(u32, u32)> {
        let index = self.index();
        let mut entries = index.query(lo, hi);
        if let Some(m) = &self.moving {
            entries.retain(|&(id, _)| !self.is_moving(id));
            entries.extend(m.chunks.iter().filter(|&&(_, _, (a, b))| index.admits((a + m.by, b + m.by), lo, hi)).map(|&(id, chunk, _)| (id, chunk)));
            entries.sort_unstable();
        }
        entries
    }

    pub(super) fn index(&self) -> &HitIndex {
        assert!(self.slots.len() <= TRIS as usize, "a slot id leaves the top bit free");
        if let Some(index) = self.index.get() {
            return index;
        }
        let built = HitIndex::build((0..self.slots.len() as u32).into_par_iter().flat_map_iter(|id| self.chunk_boxes(id).map(move |(chunk, b)| ((id, chunk), b))).collect());
        self.index.get_or_init(|| built)
    }

    pub fn build_hit_index(&self) {
        self.index();
    }

    pub fn adopt_hit_index(&mut self, built: Scene) {
        let same = Arc::ptr_eq(&self.slots, &built.slots)
            && self.layers.len() == built.layers.len()
            && self.layers.iter().zip(&built.layers).all(|(a, b)| Arc::ptr_eq(&a.prims.items, &b.prims.items) && Arc::ptr_eq(&a.tris.items, &b.tris.items));
        if same && let Some(index) = built.index.into_inner() {
            let _ = self.index.set(index);
        }
    }

    pub fn hit_test(&self, at: V2, slop: i32) -> Vec<(Handle, f64)> {
        self.hits(at, slop, &|_| true, false, false).into_iter().map(|(handle, distance, _)| (handle, distance)).collect()
    }

    pub(crate) fn is_backdrop(&self, handle: Handle) -> bool {
        self.slots.get(handle.index()).is_some_and(|slot| self.layers[slot.layer().index()].backdrop)
    }

    pub fn handle_shown(&self, handle: Handle) -> bool {
        self.slots.get(handle.0 as usize).is_some_and(|slot| self.layers[slot.layer().index()].style.visible)
    }

    pub fn hit_test_by_prim(&self, at: V2, slop: i32) -> Vec<(Handle, f64, (V2, V2))> {
        self.hits(at, slop, &|_| true, false, true)
    }

    pub fn first_hit(&self, at: V2, slop: i32, accept: &dyn Fn(Handle) -> bool) -> Option<Handle> {
        self.hits(at, slop, accept, true, false).first().map(|&(handle, ..)| handle)
    }

    fn hits(&self, at: V2, slop: i32, accept: &dyn Fn(Handle) -> bool, first: bool, by_prim: bool) -> Vec<(Handle, f64, (V2, V2))> {
        let reach = (f64::from(slop) * std::f64::consts::SQRT_2).ceil() as i32;
        let (lo, hi) = (V2::new(at.x.saturating_sub(reach), at.y.saturating_sub(reach)), V2::new(at.x.saturating_add(reach), at.y.saturating_add(reach)));
        let slop = f64::from(slop);
        let mut found = Vec::new();
        let moved = self.moved();
        let target = at;
        let margin = reach.saturating_add(BOUNDS_SLACK);
        let near = |(lo, hi): (V2, V2)| lo.x.saturating_sub(margin) <= target.x && target.x <= hi.x.saturating_add(margin) && lo.y.saturating_sub(margin) <= target.y && target.y <= hi.y.saturating_add(margin);
        for run in self.entries(lo, hi).chunk_by(|a, b| a.0 == b.0) {
            let id = run[0].0;
            if !self.layers[self.slots[id as usize].layer().index()].style.visible || self.zoomed_out(id) || !self.bounds(Handle(id)).is_some_and(near) || !accept(Handle(id)) {
                continue;
            }
            let (at, by) = if self.is_moving(id) { (target - moved, moved) } else { (target, V2::ZERO) };
            let chunks = || run.iter().map(|&(_, chunk)| self.chunk(id, chunk));
            if by_prim && self.is_run_of_shapes(id) {
                for p in chunks().flat_map(|(prims, _)| prims).filter(|p| hit::prim_hit(p, at, slop)) {
                    let (lo, hi) = hit::prim_bounds(p);
                    found.push((Handle(id), hit::prim_distance(p, at), (lo + by, hi + by)));
                }
                continue;
            }
            if !chunks().any(|(prims, tris)| prims.iter().any(|p| hit::prim_hit(p, at, slop)) || tris.iter().any(|t| hit::tri_hit(t, at))) {
                continue;
            }
            let distances = chunks().flat_map(|(prims, tris)| prims.iter().map(|p| hit::prim_distance(p, at)).chain(tris.iter().map(|t| hit::tri_distance(t, at))));
            let bounds = self.bounds(Handle(id)).expect("a hit slot has bounds");
            found.push((Handle(id), distances.fold(f64::INFINITY, f64::min), bounds));
            if first {
                break;
            }
        }
        found
    }

    fn is_run_of_shapes(&self, id: u32) -> bool {
        let slot = self.slot(id);
        let (prims, _) = self.elements(id);
        slot.prims.len() > 1 && slot.tris.is_empty() && prims.iter().all(|p| p.kind & 0xFF != KIND_EDGE)
    }

    pub fn query(&self, lo: V2, hi: V2) -> Vec<Handle> {
        let overlaps = |b: (V2, V2)| hit::overlap(b, (lo, hi));
        let meets = |id: u32| {
            if !self.layers[self.slots[id as usize].layer().index()].style.visible || self.zoomed_out(id) {
                return false;
            }
            if self.is_run_of_shapes(id) {
                let by = if self.is_moving(id) { self.moved() } else { V2::ZERO };
                return self.elements(id).0.iter().map(hit::prim_bounds).any(|(a, b)| overlaps((a + by, b + by)));
            }
            self.bounds(Handle(id)).is_some_and(overlaps)
        };
        let mut ids: Vec<u32> = self.entries(lo, hi).into_iter().map(|(id, _)| id).collect();
        ids.dedup();
        ids.into_iter().filter(|&id| meets(id)).map(Handle).collect()
    }

    pub(crate) fn highlighted_ranges(&self, layer: usize) -> [Vec<Range<u32>>; 2] {
        let mut kinds = [Vec::new(), Vec::new()];
        for &id in &self.layers[layer].highlighted {
            let slot = self.slot(id);
            for (ranges, range) in kinds.iter_mut().zip([&slot.prims, &slot.tris]) {
                if !range.is_empty() {
                    ranges.push(range.clone());
                }
            }
        }
        kinds.map(merge_lit_ranges)
    }
}

fn merge_lit_ranges(mut ranges: Vec<Range<u32>>) -> Vec<Range<u32>> {
    ranges.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<u32>> = Vec::new();
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end.saturating_add(LIT_RANGE_GAP) => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    if merged.len() > LIT_RANGES {
        let whole = merged[0].start..merged[merged.len() - 1].end;
        return vec![whole];
    }
    merged
}
