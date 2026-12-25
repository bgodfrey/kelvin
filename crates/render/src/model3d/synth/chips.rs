use super::local::{Local, LocalPad};
use super::marking::{print, shown};
use super::mesh::{Builder, Frame, V2f};
use super::names::{resistor_code, Name};
use super::palette::{self, Finish};

pub struct Axis {
    pub frame: Frame,
    pub length: f32,
    pub width: f32,
    pub pad_reach: f32,
}

pub fn two_pin_axis(local: &Local, name: &Name<'_>) -> Option<Axis> {
    let pads: Vec<&LocalPad> = local.electrical().collect();
    let first = local.pin_one()?;
    let far = pads
        .iter()
        .map(|pad| (distance(pad.center(), first.center()), *pad))
        .max_by(|a, b| a.0.total_cmp(&b.0))?;
    if far.0 < 0.05 {
        return None;
    }
    let (a, b) = (first.center(), far.1.center());
    let angle = (b[1] - a[1]).atan2(b[0] - a[0]);
    let body = local.body()?;
    let [centre_x, centre_y] = if local.fab.is_some() { body.center() } else { [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0] };
    let along_x = angle.cos().abs() >= angle.sin().abs();
    let (mut length, mut width) = if along_x { (body.width(), body.height()) } else { (body.height(), body.width()) };
    if let Some((metric_length, metric_width)) = name.metric_chip().or_else(|| name.imperial_chip()) {
        (length, width) = (metric_length, metric_width);
    } else if local.fab.is_none() {
        length = far.0 * 0.85;
        width = if along_x { first.size()[1] } else { first.size()[0] } * 0.85;
    }
    Some(Axis { frame: Frame::rotated([centre_x, centre_y, 0.0], angle), length, width, pad_reach: far.0 })
}

pub fn distance([ax, ay]: V2f, [bx, by]: V2f) -> f32 {
    ((ax - bx).powi(2) + (ay - by).powi(2)).sqrt()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Chip {
    Resistor,
    Capacitor,
    Inductor,
    Bead,
    Led,
}

fn default_height(chip: Chip, length: f32, width: f32) -> f32 {
    let resistor = [(0.5, 0.13), (0.7, 0.23), (1.1, 0.35), (1.7, 0.45), (2.1, 0.5), (3.3, 0.55), (4.6, 0.6), (9.0, 0.6)];
    let ceramic = [(0.5, 0.2), (0.7, 0.3), (1.1, 0.5), (1.7, 0.8), (2.1, 1.25), (3.3, if width > 2.0 { 2.5 } else { 1.6 }), (4.6, 2.5), (9.0, 2.9)];
    let lamp = [(0.7, 0.2), (1.1, 0.5), (9.0, 1.1)];
    let table: &[(f32, f32)] = match chip {
        Chip::Resistor => &resistor,
        Chip::Led => &lamp,
        _ => &ceramic,
    };
    table.iter().find(|(limit, _)| length <= *limit).or(table.last()).map_or(1.0, |(_, height)| *height)
}

pub fn lens_for(name: &Name<'_>, value: &str) -> Finish {
    let value = value.to_ascii_lowercase();
    let coded = |codes: &[&str]| name.tokens().skip(1).any(|token| codes.iter().any(|code| token.eq_ignore_ascii_case(code)));
    let said = |words: &[&str]| words.iter().any(|word| value.contains(word) || name.lower.contains(word));
    if said(&["green", "grn"]) || coded(&["G"]) {
        palette::LENS_GREEN
    } else if said(&["blue", "blu"]) || coded(&["B"]) {
        palette::LENS_BLUE
    } else if said(&["yellow", "yel", "amber"]) || coded(&["Y"]) {
        palette::LENS_YELLOW
    } else if said(&["orange"]) || coded(&["O"]) {
        palette::LENS_ORANGE
    } else if said(&["white", "wht"]) || coded(&["W"]) {
        palette::LENS_CLEAR
    } else {
        palette::LENS_RED
    }
}

pub fn chip(builder: &mut Builder, local: &Local, name: &Name<'_>, chip: Chip) -> Option<()> {
    let axis = two_pin_axis(local, name)?;
    let (length, width, frame) = (axis.length, axis.width, axis.frame);
    if name.height().is_none() && name.metric_chip().or_else(|| name.imperial_chip()).is_none() {
        builder.estimate();
    }
    let height = name.height().unwrap_or_else(|| default_height(chip, length.max(width), length.min(width)));
    let (hl, hw) = (length / 2.0, width / 2.0);
    let cap = (length * if chip == Chip::Resistor { 0.18 } else { 0.22 }).clamp(0.08, 0.7);
    let proud = 0.012;
    match chip {
        Chip::Resistor => {
            builder.boxed(palette::ALUMINA, &frame, [-hl + cap, -hw, 0.0], [hl - cap, hw, height * 0.86]);
            builder.boxed(palette::GLASS_BLACK, &frame, [-hl + cap + 0.004, -hw * 0.94, height * 0.86], [hl - cap - 0.004, hw * 0.94, height]);
            for side in [-1.0f32, 1.0] {
                end_cap(builder, &frame, side, [hl, hw + proud, height * 0.93], cap);
            }
            if length >= 1.5
                && let Some(code) = resistor_code(&local.value)
            {
                print(builder, palette::MARKING, &frame, [0.0, 0.0, height + 0.008], &code, width * 0.48, [(length - 2.0 * cap) * 0.86, width * 0.7]);
            }
        }
        Chip::Capacitor | Chip::Inductor | Chip::Bead => {
            let body = match chip {
                Chip::Capacitor => palette::CERAMIC_TAN,
                Chip::Inductor => palette::CERAMIC_GREY,
                _ => palette::FERRITE,
            };
            builder.boxed(body, &frame, [-hl + cap, -hw * 0.97, proud], [hl - cap, hw * 0.97, height - proud]);
            for side in [-1.0f32, 1.0] {
                end_cap(builder, &frame, side, [hl, hw, height], cap);
            }
        }
        Chip::Led => {
            let base = height * 0.42;
            builder.boxed(palette::LED_BASE, &frame, [-hl + cap, -hw, 0.0], [hl - cap, hw, base]);
            for side in [-1.0f32, 1.0] {
                end_cap(builder, &frame, side, [hl, hw + proud, base + proud], cap);
            }
            let lens = lens_for(name, &local.value);
            builder.body(lens, &frame, [0.0, 0.0], [(length - 2.0 * cap) * 0.98, width * 0.86], [base, height], width * 0.22, height * 0.22);
            builder.boxed(palette::BAND_GREEN, &frame, [-hl + cap * 0.35, -hw * 0.55, base + proud], [-hl + cap * 0.75, hw * 0.55, base + proud + 0.008]);
        }
    }
    Some(())
}

fn end_cap(builder: &mut Builder, frame: &Frame, side: f32, outer: [f32; 3], cap: f32) {
    let [half_length, half_width, height] = outer;
    let (near, far) = (side * (half_length - cap), side * half_length);
    let centre = [(near + far) / 2.0, 0.0];
    builder.body(palette::TIN, frame, centre, [cap, half_width * 2.0], [0.0, height], cap * 0.12, (height * 0.12).min(0.06));
}

pub fn tantalum(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let axis = two_pin_axis(local, name)?;
    let eia = name.tokens().find_map(|token| {
        let (l, w) = token.strip_prefix("EIA-")?.split_once('-')?;
        Some((l.get(..2)?.parse::<f32>().ok()? / 10.0, l.get(2..)?.parse::<f32>().ok()? / 10.0, w.parse::<f32>().ok()? / 10.0))
    });
    let (length, width, height) = eia.unwrap_or_else(|| {
        builder.estimate();
        (axis.length, axis.width, (axis.width * 0.65).clamp(1.0, 3.0))
    });
    let frame = axis.frame;
    let (hl, hw) = (length / 2.0, width / 2.0);
    builder.body(palette::TANTALUM, &frame, [0.0, 0.0], [length - 0.16, width], [0.1, height], 0.12, 0.16);
    for side in [-1.0f32, 1.0] {
        builder.boxed(palette::TIN, &frame, [side * hl - 0.08, -hw * 0.55, 0.0], [side * hl + 0.08, hw * 0.55, height * 0.45]);
        builder.boxed(palette::TIN, &frame, [side * (hl - 0.45) - 0.4, -hw * 0.55, 0.0], [side * (hl - 0.45) + 0.4, hw * 0.55, 0.099]);
    }
    builder.boxed(palette::TANTALUM_BAND, &frame, [-hl + 0.24, -hw * 0.82, height], [-hl + 0.24 + length * 0.12, hw * 0.82, height + 0.01]);
    let text = shown(&local.value);
    print(builder, palette::TANTALUM_BAND, &frame, [length * 0.1, 0.0, height + 0.012], &text, width * 0.34, [length * 0.58, width * 0.62]);
    Some(())
}

pub fn diode(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let axis = two_pin_axis(local, name)?;
    let (length, width, frame) = (axis.length, axis.width, axis.frame);
    let standard = [("smc", 2.35), ("smb", 2.3), ("sma", 2.25), ("sod-123", 1.25), ("sod123", 1.25), ("sod-128", 1.05), ("523", 0.65), ("723", 0.65), ("923", 0.4), ("323", 1.1)];
    let known = name.height().or_else(|| standard.iter().find(|(code, _)| name.has(code)).map(|(_, height)| *height));
    let height = known.unwrap_or_else(|| {
        builder.estimate();
        (width * 0.7).clamp(0.65, 2.5)
    });
    let flat = height <= 0.65;
    let standoff = if flat { 0.02 } else { 0.08 };
    let (hl, hw) = (length / 2.0, width / 2.0);
    builder.body(palette::DIODE_BLACK, &frame, [0.0, 0.0], [length, width], [standoff, height], 0.08, height * 0.14);
    builder.boxed(palette::SLEEVE_STRIPE, &frame, [-hl + length * 0.14, -hw * 0.84, height], [-hl + length * 0.28, hw * 0.84, height + 0.009]);
    let pads: Vec<_> = local.electrical().collect();
    let pad_length = pads.first().map_or(0.6, |pad| pad.size()[0].min(pad.size()[1]).min(pad.size()[0].max(pad.size()[1])));
    let reach = (axis.pad_reach / 2.0 + pad_length * 0.18).max(hl + 0.12);
    let lead_width = (width * 0.55).min(pads.first().map_or(width, |pad| pad.size()[0].max(pad.size()[1]) * 0.85));
    let thickness = if flat { 0.1 } else { 0.18 };
    let j_lead = name.has("sma") || name.has("smb") || name.has("smc");
    for side in [-1.0f32, 1.0] {
        let lead_frame = Frame { origin: frame.origin, x: frame.x.map(|v| v * side), y: [0.0, 0.0, 1.0], z: frame.y.map(|v| -v * side) };
        if flat {
            builder.ribbon(palette::TIN, &lead_frame, &[[hl - 0.05, thickness / 2.0], [reach, thickness / 2.0]], thickness, lead_width);
        } else if j_lead {
            let top = height * 0.46;
            let tip = hl + 0.12;
            builder.ribbon(palette::TIN, &lead_frame, &[[hl - 0.05, top], [tip, top], [tip, thickness / 2.0], [tip - 0.95, thickness / 2.0]], thickness, lead_width * 1.15);
        } else {
            let top = height * 0.42;
            let bend = hl + (reach - hl) * 0.35;
            let foot = hl + (reach - hl) * 0.6;
            builder.ribbon(palette::TIN, &lead_frame, &[[hl - 0.05, top], [bend, top], [foot, thickness / 2.0], [reach, thickness / 2.0]], thickness, lead_width);
        }
    }
    Some(())
}

fn coded_height(name: &Name<'_>, size: f32) -> Option<f32> {
    name.text.as_bytes().windows(4).filter(|digits| digits.iter().all(u8::is_ascii_digit)).find_map(|digits| {
        let pair = |at: usize| f32::from((digits[at] - b'0') * 10 + (digits[at + 1] - b'0')) / 10.0;
        let (footprint, height) = (pair(0), pair(2));
        ((footprint - size).abs() < 1.6 && height >= 0.8).then_some(height)
    })
}

pub fn power_inductor(builder: &mut Builder, local: &Local, name: &Name<'_>) -> Option<()> {
    let body = local.body()?;
    let [w, h] = body.size();
    let [cx, cy] = body.center();
    let coded = coded_height(name, w.max(h));
    let height = name.height().or(coded).filter(|value| *value > 0.4 && *value < 12.0).unwrap_or_else(|| {
        builder.estimate();
        (w.min(h) * 0.7).clamp(1.0, 7.0)
    });
    builder.body(palette::INDUCTOR, &Frame::IDENTITY, [cx, cy], [w, h], [0.08, height], w.min(h) * 0.2, height * 0.12);
    for pad in local.electrical() {
        let area = pad.area;
        let low = [area.min[0].max(body.min[0] - 0.15), area.min[1].max(body.min[1] - 0.15), 0.0];
        let high = [area.max[0].min(body.max[0] + 0.15), area.max[1].min(body.max[1] + 0.15), 0.2];
        builder.boxed(palette::TIN, &Frame::IDENTITY, low, high);
    }
    let text = shown(&local.value);
    print(builder, palette::MARKING, &Frame::IDENTITY, [cx, cy, height + 0.008], &text, w.min(h) * 0.24, [w * 0.76, h * 0.5]);
    Some(())
}
