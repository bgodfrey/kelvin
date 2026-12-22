// Port of KiCad 10.0.8 libs/kimath/include/geometry/shape_poly_set.h (TRIANGULATED_POLYGON).

use crate::geom::box2::Box2I;
use crate::geom::seg::Seg;
use crate::geom::shape_line_chain_base::LineChainBase;
use crate::geom::vector2d::{V2, V2D};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tri {
    pub a: i32,
    pub b: i32,
    pub c: i32,
}

#[derive(Clone, Debug)]
enum Triangles {
    Narrow(Vec<[u16; 3]>),
    Wide(Vec<Tri>),
}

impl Default for Triangles {
    fn default() -> Triangles {
        Triangles::Narrow(Vec::new())
    }
}

fn narrow(tri: Tri) -> Option<[u16; 3]> {
    Some([u16::try_from(tri.a).ok()?, u16::try_from(tri.b).ok()?, u16::try_from(tri.c).ok()?])
}

fn wide([a, b, c]: [u16; 3]) -> Tri {
    Tri { a: a.into(), b: b.into(), c: c.into() }
}

impl Triangles {
    fn of(triangles: &[Tri]) -> Triangles {
        if triangles.iter().all(|&tri| narrow(tri).is_some()) {
            Triangles::Narrow(triangles.iter().map(|&tri| narrow(tri).expect("every index fits")).collect())
        } else {
            Triangles::Wide(triangles.to_vec())
        }
    }

    fn len(&self) -> usize {
        match self {
            Triangles::Narrow(triangles) => triangles.len(),
            Triangles::Wide(triangles) => triangles.len(),
        }
    }

    fn get(&self, index: usize) -> Tri {
        match self {
            Triangles::Narrow(triangles) => wide(triangles[index]),
            Triangles::Wide(triangles) => triangles[index],
        }
    }

    fn push(&mut self, tri: Tri) {
        match self {
            Triangles::Narrow(triangles) => match narrow(tri) {
                Some(small) => triangles.push(small),
                None => *self = Triangles::Wide(triangles.iter().copied().map(wide).chain([tri]).collect()),
            },
            Triangles::Wide(triangles) => triangles.push(tri),
        }
    }

    fn heap_bytes(&self) -> usize {
        match self {
            Triangles::Narrow(triangles) => triangles.capacity() * std::mem::size_of::<[u16; 3]>(),
            Triangles::Wide(triangles) => triangles.capacity() * std::mem::size_of::<Tri>(),
        }
    }

    fn shrink_to_fit(&mut self) {
        match self {
            Triangles::Narrow(triangles) => triangles.shrink_to_fit(),
            Triangles::Wide(triangles) => triangles.shrink_to_fit(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct TriangulatedPolygon {
    source_outline: i32,
    triangles: Triangles,
    vertices: Vec<V2>,
}

#[derive(Clone, Copy, Debug)]
pub struct TriRef<'a> {
    pub tri: Tri,
    pub parent: &'a TriangulatedPolygon,
}

impl TriangulatedPolygon {
    pub fn heap_bytes(&self) -> usize {
        self.triangles.heap_bytes() + self.vertices.capacity() * std::mem::size_of::<V2>()
    }

    pub fn shrink_to_fit(&mut self) {
        self.triangles.shrink_to_fit();
        self.vertices.shrink_to_fit();
    }

    pub fn new(source_outline: i32) -> TriangulatedPolygon {
        TriangulatedPolygon { source_outline, triangles: Triangles::default(), vertices: Vec::new() }
    }

    pub fn from_parts(source_outline: i32, triangles: Vec<Tri>, vertices: Vec<V2>) -> TriangulatedPolygon {
        TriangulatedPolygon { source_outline, triangles: Triangles::of(&triangles), vertices }
    }

    pub fn clear(&mut self) {
        self.vertices.clear();
        self.triangles = Triangles::default();
    }

    pub fn get_triangle(&self, index: usize) -> (V2, V2, V2) {
        let tri = self.triangles.get(index);
        (self.vertices[tri.a as usize], self.vertices[tri.b as usize], self.vertices[tri.c as usize])
    }

    pub fn add_triangle(&mut self, a: i32, b: i32, c: i32) {
        self.triangles.push(Tri { a, b, c });
    }

    pub fn add_vertex(&mut self, p: V2) {
        self.vertices.push(p);
    }

    pub fn get_triangle_count(&self) -> usize {
        self.triangles.len()
    }

    pub fn get_source_outline_index(&self) -> i32 {
        self.source_outline
    }

    pub fn set_source_outline_index(&mut self, index: i32) {
        self.source_outline = index;
    }

    pub fn triangle(&self, index: usize) -> Tri {
        self.triangles.get(index)
    }

    pub fn triangles(&self) -> impl ExactSizeIterator<Item = Tri> + '_ {
        (0..self.triangles.len()).map(|index| self.triangles.get(index))
    }

    #[cfg(test)]
    pub fn set_triangles(&mut self, triangles: &[Tri]) {
        self.triangles = Triangles::of(triangles);
    }

    pub fn copy_triangles_from(&mut self, other: &TriangulatedPolygon) {
        self.triangles = other.triangles.clone();
    }

    pub fn vertices(&self) -> &[V2] {
        &self.vertices
    }

    pub fn set_vertices(&mut self, vertices: &[V2]) {
        self.vertices = vertices.to_vec();
    }

    pub fn get_vertex_count(&self) -> usize {
        self.vertices.len()
    }

    pub fn move_by(&mut self, vec: V2) {
        for vertex in &mut self.vertices {
            *vertex += vec;
        }
    }

    pub fn tri_refs(&self) -> impl Iterator<Item = TriRef<'_>> {
        self.triangles().map(move |tri| TriRef { tri, parent: self })
    }
}

impl TriRef<'_> {
    fn vertex(&self, i: i32) -> V2 {
        self.parent.vertices[i as usize]
    }

    pub fn bbox(&self, clearance: i32) -> Box2I {
        let mut bbox = Box2I::from_size(self.vertex(self.tri.a), V2::ZERO);
        bbox.merge_point(self.vertex(self.tri.b));
        bbox.merge_point(self.vertex(self.tri.c));
        if clearance != 0 {
            bbox.inflate_by(clearance);
        }
        bbox
    }

    pub fn area(&self) -> f64 {
        let aa = self.vertex(self.tri.a);
        let bb = self.vertex(self.tri.b);
        let cc = self.vertex(self.tri.c);
        let ba = V2D::from(bb - aa);
        let cb = V2D::from(cc - bb);
        (cb.cross(ba) * 0.5).abs()
    }

    pub fn is_solid(&self) -> bool {
        true
    }
}

impl LineChainBase for TriRef<'_> {
    fn get_point(&self, index: i32) -> V2 {
        match index {
            0 => self.vertex(self.tri.a),
            1 => self.vertex(self.tri.b),
            2 => self.vertex(self.tri.c),
            _ => V2::ZERO,
        }
    }

    fn get_segment(&self, index: i32) -> Seg {
        let (a, b, c) = (self.vertex(self.tri.a), self.vertex(self.tri.b), self.vertex(self.tri.c));
        match index {
            0 => Seg::new(a, b),
            1 => Seg::new(b, c),
            2 => Seg::new(c, a),
            _ => Seg::from_coords(0, 0, 0, 0),
        }
    }

    fn get_point_count(&self) -> usize {
        3
    }

    fn get_segment_count(&self) -> usize {
        3
    }

    fn is_closed_base(&self) -> bool {
        true
    }
}

pub(crate) fn triangulation_heap_bytes(polys: &[TriangulatedPolygon]) -> usize {
    polys.len() * std::mem::size_of::<TriangulatedPolygon>() + polys.iter().map(TriangulatedPolygon::heap_bytes).sum::<usize>()
}

pub(crate) fn shrink_triangulation(polys: &mut Vec<TriangulatedPolygon>) {
    polys.iter_mut().for_each(TriangulatedPolygon::shrink_to_fit);
    polys.shrink_to_fit();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangles_past_the_u16_index_range_keep_every_index_and_their_order() {
        let small = [Tri { a: 0, b: 1, c: 65_535 }, Tri { a: 7, b: 3, c: 2 }];
        let large = Tri { a: 65_536, b: 4, c: 70_000 };
        let mut grown = TriangulatedPolygon::new(0);
        for tri in small.iter().chain([&large, &small[1]]) {
            grown.add_triangle(tri.a, tri.b, tri.c);
        }
        let all: Vec<Tri> = small.iter().copied().chain([large, small[1]]).collect();
        assert_eq!(grown.triangles().collect::<Vec<_>>(), all);
        assert_eq!(TriangulatedPolygon::from_parts(0, all.clone(), Vec::new()).triangles().collect::<Vec<_>>(), all);
        let narrow = TriangulatedPolygon::from_parts(0, small.to_vec(), Vec::new());
        assert_eq!(narrow.triangles().collect::<Vec<_>>(), small);
        assert_eq!(narrow.heap_bytes(), 2 * 6);
        assert_eq!(TriangulatedPolygon::from_parts(0, vec![Tri { a: -1, b: 0, c: 1 }], Vec::new()).triangle(0), Tri { a: -1, b: 0, c: 1 });
    }
}
