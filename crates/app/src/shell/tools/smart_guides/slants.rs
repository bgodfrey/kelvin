use kelvin_app::canvas::guides::{Ray, Slant, Slanted};
use kelvin_engine::geom::V2;
use rune::{El, LineCap, Shape};

use super::{CASING, LINE, TICK, length_pill, tidy};
use crate::shell::State;
use crate::shell::model::{field_angle, length_text};
use crate::shell::tools::draw_marks::{dashed, value_pill};
use crate::shell::tools::screen;


const MARGIN: f32 = 48.0;
const PIN_FAINT: f32 = 0.5;
const BADGE: f32 = 5.0;
const PIN: f32 = 4.5;
const NAME_AT: [f32; 2] = [8.0, -22.0];
const AT_MIDDLE: i64 = 10;
const ROUND: f64 = 10_000.0;

fn apart(a: V2, b: V2) -> f64 {
    (f64::from(b.x) - f64::from(a.x)).hypot(f64::from(b.y) - f64::from(a.y))
}

fn degrees(ray: &Ray) -> f64 {
    (-(ray.along[1] as f64)).atan2(ray.along[0] as f64).to_degrees().rem_euclid(180.0)
}

fn said(s: &State, nm: f64) -> String {
    tidy(&length_text((nm / ROUND).round() as i64 * ROUND as i64, s.doc.cursor.units))
}

fn words(s: &State, slanted: &Slanted) -> Vec<String> {
    let first = slanted.pins[0];
    if let ([Some(a), Some(_)], Some(middle)) = (slanted.pins, slanted.middle)
        && i64::from((slanted.at.x - middle.x).abs().max((slanted.at.y - middle.y).abs())) <= AT_MIDDLE
    {
        return vec![format!("Midpoint \u{b7} {} to each", said(s, apart(slanted.at, a)))];
    }
    slanted
        .rays
        .iter()
        .flatten()
        .take(2)
        .map(|ray| match ray.kind {
            Slant::Diagonal => format!("45\u{b0} \u{b7} {}", said(s, apart(slanted.at, ray.through))),
            Slant::Bisector => format!("Equidistant \u{b7} {}", said(s, apart(slanted.at, first.unwrap_or(ray.through)))),
            Slant::Axis => format!("A\u{2013}B \u{b7} {}\u{b0}", field_angle((degrees(ray) * 10.0).round() / 10.0)),
        })
        .collect()
}

pub(super) fn paint(s: &State, slanted: &Slanted, shape: Shape) -> (Shape, Vec<El>) {
    if *slanted == Slanted::default() {
        return (shape, Vec::new());
    }
    let color = s.theme.c.guide;
    let casing = s.theme.c.ground;
    let [lo, hi] = slanted.placed.map(|corner| screen(s, corner));
    let [centre_x, centre_y] = screen(s, slanted.at);
    let reach = (hi[0] - lo[0]).hypot(hi[1] - lo[1]) / 2.0 + MARGIN;
    let mut runs: Vec<[[f32; 2]; 2]> = Vec::new();
    let mut ends: Vec<([f32; 2], [f32; 2])> = Vec::new();
    for ray in slanted.rays.iter().flatten() {
        let from = screen(s, ray.through);
        let (dx, dy) = (centre_x - from[0], centre_y - from[1]);
        let away = dx.hypot(dy);
        if away < 0.5 {
            continue;
        }
        let [unit_x, unit_y] = [dx / away, dy / away];
        let back = away.min(reach);
        runs.push([[centre_x - unit_x * back, centre_y - unit_y * back], [centre_x + unit_x * reach, centre_y + unit_y * reach]]);
        if away <= reach {
            ends.push((from, [-unit_y, unit_x]));
        }
    }
    let mut shape = runs.iter().fold(shape, |shape, run| dashed(shape, run, false, CASING, casing));
    shape = runs.iter().fold(shape, |shape, run| dashed(shape, run, false, LINE, color));
    for (at, side) in ends {
        let (a, b) = ([at[0] - side[0] * TICK, at[1] - side[1] * TICK], [at[0] + side[0] * TICK, at[1] + side[1] * TICK]);
        shape = shape.line(a, b, CASING, LineCap::Round, casing).line(a, b, LINE, LineCap::Butt, color);
    }
    let pins: Vec<[f32; 2]> = slanted.pins.iter().flatten().map(|&pin| screen(s, pin)).collect();
    if let [a, b] = pins[..] {
        shape = dashed(shape, &[a, b], false, LINE, color.alpha(PIN_FAINT));
    }
    for &[x, y] in &pins {
        let square = vec![[x - PIN, y - PIN], [x + PIN, y - PIN], [x + PIN, y + PIN], [x - PIN, y + PIN]];
        shape = shape.fill(square.clone(), color).stroke_with(square, true, 3.0, LineCap::Round, casing);
    }
    let names: Vec<El> = pins.iter().zip(["A", "B"]).map(|(&[x, y], name)| value_pill(s, name.to_owned(), [x + NAME_AT[0], y + NAME_AT[1]])).collect();
    if let Some(middle) = slanted.middle.map(|middle| screen(s, middle)) {
        let diamond = vec![[middle[0], middle[1] - BADGE], [middle[0] + BADGE, middle[1]], [middle[0], middle[1] + BADGE], [middle[0] - BADGE, middle[1]]];
        shape = shape.fill(diamond.clone(), color).stroke_with(diamond, true, 3.0, LineCap::Round, casing);
    }
    let lines = words(s, slanted);
    if lines.is_empty() {
        return (shape, names);
    }
    let below = [centre_x, lo[1].max(hi[1])];
    let mut out = names;
    out.push(length_pill(s, "guide-slant".to_owned(), below, 0, lines));
    (shape, out)
}
