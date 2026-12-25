// Port of KiCad 10.0.8 pcbnew/footprint.cpp (BuildCourtyardCaches, GetCourtyard).

use std::collections::BTreeMap;

use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape_poly_set::ShapePolySet;

use super::board_outline::convert_outline_to_polygon;
use super::footprint::Footprint;
use super::item::Drawing;
use super::layer::PcbLayerId;
use super::units::mm_to_iu;

const DEFAULT_COURTYARD_WIDTH_MM: f64 = 0.05;

pub fn courtyard(footprint: &Footprint, layer: PcbLayerId) -> ShapePolySet {
    courtyard_and_flag(footprint, layer).0
}

pub fn courtyard_cache(footprint: &Footprint, layer: PcbLayerId) -> Option<ShapePolySet> {
    let (polygon, well_formed) = courtyard_and_flag(footprint, layer);
    well_formed.then_some(polygon)
}

fn courtyard_and_flag(footprint: &Footprint, layer: PcbLayerId) -> (ShapePolySet, bool) {
    let mut widths = BTreeMap::new();
    let shapes: Vec<_> = footprint
        .drawings
        .iter()
        .filter_map(|drawing| match drawing {
            Drawing::Shape(shape) if shape.layer == layer => {
                *widths.entry(shape.base.stroke.width).or_insert(0) += 1;
                Some(&shape.base)
            }
            _ => None,
        })
        .collect();
    let mut polygon = ShapePolySet::new();
    if shapes.is_empty() {
        return (polygon, true);
    }
    let max_error = mm_to_iu(0.005);
    let well_formed = convert_outline_to_polygon(&shapes, &mut polygon, max_error, max_error, mm_to_iu(0.02));
    if well_formed {
        polygon.inflate(-max_error, CornerStrategy::ChamferAcuteCorners, max_error, false);
        let mut width = 0;
        let mut count = 0;
        for (&w, &c) in &widths {
            if c > count {
                (width, count) = (w, c);
            }
        }
        if width == 0 {
            width = mm_to_iu(DEFAULT_COURTYARD_WIDTH_MM);
        }
        if polygon.outline_count() > 0 {
            polygon.outline_mut(0).set_width(width);
        }
    }
    (polygon, well_formed)
}

#[cfg(test)]
mod tests {
    use super::super::layer::B_CRTYD;
    use super::super::shape::{Shape, ShapeType};
    use super::*;
    use crate::geom::V2;

    const SEGMENTS: [[f64; 4]; 12] = [
        [-6.025, -1.5, -6.025, 1.5],
        [-5.502647, -2.214616, -5.5, -2.225],
        [-5.502647, 2.214616, -5.5, 2.225],
        [-5.5, -5.25, -5.5, -2.225],
        [-5.5, 5.25, -5.5, 2.225],
        [-5.25, -5.5, 5.25, -5.5],
        [-5.25, 5.5, 5.25, 5.5],
        [5.5, -5.25, 5.5, -2.221321],
        [5.5, -2.221321, 5.502647, -2.214616],
        [5.5, 5.25, 5.5, 2.225],
        [5.502647, 2.214616, 5.5, 2.225],
        [6.025, 1.5, 6.025, -1.5],
    ];

    const ARCS: [[f64; 6]; 8] = [
        [-6.025, -1.5, -5.880489, -1.942586, -5.502647, -2.214616],
        [-5.502647, 2.214616, -5.88049, 1.942586, -6.025, 1.5],
        [-5.5, -5.25, -5.426777, -5.426777, -5.25, -5.5],
        [-5.25, 5.5, -5.426777, 5.426777, -5.5, 5.25],
        [5.25, -5.5, 5.426777, -5.426777, 5.5, -5.25],
        [5.5, 5.25, 5.426777, 5.426777, 5.25, 5.5],
        [5.502647, -2.214616, 5.880489, -1.942586, 6.025, -1.5],
        [6.025, 1.5, 5.88049, 1.942586, 5.502647, 2.214616],
    ];

    fn point(x: f64, y: f64) -> V2 {
        V2::new(mm_to_iu(x), mm_to_iu(y))
    }

    fn shapes() -> Vec<Shape> {
        let segments = SEGMENTS.iter().map(|s| {
            let mut shape = Shape::new(ShapeType::Segment);
            shape.base.start = point(s[0], s[1]);
            shape.base.end = point(s[2], s[3]);
            shape
        });
        let arcs = ARCS.iter().map(|a| {
            let mut shape = Shape::new(ShapeType::Arc);
            shape.base.set_arc_geometry(point(a[0], a[1]), point(a[2], a[3]), point(a[4], a[5]));
            shape
        });
        segments
            .chain(arcs)
            .map(|mut shape| {
                shape.layer = B_CRTYD;
                shape.base.stroke.width = mm_to_iu(0.05);
                shape
            })
            .collect()
    }

    fn assert_closes(shapes: &[Shape], order: &[usize]) {
        let mut footprint = Footprint::default();
        footprint.drawings = order.iter().map(|&index| Drawing::Shape(shapes[index].clone())).collect();
        let (polygon, well_formed) = courtyard_and_flag(&footprint, B_CRTYD);
        assert!(well_formed, "order {order:?}");
        assert_eq!(polygon.outline_count(), 1, "order {order:?}");
    }

    #[test]
    fn courtyard_closure_cases() {
        let cases: [(&str, fn()); 2] = [
            ("courtyard_closes_from_every_seed_shape", || {
                let shapes = shapes();
                let mut order: Vec<usize> = (0..shapes.len()).collect();
                for _ in 0..shapes.len() {
                    assert_closes(&shapes, &order);
                    order.rotate_left(1);
                }
            }),
            ("courtyard_closes_in_arbitrary_shape_order", || {
                let shapes = shapes();
                let mut order: Vec<usize> = (0..shapes.len()).collect();
                let mut state = 42u64;
                for _ in 0..64 {
                    for index in (1..order.len()).rev() {
                        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                        order.swap(index, (state >> 33) as usize % (index + 1));
                    }
                    assert_closes(&shapes, &order);
                }
            }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
