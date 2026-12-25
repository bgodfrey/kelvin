use crate::geom::V2;

use super::pcb_array_options::ArrayOptions;

const MM: i32 = 1_000_000;

fn mm(value: f64) -> i32 {
    (value * f64::from(MM)).round() as i32
}

#[derive(Clone, Copy)]
struct GridGeometry {
    nx: i32,
    ny: i32,
    delta: (f64, f64),
    offset: (f64, f64),
    stagger: i32,
    stagger_by_row: bool,
    alternate_numbers: bool,
    horizontal_then_vertical: bool,
}

fn grid_options(geometry: GridGeometry) -> ArrayOptions {
    ArrayOptions::Grid {
        nx: geometry.nx,
        ny: geometry.ny,
        horizontal_then_vertical: geometry.horizontal_then_vertical,
        reverse_numbering_alternate: geometry.alternate_numbers,
        delta: V2::new(mm(geometry.delta.0), mm(geometry.delta.1)),
        offset: V2::new(mm(geometry.offset.0), mm(geometry.offset.1)),
        stagger: geometry.stagger,
        stagger_rows: geometry.stagger_by_row,
        centred: false,
    }
}

fn circular_options(n_pts: i32, angle: f64, rotate_items: bool) -> ArrayOptions {
    ArrayOptions::Circular {
        n_pts,
        angle,
        angle_offset: 0.0,
        clockwise: false,
        centre: V2::new(0, 0),
        rotate_items,
    }
}

fn check_transforms(options: &ArrayOptions, position: V2, expected: &[((f64, f64), f64)]) {
    assert_eq!(options.array_size() as usize, expected.len());
    for (index, ((x, y), rotation)) in expected.iter().enumerate() {
        let (offset, angle) = options.transform(index as i32, position).unwrap();
        assert!(
            (offset.x - mm(*x)).abs() <= 1 && (offset.y - mm(*y)).abs() <= 1 && (angle.0 - rotation).abs() <= 0.001,
            "index {index}: got ({}, {}) at {} degrees, expected ({}, {}) at {rotation} degrees",
            offset.x,
            offset.y,
            angle.0,
            mm(*x),
            mm(*y)
        );
    }
}

fn plain(points: &[(f64, f64)]) -> Vec<((f64, f64), f64)> {
    points.iter().map(|&point| (point, 0.0)).collect()
}

const BASE: GridGeometry = GridGeometry {
    nx: 2,
    ny: 3,
    delta: (2.0, 2.0),
    offset: (0.0, 0.0),
    stagger: 1,
    stagger_by_row: true,
    alternate_numbers: false,
    horizontal_then_vertical: true,
};

#[test]
fn grid_geometry_cases_of_the_kicad_qa_suite() {
    let origin = V2::new(0, 0);
    let rect = [(0.0, 0.0), (2.0, 0.0), (0.0, 2.0), (2.0, 2.0), (0.0, 4.0), (2.0, 4.0)];
    check_transforms(&grid_options(BASE), origin, &plain(&rect));
    check_transforms(
        &grid_options(GridGeometry { delta: (2.0, 2.0), offset: (0.1, 0.2), ..BASE }),
        origin,
        &plain(&[(0.0, 0.0), (2.0, 0.2), (0.1, 2.0), (2.1, 2.2), (0.2, 4.0), (2.2, 4.2)]),
    );
    check_transforms(
        &grid_options(GridGeometry { delta: (3.0, 2.0), stagger: 3, ..BASE }),
        origin,
        &plain(&[(0.0, 0.0), (3.0, 0.0), (1.0, 2.0), (4.0, 2.0), (2.0, 4.0), (5.0, 4.0)]),
    );
    check_transforms(
        &grid_options(GridGeometry { delta: (3.0, 2.0), stagger: 2, stagger_by_row: false, ..BASE }),
        origin,
        &plain(&[(0.0, 0.0), (3.0, 1.0), (0.0, 2.0), (3.0, 3.0), (0.0, 4.0), (3.0, 5.0)]),
    );
    check_transforms(
        &grid_options(GridGeometry { alternate_numbers: true, ..BASE }),
        origin,
        &plain(&[(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0), (0.0, 4.0), (2.0, 4.0)]),
    );
    check_transforms(
        &grid_options(GridGeometry { horizontal_then_vertical: false, ..BASE }),
        origin,
        &plain(&[(0.0, 0.0), (0.0, 2.0), (0.0, 4.0), (2.0, 0.0), (2.0, 2.0), (2.0, 4.0)]),
    );
}

#[test]
fn circular_geometry_cases_of_the_kicad_qa_suite() {
    let item = V2::new(mm(10.0), 0);
    check_transforms(&circular_options(4, 0.0, false), item, &plain(&[(0.0, 0.0), (-10.0, -10.0), (-20.0, 0.0), (-10.0, 10.0)]));
    check_transforms(
        &circular_options(4, 0.0, true),
        item,
        &[((0.0, 0.0), 0.0), ((-10.0, -10.0), 90.0), ((-20.0, 0.0), 180.0), ((-10.0, 10.0), 270.0)],
    );
    check_transforms(
        &circular_options(3, 45.0, true),
        item,
        &[((0.0, 0.0), 0.0), ((-2.9289321881, -7.0710678118), 45.0), ((-10.0, -10.0), 90.0)],
    );
}
