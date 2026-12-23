use truck_meshalgo::prelude::{BoundedCurve, Cut, MetricSpace, ParametricCurve, Point3, SearchParameter};
use truck_stepio::r#in::alias::{Curve2D, Curve3D, PCurve, Surface};

macro_rules! clamp_domain {
    ($surface:expr) => {{
        let surface = $surface;
        let degree = surface.udegree();
        if !surface.uknot_vec().is_clamped(degree) {
            let (low, high) = (surface.uknot(degree), surface.uknot(surface.uknot_vec().len() - degree - 1));
            *surface = surface.ucut(low);
            surface.ucut(high);
        }
        let degree = surface.vdegree();
        if !surface.vknot_vec().is_clamped(degree) {
            let (low, high) = (surface.vknot(degree), surface.vknot(surface.vknot_vec().len() - degree - 1));
            *surface = surface.vcut(low);
            surface.vcut(high);
        }
    }};
}

pub fn clamp_surface(surface: &mut Surface) {
    match surface {
        Surface::BSplineSurface(surface) => clamp_domain!(&mut **surface),
        Surface::NurbsSurface(surface) => clamp_domain!(surface.non_rationalized_mut()),
        Surface::ElementarySurface(_) | Surface::SweptCurve(_) => {}
    }
}

macro_rules! clamp_range {
    ($curve:expr) => {{
        let curve = $curve;
        if !curve.is_clamped() {
            let degree = curve.degree();
            let (low, high) = (curve.knot(degree), curve.knot(curve.knot_vec().len() - degree - 1));
            *curve = curve.cut(low);
            curve.cut(high);
        }
    }};
}

fn clamp_plane_curve(curve: &mut Curve2D) {
    match curve {
        Curve2D::BSplineCurve(curve) => clamp_range!(curve),
        Curve2D::NurbsCurve(curve) => clamp_range!(curve),
        Curve2D::Line(_) | Curve2D::Polyline(_) | Curve2D::Conic(_) => {}
    }
}

pub fn clamp_curve(curve: &mut Curve3D) {
    match curve {
        Curve3D::BSplineCurve(curve) => clamp_range!(curve),
        Curve3D::NurbsCurve(curve) => clamp_range!(curve),
        Curve3D::PCurve(on_surface) => {
            let (mut plane_curve, mut surface) = on_surface.clone().decompose();
            clamp_plane_curve(&mut plane_curve);
            clamp_surface(&mut surface);
            *on_surface = PCurve::new(plane_curve, surface);
        }
        Curve3D::Line(_) | Curve3D::Polyline(_) | Curve3D::Conic(_) => {}
    }
}

const VERTEX_GAP: f64 = 1e-4;
const SEARCH_ITERATIONS: usize = 100;
const RANGE_SLACK: f64 = 1e-9;
const ARC_SAMPLES: u32 = 32;
const STRAIGHT_ARC_PER_CHORD: f64 = 1.2;

pub fn trim_curve(curve: &mut Curve3D, start: Point3, end: Point3) {
    if start.distance(curve.front()) <= VERTEX_GAP && end.distance(curve.back()) <= VERTEX_GAP {
        return;
    }
    let (first, last) = curve.range_tuple();
    let (Some(low), Some(high)) = (curve.search_parameter(start, None, SEARCH_ITERATIONS), curve.search_parameter(end, None, SEARCH_ITERATIONS)) else { return };
    if low >= high || low < first - RANGE_SLACK || high > last + RANGE_SLACK {
        return;
    }
    if start.distance(curve.subs(low)) > VERTEX_GAP || end.distance(curve.subs(high)) > VERTEX_GAP {
        return;
    }
    let at = |index: u32| curve.subs(low + (high - low) * f64::from(index) / f64::from(ARC_SAMPLES));
    let arc: f64 = (0..ARC_SAMPLES).map(|index| at(index).distance(at(index + 1))).sum();
    let closed = curve.front().distance(curve.back()) <= VERTEX_GAP;
    if closed && arc > start.distance(end) * STRAIGHT_ARC_PER_CHORD {
        return;
    }
    if low > first + RANGE_SLACK {
        *curve = curve.cut(low);
    }
    if high < last - RANGE_SLACK {
        curve.cut(high);
    }
}
