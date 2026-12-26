use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::copper::{Layer, arc_points, fits_a_board, geo_set, length_nm, nm};
use super::image::{ApertureKind, DrawItem, GerberImage, Shape};
use super::raster::Geo;
use super::x2::{NET_COMPONENT, NET_NET, NET_PAD, NetAttributes};
use super::{ExcellonDefaults, GerberError, find_known_gerbers_loaded, read_excellon, read_gerber, zip_entries};
use crate::geom::V2;
use crate::io_error::IoError;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::pcb::layer::{B_CU, B_MASK, ECO1_USER, EDGE_CUTS, F_CU, F_MASK, PcbLayerId};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LandShape {
    Round,
    Rect { width: i32, height: i32, angle: f64, radius: i32 },
    Oval,
    Other,
}

impl LandShape {
    pub fn name(self) -> &'static str {
        match self {
            LandShape::Round => "round",
            LandShape::Rect { .. } => "rect",
            LandShape::Oval => "oval",
            LandShape::Other => "other",
        }
    }
}

#[derive(Debug)]
pub struct Land {
    pub layer: usize,
    pub at: V2,
    pub size: V2,
    pub shape: LandShape,
    pub copper: ShapePolySet,
    pub attributes: NetAttributes,
    pub function: String,
}

#[derive(Debug)]
pub struct DrillHole {
    pub start: V2,
    pub end: V2,
    pub drill: i32,
    pub plated: bool,
    pub from: usize,
    pub to: usize,
    pub for_via: bool,
    pub function: String,
}

impl DrillHole {
    pub fn centre(&self) -> V2 {
        V2::new(((i64::from(self.start.x) + i64::from(self.end.x)) / 2) as i32, ((i64::from(self.start.y) + i64::from(self.end.y)) / 2) as i32)
    }

    pub fn slot_length(&self) -> Option<i32> {
        (self.start != self.end).then(|| (self.end - self.start).euclidean_norm() + self.drill)
    }

    fn samples(&self) -> Vec<V2> {
        let radius = f64::from(self.drill / 2 + 500);
        let mut points = vec![self.centre(), self.start, self.end];
        for end in [self.start, self.end] {
            for step in 0..8 {
                let angle = f64::from(step) * std::f64::consts::FRAC_PI_4;
                points.push(V2::new(end.x + (radius * angle.cos()).round() as i32, end.y + (radius * angle.sin()).round() as i32));
            }
        }
        points
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Bottom,
    Through,
    Inner,
}

impl Side {
    pub fn name(self) -> &'static str {
        match self {
            Side::Top => "top",
            Side::Bottom => "bottom",
            Side::Through => "through",
            Side::Inner => "inner",
        }
    }
}

#[derive(Debug)]
pub struct Pad {
    pub at: V2,
    pub size: V2,
    pub shape: LandShape,
    pub side: Side,
    pub hole: Option<usize>,
    pub lands: Vec<usize>,
    pub net: u32,
    pub part: String,
    pub pin: String,
    pub via: bool,
}

#[derive(Debug)]
pub struct Net {
    pub name: String,
    pub pads: Vec<usize>,
}

pub struct FabFile {
    pub name: String,
    pub layer: PcbLayerId,
    pub image: GerberImage,
}

pub struct Circuit {
    pub copper: Vec<FabFile>,
    pub graphics: Vec<FabFile>,
    pub drill_files: Vec<String>,
    pub unknown: Vec<String>,
    pub warnings: Vec<String>,
    pub outline: Option<(V2, V2)>,
    pub extent: Option<(V2, V2)>,
    pub holes: Vec<DrillHole>,
    pub lands: Vec<Land>,
    pub pads: Vec<Pad>,
    pub nets: Vec<Net>,
    pub bare_islands: usize,
    pub(super) layers: Vec<Layer>,
    pub(super) island_net: Vec<Vec<u32>>,
}

impl Circuit {
    pub fn net_at(&self, layer: usize, point: V2) -> u32 {
        self.layers[layer].island_at(point).map_or(0, |island| self.island_net[layer][island as usize])
    }

    pub fn holes_on_lands(&self) -> usize {
        const CELL: i32 = 100_000;
        let cell = |at: V2| (at.x.div_euclid(CELL), at.y.div_euclid(CELL));
        let lands: BTreeSet<(i32, i32)> = self.lands.iter().map(|land| cell(land.at)).collect();
        self.holes
            .iter()
            .filter(|hole| {
                let (x, y) = cell(hole.centre());
                (-1..=1).any(|dx| (-1..=1).any(|dy| lands.contains(&(x + dx, y + dy))))
            })
            .count()
    }

    pub fn copper_set(&self, layer: usize) -> ShapePolySet {
        let mut set = ShapePolySet::new();
        for island in &self.layers[layer].islands {
            let outline = set.new_outline();
            for point in &island.outer {
                set.append(*point, outline, -1);
            }
            for points in &island.holes {
                let hole = set.new_hole(outline);
                for point in points {
                    set.append(*point, outline, hole);
                }
            }
        }
        set
    }

    pub fn region_set(&self, layer: usize) -> ShapePolySet {
        let mut set = ShapePolySet::new();
        let image = &self.copper[layer].image;
        for item in image.items.iter().filter(|item| !item.clear && matches!(item.shape, Shape::Region { .. })) {
            if let Some(Geo::Polygon(points)) = image.prepare(item) {
                let outline = set.new_outline();
                for point in points {
                    set.append(nm(point), outline, -1);
                }
            }
        }
        set
    }

    pub fn outline_points(&self, spacing: i32) -> Vec<V2> {
        let Some(file) = self.graphics.iter().find(|file| file.layer == EDGE_CUTS) else { return Vec::new() };
        let mut points = Vec::new();
        for item in &file.image.items {
            let line: Vec<V2> = match file.image.prepare(item) {
                Some(Geo::Capsule { a, b, .. }) => vec![nm(a), nm(b)],
                Some(Geo::Arc { c, r, start, sweep, .. }) => arc_points(c, r, start, sweep, 10.0).into_iter().map(nm).collect(),
                Some(Geo::Polygon(outline)) => outline.into_iter().map(nm).collect(),
                _ => continue,
            };
            for pair in line.windows(2) {
                let length = (pair[1] - pair[0]).euclidean_norm();
                let steps = (length / spacing).clamp(1, 4000);
                for step in 0..=steps {
                    let at = |from: i32, to: i32| (i64::from(from) + (i64::from(to) - i64::from(from)) * i64::from(step) / i64::from(steps)) as i32;
                    points.push(V2::new(at(pair[0].x, pair[1].x), at(pair[0].y, pair[1].y)));
                }
            }
        }
        points
    }

    pub fn net_of(&self, layer: usize, point: V2, shape: &ShapePolySet) -> u32 {
        let copper = &self.layers[layer];
        copper.island_at(point).or_else(|| copper.island_overlapping(shape)).map_or(0, |island| self.island_net[layer][island as usize])
    }
}

fn entries(path: &Path) -> Result<(Vec<(String, Vec<u8>)>, Vec<String>), GerberError> {
    if path.is_dir() {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.path().is_file() && !name.starts_with('.') {
                files.push((name, std::fs::read(entry.path())?));
            }
        }
        files.sort_by(|a, b| a.0.cmp(&b.0));
        return Ok((files, Vec::new()));
    }
    let mut warnings = Vec::new();
    let mut files: Vec<(String, Vec<u8>)> = zip_entries(&std::fs::read(path)?)?
        .into_iter()
        .map(|entry| {
            warnings.extend(entry.warning);
            (entry.name.rsplit(['/', '\\']).next().unwrap_or_default().to_owned(), entry.data)
        })
        .filter(|(name, _)| !name.is_empty() && !name.starts_with('.'))
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok((files, warnings))
}

fn has(bytes: &[u8], text: &[u8]) -> bool {
    bytes.windows(text.len()).any(|window| window == text)
}

pub fn is_drill_text(name: &str, bytes: &[u8]) -> bool {
    let extension = name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    !has(bytes, b"%FS") && (has(bytes, b"M48") && (has(bytes, b"M30") || has(bytes, b"M00")) || super::is_excellon(bytes) || matches!(extension.as_str(), "drl" | "xln" | "exc") && has(bytes, b"T"))
}

fn is_gerber_text(bytes: &[u8]) -> bool {
    has(bytes, b"%FS") || has(bytes, b"%MO") || super::is_rs274(bytes)
}

pub fn is_fabrication_set(path: &Path) -> bool {
    let zip = path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("zip"));
    (path.is_dir() || zip && path.is_file()) && entries(path).is_ok_and(|(files, _)| files.iter().any(|(_, bytes)| has(bytes, b"%FS")))
}

fn guessed_layer(name: &str) -> Option<PcbLayerId> {
    let lower = name.to_ascii_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    if says(&["outline", "profile", "edge", "board_shape"]) {
        return Some(EDGE_CUTS);
    }
    if says(&["mask", "silk", "paste", "legend", "stencil", "drill"]) {
        return None;
    }
    if says(&["top_copper", "topcopper", "copper_top", "top.gbr", "front_copper"]) || lower.ends_with(".cmp") {
        Some(F_CU)
    } else if says(&["bottom_copper", "bottomcopper", "copper_bottom", "bottom.gbr", "back_copper"]) || lower.ends_with(".sol") {
        Some(B_CU)
    } else {
        None
    }
}

fn tool_functions(text: &[u8]) -> BTreeMap<i32, String> {
    let mut found = BTreeMap::new();
    let mut function = String::new();
    for line in String::from_utf8_lossy(text).lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix(';') {
            let rest = rest.trim_start();
            if let Some(value) = rest.strip_prefix("#@! TA.AperFunction,") {
                function = value.to_owned();
            } else if rest.starts_with("#@! TD") {
                function.clear();
            } else if let Some(value) = rest.strip_prefix("TYPE=") {
                function = if value.starts_with("NON") { "NonPlated".to_owned() } else { "Plated".to_owned() };
            }
        } else if let Some(tool) = line.strip_prefix('T')
            && let Some(at) = tool.find('C')
            && let Ok(number) = tool[..at].split(['F', 'S']).next().unwrap_or_default().parse::<i32>()
        {
            found.insert(number + super::image::FIRST_DCODE, function.clone());
        }
    }
    found
}

struct DrillSource {
    name: String,
    image: GerberImage,
    functions: BTreeMap<i32, String>,
}

const FARTHEST_HOLE: u32 = 2_000_000_000;

fn drill_holes(source: &DrillSource, copper_count: usize, holes: &mut Vec<(DrillHole, Option<bool>)>) {
    let image = &source.image;
    let file_function = image.drill_comment_function.as_ref().or(image.file_function.as_ref());
    let kind = file_function.map(|f| f.file_type().to_ascii_lowercase()).unwrap_or_default();
    let lower = source.name.to_ascii_lowercase();
    let file_plated = match kind.as_str() {
        "plated" => Some(true),
        "nonplated" => Some(false),
        _ if lower.contains("npth") || lower.contains("nonplated") || lower.contains("non_plated") => Some(false),
        _ if lower.contains("pth") || lower.contains("plated") => Some(true),
        _ => None,
    };
    let span = file_function.and_then(|f| {
        let from: usize = f.params.get(2)?.parse().ok()?;
        let to: usize = f.params.get(3)?.parse().ok()?;
        (from >= 1 && to >= 1).then(|| (from.min(to) - 1, from.max(to) - 1))
    });
    let last = copper_count.saturating_sub(1);
    let (from, to) = span.map_or((0, last), |(from, to)| (from.min(last), to.min(last)));
    for item in &image.items {
        let (start, end) = match &item.shape {
            Shape::Flash { position } => (*position, *position),
            Shape::Line { start, end } | Shape::Arc { start, end, .. } => (*start, *end),
            Shape::Region { .. } => continue,
        };
        let params = image.params_of(item);
        let place = |point: V2| {
            let mapped = image.ab_position(&params, point);
            nm([f64::from(mapped.x), f64::from(mapped.y)])
        };
        let function = source.functions.get(&item.dcode).cloned().or_else(|| image.apertures.get(&item.dcode).map(|a| a.function.clone())).unwrap_or_default();
        let plated = if function.starts_with("NonPlated") {
            Some(false)
        } else if function.starts_with("Plated") {
            Some(true)
        } else {
            file_plated
        };
        let drill = length_nm(f64::from(item.size.x));
        let for_via = function.contains("ViaDrill");
        let (start, end) = (place(start), place(end));
        let far = |value: i32| value.unsigned_abs() > FARTHEST_HOLE;
        if [start.x, start.y, end.x, end.y, drill].into_iter().any(far) {
            continue;
        }
        holes.push((DrillHole { start, end, drill, plated: false, from, to, for_via, function }, plated));
    }
}

fn land_shape(image: &GerberImage, item: &DrawItem, copper: &ShapePolySet) -> (LandShape, V2) {
    let bounds = copper_bounds(copper).map_or(V2::ZERO, |(min, max)| max - min);
    let Some(aperture) = image.apertures.get(&item.dcode) else { return (LandShape::Other, bounds) };
    let size = V2::new(length_nm(f64::from(aperture.size.x)), length_nm(f64::from(aperture.size.y)));
    match aperture.kind {
        ApertureKind::Circle => (LandShape::Round, V2::new(size.x, size.x)),
        ApertureKind::Rect => (LandShape::Rect { width: size.x, height: size.y, angle: 0.0, radius: 0 }, size),
        ApertureKind::Oval => (if size.x == size.y { LandShape::Round } else { LandShape::Oval }, size),
        ApertureKind::Polygon => (LandShape::Other, bounds),
        ApertureKind::Macro => {
            let name = aperture.macro_index.and_then(|index| image.macros.get(index)).map_or("", |m| m.name.as_str());
            let unit = if image.metric { 1e6 } else { 25.4e6 };
            let p: Vec<f64> = aperture.macro_params.iter().map(|value| value * unit).collect();
            if name.starts_with("RoundRect") && p.len() >= 9 {
                let radius = p[0];
                let first = (p[3] - p[1], p[4] - p[2]);
                let second = (p[5] - p[3], p[6] - p[4]);
                let degrees = first.1.atan2(first.0).to_degrees().rem_euclid(180.0);
                (rect_shape(first.0.hypot(first.1) + 2.0 * radius, second.0.hypot(second.1) + 2.0 * radius, degrees, radius), bounds)
            } else if name.starts_with("RotRect") && p.len() >= 3 {
                (rect_shape(p[0], p[1], (p[2] / unit).rem_euclid(180.0), 0.0), bounds)
            } else {
                (LandShape::Other, bounds)
            }
        }
    }
}

fn rect_shape(width: f64, height: f64, degrees: f64, radius: f64) -> LandShape {
    let (width, height, angle) = if (degrees - 90.0).abs() < 0.001 {
        (height, width, 0.0)
    } else if degrees < 0.001 || degrees > 179.999 {
        (width, height, 0.0)
    } else {
        (width, height, degrees)
    };
    LandShape::Rect { width: width.round() as i32, height: height.round() as i32, angle, radius: radius.round() as i32 }
}

fn copper_bounds(copper: &ShapePolySet) -> Option<(V2, V2)> {
    bounds_of((0..copper.outline_count()).flat_map(|index| copper.coutline(index).cpoints().iter().copied()))
}

fn bounds_of(points: impl IntoIterator<Item = V2>) -> Option<(V2, V2)> {
    points.into_iter().fold(None, |found, p| {
        let (min, max) = found.unwrap_or((p, p));
        Some((V2::new(min.x.min(p.x), min.y.min(p.y)), V2::new(max.x.max(p.x), max.y.max(p.y))))
    })
}

fn centreline(image: &GerberImage) -> Vec<V2> {
    let mut points = Vec::new();
    for item in &image.items {
        match image.prepare(item) {
            Some(Geo::Capsule { a, b, .. }) => points.extend([nm(a), nm(b)]),
            Some(Geo::Arc { c, r, start, sweep, .. }) => points.extend(arc_points(c, r, start, sweep, 10.0).into_iter().map(nm)),
            Some(Geo::Polygon(outline)) => points.extend(outline.into_iter().map(nm)),
            Some(Geo::Disc { c, .. }) => points.push(nm(c)),
            _ => {}
        }
    }
    points
}

pub(super) fn item_start(image: &GerberImage, item: &DrawItem) -> V2 {
    let point = match &item.shape {
        Shape::Flash { position } => *position,
        Shape::Line { start, .. } | Shape::Arc { start, .. } => *start,
        Shape::Region { outline } => outline.first().copied().unwrap_or(V2::ZERO),
    };
    let mapped = image.ab_position(&image.params_of(item), point);
    nm([f64::from(mapped.x), f64::from(mapped.y)])
}

struct Sets(Vec<usize>);

impl Sets {
    fn find(&mut self, mut node: usize) -> usize {
        while self.0[node] != node {
            self.0[node] = self.0[self.0[node]];
            node = self.0[node];
        }
        node
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        self.0[a.max(b)] = a.min(b);
    }
}

struct Read {
    copper: Vec<FabFile>,
    graphics: Vec<FabFile>,
    drills: Vec<DrillSource>,
    unknown: Vec<String>,
    warnings: Vec<String>,
}

fn sort_files(path: &Path, defaults: ExcellonDefaults) -> Result<Read, GerberError> {
    let mut gerbers: Vec<(String, GerberImage)> = Vec::new();
    let (files, warnings) = entries(path)?;
    let mut read = Read { copper: Vec::new(), graphics: Vec::new(), drills: Vec::new(), unknown: Vec::new(), warnings };
    for (name, bytes) in files {
        if name.to_ascii_lowercase().ends_with(".gbrjob") {
            continue;
        }
        if is_drill_text(&name, &bytes) {
            let image = read_excellon(&bytes, defaults)?;
            read.drills.push(DrillSource { functions: tool_functions(&bytes), name, image });
        } else if is_gerber_text(&bytes) {
            let image = read_gerber(&bytes)?;
            if image.file_function.as_ref().is_some_and(|f| f.is_drill_file()) {
                read.drills.push(DrillSource { functions: BTreeMap::new(), name, image });
            } else {
                gerbers.push((name, image));
            }
        } else {
            read.unknown.push(name);
        }
    }
    let named: Vec<(&str, &GerberImage)> = gerbers.iter().map(|(name, image)| (name.as_str(), image)).collect();
    let (mut mapping, _) = find_known_gerbers_loaded(&named);
    for (index, (name, _)) in gerbers.iter().enumerate() {
        if mapping[index] < 0
            && let Some(layer) = guessed_layer(name)
            && !mapping.contains(&layer.0)
        {
            mapping[index] = layer.0;
        }
    }
    if !mapping.contains(&EDGE_CUTS.0)
        && let Some(mechanical) = mapping.iter().position(|&layer| layer == ECO1_USER.0)
    {
        mapping[mechanical] = EDGE_CUTS.0;
    }
    let mut taken = BTreeSet::new();
    for ((name, image), layer) in gerbers.into_iter().zip(mapping) {
        if layer < 0 || !taken.insert(layer) {
            read.unknown.push(name);
            continue;
        }
        let file = FabFile { name, layer: PcbLayerId(layer), image };
        if !file.layer.is_copper() {
            read.graphics.push(file);
        } else if file.image.items.iter().filter_map(|item| file.image.prepare(item)).all(|geo| fits_a_board(&geo)) {
            read.copper.push(file);
        } else {
            return Err(GerberError::Refused(IoError::new(format!("The copper of {} reaches further than a board can", file.name))));
        }
    }
    let order = |layer: PcbLayerId| match layer {
        F_CU => 0,
        B_CU => i32::MAX,
        other => other.0,
    };
    read.copper.sort_by_key(|file| order(file.layer));
    Ok(read)
}

fn lands_of(copper: &[FabFile]) -> Vec<Land> {
    let mut lands = Vec::new();
    for (layer, file) in copper.iter().enumerate() {
        let image = &file.image;
        let mut seen = BTreeSet::new();
        for item in &image.items {
            if image.is_clear(item) {
                continue;
            }
            let attributes = image.attributes.get(item.attributes as usize).cloned().unwrap_or_default();
            let flash = matches!(item.shape, Shape::Flash { .. });
            if !flash && !(matches!(item.shape, Shape::Region { .. }) && attributes.kind & NET_PAD != 0) {
                continue;
            }
            let Some(geo) = image.prepare(item) else { continue };
            let set = geo_set(&geo);
            let Some((min, max)) = copper_bounds(&set) else { continue };
            let at = if flash { item_start(image, item) } else { V2::new(min.x + (max.x - min.x) / 2, min.y + (max.y - min.y) / 2) };
            if !seen.insert((at.x, at.y, min.x, min.y, max.x, max.y)) {
                continue;
            }
            let (shape, size) = if flash { land_shape(image, item, &set) } else { (LandShape::Other, max - min) };
            let function = if flash { image.apertures.get(&item.dcode).map(|a| a.function.clone()).unwrap_or_default() } else { item.aperture_function.clone() };
            lands.push(Land { layer, at, size, shape, copper: set, attributes, function });
        }
    }
    lands
}

fn covers(land: &Land, point: V2) -> bool {
    (0..land.copper.outline_count()).any(|index| {
        let outline = land.copper.coutline(index).cpoints().to_vec();
        let island = super::copper::Island { outer: outline, holes: Vec::new(), min: V2::ZERO, max: V2::ZERO };
        island.contains(point)
    })
}

fn claim(holes: &[DrillHole], lands: &[Land]) -> (Vec<Vec<usize>>, Vec<bool>) {
    let mut by_cell: BTreeMap<(i32, i32), Vec<usize>> = BTreeMap::new();
    const CELL: i32 = 5_000_000;
    let mut wide = Vec::new();
    for (index, land) in lands.iter().enumerate() {
        match copper_bounds(&land.copper) {
            Some((min, max)) if (max.x - min.x) < CELL * 4 && (max.y - min.y) < CELL * 4 => {
                for x in min.x.div_euclid(CELL)..=max.x.div_euclid(CELL) {
                    for y in min.y.div_euclid(CELL)..=max.y.div_euclid(CELL) {
                        by_cell.entry((x, y)).or_default().push(index);
                    }
                }
            }
            _ => wide.push(index),
        }
    }
    let mut taken = vec![false; lands.len()];
    let mut claimed = vec![Vec::new(); holes.len()];
    for exact in [true, false] {
        for (number, hole) in holes.iter().enumerate() {
            let centre = hole.centre();
            let mut near: Vec<usize> = by_cell.get(&(centre.x.div_euclid(CELL), centre.y.div_euclid(CELL))).into_iter().flatten().chain(&wide).copied().collect();
            near.retain(|&index| {
                let land = &lands[index];
                !taken[index] && land.layer >= hole.from && land.layer <= hole.to && ((land.at - centre).euclidean_norm() <= 1000 || !exact && covers(land, centre))
            });
            near.sort_by_key(|&index| {
                let land = &lands[index];
                (land.layer, (land.at - centre).euclidean_norm(), !land.function.starts_with("ViaPad"), i64::from(land.size.x) * i64::from(land.size.y))
            });
            for index in near {
                if claimed[number].iter().any(|&other: &usize| lands[other].layer == lands[index].layer) {
                    continue;
                }
                taken[index] = true;
                claimed[number].push(index);
            }
        }
    }
    (claimed, taken)
}

fn mask_opens(graphics: &[FabFile], layer: PcbLayerId) -> Option<BTreeSet<(i32, i32)>> {
    let file = graphics.iter().find(|file| file.layer == layer)?;
    Some(file.image.items.iter().filter(|item| matches!(item.shape, Shape::Flash { .. })).map(|item| {
        let at = item_start(&file.image, item);
        (at.x / 2000, at.y / 2000)
    }).collect())
}

fn is_via(hole: &DrillHole, lands: &[&Land], opened: bool, any_mask: bool) -> bool {
    if !hole.plated || hole.start != hole.end || lands.is_empty() {
        return false;
    }
    if lands.iter().any(|land| land.attributes.kind & (NET_PAD | NET_COMPONENT) != 0 && !land.attributes.component.is_empty() || land.function.starts_with("ComponentPad") || land.shape != LandShape::Round) {
        return false;
    }
    let size = lands.iter().map(|land| land.size.x).min().unwrap_or(0);
    hole.for_via
        || lands.iter().any(|land| land.function.starts_with("ViaPad"))
        || any_mask && !opened && hole.drill <= 800_000 && size <= 1_600_000
        || hole.drill <= if any_mask { 400_000 } else { 500_000 } && size <= 1_000_000
}

pub fn read_circuit(path: &Path) -> Result<Circuit, GerberError> {
    read_circuit_with(path, ExcellonDefaults::default())
}

pub fn read_circuit_with(path: &Path, defaults: ExcellonDefaults) -> Result<Circuit, GerberError> {
    let Read { copper, graphics, drills, mut unknown, warnings } = sort_files(path, defaults)?;
    if copper.is_empty() && drills.is_empty() && graphics.is_empty() {
        return Err(GerberError::Archive(format!("{} holds no Gerber or drill file that Kelvin reads", path.display())));
    }
    unknown.sort();
    let mut found = Vec::new();
    for drill in &drills {
        drill_holes(drill, copper.len(), &mut found);
    }
    let lands = lands_of(&copper);
    let mut holes: Vec<DrillHole> = found
        .into_iter()
        .map(|(mut hole, plated)| {
            hole.plated = plated.unwrap_or_else(|| lands.iter().any(|land| land.size.x.min(land.size.y) > hole.drill && covers(land, hole.centre())));
            hole
        })
        .collect();
    holes.sort_by_key(|hole| (hole.centre().y, hole.centre().x, hole.drill));
    let layers: Vec<Layer> = copper.iter().map(|file| Layer::build(&file.image)).collect();
    let mut offsets = Vec::with_capacity(layers.len());
    let mut total = 0;
    for layer in &layers {
        offsets.push(total);
        total += layer.islands.len();
    }
    let land_island: Vec<Option<usize>> = lands
        .iter()
        .map(|land| {
            let layer = &layers[land.layer];
            layer.island_at(land.at).or_else(|| layer.island_overlapping(&land.copper)).map(|island| offsets[land.layer] + island as usize)
        })
        .collect();
    let (claimed, taken) = claim(&holes, &lands);
    let mut sets = Sets((0..total + lands.len() + holes.len()).collect());
    for (index, island) in land_island.iter().enumerate() {
        if let Some(island) = island {
            sets.join(total + index, *island);
        }
    }
    for (number, hole) in holes.iter().enumerate() {
        if !hole.plated {
            continue;
        }
        let node = total + lands.len() + number;
        for &land in &claimed[number] {
            sets.join(node, total + land);
        }
        for point in hole.samples() {
            for layer in hole.from..=hole.to.min(layers.len().saturating_sub(1)) {
                if let Some(island) = layers.get(layer).and_then(|l| l.island_at(point)) {
                    sets.join(node, offsets[layer] + island as usize);
                }
            }
        }
    }
    let top_mask = mask_opens(&graphics, F_MASK);
    let bottom_mask = mask_opens(&graphics, B_MASK);
    let any_mask = top_mask.is_some() || bottom_mask.is_some();
    let last = copper.len().saturating_sub(1);
    let side_of = |layer: usize| match copper[layer].layer {
        F_CU => Side::Top,
        B_CU => Side::Bottom,
        _ => Side::Inner,
    };
    let mut pads: Vec<(Pad, usize)> = Vec::new();
    for (number, hole) in holes.iter().enumerate() {
        let group = &claimed[number];
        let node = total + lands.len() + number;
        let touches_copper = sets.find(node) != node || hole.samples().iter().any(|&p| (hole.from..=hole.to.min(last)).any(|l| layers.get(l).is_some_and(|layer| layer.island_at(p).is_some())));
        if group.is_empty() && !(hole.plated && touches_copper) {
            continue;
        }
        let mine: Vec<&Land> = group.iter().map(|&i| &lands[i]).collect();
        let front = mine.iter().find(|land| land.layer == 0).or_else(|| mine.first()).copied();
        let cell = |at: V2| (at.x / 2000, at.y / 2000);
        let opened = front.is_some_and(|land| [&top_mask, &bottom_mask].into_iter().flatten().any(|mask| mask.contains(&cell(land.at))));
        let named = mine.iter().find(|land| land.attributes.kind & NET_PAD != 0).or_else(|| mine.first());
        let pad = Pad {
            at: front.map_or(hole.centre(), |land| land.at),
            size: front.map_or(V2::new(hole.drill, hole.drill), |land| land.size),
            shape: front.map_or(LandShape::Round, |land| land.shape),
            side: Side::Through,
            hole: Some(number),
            lands: group.clone(),
            net: 0,
            part: named.map(|land| land.attributes.component.clone()).unwrap_or_default(),
            pin: named.map(|land| land.attributes.pad_name.clone()).unwrap_or_default(),
            via: is_via(hole, &mine, opened, any_mask),
        };
        pads.push((pad, node));
    }
    for (index, land) in lands.iter().enumerate() {
        if taken[index] {
            continue;
        }
        let pad = Pad {
            at: land.at,
            size: land.size,
            shape: land.shape,
            side: side_of(land.layer),
            hole: None,
            lands: vec![index],
            net: 0,
            part: land.attributes.component.clone(),
            pin: land.attributes.pad_name.clone(),
            via: false,
        };
        pads.push((pad, total + index));
    }
    pads.sort_by_key(|(pad, _)| (pad.at.y, pad.at.x, pad.side as u8));
    let mut names: BTreeMap<usize, BTreeMap<String, usize>> = BTreeMap::new();
    for (layer, file) in copper.iter().enumerate() {
        for item in &file.image.items {
            let Some(attributes) = file.image.attributes.get(item.attributes as usize) else { continue };
            if attributes.kind & NET_NET == 0 || attributes.net_name.is_empty() || attributes.net_name == "N/C" || file.image.is_clear(item) {
                continue;
            }
            let point = item_start(&file.image, item);
            let island = layers[layer].island_at(point).or_else(|| layers[layer].island_overlapping(&super::copper::item_set(&file.image, item)));
            if let Some(island) = island {
                let root = sets.find(offsets[layer] + island as usize);
                *names.entry(root).or_default().entry(attributes.net_name.clone()).or_default() += 1;
            }
        }
    }
    let mut nets: Vec<Net> = Vec::new();
    let mut numbers: BTreeMap<usize, u32> = BTreeMap::new();
    let mut out = Vec::with_capacity(pads.len());
    for (index, (mut pad, node)) in pads.into_iter().enumerate() {
        let root = sets.find(node);
        let number = *numbers.entry(root).or_insert_with(|| {
            let name = names.get(&root).and_then(|found| found.iter().max_by_key(|(_, count)| **count)).map(|(name, _)| name.clone()).unwrap_or_default();
            nets.push(Net { name, pads: Vec::new() });
            nets.len() as u32
        });
        pad.net = number;
        nets[number as usize - 1].pads.push(index);
        out.push(pad);
    }
    let mut bare = BTreeSet::new();
    let island_net: Vec<Vec<u32>> = layers
        .iter()
        .enumerate()
        .map(|(layer, l)| {
            (0..l.islands.len())
                .map(|island| {
                    let root = sets.find(offsets[layer] + island);
                    numbers.get(&root).copied().unwrap_or_else(|| {
                        bare.insert(root);
                        0
                    })
                })
                .collect()
        })
        .collect();
    let outline = graphics.iter().find(|file| file.layer == EDGE_CUTS).and_then(|file| bounds_of(centreline(&file.image)));
    let extent = outline.or_else(|| {
        bounds_of(layers.iter().flat_map(|layer| layer.islands.iter().flat_map(|island| [island.min, island.max])).chain(holes.iter().flat_map(|hole| [hole.start, hole.end])))
    });
    Ok(Circuit {
        drill_files: drills.into_iter().map(|drill| drill.name).collect(),
        copper,
        graphics,
        unknown,
        warnings,
        outline,
        extent,
        holes,
        lands,
        pads: out,
        nets,
        bare_islands: bare.len(),
        layers,
        island_net,
    })
}
