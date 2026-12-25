use super::axial::Axial;
use super::chips::{distance, Chip};
use super::classify::Package;
use super::leaded::side_of;
use super::local::{Local, LocalPad, Rect};

const PITCHES: [f32; 3] = [2.54, 2.0, 1.27];
const CHIP_PAD: f32 = 3.5;
const CHIP_SPAN: f32 = 7.0;

pub fn has_shell(local: &Local) -> bool {
    local.pads.iter().any(|pad| !pad.plated || pad.through_hole)
}

fn distinct(values: impl Iterator<Item = f32>) -> Vec<f32> {
    let mut values: Vec<f32> = values.collect();
    values.sort_by(f32::total_cmp);
    values.dedup_by(|a, b| (*a - *b).abs() < 0.1);
    values
}

struct Grid {
    pitch: f32,
    columns: usize,
    rows: usize,
}

fn through_grid(pads: &[&LocalPad]) -> Option<Grid> {
    if pads.len() < 2 {
        return None;
    }
    let bounds = Rect::around(pads.iter().map(|pad| pad.at))?;
    let along = usize::from(bounds.height() > bounds.width());
    let columns = distinct(pads.iter().map(|pad| pad.at[along]));
    let rows = distinct(pads.iter().map(|pad| pad.at[1 - along]));
    let pitch = columns.array_windows().map(|&[a, b]| b - a).next()?;
    let pitch = PITCHES.into_iter().find(|standard| (pitch - standard).abs() < 0.04)?;
    let even = |values: &[f32]| values.array_windows().all(|&[a, b]| (b - a - pitch).abs() < 0.04);
    (rows.len() <= 2 && even(&columns) && even(&rows) && pads.len() == columns.len() * rows.len()).then_some(Grid { pitch, columns: columns.len(), rows: rows.len() })
}

pub fn header_pitch(local: &Local) -> Option<f32> {
    let pads: Vec<&LocalPad> = local.electrical().collect();
    if pads.iter().any(|pad| !pad.through_hole) {
        return None;
    }
    through_grid(&pads).map(|grid| grid.pitch)
}

fn is_plain_header(local: &Local) -> bool {
    let pads: Vec<&LocalPad> = local.electrical().collect();
    if pads.iter().any(|pad| !pad.through_hole) {
        return false;
    }
    let (Some(grid), Some(body)) = (through_grid(&pads), local.fab.or(local.courtyard)) else { return false };
    let (long, short) = (body.width().max(body.height()), body.width().min(body.height()));
    let (columns, rows) = (grid.columns as f32 * grid.pitch, grid.rows as f32 * grid.pitch);
    long <= columns.max(rows) + 1.3 && short <= columns.min(rows) + 1.3
}

fn is_to220(local: &Local) -> bool {
    let pads: Vec<&LocalPad> = local.electrical().collect();
    let Some(body) = local.body() else { return false };
    let (long, short) = (body.width().max(body.height()), body.width().min(body.height()));
    (2..=3).contains(&pads.len()) && pads.iter().all(|pad| pad.through_hole) && (9.4..=11.2).contains(&long) && (3.8..=5.6).contains(&short)
}

fn is_dual_inline(local: &Local) -> bool {
    let pads: Vec<&LocalPad> = local.electrical().collect();
    if pads.len() < 8 || pads.len() % 2 != 0 || pads.iter().any(|pad| !pad.through_hole) {
        return false;
    }
    let Some(bounds) = Rect::around(pads.iter().map(|pad| pad.at)) else { return false };
    let across = usize::from(bounds.height() <= bounds.width());
    let rows = distinct(pads.iter().map(|pad| pad.at[across]));
    let positions = distinct(pads.iter().map(|pad| pad.at[1 - across]));
    rows.len() == 2 && [7.62f32, 10.16, 15.24].iter().any(|spacing| (rows[1] - rows[0] - spacing).abs() < 0.1) && positions.len() == pads.len() / 2 && positions.array_windows().all(|&[a, b]| (b - a - 2.54).abs() < 0.04)
}

fn surface_package(local: &Local) -> Option<Package> {
    let body = local.fab.or(local.courtyard)?;
    let pads: Vec<&LocalPad> = local.electrical().collect();
    if pads.len() < 3 || pads.iter().any(|pad| pad.through_hole) {
        return None;
    }
    let (mut outside, mut touching, mut sides) = (0usize, 0usize, Vec::new());
    for pad in &pads {
        let Some(side) = side_of(pad, body) else { continue };
        if (side.inner + side.outer) / 2.0 > side.edge {
            outside += 1;
        } else {
            touching += 1;
        }
        if !sides.contains(&side.outward.map(|v| v as i8)) {
            sides.push(side.outward.map(|v| v as i8));
        }
    }
    let inside = pads.len() - outside - touching;
    if sides.len() >= 2 && outside >= pads.len() - 1 {
        Some(Package::SmallOutline)
    } else if pads.len() >= 6 && sides.len() >= 2 && touching >= pads.len() - 2 {
        Some(Package::LeadlessPackage)
    } else if pads.len() >= 16 && inside * 2 > pads.len() && pads.iter().all(|pad| (pad.size()[0] - pad.size()[1]).abs() < 0.05) {
        Some(Package::BallGrid)
    } else {
        None
    }
}

fn is_chip_sized(first: &LocalPad, second: &LocalPad) -> bool {
    let (a, b) = (first.center(), second.center());
    let along = usize::from((b[1] - a[1]).abs() > (b[0] - a[0]).abs());
    distance(a, b) <= CHIP_SPAN && [first, second].iter().all(|pad| pad.size()[0].max(pad.size()[1]) <= CHIP_PAD && pad.size()[along] <= pad.size()[1 - along] * 1.8)
}

fn is_square(body: Rect) -> bool {
    body.width().min(body.height()) > body.width().max(body.height()) * 0.8
}

fn two_pads(local: &Local, prefix: &str, first: &LocalPad, second: &LocalPad) -> Option<Package> {
    let through = match (first.through_hole, second.through_hole) {
        (true, true) => true,
        (false, false) => false,
        _ => return None,
    };
    let lamp = matches!(prefix, "LED" | "DS") || prefix == "D" && [&local.value, &local.item].iter().any(|text| text.to_ascii_lowercase().contains("led"));
    if lamp {
        return Some(match (through, is_chip_sized(first, second)) {
            (true, _) => Package::ThroughLed,
            (false, true) => Package::Chip(Chip::Led),
            (false, false) => Package::SurfaceLed,
        });
    }
    let body = local.body()?;
    let pitch = distance(first.at, second.at);
    let along = usize::from((second.at[1] - first.at[1]).abs() > (second.at[0] - first.at[0]).abs());
    let lies_between = local.fab.is_none_or(|fab| fab.size()[along] <= pitch + 0.5);
    let can = is_square(body) && body.width() > pitch + 1.0;
    match (prefix, through) {
        ("R", false) => is_chip_sized(first, second).then_some(Package::Chip(Chip::Resistor)),
        ("C", false) if is_chip_sized(first, second) => Some(Package::Chip(Chip::Capacitor)),
        ("C" | "CP", false) => is_square(body).then_some(Package::SurfaceElectrolytic),
        ("L", false) => Some(Package::PowerInductor),
        ("FB", false) => is_chip_sized(first, second).then_some(Package::Chip(Chip::Bead)),
        ("D", false) => Some(Package::Diode),
        ("R", true) => lies_between.then_some(Package::Axial(Axial::Resistor)),
        ("C" | "CP", true) => Some(if can { Package::Electrolytic } else { Package::DiscCapacitor }),
        ("D", true) if lies_between => Some(Package::Axial(Axial::PlasticDiode)),
        ("D", true) => can.then_some(Package::ThroughLed),
        _ => None,
    }
}

pub fn guess(local: &Local) -> Option<Package> {
    let prefix: String = local.reference.chars().take_while(char::is_ascii_alphabetic).collect::<String>().to_ascii_uppercase();
    let prefix = prefix.as_str();
    let electrical: Vec<&LocalPad> = local.electrical().collect();
    let through = electrical.iter().all(|pad| pad.through_hole);
    if matches!(prefix, "RV" | "VR" | "POT") && through && electrical.len() >= 3 {
        return Some(Package::Trimmer);
    }
    if matches!(prefix, "J" | "P" | "CN" | "CON" | "JP" | "X") && is_plain_header(local) {
        return Some(Package::PinHeader);
    }
    if matches!(prefix, "Q" | "U" | "IC" | "VR" | "D") && is_to220(local) {
        return Some(Package::To220 { horizontal: false });
    }
    if matches!(prefix, "U" | "IC") && is_dual_inline(local) {
        return Some(Package::DualInline);
    }
    if matches!(prefix, "U" | "IC" | "Q") {
        if let Some(package) = surface_package(local) {
            return Some(package);
        }
    }
    let [first, second] = electrical[..] else { return None };
    two_pads(local, prefix, first, second)
}
