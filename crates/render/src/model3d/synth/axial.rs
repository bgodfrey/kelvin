use super::bands;
use super::chips::distance;
use super::local::{Local, LocalPad};
use super::marking::{print, shown};
use super::mesh::{add, at_height, scale, Builder, Frame, V2f, V3};
use super::names::Name;
use super::palette::{self, Finish};

const BARREL_SEGMENTS: u32 = 28;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Axial {
    Resistor,
    Capacitor,
    Electrolytic,
    GlassDiode,
    PlasticDiode,
    Inductor,
}

pub fn lead_radius(pad: &LocalPad) -> f32 {
    let drill = pad.drill_diameter();
    if drill > 0.0 { (drill * 0.36).clamp(0.22, 0.65) } else { 0.28 }
}

pub fn leg(builder: &mut Builder, local: &Local, from: V3, [at_x, at_y]: V2f, radius: f32) {
    builder.tube(palette::TIN, &[from, [at_x, at_y, local.legs_reach()]], radius, 10);
}

fn bent_lead(builder: &mut Builder, local: &Local, start: V3, [direction_x, direction_y]: V2f, [at_x, at_y]: V2f, radius: f32) {
    let bend = (radius * 2.6).max(0.6);
    let height = start[2];
    let corner = [at_x - direction_x * bend, at_y - direction_y * bend, height];
    let mut path = vec![start, corner];
    for step in 1..=4 {
        let angle = std::f32::consts::FRAC_PI_2 * step as f32 / 4.0;
        path.push([corner[0] + direction_x * bend * angle.sin(), corner[1] + direction_y * bend * angle.sin(), height - bend * (1.0 - angle.cos())]);
    }
    path.push([at_x, at_y, local.legs_reach()]);
    builder.tube(palette::TIN, &path, radius, 10);
}

fn along_frame(centre: V3, axis: V3) -> Frame {
    let up: V3 = if axis[2].abs() > 0.5 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
    Frame { origin: centre, x: up, y: super::mesh::cross(axis, up), z: axis }
}

fn barrel(builder: &mut Builder, finish: Finish, frame: &Frame, radius: f32, from: f32, to: f32) {
    let round = (radius * 0.18).min((to - from) * 0.2);
    builder.revolve(finish, frame, &[[radius - round, from], [radius, from + round], [radius, to - round], [radius - round, to]], BARREL_SEGMENTS);
}

fn resistor_radius(radius: f32, length: f32, at: f32) -> f32 {
    let from_end = length / 2.0 - at.abs();
    if from_end < length * 0.22 { radius } else if from_end < length * 0.28 { radius * (0.86 + 0.14 * (length * 0.28 - from_end) / (length * 0.06)) } else { radius * 0.86 }
}

fn part(builder: &mut Builder, local: &Local, kind: Axial, frame: &Frame, length: f32, diameter: f32) {
    let radius = diameter / 2.0;
    let half = length / 2.0;
    match kind {
        Axial::Resistor => {
            let code = bands::resistor(&local.value);
            let body = if code.as_ref().is_some_and(|code| code.precision) { palette::CARBON_BODY_BLUE } else { palette::CARBON_BODY };
            let mut profile = vec![[radius * 0.55, -half], [radius * 0.92, -half + 0.09], [radius, -half + 0.28], [radius, -half + length * 0.22]];
            profile.extend([[radius * 0.86, -half + length * 0.28], [radius * 0.86, half - length * 0.28], [radius, half - length * 0.22], [radius, half - 0.28], [radius * 0.92, half - 0.09], [radius * 0.55, half]]);
            builder.revolve(body, frame, &profile, BARREL_SEGMENTS);
            if let Some(code) = code {
                let count = code.bands.len();
                let positions: Vec<f32> = match count {
                    1 => vec![0.0],
                    4 => vec![-0.3, -0.16, -0.02, 0.3],
                    _ => vec![-0.32, -0.19, -0.07, 0.05, 0.31],
                };
                let width = length * if count == 5 { 0.062 } else { 0.075 };
                for (band, position) in code.bands.into_iter().zip(positions) {
                    let centre = position * length;
                    let steps = 3;
                    let mut ring: Vec<[f32; 2]> = (0..=steps).map(|i| centre - width / 2.0 + width * i as f32 / steps as f32).map(|at| [resistor_radius(radius, length, at) + 0.016, at]).collect();
                    ring.insert(0, [resistor_radius(radius, length, centre - width / 2.0) - 0.05, centre - width / 2.0]);
                    ring.push([resistor_radius(radius, length, centre + width / 2.0) - 0.05, centre + width / 2.0]);
                    builder.revolve(band, frame, &ring, BARREL_SEGMENTS);
                }
            }
        }
        Axial::GlassDiode => {
            barrel(builder, palette::GLASS_DIODE, frame, radius, -half, half);
            barrel(builder, palette::DIODE_BLACK, frame, radius * 0.42, -half * 0.28, half * 0.28);
            barrel(builder, palette::COPPER, frame, radius * 0.26, -half + 0.02, -half * 0.28);
            barrel(builder, palette::COPPER, frame, radius * 0.26, half * 0.28, half - 0.02);
            barrel(builder, palette::BAND_BLACK, frame, radius + 0.014, -half + length * 0.16, -half + length * 0.3);
        }
        Axial::PlasticDiode => {
            barrel(builder, palette::DIODE_BLACK, frame, radius, -half, half);
            barrel(builder, palette::SLEEVE_STRIPE, frame, radius + 0.014, -half + length * 0.14, -half + length * 0.26);
        }
        Axial::Capacitor => {
            barrel(builder, palette::FILM_YELLOW, frame, radius, -half, half);
        }
        Axial::Inductor => {
            barrel(builder, palette::PLASTIC_GREEN, frame, radius, -half, half);
            for (index, band) in [palette::BAND_BROWN, palette::BAND_BLACK, palette::BAND_RED, palette::BAND_SILVER].into_iter().enumerate() {
                let at = -half + length * (0.2 + 0.18 * index as f32);
                barrel(builder, band, frame, radius + 0.016, at, at + length * 0.08);
            }
        }
        Axial::Electrolytic => {
            let groove = -half + length * 0.14;
            let profile = [
                [radius - 0.25, -half],
                [radius, -half + 0.3],
                [radius, groove - 0.45],
                [radius - 0.28, groove],
                [radius, groove + 0.45],
                [radius, half - 0.3],
                [radius - 0.25, half],
            ];
            builder.revolve(palette::SLEEVE_BLUE, frame, &profile, BARREL_SEGMENTS);
            barrel(builder, palette::ALUMINIUM, frame, radius - 0.45, -half - 0.02, -half + 0.05);
            barrel(builder, palette::RUBBER, frame, radius - 0.45, half - 0.05, half + 0.02);
            barrel(builder, palette::SLEEVE_STRIPE, frame, radius + 0.014, half - length * 0.22, half - length * 0.1);
        }
    }
}

pub fn axial(builder: &mut Builder, local: &Local, name: &Name<'_>, kind: Axial) -> Option<()> {
    let first = local.pin_one()?;
    let second = local.electrical().filter(|pad| pad.through_hole).max_by(|a, b| distance(a.at, first.at).total_cmp(&distance(b.at, first.at)))?;
    let span = distance(first.at, second.at);
    if span < 0.5 || !first.through_hole {
        return None;
    }
    if name.labelled("D").is_none() {
        builder.estimate();
    }
    let default_diameter = match kind {
        Axial::GlassDiode => 2.0,
        Axial::PlasticDiode => 2.7,
        Axial::Resistor | Axial::Inductor => 2.5,
        _ => 6.0,
    };
    let diameter = name.labelled("D").or_else(|| local.fab.map(|fab| fab.width().min(fab.height()))).unwrap_or(default_diameter).clamp(0.8, 30.0);
    let length = name.labelled("L").unwrap_or_else(|| match kind {
        Axial::GlassDiode => 4.0,
        Axial::PlasticDiode => 5.0,
        _ => (diameter * 2.5).min(span * 0.7),
    });
    let radius = lead_radius(first).min(diameter * 0.2);
    let direction = [(second.at[0] - first.at[0]) / span, (second.at[1] - first.at[1]) / span];
    let vertical = name.has("vertical") || span < length + 1.0;
    if vertical {
        let bottom = 0.9;
        let centre = at_height(first.at, bottom + length / 2.0);
        let frame = along_frame(centre, [0.0, 0.0, 1.0]);
        part(builder, local, kind, &frame, length, diameter);
        leg(builder, local, at_height(first.at, bottom + 0.2), first.at, radius);
        let top = bottom + length;
        let rise = (radius * 3.0).max(0.9);
        let mut path = vec![at_height(first.at, top - 0.2)];
        for step in 0..=8 {
            let angle = std::f32::consts::PI * step as f32 / 8.0;
            let half = span / 2.0;
            path.push([
                first.at[0] + direction[0] * half * (1.0 - angle.cos()),
                first.at[1] + direction[1] * half * (1.0 - angle.cos()),
                top + rise * angle.sin().max(0.0).sqrt(),
            ]);
        }
        path.push(at_height(second.at, local.legs_reach()));
        builder.tube(palette::TIN, &path, radius, 10);
        return Some(());
    }
    let height = diameter / 2.0 + 0.12;
    let middle = [(first.at[0] + second.at[0]) / 2.0, (first.at[1] + second.at[1]) / 2.0, height];
    let axis = at_height(direction, 0.0);
    let frame = along_frame(middle, axis);
    part(builder, local, kind, &frame, length, diameter);
    let lead_start = |sign: f32| add(middle, scale(axis, sign * (length / 2.0 - 0.15)));
    bent_lead(builder, local, lead_start(-1.0), [-direction[0], -direction[1]], first.at, radius);
    bent_lead(builder, local, lead_start(1.0), direction, second.at, radius);
    if matches!(kind, Axial::Capacitor | Axial::Electrolytic) && diameter > 4.0 {
        let text = shown(&local.value);
        let angle = direction[1].atan2(direction[0]);
        let flat = Frame::rotated([middle[0], middle[1], 0.0], angle);
        let ink = if matches!(kind, Axial::Electrolytic) { palette::SLEEVE_STRIPE } else { palette::BAND_BLACK };
        print(builder, ink, &flat, [0.0, 0.0, height + diameter / 2.0 + 0.02], &text, diameter * 0.2, [length * 0.55, diameter * 0.32]);
    }
    Some(())
}
