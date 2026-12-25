// Port of KiCad 10.0.8 libs/kimath/src/bezier_curves.cpp and include/bezier_curves.h (BEZIER, TransformEllipseToBeziers).

use std::f64::consts::PI;

use super::eda_angle::{ANGLE_0, ANGLE_360, EdaAngle};
use super::ellipse::Ellipse;
use super::trigo::rotate_point_d;
use super::vector2d::V2D;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bezier {
    pub start: V2D,
    pub c1: V2D,
    pub c2: V2D,
    pub end: V2D,
}

pub fn transform_ellipse_to_beziers(ellipse: &Ellipse, beziers: &mut Vec<Bezier>) {
    let mut arc_angle = -(ellipse.end_angle - ellipse.start_angle);
    if arc_angle >= ANGLE_0 {
        arc_angle -= ANGLE_360;
    }
    let min_beziers_per_circle = 4;
    let num_beziers = (arc_angle.as_radians() / (2.0 * PI / f64::from(min_beziers_per_circle))).abs().ceil() as i32;
    let angle_increment = arc_angle.as_radians() / f64::from(num_beziers);
    let theta = angle_increment;
    let k = (4.0 / 3.0) * (theta / 4.0).tan();
    let first = Bezier {
        start: V2D::new(1.0, 0.0),
        c1: V2D::new(1.0, k),
        c2: V2D::new(theta.cos() + k * theta.sin(), theta.sin() - k * theta.cos()),
        end: V2D::new(theta.cos(), theta.sin()),
    };
    let transform_point = |mut point: V2D, angle: f64| {
        rotate_point_d(&mut point, -EdaAngle::radians(angle - ellipse.start_angle.as_radians()));
        point = V2D::new(point.x * ellipse.major_radius, point.y * ellipse.minor_radius);
        rotate_point_d(&mut point, -ellipse.rotation);
        point + ellipse.center
    };
    for i in 0..num_beziers {
        let angle = f64::from(i) * angle_increment;
        beziers.push(Bezier {
            start: transform_point(first.start, angle),
            c1: transform_point(first.c1, angle),
            c2: transform_point(first.c2, angle),
            end: transform_point(first.end, angle),
        });
    }
}
