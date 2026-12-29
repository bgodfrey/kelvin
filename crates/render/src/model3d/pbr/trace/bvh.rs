use bytemuck::{Pod, Zeroable};

use super::super::super::glm::{self, Mat4, Vec3};
use super::super::scene::Made;
use super::super::{Instances, ModelArrays, StudioScene};

mod details;
mod hardware;

const CLEAR_SHADE: u8 = 60;

#[derive(Clone, Copy)]
struct Bounds {
    lo: Vec3,
    hi: Vec3,
}

impl Bounds {
    const EMPTY: Self = Self { lo: [f32::INFINITY; 3], hi: [f32::NEG_INFINITY; 3] };

    fn include(&mut self, p: Vec3) {
        for (axis, value) in p.into_iter().enumerate() {
            self.lo[axis] = self.lo[axis].min(value);
            self.hi[axis] = self.hi[axis].max(value);
        }
    }

    fn union(mut self, other: Self) -> Self {
        self.include(other.lo);
        self.include(other.hi);
        self
    }

    fn transformed(self, world: &Mat4) -> Self {
        let mut bounds = Self::EMPTY;
        for i in 0..8 {
            let p = std::array::from_fn(|k| if k == 3 { 1.0 } else if i & (1 << k) == 0 { self.lo[k] } else { self.hi[k] });
            let [x, y, z, _] = glm::mul_vec4(world, p);
            bounds.include([x, y, z]);
        }
        bounds
    }

    fn area(self) -> f32 {
        let [x, y, z] = glm::sub(self.hi, self.lo);
        x * y + y * z + x * z
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Node {
    lo: Vec3,
    next: u32,
    hi: Vec3,
    first: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Triangle {
    a: Vec3,
    material: u32,
    b: Vec3,
    color: u32,
    c: Vec3,
    na: u32,
    nb: u32,
    nc: u32,
    cb: u32,
    cc: u32,
    edge: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Object {
    inverse: Mat4,
    root: u32,
    end: u32,
    opacity: f32,
    first: u32,
    lo: Vec3,
    kind: u32,
    hi: Vec3,
    count: u32,
    bands: [u32; 5],
    padding: [u32; 3],
}

#[derive(Default)]
pub(super) struct Bvh {
    pub nodes: Vec<Node>,
    pub triangles: Vec<Triangle>,
    pub objects: Vec<Object>,
    pub bodies: Vec<Option<[Vec3; 2]>>,
    pub root: u32,
}

struct Item<T> {
    bounds: Bounds,
    value: T,
}

fn split<T>(items: &mut [Item<T>], bounds: Bounds) -> usize {
    let extent = glm::sub(bounds.hi, bounds.lo);
    let axis = (0..3).max_by(|&a, &b| extent[a].total_cmp(&extent[b])).unwrap();
    let middle = |item: &Item<T>| (item.bounds.lo[axis] + item.bounds.hi[axis]) * 0.5;
    let mut cut = (bounds.hi[axis] + bounds.lo[axis]) * 0.5;
    if items.len() > 12 {
        let mut bins = [(Bounds::EMPTY, 0usize); 8];
        let scale = 8.0 / extent[axis].max(1e-9);
        for item in items.iter() {
            let bin = &mut bins[(((middle(item) - bounds.lo[axis]) * scale) as usize).min(7)];
            bin.0 = bin.0.union(item.bounds);
            bin.1 += 1;
        }
        let cost = |slice: &[(Bounds, usize)]| {
            let mut group = Bounds::EMPTY;
            let mut count = 0;
            for &(b, n) in slice {
                if n != 0 {
                    group = group.union(b);
                    count += n;
                }
            }
            if count == 0 { f32::INFINITY } else { count as f32 * group.area() }
        };
        let mut best = f32::INFINITY;
        for i in 1..8 {
            let score = cost(&bins[..i]) + cost(&bins[i..]);
            if score < best {
                best = score;
                cut = bounds.lo[axis] + i as f32 / scale;
            }
        }
    }
    let mut left = 0;
    for i in 0..items.len() {
        if middle(&items[i]) < cut {
            items.swap(i, left);
            left += 1;
        }
    }
    if left == 0 || left == items.len() { items.len() / 2 } else { left }
}

fn build<T: Copy>(nodes: &mut Vec<Node>, entries: &mut Vec<T>, items: &mut [Item<T>], leaf: usize) -> Bounds {
    let bounds = items.iter().fold(Bounds::EMPTY, |acc, item| acc.union(item.bounds));
    let here = nodes.len();
    let pad = [0.000002; 3];
    nodes.push(Node { lo: glm::sub(bounds.lo, pad), hi: glm::add(bounds.hi, pad), next: 0, first: 0 });
    if items.len() <= leaf {
        nodes[here].first = (entries.len() as u32) << 3 | items.len() as u32;
        entries.extend(items.iter().map(|item| item.value));
    } else {
        let at = split(items, bounds);
        let (left, right) = items.split_at_mut(at);
        build(nodes, entries, left, leaf);
        build(nodes, entries, right, leaf);
    }
    nodes[here].next = nodes.len() as u32;
    bounds
}

impl Triangle {
    fn item(self) -> Item<Self> {
        let mut bounds = Bounds::EMPTY;
        for point in [self.a, self.b, self.c] {
            bounds.include(point);
        }
        Item { bounds, value: self }
    }
}

impl Bvh {
    pub fn new(scene: &StudioScene, arrays: ModelArrays, placed: &Instances, dress_parts: bool) -> Self {
        let mut tree = Bvh { bodies: vec![None; scene.meshes.len()], ..Bvh::default() };
        let mut objects = Vec::new();
        let mut tris = Vec::new();
        let pack = |normal: Vec3| u32::from_le_bytes([normal[0], normal[1], normal[2], 0.0].map(|x| (x * 127.0).round() as i8 as u8));
        for (vertices, material) in [(&scene.board, 1), (&scene.metal, 2)] {
            for v in vertices.chunks_exact(3) {
                tris.push(Triangle {
                    a: v[0].position, b: v[1].position, c: v[2].position,
                    na: pack(v[0].normal), nb: pack(v[1].normal), nc: pack(v[2].normal),
                    material, ..Triangle::zeroed()
                }.item());
            }
        }
        let mut dressed;
        let placed = if dress_parts {
            dressed = placed.clone();
            details::alignment(scene, &mut dressed);
            &dressed
        } else {
            placed
        };
        details::assembly(scene, &arrays, placed, dress_parts, &mut tris);
        if !tris.is_empty() {
            let bounds = build(&mut tree.nodes, &mut tree.triangles, &mut tris, 4);
            objects.push(Item { bounds, value: Object { inverse: glm::IDENTITY, root: 0, end: tree.nodes.len() as u32, opacity: 1.0, ..Object::zeroed() } });
        }
        for (index, mesh) in scene.meshes.iter().enumerate() {
            let draws = || placed.draws.iter().filter(|draw| draw.mesh == index);
            if draws().next().is_none() {
                continue;
            }
            tris.clear();
            for part in &mesh.parts {
                let start = (mesh.first_index + part.first_index) as usize;
                let mat = part.material;
                let kind = match mesh.made {
                    _ if mat.transparent => 7,
                    Some(Made { brushed: true, .. }) => 9,
                    Some(_) => 8,
                    None => 3,
                };
                let material = u32::from_le_bytes([kind, (mat.metallic * 255.0) as u8, (mat.roughness * 255.0) as u8, (mat.clearcoat * 255.0) as u8]);
                for indices in arrays.indices[start..start + part.index_count as usize].chunks_exact(3) {
                    let [a, b, c] = [0, 1, 2].map(|i| arrays.vertices[indices[i] as usize]);
                    let [na, nb, nc] = [a, b, c].map(|v| u32::from_le_bytes(v.normal.map(|x| x as u8)));
                    let [color, cb, cc] = [a, b, c].map(|v| {
                        let [r, g, b, alpha] = v.color;
                        u32::from_le_bytes([r, g, b, if mat.transparent && mesh.made.is_some() { CLEAR_SHADE } else { alpha }])
                    });
                    tris.push(Triangle { a: a.position, b: b.position, c: c.position, na, nb, nc, material, color, cb, cc, edge: [0; 4] }.item());
                }
            }
            if tris.is_empty() {
                continue;
            }
            let mut body = Bounds::EMPTY;
            for item in &tris {
                if item.value.material.to_le_bytes()[1] < 128 {
                    body = body.union(item.bounds);
                }
            }
            if (0..2).all(|i| body.hi[i] - body.lo[i] > (mesh.bbox_max[i] - mesh.bbox_min[i]) * 0.35) {
                tree.bodies[index] = Some([body.lo, body.hi]);
            }
            if dress_parts {
                let mut lid = Bounds::EMPTY;
                for item in &tris {
                    if item.value.material.to_le_bytes()[1] < 128 && item.bounds.lo[2] > body.hi[2] - 0.002 {
                        lid = lid.union(item.bounds);
                    }
                }
                if (0..2).all(|i| lid.hi[i] - lid.lo[i] > 0.85 * (body.hi[i] - body.lo[i])) {
                    body.lo[..2].copy_from_slice(&lid.lo[..2]);
                    body.hi[..2].copy_from_slice(&lid.hi[..2]);
                }
                if let Some(id) = draws().flat_map(|d| d.instances.clone()).next() {
                    details::pins(scene, index, placed.data[id as usize].params[2] as usize, body, &mut tris);
                }
                details::edges(&mut tris);
            }
            let root = tree.nodes.len() as u32;
            let first = tree.triangles.len() as u32;
            let local = build(&mut tree.nodes, &mut tree.triangles, &mut tris, 4);
            let end = tree.nodes.len() as u32;
            for i in draws().flat_map(|draw| draw.instances.clone()) {
                let instance = &placed.data[i as usize];
                let bounds = local.transformed(&instance.world);
                let mut value = Object { inverse: glm::inverse(&instance.world), root, end, opacity: instance.params[1], first, ..Object::zeroed() };
                if dress_parts {
                    details::finish(scene, index, instance.params[2] as usize, body, local, &mut value);
                }
                objects.push(Item { bounds, value });
            }
        }
        tree.root = tree.nodes.len() as u32;
        if !objects.is_empty() {
            build(&mut tree.nodes, &mut tree.objects, &mut objects, 1);
        }
        tree
    }
}
