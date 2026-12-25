use super::local::{Local, LocalPad, Rect};
use super::mesh::{at_height, rect, Builder, Frame, V2f, V3};
use super::names::Name;
use super::palette;

struct Row {
    pitch: f32,
    columns_along_x: bool,
    bounds: Rect,
}

fn smallest_gap(values: &mut Vec<f32>) -> Option<f32> {
    values.sort_by(f32::total_cmp);
    values.array_windows().map(|&[a, b]| b - a).filter(|gap| *gap > 0.3).min_by(f32::total_cmp)
}

fn rows(pads: &[&LocalPad], name: &Name<'_>) -> Option<Row> {
    let bounds = Rect::around(pads.iter().map(|pad| pad.at))?;
    let mut xs: Vec<f32> = pads.iter().map(|pad| pad.at[0]).collect();
    let mut ys: Vec<f32> = pads.iter().map(|pad| pad.at[1]).collect();
    let pitch = name.pitch().or_else(|| smallest_gap(&mut xs).into_iter().chain(smallest_gap(&mut ys)).min_by(f32::total_cmp)).unwrap_or(2.54);
    Some(Row { pitch, columns_along_x: bounds.width() >= bounds.height(), bounds })
}

fn cut_square([centre_x, centre_y]: V2f, size: f32, cut: f32) -> Vec<V2f> {
    let h = size / 2.0;
    let c = cut.min(h * 0.8);
    [[h, -h + c], [h, h - c], [h - c, h], [-h + c, h], [-h, h - c], [-h, -h + c], [-h + c, -h], [h - c, -h]]
        .iter()
        .map(|p: &V2f| [p[0] + centre_x, p[1] + centre_y])
        .collect()
}

fn post(builder: &mut Builder, frame: &Frame, [at_x, at_y]: V2f, side: f32, z0: f32, z1: f32) {
    let tip = side * 0.8;
    let outline = |size: f32| rect(at_x - size / 2.0, at_y - size / 2.0, at_x + size / 2.0, at_y + size / 2.0);
    builder.loft(palette::GOLD, frame, &[(outline(side * 0.55), z0), (outline(side), z0 + tip), (outline(side), z1 - tip), (outline(side * 0.55), z1)], true, true);
}

pub fn pin_header(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let surface = name.has("_smd") || local.electrical().all(|pad| !pad.through_hole);
    let pads: Vec<&LocalPad> = local.electrical().filter(|pad| surface != pad.through_hole).collect();
    if pads.is_empty() {
        return None;
    }
    let layout = rows(&pads, name)?;
    let pitch = layout.pitch;
    let pin = (pitch * 0.25).min(0.64);
    let block = pitch;
    let tall = if pitch >= 2.5 { 2.54 } else { pitch };
    let mating = if pitch >= 2.5 { 6.0 } else { pitch * 2.1 + 0.4 };
    let horizontal = name.has("horizontal");
    if surface {
        return surface_header(builder, local, &pads, &layout, pin, tall, mating);
    }
    if horizontal {
        return right_angle_header(builder, local, &pads, &layout, pin, tall, mating);
    }
    for pad in &pads {
        builder.extrude(palette::PLASTIC_BLACK, &Frame::IDENTITY, &cut_square(pad.at, block - 0.004, pitch * 0.2), 0.0, tall);
        post(builder, &Frame::IDENTITY, pad.at, pin, local.legs_reach() + 0.2, tall + mating);
    }
    Some(())
}

fn surface_header(builder: &mut Builder, local: &Local, pads: &[&LocalPad], layout: &Row, pin: f32, tall: f32, mating: f32) -> Option<()> {
    let body = local.fab.unwrap_or(layout.bounds.inflated(layout.pitch / 2.0));
    let rows_along_x = layout.columns_along_x;
    let across: Vec<f32> = pads.iter().map(|pad| if rows_along_x { pad.at[1] } else { pad.at[0] }).collect();
    let single = across.iter().fold((f32::MAX, f32::MIN), |range, v| (range.0.min(*v), range.1.max(*v)));
    let two_rows = single.1 - single.0 > 0.5;
    let width = if two_rows { layout.pitch * 2.0 } else { layout.pitch };
    for (index, pad) in pads.iter().enumerate() {
        let along = if rows_along_x { pad.at[0] } else { pad.at[1] };
        let side = if rows_along_x { pad.at[1] - body.center()[1] } else { pad.at[0] - body.center()[0] };
        let offset = if two_rows { side.signum() * layout.pitch / 2.0 } else { 0.0 };
        let at = if rows_along_x { [along, body.center()[1] + offset] } else { [body.center()[0] + offset, along] };
        builder.extrude(palette::PLASTIC_BLACK, &Frame::IDENTITY, &cut_square(at, layout.pitch - 0.004, layout.pitch * 0.2), 0.8, 0.8 + tall);
        post(builder, &Frame::IDENTITY, at, pin, 0.3, 0.8 + tall + mating);
        let direction = if side.abs() > 0.05 { side.signum() } else if index % 2 == 0 { 1.0 } else { -1.0 };
        let reach = side.abs() + if rows_along_x { pad.size()[1] } else { pad.size()[0] } * 0.25;
        let outward: V2f = if rows_along_x { [0.0, direction] } else { [direction, 0.0] };
        let [start_x, start_y] = if rows_along_x { [along, body.center()[1]] } else { [body.center()[0], along] };
        let frame = Frame::side([start_x, start_y, 0.0], outward);
        builder.ribbon(palette::GOLD, &frame, &[[width / 2.0 - 0.1, 1.1], [width / 2.0 + 0.25, 1.1], [width / 2.0 + 0.55, pin * 0.2], [reach.max(width / 2.0 + 1.0), pin * 0.2]], pin * 0.4, pin);
    }
    Some(())
}

struct Sideways {
    along: usize,
    across: usize,
    direction: f32,
    edge: f32,
}

impl Sideways {
    fn of(local: &Local, layout: &Row) -> Sideways {
        let bounds = layout.bounds;
        let body = local.fab.unwrap_or(bounds.inflated(layout.pitch * 2.0));
        let reach = |axis: usize| (body.max[axis] - bounds.max[axis]).max(bounds.min[axis] - body.min[axis]);
        let across = match local.fab {
            Some(_) if (reach(0) - reach(1)).abs() > 0.5 => usize::from(reach(1) > reach(0)),
            _ => usize::from(layout.columns_along_x),
        };
        let direction = if body.max[across] - bounds.max[across] >= bounds.min[across] - body.min[across] { 1.0f32 } else { -1.0 };
        let edge = if direction > 0.0 { bounds.max[across] } else { bounds.min[across] };
        Sideways { along: 1 - across, across, direction, edge }
    }

    fn point(&self, along: f32, across: f32, z: f32) -> V3 {
        let mut p = [0.0, 0.0, z];
        p[self.along] = along;
        p[self.across] = across;
        p
    }

    fn columns<'a>(&self, pads: &[&'a LocalPad]) -> Vec<Vec<&'a LocalPad>> {
        let mut ordered: Vec<&LocalPad> = pads.to_vec();
        ordered.sort_by(|a, b| a.at[self.along].total_cmp(&b.at[self.along]).then((a.at[self.across] - self.edge).abs().total_cmp(&(b.at[self.across] - self.edge).abs())));
        ordered.chunk_by(|a, b| (a.at[self.along] - b.at[self.along]).abs() < 0.1).map(<[&LocalPad]>::to_vec).collect()
    }

    fn block(&self, builder: &mut Builder, position: f32, span: [f32; 2], width: f32, height: [f32; 2]) {
        let centre = self.point(position, (span[0] + span[1]) / 2.0, 0.0);
        let size = self.point(width, (span[1] - span[0]).abs(), 0.0);
        builder.body(palette::PLASTIC_BLACK, &Frame::IDENTITY, [centre[0], centre[1]], [size[0], size[1]], height, 0.2, 0.2);
    }

    fn bent_pin(&self, builder: &mut Builder, local: &Local, pad: &LocalPad, z: f32, end: f32, radius: f32) {
        let (position, start) = (pad.at[self.along], pad.at[self.across]);
        let path = [self.point(position, start, local.legs_reach()), self.point(position, start, z - 0.35), self.point(position, start + self.direction * 0.35, z), self.point(position, end, z)];
        builder.tube(palette::GOLD, &path, radius, 4);
    }
}

fn right_angle_header(builder: &mut Builder, local: &Local, pads: &[&LocalPad], layout: &Row, pin: f32, tall: f32, mating: f32) -> Option<()> {
    let pitch = layout.pitch;
    let side = Sideways::of(local, layout);
    let near = side.edge + side.direction * (pitch * 0.59);
    let far = near + side.direction * tall;
    for column in side.columns(pads) {
        for (row, pad) in column.iter().enumerate() {
            let level = row as f32 * pitch;
            side.block(builder, pad.at[side.along], [near, far], pitch - 0.004, [level, level + pitch.min(tall) - 0.004]);
            side.bent_pin(builder, local, pad, level + tall / 2.0, far + side.direction * mating, pin * 0.56);
        }
    }
    Some(())
}

fn right_angle_socket(builder: &mut Builder, local: &Local, pads: &[&LocalPad], layout: &Row, body: Rect) -> Option<()> {
    let pitch = layout.pitch;
    let side = Sideways::of(local, layout);
    let (low, high) = (body.min[side.across], body.max[side.across]);
    let (near, far) = if side.direction > 0.0 { (low, high) } else { (high, low) };
    let hole = pitch * 0.38;
    for column in side.columns(pads) {
        for (row, pad) in column.iter().enumerate() {
            let level = row as f32 * pitch;
            let position = pad.at[side.along];
            let z = level + pitch / 2.0;
            side.block(builder, position, [near, far], pitch - 0.004, [level, level + pitch - 0.004]);
            let (a, b) = (side.point(position - hole / 2.0, far - side.direction * 0.01, z - hole / 2.0), side.point(position + hole / 2.0, far + side.direction * 0.012, z + hole / 2.0));
            builder.boxed(palette::CAVITY, &Frame::IDENTITY, std::array::from_fn(|i| a[i].min(b[i])), std::array::from_fn(|i| a[i].max(b[i])));
            side.bent_pin(builder, local, pad, z, near + side.direction * 0.1, (pitch * 0.1).min(0.3));
        }
    }
    Some(())
}

pub fn pin_socket(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let pads: Vec<&LocalPad> = local.electrical().collect();
    let layout = rows(&pads, name)?;
    let pitch = layout.pitch;
    if let Some(fab) = local.fab.filter(|_| name.has("horizontal") && pads.iter().all(|pad| pad.through_hole)) {
        return right_angle_socket(builder, local, &pads, &layout, fab);
    }
    let tall = if pitch >= 2.5 { 8.5 } else { pitch * 2.2 };
    let body = local.fab.unwrap_or(layout.bounds.inflated(pitch / 2.0));
    builder.body(palette::PLASTIC_BLACK, &Frame::IDENTITY, body.center(), body.size(), [0.0, tall], 0.1, 0.12);
    for pad in &pads {
        let at = if pad.through_hole { pad.at } else { [pad.at[0], body.nearest_inside(pad.at, pitch / 2.0)[1]] };
        let hole = pitch * 0.38;
        builder.boxed(palette::CAVITY, &Frame::IDENTITY, [at[0] - hole / 2.0, at[1] - hole / 2.0, tall - 0.01], [at[0] + hole / 2.0, at[1] + hole / 2.0, tall + 0.012]);
        if pad.through_hole {
            post(builder, &Frame::IDENTITY, at, (pitch * 0.2).min(0.5), local.legs_reach() + 0.2, 0.2);
        } else {
            let area = pad.area.inflated(-0.05);
            builder.boxed(palette::GOLD, &Frame::IDENTITY, at_height(area.min, 0.0), at_height(area.max, 0.2));
        }
    }
    Some(())
}
