use super::axial::{lead_radius, leg};
use super::local::{Local, Rect};
use super::mesh::{at_height, circle, rect, shift, triangulate, Builder, Frame, V2f};
use super::names::Name;
use super::palette;

const CYLINDERS: [(&str, f32, f32); 6] = [("18650", 18.5, 65.0), ("18350", 18.5, 35.0), ("14500", 14.2, 50.0), ("aaa", 10.5, 44.5), ("aa", 14.5, 50.5), ("cr123", 17.0, 34.5)];
const COINS: [&str; 12] = ["1220", "1225", "1632", "2016", "2032", "2430", "2450", "12mm", "20mm", "23mm", "ms621", "coin"];

fn metal_tabs(builder: &mut Builder, local: &Local, body: Rect) -> Option<()> {
    for pad in local.electrical() {
        if pad.through_hole {
            leg(builder, local, at_height(pad.at, 0.8), pad.at, lead_radius(pad).min(0.8));
        } else {
            let from = body.nearest_inside(pad.at, 0.2);
            let area = Rect::around([pad.area.min, pad.area.max, from])?;
            builder.boxed(palette::TIN, &Frame::IDENTITY, at_height(area.min, 0.0), at_height(area.max, 0.25));
        }
    }
    Some(())
}

pub fn holder(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    builder.estimate();
    let body = local.body()?;
    let cell = CYLINDERS.iter().find(|(code, _, _)| name.has(code));
    if cell.is_none() && COINS.iter().any(|code| name.has(code)) {
        return coin(builder, local, body);
    }
    let [w, h] = body.size();
    let along_x = w >= h;
    let (length, width) = if along_x { (w, h) } else { (h, w) };
    let diameter = cell.map_or_else(|| (width - 2.5).clamp(6.0, 34.0), |(_, diameter, _)| *diameter);
    let cells = ((width - 1.0) / (diameter + 0.8)).floor().clamp(1.0, 6.0);
    let [centre_x, centre_y] = body.center();
    let frame = Frame::rotated([centre_x, centre_y, 0.0], if along_x { 0.0 } else { std::f32::consts::FRAC_PI_2 });
    let floor = 1.8;
    let wall = ((width - cells * diameter) / (cells + 1.0)).clamp(0.9, 2.2);
    let end = (length * 0.07).clamp(2.0, 5.0);
    builder.body(palette::PLASTIC_BLACK, &frame, [0.0, 0.0], [length, width], [0.05, floor], 0.6, 0.3);
    let step = width / cells;
    let divisions = cells as u32;
    for index in 0..=divisions {
        let at = (-width / 2.0 + step * index as f32).max(-width / 2.0 + wall / 2.0).min(width / 2.0 - wall / 2.0);
        builder.body(palette::PLASTIC_BLACK, &frame, [0.0, at], [length - 2.0 * end + 0.3, wall], [floor - 0.01, floor + diameter * 0.48], 0.3, 0.3);
    }
    for side in [-1.0f32, 1.0] {
        builder.body(palette::PLASTIC_BLACK, &frame, [side * (length / 2.0 - end / 2.0), 0.0], [end, width - 0.01], [floor - 0.02, floor + diameter * 0.78], 0.6, 0.4);
    }
    for index in 0..divisions {
        let lane = -width / 2.0 + step * (index as f32 + 0.5);
        let axis = floor + diameter / 2.0;
        let polarity = if index % 2 == 0 { 1.0f32 } else { -1.0 };
        let inner = length / 2.0 - end;
        let plate = shift(&rect(-diameter * 0.2, -diameter * 0.26, diameter * 0.2, diameter * 0.2), [lane, axis]);
        let button = |side: f32| Frame { origin: frame.point([side * inner, 0.0, 0.0]), x: frame.y.map(|v| -v * side), y: [0.0, 0.0, 1.0], z: frame.x.map(|v| -v * side) };
        let face = |side: f32| plate.iter().map(|&[px, py]| [-side * px, py]).collect::<Vec<V2f>>();
        for side in [-1.0f32, 1.0] {
            builder.loft(palette::STEEL, &button(side), &[(face(side), -0.02), (face(side), 0.35)], false, true);
        }
        let spring = button(-polarity);
        let turns: Vec<[f32; 3]> = (0..=72)
            .map(|i| {
                let t = i as f32 / 72.0;
                let angle = t * 3.0 * std::f32::consts::TAU;
                let radius = diameter * (0.19 - 0.1 * t);
                spring.point([polarity * lane + angle.cos() * radius, axis - diameter * 0.04 + angle.sin() * radius, 0.35 + t * (length * 0.05).min(4.0)])
            })
            .collect();
        builder.tube(palette::STEEL, &turns, 0.32, 8);
        let tip = shift(&circle(diameter * 0.13, 20), [-polarity * lane, axis]);
        builder.loft(palette::STEEL, &button(polarity), &[(tip.clone(), 0.34), (tip, 0.95)], false, true);
        let mark = [polarity * (inner - 6.0).max(0.0), lane];
        let upright: &[[f32; 4]] = if polarity > 0.0 { &[[-0.35, 0.35, 0.35, 2.0], [-0.35, -2.0, 0.35, -0.35]] } else { &[] };
        for [x0, y0, x1, y1] in std::iter::once(&[-2.0, -0.35, 2.0, 0.35]).chain(upright) {
            builder.flat(palette::MARKING, &frame, &triangulate(&shift(&rect(*x0, *y0, *x1, *y1), mark)), floor + 0.01);
        }
    }
    metal_tabs(builder, local, body)
}

fn coin(builder: &mut Builder, local: &Local, body: Rect) -> Option<()> {
    let [w, h] = body.size();
    let radius = w.min(h) / 2.0;
    let [centre_x, centre_y] = body.center();
    let frame = Frame::at([centre_x, centre_y, 0.0]);
    let tall = (radius * 0.42).clamp(2.2, 5.0);
    builder.revolve(palette::PLASTIC_BLACK, &frame, &[[radius - 0.2, 0.05], [radius, 0.3], [radius, 1.2]], 48);
    let span = std::f32::consts::PI * 0.62;
    for start in [std::f32::consts::FRAC_PI_2, -std::f32::consts::FRAC_PI_2] {
        let ring: Vec<V2f> = (0..=18)
            .map(|i| start - span / 2.0 + span * i as f32 / 18.0)
            .map(|angle| [angle.cos() * radius, angle.sin() * radius])
            .chain((0..=18).rev().map(|i| start - span / 2.0 + span * i as f32 / 18.0).map(|angle| [angle.cos() * (radius - 1.3), angle.sin() * (radius - 1.3)]))
            .collect();
        builder.extrude(palette::PLASTIC_BLACK, &frame, &ring, 1.19, tall);
    }
    let strap = radius * 0.36;
    for side in [-1.0f32, 1.0] {
        builder.boxed(palette::STEEL, &frame, [side * (radius - 0.1) - 0.15, -strap / 2.0, 0.3], [side * (radius - 0.1) + 0.15, strap / 2.0, tall + 0.05]);
    }
    builder.boxed(palette::STEEL, &frame, [-radius + 0.04, -strap / 2.0, tall], [radius - 0.04, strap / 2.0, tall + 0.3]);
    builder.revolve(palette::STEEL, &frame, &[[radius * 0.24, 1.2], [radius * 0.2, 1.55]], 24);
    metal_tabs(builder, local, body)
}
