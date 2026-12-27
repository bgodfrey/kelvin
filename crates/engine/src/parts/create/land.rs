use serde::Deserialize;

use super::super::footprint::{FAB_WIDTH_MM, clip_silk, finish, dot_beside_pin_one, pin_one_dot, rectangle, segment, shape};
use super::super::{LIBRARY_NICKNAME, PartError, file_safe_name};
use super::ipc::{Density, Fillets, LeadKind, Range, Row, bga_pad, fillets, round_to, row};
use crate::core::land_paste;
use crate::geom::V2;
use crate::geom::point_shapes::PointShapes;
use crate::project::backup::sha256_hex;
use crate::import::easyeda::pcb_parser::smd_mask;
use crate::pcb::footprint::{Footprint, LibId};
use crate::pcb::item::Drawing;
use crate::pcb::layer::{B_CU, F_CU, F_FAB, F_MASK, F_PASTE, F_SILKS, Lset, PcbLayerId};
use crate::pcb::pad::{Pad, PadAttrib, PadProp};
use crate::pcb::text::FieldId;
use crate::pcb::padstack::{DrillShape, PadShape};
use crate::pcb::shape::{FillType, ShapeType};
use crate::pcb::polyline::LineChain;
use crate::pcb::units::mm_to_iu;
use crate::pcb::zone::Zone;

const SILK_WIDTH_MM: f64 = 0.12;
const SILK_OFFSET_MM: f64 = 0.11;
const EXPOSED_CLEARANCE_MM: f64 = 0.2;
const PASTE_CELL_MM: f64 = 1.5;
const PASTE_FILL: f64 = 0.806;
const VIA_ANNULUS_MM: f64 = 0.3;
const VIA_GAP_MM: f64 = 0.2;
const MOST_PADS: usize = 4096;
const MOST_MM: f64 = 500.0;
const CONNECTOR_COURTYARD_MM: f64 = 0.5;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum Package {
    Chip {
        length: Range,
        width: Range,
        terminal: Range,
        code: Option<String>,
        #[serde(default)]
        polarized: bool,
        #[serde(default)]
        density: Density,
    },
    Soic {
        family: Option<String>,
        pins: usize,
        pitch: f64,
        span: Option<Range>,
        body: [f64; 2],
        lead_length: Option<Range>,
        lead_width: Option<Range>,
        exposed_pad: Option<[f64; 2]>,
        thermal_vias: Option<(usize, usize, f64)>,
        land: Option<Land>,
        #[serde(default)]
        density: Density,
    },
    Sot {
        family: Option<String>,
        pins: usize,
        pitch: f64,
        span: Option<Range>,
        body: [f64; 2],
        lead_length: Option<Range>,
        lead_width: Option<Range>,
        land: Option<Land>,
        #[serde(default)]
        density: Density,
    },
    Qfp {
        family: Option<String>,
        pins: usize,
        pins_x: Option<usize>,
        pitch: f64,
        span: Range,
        span_y: Option<Range>,
        body: [f64; 2],
        lead_length: Range,
        lead_width: Range,
        exposed_pad: Option<[f64; 2]>,
        thermal_vias: Option<(usize, usize, f64)>,
        #[serde(default)]
        density: Density,
    },
    Qfn {
        family: Option<String>,
        pins: usize,
        pins_x: Option<usize>,
        pitch: f64,
        span: Range,
        span_y: Option<Range>,
        lead_length: Range,
        lead_width: Range,
        exposed_pad: Option<[f64; 2]>,
        thermal_vias: Option<(usize, usize, f64)>,
        #[serde(default)]
        density: Density,
    },
    Bga {
        rows: usize,
        columns: usize,
        pitch: f64,
        body: [f64; 2],
        ball: f64,
        pad: Option<f64>,
        #[serde(default)]
        depopulated: Vec<String>,
        #[serde(default)]
        density: Density,
    },
    Dip {
        pins: usize,
        pitch: f64,
        row_spacing: f64,
        body: [f64; 2],
        pad: [f64; 2],
        drill: f64,
    },
    Connector {
        rows: usize,
        columns: usize,
        pitch: f64,
        row_pitch: Option<f64>,
        body: [f64; 2],
        pad: [f64; 2],
        drill: Option<f64>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Land {
    pub pad: [f64; 2],
    pub spacing: f64,
}

fn bad(message: impl Into<String>) -> PartError {
    PartError::Spec(message.into())
}

fn number(value: f64) -> String {
    let text = format!("{value:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn checked(name: &str, range: Range) -> Result<Range, PartError> {
    if range.valid() && range.max <= MOST_MM { Ok(range) } else { Err(bad(format!("package.{name} must be a positive size or [min, max], min first, of at most {MOST_MM} mm"))) }
}

fn positive(name: &str, value: f64) -> Result<f64, PartError> {
    if (0.000001..=MOST_MM).contains(&value) { Ok(value) } else { Err(bad(format!("package.{name} must be a positive size of at most {MOST_MM} mm"))) }
}

fn both_positive(name: &str, [width, height]: [f64; 2]) -> Result<[f64; 2], PartError> {
    Ok([positive(name, width)?, positive(name, height)?])
}

fn spanned(count: usize, pitch: f64) -> Result<(), PartError> {
    if count.saturating_sub(1) as f64 * pitch <= MOST_MM {
        Ok(())
    } else {
        Err(bad(format!("the pads span more than {MOST_MM} mm; check package.pitch and the pad count")))
    }
}

fn point(x: f64, y: f64) -> V2 {
    V2::new(mm_to_iu(x), mm_to_iu(y))
}

fn pad(number: &str, at: (f64, f64), size: (f64, f64), kind: PadShape, layers: Lset) -> Pad {
    let mut pad = Pad::new(V2::default(), 2);
    pad.number = number.to_string();
    pad.pos = point(at.0, at.1);
    pad.set_attribute(PadAttrib::Smd);
    pad.padstack.layer_set = layers;
    pad.padstack.drill.size = V2::default();
    let props = &mut pad.padstack.copper_layer_mut(F_CU).shape;
    props.shape = kind;
    props.round_rect_radius_ratio = (0.25 / size.0.min(size.1)).min(0.25);
    pad.padstack.set_size(point(size.0, size.1), F_CU);
    pad
}

fn plate(pad: &mut Pad, drill: f64) {
    bore(pad, [drill, drill]);
}

fn bore(pad: &mut Pad, [w, h]: [f64; 2]) {
    pad.set_attribute(PadAttrib::Pth);
    pad.padstack.layer_set = Pad::pth_mask();
    pad.padstack.drill.size = point(w, h);
    pad.padstack.drill.shape = if w == h { DrillShape::Circle } else { DrillShape::Oblong };
}

fn lead_pad(number: usize, at: (f64, f64), size: (f64, f64)) -> Pad {
    pad(&number.to_string(), at, size, PadShape::RoundRect, smd_mask())
}

fn line(footprint: &mut Footprint, from: (f64, f64), to: (f64, f64), layer: crate::pcb::layer::PcbLayerId, width: f64) {
    footprint.drawings.push(Drawing::Shape(segment(point(from.0, from.1), point(to.0, to.1), layer, mm_to_iu(width))));
}

fn dot(footprint: &mut Footprint, at: (f64, f64), radius: f64) {
    let mut circle = shape(ShapeType::Circle, F_SILKS, mm_to_iu(SILK_WIDTH_MM));
    circle.base.start = point(at.0, at.1);
    circle.base.end = point(at.0 + radius, at.1);
    circle.base.fill = FillType::FilledShape;
    footprint.drawings.push(Drawing::Shape(circle));
}

fn fab_body(footprint: &mut Footprint, width: f64, height: f64, pin_one: bool) {
    let (x, y) = (width / 2.0, height / 2.0);
    let cut = if pin_one { (width.min(height) / 4.0).min(1.0) } else { 0.0 };
    let corners = [(-x + cut, -y), (x, -y), (x, y), (-x, y), (-x, -y + cut)];
    for index in 0..corners.len() {
        let (from, to) = (corners[index], corners[(index + 1) % corners.len()]);
        if from != to {
            line(footprint, from, to, F_FAB, FAB_WIDTH_MM);
        }
    }
}

fn corner_silk(footprint: &mut Footprint, width: f64, height: f64, reach: f64) {
    let (x, y) = (width / 2.0 + SILK_OFFSET_MM, height / 2.0 + SILK_OFFSET_MM);
    let arm = reach.min(x).min(y);
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        line(footprint, (sx * x, sy * y), (sx * (x - arm), sy * y), F_SILKS, SILK_WIDTH_MM);
        line(footprint, (sx * x, sy * y), (sx * x, sy * (y - arm)), F_SILKS, SILK_WIDTH_MM);
    }
}

fn offsets(count: usize, pitch: f64) -> impl DoubleEndedIterator<Item = f64> + ExactSizeIterator {
    (0..count).map(move |index| (index as f64 - (count as f64 - 1.0) / 2.0) * pitch)
}

pub fn paste_windows(at: V2, size: [f64; 2]) -> Vec<Pad> {
    let cells = size.map(|side| (side / PASTE_CELL_MM).ceil().max(1.0) as usize);
    let [columns, rows] = cells;
    let [width, height] = size;
    let (across, down) = (width / columns as f64, height / rows as f64);
    let window = (round_to(across * PASTE_FILL, 0.01), round_to(down * PASTE_FILL, 0.01));
    let mut windows = Vec::new();
    for x in offsets(columns, across) {
        for y in offsets(rows, down) {
            let mut made = pad("", (round_to(x, 0.001), round_to(y, 0.001)), window, PadShape::RoundRect, Lset::of(&[F_PASTE]));
            made.pos += at;
            windows.push(made);
        }
    }
    windows
}

#[derive(Debug, Clone, Copy)]
struct Exposed {
    size: [f64; 2],
    vias: Option<(usize, usize, f64)>,
}

fn thermal_pads(pin: &str, exposed: Exposed) -> Result<Vec<Pad>, PartError> {
    let Some((columns, rows, drill)) = exposed.vias else { return Ok(Vec::new()) };
    let drill = positive("thermal_vias drill", drill)?;
    let ring = round_to(drill + VIA_ANNULUS_MM, 0.01);
    let [width, height] = exposed.size;
    let step = |count: usize, side: f64| if count > 1 { (side - ring) / (count as f64 - 1.0) } else { 0.0 };
    let (across, down) = (step(columns, width), step(rows, height));
    let crowded = |count: usize, pitch: f64, side: f64| side < ring || (count > 1 && pitch < ring + VIA_GAP_MM);
    if columns == 0 || rows == 0 || columns > 64 || rows > 64 || crowded(columns, across, width) || crowded(rows, down, height) {
        return Err(bad(format!("package.thermal_vias is [columns, rows, drill]; {columns} by {rows} vias of {} mm drill do not fit the exposed pad", number(drill))));
    }
    let mut made = Vec::new();
    for x in offsets(columns, across) {
        for y in offsets(rows, down) {
            let mut via = pad(pin, (round_to(x, 0.001), round_to(y, 0.001)), (ring, ring), PadShape::Circle, Lset::all_cu());
            via.set_attribute(PadAttrib::Pth);
            via.padstack.layer_set = Lset::all_cu();
            via.padstack.drill.size = point(drill, drill);
            made.push(via);
        }
    }
    made.push(pad(pin, (0.0, 0.0), (width, height), PadShape::Rectangle, Lset::of(&[B_CU])));
    Ok(made)
}

fn exposed(footprint: &mut Footprint, number_of: usize, exposed: Exposed) -> Result<(), PartError> {
    let number = number_of.to_string();
    let size = exposed.size;
    let mut copper = vec![pad(&number, (0.0, 0.0), (size[0], size[1]), PadShape::Rectangle, Lset::of(&[F_CU, F_MASK]))];
    copper.extend(thermal_pads(&number, exposed)?);
    if exposed.vias.is_some() {
        for made in &mut copper {
            made.property = PadProp::Heatsink;
        }
    }
    footprint.pads.extend(copper);
    footprint.pads.extend(paste_windows(V2::default(), size));
    Ok(())
}

fn clear_of_exposed(found: Row, exposed_side: Option<f64>, notes: &mut Vec<String>) -> Result<Row, PartError> {
    let Some(side) = exposed_side else { return Ok(found) };
    let least = side + 2.0 * EXPOSED_CLEARANCE_MM;
    if found.inner >= least {
        return Ok(found);
    }
    if found.outer - least < 0.2 {
        return Err(bad(format!("package.exposed_pad of {} mm leaves no room for the lead pads", number(side))));
    }
    notes.push(format!("the lead pads are shortened to keep {EXPOSED_CLEARANCE_MM} mm from the exposed pad"));
    Ok(Row { inner: least, ..found })
}

fn sizes_ok(found: Row, pitch: f64) -> Result<Row, PartError> {
    if found.length() <= 0.0 || found.width <= 0.0 {
        return Err(bad("the lead sizes give a pad with no area; check span, lead_length and lead_width"));
    }
    if found.inner <= 0.0 {
        return Err(bad("the lead sizes make opposite pads overlap; check span and lead_length"));
    }
    if pitch > 0.0 && found.width >= pitch {
        return Err(bad(format!("pads {} mm wide do not fit a {} mm pitch; check lead_width", number(found.width), number(pitch))));
    }
    Ok(found)
}

fn gull_row(land: Option<Land>, span: Option<Range>, lead_length: Option<Range>, lead_width: Option<Range>, limits: Fillets) -> Result<Row, PartError> {
    if let Some(Land { pad: [length, width], spacing }) = land {
        let (length, width, spacing) = (positive("land.pad", length)?, positive("land.pad", width)?, positive("land.spacing", spacing)?);
        return Ok(Row { outer: spacing + length, inner: spacing - length, width });
    }
    let need = |name: &str, range: Option<Range>| checked(name, range.ok_or_else(|| bad(format!("package.{name} is required without package.land")))?);
    Ok(row(need("span", span)?, need("lead_length", lead_length)?, need("lead_width", lead_width)?, limits))
}

fn dual(footprint: &mut Footprint, pins: usize, pitch: f64, found: Row) {
    let side = pins / 2;
    let size = (found.length(), found.width);
    for (index, y) in offsets(side, pitch).enumerate() {
        footprint.pads.push(lead_pad(index + 1, (-found.centre(), y), size));
    }
    for (index, y) in offsets(side, pitch).rev().enumerate() {
        footprint.pads.push(lead_pad(side + index + 1, (found.centre(), y), size));
    }
}

fn quad(footprint: &mut Footprint, counts: (usize, usize), pitch: f64, across: Row, down: Row) {
    let (nx, ny) = counts;
    let mut next = 0;
    let mut push = |footprint: &mut Footprint, at: (f64, f64), size: (f64, f64)| {
        next += 1;
        footprint.pads.push(lead_pad(next, at, size));
    };
    for y in offsets(ny, pitch) {
        push(footprint, (-across.centre(), y), (across.length(), across.width));
    }
    for x in offsets(nx, pitch) {
        push(footprint, (x, down.centre()), (down.width, down.length()));
    }
    for y in offsets(ny, pitch).rev() {
        push(footprint, (across.centre(), y), (across.length(), across.width));
    }
    for x in offsets(nx, pitch).rev() {
        push(footprint, (x, -down.centre()), (down.width, down.length()));
    }
}

fn per_side(pins: usize, pins_x: Option<usize>) -> Result<(usize, usize), PartError> {
    if pins > MOST_PADS {
        return Err(bad(format!("package.pins is at most {MOST_PADS}")));
    }
    let nx = match pins_x {
        Some(nx) => nx,
        None if pins.is_multiple_of(4) => pins / 4,
        None => return Err(bad("package.pins does not divide into four equal sides; set package.pins_x")),
    };
    if nx == 0 || !pins.is_multiple_of(2) || nx >= pins / 2 {
        return Err(bad("package.pins_x does not fit package.pins"));
    }
    Ok((nx, pins / 2 - nx))
}

fn corners_clear(counts: (usize, usize), pitch: f64, across: Row, down: Row) -> Result<(), PartError> {
    let half = |count: usize, width: f64| (count as f64 - 1.0) / 2.0 * pitch + width / 2.0;
    spanned(counts.0, pitch)?;
    spanned(counts.1, pitch)?;
    let side_reaches = half(counts.1, across.width);
    let end_reaches = half(counts.0, down.width);
    if side_reaches >= down.inner / 2.0 && end_reaches >= across.inner / 2.0 {
        return Err(bad(format!(
            "the pads of two sides overlap at the corners. Inner gaps are {} by {} mm. Adjacent rows span {} by {} mm. Check span, pitch and lead_length against the package drawing. For exact copper use pads: [{{number:1, at_mm:[x,y], size_mm:[w,h]}}, ...] instead of package",
            number(across.inner), number(down.inner), number(end_reaches * 2.0), number(side_reaches * 2.0)
        )));
    }
    Ok(())
}

fn row_letters(index: usize) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHJKLMNPRTUVWY";
    if index < LETTERS.len() {
        char::from(LETTERS[index]).to_string()
    } else {
        let high = index / LETTERS.len() - 1;
        format!("{}{}", char::from(LETTERS[high]), char::from(LETTERS[index % LETTERS.len()]))
    }
}

struct Drawn {
    name: String,
    courtyard: f64,
}

fn chip_name(reference: &str, length: Range, width: Range, code: Option<&str>) -> String {
    let prefix = match reference {
        "R" | "C" | "L" | "D" | "FB" | "F" => reference,
        "LED" => "LED",
        _ => "Chip",
    };
    let metric = format!("{:02}{:02}", (length.nominal() * 10.0).round() as i64, (width.nominal() * 10.0).round() as i64);
    match code {
        Some(code) => format!("{prefix}_{code}_{metric}Metric"),
        None => format!("{prefix}_{metric}Metric"),
    }
}

fn lead_name(family: &str, pins: usize, body: (f64, f64), pitch: f64, exposed_pad: Option<[f64; 2]>, thermal_vias: bool) -> String {
    let (count, size) = match exposed_pad {
        Some([x, y]) => ("-1EP", format!("_EP{}x{}mm", number(x), number(y))),
        None => ("", String::new()),
    };
    let vias = if thermal_vias { "_ThermalVias" } else { "" };
    format!("{family}-{pins}{count}_{}x{}mm_P{}mm{size}{vias}", number(body.0), number(body.1), number(pitch))
}

fn end_silk(footprint: &mut Footprint, width: f64, edge: f64) {
    for y in [-edge, edge] {
        line(footprint, (-width / 2.0, y), (width / 2.0, y), F_SILKS, SILK_WIDTH_MM);
    }
}

fn gull(density: Density, pitch: f64) -> Fillets {
    fillets(LeadKind::GullWing, density, pitch)
}

fn draw(package: &Package, reference: &str, footprint: &mut Footprint, notes: &mut Vec<String>) -> Result<Drawn, PartError> {
    match package {
        Package::Chip { length, width, terminal, code, polarized, density } => {
            let (length, width, terminal) = (checked("length", *length)?, checked("width", *width)?, checked("terminal", *terminal)?);
            let limits = fillets(LeadKind::Chip, *density, length.nominal());
            let found = sizes_ok(row(length, terminal, width, limits), 0.0)?;
            for (index, x) in [-found.centre(), found.centre()].into_iter().enumerate() {
                footprint.pads.push(lead_pad(index + 1, (x, 0.0), (found.length(), found.width)));
            }
            let polar = *polarized || matches!(reference, "D" | "LED");
            fab_body(footprint, length.nominal(), width.nominal(), polar);
            let edge = (width.nominal() / 2.0).max(found.width / 2.0) + SILK_OFFSET_MM;
            if found.inner > 0.4 {
                let reach = found.inner / 2.0 - 0.1;
                line(footprint, (-reach, -edge), (reach, -edge), F_SILKS, SILK_WIDTH_MM);
                line(footprint, (-reach, edge), (reach, edge), F_SILKS, SILK_WIDTH_MM);
            }
            if polar {
                let end = -(found.outer / 2.0 + 0.25);
                line(footprint, (end, -edge), (end, edge), F_SILKS, SILK_WIDTH_MM);
            }
            Ok(Drawn { name: chip_name(reference, length, width, code.as_deref()), courtyard: limits.courtyard })
        }
        Package::Soic { family, pins, pitch, span, body, lead_length, lead_width, exposed_pad, thermal_vias, land, density } => {
            if *pins < 4 || pins % 2 != 0 || *pins > MOST_PADS {
                return Err(bad("package.pins of a two-sided package must be an even number of 4 or more"));
            }
            let pitch = positive("pitch", *pitch)?;
            let limits = gull(*density, pitch);
            let found = gull_row(*land, *span, *lead_length, *lead_width, limits)?;
            let found = sizes_ok(clear_of_exposed(found, exposed_pad.map(|[width, _]| width), notes)?, pitch)?;
            spanned(*pins / 2, pitch)?;
            dual(footprint, *pins, pitch, found);
            let [bw, bl] = both_positive("body", *body)?;
            fab_body(footprint, bw, bl, true);
            let rows_reach = ((*pins / 2) as f64 - 1.0) / 2.0 * pitch + found.width / 2.0;
            let edge = (bl / 2.0 + SILK_OFFSET_MM).max(rows_reach + 0.2);
            end_silk(footprint, bw, edge);
            dot(footprint, (-found.centre(), -(rows_reach + 0.35)), 0.12);
            let family = family.clone().unwrap_or_else(|| "SOIC".to_string());
            if let Some(size) = exposed_pad {
                exposed(footprint, pins + 1, Exposed { size: *size, vias: *thermal_vias })?;
            }
            let name = lead_name(&family, *pins, (bw, bl), pitch, *exposed_pad, thermal_vias.is_some());
            Ok(Drawn { name, courtyard: limits.courtyard })
        }
        Package::Sot { family, pins, pitch, span, body, lead_length, lead_width, land, density } => {
            let pitch = positive("pitch", *pitch)?;
            let limits = gull(*density, pitch);
            let found = sizes_ok(gull_row(*land, *span, *lead_length, *lead_width, limits)?, pitch)?;
            let x = found.centre();
            let places: &[(f64, f64)] = match pins {
                3 => &[(-1.0, -1.0), (-1.0, 1.0), (1.0, 0.0)],
                5 => &[(-1.0, -1.0), (-1.0, 0.0), (-1.0, 1.0), (1.0, 1.0), (1.0, -1.0)],
                6 => &[(-1.0, -1.0), (-1.0, 0.0), (-1.0, 1.0), (1.0, 1.0), (1.0, 0.0), (1.0, -1.0)],
                _ => return Err(bad("package type sot has 3, 5 or 6 pins; use soic for other two-sided packages")),
            };
            for (index, (side, step)) in places.iter().enumerate() {
                footprint.pads.push(lead_pad(index + 1, (side * x, step * pitch), (found.length(), found.width)));
            }
            let [bw, bl] = both_positive("body", *body)?;
            fab_body(footprint, bw, bl, true);
            let edge = (bl / 2.0 + SILK_OFFSET_MM).max(pitch + found.width / 2.0 + 0.2);
            end_silk(footprint, bw, edge);
            dot(footprint, (-x, -(pitch + found.width / 2.0 + 0.35)), 0.12);
            let family = family.clone().unwrap_or_else(|| "SOT-23".to_string());
            let name = if *pins == 3 { family } else { format!("{family}-{pins}") };
            Ok(Drawn { name, courtyard: limits.courtyard })
        }
        Package::Qfp { family, pins, pins_x, pitch, span, span_y, body, lead_length, lead_width, exposed_pad, thermal_vias, density } => {
            let pitch = positive("pitch", *pitch)?;
            let limits = gull(*density, pitch);
            let counts = per_side(*pins, *pins_x)?;
            let (terminal, width) = (checked("lead_length", *lead_length)?, checked("lead_width", *lead_width)?);
            let across = row(checked("span", *span)?, terminal, width, limits);
            let across = sizes_ok(clear_of_exposed(across, exposed_pad.map(|[width, _]| width), notes)?, pitch)?;
            let down = row(checked("span_y", span_y.unwrap_or(*span))?, terminal, width, limits);
            let down = sizes_ok(clear_of_exposed(down, exposed_pad.map(|[_, height]| height), notes)?, pitch)?;
            corners_clear(counts, pitch, across, down)?;
            quad(footprint, counts, pitch, across, down);
            let [bw, bl] = both_positive("body", *body)?;
            fab_body(footprint, bw, bl, true);
            corner_silk(footprint, bw, bl, 0.6);
            let first = -((counts.1 as f64 - 1.0) / 2.0 * pitch) - across.width / 2.0;
            dot(footprint, (-(across.outer / 2.0 + 0.3), first), 0.12);
            let family = family.clone().unwrap_or_else(|| "LQFP".to_string());
            if let Some(size) = exposed_pad {
                exposed(footprint, pins + 1, Exposed { size: *size, vias: *thermal_vias })?;
            }
            let name = lead_name(&family, *pins, (bw, bl), pitch, *exposed_pad, thermal_vias.is_some());
            Ok(Drawn { name, courtyard: limits.courtyard })
        }
        Package::Qfn { family, pins, pins_x, pitch, span, span_y, lead_length, lead_width, exposed_pad, thermal_vias, density } => {
            let pitch = positive("pitch", *pitch)?;
            let limits = fillets(LeadKind::NoLead, *density, pitch);
            let two_sided = *pins_x == Some(0);
            let (sx, sy) = (checked("span", *span)?, checked("span_y", span_y.unwrap_or(*span))?);
            let (terminal, width) = (checked("lead_length", *lead_length)?, checked("lead_width", *lead_width)?);
            let across = row(sx, terminal, width, limits);
            let across = sizes_ok(clear_of_exposed(across, exposed_pad.map(|[width, _]| width), notes)?, pitch)?;
            let rows_reach = if two_sided {
                if *pins < 4 || pins % 2 != 0 || *pins > MOST_PADS {
                    return Err(bad("package.pins of a two-sided package must be an even number of 4 or more"));
                }
                spanned(*pins / 2, pitch)?;
                dual(footprint, *pins, pitch, across);
                ((*pins / 2) as f64 - 1.0) / 2.0 * pitch + across.width / 2.0
            } else {
                let counts = per_side(*pins, *pins_x)?;
                let down = row(sy, terminal, width, limits);
                let down = sizes_ok(clear_of_exposed(down, exposed_pad.map(|[_, height]| height), notes)?, pitch)?;
                corners_clear(counts, pitch, across, down)?;
                quad(footprint, counts, pitch, across, down);
                (counts.1 as f64 - 1.0) / 2.0 * pitch + across.width / 2.0
            };
            let (bw, bl) = (sx.nominal(), sy.nominal());
            fab_body(footprint, bw, bl, true);
            if two_sided {
                let edge = (bl / 2.0 + SILK_OFFSET_MM).max(rows_reach + 0.2);
                end_silk(footprint, bw, edge);
            } else {
                corner_silk(footprint, bw, bl, 0.5);
            }
            dot(footprint, (-(across.outer / 2.0 + 0.3), -(rows_reach - across.width / 2.0)), 0.12);
            let family = family.clone().unwrap_or_else(|| if two_sided { "DFN".to_string() } else { "QFN".to_string() });
            if let Some(size) = exposed_pad {
                exposed(footprint, pins + 1, Exposed { size: *size, vias: *thermal_vias })?;
            }
            let name = lead_name(&family, *pins, (bw, bl), pitch, *exposed_pad, thermal_vias.is_some());
            Ok(Drawn { name, courtyard: limits.courtyard })
        }
        Package::Bga { rows, columns, pitch, body, ball, pad: pad_size, depopulated, density } => {
            let pitch = positive("pitch", *pitch)?;
            let ball = positive("ball", *ball)?;
            if *rows == 0 || *columns == 0 || *rows > 400 || rows.saturating_mul(*columns) > MOST_PADS {
                return Err(bad(format!("package.rows times package.columns must be 1 to {MOST_PADS}")));
            }
            let land = positive("pad", pad_size.unwrap_or_else(|| bga_pad(ball)))?;
            if land >= pitch {
                return Err(bad("package.pad is not smaller than the pitch"));
            }
            spanned(*rows, pitch)?;
            spanned(*columns, pitch)?;
            let [bw, bl] = both_positive("body", *body)?;
            let mut unknown = depopulated.clone();
            let mut count = 0;
            for (r, y) in offsets(*rows, pitch).enumerate() {
                for (c, x) in offsets(*columns, pitch).enumerate() {
                    let name = format!("{}{}", row_letters(r), c + 1);
                    if depopulated.contains(&name) {
                        unknown.retain(|other| *other != name);
                        continue;
                    }
                    count += 1;
                    footprint.pads.push(pad(&name, (round_to(x, 0.001), round_to(y, 0.001)), (land, land), PadShape::Circle, smd_mask()));
                }
            }
            if let Some(first) = unknown.first() {
                return Err(bad(format!("package.depopulated names {first}, which is not a ball of this array")));
            }
            if count == 0 {
                return Err(bad("package.depopulated removes every ball; leave at least one"));
            }
            fab_body(footprint, bw, bl, true);
            let (x, y) = (bw / 2.0 + SILK_OFFSET_MM, bl / 2.0 + SILK_OFFSET_MM);
            let cut = (bw.min(bl) / 8.0).min(1.0);
            let outline = [(-x + cut, -y), (x, -y), (x, y), (-x, y), (-x, -y + cut), (-x + cut, -y)];
            for &[start, end] in outline.array_windows() {
                line(footprint, start, end, F_SILKS, SILK_WIDTH_MM);
            }
            dot(footprint, (-x - 0.25, -y - 0.25), 0.15);
            let name = format!(
                "BGA-{count}_{}x{}mm_Layout{columns}x{rows}_P{}mm_Ball{}mm_Pad{}mm_NSMD",
                number(bw),
                number(bl),
                number(pitch),
                number(ball),
                number(land)
            );
            let courtyard = match density {
                Density::Most => 2.0,
                Density::Nominal => 1.0,
                Density::Least => 0.5,
            };
            Ok(Drawn { name, courtyard })
        }
        Package::Dip { pins, pitch, row_spacing, body, pad, drill } => {
            if !(4..=MOST_PADS).contains(pins) || pins % 2 != 0 {
                return Err(bad(format!("package.pins must be even, from 4 to {MOST_PADS}, with one pin per plated hole")));
            }
            let rows = pins / 2;
            let grid = Package::Connector {
                rows, columns: 2, pitch: *row_spacing, row_pitch: Some(*pitch), body: *body, pad: *pad, drill: Some(*drill),
            };
            let mut drawn = draw(&grid, reference, footprint, notes)?;
            let mut grid = std::mem::take(&mut footprint.pads).into_iter();
            let mut right = Vec::with_capacity(rows);
            for (left, opposite) in (1..=rows).zip((rows+1..=*pins).rev()) {
                let mut a = grid.next().expect("left pad");
                let mut b = grid.next().expect("right pad");
                a.number = left.to_string();
                b.number = opposite.to_string();
                footprint.pads.push(a);
                right.push(b);
            }
            footprint.pads.extend(right.into_iter().rev());
            drawn.name = format!("DIP-{pins}_W{}mm_P{}mm_Drill{}mm", number(*row_spacing), number(*pitch), number(*drill));
            Ok(drawn)
        }
        Package::Connector { rows, columns, pitch, row_pitch, body, pad: size, drill } => {
            let (rows, columns) = (*rows, *columns);
            if rows == 0 || columns == 0 || rows.saturating_mul(columns) > MOST_PADS {
                return Err(bad(format!("package.rows times package.columns must be 1 to {MOST_PADS}")));
            }
            let pitch = positive("pitch", *pitch)?;
            let down = positive("row_pitch", row_pitch.unwrap_or(pitch))?;
            let [w, h] = both_positive("pad", *size)?;
            let [bw, bl] = both_positive("body", *body)?;
            if columns > 1 && mm_to_iu(w) >= mm_to_iu(pitch) {
                return Err(bad(format!("package.pad is {} mm wide at a package.pitch of {} mm, so columns touch; make the pad width smaller than the pitch", number(w), number(pitch))));
            }
            if rows > 1 && mm_to_iu(h) >= mm_to_iu(down) {
                return Err(bad(format!("package.pad is {} mm high at a row pitch of {} mm, so rows touch; make the pad height smaller or set package.row_pitch larger", number(h), number(down))));
            }
            let drill = drill.map(|drill| positive("drill", drill)).transpose()?;
            if let Some(drill) = drill
                && mm_to_iu(drill) >= mm_to_iu(w.min(h))
            {
                return Err(bad(format!("package.drill of {} mm leaves no copper; make it smaller than {} mm or enlarge package.pad", number(drill), number(w.min(h)))));
            }
            let last = ((columns - 1) as f64 * pitch, (rows - 1) as f64 * down);
            let centre = (last.0 / 2.0, last.1 / 2.0);
            let reaches = |last: f64, pad: f64, body: f64| (last + pad / 2.0).max((last + body) / 2.0) > MOST_MM;
            if reaches(last.0, w, bw) || reaches(last.1, h, bl) {
                return Err(bad(format!("the connector reaches more than {MOST_MM} mm from pin 1; check package.pitch, package.row_pitch, package.rows, package.columns and package.body")));
            }
            for row in 0..rows {
                for column in 0..columns {
                    let index = row * columns + column + 1;
                    let kind = match drill {
                        None => PadShape::RoundRect,
                        Some(_) if index == 1 => PadShape::Rectangle,
                        Some(_) if w == h => PadShape::Circle,
                        Some(_) => PadShape::Oval,
                    };
                    let mut made = pad(&index.to_string(), (column as f64 * pitch, row as f64 * down), (w, h), kind, smd_mask());
                    if let Some(drill) = drill {
                        plate(&mut made, drill);
                    }
                    footprint.pads.push(made);
                }
            }
            fab_body(footprint, bw, bl, true);
            let (x, y) = (bw / 2.0 + SILK_OFFSET_MM, bl / 2.0 + SILK_OFFSET_MM);
            let outline = [(-x, -y), (x, -y), (x, y), (-x, y), (-x, -y)];
            for &[start, end] in outline.array_windows() {
                line(footprint, start, end, F_SILKS, SILK_WIDTH_MM);
            }
            let shift = point(centre.0, centre.1);
            for drawing in &mut footprint.drawings {
                if let Drawing::Shape(shape) = drawing {
                    shape.base.start += shift;
                    shape.base.end += shift;
                }
            }
            dot(footprint, ((centre.0 - x).min(-w / 2.0) - 0.35, 0.0), 0.12);
            let mut name = format!("Connector_{rows}x{columns:02}_P{}mm", number(pitch));
            if down != pitch {
                name.push_str(&format!("_RP{}mm", number(down)));
            }
            match drill {
                Some(drill) => name.push_str(&format!("_Drill{}mm", number(drill))),
                None => name.push_str("_SMD"),
            }
            Ok(Drawn { name, courtyard: CONNECTOR_COURTYARD_MM })
        }
    }
}

pub fn land_pattern(package: &Package, reference: &str, notes: &mut Vec<String>) -> Result<Footprint, PartError> {
    if let Package::Soic { exposed_pad, thermal_vias, .. } | Package::Qfp { exposed_pad, thermal_vias, .. } | Package::Qfn { exposed_pad, thermal_vias, .. } = package {
        match exposed_pad {
            Some(size) => {
                both_positive("exposed_pad", *size)?;
            }
            None if thermal_vias.is_some() => return Err(bad("package.thermal_vias needs package.exposed_pad")),
            None => {}
        }
    }
    let mut footprint = Footprint::new();
    let drawn = draw(package, reference, &mut footprint, notes)?;
    let name = file_safe_name(&drawn.name, &sha256_hex(drawn.name.as_bytes())[..8]);
    footprint.fpid = LibId { library: LIBRARY_NICKNAME.to_string(), item: name.clone() };
    let mut quiet = Vec::new();
    clip_silk(&mut footprint, &mut quiet);
    let basis = match package {
        Package::Dip { .. } => "dual in-line footprint made from datasheet dimensions",
        Package::Connector { .. } => "connector footprint made from datasheet dimensions",
        _ => "IPC-7351 land pattern made from package dimensions",
    };
    let description = format!("{name}, {basis}");
    finish(&mut footprint, &name, &description, "", drawn.courtyard, notes);
    Ok(footprint)
}

pub(crate) fn package_land(name: &str, package: &serde_json::Value, description: &str) -> Result<Footprint, PartError> {
    if !package.is_object() {
        return Err(bad("package is an object with a type (chip, soic, sot, qfp, qfn, bga, dip or connector) and the sizes of that type in mm"));
    }
    let package = Package::deserialize(package).map_err(|error| bad(format!("package: {error}")))?;
    let mut footprint = land_pattern(&package, "U", &mut Vec::new())?;
    footprint.fpid.item = name.to_string();
    if let Some(value) = footprint.fields.iter_mut().find(|field| field.id == FieldId::Value) {
        value.text.base.text = name.to_string();
    }
    if !description.is_empty() {
        footprint.lib_description = description.to_string();
    }
    Ok(footprint)
}

#[derive(Clone, Copy, Deserialize)]
#[serde(untagged)]
enum Bore {
    Round(f64),
    Slot([f64; 2]),
}

impl Bore {
    fn size(self) -> [f64; 2] {
        match self {
            Bore::Round(drill) => [drill, drill],
            Bore::Slot(size) => size,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LandPad {
    #[serde(default, deserialize_with = "super::text_or_number")]
    number: String,
    at_mm: [f64; 2],
    size_mm: Option<[f64; 2]>,
    drill_mm: Option<Bore>,
    shape: Option<String>,
    paste: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeepoutArea {
    name: String,
    points_mm: Vec<[f64; 2]>,
    layers: Vec<String>,
    forbids: Vec<String>,
}

pub(crate) fn copper_layers(names: &[String]) -> Result<Lset, String> {
    let mut layers = Lset::EMPTY;
    for name in names {
        layers = layers.or(match name.as_str() {
            "*.Cu" => Lset::all_cu(),
            "F&B.Cu" => Lset::of(&[F_CU, B_CU]),
            _ => Lset::of(&[PcbLayerId::name_to_layer(name).filter(|layer| layer.is_copper()).ok_or_else(|| format!("{name:?} is no copper layer; use F.Cu, B.Cu, In1.Cu or *.Cu"))?]),
        });
    }
    if layers.any() { Ok(layers) } else { Err("give one copper layer or more".to_owned()) }
}

pub(crate) fn keepout_zone(area: &KeepoutArea) -> Result<Zone, PartError> {
    let fail = |why: String| bad(format!("keepouts, {:?}: {why}", area.name));
    if area.points_mm.len() < 3 || area.points_mm.iter().flatten().any(|value| value.abs() > MOST_MM) {
        return Err(fail(format!("an area has 3 corners or more, within ±{MOST_MM} mm of the origin")));
    }
    let points: Vec<V2> = area.points_mm.iter().map(|&[x, y]| point(x, y)).collect();
    let mut outline = LineChain { shapes: PointShapes::plain(points.len()), points, ..LineChain::default() };
    outline.set_closed(true);
    let mut zone = Zone::new();
    let forbids = |what: &str| area.forbids.iter().any(|one| one == what);
    zone.is_rule_area = true;
    zone.name.clone_from(&area.name);
    zone.layers = copper_layers(&area.layers).map_err(fail)?;
    zone.do_not_allow_tracks = forbids("tracks");
    zone.do_not_allow_vias = forbids("vias");
    zone.do_not_allow_pads = forbids("pads");
    zone.do_not_allow_zone_fills = forbids("copperpour");
    zone.do_not_allow_footprints = forbids("footprints");
    zone.outline = vec![outline];
    Ok(zone)
}

#[derive(Default)]
pub(crate) struct Outline<'a> {
    pub pin1_mark_mm: Option<&'a serde_json::Value>,
    pub body_mm: Option<[f64; 2]>,
    pub courtyard_mm: Option<f64>,
}

pub(crate) fn explicit_land(name: &str, pads: &serde_json::Value, description: &str, outline: &Outline) -> Result<Footprint, PartError> {
    let rows = pads.as_array().filter(|rows| (1..=MOST_PADS).contains(&rows.len()))
        .ok_or_else(|| bad(format!("give 1 to {MOST_PADS} pads")))?;
    let mut footprint = Footprint::new();
    for (index, row) in rows.iter().enumerate() {
        let fail = |why: &str| bad(format!("pads[{index}]: {why}"));
        let spec: LandPad = serde_json::from_value(row.clone()).map_err(|e| fail(&e.to_string()))?;
        let [x, y] = spec.at_mm;
        let number = spec.number.trim();
        let peg = spec.drill_mm.filter(|_| number.is_empty() && spec.size_mm.is_none());
        let [w, h] = spec.size_mm.or(peg.map(Bore::size)).ok_or_else(|| fail("give size_mm"))?;
        if number.is_empty() && peg.is_none() {
            return Err(fail("give a pad number; a plain hole has only at_mm and drill_mm"));
        }
        if w < 0.000001 || h < 0.000001 || x.abs() + w / 2.0 > MOST_MM || y.abs() + h / 2.0 > MOST_MM {
            return Err(fail("use positive pad sizes and keep the footprint within ±500 mm of its origin"));
        }
        let default = if spec.drill_mm.is_none() { "rect" } else if w == h { "circle" } else { "oval" };
        let shape = match spec.shape.as_deref().unwrap_or(default) {
            "rect" => PadShape::Rectangle,
            "roundrect" => PadShape::RoundRect,
            "circle" if w == h => PadShape::Circle,
            "circle" => return Err(fail("a circle needs equal width and height")),
            "oval" => PadShape::Oval,
            _ => return Err(fail("shape must be rect, roundrect, circle or oval")),
        };
        let mut made = pad(number, (x, y), (w, h), shape, smd_mask());
        if let Some(drill) = peg {
            bore(&mut made, drill.size());
            made.set_attribute(PadAttrib::Npth);
        } else if let Some(drill) = spec.drill_mm {
            let [across, along] = drill.size();
            let fits = |hole: f64, copper: f64| hole >= 0.000001 && hole < copper && mm_to_iu(hole) < mm_to_iu(copper);
            if !fits(across, w) || !fits(along, h) {
                return Err(fail("drill_mm must be positive and smaller than the pad in both directions; a slot is [width, height]"));
            }
            bore(&mut made, drill.size());
        }
        let windows = match &spec.paste {
            Some(_) if spec.drill_mm.is_some() => return Err(fail("paste goes with a surface pad")),
            Some(paste) => land_paste(&mut made, paste).map_err(|e| fail(&e.to_string()))?,
            None => Vec::new(),
        };
        footprint.pads.push(made);
        footprint.pads.extend(windows);
    }
    if let Some([w, h]) = outline.body_mm {
        if !(0.05..=MOST_MM).contains(&w) || !(0.05..=MOST_MM).contains(&h) {
            return Err(bad("body_mm is the width and height of the part body in mm".to_owned()));
        }
        footprint.drawings.push(Drawing::Shape(rectangle(point(-w / 2.0, -h / 2.0), point(w / 2.0, h / 2.0), F_FAB, mm_to_iu(FAB_WIDTH_MM))));
    }
    let margin = outline.courtyard_mm.unwrap_or(0.25);
    if !(0.0..=10.0).contains(&margin) {
        return Err(bad("courtyard_mm is the margin around the body and pads, 0 to 10 mm".to_owned()));
    }
    finish(&mut footprint, name, description, "", margin, &mut Vec::new());
    if let Some(value) = outline.pin1_mark_mm {
        let fail = |why: &str| bad(format!("pin1_mark_mm: {why}"));
        let [x, y] = <[f64; 2]>::deserialize(value).map_err(|e| fail(&e.to_string()))?;
        if x.abs() > MOST_MM || y.abs() > MOST_MM {
            return Err(fail("keep the mark within ±500 mm of the origin"));
        }
        if !footprint.pads.iter().any(|pad| pad.number == "1") {
            return Err(fail("no pad is numbered 1"));
        }
        let dot = pin_one_dot(&footprint, point(x, y)).ok_or_else(|| fail("the 0.3 mm dot needs 0.1 mm of clearance from every pad mask opening; move it outward"))?;
        footprint.drawings.push(Drawing::Shape(dot));
    } else if let Some(dot) = dot_beside_pin_one(&footprint) {
        footprint.drawings.push(Drawing::Shape(dot));
    }
    Ok(footprint)
}
