use super::axial::{lead_radius, leg};
use super::chips::distance;
use super::leaded::{gull_wing, side_of};
use super::local::{Local, LocalPad, Rect};
use super::marking::{print, shown, upright_reading, Reading};
use super::mesh::{at_height, circle, rounded_rect, shift, triangulate, Builder, Frame, V2f};
use super::names::Name;
use super::palette::{self, Finish};

fn body_label(builder: &mut Builder, local: &Local, finish: Finish, body: Rect, z: f32, scale: f32) {
    let Reading { frame, long, short } = upright_reading(local, body);
    let text = shown(&local.value);
    print(builder, finish, &frame, [0.0, 0.0, z], &text, short * scale, [long * 0.78, short * 0.42]);
}

fn listed(name: &Name<'_>, table: &[(&str, f32)]) -> Option<f32> {
    name.labelled("H").or_else(|| table.iter().find(|(code, _)| name.has(code)).map(|(_, height)| *height))
}

fn or_estimate(builder: &mut Builder, known: Option<f32>, guess: f32) -> f32 {
    known.unwrap_or_else(|| {
        builder.estimate();
        guess
    })
}

fn metal_pads(builder: &mut Builder, local: &Local, body: Rect, height: f32) {
    for pad in local.electrical() {
        if pad.through_hole {
            leg(builder, local, at_height(pad.at, 0.3), pad.at, lead_radius(pad).min(0.45));
        } else if let Some(side) = side_of(pad, body) {
            gull_wing(builder, body.center(), &side, 0.02, height.min(1.4), 0.2);
        } else {
            let area = pad.area.inflated(-0.05);
            builder.boxed(palette::TIN, &Frame::IDENTITY, at_height(area.min, 0.0), at_height(area.max, 0.1));
        }
    }
}

pub fn surface_crystal(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let body = local.body()?;
    let long = body.width().max(body.height());
    let height = or_estimate(builder, name.height().filter(|value| *value > 0.3 && *value < 3.0), (long * 0.3).clamp(0.65, 1.8));
    let base = height * 0.46;
    builder.body(palette::CERAMIC_GREY, &Frame::IDENTITY, body.center(), body.size(), [0.02, base], 0.18, 0.05);
    let inset = (body.width().min(body.height()) * 0.07).clamp(0.08, 0.35);
    let lid = [body.width() - 2.0 * inset, body.height() - 2.0 * inset];
    builder.body(palette::STEEL, &Frame::IDENTITY, body.center(), lid, [base, height], 0.35f32.min(lid[1] * 0.2), height * 0.14);
    for pad in local.electrical() {
        let area = pad.area;
        let low = [area.min[0].max(body.min[0] - 0.012), area.min[1].max(body.min[1] - 0.012), 0.0];
        let high = [area.max[0].min(body.max[0] + 0.012), area.max[1].min(body.max[1] + 0.012), base * 0.55];
        builder.boxed(palette::GOLD, &Frame::IDENTITY, low, high);
    }
    let inner = body.inflated(-inset * 2.0);
    body_label(builder, local, palette::PLASTIC_DARK, inner, height + 0.008, 0.22);
    if name.has("oscillator") {
        let radius = body.width().min(body.height()) * 0.06;
        if let Some(first) = local.pin_one() {
            let at = inner.nearest_inside(first.at, radius);
            builder.flat(palette::PLASTIC_DARK, &Frame::IDENTITY, &triangulate(&shift(&circle(radius, 16), at)), height + 0.009);
        }
    }
    Some(())
}

pub fn can_crystal(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let pads: Vec<&LocalPad> = local.electrical().filter(|pad| pad.through_hole).collect();
    let body = local.body()?;
    if pads.is_empty() {
        return None;
    }
    if !name.has("hc49") && !name.has("hc-49") && name.labelled("H").is_none() {
        builder.estimate();
    }
    let tall = name.labelled("H").unwrap_or(if name.has("4h") || name.has("-s") { 4.1 } else { 13.4 });
    let centre = body.center();
    let [width, height] = body.size();
    let stadium = |inset: f32| {
        let (w, h) = (width - 2.0 * inset, height - 2.0 * inset);
        shift(&rounded_rect(w, h, w.min(h) / 2.0, 12), centre)
    };
    builder.loft(palette::STEEL, &Frame::IDENTITY, &[(stadium(0.0), 0.35), (stadium(0.0), 0.85)], true, true);
    builder.loft(palette::ALUMINIUM, &Frame::IDENTITY, &[(stadium(0.28), 0.85), (stadium(0.28), tall - 0.25), (stadium(0.55), tall)], false, true);
    body_label(builder, local, palette::PLASTIC_DARK, body.inflated(-0.9), tall + 0.01, 0.3);
    for pad in pads {
        leg(builder, local, at_height(pad.at, 0.5), pad.at, 0.22);
    }
    Some(())
}

pub fn tact_switch(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let body = local.body()?;
    let [w, h] = body.size();
    const SWITCHES: [(&str, f32); 4] = [("sw_push_6mm", 4.3), ("b3u-1", 1.6), ("b3u-3", 1.2), ("evqp0", 2.5)];
    let small = w.min(h);
    let guess = if small >= 10.0 { 8.5 } else if small >= 5.0 { 5.0 } else { 2.5 };
    let tall = or_estimate(builder, name.tall_code().or_else(|| listed(name, &SWITCHES)), guess);
    let base = tall * 0.55;
    builder.body(palette::PLASTIC_BLACK, &Frame::IDENTITY, body.center(), body.size(), [0.05, base], 0.2, 0.1);
    builder.body(palette::STEEL, &Frame::IDENTITY, body.center(), [w * 0.94, h * 0.94], [base, base + 0.18], 0.25, 0.04);
    let radius = (w.min(h) * 0.24).clamp(0.35, 2.0);
    let [cx, cy] = body.center();
    builder.revolve(palette::PLASTIC_DARK, &Frame::at([cx, cy, 0.0]), &[[radius, base + 0.18], [radius, tall - 0.12], [radius * 0.82, tall]], 28);
    metal_pads(builder, local, body, base);
    Some(())
}

pub fn usb_receptacle(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let body = local.body()?;
    let pads = local.pad_bounds()?;
    let [toward_x, toward_y] = [body.center()[0] - pads.center()[0], body.center()[1] - pads.center()[1]];
    let horizontal = toward_x.abs() > toward_y.abs();
    let direction: V2f = if horizontal { [toward_x.signum(), 0.0] } else { [0.0, if toward_y > 0.0 { 1.0 } else { -1.0 }] };
    let (depth, across) = if horizontal { (body.width(), body.height()) } else { (body.height(), body.width()) };
    let type_c = name.has("type-c") || name.has("usb-c") || name.has("usb_c") || name.has("typec");
    let tall = or_estimate(builder, name.labelled("H"), if type_c { 3.3 } else if name.has("micro") { 2.9 } else { (across * 0.55).clamp(3.0, 8.0) });
    let [centre_x, centre_y] = body.center();
    let frame = Frame::side([centre_x, centre_y, 0.0], direction);
    let outline = |w: f32, h: f32, z: f32, r: f32| shift(&rounded_rect(h, w, r, 8), [z, 0.0]);
    let radius = if type_c { tall * 0.46 } else { 0.35 };
    let shell = outline(across, tall, tall / 2.0 + 0.05, radius);
    let cross = Frame { origin: frame.origin, x: [0.0, 0.0, 1.0], y: frame.z, z: frame.x };
    builder.loft(palette::STEEL, &cross, &[(shell.clone(), -depth / 2.0), (shell, depth / 2.0)], true, true);
    let mouth = outline(across - 0.5, tall - 0.5, tall / 2.0 + 0.05, (radius - 0.25).max(0.1));
    builder.flat(palette::CAVITY, &cross, &triangulate(&mouth), depth / 2.0 + 0.012);
    let tongue = outline(across * 0.72, (tall * 0.22).max(0.5), tall / 2.0 + 0.05, 0.1);
    builder.loft(palette::PLASTIC_DARK, &cross, &[(tongue.clone(), depth / 2.0 - 0.2), (tongue, depth / 2.0 + 0.02)], false, true);
    metal_pads(builder, local, body, 0.9);
    Some(())
}

fn connector_height(name: &Name<'_>) -> Option<f32> {
    const FAMILIES: [(&str, f32, f32); 8] = [("jst_ph_", 6.0, 4.85), ("jst_xh_", 7.0, 6.1), ("jst_eh_", 6.0, 4.2), ("jst_sh_", 4.35, 3.0), ("jst_gh_", 4.25, 4.25), ("kk-254", 11.7, 11.7), ("idc-header", 9.1, 9.1), ("barreljack", 11.0, 11.0)];
    name.labelled("H").or_else(|| FAMILIES.iter().find(|(family, _, _)| name.has(family)).map(|(_, upright, lying)| if name.has("horizontal") { *lying } else { *upright }))
}

pub fn connector(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let body = local.body()?;
    let [w, h] = body.size();
    let low = w.min(h);
    let cage = name.has("cage") || name.has("sfp") || name.has("rj45") || name.has("hdmi") || name.has("dsub") && !name.has("housed");
    let cream = name.has("jst") || name.has("picoblade") || name.has("mini-fit") || name.has("molex") && !name.has("usb") && !name.has("hermaphroditic") && !name.has("mezzanine") || name.has("natural");
    let finish = if cage { palette::STEEL } else if cream { palette::PLASTIC_CREAM } else { palette::PLASTIC_BLACK };
    let known = connector_height(name).or_else(|| name.height()).filter(|value| *value > 0.5 && *value < 30.0);
    let flat = name.has("m.2") || name.has("ffc") || name.has("fpc");
    let tall = or_estimate(builder, known, if flat { low.min(3.0).max(1.5) } else { (low * 1.2).clamp(3.0, 12.0) });
    let wall = (low * 0.14).clamp(0.3, 1.1);
    builder.body(finish, &Frame::IDENTITY, body.center(), body.size(), [0.05, tall * 0.4], 0.2, 0.08);
    let [cx, cy] = body.center();
    let sides = [([cx, body.max[1] - wall / 2.0], [w, wall]), ([cx, body.min[1] + wall / 2.0], [w, wall]), ([body.min[0] + wall / 2.0, cy], [wall, h - 2.0 * wall]), ([body.max[0] - wall / 2.0, cy], [wall, h - 2.0 * wall])];
    if low > 2.0 && !cage {
        for (centre, size) in sides {
            builder.body(finish, &Frame::IDENTITY, centre, size, [tall * 0.4, tall], 0.12, 0.1);
        }
        let inner = body.inflated(-wall);
        if inner.width() > 0.2 && inner.height() > 0.2 {
            builder.boxed(palette::CAVITY, &Frame::IDENTITY, at_height(inner.min, tall * 0.4), at_height(inner.max, tall * 0.4 + 0.012));
        }
        let contacts = local.electrical();
        for pad in contacts {
            let [at_x, at_y] = inner.nearest_inside(pad.at, 0.15);
            let thin = (pad.size()[0].min(pad.size()[1]) * 0.35).clamp(0.08, 0.5);
            builder.boxed(palette::GOLD, &Frame::IDENTITY, [at_x - thin / 2.0, at_y - thin / 2.0, tall * 0.4], [at_x + thin / 2.0, at_y + thin / 2.0, tall * 0.82]);
        }
    } else {
        builder.body(finish, &Frame::IDENTITY, body.center(), body.size(), [tall * 0.4, tall], 0.2, 0.12);
        if cage {
            let inner = body.inflated(-wall);
            builder.boxed(palette::CAVITY, &Frame::IDENTITY, at_height(inner.min, tall), at_height(inner.max, tall + 0.012));
        }
    }
    metal_pads(builder, local, body, tall * 0.35);
    Some(())
}

pub fn spacer(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let tall = name.labelled("H")?;
    let drill = name.labelled("Drill").unwrap_or(3.2);
    let ring = local.pads.iter().map(|pad| pad.size()[0].min(pad.size()[1])).fold(0.0f32, f32::max);
    let outer = (if ring > drill + 0.5 { ring * 0.88 } else { drill + 2.0 }) / 2.0;
    let inner = (drill / 2.0).min(outer - 0.3);
    let [centre_x, centre_y] = local.pads.first().map_or([0.0, 0.0], |pad| pad.at);
    let frame = Frame::at([centre_x, centre_y, 0.0]);
    let profile = [[inner, 0.0], [outer - 0.15, 0.0], [outer, 0.15], [outer, tall - 0.15], [outer - 0.15, tall], [inner, tall], [inner, 0.0]];
    for &[a, b] in profile.array_windows() {
        let ring_of = |p: V2f| (circle(p[0], 36), p[1]);
        builder.loft(palette::BRASS, &frame, &[ring_of(a), ring_of(b)], false, false);
    }
    Some(())
}

pub fn trimmer(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let pads: Vec<&LocalPad> = local.electrical().filter(|pad| pad.through_hole).collect();
    let body = local.body()?;
    let [w, h] = body.size();
    let Some(row) = Rect::around(pads.iter().map(|pad| pad.at)) else {
        let tall = or_estimate(builder, name.labelled("H"), (w.min(h) * 0.6).clamp(1.5, 4.0));
        builder.body(palette::PLASTIC_CREAM, &Frame::IDENTITY, body.center(), body.size(), [0.05, tall], 0.3, 0.12);
        screw(builder, body.center(), (w.min(h) * 0.3).clamp(0.4, 1.4), tall);
        metal_pads(builder, local, body, tall * 0.4);
        return Some(());
    };
    let along_x = w >= h;
    let (long, short) = if along_x { (w.min(row.width() + 7.0), h.min(7.0)) } else { (w.min(7.0), h.min(row.height() + 7.0)) };
    let tall = or_estimate(builder, name.labelled("H"), (long.max(short) * 1.1).clamp(5.0, 12.0));
    let centre = body.center();
    builder.body(palette::PLASTIC_BLUE, &Frame::IDENTITY, centre, [long, short], [0.4, tall], 0.45, 0.25);
    let radius = (long.min(short) * 0.24).clamp(0.5, 1.2);
    let reach = (long.max(short) / 2.0 - radius * 1.5).max(0.0);
    let at = if along_x { [centre[0] - reach, centre[1]] } else { [centre[0], centre[1] - reach] };
    screw(builder, at, radius, tall);
    let label = if along_x { Rect { min: [centre[0] - long / 2.0 + radius * 3.0, centre[1] - short / 2.0], max: [centre[0] + long / 2.0, centre[1] + short / 2.0] } } else { Rect { min: [centre[0] - short.min(long) / 2.0, centre[1] - short / 2.0 + radius * 3.0], max: [centre[0] + long / 2.0, centre[1] + short / 2.0] } };
    body_label(builder, local, palette::MARKING, label, tall + 0.009, 0.3);
    for pad in pads {
        leg(builder, local, at_height(pad.at, 0.6), pad.at, lead_radius(pad).min(0.35));
    }
    Some(())
}

fn screw(builder: &mut Builder, at: V2f, radius: f32, z: f32) {
    builder.revolve(palette::BRASS, &Frame::at(at_height(at, 0.0)), &[[radius, z], [radius, z + 0.5], [radius * 0.85, z + 0.65]], 28);
    builder.boxed(palette::CAVITY, &Frame::rotated(at_height(at, 0.0), 0.8), [-radius * 0.82, -radius * 0.17, z + 0.65], [radius * 0.82, radius * 0.17, z + 0.665]);
}

pub fn terminal_block(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let body = local.body()?;
    let tall = or_estimate(builder, name.labelled("H"), (body.width().min(body.height()) * 1.3).clamp(8.0, 18.0));
    let pads: Vec<&LocalPad> = local.electrical().filter(|pad| pad.through_hole).collect();
    if pads.is_empty() {
        return None;
    }
    let along_x = body.width() >= body.height();
    builder.body(palette::PLASTIC_GREEN, &Frame::IDENTITY, body.center(), body.size(), [0.05, tall * 0.62], 0.3, 0.2);
    let [cx, cy] = body.center();
    let upper = if along_x { [body.width(), body.height() * 0.66] } else { [body.width() * 0.66, body.height()] };
    builder.body(palette::PLASTIC_GREEN, &Frame::IDENTITY, [cx, cy], upper, [tall * 0.62, tall], 0.3, 0.25);
    let radius = ((if along_x { body.width() } else { body.height() }) / pads.len() as f32 * 0.3).clamp(0.8, 2.0);
    for pad in &pads {
        let at = if along_x { [pad.at[0], cy] } else { [cx, pad.at[1]] };
        builder.revolve(palette::STEEL, &Frame::at(at_height(at, 0.0)), &[[radius, tall], [radius, tall + 0.25], [radius * 0.8, tall + 0.4]], 28);
        builder.boxed(palette::CAVITY, &Frame::rotated(at_height(at, 0.0), 0.6), [-radius * 0.85, -radius * 0.14, tall + 0.4], [radius * 0.85, radius * 0.14, tall + 0.415]);
        let face = if along_x {
            Frame { origin: [at[0], body.min[1] - 0.012, tall * 0.32], x: [1.0, 0.0, 0.0], y: [0.0, 0.0, 1.0], z: [0.0, -1.0, 0.0] }
        } else {
            Frame { origin: [body.max[0] + 0.012, at[1], tall * 0.32], x: [0.0, 1.0, 0.0], y: [0.0, 0.0, 1.0], z: [1.0, 0.0, 0.0] }
        };
        builder.flat(palette::CAVITY, &face, &triangulate(&rounded_rect(radius * 1.5, tall * 0.3, 0.3, 4)), 0.0);
        leg(builder, local, at_height(pad.at, 0.4), pad.at, lead_radius(pad));
    }
    Some(())
}

pub fn module(builder: &mut Builder, local: &Local) -> Option<()> {
    builder.estimate();
    let body = local.body()?;
    let [w, h] = body.size();
    let lift = if w.max(h) > 40.0 { 4.0 } else { 0.05 };
    builder.body(palette::MODULE_BOARD, &Frame::IDENTITY, body.center(), body.size(), [lift, lift + 1.2], 1.0f32.min(w.min(h) * 0.05), 0.05);
    let shield = [w * 0.62, h * 0.62];
    builder.body(palette::STEEL, &Frame::IDENTITY, body.center(), shield, [lift + 1.2, lift + 3.2], 0.8f32.min(shield[0].min(shield[1]) * 0.1), 0.2);
    let inner = Rect { min: [body.center()[0] - shield[0] / 2.0, body.center()[1] - shield[1] / 2.0], max: [body.center()[0] + shield[0] / 2.0, body.center()[1] + shield[1] / 2.0] };
    body_label(builder, local, palette::PLASTIC_DARK, inner, lift + 3.21, 0.12);
    if lift > 1.0 {
        for pad in local.pads.iter().filter(|pad| pad.drill_diameter() > 2.0) {
            builder.revolve(palette::BRASS, &Frame::at(at_height(pad.at, 0.0)), &[[2.4, 0.0], [2.4, lift]], 24);
        }
    }
    metal_pads(builder, local, body, 0.8);
    Some(())
}

pub fn block(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let body = local.body()?;
    let [w, h] = body.size();
    if w < 0.35 || h < 0.25 || distance(body.min, body.max) < 0.5 {
        return None;
    }
    let through = local.electrical().any(|pad| pad.through_hole) && !local.electrical().any(|pad| !pad.through_hole);
    let known = name.labelled("H").or_else(|| name.height()).filter(|value| *value > 0.2 && *value < 40.0);
    let tall = or_estimate(builder, known, if through { w.min(h).clamp(3.0, 16.0) } else { (w.min(h) * 0.6).clamp(1.0, 8.0) });
    builder.body(palette::PLASTIC_DARK, &Frame::IDENTITY, body.center(), body.size(), [if through { 0.05 } else { 0.06 }, tall], (w.min(h) * 0.08).min(0.8), (tall * 0.12).min(0.35));
    metal_pads(builder, local, body, tall);
    let contacts: Vec<&LocalPad> = local.electrical().filter(|pad| pad.through_hole && body.inflated(-0.3).holds(pad.at)).collect();
    if through && contacts.len() >= 8 {
        for pad in &contacts {
            builder.boxed(palette::CAVITY, &Frame::IDENTITY, [pad.at[0] - 0.55, pad.at[1] - 0.4, tall], [pad.at[0] + 0.55, pad.at[1] + 0.4, tall + 0.012]);
            builder.boxed(palette::TIN, &Frame::IDENTITY, [pad.at[0] - 0.4, pad.at[1] - 0.1, tall + 0.012], [pad.at[0] + 0.4, pad.at[1] + 0.1, tall + 0.022]);
        }
        let rows = Rect::around(contacts.iter().map(|pad| pad.at))?;
        let gap = if rows.width() < rows.height() { Rect { min: [rows.min[0] + 1.2, rows.min[1]], max: [rows.max[0] - 1.2, rows.max[1]] } } else { Rect { min: [rows.min[0], rows.min[1] + 1.2], max: [rows.max[0], rows.max[1] - 1.2] } };
        if gap.width() > 2.0 && gap.height() > 2.0 {
            body_label(builder, local, palette::MARKING, gap, tall + 0.009, 0.18);
        }
        return Some(());
    }
    super::leaded::dimple(builder, local, body, tall);
    body_label(builder, local, palette::MARKING, body.inflated(-0.2), tall + 0.009, 0.18);
    Some(())
}

fn boxed_part(builder: &mut Builder, local: &Local, finish: Finish, body: Rect, tall: f32) {
    let [w, h] = body.size();
    builder.body(finish, &Frame::IDENTITY, body.center(), body.size(), [0.1, tall], (w.min(h) * 0.06).min(0.8), (tall * 0.08).min(0.5));
    body_label(builder, local, palette::MARKING, body.inflated(-0.3), tall + 0.009, 0.16);
    metal_pads(builder, local, body, tall.min(1.0));
}

pub fn relay(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    const RELAYS: [(&str, f32); 11] = [("ryii", 12.3), ("g5le", 19.1), ("sanyou_srd", 15.6), ("songle", 15.6), ("schrack-rt1", 15.7), ("g5v-2", 11.5), ("g6k", 5.8), ("frt5", 4.9), ("jw2", 20.0), ("finder_36", 15.5), ("finder_40", 25.0)];
    let body = local.body()?;
    let through = local.electrical().any(|pad| pad.through_hole);
    let tall = or_estimate(builder, listed(name, &RELAYS), if through { 20.0 } else { 10.5 });
    boxed_part(builder, local, palette::PLASTIC_BLUE, body, tall);
    Some(())
}

pub fn power_module(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    const CONVERTERS: [(&str, f32); 10] = [("artesyn_ata", 8.25), ("tmr-1sm", 8.55), ("traco_tmr", 11.1), ("tsr-1", 10.4), ("r-78e", 10.5), ("oki-78sr_vertical", 16.5), ("oki-78sr_horizontal", 8.6), ("nmaxxxxdc", 6.9), ("nmaxxxxsc", 10.1), ("irm-03", 16.1)];
    let body = local.body()?;
    let through = local.electrical().any(|pad| pad.through_hole);
    let mains = name.has("acdc") || name.has("ac-dc") || local.library.eq_ignore_ascii_case("Converter_ACDC");
    let tall = or_estimate(builder, listed(name, &CONVERTERS), match (mains, through) {
        (true, _) => 25.0,
        (false, true) => 17.0,
        (false, false) => 12.0,
    });
    boxed_part(builder, local, palette::PLASTIC_BLACK, body, tall);
    Some(())
}

pub fn buzzer(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let body = local.body()?;
    let diameter = name.disc().map(|(diameter, _)| diameter).or_else(|| name.labelled("D")).unwrap_or_else(|| body.width().min(body.height()));
    let tall = or_estimate(builder, name.labelled("H").or_else(|| name.disc().map(|(_, height)| height)), 10.0);
    let radius = diameter.clamp(2.0, 50.0) / 2.0;
    let [centre_x, centre_y] = body.center();
    let frame = Frame::at([centre_x, centre_y, 0.0]);
    builder.revolve(palette::PLASTIC_BLACK, &frame, &[[radius - 0.2, 0.05], [radius, 0.25], [radius, tall - 0.3], [radius - 0.3, tall]], 40);
    builder.flat(palette::CAVITY, &frame, &triangulate(&circle(radius * 0.16, 20)), tall + 0.008);
    for pad in local.electrical().filter(|pad| pad.through_hole) {
        leg(builder, local, at_height(pad.at, 0.4), pad.at, lead_radius(pad).min(0.4));
    }
    metal_pads(builder, local, body, 0.8);
    Some(())
}
