use super::axial::lead_radius;
use super::local::{Local, LocalPad, Rect};
use super::marking::{print, shown};
use super::mesh::{at_height, circle, triangulate, Builder, Frame, V2f};
use super::palette;

fn through(local: &Local) -> Vec<&LocalPad> {
    local.electrical().filter(|pad| pad.through_hole).collect()
}

pub fn to92(builder: &mut Builder, local: &Local) -> Option<()> {
    let pads = through(local);
    if pads.is_empty() {
        return None;
    }
    let body = local.body()?;
    let row = Rect::around(pads.iter().map(|pad| pad.at))?;
    let middle = row.center();
    let up = body.max[1] - middle[1];
    let down = middle[1] - body.min[1];
    let flat_sign = if up < down { 1.0f32 } else { -1.0 };
    let radius = (body.width() / 2.0).clamp(2.2, 2.6);
    let chord = up.min(down).clamp(1.1, radius * 0.85);
    let start = (chord / radius).asin();
    let mut outline: Vec<V2f> = Vec::new();
    let sweep = std::f32::consts::PI + 2.0 * start;
    for step in 0..=28 {
        let angle = std::f32::consts::PI - start + sweep * step as f32 / 28.0;
        outline.push([angle.cos() * radius, angle.sin() * radius]);
    }
    let oriented: Vec<V2f> = outline.iter().map(|&[px, py]| [px + body.center()[0], middle[1] + py * flat_sign]).collect();
    let (bottom, top) = (2.6, 7.3);
    builder.extrude(palette::EPOXY, &Frame::IDENTITY, &oriented, bottom, top);
    let face = Frame { origin: [body.center()[0], middle[1] + flat_sign * (chord + 0.012), (bottom + top) / 2.0], x: [-flat_sign, 0.0, 0.0], y: [0.0, 0.0, 1.0], z: [0.0, flat_sign, 0.0] };
    print(builder, palette::MARKING, &face, [0.0, 0.5, 0.0], &shown(&local.value), 0.85, [radius * 1.5, 1.4]);
    for pad in pads {
        let wire = 0.23;
        builder.tube(palette::TIN, &[[pad.at[0], middle[1], bottom + 0.2], [pad.at[0], middle[1], 1.5], at_height(pad.at, 0.4), at_height(pad.at, local.legs_reach())], wire, 8);
    }
    Some(())
}

pub fn to220(builder: &mut Builder, local: &Local, horizontal: bool) -> Option<()> {
    let pads = through(local);
    if pads.len() < 2 {
        return None;
    }
    let body = local.body()?;
    let row = Rect::around(pads.iter().map(|pad| pad.at))?;
    let middle = row.center();
    let width = body.width().clamp(9.8, 10.4);
    let cx = body.center()[0];
    if horizontal {
        let up = body.max[1] - middle[1];
        let down = middle[1] - body.min[1];
        let away = if up >= down { 1.0f32 } else { -1.0 };
        let reach = up.max(down).max(18.0);
        let frame = Frame { origin: [cx, middle[1], 0.0], x: [away, 0.0, 0.0], y: [0.0, away, 0.0], z: [0.0, 0.0, 1.0] };
        let end = reach;
        let [low, high] = [end - 15.6, end - 6.4];
        builder.body(palette::TIN, &frame, [0.0, (low + end) / 2.0 + 0.6], [width, end - low - 1.2], [0.02, 1.3], 0.5, 0.12);
        builder.body(palette::EPOXY, &frame, [0.0, (low + high) / 2.0], [width, high - low], [1.3, 4.55], 0.25, 0.3);
        hole(builder, &frame, [0.0, end - 2.9], 1.8, 1.31);
        print(builder, palette::MARKING, &frame, [0.0, (low + high) / 2.0, 4.56], &shown(&local.value), 1.5, [width * 0.8, 2.4]);
        for pad in &pads {
            let offset = (pad.at[0] - cx) * away;
            let level = 2.2;
            let wire = lead_radius(pad).min(0.42);
            let at = |along: f32, z: f32| frame.point([offset, along, z]);
            builder.tube(palette::TIN, &[at(low + 0.1, level), at(1.5, level), at(0.4, level - 0.3), at(0.0, level - 1.4), at_height(pad.at, local.legs_reach())], wire, 8);
        }
        return Some(());
    }
    let up = body.max[1] - middle[1];
    let down = middle[1] - body.min[1];
    let back = if up >= down { 1.0f32 } else { -1.0 };
    let (near, far) = (middle[1] - back * up.min(down).min(1.6), middle[1] + back * up.max(down).min(3.3));
    let split = far - back * 1.3;
    let block = |from: f32, to: f32| (from.min(to), from.max(to));
    let (front_low, front_high) = block(near, split);
    let (tab_low, tab_high) = block(split, far);
    let bottom = 3.4;
    builder.body(palette::EPOXY, &Frame::IDENTITY, [cx, (front_low + front_high) / 2.0], [width, front_high - front_low], [bottom, bottom + 9.2], 0.25, 0.35);
    builder.body(palette::TIN, &Frame::IDENTITY, [cx, (tab_low + tab_high) / 2.0], [width, tab_high - tab_low], [bottom + 0.4, bottom + 15.4], 0.2, 0.12);
    let rear = Frame { origin: [cx, far + back * 0.012, bottom + 13.2], x: [-back, 0.0, 0.0], y: [0.0, 0.0, 1.0], z: [0.0, back, 0.0] };
    hole(builder, &rear, [0.0, 0.0], 1.8, 0.0);
    let front = Frame { origin: [cx, split - back * 0.012, bottom + 13.2], x: [back, 0.0, 0.0], y: [0.0, 0.0, 1.0], z: [0.0, -back, 0.0] };
    hole(builder, &front, [0.0, 0.0], 1.8, 0.0);
    let face = Frame { origin: [cx, near - back * 0.012, bottom + 4.6], x: [back, 0.0, 0.0], y: [0.0, 0.0, 1.0], z: [0.0, -back, 0.0] };
    print(builder, palette::MARKING, &face, [0.0, 0.0, 0.0], &shown(&local.value), 1.6, [width * 0.8, 3.0]);
    for pad in &pads {
        let wire = lead_radius(pad).min(0.42);
        builder.tube(palette::TIN, &[[pad.at[0], middle[1], bottom + 0.3], at_height(pad.at, bottom - 1.4), at_height(pad.at, local.legs_reach())], wire, 8);
    }
    Some(())
}

fn hole(builder: &mut Builder, frame: &Frame, [at_x, at_y]: V2f, radius: f32, z: f32) {
    let disc = triangulate(&circle(radius, 28).iter().map(|&[px, py]| [px + at_x, py + at_y]).collect::<Vec<_>>());
    builder.flat(palette::CAVITY, frame, &disc, z);
}
