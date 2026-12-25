use std::f64::consts::PI;

use super::image::{DrawItem, GerberImage};
use super::raster::{Bounds, Geo};
use crate::geom::V2;
use crate::geom::convert_basic_shapes_to_polygon::{transform_circle_to_polygon, transform_oval_to_polygon, transform_ring_to_polygon};
use crate::geom::rtree::RTree;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;

const NM_PER_GERBER_UNIT: f64 = 10.0;
const MAX_ERROR: i32 = 1000;

pub(super) fn nm(point: [f64; 2]) -> V2 {
    V2::new((point[0] * NM_PER_GERBER_UNIT).round() as i32, (point[1] * NM_PER_GERBER_UNIT).round() as i32)
}

pub(super) fn fits_a_board(geo: &Geo) -> bool {
    const LIMIT: f64 = i32::MAX as f64 / NM_PER_GERBER_UNIT;
    let bounds = match geo {
        Geo::Arc { c, r, start, sweep, half_width } => Bounds::of_points(&arc_points(*c, *r, *start, *sweep, f64::from(MAX_ERROR) / NM_PER_GERBER_UNIT)).grown(*half_width),
        _ => geo.bounds(),
    };
    bounds.is_empty() || [bounds.min_x, bounds.min_y, bounds.max_x, bounds.max_y].iter().all(|value| value.abs() < LIMIT)
}

pub(super) fn length_nm(value: f64) -> i32 {
    (value * NM_PER_GERBER_UNIT).round() as i32
}

fn outline(set: &mut ShapePolySet, points: impl IntoIterator<Item = V2>) {
    let index = set.new_outline();
    for point in points {
        set.append(point, index, -1);
    }
}

pub(super) fn polygon(points: &[V2]) -> ShapePolySet {
    let mut set = ShapePolySet::new();
    outline(&mut set, points.iter().copied());
    set
}

pub(super) fn arc_points(centre: [f64; 2], radius: f64, start: f64, sweep: f64, max_error: f64) -> Vec<[f64; 2]> {
    let step = if radius > max_error { 2.0 * (1.0 - max_error / radius).acos() } else { PI / 4.0 };
    let count = ((sweep.to_radians().abs() / step).ceil() as usize).clamp(2, 720);
    (0..=count)
        .map(|i| {
            let angle = (start + sweep * i as f64 / count as f64).to_radians();
            [centre[0] + radius * angle.cos(), centre[1] + radius * angle.sin()]
        })
        .collect()
}

pub(super) fn add_geo(set: &mut ShapePolySet, geo: &Geo) {
    match geo {
        Geo::Disc { c, r } => {
            if length_nm(*r) > 0 {
                transform_circle_to_polygon(set, nm(*c), length_nm(*r), MAX_ERROR, ErrorLoc::Inside);
            }
        }
        Geo::Capsule { a, b, r } => {
            if length_nm(*r) > 0 {
                transform_oval_to_polygon(set, nm(*a), nm(*b), length_nm(2.0 * r), MAX_ERROR, ErrorLoc::Inside, 0);
            }
        }
        Geo::Polygon(points) => {
            if points.len() > 2 {
                outline(set, points.iter().map(|p| nm(*p)));
            }
        }
        Geo::Arc { c, r, half_width, start, sweep } => {
            let spine: Vec<V2> = arc_points(*c, *r, *start, *sweep, f64::from(MAX_ERROR) / NM_PER_GERBER_UNIT).into_iter().map(nm).collect();
            for pair in spine.windows(2) {
                transform_oval_to_polygon(set, pair[0], pair[1], length_nm(2.0 * half_width), MAX_ERROR, ErrorLoc::Inside, 0);
            }
        }
        Geo::Annulus { c, inner, outer } => {
            let width = length_nm(outer - inner);
            if width > 0 {
                transform_ring_to_polygon(set, nm(*c), length_nm(*inner) + width / 2, width, MAX_ERROR, ErrorLoc::Inside);
            }
        }
        Geo::Holed(shape, hole) => {
            let mut outer = ShapePolySet::new();
            add_geo(&mut outer, shape);
            let mut inner = ShapePolySet::new();
            add_geo(&mut inner, hole);
            outer.boolean_subtract(&inner);
            set.append_set(&outer);
        }
        Geo::Compound(parts) => {
            let mut all = ShapePolySet::new();
            for (exposed, part) in parts {
                let mut one = ShapePolySet::new();
                add_geo(&mut one, part);
                if *exposed {
                    all.append_set(&one);
                } else {
                    all.simplify();
                    all.boolean_subtract(&one);
                }
            }
            all.simplify();
            set.append_set(&all);
        }
    }
}

pub(super) fn geo_set(geo: &Geo) -> ShapePolySet {
    let mut set = ShapePolySet::new();
    add_geo(&mut set, geo);
    set
}

pub(super) fn item_set(image: &GerberImage, item: &DrawItem) -> ShapePolySet {
    image.prepare(item).map(|geo| geo_set(&geo)).unwrap_or_default()
}

pub(super) struct Island {
    pub outer: Vec<V2>,
    pub holes: Vec<Vec<V2>>,
    pub min: V2,
    pub max: V2,
}

fn inside_ring(ring: &[V2], p: V2) -> bool {
    let mut inside = false;
    let mut previous = match ring.last() {
        Some(last) => *last,
        None => return false,
    };
    for &current in ring {
        let cross = i64::from(current.x - previous.x) * i64::from(p.y - previous.y) - i64::from(current.y - previous.y) * i64::from(p.x - previous.x);
        if cross == 0 && p.x >= previous.x.min(current.x) && p.x <= previous.x.max(current.x) && p.y >= previous.y.min(current.y) && p.y <= previous.y.max(current.y) {
            return true;
        }
        if (previous.y > p.y) != (current.y > p.y) && (cross > 0) == (current.y > previous.y) {
            inside = !inside;
        }
        previous = current;
    }
    inside
}

impl Island {
    pub fn contains(&self, p: V2) -> bool {
        inside_ring(&self.outer, p) && !self.holes.iter().any(|hole| inside_ring(hole, p))
    }
}

pub(super) struct Layer {
    pub islands: Vec<Island>,
    tree: RTree<u32, i32, 2>,
}

impl Layer {
    pub fn build(image: &GerberImage) -> Layer {
        let mut done = ShapePolySet::new();
        let mut run = ShapePolySet::new();
        let mut clearing = false;
        let flush = |done: &mut ShapePolySet, run: &mut ShapePolySet, clearing: bool| {
            if run.outline_count() == 0 {
                return;
            }
            run.simplify();
            if clearing {
                done.boolean_subtract(run);
            } else {
                done.boolean_add(run);
            }
            *run = ShapePolySet::new();
        };
        for item in &image.items {
            let clear = image.is_clear(item);
            if clear != clearing {
                flush(&mut done, &mut run, clearing);
                clearing = clear;
            }
            run.append_set(&item_set(image, item));
        }
        flush(&mut done, &mut run, clearing);
        let mut islands = Vec::with_capacity(done.outline_count() as usize);
        let mut tree = RTree::new();
        for index in 0..done.outline_count() {
            let outer = done.coutline(index).cpoints().to_vec();
            if outer.len() < 3 {
                continue;
            }
            let holes = (0..done.hole_count(index)).map(|hole| done.chole(index, hole).cpoints().to_vec()).collect();
            let min = outer.iter().fold(V2::new(i32::MAX, i32::MAX), |a, p| V2::new(a.x.min(p.x), a.y.min(p.y)));
            let max = outer.iter().fold(V2::new(i32::MIN, i32::MIN), |a, p| V2::new(a.x.max(p.x), a.y.max(p.y)));
            tree.insert([min.x, min.y], [max.x, max.y], islands.len() as u32);
            islands.push(Island { outer, holes, min, max });
        }
        Layer { islands, tree }
    }

    pub fn island_at(&self, p: V2) -> Option<u32> {
        let mut found = None;
        self.tree.search([p.x, p.y], [p.x, p.y], |id| {
            if self.islands[id as usize].contains(p) {
                found = Some(id);
                return false;
            }
            true
        });
        found
    }

    pub fn island_overlapping(&self, shape: &ShapePolySet) -> Option<u32> {
        if shape.outline_count() == 0 {
            return None;
        }
        let points = shape.coutline(0).cpoints();
        let min = points.iter().fold(V2::new(i32::MAX, i32::MAX), |a, p| V2::new(a.x.min(p.x), a.y.min(p.y)));
        let max = points.iter().fold(V2::new(i32::MIN, i32::MIN), |a, p| V2::new(a.x.max(p.x), a.y.max(p.y)));
        let mut near = Vec::new();
        self.tree.search([min.x, min.y], [max.x, max.y], |id| {
            near.push(id);
            true
        });
        let mut best: Option<(f64, u32)> = None;
        for id in near {
            let island = &self.islands[id as usize];
            let mut common = polygon(&island.outer);
            if !island.holes.is_empty() {
                let mut holes = ShapePolySet::new();
                for hole in &island.holes {
                    outline(&mut holes, hole.iter().copied());
                }
                common.boolean_subtract(&holes);
            }
            common.boolean_intersection(shape);
            let area = common.area();
            if area > 0.0 && best.is_none_or(|(largest, _)| area > largest) {
                best = Some((area, id));
            }
        }
        best.map(|(_, id)| id)
    }
}
