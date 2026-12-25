// Port of KiCad 10.0.8 plugins/3d/oce/loadmodel.cpp (readIGES): the curves and surfaces that IGESControl_Reader builds,
// with truck in place of OpenCASCADE.

use truck_meshalgo::prelude::*;
use truck_stepio::r#in::alias::re_exports::{BSplineCurve, BSplineSurface, KnotVec, Line, NurbsCurve, NurbsSurface, Plane, PolylineCurve, Processor, ExtrudedCurve, RevolutedCurve, Sphere as TruckSphere, Torus};
use truck_stepio::r#in::alias::Sphere;
use truck_stepio::r#in::alias::{Curve3D, ElementarySurface, Surface, SweptCurve};

use crate::geom::xyz::{add, cross, dot, length, sub};

use super::records::{Entry, Iges};

const MAXIMUM_CHAIN: usize = 8;
const ARC_SEGMENT: f64 = std::f64::consts::FRAC_PI_2;
const SAMPLES_PER_CURVE: usize = 48;

type Matrix = [[f64; 4]; 3];

const IDENTITY: Matrix = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

pub struct Builder<'a> {
    pub iges: &'a Iges,
}

fn point(entry: &Entry, at: usize) -> Option<[f64; 3]> {
    Some([entry.real(at)?, entry.real(at + 1)?, entry.real(at + 2)?])
}

fn to_point([x, y, z]: [f64; 3]) -> Point3 {
    Point3::new(x, y, z)
}

fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let n = length(a);
    (n > 1e-12).then(|| a.map(|c| c / n))
}

impl Builder<'_> {
    fn matrix(&self, entry: &Entry, depth: usize) -> Matrix {
        if entry.transform == 0 || depth > MAXIMUM_CHAIN {
            return IDENTITY;
        }
        let Some(matrix) = self.iges.entry(entry.transform).filter(|matrix| matrix.kind == 124) else { return IDENTITY };
        let mut own = IDENTITY;
        for row in 0..3 {
            for column in 0..4 {
                own[row][column] = matrix.real(row * 4 + column).unwrap_or(own[row][column]);
            }
        }
        let outer = self.matrix(matrix, depth + 1);
        let mut product = IDENTITY;
        for row in 0..3 {
            for column in 0..4 {
                product[row][column] = (0..3).map(|k| outer[row][k] * own[k][column]).sum::<f64>() + if column == 3 { outer[row][3] } else { 0.0 };
            }
        }
        product
    }

    fn mover(&self, entry: &Entry) -> impl Fn([f64; 3]) -> [f64; 3] {
        let matrix = self.matrix(entry, 0);
        move |p| matrix.map(|[x, y, z, offset]| dot([x, y, z], p) + offset)
    }

    fn location(&self, de: usize) -> Option<[f64; 3]> {
        let entry = self.iges.entry(de)?;
        let place = self.mover(entry);
        point(entry, 0).map(place)
    }

    fn direction(&self, de: usize) -> Option<[f64; 3]> {
        let entry = self.iges.entry(de)?;
        let place = self.mover(entry);
        let d = point(entry, 0)?;
        unit(sub(place(d), place([0.0; 3])))
    }

    pub fn curve(&self, de: usize) -> Option<Vec<Curve3D>> {
        let entry = self.iges.entry(de)?;
        match entry.kind {
            110 => {
                let place = self.mover(entry);
                let (a, b) = (place(point(entry, 0)?), place(point(entry, 3)?));
                (length(sub(a, b)) > 1e-12).then(|| vec![Curve3D::Line(Line(to_point(a), to_point(b)))])
            }
            100 => self.arc(entry).map(|curve| vec![curve]),
            104 if entry.form == 1 => self.ellipse(entry).map(|curve| vec![curve]),
            112 => self.spline(entry).map(|curve| vec![curve]),
            126 => self.bspline_curve(entry).map(|curve| vec![curve]),
            106 => self.polyline(entry).map(|curve| vec![curve]),
            102 => {
                let count = entry.count(0)?;
                let mut pieces = Vec::new();
                for n in 0..count {
                    pieces.extend(self.curve(entry.pointer(1 + n))?);
                }
                Some(pieces)
            }
            142 => self.curve(entry.pointer(3)),
            _ => None,
        }
    }

    pub fn curve_on_surface(&self, de: usize, surface: &Surface) -> Option<Vec<Curve3D>> {
        let entry = self.iges.entry(de)?;
        if entry.kind == 142 && entry.pointer(3) == 0 {
            let flat = self.curve(entry.pointer(2))?;
            return flat.into_iter().map(|curve| Some(lift(&curve, surface))).collect();
        }
        self.curve(de)
    }

    fn arc(&self, entry: &Entry) -> Option<Curve3D> {
        let z = entry.real(0)?;
        let (centre, start, end) = ([entry.real(1)?, entry.real(2)?], [entry.real(3)?, entry.real(4)?], [entry.real(5)?, entry.real(6)?]);
        let radius = (start[0] - centre[0]).hypot(start[1] - centre[1]);
        if radius <= 1e-12 {
            return None;
        }
        let first = (start[1] - centre[1]).atan2(start[0] - centre[0]);
        let last = (end[1] - centre[1]).atan2(end[0] - centre[0]);
        self.conic(entry, z, centre, [[1.0, 0.0], [0.0, 1.0]], [radius, radius], first, last)
    }

    fn ellipse(&self, entry: &Entry) -> Option<Curve3D> {
        let [a, b, c, d, e, f] = [0, 1, 2, 3, 4, 5].map(|n| entry.real(n));
        let (a, b, c, d, e, f) = (a?, b?, c?, d?, e?, f?);
        let z = entry.real(6)?;
        let (start, end) = ([entry.real(7)?, entry.real(8)?], [entry.real(9)?, entry.real(10)?]);
        let (q00, q01, q11) = (a, b / 2.0, c);
        let determinant = q00 * q11 - q01 * q01;
        if determinant <= 1e-12 {
            return None;
        }
        let centre = [-(q11 * d / 2.0 - q01 * e / 2.0) / determinant, -(q00 * e / 2.0 - q01 * d / 2.0) / determinant];
        let k = -(f + (d * centre[0] + e * centre[1]) / 2.0);
        let turn = 0.5 * (2.0 * q01).atan2(q00 - q11);
        let (cos, sin) = (turn.cos(), turn.sin());
        let lambda = |u: [f64; 2]| q00 * u[0] * u[0] + 2.0 * q01 * u[0] * u[1] + q11 * u[1] * u[1];
        let axes = [[cos, sin], [-sin, cos]];
        let radii = axes.map(|u| (k / lambda(u)).sqrt());
        if !radii.iter().all(|radius| radius.is_finite() && *radius > 1e-12) {
            return None;
        }
        let angle = |point: [f64; 2]| {
            let offset = [point[0] - centre[0], point[1] - centre[1]];
            let along = |u: [f64; 2], radius: f64| (offset[0] * u[0] + offset[1] * u[1]) / radius;
            along(axes[1], radii[1]).atan2(along(axes[0], radii[0]))
        };
        self.conic(entry, z, centre, axes, radii, angle(start), angle(end))
    }

    fn conic(&self, entry: &Entry, z: f64, centre: [f64; 2], axes: [[f64; 2]; 2], radii: [f64; 2], first: f64, mut last: f64) -> Option<Curve3D> {
        let place = self.mover(entry);
        if last <= first + 1e-12 {
            last += std::f64::consts::TAU;
        }
        let sweep = last - first;
        let segments = (sweep / ARC_SEGMENT - 1e-9).ceil().max(1.0) as usize;
        let step = sweep / segments as f64;
        let at = |angle: f64, divisor: f64| {
            let (u, v) = (radii[0] / divisor * angle.cos(), radii[1] / divisor * angle.sin());
            place([centre[0] + u * axes[0][0] + v * axes[1][0], centre[1] + u * axes[0][1] + v * axes[1][1], z])
        };
        let mut points = vec![at(first, 1.0)];
        let mut weights = vec![1.0];
        for segment in 0..segments {
            let a = first + step * segment as f64;
            points.push(at(a + step / 2.0, (step / 2.0).cos()));
            weights.push((step / 2.0).cos());
            points.push(at(a + step, 1.0));
            weights.push(1.0);
        }
        let mut knots = vec![0.0; 3];
        for segment in 1..segments {
            knots.extend([segment as f64 / segments as f64; 2]);
        }
        knots.extend([1.0; 3]);
        nurbs_curve(2, knots, &points, &weights)
    }

    fn spline(&self, entry: &Entry) -> Option<Curve3D> {
        let place = self.mover(entry);
        let (dimension, count) = (entry.count(2)?, entry.count(3)?);
        if dimension != 3 || count == 0 {
            return None;
        }
        let breaks: Option<Vec<f64>> = (0..=count).map(|i| entry.real(4 + i)).collect();
        let breaks = breaks?;
        let base = 4 + count + 1;
        let span = breaks[count] - breaks[0];
        if span <= 1e-12 || breaks.windows(2).any(|pair| pair[1] <= pair[0]) {
            return None;
        }
        let mut points = Vec::new();
        for segment in 0..count {
            let h = breaks[segment + 1] - breaks[segment];
            let coefficients: Option<Vec<f64>> = (0..12).map(|n| entry.real(base + 12 * segment + n)).collect();
            let coefficients = coefficients?;
            let bezier = |axis: usize| {
                let [a, b, c, d] = [0, 1, 2, 3].map(|n| coefficients[4 * axis + n]);
                [a, a + b * h / 3.0, a + 2.0 * b * h / 3.0 + c * h * h / 3.0, a + b * h + c * h * h + d * h * h * h]
            };
            let (x, y, z) = (bezier(0), bezier(1), bezier(2));
            for n in usize::from(segment > 0)..4 {
                points.push(place([x[n], y[n], z[n]]));
            }
        }
        let mut knots = vec![0.0; 4];
        for segment in 1..count {
            knots.extend([(breaks[segment] - breaks[0]) / span; 3]);
        }
        knots.extend([1.0; 4]);
        nurbs_curve(3, knots, &points, &vec![1.0; points.len()])
    }

    fn bspline_curve(&self, entry: &Entry) -> Option<Curve3D> {
        let place = self.mover(entry);
        let (last, degree) = (entry.count(0)?, entry.count(1)?);
        let n = last + 1;
        let knot_count = n + degree + 1;
        let knots: Option<Vec<f64>> = (0..knot_count).map(|i| entry.real(6 + i)).collect();
        let weights: Option<Vec<f64>> = (0..n).map(|i| entry.real(6 + knot_count + i)).collect();
        let points: Option<Vec<[f64; 3]>> = (0..n).map(|i| point(entry, 6 + knot_count + n + 3 * i).map(&place)).collect();
        nurbs_curve(degree, knots?, &points?, &weights?)
    }

    fn polyline(&self, entry: &Entry) -> Option<Curve3D> {
        let place = self.mover(entry);
        let (flag, count) = (entry.int(0)?, entry.count(1)?);
        let points: Option<Vec<[f64; 3]>> = match flag {
            1 => {
                let z = entry.real(2)?;
                (0..count).map(|i| Some(place([entry.real(3 + 2 * i)?, entry.real(4 + 2 * i)?, z]))).collect()
            }
            2 => (0..count).map(|i| point(entry, 2 + 3 * i).map(&place)).collect(),
            3 => (0..count).map(|i| point(entry, 2 + 6 * i).map(&place)).collect(),
            _ => None,
        };
        let points = points?;
        (points.len() >= 2).then(|| Curve3D::Polyline(PolylineCurve(points.into_iter().map(to_point).collect())))
    }

    pub fn surface(&self, de: usize) -> Option<Surface> {
        let entry = self.iges.entry(de)?;
        match entry.kind {
            128 => self.bspline_surface(entry),
            108 => {
                let place = self.mover(entry);
                let normal = unit([entry.real(0)?, entry.real(1)?, entry.real(2)?])?;
                let along = entry.real(3)? / (entry.real(0)?.powi(2) + entry.real(1)?.powi(2) + entry.real(2)?.powi(2)).sqrt();
                let origin = normal.map(|c| c * along);
                plane(place(origin), place(add(origin, normal)), None)
            }
            190 => {
                let origin = self.location(entry.pointer(0))?;
                let normal = self.direction(entry.pointer(1))?;
                let reference = (entry.pointer(2) != 0).then(|| self.direction(entry.pointer(2))).flatten();
                let place = self.mover(entry);
                let moved = place(origin);
                plane(moved, add(moved, normal), reference)
            }
            192 => self.cylinder(entry),
            194 => self.cone(entry),
            196 => self.sphere(entry),
            198 => self.torus(entry),
            118 => self.ruled(entry),
            120 => self.revolution(entry),
            122 => self.tabulated(entry),
            _ => None,
        }
    }

    fn quadric_frame(&self, entry: &Entry, location: usize, axis: usize, reference: usize) -> Option<(Point3, Vector3, Vector3, Vector3)> {
        let place = self.mover(entry);
        let origin = place(self.location(entry.pointer(location))?);
        let axis = if entry.pointer(axis) == 0 { [0.0, 0.0, 1.0] } else { self.direction(entry.pointer(axis))? };
        let axis = unit(sub(place(axis), place([0.0; 3])))?;
        let reference = (entry.pointer(reference) != 0).then(|| self.direction(entry.pointer(reference))).flatten().map(|d| sub(place(d), place([0.0; 3])));
        let helper = if axis[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let x = reference.and_then(|r| unit(cross(cross(axis, r), axis))).or_else(|| unit(cross(axis, helper)))?;
        let y = cross(axis, x);
        let vector = |[x, y, z]: [f64; 3]| Vector3::new(x, y, z);
        Some((to_point(origin), vector(x), vector(y), vector(axis)))
    }

    fn cylinder(&self, entry: &Entry) -> Option<Surface> {
        let (origin, x, _, z) = self.quadric_frame(entry, 0, 1, 3)?;
        let radius = entry.real(2).filter(|radius| *radius > 1e-12)?;
        let start = origin + x * radius;
        let mut surface = Processor::new(RevolutedCurve::by_revolution(Line(start, start + z), origin, z));
        surface.invert();
        Some(Surface::ElementarySurface(Box::new(ElementarySurface::CylindricalSurface(surface))))
    }

    fn cone(&self, entry: &Entry) -> Option<Surface> {
        let (origin, x, y, z) = self.quadric_frame(entry, 0, 1, 4)?;
        let radius = entry.real(2).filter(|radius| *radius >= 0.0)?;
        let angle = entry.real(3)?.to_radians();
        let frame = Matrix4::from_cols(x.extend(0.0), y.extend(0.0), z.extend(0.0), origin.to_homogeneous());
        let start = Point3::new(radius, 0.0, 0.0);
        let mut surface = Processor::new(RevolutedCurve::by_revolution(Line(start, start + Vector3::new(angle.tan(), 0.0, 1.0)), Point3::origin(), Vector3::unit_z()));
        surface.transform_by(frame);
        surface.invert();
        Some(Surface::ElementarySurface(Box::new(ElementarySurface::ConicalSurface(surface))))
    }

    fn sphere(&self, entry: &Entry) -> Option<Surface> {
        let (origin, x, y, z) = self.quadric_frame(entry, 0, 2, 3)?;
        let radius = entry.real(1).filter(|radius| *radius > 1e-12)?;
        let frame = Matrix4::from_cols(x.extend(0.0), y.extend(0.0), z.extend(0.0), origin.to_homogeneous());
        let surface = Processor::new(Sphere(TruckSphere::new(Point3::origin(), radius))).transformed(frame);
        Some(Surface::ElementarySurface(Box::new(ElementarySurface::Sphere(surface))))
    }

    fn torus(&self, entry: &Entry) -> Option<Surface> {
        let (origin, x, y, z) = self.quadric_frame(entry, 0, 1, 4)?;
        let (major, minor) = (entry.real(2).filter(|radius| *radius > 1e-12)?, entry.real(3).filter(|radius| *radius > 1e-12)?);
        let frame = Matrix4::from_cols(x.extend(0.0), y.extend(0.0), z.extend(0.0), origin.to_homogeneous());
        let surface = Processor::new(Torus::new(Point3::origin(), major, minor)).transformed(frame);
        Some(Surface::ElementarySurface(Box::new(ElementarySurface::ToroidalSurface(surface))))
    }

    fn single_curve(&self, de: usize) -> Option<Curve3D> {
        let mut curves = self.curve(de)?;
        (curves.len() == 1).then(|| curves.remove(0))
    }

    fn revolution(&self, entry: &Entry) -> Option<Surface> {
        let axis = self.single_curve(entry.pointer(0))?;
        let (origin, axis) = (axis.front(), axis.back() - axis.front());
        if axis.magnitude() < 1e-12 {
            return None;
        }
        let generatrix = self.single_curve(entry.pointer(1))?;
        let surface = Processor::new(RevolutedCurve::by_revolution(generatrix, origin, axis.normalize()));
        Some(Surface::SweptCurve(Box::new(SweptCurve::RevolutedCurve(surface))))
    }

    fn tabulated(&self, entry: &Entry) -> Option<Surface> {
        let directrix = self.single_curve(entry.pointer(0))?;
        let end = to_point(point(entry, 1)?);
        let generatrix = end - directrix.front();
        if generatrix.magnitude() < 1e-12 {
            return None;
        }
        Some(Surface::SweptCurve(Box::new(SweptCurve::ExtrudedCurve(ExtrudedCurve::by_extrusion(directrix, generatrix)))))
    }

    fn ruled(&self, entry: &Entry) -> Option<Surface> {
        let first = homogeneous(&self.single_curve(entry.pointer(0))?)?;
        let mut second = homogeneous(&self.single_curve(entry.pointer(1))?)?;
        if entry.count(2)? == 1 {
            second.invert();
        }
        Some(Surface::NurbsSurface(Box::new(NurbsSurface::new(BSplineSurface::homotopy(first, second)))))
    }

    fn bspline_surface(&self, entry: &Entry) -> Option<Surface> {
        let place = self.mover(entry);
        let (last_u, last_v, degree_u, degree_v) = (entry.count(0)?, entry.count(1)?, entry.count(2)?, entry.count(3)?);
        let (nu, nv) = (last_u + 1, last_v + 1);
        let (knots_u, knots_v) = (last_u + degree_u + 2, last_v + degree_v + 2);
        let start = 9;
        let u: Option<Vec<f64>> = (0..knots_u).map(|i| entry.real(start + i)).collect();
        let v: Option<Vec<f64>> = (0..knots_v).map(|i| entry.real(start + knots_u + i)).collect();
        let weights = start + knots_u + knots_v;
        let points = weights + nu * nv;
        let mut grid = vec![Vec::with_capacity(nv); nu];
        for j in 0..nv {
            for (i, column) in grid.iter_mut().enumerate() {
                let w = entry.real(weights + j * nu + i)?;
                let [x, y, z] = place(point(entry, points + 3 * (j * nu + i))?);
                column.push(Vector4::new(x * w, y * w, z * w, w));
            }
        }
        let surface = BSplineSurface::try_new((KnotVec::try_from(u?).ok()?, KnotVec::try_from(v?).ok()?), grid).ok()?;
        Some(Surface::NurbsSurface(Box::new(NurbsSurface::new(surface))))
    }

    pub fn natural_boundary(surface: &Surface) -> Option<Vec<Curve3D>> {
        let Surface::NurbsSurface(surface) = surface else { return None };
        let mut clamped = Surface::NurbsSurface(surface.clone());
        super::super::step::clamp_surface(&mut clamped);
        let Surface::NurbsSurface(clamped) = clamped else { return None };
        Some(clamped.non_rationalized().splitted_boundary().into_iter().map(|curve| Curve3D::NurbsCurve(NurbsCurve::new(curve))).collect())
    }
}

fn homogeneous(curve: &Curve3D) -> Option<BSplineCurve<Vector4>> {
    let mut curve = match curve {
        Curve3D::Line(line) => BSplineCurve::new(KnotVec::bezier_knot(1), vec![Vector4::new(line.0.x, line.0.y, line.0.z, 1.0), Vector4::new(line.1.x, line.1.y, line.1.z, 1.0)]),
        Curve3D::NurbsCurve(curve) => curve.non_rationalized().clone(),
        _ => return None,
    };
    curve.knot_normalize();
    Some(curve)
}

fn nurbs_curve(degree: usize, knots: Vec<f64>, points: &[[f64; 3]], weights: &[f64]) -> Option<Curve3D> {
    if points.len() != weights.len() || knots.len() != points.len() + degree + 1 {
        return None;
    }
    let control: Vec<Vector4> = points.iter().zip(weights).map(|(&[x, y, z], &w)| Vector4::new(x * w, y * w, z * w, w)).collect();
    let curve = BSplineCurve::try_new(KnotVec::try_from(knots).ok()?, control).ok()?;
    Some(Curve3D::NurbsCurve(NurbsCurve::new(curve)))
}

fn plane(origin: [f64; 3], tip: [f64; 3], reference: Option<[f64; 3]>) -> Option<Surface> {
    let normal = unit(sub(tip, origin))?;
    let helper = if normal[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let u = reference.and_then(|r| unit(cross(cross(normal, r), normal))).or_else(|| unit(cross(normal, helper)))?;
    let v = cross(normal, u);
    let at = |d: [f64; 3]| to_point(add(origin, d));
    Some(Surface::ElementarySurface(Box::new(ElementarySurface::Plane(Plane::new(to_point(origin), at(u), at(v))))))
}

pub(super) fn lift(curve: &Curve3D, surface: &Surface) -> Curve3D {
    let (low, high) = curve.range_tuple();
    let points = (0..=SAMPLES_PER_CURVE)
        .map(|n| {
            let flat = curve.subs(low + (high - low) * n as f64 / SAMPLES_PER_CURVE as f64);
            surface.subs(flat.x, flat.y)
        })
        .collect();
    Curve3D::Polyline(PolylineCurve(points))
}
