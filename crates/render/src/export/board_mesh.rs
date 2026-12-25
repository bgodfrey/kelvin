use std::collections::HashMap;

use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::V2;
use rayon::prelude::*;

use super::board3d::{BoardShape, Face};
use super::gltf::{Document, Image, Node};
use super::materials::{Clearcoat, Material, Materials, Textures};
use super::mesh::{from_z_up, Mesh, Primitive};
use super::raster::Grid;
use super::{textures, Options, Summary};

const FR4_EDGE: [f32; 3] = [0.47, 0.44, 0.25];
const PASTE_COLOUR: [f32; 3] = [0.66, 0.66, 0.65];
const PASTE_HEIGHT_MM: f32 = 0.05;
const SMOOTH_COSINE: f64 = 0.75;
const CELL_NM: i64 = 2_000_000;
const NUDGE_NM: f64 = 1_500.0;

fn metres(p: [f32; 3]) -> [f32; 3] {
    from_z_up(p).map(|v| v * 0.001)
}

fn triangulated(set: &ShapePolySet) -> Vec<[V2; 3]> {
    let mut set = set.clone();
    set.cache_triangulation(true, false);
    let mut out = Vec::new();
    for index in 0..set.triangulated_poly_count() {
        let polygon = set.triangulated_polygon(index as i32);
        for triangle in 0..polygon.get_triangle_count() {
            let (a, b, c) = polygon.get_triangle(triangle);
            out.push([a, b, c]);
        }
    }
    out
}

fn flat(shape: &BoardShape, triangles: &[[V2; 3]], z: f32, upward: bool, grid: Option<&Grid>, primitive: &mut Primitive) {
    let normal = from_z_up([0.0, 0.0, if upward { 1.0 } else { -1.0 }]);
    let mut seen: HashMap<V2, u32> = HashMap::new();
    for &[a, b, c] in triangles {
        let area = i128::from(i64::from(b.x) - i64::from(a.x)) * i128::from(i64::from(c.y) - i64::from(a.y)) - i128::from(i64::from(b.y) - i64::from(a.y)) * i128::from(i64::from(c.x) - i64::from(a.x));
        if area == 0 {
            continue;
        }
        let corners = if (area < 0) == upward { [a, b, c] } else { [a, c, b] };
        let corners = corners.map(|corner| {
            *seen.entry(corner).or_insert_with(|| {
                if let Some(grid) = grid {
                    primitive.uvs.push(grid.uv(corner));
                    primitive.tangents.push([1.0, 0.0, 0.0, if upward { 1.0 } else { -1.0 }]);
                }
                primitive.vertex(metres(shape.local(corner, z)), normal)
            })
        });
        primitive.indices.extend(corners);
    }
}

struct Rings {
    rings: Vec<Vec<V2>>,
    cells: HashMap<(i64, i64), Vec<usize>>,
}

impl Rings {
    fn of(set: &ShapePolySet) -> Rings {
        let rings: Vec<Vec<V2>> = set.cpolygons().iter().flatten().map(|ring| ring.cpoints().to_vec()).collect();
        let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (index, ring) in rings.iter().enumerate() {
            let Some(first) = ring.first() else { continue };
            let (low, high) = ring.iter().fold((*first, *first), |(low, high), p| (V2::new(low.x.min(p.x), low.y.min(p.y)), V2::new(high.x.max(p.x), high.y.max(p.y))));
            for x in i64::from(low.x).div_euclid(CELL_NM)..=i64::from(high.x).div_euclid(CELL_NM) {
                for y in i64::from(low.y).div_euclid(CELL_NM)..=i64::from(high.y).div_euclid(CELL_NM) {
                    cells.entry((x, y)).or_default().push(index);
                }
            }
        }
        Rings { rings, cells }
    }

    fn contains(&self, x: f64, y: f64) -> bool {
        let Some(candidates) = self.cells.get(&((x as i64).div_euclid(CELL_NM), (y as i64).div_euclid(CELL_NM))) else { return false };
        let mut inside = false;
        for &index in candidates {
            let ring = &self.rings[index];
            for (i, a) in ring.iter().enumerate() {
                let b = ring[(i + 1) % ring.len()];
                let (ay, by) = (f64::from(a.y), f64::from(b.y));
                if (ay > y) != (by > y) && x < f64::from(a.x) + (y - ay) / (by - ay) * (f64::from(b.x) - f64::from(a.x)) {
                    inside = !inside;
                }
            }
        }
        inside
    }
}

fn walls(shape: &BoardShape, set: &ShapePolySet, z: [f32; 2], mut choose: impl FnMut(f64, f64) -> usize, primitives: &mut [Primitive]) {
    for polygon in set.cpolygons() {
        for (ring_index, chain) in polygon.iter().enumerate() {
            let mut ring: Vec<V2> = chain.cpoints().to_vec();
            ring.dedup();
            if ring.len() > 1 && ring.first() == ring.last() {
                ring.pop();
            }
            if ring.len() < 3 {
                continue;
            }
            let area: f64 = ring.iter().zip(ring.iter().cycle().skip(1)).map(|(a, b)| f64::from(a.x) * -f64::from(b.y) - f64::from(b.x) * -f64::from(a.y)).sum();
            if (area > 0.0) != (ring_index == 0) {
                ring.reverse();
            }
            let count = ring.len();
            let outward: Vec<[f64; 2]> = (0..count)
                .map(|i| {
                    let (a, b) = (ring[i], ring[(i + 1) % count]);
                    let (dx, dy) = (f64::from(b.x) - f64::from(a.x), f64::from(a.y) - f64::from(b.y));
                    let length = dx.hypot(dy).max(1e-9);
                    [dy / length, -dx / length]
                })
                .collect();
            let corner = |edge: usize, neighbour: usize| {
                let (own, other) = (outward[edge], outward[neighbour]);
                if own[0] * other[0] + own[1] * other[1] < SMOOTH_COSINE {
                    return [own[0] as f32, own[1] as f32, 0.0];
                }
                let [sum_x, sum_y] = [own[0] + other[0], own[1] + other[1]];
                let length = sum_x.hypot(sum_y);
                [(sum_x / length) as f32, (sum_y / length) as f32, 0.0]
            };
            for i in 0..count {
                let (a, b) = (ring[i], ring[(i + 1) % count]);
                let [middle_x, middle_y] = [(f64::from(a.x) + f64::from(b.x)) / 2.0, (f64::from(a.y) + f64::from(b.y)) / 2.0];
                let [beyond_x, beyond_y] = [middle_x + outward[i][0] * NUDGE_NM, middle_y - outward[i][1] * NUDGE_NM];
                let primitive = &mut primitives[choose(beyond_x, beyond_y)];
                let (start, end) = (corner(i, (i + count - 1) % count), corner(i, (i + 1) % count));
                primitive.quad(
                    [metres(shape.local(a, z[0])), metres(shape.local(b, z[0])), metres(shape.local(b, z[1])), metres(shape.local(a, z[1]))],
                    [from_z_up(start), from_z_up(end), from_z_up(end), from_z_up(start)],
                );
            }
        }
    }
}

fn face_material(name: &str, first: usize) -> Material {
    let mut material = Material::solid(name, [1.0; 3], 1.0, 1.0);
    material.textures = Some(Textures { base_color: first, metallic_roughness: first + 1, normal: first + 2 });
    material.clearcoat = Some(Clearcoat { factor: 1.0, roughness: 0.14 });
    material
}

fn images(shape: &BoardShape, grid: &Grid, document: &mut Document) {
    let sides = [("top", &shape.front), ("bottom", &shape.back)];
    let encoded: Vec<[Image; 3]> = sides
        .iter()
        .map(|(side, face)| {
            let images = textures::face(shape, face, grid);
            let (width, height) = textures::normal_size(grid);
            let parts = [("colour", &images.base_colour, grid.width, grid.height), ("surface", &images.material, grid.width, grid.height), ("normal", &images.normal, width, height)];
            let encoded: Vec<Image> = parts.par_iter().map(|(kind, rgb, width, height)| Image { name: format!("board {side} {kind}"), png: textures::encode(rgb, *width, *height) }).collect();
            encoded.try_into().expect("three images")
        })
        .collect();
    document.images.extend(encoded.into_iter().flatten());
}

fn board(shape: &BoardShape, grid: &Grid, materials: &mut Materials, document: &mut Document) -> Mesh {
    let first = document.images.len();
    images(shape, grid, document);
    let mut top = Primitive::new(materials.add(face_material("Board top", first)));
    let mut bottom = Primitive::new(materials.add(face_material("Board bottom", first + 3)));
    let (front_triangles, back_triangles) = rayon::join(|| triangulated(&shape.front.solid), || triangulated(&shape.back.solid));
    flat(shape, &front_triangles, shape.front.z, true, Some(grid), &mut top);
    flat(shape, &back_triangles, shape.back.z, false, Some(grid), &mut bottom);
    let mut sides = [Primitive::new(0), Primitive::new(0)];
    let holes = Rings::of(&shape.holes);
    walls(shape, &shape.substrate, [shape.back.z, shape.front.z], |x, y| usize::from(holes.contains(x, y)), &mut sides);
    let finishes = [Material::solid("Board edge FR4", FR4_EDGE, 0.0, 0.62), Material::solid("Plated holes", shape.finish_colour, 1.0, 0.34)];
    let mut primitives = vec![top, bottom];
    for (mut primitive, material) in sides.into_iter().zip(finishes) {
        if primitive.indices.is_empty() {
            continue;
        }
        primitive.material = materials.add(material);
        primitives.push(primitive);
    }
    for front in [true, false] {
        let caps: Vec<[V2; 3]> = shape.caps.iter().filter(|cap| cap.front == front).flat_map(|cap| triangulated(&cap.outline)).collect();
        if caps.is_empty() {
            continue;
        }
        let face = if front { &shape.front } else { &shape.back };
        let colour = std::array::from_fn(|i| face.mask_colour[i]);
        let mut primitive = Primitive::new(materials.add(Material::solid("Tented via", colour, 0.0, 0.45)));
        let inset = if front { -0.001 } else { 0.001 };
        flat(shape, &caps, face.z + inset, !front, None, &mut primitive);
        primitives.push(primitive);
    }
    primitives.retain(|primitive| !primitive.indices.is_empty());
    Mesh { name: "PCB".into(), primitives }
}

fn paste(shape: &BoardShape, materials: &mut Materials) -> Option<Mesh> {
    let mut primitive = Primitive::new(0);
    for (face, outward) in [(&shape.front, 1.0f32), (&shape.back, -1.0)] {
        if face.paste.outline_count() == 0 {
            continue;
        }
        let top = face.z + outward * paste_height(face);
        flat(shape, &triangulated(&face.paste), top, outward > 0.0, None, &mut primitive);
        let z = if outward > 0.0 { [face.z, top] } else { [top, face.z] };
        walls(shape, &face.paste, z, |_, _| 0, std::slice::from_mut(&mut primitive));
    }
    if primitive.indices.is_empty() {
        return None;
    }
    primitive.material = materials.add(Material::solid("Solder paste", PASTE_COLOUR, 1.0, 0.56));
    Some(Mesh { name: "Solder paste".into(), primitives: vec![primitive] })
}

fn paste_height(face: &Face) -> f32 {
    let room = (face.component_z - face.z).abs() - 0.002;
    if room > 0.02 { room.min(PASTE_HEIGHT_MM) } else { PASTE_HEIGHT_MM }
}

pub fn add(shape: &BoardShape, options: &Options, materials: &mut Materials, document: &mut Document, summary: &mut Summary) -> Vec<usize> {
    let grid = Grid::new(shape.min, shape.max, options.pixels_per_mm, options.longest_texture);
    summary.texture = [grid.width, grid.height];
    let mesh = board(shape, &grid, materials, document);
    let mut node = Node::named("PCB");
    node.mesh = Some(document.mesh(mesh));
    let mut nodes = vec![document.node(node)];
    if let Some(mesh) = options.shows_paste().then(|| paste(shape, materials)).flatten() {
        let mut node = Node::named("Solder paste");
        node.mesh = Some(document.mesh(mesh));
        nodes.push(document.node(node));
    }
    nodes
}
