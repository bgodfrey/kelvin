use super::axial::{lead_radius, leg};
use super::local::{Local, LocalPad, Rect};
use super::marking::{print, shown};
use super::mesh::{at_height, circle, rounded_rect, shift, triangulate, Builder, Frame, V2f};
use super::names::Name;
use super::palette;

struct Facing {
    cross: Frame,
    near: f32,
    far: f32,
    width: f32,
}

fn facing(local: &Local) -> Option<Facing> {
    let body = local.body()?;
    let pads = Rect::around(local.pads.iter().map(|pad| pad.at))?;
    let [toward_x, toward_y] = [body.center()[0] - pads.center()[0], body.center()[1] - pads.center()[1]];
    let horizontal = toward_x.abs() > toward_y.abs();
    let direction: V2f = if horizontal { [if toward_x > 0.0 { 1.0 } else { -1.0 }, 0.0] } else { [0.0, if toward_y > 0.0 { 1.0 } else { -1.0 }] };
    let (depth, width) = if horizontal { (body.width(), body.height()) } else { (body.height(), body.width()) };
    let [centre_x, centre_y] = body.center();
    let frame = Frame::side([centre_x, centre_y, 0.0], direction);
    let cross = Frame { origin: frame.origin, x: frame.z, y: frame.y, z: frame.x };
    Some(Facing { cross, near: -depth / 2.0, far: depth / 2.0, width })
}

fn through(local: &Local) -> impl Iterator<Item = &LocalPad> {
    local.electrical().filter(|pad| pad.through_hole)
}

fn legs(builder: &mut Builder, local: &Local, from: f32) {
    for pad in through(local) {
        leg(builder, local, at_height(pad.at, from), pad.at, lead_radius(pad).min(0.45));
    }
}

fn slab(builder: &mut Builder, finish: palette::Finish, facing: &Facing, [near, far]: [f32; 2], width: f32, [low, high]: [f32; 2], radius: f32) {
    let ring = shift(&rounded_rect(width, high - low, radius, 6), [0.0, (low + high) / 2.0]);
    builder.loft(finish, &facing.cross, &[(ring.clone(), near), (ring, far)], true, true);
}

fn d_shape(width: f32, height: f32, centre: f32) -> Vec<V2f> {
    let (w, h) = (width / 2.0, height / 2.0);
    let slant = h * 0.35;
    [[-w + slant, -h], [w - slant, -h], [w - slant * 0.4, -h + slant * 0.4], [w, h - slant * 0.4], [w - slant * 0.4, h], [-w + slant * 0.4, h], [-w, h - slant * 0.4], [-w + slant * 0.4, -h + slant * 0.4]]
        .iter()
        .map(|&[px, py]| [px, py + centre])
        .collect()
}

pub fn d_sub(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let facing = facing(local)?;
    let contacts = through(local).filter(|pad| pad.drill_diameter() < 2.0).count().max(9);
    let shell: f32 = match contacts {
        0..=11 => 16.9,
        12..=18 => 25.2,
        19..=30 => 38.9,
        _ => 55.3,
    };
    let shell = shell.min(facing.width * 0.72);
    let tall = 12.5;
    let depth = facing.far - facing.near;
    let plug = 6.0f32.min(depth * 0.4);
    let flange = facing.far - plug;
    slab(builder, palette::PLASTIC_BLACK, &facing, [facing.near, flange - 0.5], (shell + 6.0).min(facing.width), [0.05, tall], 0.8);
    slab(builder, palette::STEEL, &facing, [flange - 0.5, flange], facing.width, [0.05, tall], 1.0);
    let middle = tall / 2.0 + 0.4;
    builder.loft(palette::STEEL, &facing.cross, &[(d_shape(shell, 8.4, middle), flange), (d_shape(shell, 8.4, middle), facing.far)], false, false);
    builder.loft(palette::CAVITY, &facing.cross, &[(d_shape(shell - 0.8, 7.6, middle), facing.far - 0.05), (d_shape(shell - 0.8, 7.6, middle), flange)], false, false);
    let socket = name.has("socket") || name.has("female");
    let insert = d_shape(shell - 1.6, 6.8, middle);
    builder.loft(palette::PLASTIC_BLACK, &facing.cross, &[(insert.clone(), flange), (insert, if socket { facing.far - 0.4 } else { flange + 1.2 })], false, true);
    let upper = contacts.div_ceil(2);
    for index in 0..contacts {
        let (row, position, count) = if index < upper { (1.0, index, upper) } else { (-1.0, index - upper, contacts - upper) };
        let across = (position as f32 - (count as f32 - 1.0) / 2.0) * 2.75f32.min((shell - 4.0) / upper as f32);
        let dot = shift(&circle(0.5, 12), [across, middle + row * 1.42]);
        if socket {
            builder.flat(palette::CAVITY, &facing.cross, &triangulate(&dot), facing.far - 0.39);
        } else {
            builder.loft(palette::GOLD, &facing.cross, &[(dot.clone(), flange + 1.2), (dot, facing.far - 0.7)], false, true);
        }
    }
    for side in [-1.0f32, 1.0] {
        let nut = shift(&circle(2.4, 6), [side * (facing.width / 2.0 - 3.0), middle]);
        builder.loft(palette::STEEL, &facing.cross, &[(nut.clone(), flange), (nut, flange + 4.5f32.min(plug))], false, true);
    }
    legs(builder, local, 0.4);
    Some(())
}

pub fn coax(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    builder.estimate();
    let body = local.body()?;
    let [w, h] = body.size();
    let finish = if name.has("bnc") || local.value.to_ascii_lowercase().contains("bnc") { palette::STEEL } else { palette::GOLD };
    let side = w.min(h).clamp(3.0, 15.0);
    let upright = !name.has("horizontal") && !name.has("angled") && (w - h).abs() < side * 0.25;
    if upright {
        let centre = body.center();
        builder.body(finish, &Frame::IDENTITY, centre, [side, side], [0.05, side * 0.35], 0.5, 0.2);
        let frame = Frame::at(at_height(centre, 0.0));
        let radius = side * 0.33;
        builder.revolve_open(finish, &frame, &[[radius, side * 0.35], [radius, side * 1.15], [radius * 0.72, side * 1.15]], 32);
        builder.revolve_open(palette::ALUMINA, &frame, &[[radius * 0.72, side * 1.15], [radius * 0.72, side * 1.1], [radius * 0.2, side * 1.1]], 32);
        builder.revolve(palette::GOLD, &frame, &[[radius * 0.2, side * 1.1], [radius * 0.2, side * 1.16]], 16);
    } else {
        let facing = facing(local)?;
        let depth = facing.far - facing.near;
        let block = facing.near + depth * 0.52;
        let tall = facing.width.min(depth).clamp(3.0, 14.0);
        slab(builder, finish, &facing, [facing.near, block], facing.width.min(tall * 1.2), [0.05, tall], 0.6);
        let radius = tall * 0.34;
        let ring = |r: f32| shift(&circle(r, 32), [0.0, tall / 2.0]);
        builder.loft(finish, &facing.cross, &[(ring(radius), block), (ring(radius), facing.far)], false, true);
        builder.flat(palette::ALUMINA, &facing.cross, &triangulate(&ring(radius * 0.7)), facing.far + 0.012);
        builder.loft(palette::GOLD, &facing.cross, &[(ring(radius * 0.18), facing.far), (ring(radius * 0.18), facing.far + 0.08)], false, true);
        builder.loft(finish, &facing.cross, &[(ring(radius * 1.18), block), (ring(radius * 1.18), block + depth * 0.12)], true, true);
    }
    legs(builder, local, 0.3);
    Some(())
}

pub fn cage(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let facing = facing(local)?;
    let tall = name.labelled("H").unwrap_or_else(|| {
        builder.estimate();
        if name.has("qsfp") { 9.5 } else { 9.8 }
    });
    let width = facing.width;
    let depth = facing.far - facing.near;
    slab(builder, palette::STEEL, &facing, [facing.near, facing.far], width, [0.05, tall], 0.35);
    let mouth = |inset: f32| shift(&rounded_rect(width - 2.0 * inset, tall - 2.0 * inset, 0.25, 4), [0.0, tall / 2.0 + 0.02]);
    builder.flat(palette::STEEL, &facing.cross, &triangulate(&mouth(0.1)), facing.far + 0.008);
    builder.flat(palette::CAVITY, &facing.cross, &triangulate(&mouth(0.55)), facing.far + 0.016);
    let rows = ((depth - 6.0) / 4.0).floor().clamp(0.0, 12.0) as u32;
    let columns = ((width - 3.0) / 2.6).floor().clamp(1.0, 7.0) as u32;
    for row in 0..rows {
        for column in 0..columns {
            let across = (column as f32 - (columns as f32 - 1.0) / 2.0) * 2.6;
            let along = facing.near + 4.0 + row as f32 * 4.0;
            let slot = shift(&rounded_rect(1.1, 2.4, 0.5, 4), [along, across]);
            let top = Frame { origin: [facing.cross.origin[0], facing.cross.origin[1], tall + 0.012], x: facing.cross.z, y: facing.cross.x, z: [0.0, 0.0, 1.0] };
            builder.flat(palette::CAVITY, &top, &triangulate(&slot), 0.0);
        }
    }
    legs(builder, local, 0.3);
    Some(())
}

pub fn resistor_network(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let pads = through(local);
    let row = Rect::around(pads.map(|pad| pad.at))?;
    let along_x = row.width() >= row.height();
    let length = if along_x { row.width() } else { row.height() } + 2.2;
    builder.estimate();
    let thick = name.labelled("W").unwrap_or(2.3);
    let centre = row.center();
    let size = if along_x { [length, thick] } else { [thick, length] };
    builder.body(palette::PLASTIC_BLACK, &Frame::IDENTITY, centre, size, [1.0, 6.0], 0.5, 0.3);
    for (side, mirror) in [(-1.0f32, 1.0f32), (1.0, -1.0)] {
        let offset = side * (thick / 2.0 + 0.012);
        let face = if along_x {
            Frame { origin: [centre[0], centre[1] + offset, 3.5], x: [mirror, 0.0, 0.0], y: [0.0, 0.0, 1.0], z: [0.0, side, 0.0] }
        } else {
            Frame { origin: [centre[0] + offset, centre[1], 3.5], x: [0.0, -mirror, 0.0], y: [0.0, 0.0, 1.0], z: [side, 0.0, 0.0] }
        };
        print(builder, palette::MARKING, &face, [0.4, 0.0, 0.0], &shown(&local.value), 1.7, [length * 0.7, 2.4]);
        if let Some(first) = local.pin_one() {
            let along = if along_x { (first.at[0] - centre[0]) * mirror } else { -(first.at[1] - centre[1]) * mirror };
            builder.flat(palette::MARKING, &face, &triangulate(&shift(&circle(0.4, 14), [along, 1.5])), 0.001);
        }
    }
    legs(builder, local, 1.2);
    Some(())
}
