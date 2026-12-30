// Port of KiCad 10.0.8 libs/kimath/include/geometry/vertex_set.h and src/geometry/vertex_set.cpp.

use super::box2::Box2I;
use super::shape_line_chain::ShapeLineChain;
use super::stl_sort;
use super::vector2d::V2;

#[derive(Debug, Clone, Copy)]
pub struct Vertex {
    pub i: i32,
    pub x: f64,
    pub y: f64,
    pub prev: Option<usize>,
    pub next: Option<usize>,
    pub z: u32,
    pub prev_z: Option<usize>,
    pub next_z: Option<usize>,
    pub user_data: usize,
}

impl Vertex {
    pub fn new(index: i32, x: f64, y: f64) -> Vertex {
        Vertex { i: index, x, y, prev: None, next: None, z: 0, prev_z: None, next_z: None, user_data: 0 }
    }

    pub fn same_xy(&self, rhs: &Vertex) -> bool {
        self.x == rhs.x && self.y == rhs.y
    }

    pub fn in_triangle(&self, a: &Vertex, b: &Vertex, c: &Vertex) -> bool {
        let (x, y) = (self.x, self.y);
        (c.x - x) * (a.y - y) - (a.x - x) * (c.y - y) >= 0.0
            && (a.x - x) * (b.y - y) - (b.x - x) * (a.y - y) >= 0.0
            && (b.x - x) * (c.y - y) - (c.x - x) * (b.y - y) >= 0.0
    }
}

#[derive(Clone, Copy)]
struct GridVertex {
    idx: u32,
    x: f64,
    y: f64,
}

struct VertexGrid {
    members: Vec<bool>,
    min_x: f64,
    min_y: f64,
    inv_cell: f64,
    nx: usize,
    ny: usize,
    offsets: Vec<u32>,
    entries: Vec<GridVertex>,
}

impl VertexGrid {
    fn new(vertices: &[Vertex], queue: &[usize]) -> Option<Self> {
        if queue.len() < 64 || vertices.len() > u32::MAX as usize {
            return None;
        }
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for &idx in queue {
            let v = &vertices[idx];
            min_x = min_x.min(v.x);
            min_y = min_y.min(v.y);
            max_x = max_x.max(v.x);
            max_y = max_y.max(v.y);
        }
        if !(max_x > min_x || max_y > min_y) {
            return None;
        }
        let dx = max_x - min_x;
        let dy = max_y - min_y;
        let target = queue.len().min(65_536) as f64;
        let mut cell = ((dx * dy) / target).sqrt().max(dx.max(dy) / 4096.0);
        let (nx, ny) = loop {
            let nx = (dx / cell) as usize + 1;
            let ny = (dy / cell) as usize + 1;
            if nx * ny <= 65_536 {
                break (nx, ny);
            }
            cell *= 1.05;
        };
        let mut grid = Self {
            members: vec![false; vertices.len()],
            min_x,
            min_y,
            inv_cell: 1.0 / cell,
            nx,
            ny,
            offsets: vec![0; nx * ny + 1],
            entries: vec![GridVertex { idx: 0, x: 0.0, y: 0.0 }; queue.len()],
        };
        for &idx in queue {
            grid.members[idx] = true;
            let v = &vertices[idx];
            let (x, y) = grid.cell_of(v.x, v.y);
            grid.offsets[y * nx + x + 1] += 1;
        }
        for c in 0..nx * ny {
            grid.offsets[c + 1] += grid.offsets[c];
        }
        let mut cursor = grid.offsets.clone();
        for &idx in queue {
            let v = &vertices[idx];
            let (x, y) = grid.cell_of(v.x, v.y);
            let pos = &mut cursor[y * nx + x];
            grid.entries[*pos as usize] = GridVertex { idx: idx as u32, x: v.x, y: v.y };
            *pos += 1;
        }
        Some(grid)
    }

    fn cell_of(&self, x: f64, y: f64) -> (usize, usize) {
        let cx = (((x - self.min_x) * self.inv_cell).floor() as isize).clamp(0, self.nx as isize - 1) as usize;
        let cy = (((y - self.min_y) * self.inv_cell).floor() as isize).clamp(0, self.ny as isize - 1) as usize;
        (cx, cy)
    }
}

pub struct VertexSet {
    pub bbox: Box2I,
    pub vertices: Vec<Vertex>,
    simplification_level: i64,
    grid: Option<VertexGrid>,
}

impl VertexSet {
    pub fn new(simplification_level: i32) -> VertexSet {
        VertexSet {
            bbox: Box2I::default(),
            vertices: Vec::new(),
            simplification_level: i64::from(simplification_level) * i64::from(simplification_level),
            grid: None,
        }
    }

    pub fn v(&self, p: usize) -> &Vertex {
        &self.vertices[p]
    }

    pub fn next(&self, p: usize) -> usize {
        self.vertices[p].next.expect("vertex is linked")
    }

    pub fn prev(&self, p: usize) -> usize {
        self.vertices[p].prev.expect("vertex is linked")
    }

    pub fn same(&self, a: usize, b: usize) -> bool {
        self.vertices[a].same_xy(&self.vertices[b])
    }

    pub fn remove(&mut self, p: usize) {
        let Vertex { prev, next, prev_z, next_z, .. } = self.vertices[p];
        let (prev, next) = (prev.expect("vertex is linked"), next.expect("vertex is linked"));
        self.vertices[next].prev = Some(prev);
        self.vertices[prev].next = Some(next);
        if let Some(pz) = prev_z {
            self.vertices[pz].next_z = next_z;
        }
        if let Some(nz) = next_z {
            self.vertices[nz].prev_z = prev_z;
        }
        let v = &mut self.vertices[p];
        v.next = None;
        v.prev = None;
        v.next_z = None;
        v.prev_z = None;
    }

    pub fn split(&mut self, a: usize, b: usize) -> usize {
        let va = self.vertices[a];
        let vb = self.vertices[b];
        self.vertices.push(Vertex::new(va.i, va.x, va.y));
        let a2 = self.insert_vertex(va.i, V2::new(va.x as i32, va.y as i32), None);
        self.vertices.push(Vertex::new(vb.i, vb.x, vb.y));
        let b2 = self.vertices.len() - 1;
        let an = self.next(a);
        let bp = self.prev(b);
        self.vertices[a].next = Some(b);
        self.vertices[b].prev = Some(a);
        self.vertices[a2].next = Some(an);
        self.vertices[an].prev = Some(a2);
        self.vertices[b2].next = Some(a2);
        self.vertices[a2].prev = Some(b2);
        self.vertices[bp].next = Some(b2);
        self.vertices[b2].prev = Some(bp);
        b2
    }

    pub fn update_order(&mut self, p: usize) {
        if self.vertices[p].z == 0 {
            self.vertices[p].z = self.z_order(self.vertices[p].x, self.vertices[p].y);
        }
    }

    pub fn update_list(&mut self, this: usize) {
        let mut p = self.next(this);
        while p != this {
            if self.same(p, self.next(p)) {
                p = self.prev(p);
                let n = self.next(p);
                self.remove(n);
                if p == self.next(p) {
                    break;
                }
            }
            self.update_order(p);
            p = self.next(p);
        }
        self.update_order(this);
        self.z_sort(this);
    }

    fn z_sort(&mut self, this: usize) {
        let mut queue = vec![this];
        let mut p = self.vertices[this].next;
        while let Some(q) = p {
            if q == this {
                break;
            }
            queue.push(q);
            p = self.vertices[q].next;
        }
        let verts = &self.vertices;
        stl_sort::sort_by(&mut queue, |&a, &b| {
            let (a, b) = (&verts[a], &verts[b]);
            if a.z != b.z {
                return a.z < b.z;
            }
            if a.x != b.x {
                return a.x < b.x;
            }
            if a.y != b.y {
                return a.y < b.y;
            }
            a.i < b.i
        });
        let mut prev_elem: Option<usize> = None;
        for &elem in &queue {
            if let Some(pe) = prev_elem {
                self.vertices[pe].next_z = Some(elem);
            }
            self.vertices[elem].prev_z = prev_elem;
            prev_elem = Some(elem);
        }
        self.vertices[prev_elem.unwrap()].next_z = None;
        self.grid = VertexGrid::new(&self.vertices, &queue);
    }

    pub fn vertex_area(&self, this: usize, end: Option<usize>) -> f64 {
        let mut p = this;
        let mut a = 0.0;
        loop {
            let n = self.next(p);
            a += (self.vertices[p].x + self.vertices[n].x) * (self.vertices[n].y - self.vertices[p].y);
            p = n;
            if p == this || Some(p) == end {
                break;
            }
        }
        if p != this {
            a += (self.vertices[p].x + self.vertices[this].x) * (self.vertices[this].y - self.vertices[p].y);
        }
        a / 2.0
    }

    pub fn is_ear(&self, this: usize) -> bool {
        self.is_ear_matching(this, false)
    }

    pub fn is_ear_matching(&self, this: usize, match_user_data: bool) -> bool {
        let user_data = self.vertices[this].user_data;
        let mut a = self.prev(this);
        let b = this;
        let mut c = self.next(this);
        if match_user_data {
            while self.vertices[a].user_data != user_data {
                a = self.prev(a);
            }
            while self.vertices[c].user_data != user_data {
                c = self.next(c);
            }
        }
        if self.area(a, b, c) >= 0.0 {
            return false;
        }
        let (va, vb, vc) = (&self.vertices[a], &self.vertices[b], &self.vertices[c]);
        let min_tx = va.x.min(vb.x.min(vc.x));
        let min_ty = va.y.min(vb.y.min(vc.y));
        let max_tx = va.x.max(vb.x.max(vc.x));
        let max_ty = va.y.max(vb.y.max(vc.y));
        if let Some(grid) = &self.grid
            && grid.members[this]
        {
            let blocks = |e: &GridVertex| {
                let q = e.idx as usize;
                if q == this || q == a || q == c || e.x < min_tx || e.x > max_tx || e.y < min_ty || e.y > max_ty {
                    return false;
                }
                let vq = &self.vertices[q];
                let (Some(prev), Some(next)) = (vq.prev, vq.next) else {
                    return false;
                };
                (!match_user_data || vq.user_data == user_data)
                    && vq.in_triangle(va, vb, vc)
                    && self.area(prev, q, next) >= 0.0
            };
            let (x0, y0) = grid.cell_of(min_tx, min_ty);
            let (x1, y1) = grid.cell_of(max_tx, max_ty);
            if (x1 - x0 + 1) * (y1 - y0 + 1) > (grid.nx * grid.ny) / 2 {
                return !grid.entries.iter().any(blocks);
            }
            for cy in y0..=y1 {
                let row = cy * grid.nx;
                let start = grid.offsets[row + x0] as usize;
                let end = grid.offsets[row + x1 + 1] as usize;
                if grid.entries[start..end].iter().any(blocks) {
                    return false;
                }
            }
            return true;
        }
        let min_z = self.z_order(min_tx, min_ty);
        let max_z = self.z_order(max_tx, max_ty);
        let blocks = |p: usize| {
            (!match_user_data || self.vertices[p].user_data == user_data)
                && p != a
                && p != c
                && self.vertices[p].in_triangle(va, vb, vc)
                && self.area(self.prev(p), p, self.next(p)) >= 0.0
        };
        let mut p = self.vertices[this].next_z;
        while let Some(q) = p {
            if self.vertices[q].z > max_z {
                break;
            }
            if blocks(q) {
                return false;
            }
            p = self.vertices[q].next_z;
        }
        p = self.vertices[this].prev_z;
        while let Some(q) = p {
            if self.vertices[q].z < min_z {
                break;
            }
            if blocks(q) {
                return false;
            }
            p = self.vertices[q].prev_z;
        }
        true
    }

    pub fn create_list(&mut self, points: &ShapeLineChain) -> Option<usize> {
        self.create_list_after(points, None, 0)
    }

    pub fn create_list_after(&mut self, points: &ShapeLineChain, tail: Option<usize>, user_data: usize) -> Option<usize> {
        let mut tail = tail;
        let mut sum = 0.0;
        for i in 0..points.point_count() {
            let p1 = points.cpoint(i).to_v2d();
            let p2 = points.cpoint(i + 1).to_v2d();
            sum += (p2.x - p1.x) * (p2.y + p1.y);
        }
        let mut last_pt = V2::ZERO;
        let mut first = true;
        let mut add_vertex = |set: &mut VertexSet, i: i32| {
            let pt = points.cpoint(i);
            if first || pt.squared_distance(last_pt) > set.simplification_level {
                let p = set.insert_vertex(i, pt, tail);
                set.vertices[p].user_data = user_data;
                tail = Some(p);
                last_pt = pt;
                first = false;
            }
        };
        if sum > 0.0 {
            for i in (0..points.point_count()).rev() {
                add_vertex(self, i);
            }
        } else {
            for i in 0..points.point_count() {
                add_vertex(self, i);
            }
        }
        if let Some(t) = tail {
            let n = self.next(t);
            if self.same(t, n) {
                self.remove(n);
            }
        }
        tail
    }

    pub fn z_order(&self, x: f64, y: f64) -> u32 {
        let limit_x = ((x - f64::from(self.bbox.x())) / self.bbox.width() as f64).clamp(0.0, 1.0);
        let limit_y = ((y - f64::from(self.bbox.y())) / self.bbox.height() as f64).clamp(0.0, 1.0);
        let mut x = (limit_x * 32767.0) as u32;
        let mut y = (limit_y * 32767.0) as u32;
        x = (x | (x << 8)) & 0x00FF00FF;
        x = (x | (x << 4)) & 0x0F0F0F0F;
        x = (x | (x << 2)) & 0x33333333;
        x = (x | (x << 1)) & 0x55555555;
        y = (y | (y << 8)) & 0x00FF00FF;
        y = (y | (y << 4)) & 0x0F0F0F0F;
        y = (y | (y << 2)) & 0x33333333;
        y = (y | (y << 1)) & 0x55555555;
        x | (y << 1)
    }

    pub fn area(&self, p: usize, q: usize, r: usize) -> f64 {
        let (p, q, r) = (&self.vertices[p], &self.vertices[q], &self.vertices[r]);
        area_of(p, q, r)
    }

    pub fn same_point(&self, a: usize, b: Option<usize>) -> bool {
        b.is_some_and(|b| self.same(a, b))
    }

    pub fn get_next_outline_vertex(&self, pt: usize) -> usize {
        let v = &self.vertices[pt];
        let pt_next = self.next(pt);
        let flat = v.y == self.vertices[pt_next].y;
        if let Some(nz) = v.next_z
            && self.same_point(pt, Some(nz))
            && self.same_point(pt_next, self.vertices[nz].prev)
            && flat
        {
            return self.next(nz);
        }
        if let Some(pz) = v.prev_z
            && self.same_point(pt, Some(pz))
            && self.same_point(pt_next, self.vertices[pz].prev)
            && flat
        {
            return self.next(pz);
        }
        pt_next
    }

    pub fn get_prev_outline_vertex(&self, pt: usize) -> usize {
        let v = &self.vertices[pt];
        let flat = v.y == self.vertices[self.prev(pt)].y;
        if let Some(nz) = v.next_z
            && self.same_point(pt, Some(nz))
            && flat
        {
            return self.prev(nz);
        }
        if let Some(pz) = v.prev_z
            && self.same_point(pt, Some(pz))
            && flat
        {
            return self.prev(pz);
        }
        self.prev(pt)
    }

    pub fn locally_inside(&self, a: usize, b: usize) -> bool {
        let an = self.get_next_outline_vertex(a);
        let ap = self.get_prev_outline_vertex(a);
        if self.area(ap, a, an) < 0.0 {
            self.area(a, b, an) >= 0.0 && self.area(a, ap, b) >= 0.0
        } else {
            self.area(a, b, ap) < 0.0 || self.area(a, an, b) < 0.0
        }
    }

    pub fn middle_inside(&self, a: usize, b: usize) -> bool {
        let mut p = a;
        let mut inside = false;
        let px = (self.vertices[a].x + self.vertices[b].x) / 2.0;
        let py = (self.vertices[a].y + self.vertices[b].y) / 2.0;
        loop {
            let (vp, vn) = (&self.vertices[p], &self.vertices[self.next(p)]);
            if (vp.y > py) != (vn.y > py) && px < (vn.x - vp.x) * (py - vp.y) / (vn.y - vp.y) + vp.x {
                inside = !inside;
            }
            p = self.next(p);
            if p == a {
                break;
            }
        }
        inside
    }

    pub fn insert_vertex(&mut self, index: i32, pt: V2, last: Option<usize>) -> usize {
        self.grid = None;
        self.vertices.push(Vertex::new(index, f64::from(pt.x), f64::from(pt.y)));
        let p = self.vertices.len() - 1;
        match last {
            None => {
                self.vertices[p].prev = Some(p);
                self.vertices[p].next = Some(p);
            }
            Some(last) => {
                let last_next = self.next(last);
                self.vertices[p].next = Some(last_next);
                self.vertices[p].prev = Some(last);
                self.vertices[last_next].prev = Some(p);
                self.vertices[last].next = Some(p);
            }
        }
        p
    }
}

pub fn area_of(p: &Vertex, q: &Vertex, r: &Vertex) -> f64 {
    (q.y - p.y) * (r.x - q.x) - (q.x - p.x) * (r.y - q.y)
}
