use super::axial::{lead_radius, leg};
use super::chips::{distance, lens_for, two_pin_axis};
use super::local::{Local, LocalPad, Rect};
use super::marking::{print, shown};
use super::mesh::{at_height, circle, counter_clockwise, triangulate, Builder, Frame, V2f};
use super::names::Name;
use super::palette;

fn pair<'a>(local: &'a Local) -> Option<(&'a LocalPad, &'a LocalPad)> {
    let first = local.pin_one()?;
    let second = local.electrical().max_by(|a, b| distance(a.at, first.at).total_cmp(&distance(b.at, first.at)))?;
    (distance(first.at, second.at) > 0.1).then_some((first, second))
}

fn centre_of(local: &Local) -> Option<V2f> {
    if let Some(fab) = local.fab {
        return Some(fab.center());
    }
    let (a, b) = pair(local)?;
    Some([(a.at[0] + b.at[0]) / 2.0, (a.at[1] + b.at[1]) / 2.0])
}

pub fn electrolytic_can(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let (positive, negative) = pair(local)?;
    let [centre_x, centre_y] = centre_of(local)?;
    let diameter = name.labelled("D").or_else(|| local.fab.map(|fab| fab.width().max(fab.height()))).unwrap_or(6.3).clamp(3.0, 40.0);
    if name.labelled("H").is_none() {
        builder.estimate();
    }
    let tall = name.labelled("H").unwrap_or_else(|| match diameter {
        d if d <= 4.2 => 7.0,
        d if d <= 6.6 => 11.0,
        d if d <= 8.4 => 11.5,
        d if d <= 10.5 => 16.0,
        d if d <= 13.5 => 20.0,
        d if d <= 17.0 => 25.0,
        d => d * 1.8,
    });
    let radius = diameter / 2.0;
    let frame = Frame::at([centre_x, centre_y, 0.0]);
    let sleeve = if diameter >= 10.0 { palette::SLEEVE_BLACK } else { palette::SLEEVE_BLUE };
    builder.revolve(palette::RUBBER, &frame, &[[radius - 0.45, 0.02], [radius - 0.45, 0.55]], 36);
    let groove = 1.45f32.min(tall * 0.16);
    let profile = [
        [radius - 0.22, 0.3],
        [radius, 0.55],
        [radius, groove - 0.35],
        [radius - 0.28, groove],
        [radius, groove + 0.35],
        [radius, tall - 0.3],
        [radius - 0.1, tall - 0.08],
        [radius - 0.3, tall],
        [radius - 0.46, tall - 0.04],
    ];
    builder.revolve(sleeve, &frame, &profile, 40);
    builder.revolve(palette::ALUMINIUM, &frame, &[[radius - 0.46, tall - 0.3], [radius - 0.46, tall - 0.12], [radius - 0.6, tall - 0.1]], 40);
    let vent = radius * 0.62;
    let thin = (radius * 0.035).max(0.04);
    for turn in [0.5f32, 2.6, 4.5] {
        let slot = Frame::rotated([centre_x, centre_y, 0.0], turn);
        builder.boxed(palette::PLASTIC_DARK, &slot, [0.0, -thin / 2.0, tall - 0.11], [vent, thin / 2.0, tall - 0.085]);
    }
    let toward = (negative.at[1] - positive.at[1]).atan2(negative.at[0] - positive.at[0]);
    let half = 0.52;
    builder.arc_shell(palette::SLEEVE_STRIPE, &frame, radius + 0.012, groove + 0.4, tall - 0.34, toward - half, toward + half, 14);
    for step in 1..4 {
        let at = groove + (tall - groove) * step as f32 / 4.0;
        builder.arc_shell(palette::SLEEVE_BLACK, &frame, radius + 0.022, at - 0.16, at + 0.16, toward - 0.17, toward + 0.17, 6);
    }
    let wire = lead_radius(positive).min(0.4);
    for pad in [positive, negative] {
        leg(builder, local, at_height(pad.at, 0.6), pad.at, wire);
    }
    Some(())
}

pub fn surface_electrolytic(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let (positive, negative) = pair(local)?;
    let body = local.body()?;
    let measured = name.tokens().find_map(|token| {
        let (d, h) = token.split_once('x')?;
        Some((d.parse::<f32>().ok()?, h.parse::<f32>().ok()?))
    });
    let side = body.width().min(body.height());
    let (diameter, tall) = measured.unwrap_or_else(|| {
        builder.estimate();
        (side * 0.95, side * 1.25)
    });
    let centre = body.center();
    let angle = (negative.at[1] - positive.at[1]).atan2(negative.at[0] - positive.at[0]);
    let frame = Frame::rotated(at_height(centre, 0.0), angle);
    let half = (diameter + 0.3) / 2.0;
    let cut = half * 0.42;
    let base = vec![[-half + cut, -half], [half, -half], [half, half], [-half + cut, half], [-half, half - cut], [-half, -half + cut]];
    builder.loft(palette::PLASTIC_BLACK, &frame, &[(base.clone(), 0.12), (base, 1.1)], true, true);
    let radius = diameter / 2.0;
    let can = Frame::at(at_height(centre, 0.0));
    builder.revolve(palette::ALUMINIUM, &can, &[[radius, 1.0], [radius, tall - 0.35], [radius - 0.12, tall - 0.12], [radius - 0.35, tall]], 40);
    let mark: Vec<V2f> = (0..=20)
        .map(|i| {
            let a = -1.05 + 2.1 * i as f32 / 20.0;
            [a.cos() * (radius - 0.37), a.sin() * (radius - 0.37)]
        })
        .collect();
    builder.flat(palette::SLEEVE_BLACK, &frame, &triangulate(&counter_clockwise(&mark)), tall + 0.008);
    let text = shown(&local.value);
    let level = Frame::at(at_height(centre, 0.0));
    print(builder, palette::SLEEVE_BLACK, &level, [-radius * 0.22, 0.0, tall + 0.01], &text, radius * 0.36, [radius * 1.05, radius * 0.5]);
    for (pad, sign) in [(positive, -1.0f32), (negative, 1.0)] {
        let reach = (distance(pad.at, centre) + pad.size()[0].max(pad.size()[1]) * 0.25).max(half + 0.3);
        builder.boxed(palette::TIN, &frame, [(sign * (half - 0.4)).min(sign * reach), -0.4, 0.0], [(sign * (half - 0.4)).max(sign * reach), 0.4, 0.28]);
    }
    Some(())
}

pub fn disc_capacitor(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let (first, second) = pair(local)?;
    if name.labelled("D").is_none() {
        builder.estimate();
    }
    let diameter = name.labelled("D").or_else(|| local.fab.map(|fab| fab.width().max(fab.height()))).unwrap_or(5.0).clamp(2.0, 30.0);
    let thickness = name.labelled("W").unwrap_or(diameter * 0.45).clamp(1.0, 12.0);
    let [centre_x, centre_y] = centre_of(local)?;
    let angle = (second.at[1] - first.at[1]).atan2(second.at[0] - first.at[0]);
    let (sine, cosine) = angle.sin_cos();
    let radius = diameter / 2.0;
    let height = radius + 1.1;
    let frame = Frame { origin: [centre_x, centre_y, height], x: [cosine, sine, 0.0], y: [0.0, 0.0, 1.0], z: [sine, -cosine, 0.0] };
    let half = thickness / 2.0;
    let profile = [[radius * 0.7, -half], [radius * 0.9, -half * 0.82], [radius, -half * 0.3], [radius, half * 0.3], [radius * 0.9, half * 0.82], [radius * 0.7, half]];
    builder.revolve(palette::DISC_ORANGE, &frame, &profile, 36);
    let text = shown(&local.value);
    print(builder, palette::BAND_BLACK, &frame, [0.0, 0.0, half + 0.012], &text, diameter * 0.2, [diameter * 0.62, diameter * 0.34]);
    let wire = lead_radius(first).min(0.35);
    for (pad, sign) in [(first, -1.0f32), (second, 1.0)] {
        let inner = (distance(first.at, second.at) / 2.0).min(radius * 0.55);
        let start = [centre_x + cosine * sign * inner, centre_y + sine * sign * inner, height - radius * 0.7];
        builder.tube(palette::TIN, &[start, at_height(pad.at, 0.45), at_height(pad.at, local.legs_reach())], wire, 10);
    }
    Some(())
}

pub fn box_capacitor(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let body = local.body()?;
    let height = name.labelled("H").unwrap_or_else(|| {
        builder.estimate();
        (body.width().min(body.height()) * 1.8).clamp(3.0, 20.0)
    });
    builder.body(palette::FILM_YELLOW, &Frame::IDENTITY, body.center(), body.size(), [0.25, height], 0.45, 0.35);
    let [cx, cy] = body.center();
    let upright = body.height() > body.width();
    let frame = Frame::rotated([cx, cy, 0.0], if upright { std::f32::consts::FRAC_PI_2 } else { 0.0 });
    let (long, short) = if upright { (body.height(), body.width()) } else { (body.width(), body.height()) };
    print(builder, palette::BAND_BLACK, &frame, [0.0, 0.0, height + 0.012], &shown(&local.value), short * 0.4, [long * 0.8, short * 0.6]);
    for pad in local.electrical().filter(|pad| pad.through_hole) {
        leg(builder, local, at_height(pad.at, 0.4), pad.at, lead_radius(pad).min(0.4));
    }
    Some(())
}

pub fn through_led(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let (cathode, anode) = pair(local)?;
    let [centre_x, centre_y] = [(cathode.at[0] + anode.at[0]) / 2.0, (cathode.at[1] + anode.at[1]) / 2.0];
    let diameter = name.labelled("D").or_else(|| name.leading_millimetres()).unwrap_or(5.0).clamp(1.5, 20.0);
    let radius = diameter / 2.0;
    let body_height = if diameter >= 4.5 { diameter + 3.6 } else { diameter + 2.2 };
    let (tall, lift) = match name.labelled("H") {
        Some(height) => (height, 0.0),
        None => {
            builder.estimate();
            let stock = [(3.5, 8.3), (5.5, 11.6), (8.5, 14.0), (30.0, 16.5)];
            let mounted = stock.iter().find(|(limit, _)| diameter <= *limit).map_or(body_height, |(_, top)| *top);
            (body_height, (mounted - body_height).max(0.0))
        }
    };
    let lens = lens_for(name, &local.value);
    let toward = (cathode.at[1] - anode.at[1]).atan2(cathode.at[0] - anode.at[0]);
    let flange = radius + 0.42;
    let flat = radius + 0.05;
    let outline: Vec<V2f> = circle(flange, 40)
        .into_iter()
        .map(|p| [p[0].min(flat), p[1]])
        .collect();
    let frame = Frame::rotated([centre_x, centre_y, lift], toward);
    builder.loft(lens, &frame, &[(outline.clone(), 0.05), (outline, 1.0)], true, true);
    let shoulder = tall - radius;
    let mut profile = vec![[radius, 0.98], [radius, shoulder]];
    for step in 1..=9 {
        let a = std::f32::consts::FRAC_PI_2 * step as f32 / 9.0;
        profile.push([radius * a.cos(), shoulder + radius * a.sin()]);
    }
    builder.revolve(lens, &Frame::at([centre_x, centre_y, lift]), &profile, 36);
    builder.boxed(palette::STEEL, &Frame::rotated([centre_x, centre_y, lift], toward), [-0.15, -0.22, 1.2], [radius * 0.55, 0.22, shoulder * 0.62]);
    let wire = 0.25;
    for pad in [cathode, anode] {
        leg(builder, local, at_height(pad.at, lift + 0.5), pad.at, wire);
    }
    Some(())
}

pub fn rectangular_led(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let body: Rect = local.body()?;
    let height = name.labelled("H").unwrap_or_else(|| {
        builder.estimate();
        7.0
    });
    builder.body(lens_for(name, &local.value), &Frame::IDENTITY, body.center(), body.size(), [0.1, height], 0.35, 0.3);
    for pad in local.electrical().filter(|pad| pad.through_hole) {
        leg(builder, local, at_height(pad.at, 0.4), pad.at, 0.25);
    }
    Some(())
}

pub fn chip_axis_led(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let axis = two_pin_axis(local, name)?;
    let height = name.height().unwrap_or_else(|| {
        builder.estimate();
        (axis.width * 0.7).clamp(0.6, 2.0)
    });
    builder.body(palette::LED_BASE, &axis.frame, [0.0, 0.0], [axis.length, axis.width], [0.0, height * 0.6], 0.15, 0.08);
    builder.body(lens_for(name, &local.value), &axis.frame, [0.0, 0.0], [axis.length * 0.62, axis.width * 0.78], [height * 0.6, height], 0.2, 0.12);
    for pad in local.electrical().filter(|pad| !pad.through_hole) {
        let area = pad.area.inflated(-0.08);
        builder.boxed(palette::TIN, &Frame::IDENTITY, at_height(area.min, 0.0), at_height(area.max, 0.12));
    }
    Some(())
}

pub fn drum_inductor(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let [centre_x, centre_y] = centre_of(local)?;
    let diameter = name.labelled("D").or_else(|| local.fab.map(|fab| fab.width().min(fab.height()))).unwrap_or(7.0).clamp(2.0, 30.0);
    let tall = name.labelled("H").unwrap_or_else(|| {
        builder.estimate();
        diameter * 1.1
    });
    let radius = diameter / 2.0;
    let frame = Frame::at([centre_x, centre_y, 0.0]);
    let flange = (tall * 0.18).max(0.4);
    builder.revolve(palette::FERRITE, &frame, &[[radius - 0.15, 0.1], [radius, 0.25], [radius, flange]], 36);
    builder.revolve(palette::COPPER, &frame, &[[radius * 0.82, flange], [radius * 0.9, tall * 0.35], [radius * 0.9, tall * 0.65], [radius * 0.82, tall - flange]], 36);
    builder.revolve(palette::FERRITE, &frame, &[[radius, tall - flange], [radius, tall - 0.15], [radius - 0.15, tall]], 36);
    print(builder, palette::MARKING, &frame, [0.0, 0.0, tall + 0.01], &shown(&local.value), radius * 0.36, [radius * 1.3, radius * 0.6]);
    for pad in local.electrical().filter(|pad| pad.through_hole) {
        leg(builder, local, at_height(pad.at, 0.4), pad.at, lead_radius(pad).min(0.4));
    }
    Some(())
}
