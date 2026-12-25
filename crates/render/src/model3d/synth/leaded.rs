use super::local::{Local, LocalPad, Rect};
use super::marking::{print, reading, shown, Reading};
use super::mesh::{at_height, circle, shift, Builder, Frame, V2f};
use super::names::Name;
use super::palette;

pub struct Outline {
    pub standoff: f32,
    pub height: f32,
    pub lead: f32,
    pub flat_leads: bool,
    pub estimated: bool,
}

fn sized(name: &Name<'_>, codes: &[&str]) -> bool {
    codes.iter().any(|code| name.has(code))
}

pub fn outline_of(name: &Name<'_>, body: Rect, pins: usize) -> Outline {
    let narrow = body.width().min(body.height());
    let mut estimated = false;
    let (standoff, height, lead, flat_leads) = if name.has("tqfp") {
        (0.1, 1.1, 0.15, false)
    } else if name.has("lqfp") {
        (0.1, 1.6, 0.15, false)
    } else if name.has("qfp") {
        (0.15, 2.1, 0.17, false)
    } else if name.has("tssop") {
        (0.1, 1.2, 0.14, false)
    } else if name.has("vssop") {
        (0.1, 0.9, 0.13, false)
    } else if name.has("msop") {
        (0.1, 1.1, 0.13, false)
    } else if name.has("ssop") || name.has("qsop") {
        (0.15, if narrow >= 5.0 { 2.1 } else { 1.75 }, 0.18, false)
    } else if name.has("soij") {
        (0.18, 2.35, 0.25, false)
    } else if name.has("soic") || name.has("sow") || name.starts("so-") || name.starts("sop") || name.has("sop-") {
        (0.15, if narrow >= 6.8 { 2.75 } else if narrow >= 5.0 { 2.2 } else { 1.75 }, 0.22, false)
    } else if sized(name, &["sot-223", "sot223"]) {
        (0.06, 1.8, 0.28, false)
    } else if sized(name, &["sot-89", "sot89"]) {
        (0.02, 1.55, 0.35, true)
    } else if sized(name, &["tsot", "tsop6"]) {
        (0.06, 0.95, 0.13, false)
    } else if sized(name, &["sot-563", "sot-666", "sot563", "sot666"]) {
        (0.02, 0.6, 0.1, true)
    } else if sized(name, &["sot-523", "sot-416", "sot-723", "sot-883"]) {
        (0.03, 0.8, 0.1, false)
    } else if sized(name, &["sot-323", "sot-353", "sot-363", "sc-70", "sc70"]) {
        (0.05, 1.1, 0.12, false)
    } else if sized(name, &["sot-23w", "sot23w"]) {
        (0.07, 1.0, 0.13, false)
    } else if sized(name, &["sot-23-8", "sot23-8"]) {
        (0.07, 1.2, 0.13, false)
    } else if sized(name, &["sot-23-5", "sot-23-6", "sot23-5", "sot23-6"]) {
        (0.1, 1.55, 0.13, false)
    } else if sized(name, &["sot-23", "sot23"]) {
        (0.07, 1.2, 0.13, false)
    } else {
        estimated = true;
        let height = if narrow >= 6.8 { 2.75 } else if narrow >= 3.4 { 1.75 } else if pins >= 5 { 1.55 } else { 1.2 };
        (0.1, height, 0.15, false)
    };
    let named = name.height().filter(|value| *value > 0.3 && *value < 6.0);
    Outline { standoff, height: named.unwrap_or(height), lead, flat_leads, estimated: estimated && named.is_none() }
}

#[derive(Clone, Copy)]
pub struct Side {
    pub outward: V2f,
    pub edge: f32,
    pub along: f32,
    pub inner: f32,
    pub outer: f32,
    pub across: f32,
}

pub fn side_of(pad: &LocalPad, body: Rect) -> Option<Side> {
    let [px, py] = pad.center();
    let [cx, cy] = body.center();
    let (dx, dy) = (px - cx, py - cy);
    let (over_x, over_y) = (dx.abs() - body.width() / 2.0, dy.abs() - body.height() / 2.0);
    if over_x.max(over_y) < -0.05 {
        return None;
    }
    let horizontal = over_x >= over_y;
    let (outward, edge, along, reach, length, across) = if horizontal {
        ([dx.signum(), 0.0], body.width() / 2.0, dy, dx.abs(), pad.size()[0], pad.size()[1])
    } else {
        ([0.0, dy.signum()], body.height() / 2.0, dx, dy.abs(), pad.size()[1], pad.size()[0])
    };
    Some(Side { outward, edge, along, inner: reach - length / 2.0, outer: reach + length / 2.0, across })
}

impl Side {
    pub fn frame(&self, [centre_x, centre_y]: V2f) -> Frame {
        let origin = if self.outward[0] != 0.0 { [centre_x, centre_y + self.along, 0.0] } else { [centre_x + self.along, centre_y, 0.0] };
        Frame::side(origin, self.outward)
    }
}

pub fn gull_wing(builder: &mut Builder, centre: V2f, side: &Side, standoff: f32, height: f32, thickness: f32) {
    let width = (side.across * 0.72).min(side.across - 0.03).max(0.08);
    let attach = standoff + (height - standoff) * 0.45;
    let pad_length = side.outer - side.inner;
    let tip = (side.outer - pad_length * 0.28).max(side.edge + 0.15);
    let foot = (tip - (pad_length * 0.75).min(0.75)).max(side.edge + (tip - side.edge) * 0.4);
    let shoulder = side.edge + (foot - side.edge) * 0.35;
    let low = thickness / 2.0;
    builder.ribbon(palette::TIN, &side.frame(centre), &[[side.edge - 0.06, attach], [shoulder, attach], [foot, low], [tip, low]], thickness, width);
}

fn flat_lead(builder: &mut Builder, centre: V2f, side: &Side, thickness: f32) {
    let width = (side.across * 0.82).max(0.08);
    let tip = (side.outer - (side.outer - side.inner) * 0.2).max(side.edge + 0.08);
    builder.ribbon(palette::TIN, &side.frame(centre), &[[side.edge - 0.25, thickness / 2.0], [tip, thickness / 2.0]], thickness, width);
}

pub fn dimple(builder: &mut Builder, local: &Local, body: Rect, z: f32) {
    let Some(first) = local.pin_one() else { return };
    let small = body.width().min(body.height());
    if small < 1.4 {
        return;
    }
    let radius = (small * 0.08).clamp(0.12, 0.45);
    let inset = radius * 1.9;
    let disc: Vec<[V2f; 3]> = super::mesh::triangulate(&shift(&circle(radius, 20), body.nearest_inside(first.center(), inset)));
    builder.flat(palette::EPOXY_DIMPLE, &Frame::IDENTITY, &disc, z + 0.007);
}

fn rows_axis(local: &Local, body: Rect) -> Option<usize> {
    let mut sides = local.electrical().filter_map(|pad| side_of(pad, body)).map(|side| usize::from(side.outward[0] != 0.0));
    let first = sides.next()?;
    sides.all(|side| side == first).then_some(first)
}

pub fn label(builder: &mut Builder, local: &Local, body: Rect, z: f32) {
    let [w, h] = body.size();
    if w.min(h) < 1.15 {
        return;
    }
    let text = shown(&local.value);
    if text.is_empty() {
        return;
    }
    let Reading { frame, long, short } = reading(local, body, rows_axis(local, body));
    let height = (short * 0.2).min(long * 1.35 / text.len() as f32).clamp(0.2, 1.4);
    print(builder, palette::MARKING, &frame, [0.0, 0.0, z + 0.009], &text, height, [long * 0.78, short * 0.4]);
}

fn leads_for(builder: &mut Builder, local: &Local, body: Rect, outline: &Outline) -> bool {
    let centre = body.center();
    let mut any = false;
    for pad in local.electrical() {
        let Some(side) = side_of(pad, body) else { continue };
        if pad.through_hole {
            continue;
        }
        any = true;
        if outline.flat_leads {
            flat_lead(builder, centre, &side, outline.lead.min(outline.height * 0.35));
        } else {
            gull_wing(builder, centre, &side, outline.standoff, outline.height, outline.lead);
        }
    }
    for pad in local.electrical() {
        if side_of(pad, body).is_none() && !pad.through_hole && pad.size()[0] * pad.size()[1] > 0.5 {
            let area = pad.area.inflated(-0.05);
            builder.boxed(palette::TIN, &Frame::IDENTITY, at_height(area.min, 0.0), at_height(area.max, outline.standoff.max(0.02)));
        }
    }
    any
}

fn lead_body(local: &Local) -> Option<Rect> {
    let body = local.body()?;
    if local.fab.is_some() {
        return Some(body);
    }
    let pads = local.pad_bounds()?;
    let centres: Vec<V2f> = local.electrical().map(LocalPad::center).collect();
    let span = Rect::around(centres)?;
    let shrunk = if span.width() > span.height() {
        Rect { min: [span.min[0] + 0.6, pads.min[1]], max: [span.max[0] - 0.6, pads.max[1]] }
    } else {
        Rect { min: [pads.min[0], span.min[1] + 0.6], max: [pads.max[0], span.max[1] - 0.6] }
    };
    (shrunk.width() > 0.3 && shrunk.height() > 0.3).then_some(shrunk).or(Some(body))
}

pub fn small_outline(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let body = lead_body(local)?;
    let outline = outline_of(name, body, local.electrical().count());
    if outline.estimated {
        builder.estimate();
    }
    if !leads_for(builder, local, body, &outline) {
        return None;
    }
    let bevel = (outline.height * 0.14).min(0.22);
    builder.body(palette::EPOXY, &Frame::IDENTITY, body.center(), body.size(), [outline.standoff, outline.height], 0.07, bevel);
    dimple(builder, local, body, outline.height);
    label(builder, local, body, outline.height);
    Some(())
}

pub fn dpak(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let pads: Vec<&LocalPad> = local.electrical().collect();
    let tab = pads.iter().copied().max_by(|a, b| (a.size()[0] * a.size()[1]).total_cmp(&(b.size()[0] * b.size()[1])))?;
    let legs: Vec<&LocalPad> = pads.iter().copied().filter(|pad| pad.size()[0] * pad.size()[1] < tab.size()[0] * tab.size()[1] * 0.4).collect();
    if legs.is_empty() {
        return None;
    }
    let mean = legs.iter().fold([0.0f32; 2], |sum, pad| [sum[0] + pad.center()[0] / legs.len() as f32, sum[1] + pad.center()[1] / legs.len() as f32]);
    let [toward_x, toward_y] = [tab.center()[0] - mean[0], tab.center()[1] - mean[1]];
    let horizontal = toward_x.abs() > toward_y.abs();
    let direction: V2f = if horizontal { [toward_x.signum(), 0.0] } else { [0.0, toward_y.signum()] };
    let large = name.has("263") || tab.size()[0].max(tab.size()[1]) > 8.0;
    let (along, across, height) = if large { (9.2, 10.2, 4.5) } else { (6.1, 6.6, 2.35) };
    let reach = (toward_x * direction[0] + toward_y * direction[1]).abs();
    let centre_distance = reach - along * 0.12;
    let [centre_x, centre_y] = [
        if horizontal { mean[0] + direction[0] * centre_distance } else { tab.center()[0] },
        if horizontal { tab.center()[1] } else { mean[1] + direction[1] * centre_distance },
    ];
    let size: V2f = if horizontal { [along, across] } else { [across, along] };
    let body = Rect { min: [centre_x - size[0] / 2.0, centre_y - size[1] / 2.0], max: [centre_x + size[0] / 2.0, centre_y + size[1] / 2.0] };
    let plate_along = along * 0.5 + 1.0;
    let plate_centre = [centre_x + direction[0] * (along / 2.0 - plate_along / 2.0 + 0.9), centre_y + direction[1] * (along / 2.0 - plate_along / 2.0 + 0.9)];
    let plate: V2f = if horizontal { [plate_along, across * 0.8] } else { [across * 0.8, plate_along] };
    builder.body(palette::TIN, &Frame::IDENTITY, plate_centre, plate, [0.02, 0.52], 0.2, 0.06);
    builder.body(palette::EPOXY, &Frame::IDENTITY, body.center(), body.size(), [0.14, height], 0.15, 0.25);
    for pad in &legs {
        if let Some(side) = side_of(pad, body) {
            gull_wing(builder, body.center(), &Side { across: side.across * 0.7, ..side }, 0.14, height * 0.62, 0.5);
        }
    }
    label(builder, local, body, height);
    Some(())
}

pub fn dual_inline(builder: &mut Builder, local: &Local) -> Option<()> {
    let pads: Vec<&LocalPad> = local.electrical().filter(|pad| pad.through_hole).collect();
    if pads.len() < 4 {
        return None;
    }
    let span = Rect::around(pads.iter().map(|pad| pad.at))?;
    let vertical = span.height() >= span.width() || pads.len() >= 12 && span.height() > span.width() * 0.8;
    let (across, along) = if vertical { (span.width(), span.height()) } else { (span.height(), span.width()) };
    let [centre_x, centre_y] = span.center();
    let width = (across - 1.27).max(2.5);
    let length = along + 2.2;
    let base = 0.55;
    let top = base + 3.3;
    let frame = Frame::rotated([centre_x, centre_y, 0.0], if vertical { 0.0 } else { std::f32::consts::FRAC_PI_2 });
    builder.body(palette::EPOXY, &frame, [0.0, 0.0], [width, length], [base, top], 0.15, 0.3);
    let first = local.pin_one()?.at;
    let to_local = |p: V2f| -> V2f { if vertical { [p[0] - centre_x, p[1] - centre_y] } else { [p[1] - centre_y, -(p[0] - centre_x)] } };
    let [start_x, start_y] = to_local(first);
    let end = if start_y >= 0.0 { 1.0f32 } else { -1.0 };
    let notch: Vec<[V2f; 3]> = super::mesh::triangulate(&(0..=16)
        .map(|i| {
            let angle = std::f32::consts::PI * i as f32 / 16.0;
            [angle.cos() * 0.85, end * (length / 2.0 - 0.31) - end * angle.sin() * 0.85]
        })
        .collect::<Vec<_>>());
    builder.flat(palette::CAVITY, &frame, &notch, top + 0.007);
    let dot: Vec<[V2f; 3]> = super::mesh::triangulate(&shift(&circle(0.42, 20), [start_x.signum() * (width / 2.0 - 1.05), end * (length / 2.0 - 1.9)]));
    builder.flat(palette::EPOXY_DIMPLE, &frame, &dot, top + 0.008);
    let text = shown(&local.value);
    let size: V2f = if vertical { [width, length] } else { [length, width] };
    let moulded = Rect { min: [centre_x - size[0] / 2.0, centre_y - size[1] / 2.0], max: [centre_x + size[0] / 2.0, centre_y + size[1] / 2.0] };
    let marked = reading(local, moulded, Some(usize::from(vertical)));
    print(builder, palette::MARKING, &marked.frame, [0.0, 0.0, top + 0.009], &text, (width * 0.24).min(1.6), [length * 0.66, width * 0.34]);
    let shoulder = base + 1.55;
    for pad in &pads {
        let [at_x, at_y] = to_local(pad.at);
        let outward = at_x.signum();
        let reach = at_x.abs();
        let side = Frame { origin: frame.point([0.0, at_y, 0.0]), x: frame.x.map(|v| v * outward), y: [0.0, 0.0, 1.0], z: frame.y.map(|v| -v * outward) };
        let foot = shoulder - 1.15;
        builder.ribbon(palette::TIN, &side, &[[width / 2.0 - 0.05, shoulder], [reach - 0.28, shoulder], [reach, shoulder - 0.32], [reach, foot]], 0.26, 1.45);
        builder.ribbon(palette::TIN, &side, &[[reach, foot + 0.05], [reach, local.legs_reach() + 0.4], [reach, local.legs_reach()]], 0.26, 0.46);
    }
    Some(())
}
