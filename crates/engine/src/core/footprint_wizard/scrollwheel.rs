// Port of KiCad 10.0.8 pcbnew/python/plugins/scrollwheel_wizard.py.

use std::f64::consts::PI;

use crate::geom::V2;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::kiid::Kiid;
use crate::pcb::layer::{F_CU, Lset};
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::{PadShape, Primitive};
use crate::pcb::shape::{FillType, LineStyle, Shape, ShapeType, Stroke};
use crate::pcb::trigo::EdaAngle;

use super::pads::new_pad;
use super::{Draw, Num, Param, Params, TEXT_SIZE, Units, WizardDef, set_attributes, to_mm};

pub(super) const SCROLLWHEEL: WizardDef = WizardDef {
    name: "ScrollWheel",
    description: "Capacitive ScrollWheel wizard",
    reference_prefix: super::REFERENCE_PREFIX,
    parameters,
    check,
    value,
    build,
};

#[derive(Clone, Copy, Debug)]
struct Complex {
    re: f64,
    im: f64,
}

fn complex(re: f64, im: f64) -> Complex {
    Complex { re, im }
}

impl Complex {
    fn sub(self, other: Complex) -> Complex {
        complex(self.re - other.re, self.im - other.im)
    }

    fn add(self, other: Complex) -> Complex {
        complex(self.re + other.re, self.im + other.im)
    }

    fn times_real(self, factor: f64) -> Complex {
        complex(factor * self.re - 0.0 * self.im, factor * self.im + 0.0 * self.re)
    }

    fn over_real(self, divisor: f64) -> Complex {
        complex(self.re / divisor, self.im / divisor)
    }

    fn abs(self) -> f64 {
        self.re.hypot(self.im)
    }

    fn phase(self) -> f64 {
        self.im.atan2(self.re)
    }

    fn conjugate(self) -> Complex {
        complex(self.re, -self.im)
    }

    fn as_imaginary_part_of(self, real: f64) -> Complex {
        complex(real - self.im, self.re)
    }
}

fn sqrt_of(value: f64) -> Complex {
    if value >= 0.0 { complex(value.sqrt(), 0.0) } else { complex(0.0, (-value).sqrt()) }
}

fn polar(z: Complex) -> (f64, f64) {
    (z.abs(), z.phase())
}

fn rect(r: f64, phi: f64) -> Complex {
    if phi == 0.0 { complex(r, r * phi) } else { complex(r * phi.cos(), r * phi.sin()) }
}

fn python_mod(value: f64, divisor: f64) -> f64 {
    let rest = value % divisor;
    if rest != 0.0 && (divisor < 0.0) != (rest < 0.0) { rest + divisor } else { rest }
}

fn parameters() -> Vec<Param> {
    vec![
        Param::new("Pads", "steps", Units::Integer, "3").min(Num::Int(2)),
        Param::new("Pads", "bands", Units::Integer, "4").min(Num::Int(2)),
        Param::new("Pads", "outer_diameter", Units::Mm, "40"),
        Param::new("Pads", "inner_diameter", Units::Mm, "12"),
        Param::new("Pads", "deadzone", Units::Mm, "4"),
        Param::new("Pads", "corner_radius", Units::Mm, "1"),
        Param::new("Pads", "clearance", Units::Mm, "0.5").min(Num::Float(0.5)).max(Num::Float(1.5)),
        Param::new("Pads", "edge_silkscreen", Units::Bool, "True"),
        Param::new("Pads", "full_silkscreen", Units::Bool, "True"),
    ]
}

fn value(params: &Params) -> String {
    let g = |value: f64| crate::pcb::units::format_g(value, 6);
    format!("ScrollWheel-{}x{}mm", g(to_mm(params.num("Pads", "outer_diameter"))), g(to_mm(params.num("Pads", "inner_diameter"))))
}

fn check(params: &mut Params) {
    let od = to_mm(params.num("Pads", "outer_diameter"));
    let id = to_mm(params.num("Pads", "inner_diameter"));
    let max_height = 20.0 * 2.0;
    let min_height = 8.0 * 2.0;
    params.check_param("Pads", "outer_diameter", None, Some(Num::Float(id + max_height)), None, Some("Electrode height must be less than 20mm"));
    params.check_param("Pads", "outer_diameter", Some(Num::Float(id + min_height)), None, None, Some("Electrode height must be at least 8mm"));
    params.check_param("Pads", "inner_diameter", Some(Num::Float(od - max_height)), None, None, Some("Electrode height must be less than 20mm"));
    params.check_param("Pads", "inner_diameter", None, Some(Num::Float(od - min_height)), None, Some("Electrode height must be at least 8mm"));
}

type Result<T> = std::result::Result<T, String>;

fn smd_circle(draw: &mut Draw, radius: f64, pos: (f64, f64)) {
    draw.arc(pos.0, pos.1, pos.0, pos.1 + radius, 360.0);
}

fn smd_arc(draw: &mut Draw, start: Complex, end: Complex, pos: (f64, f64)) {
    let pos = complex(pos.0, pos.1);
    let start_angle_deg = start.sub(pos).phase().to_degrees();
    let end_angle_deg = end.sub(pos).phase().to_degrees();
    let arc_angle_deg = python_mod(end_angle_deg - start_angle_deg, 360.0);
    draw.arc(pos.re, pos.im, start.re, start.im, arc_angle_deg);
}

fn arc_points(start: Complex, end: Complex, pos: (f64, f64), cw: bool) -> ShapeLineChain {
    let pos = complex(pos.0, pos.1);
    let (start, end) = if cw { (start, end) } else { (end, start) };
    let start_angle_rad = start.sub(pos).phase();
    let end_angle_rad = end.sub(pos).phase();
    let arc_angle_rad = python_mod(end_angle_rad - start_angle_rad, 2.0 * PI);
    let num_points = 20;
    let radius = start.sub(pos).abs();
    let mut shape = ShapeLineChain::new();
    for i in 0..(num_points - 1) {
        let angle = if cw {
            start_angle_rad + f64::from(i + 1) * arc_angle_rad / f64::from(num_points - 1)
        } else {
            start_angle_rad + f64::from(num_points - (i + 1)) * arc_angle_rad / f64::from(num_points - 1)
        };
        let x = pos.re + radius * angle.cos();
        let y = pos.im + radius * angle.sin();
        shape.append(V2::new(x as i32, y as i32), false);
    }
    shape
}

fn find_arc_center(p1: Complex, p2: Complex, radius: f64, cw: bool) -> Result<(f64, f64)> {
    let (x1, y1) = (p1.re, p1.im);
    let (x2, y2) = (p2.re, p2.im);
    let (mx, my) = ((x1 + x2) / 2.0, (y1 + y2) / 2.0);
    let d = ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt();
    if d > 2.0 * radius {
        return Err(format!("ValueError: Radius {radius} is too small to pass through both points {d}."));
    }
    let under_root = radius.powi(2) - (d / 2.0).powi(2);
    if under_root < 0.0 || d == 0.0 {
        return Err("ValueError: math domain error".to_string());
    }
    let h = under_root.sqrt();
    let (dx, dy) = ((y2 - y1) / d, -(x2 - x1) / d);
    Ok(if cw { (mx - h * dx, my - h * dy) } else { (mx + h * dx, my + h * dy) })
}

fn find_avg_centre(p1: Complex, p2: Complex) -> (f64, f64) {
    let ((r1, phi1), (r2, phi2)) = (polar(p1), polar(p2));
    let centre = rect((r1 + r2) / 2.0, (phi1 + phi2) / 2.0);
    (centre.re, centre.im)
}

fn find_avg_radius(p1: Complex, p2: Complex, cw: bool) -> Result<(f64, f64)> {
    let avg_r = (polar(p1).0 + polar(p2).0) / 2.0;
    find_arc_center(p1, p2, avg_r, cw)
}

struct Layout {
    angle_step: f64,
    corner_x: f64,
    y_min: Complex,
    y_range: Complex,
    corner_radius: f64,
    steps: i64,
    bands: i64,
}

impl Layout {
    fn new(params: &Params) -> Layout {
        let outer_radius = params.num("Pads", "outer_diameter") / 2.0;
        let inner_radius = params.num("Pads", "inner_diameter") / 2.0;
        let deadzone = params.num("Pads", "deadzone");
        let corner_radius = params.num("Pads", "corner_radius");
        let steps = params.num("Pads", "steps") as i64;
        let bands = params.num("Pads", "bands") as i64;
        let inner_corner_r = inner_radius + corner_radius;
        let corner_x = deadzone / 2.0 + corner_radius;
        let y_min = sqrt_of(inner_corner_r.powi(2) - corner_x.powi(2));
        let outer_corner_r = outer_radius - corner_radius;
        let y_max = sqrt_of(outer_corner_r.powi(2) - corner_x.powi(2));
        Layout { angle_step: 2.0 * PI / steps as f64, corner_x, y_min, y_range: y_max.sub(y_min), corner_radius, steps, bands }
    }

    fn along(&self, i: i64) -> Complex {
        self.y_min.add(self.y_range.times_real(i as f64).over_real((self.bands - 1) as f64))
    }

    fn right_corner(&self, step: i64, i: i64) -> [Complex; 3] {
        let angle = step as f64 * self.angle_step;
        let corner_y = self.along(i);
        let (corner_r, corner_phi) = polar(corner_y.as_imaginary_part_of(self.corner_x));
        let corner = rect(corner_r, corner_phi + angle);
        let p1 = rect(corner_r + self.corner_radius, corner_phi + angle).conjugate();
        let p2 = rect(corner_r - self.corner_radius, corner_phi + angle).conjugate();
        [p1, p2, complex(corner.re, -corner.im)]
    }

    fn left_corner(&self, step: i64, i: i64) -> [Complex; 3] {
        let angle = step as f64 * self.angle_step;
        let band_min = self.along(i);
        let band_max = self.along(i + 1);
        let corner_y = band_min.add(band_max.sub(band_min).over_real(2.0));
        let (corner_r, corner_phi) = polar(corner_y.as_imaginary_part_of(-1.0 * self.corner_x));
        let corner = rect(corner_r, corner_phi + angle);
        let inside = rect(corner_r - self.corner_radius, corner_phi + angle).conjugate();
        let outside = rect(corner_r + self.corner_radius, corner_phi + angle).conjugate();
        [inside, outside, complex(corner.re, -corner.im)]
    }
}

fn create_pads(draw: &mut Draw, params: &Params) -> Result<()> {
    let outer_diameter = params.num("Pads", "outer_diameter");
    let inner_diameter = params.num("Pads", "inner_diameter");
    let deadzone = params.num("Pads", "deadzone");
    let clearance = params.num("Pads", "clearance");
    let outer_radius = outer_diameter / 2.0;
    let inner_radius = inner_diameter / 2.0;
    let layout = Layout::new(params);
    let (steps, bands) = (layout.steps, layout.bands);

    let mut points_right: Vec<Vec<[Complex; 3]>> = Vec::new();
    let mut points_left: Vec<Vec<[Complex; 3]>> = Vec::new();
    for step in 0..steps {
        points_right.push((0..bands).map(|i| layout.right_corner(step, i)).collect());
        points_left.push((0..bands - 1).map(|i| layout.left_corner(step, i)).collect());
    }
    let (steps_at, bands_at) = (|step: i64| step as usize, |band: i64| band as usize);
    let right = |step: i64, band: i64, at: usize| points_right[steps_at(step)][bands_at(band)][at];
    let left = |step: i64, band: i64, at: usize| points_left[steps_at(step)][bands_at(band)][at];

    let mut ordered_pairs: Vec<(Complex, Complex, u8, bool)> = Vec::new();
    ordered_pairs.push((right(1, 0, 1), right(0, 0, 1), 0, true));
    for i in 0..bands - 1 {
        ordered_pairs.push((right(0, i, 1), right(0, i, 0), 1, true));
        ordered_pairs.push((right(0, i, 0), left(steps - 1, i, 0), 2, true));
        ordered_pairs.push((left(steps - 1, i, 0), left(steps - 1, i, 1), 1, false));
        ordered_pairs.push((left(steps - 1, i, 1), right(0, i + 1, 1), 2, false));
    }
    ordered_pairs.push((right(0, bands - 1, 1), right(0, bands - 1, 0), 1, true));
    ordered_pairs.push((right(0, bands - 1, 0), right(1, bands - 1, 0), 0, false));
    for i in 0..bands - 1 {
        let a = bands - (i + 1);
        ordered_pairs.push((right(1, a, 0), right(1, a, 1), 1, false));
        ordered_pairs.push((right(1, a, 1), left(0, a - 1, 1), 2, true));
        ordered_pairs.push((left(0, a - 1, 1), left(0, a - 1, 0), 1, true));
        ordered_pairs.push((left(0, a - 1, 0), right(1, a - 1, 0), 2, false));
        ordered_pairs.push((right(1, a - 1, 0), right(1, a - 1, 1), 1, false));
    }

    let mut shape = ShapeLineChain::new();
    for &(from, to, kind, cw) in &ordered_pairs {
        let centre = match kind {
            0 => (0.0, 0.0),
            1 => find_avg_centre(from, to),
            2 => find_avg_radius(from, to, cw)?,
            _ => (from.re, from.im),
        };
        shape.append_chain(&arc_points(from, to, centre, cw));
    }

    let offset = ((outer_radius - inner_radius) / 2.0 + inner_radius).trunc() as i32;
    let mut pad = new_pad();
    pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Custom;
    pad.set_attribute(PadAttrib::Smd);
    let size = (deadzone / 2.0).floor() as i32;
    pad.padstack.set_size(V2::new(size, size), F_CU);
    pad.pos = V2::new(0, -offset);
    pad.padstack.layer_set = Lset::of(&[F_CU]);
    let mut poly = ShapePolySet::new();
    poly.add_outline(&shape);
    poly.deflate((clearance / 2.0) as i32, CornerStrategy::RoundAllCorners, (clearance / 10.0) as i32);
    poly.move_by(V2::new(0, offset));
    add_primitive_poly(&mut pad, &poly);

    for i in 0..steps {
        let angle_step = i as f64 * 2.0 * PI / steps as f64;
        let pos = rect(f64::from(offset), angle_step + (PI / 2.0));
        let mut step_pad = pad.clone();
        step_pad.uuid = Kiid::random();
        step_pad.number = (i + 1).to_string();
        step_pad.set_orientation(EdaAngle::from_radians(angle_step));
        step_pad.pos = V2::new(pos.re as i32, (-pos.im) as i32);
        draw.footprint.pads.push(step_pad);
    }
    Ok(())
}

fn add_primitive_poly(pad: &mut Pad, poly: &ShapePolySet) {
    let mut poly_no_hole = poly.clone();
    if poly_no_hole.has_holes() {
        poly_no_hole.fracture(true);
    }
    for ii in 0..poly_no_hole.outline_count() {
        let mut item = Shape::new(ShapeType::Poly);
        item.base.fill = FillType::FilledShape;
        let outline = poly_no_hole.coutline(ii);
        let mut chain = crate::pcb::polyline::LineChain::default();
        for i in 0..outline.point_count() {
            chain.append(outline.cpoint(i));
        }
        chain.set_closed(true);
        item.base.poly = vec![vec![chain]];
        item.base.stroke = Stroke::new(0, LineStyle::Solid);
        pad.padstack.copper_layer_mut(F_CU).custom_shapes.push(Primitive { shape: item, proxy: false });
    }
}

fn draw_silkscreen_arcs(draw: &mut Draw, params: &Params) -> Result<()> {
    let layout = Layout::new(params);
    let (steps, bands) = (layout.steps, layout.bands);

    let mut outer_spikes: Vec<Vec<[Complex; 2]>> = Vec::new();
    let mut inner_spikes: Vec<Vec<[Complex; 2]>> = Vec::new();
    for step in 0..steps {
        outer_spikes.push(Vec::new());
        inner_spikes.push(Vec::new());
        for i in 0..bands {
            let [outer_r, inner_r, right] = layout.right_corner(step, i);
            smd_arc(draw, inner_r, outer_r, (right.re, right.im));
            let [outer_l, inner_l, left] = layout.left_corner(step, i);
            outer_spikes[step as usize].push([outer_r, outer_l]);
            inner_spikes[step as usize].push([inner_r, inner_l]);
            if i + 1 < bands {
                smd_arc(draw, inner_l, outer_l, (left.re, left.im));
            }
        }
    }

    let before = |step: i64| (step - 1).rem_euclid(steps) as usize;
    for step in 0..steps {
        let at = step as usize;
        let id1 = inner_spikes[at][0][0];
        let id2 = inner_spikes[((step + 1) % steps) as usize][0][0];
        for i in 0..bands - 1 {
            let i = i as usize;
            smd_arc(draw, id1, id2, (0.0, 0.0));
            let (spike_corner_r, spike_corner_l) = (outer_spikes[at][i][0], outer_spikes[before(step)][i][1]);
            let radius = (spike_corner_r.abs() + spike_corner_l.abs()) / 2.0;
            let spike_centre = find_arc_center(spike_corner_r, spike_corner_l, radius, true)?;
            smd_arc(draw, spike_corner_r, spike_corner_l, spike_centre);
            let (spike_corner_r, spike_corner_l) = (inner_spikes[at][i + 1][0], inner_spikes[before(step)][i][1]);
            let radius = (spike_corner_r.abs() + spike_corner_l.abs()) / 2.0;
            let spike_centre = find_arc_center(spike_corner_r, spike_corner_l, radius, true)?;
            smd_arc(draw, spike_corner_r, spike_corner_l, spike_centre);
        }
        let od2 = outer_spikes[at][(bands - 1) as usize][0];
        let od1 = outer_spikes[((step + 1) % steps) as usize][(bands - 1) as usize][0];
        smd_arc(draw, od1, od2, (0.0, 0.0));
    }
    Ok(())
}

fn run(params: &Params, draw: &mut Draw) -> Result<()> {
    let outer_diameter = params.num("Pads", "outer_diameter");
    let inner_diameter = params.num("Pads", "inner_diameter");
    let text_size = TEXT_SIZE;
    let width_text = draw.line_thickness();
    let mut ypos = outer_diameter / 2.0 + text_size / 2.0 + width_text;
    draw.value(0.0, -ypos, text_size, 0.0);
    ypos += text_size + width_text * 2.0;
    draw.reference(0.0, -ypos, text_size, 0.0);
    set_attributes(draw, true);
    let (edge, full) = (params.truth("Pads", "edge_silkscreen"), params.truth("Pads", "full_silkscreen"));
    if edge && !full {
        smd_circle(draw, outer_diameter / 2.0, (0.0, 0.0));
        smd_circle(draw, inner_diameter / 2.0, (0.0, 0.0));
    }
    if full {
        draw_silkscreen_arcs(draw, params)?;
    }
    create_pads(draw, params)
}

fn build(params: &Params, draw: &mut Draw) {
    if let Err(error) = run(params, draw) {
        draw.error = Some(error);
    }
}
