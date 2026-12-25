use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use super::circuit::{Circuit, FabFile, Land, LandShape, Pad, Side, item_start};
use super::copper::{geo_set, nm};
use super::export_to_pcbnew::{ExportLayer, export_pcb};
use super::image::{ApertureKind, DrawItem, Shape};
use super::raster::Geo;
use crate::geom::V2;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::pcb::layer::{B_MASK, B_PASTE, F_MASK, F_PASTE, PcbLayerId, copper_stack};

const ROW_PITCH: i32 = 5_100_000;
const SAME_LINE: i32 = 1_000;

fn mm(value: i32) -> String {
    let text = format!("{:.6}", f64::from(value) / 1e6);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".to_owned() } else { text.to_owned() }
}

fn quoted(text: &str) -> String {
    crate::pcb::out::quote(text)
}

fn centre_of(set: &ShapePolySet) -> V2 {
    let bbox = set.bbox(0);
    V2::new((bbox.x() + bbox.right()) / 2, (bbox.y() + bbox.bottom()) / 2)
}

fn angle_of(from: V2, to: V2) -> f64 {
    f64::from(from.y - to.y).atan2(f64::from(to.x - from.x)).to_degrees().rem_euclid(180.0)
}

fn turned(point: V2, degrees: f64) -> V2 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (x, y) = (f64::from(point.x), f64::from(point.y));
    V2::new((x * cos + y * sin).round() as i32, (-x * sin + y * cos).round() as i32)
}

fn inner_point(set: &ShapePolySet) -> V2 {
    let outline = super::copper::Island {
        outer: set.coutline(0).cpoints().to_vec(),
        holes: (0..set.hole_count(0)).map(|hole| set.chole(0, hole).cpoints().to_vec()).collect(),
        min: V2::ZERO,
        max: V2::ZERO,
    };
    let centre = centre_of(set);
    if outline.contains(centre) {
        return centre;
    }
    let ys = outline.outer.iter().map(|p| p.y);
    let y = ((i64::from(ys.clone().min().unwrap_or(0)) + i64::from(ys.max().unwrap_or(0))) / 2) as i32;
    let mut crossings: Vec<i32> = std::iter::once(&outline.outer)
        .chain(&outline.holes)
        .flat_map(|ring| ring.iter().zip(ring.iter().cycle().skip(1)))
        .filter(|(a, b)| (a.y > y) != (b.y > y))
        .map(|(a, b)| a.x + (i64::from(b.x - a.x) * i64::from(y - a.y) / i64::from(b.y - a.y)) as i32)
        .collect();
    crossings.sort_unstable();
    crossings.chunks(2).find(|pair| pair.len() == 2 && pair[1] - pair[0] > 1).map_or(outline.outer[0], |pair| V2::new(pair[0] + (pair[1] - pair[0]) / 2, y))
}

fn points_text(points: &[V2], origin: V2) -> String {
    let mut text = String::from("(pts");
    for point in points {
        let _ = write!(text, " (xy {} {})", mm(point.x - origin.x), mm(point.y - origin.y));
    }
    text.push(')');
    text
}

fn outlines(set: &ShapePolySet) -> Vec<Vec<V2>> {
    let mut whole = set.clone_drop_triangulation();
    whole.fracture(true);
    (0..whole.outline_count()).map(|index| whole.coutline(index).cpoints().to_vec()).filter(|points| points.len() > 2).collect()
}

struct Writer<'a> {
    circuit: &'a Circuit,
    names: Vec<String>,
    layers: Vec<String>,
    out: String,
}

impl Writer<'_> {
    fn net(&self, number: u32) -> String {
        match number {
            0 => String::new(),
            n => format!(" (net {})", quoted(&self.names[n as usize - 1])),
        }
    }

    fn shape(&mut self, set: &ShapePolySet, layer: usize, net: u32) {
        for points in outlines(set) {
            let _ = writeln!(self.out, "\t(gr_poly {} (stroke (width 0) (type solid)) (fill yes) (layer {}){})", points_text(&points, V2::ZERO), quoted(&self.layers[layer]), self.net(net));
        }
    }

    fn copper(&mut self, layer: usize, file: &FabFile) {
        let image = &file.image;
        let clears: Vec<(usize, ShapePolySet)> = image
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| image.is_clear(item))
            .filter_map(|(index, item)| Some((index, geo_set(&image.prepare(item)?))))
            .filter(|(_, set)| set.outline_count() > 0)
            .collect();
        for (index, item) in image.items.iter().enumerate() {
            let flash = matches!(item.shape, Shape::Flash { .. });
            let pad_region = matches!(item.shape, Shape::Region { .. }) && image.attributes.get(item.attributes as usize).is_some_and(|a| a.kind & super::x2::NET_PAD != 0);
            if image.is_clear(item) || flash || pad_region {
                continue;
            }
            let Some(geo) = image.prepare(item) else { continue };
            let cut: Vec<&ShapePolySet> = {
                let mine = geo.bounds();
                clears
                    .iter()
                    .filter(|(at, set)| {
                        let other = set.bbox(0);
                        let (low, high) = (nm([mine.min_x, mine.min_y]), nm([mine.max_x, mine.max_y]));
                        *at > index && other.x() <= high.x && other.right() >= low.x && other.y() <= high.y && other.bottom() >= low.y
                    })
                    .map(|(_, set)| set)
                    .collect()
            };
            if cut.is_empty() && self.track(layer, file, item, &geo) {
                continue;
            }
            let mut set = geo_set(&geo);
            set.simplify();
            for clear in cut {
                set.boolean_subtract(clear);
            }
            if set.outline_count() == 0 {
                continue;
            }
            let net = self.circuit.net_of(layer, item_start(image, item), &set);
            self.shape(&set, layer, net);
        }
    }

    fn track(&mut self, layer: usize, file: &FabFile, item: &DrawItem, geo: &Geo) -> bool {
        if file.image.apertures.get(&item.dcode).is_some_and(|a| a.kind == ApertureKind::Rect) {
            return false;
        }
        match *geo {
            Geo::Capsule { a, b, r } => {
                let (a, b, width) = (nm(a), nm(b), super::copper::length_nm(2.0 * r));
                if a == b {
                    return false;
                }
                let net = self.net(self.circuit.net_at(layer, a));
                let _ = writeln!(self.out, "\t(segment (start {} {}) (end {} {}) (width {}) (layer {}){net})", mm(a.x), mm(a.y), mm(b.x), mm(b.y), mm(width), quoted(&self.layers[layer]));
                true
            }
            Geo::Arc { c, r, half_width, start, sweep } => {
                let width = super::copper::length_nm(2.0 * half_width);
                let pieces = if sweep >= 359.0 { 2 } else { 1 };
                for piece in 0..pieces {
                    let at = |part: f64| {
                        let angle = (start + sweep * (f64::from(piece) + part) / f64::from(pieces)).to_radians();
                        nm([c[0] + r * angle.cos(), c[1] + r * angle.sin()])
                    };
                    let (a, mid, b) = (at(0.0), at(0.5), at(1.0));
                    let net = self.net(self.circuit.net_at(layer, a));
                    let _ = writeln!(self.out, "\t(arc (start {} {}) (mid {} {}) (end {} {}) (width {}) (layer {}){net})", mm(a.x), mm(a.y), mm(mid.x), mm(mid.y), mm(b.x), mm(b.y), mm(width), quoted(&self.layers[layer]));
                }
                true
            }
            _ => false,
        }
    }

    fn via(&mut self, pad: &Pad) {
        let Some(hole) = pad.hole.map(|index| &self.circuit.holes[index]) else { return };
        let lands: Vec<&Land> = pad.lands.iter().map(|&index| &self.circuit.lands[index]).collect();
        let size = lands.iter().map(|land| land.size.x.min(land.size.y)).min().unwrap_or(hole.drill + 2000);
        let last = self.layers.len() - 1;
        let kind = if hole.from == 0 && hole.to == last { "" } else { " blind" };
        let at = hole.centre();
        let net = self.net(pad.net);
        let _ = writeln!(
            self.out,
            "\t(via{kind} (at {} {}) (size {}) (drill {}) (layers {} {}){net})",
            mm(at.x),
            mm(at.y),
            mm(size),
            // Forced by KiCad: a via drill of 0 reads as the net class's drill, and drill files round a 10 nm drill to 0.
            mm(hole.drill.max(10)),
            quoted(&self.layers[hole.from]),
            quoted(&self.layers[hole.to])
        );
        for land in lands {
            if land.size.x.min(land.size.y) > size + 2000 || (land.at - at).euclidean_norm() > 1000 {
                self.shape(&land.copper, land.layer, pad.net);
            }
        }
    }

    fn pad(&mut self, number: &str, pad: &Pad, land: Option<usize>, through: bool, origin: V2, opens: &Openings) {
        let hole = through.then(|| pad.hole.map(|index| &self.circuit.holes[index])).flatten();
        let land = land.map(|index| &self.circuit.lands[index]);
        let shape = land.map_or(LandShape::Round, |land| land.shape);
        let size = land.map_or(V2::new(pad.size.x, pad.size.y), |land| land.size);
        let centre = match land {
            Some(land) if shape != LandShape::Other => centre_of(&land.copper),
            Some(land) => inner_point(&land.copper),
            None => pad.at,
        };
        let mut angle = match shape {
            LandShape::Rect { angle, .. } => angle,
            _ => 0.0,
        };
        let drill = hole.map(|hole| match hole.slot_length() {
            None => (hole.drill, hole.drill),
            Some(length) => {
                let direction = angle_of(hole.start, hole.end);
                let across = (direction - angle).rem_euclid(180.0);
                if across < 1.0 || across > 179.0 {
                    (length, hole.drill)
                } else if (across - 90.0).abs() < 1.0 {
                    (hole.drill, length)
                } else {
                    if shape == LandShape::Round {
                        angle = direction;
                    }
                    (length, hole.drill)
                }
            }
        });
        let at = hole.map_or(centre, |hole| hole.centre());
        let offset = turned(centre - at, -angle);
        let plated = hole.is_none_or(|hole| hole.plated);
        let kind = match (hole.is_some(), plated) {
            (false, _) => "smd",
            (true, true) => "thru_hole",
            (true, false) => "np_thru_hole",
        };
        let mut extra = String::new();
        let custom = shape == LandShape::Other && land.is_some();
        let (word, width, height) = match shape {
            LandShape::Round if land.is_none() && drill.is_some_and(|(width, height)| width != height) => {
                let (width, height) = drill.unwrap_or_default();
                ("oval", width, height)
            }
            LandShape::Round => ("circle", size.x, size.x),
            LandShape::Rect { width, height, radius: 0, .. } => ("rect", width, height),
            LandShape::Rect { width, height, radius, .. } => {
                let _ = write!(extra, " (roundrect_rratio {:.6})", (f64::from(radius) / f64::from(width.min(height))).min(0.5));
                ("roundrect", width, height)
            }
            LandShape::Oval => ("oval", size.x, size.y),
            LandShape::Other => ("custom", 1000, 1000),
        };
        if let Some(land) = land.filter(|_| custom) {
            extra.push_str(" (options (clearance outline) (anchor circle)) (primitives");
            for points in outlines(&land.copper) {
                let _ = write!(extra, " (gr_poly {} (width 0) (fill yes))", points_text(&points, at));
            }
            extra.push(')');
        }
        let mut drilled = String::new();
        if let Some((x, y)) = drill {
            drilled = if x == y { format!(" (drill {}", mm(x)) } else { format!(" (drill oval {} {}", mm(x), mm(y)) };
            if shape != LandShape::Other && (offset.x.abs() > 1000 || offset.y.abs() > 1000) {
                let _ = write!(drilled, " (offset {} {})", mm(offset.x), mm(offset.y));
            }
            drilled.push(')');
        }
        let cell = opens.cell(centre);
        let bottom = land.is_some_and(|land| self.layers[land.layer] == "B.Cu");
        let layers = if hole.is_some() {
            let opened = opens.mask[0].is_none() && opens.mask[1].is_none() || opens.mask.iter().flatten().any(|mask| mask.contains(&cell));
            if opened || !plated { "\"*.Cu\" \"*.Mask\"".to_owned() } else { "\"*.Cu\"".to_owned() }
        } else {
            let side = usize::from(bottom);
            let own = land.map_or(if bottom { "B.Cu" } else { "F.Cu" }, |land| self.layers[land.layer].as_str());
            let mut layers = quoted(own);
            let prefix = if bottom { "B" } else { "F" };
            if own == "F.Cu" || own == "B.Cu" {
                if opens.paste[side].as_ref().is_some_and(|paste| paste.contains(&cell)) {
                    let _ = write!(layers, " \"{prefix}.Paste\"");
                }
                if opens.mask[side].as_ref().is_none_or(|mask| mask.contains(&cell)) {
                    let _ = write!(layers, " \"{prefix}.Mask\"");
                }
            }
            layers
        };
        let net = if plated { self.net(pad.net) } else { String::new() };
        let turn = if angle == 0.0 { String::new() } else { format!(" {angle:.4}") };
        let _ = writeln!(
            self.out,
            "\t\t(pad {} {kind} {word} (at {} {}{turn}) (size {} {}){drilled} (layers {layers}){extra}{net})",
            quoted(number),
            mm(at.x - origin.x),
            mm(at.y - origin.y),
            mm(width),
            mm(height)
        );
    }

    fn footprint(&mut self, reference: &str, pads: &[(String, &Pad)], opens: &Openings) {
        let origin = pads[0].1.at;
        let through = pads.iter().any(|(_, pad)| pad.hole.is_some());
        let side = if pads.iter().all(|(_, pad)| pad.side == Side::Bottom) { "B" } else { "F" };
        let _ = writeln!(self.out, "\t(footprint {} (layer \"{side}.Cu\") (at {} {})", quoted(&format!("Gerber:{reference}")), mm(origin.x), mm(origin.y));
        let _ = writeln!(self.out, "\t\t(property \"Reference\" {} (at 0 0) (layer \"{side}.SilkS\") (hide yes) (effects (font (size 1 1) (thickness 0.15))))", quoted(reference));
        let _ = writeln!(self.out, "\t\t(property \"Value\" \"\" (at 0 0) (layer \"{side}.Fab\") (hide yes) (effects (font (size 1 1) (thickness 0.15))))");
        let _ = writeln!(self.out, "\t\t(attr {})", if through { "through_hole" } else { "smd" });
        for (number, pad) in pads {
            let area = |index: &usize| {
                let size = self.circuit.lands[*index].size;
                i64::from(size.x) * i64::from(size.y)
            };
            let main = pad.lands.iter().copied().min_by_key(area);
            self.pad(number, pad, main, pad.hole.is_some(), origin, opens);
            let Some(main) = main else { continue };
            let size = self.circuit.lands[main].size;
            for &other in &pad.lands {
                let land = &self.circuit.lands[other];
                if other != main && (land.size.x > size.x + 2000 || land.size.y > size.y + 2000) {
                    self.pad(number, pad, Some(other), false, origin, opens);
                }
            }
        }
        self.out.push_str("\t)\n");
    }
}

struct Openings {
    mask: [Option<BTreeSet<(i32, i32)>>; 2],
    paste: [Option<BTreeSet<(i32, i32)>>; 2],
}

impl Openings {
    fn cell(&self, at: V2) -> (i32, i32) {
        ((at.x + 2500).div_euclid(5000), (at.y + 2500).div_euclid(5000))
    }

    fn new(graphics: &[FabFile]) -> Openings {
        let mut opens = Openings { mask: [None, None], paste: [None, None] };
        for file in graphics {
            let (list, side) = match file.layer {
                F_MASK => (&mut opens.mask, 0),
                B_MASK => (&mut opens.mask, 1),
                F_PASTE => (&mut opens.paste, 0),
                B_PASTE => (&mut opens.paste, 1),
                _ => continue,
            };
            let mut cells = BTreeSet::new();
            for item in &file.image.items {
                if !matches!(item.shape, Shape::Flash { .. } | Shape::Region { .. }) {
                    continue;
                }
                let Some(geo) = file.image.prepare(item) else { continue };
                let bounds = geo.bounds();
                let at = nm([(bounds.min_x + bounds.max_x) / 2.0, (bounds.min_y + bounds.max_y) / 2.0]);
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        cells.insert(((at.x + 2500).div_euclid(5000) + dx, (at.y + 2500).div_euclid(5000) + dy));
                    }
                }
            }
            list[side] = Some(cells);
        }
        opens
    }
}

fn rows<'a>(loose: &[&'a Pad]) -> Vec<Vec<&'a Pad>> {
    let mut kinds: BTreeMap<(u8, bool, i32, i32, &str), Vec<&'a Pad>> = BTreeMap::new();
    for &pad in loose {
        kinds.entry((pad.side as u8, pad.hole.is_some(), pad.size.x, pad.size.y, pad.shape.name())).or_default().push(pad);
    }
    let mut groups = Vec::new();
    for mut left in kinds.into_values() {
        for vertical in [false, true] {
            let along = |pad: &Pad| if vertical { pad.at.y } else { pad.at.x };
            let across = |pad: &Pad| if vertical { pad.at.x } else { pad.at.y };
            left.sort_by_key(|pad| (across(pad), along(pad)));
            let mut single = Vec::new();
            let mut run: Vec<&Pad> = Vec::new();
            let mut close = |run: &mut Vec<&'a Pad>, single: &mut Vec<&'a Pad>| {
                if run.len() > 1 {
                    groups.push(std::mem::take(run));
                } else {
                    single.append(run);
                }
            };
            for pad in left {
                let fits = run.last().is_none_or(|last| {
                    let step = along(pad) - along(last);
                    (across(pad) - across(last)).abs() <= SAME_LINE
                        && step > 0
                        && step <= ROW_PITCH
                        && run.len().checked_sub(2).is_none_or(|before| (step - (along(last) - along(run[before]))).abs() <= 2 * SAME_LINE)
                });
                if !fits {
                    close(&mut run, &mut single);
                }
                run.push(pad);
            }
            close(&mut run, &mut single);
            left = single;
        }
        groups.extend(left.into_iter().map(|pad| vec![pad]));
    }
    groups.sort_by_key(|group| (group[0].at.y, group[0].at.x));
    groups
}

fn net_names(circuit: &Circuit) -> Vec<String> {
    let mut used: BTreeSet<String> = circuit.nets.iter().map(|net| net.name.clone()).collect();
    let mut seen = BTreeSet::new();
    circuit
        .nets
        .iter()
        .enumerate()
        .map(|(index, net)| {
            let base = if net.name.is_empty() { format!("N${}", index + 1) } else { net.name.clone() };
            if seen.insert(base.clone()) {
                used.insert(base.clone());
                return base;
            }
            let mut copy = 2;
            while !used.insert(format!("{base}_{copy}")) {
                copy += 1;
            }
            format!("{base}_{copy}")
        })
        .collect()
}

fn graphics_of(circuit: &Circuit, copper_count: i32, opens: &Openings) -> String {
    let pads: BTreeSet<(i32, i32)> = circuit.lands.iter().map(|land| opens.cell(land.at)).chain(circuit.holes.iter().map(|hole| opens.cell(hole.centre()))).collect();
    let images: Vec<(PcbLayerId, super::image::GerberImage)> = circuit
        .graphics
        .iter()
        .filter(|file| !matches!(file.layer, F_PASTE | B_PASTE))
        .map(|file| {
            let mut image = file.image.clone();
            if matches!(file.layer, F_MASK | B_MASK) {
                image.items.retain(|item| !matches!(item.shape, Shape::Flash { .. }) || !pads.contains(&opens.cell(item_start(&file.image, item))));
            }
            (file.layer, image)
        })
        .collect();
    let layers: Vec<ExportLayer> = images.iter().map(|(layer, image)| ExportLayer { image, excellon: false, pcb_layer: layer.0 }).collect();
    let mut text = export_pcb(&layers, copper_count);
    text.truncate(text.trim_end().len() - 1);
    text
}

pub fn board_text(circuit: &Circuit) -> String {
    let inner = circuit.copper.iter().filter(|file| file.layer.is_copper()).map(|file| (file.layer.0 - crate::pcb::layer::IN1_CU.0) / 2 + 3).max().unwrap_or(2);
    let count = (circuit.copper.len() as i32).max(inner).max(2);
    let count = count + (count & 1);
    let opens = Openings::new(&circuit.graphics);
    let layers: Vec<String> = if circuit.copper.is_empty() {
        copper_stack(2).iter().map(|layer| layer.name()).collect()
    } else {
        circuit.copper.iter().map(|file| file.layer.name()).collect()
    };
    let mut writer = Writer { circuit, names: net_names(circuit), layers, out: graphics_of(circuit, count, &opens) };
    for (layer, file) in circuit.copper.iter().enumerate() {
        writer.copper(layer, file);
    }
    let mut parts: BTreeMap<&str, Vec<&Pad>> = BTreeMap::new();
    let mut loose = Vec::new();
    for pad in &circuit.pads {
        if pad.via {
            writer.via(pad);
        } else if pad.part.is_empty() {
            loose.push(pad);
        } else {
            parts.entry(&pad.part).or_default().push(pad);
        }
    }
    for (reference, pads) in &parts {
        let numbered: Vec<(String, &Pad)> = pads.iter().map(|&pad| (pad.pin.clone(), pad)).collect();
        writer.footprint(reference, &numbered, &opens);
    }
    let mut next = 0;
    for group in rows(&loose) {
        let reference = loop {
            next += 1;
            let reference = format!("P{next}");
            if !parts.contains_key(reference.as_str()) {
                break reference;
            }
        };
        let numbered: Vec<(String, &Pad)> = group.iter().enumerate().map(|(index, &pad)| ((index + 1).to_string(), pad)).collect();
        writer.footprint(&reference, &numbered, &opens);
    }
    let held: BTreeSet<usize> = circuit.pads.iter().filter_map(|pad| pad.hole).collect();
    let bare: Vec<usize> = (0..circuit.holes.len()).filter(|index| !held.contains(index)).collect();
    for (number, &index) in bare.iter().enumerate() {
        let hole = &circuit.holes[index];
        let pad = Pad { at: hole.centre(), size: V2::new(hole.drill, hole.drill), shape: LandShape::Round, side: Side::Through, hole: Some(index), lands: Vec::new(), net: 0, part: String::new(), pin: String::new(), via: false };
        writer.footprint(&format!("H{}", number + 1), &[(String::new(), &pad)], &opens);
    }
    writer.out.push_str(")\n");
    writer.out
}
