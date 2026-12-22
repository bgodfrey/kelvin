// Port of Backplane KiCad bp.17.3 pcbnew/router/pns_sketch_router.cpp (GRID_SEARCH::buildCorridor).

use crate::geom::box2::Box2I;
use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;

use super::search::Params;

pub(super) struct Corridor {
    allowed: Vec<bool>,
    off_center: Vec<u8>,
    along: Vec<f32>,
    guard: Vec<u8>,
    max_along_jump: f32,
}

struct Builder<'a, 'p> {
    p: &'a Params<'p>,
    origin: V2,
    size: (i32, i32),
    nearest: Vec<f32>,
    seg_along: f64,
    corridor: Corridor,
}

fn scaled(dist: f64, span: f64) -> u8 {
    (255.0 * dist / span).min(255.0) as u8
}

impl Corridor {
    pub fn new(p: &Params<'_>, path: &ShapeLineChain, origin: V2, size: (i32, i32)) -> Corridor {
        let cells = size.0 as usize * size.1 as usize;
        let half_width = p.corridor_half_width;
        let centered = p.center_cost > 0.0;
        let guarded = centered && (p.guard_left || p.guard_right);
        let filled = |wanted: bool| if wanted { cells } else { 0 };

        let mut build = Builder {
            p,
            origin,
            size,
            nearest: vec![f32::MAX; filled(p.follow_order || guarded)],
            seg_along: 0.0,
            corridor: Corridor {
                allowed: vec![false; cells],
                off_center: vec![255; filled(centered)],
                along: vec![-1.0; filled(p.follow_order)],
                guard: vec![0; filled(guarded)],
                max_along_jump: (2 * half_width + 2 * p.pitch) as f32,
            },
        };

        for i in 0..path.segment_count() {
            let seg = path.csegment(i);
            build.mark(&seg, half_width, true);
            build.seg_along += f64::from(seg.length());
        }

        let end_room = half_width.max(p.end_radius + 2 * p.pitch);
        build.mark(&Seg::new(p.start, p.start), end_room.max(p.corridor_start_room), false);
        build.mark(&Seg::new(p.end, p.end), end_room.max(p.corridor_end_room), false);
        build.corridor
    }

    pub fn may_enter(&self, from: usize, to: usize) -> bool {
        if !self.allowed[to] {
            return false;
        }
        if self.along.is_empty() {
            return true;
        }
        let (from, to) = (self.along[from], self.along[to]);
        !(from >= 0.0 && to >= 0.0 && (to - from).abs() > self.max_along_jump)
    }

    pub fn off_center(&self, cell: usize) -> Option<u8> {
        self.off_center.get(cell).copied()
    }

    pub fn guard(&self, cell: usize) -> Option<u8> {
        self.guard.get(cell).copied()
    }
}

impl Builder<'_, '_> {
    fn mark(&mut self, seg: &Seg, half_width: i32, center_line: bool) {
        let p = self.p.pitch;
        let mut area = Box2I::from_size(seg.a, V2::ZERO);
        area.merge_point(seg.b);
        area.inflate_by(half_width);

        let x0 = ((area.left() - self.origin.x) / p - 1).max(0);
        let y0 = ((area.top() - self.origin.y) / p - 1).max(0);
        let x1 = ((area.right() - self.origin.x) / p + 1).min(self.size.0 - 1);
        let y1 = ((area.bottom() - self.origin.y) / p + 1).min(self.size.1 - 1);
        let limit = i64::from(half_width) * i64::from(half_width);

        for iy in y0..=y1 {
            for ix in x0..=x1 {
                let pos = V2::new(self.origin.x + ix * p, self.origin.y + iy * p);
                let d2 = seg.squared_distance(pos);
                if d2 > limit {
                    continue;
                }
                let cell = iy as usize * self.size.0 as usize + ix as usize;
                self.corridor.allowed[cell] = true;
                if center_line {
                    self.mark_center(seg, half_width, pos, (d2 as f64).sqrt(), cell);
                }
            }
        }
    }

    fn mark_center(&mut self, seg: &Seg, half_width: i32, pos: V2, dist: f64, cell: usize) {
        let pitch = f64::from(self.p.pitch);
        if let Some(off) = self.corridor.off_center.get_mut(cell) {
            let span = f64::from((half_width - self.p.pitch).max(1));
            *off = (*off).min(scaled((dist - pitch).max(0.0), span));
        }

        let d = dist as f32;
        if self.nearest.get(cell).is_none_or(|nearest| d >= *nearest) {
            return;
        }
        self.nearest[cell] = d;
        if let Some(along) = self.corridor.along.get_mut(cell) {
            *along = (self.seg_along + f64::from((seg.nearest_point(pos) - seg.a).euclidean_norm())) as f32;
        }
        if let Some(guard) = self.corridor.guard.get_mut(cell) {
            let cross = (seg.b.to_v2l() - seg.a.to_v2l()).cross((pos - seg.a).to_v2l());
            let toward = (cross > 0 && self.p.guard_right) || (cross < 0 && self.p.guard_left);
            let span = (f64::from(half_width) - pitch / 2.0).max(1.0);
            *guard = if toward { scaled((f64::from(d) - pitch / 2.0).max(0.0), span) } else { 0 };
        }
    }
}
