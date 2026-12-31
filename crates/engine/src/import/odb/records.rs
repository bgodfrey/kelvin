use std::collections::HashMap;

use crate::geom::V2;
use crate::pcb::units::ki_round;

const NM_PER_INCH: f64 = 25_400_000.0;
const NM_PER_MM: f64 = 1_000_000.0;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Scale {
    unit: f64,
    origin: V2,
}

impl Scale {
    const INCH: Scale = Scale { unit: NM_PER_INCH, origin: V2::ZERO };
    const MM: Scale = Scale { unit: NM_PER_MM, origin: V2::ZERO };

    fn named(text: &str) -> Option<Scale> {
        match text.trim().to_ascii_uppercase().as_str() {
            "MM" | "M" => Some(Scale::MM),
            "INCH" | "I" => Some(Scale::INCH),
            _ => None,
        }
    }

    fn length(self, value: f64) -> i32 {
        ki_round(value * self.unit)
    }

    fn symbol_unit(self) -> f64 {
        self.unit / 1000.0
    }

    fn point(self, x: &str, y: &str) -> Option<V2> {
        Some(self.origin + V2::new(self.length(number(x)?), self.length(-number(y)?)))
    }

    fn declared(line: &str) -> Option<Scale> {
        let line = line.trim();
        line.strip_prefix("UNITS=").or_else(|| line.strip_prefix("U ")).and_then(Scale::named)
    }

    fn of(text: &str, origin: V2) -> Scale {
        Scale { origin, ..text.lines().take(60).find_map(Scale::declared).unwrap_or(Scale::INCH) }
    }
}

fn number(text: &str) -> Option<f64> {
    text.parse::<f64>().ok().filter(|value| value.is_finite())
}

fn tokens(line: &str) -> Vec<&str> {
    line.split_whitespace().collect()
}

#[derive(Debug, Clone, Default)]
pub struct Block {
    pub kind: String,
    values: HashMap<String, String>,
}

impl Block {
    pub fn get(&self, key: &str) -> &str {
        self.values.get(key).map_or("", String::as_str)
    }
}

pub fn blocks(text: &str) -> Vec<Block> {
    let mut found: Vec<Block> = Vec::new();
    let mut open = false;
    for line in text.lines().map(str::trim) {
        if let Some(kind) = line.strip_suffix('{') {
            found.push(Block { kind: kind.trim().to_uppercase(), ..Block::default() });
            open = true;
        } else if line == "}" {
            open = false;
        } else if let (true, Some(block), Some((key, value))) = (open, found.last_mut(), line.split_once('=')) {
            block.values.insert(key.trim().to_uppercase(), value.trim().to_owned());
        }
    }
    found
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Edge {
    To(V2),
    Arc { end: V2, centre: V2, clockwise: bool },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Contour {
    pub start: V2,
    pub edges: Vec<Edge>,
    pub hole: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Turn {
    pub clockwise: f64,
    pub mirrored: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Form {
    Line { start: V2, end: V2, symbol: usize },
    Arc { start: V2, end: V2, centre: V2, clockwise: bool, symbol: usize },
    Pad { at: V2, symbol: usize, turn: Turn },
    Surface(Vec<Contour>),
    Text { at: V2, turn: Turn, size: V2, text: String },
    Unread,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrillUse {
    Plated,
    NonPlated,
    Via,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Feature {
    pub form: Form,
    pub negative: bool,
    pub drill: Option<DrillUse>,
    pub teardrop: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Features {
    pub symbols: HashMap<usize, (String, f64)>,
    pub items: Vec<Feature>,
}

fn turn(tokens: &[&str]) -> (Turn, usize) {
    let code = tokens.first().and_then(|text| text.parse::<u8>().ok()).unwrap_or(0);
    let angle = || tokens.get(1).and_then(|text| number(text)).unwrap_or(0.0);
    match code {
        8 => (Turn { clockwise: angle(), mirrored: false }, 2),
        9 => (Turn { clockwise: angle(), mirrored: true }, 2),
        code => (Turn { clockwise: f64::from(code % 4) * 90.0, mirrored: (4..8).contains(&code) }, 1),
    }
}

fn contour_line(contours: &mut Vec<Contour>, tokens: &[&str], scale: Scale) -> Option<()> {
    match *tokens {
        ["OB", x, y, ref kind @ ..] => contours.push(Contour { start: scale.point(x, y)?, edges: Vec::new(), hole: kind.first().is_some_and(|kind| kind.eq_ignore_ascii_case("H")) }),
        ["OS", x, y, ..] => contours.last_mut()?.edges.push(Edge::To(scale.point(x, y)?)),
        ["OC", xe, ye, xc, yc, clockwise, ..] => {
            contours.last_mut()?.edges.push(Edge::Arc { end: scale.point(xe, ye)?, centre: scale.point(xc, yc)?, clockwise: clockwise.eq_ignore_ascii_case("Y") });
        }
        _ => {}
    }
    Some(())
}

fn symbol_index(text: &str) -> Option<usize> {
    text.parse().ok()
}

fn form(tokens: &[&str], line: &str, scale: Scale) -> Option<(Form, bool)> {
    let negative = |polarity: &str| polarity.eq_ignore_ascii_case("N");
    match *tokens {
        ["L", x0, y0, x1, y1, symbol, polarity, ..] => Some((Form::Line { start: scale.point(x0, y0)?, end: scale.point(x1, y1)?, symbol: symbol_index(symbol)? }, negative(polarity))),
        ["A", x0, y0, x1, y1, xc, yc, symbol, polarity, _, ref rest @ ..] => {
            let clockwise = rest.first().is_some_and(|word| word.eq_ignore_ascii_case("Y"));
            Some((Form::Arc { start: scale.point(x0, y0)?, end: scale.point(x1, y1)?, centre: scale.point(xc, yc)?, clockwise, symbol: symbol_index(symbol)? }, negative(polarity)))
        }
        ["P", x, y, "-1", symbol, _, polarity, _, ref rest @ ..] | ["P", x, y, symbol, polarity, _, ref rest @ ..] => {
            Some((Form::Pad { at: scale.point(x, y)?, symbol: symbol_index(symbol)?, turn: turn(rest).0 }, negative(polarity)))
        }
        ["T", x, y, _, polarity, ref rest @ ..] => {
            let (turn, used) = turn(rest);
            let [width, height, ..] = *rest.get(used..)? else { return None };
            let text = line.split_once('\'').and_then(|(_, rest)| rest.rsplit_once('\'')).map_or("", |(text, _)| text).to_owned();
            Some((Form::Text { at: scale.point(x, y)?, turn, size: V2::new(scale.length(number(width)?), scale.length(number(height)?)), text }, negative(polarity)))
        }
        _ => None,
    }
}

pub fn features(text: &str, origin: V2) -> Features {
    let scale = Scale::of(text, origin);
    let mut found = Features::default();
    let mut drill_attribute = None;
    let mut teardrop_attribute = None;
    let mut surface: Option<Feature> = None;
    for line in text.lines().map(str::trim) {
        let (record, attributes) = match line.split_once(';') {
            Some((record, attributes)) if !line.starts_with('T') => (record, attributes),
            _ => (line, ""),
        };
        let words = tokens(record);
        let Some(&first) = words.first() else { continue };
        if let Some(index) = first.strip_prefix('$') {
            if let (Ok(index), Some(name)) = (index.parse(), words.get(1)) {
                let unit = words.get(2).and_then(|word| Scale::named(word)).unwrap_or(scale).symbol_unit();
                found.symbols.insert(index, ((*name).to_owned(), unit));
            }
            continue;
        }
        if let Some(index) = first.strip_prefix('@') {
            if words.get(1).is_some_and(|name| name.eq_ignore_ascii_case(".drill")) {
                drill_attribute = Some(index.to_owned());
            }
            if words.get(1).is_some_and(|name| name.eq_ignore_ascii_case(".tear_drop")) {
                teardrop_attribute = Some(index.to_owned());
            }
            continue;
        }
        let drill = drill_attribute.as_ref().and_then(|wanted| {
            let value = attributes.split([',', ';']).find_map(|pair| pair.trim().split_once('=').filter(|(key, _)| key == wanted))?.1;
            match value.trim() {
                "0" => Some(DrillUse::Plated),
                "1" => Some(DrillUse::NonPlated),
                "2" => Some(DrillUse::Via),
                _ => None,
            }
        });
        let teardrop = teardrop_attribute.as_ref().is_some_and(|wanted| attributes.split([',', ';']).any(|pair| pair.split('=').next().is_some_and(|key| key.trim() == wanted)));
        match first {
            "S" => surface = Some(Feature { form: Form::Surface(Vec::new()), negative: words.get(1).is_some_and(|word| word.eq_ignore_ascii_case("N")), drill, teardrop }),
            "SE" => found.items.extend(surface.take()),
            "OB" | "OS" | "OC" => {
                if let Some(Feature { form: Form::Surface(contours), .. }) = &mut surface {
                    contour_line(contours, &words, scale);
                }
            }
            "L" | "A" | "P" | "T" | "B" => {
                let (form, negative) = form(&words, record, scale).unwrap_or((Form::Unread, false));
                found.items.push(Feature { form, negative, drill, teardrop });
            }
            _ => {}
        }
    }
    found
}

#[derive(Debug, Clone)]
pub struct Toeprint {
    pub pin: usize,
    pub at: V2,
    pub net: usize,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct Component {
    pub package: usize,
    pub at: V2,
    pub clockwise: f64,
    pub mirrored: bool,
    pub name: String,
    pub part: String,
    pub properties: Vec<(String, String)>,
    pub toeprints: Vec<Toeprint>,
}

pub fn components(text: &str, origin: V2) -> Vec<Component> {
    let scale = Scale::of(text, origin);
    let mut found: Vec<Component> = Vec::new();
    for line in text.lines().map(str::trim) {
        let record = if line.starts_with("PRP") { line } else { line.split(';').next().unwrap_or_default() };
        match *tokens(record) {
            ["CMP", package, x, y, rotation, mirror, name, ref part @ ..] => {
                let Some(at) = scale.point(x, y) else { continue };
                found.push(Component {
                    package: package.parse().unwrap_or(usize::MAX),
                    at,
                    clockwise: number(rotation).unwrap_or(0.0),
                    mirrored: mirror.eq_ignore_ascii_case("M"),
                    name: name.to_owned(),
                    part: part.first().map_or_else(String::new, |part| (*part).to_owned()),
                    properties: Vec::new(),
                    toeprints: Vec::new(),
                });
            }
            ["PRP", name, ..] => {
                let value = record.split_once('\'').and_then(|(_, rest)| rest.rsplit_once('\'')).map_or("", |(value, _)| value);
                if let Some(component) = found.last_mut() {
                    component.properties.push((name.to_owned(), value.to_owned()));
                }
            }
            ["TOP", pin, x, y, _, _, net, _, ref name @ ..] => {
                if let (Some(component), Some(at)) = (found.last_mut(), scale.point(x, y)) {
                    component.toeprints.push(Toeprint { pin: pin.parse().unwrap_or(usize::MAX), at, net: net.parse().unwrap_or(usize::MAX), name: name.first().map_or_else(String::new, |name| (*name).to_owned()) });
                }
            }
            _ => {}
        }
    }
    found
}

#[derive(Debug, Clone, Default)]
pub struct PackageShape {
    pub name: String,
    pub pins: Vec<(String, V2)>,
    pub outline: Vec<Contour>,
}

#[derive(Debug, Clone, Default)]
pub struct Eda {
    pub from_kicad: bool,
    pub layers: Vec<String>,
    pub nets: Vec<String>,
    pub packages: Vec<PackageShape>,
    pub feature_nets: HashMap<(usize, usize), usize>,
    pub pin_features: HashMap<(bool, usize, usize), Vec<(usize, usize)>>,
}

fn rectangle(corner: V2, size: V2) -> Contour {
    let far = corner + size;
    let edges = [V2::new(far.x, corner.y), far, V2::new(corner.x, far.y), corner].map(Edge::To).to_vec();
    Contour { start: corner, edges, hole: false }
}

pub fn eda(text: &str) -> Eda {
    let scale = Scale::of(text, V2::ZERO);
    let mut found = Eda::default();
    let mut pin = None;
    let mut in_pin = false;
    for line in text.lines().map(str::trim) {
        let record = line.split(';').next().unwrap_or_default();
        let words = tokens(record);
        let outline = |found: &mut Eda, contour: Option<Contour>, in_pin: bool| {
            if let (false, Some(package), Some(contour)) = (in_pin, found.packages.last_mut(), contour) {
                package.outline.push(contour);
            }
        };
        match *words {
            ["HDR", "KiCad", ..] => found.from_kicad = true,
            ["LYR", ref names @ ..] => found.layers.extend(names.iter().map(|name| name.to_lowercase())),
            ["NET", ref name @ ..] => {
                found.nets.push(name.first().map_or_else(String::new, |name| (*name).to_owned()));
                pin = None;
            }
            ["SNT", "TOP", side, component, toeprint, ..] => {
                pin = component.parse().ok().zip(toeprint.parse().ok()).map(|(component, toeprint)| (side.eq_ignore_ascii_case("B"), component, toeprint));
            }
            ["SNT", ..] => pin = None,
            ["FID", _, layer, feature, ..] => {
                let (Ok(layer), Ok(feature), Some(net)) = (layer.parse(), feature.parse(), found.nets.len().checked_sub(1)) else { continue };
                found.feature_nets.insert((layer, feature), net);
                if let Some(pin) = pin {
                    found.pin_features.entry(pin).or_default().push((layer, feature));
                }
            }
            ["PKG", name, ..] => {
                found.packages.push(PackageShape { name: name.to_owned(), ..PackageShape::default() });
                in_pin = false;
            }
            ["PIN", name, _, x, y, ..] => {
                in_pin = true;
                if let (Some(package), Some(at)) = (found.packages.last_mut(), scale.point(x, y)) {
                    package.pins.push((name.to_owned(), at));
                }
            }
            ["RC", x, y, width, height, ..] => {
                let size = number(width).zip(number(height)).map(|(width, height)| V2::new(scale.length(width), scale.length(-height)));
                outline(&mut found, scale.point(x, y).zip(size).map(|(corner, size)| rectangle(corner, size)), in_pin);
            }
            ["SQ", x, y, half, ..] => {
                let half = number(half).map(|half| scale.length(half));
                outline(&mut found, scale.point(x, y).zip(half).map(|(centre, half)| rectangle(centre - V2::new(half, half), V2::new(2 * half, 2 * half))), in_pin);
            }
            ["CR", x, y, radius, ..] => {
                let radius = number(radius).map(|radius| scale.length(radius));
                let circle = scale.point(x, y).zip(radius).map(|(centre, radius)| {
                    let start = centre + V2::new(radius, 0);
                    Contour { start, edges: vec![Edge::Arc { end: start, centre, clockwise: true }], hole: false }
                });
                outline(&mut found, circle, in_pin);
            }
            ["OB" | "OS" | "OC", ..] if !in_pin => {
                if let Some(package) = found.packages.last_mut() {
                    contour_line(&mut package.outline, &words, scale);
                }
            }
            _ => {}
        }
    }
    found
}
