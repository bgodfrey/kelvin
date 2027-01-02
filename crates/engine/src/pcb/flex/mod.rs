use std::collections::BTreeMap;
use std::fmt;

use serde_json::{Map, Value, json};

use crate::kiid::Kiid;
use crate::project::project_file::ProjectFile;

use super::layer::PcbLayerId;

pub mod check;
pub mod collision;
pub mod derived;
pub mod fold;
pub mod layout;
pub mod stack;

pub const KEY: &str = "kelvin.rigid_flex";

pub const DEFAULT_HOLE_TO_FLEX: i32 = 1_270_000;
pub const DEFAULT_FOLDED_CLEARANCE: i32 = 0;

#[derive(Clone, Debug, PartialEq)]
pub struct RigidFlex {
    pub regions: Vec<Region>,
    pub stiffeners: Vec<Stiffener>,
    pub bends: Vec<Bend>,
    pub hole_to_flex: i32,
    pub folded_clearance: i32,
    pub derived: BTreeMap<String, Kiid>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Flex,
    Rigid,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Flex => "flex",
            Kind::Rigid => "rigid",
        }
    }

    fn of_name(name: &str) -> Option<Kind> {
        match name {
            "flex" => Some(Kind::Flex),
            "rigid" => Some(Kind::Rigid),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackKey {
    Layer(PcbLayerId),
    Dielectric(i32),
}

impl StackKey {
    pub fn text(self) -> String {
        match self {
            StackKey::Layer(layer) => layer.name(),
            StackKey::Dielectric(id) => format!("dielectric {id}"),
        }
    }

    pub fn of_text(text: &str) -> Option<StackKey> {
        if let Some(id) = text.strip_prefix("dielectric ") {
            return id.parse::<i32>().ok().filter(|&id| id >= 1).map(StackKey::Dielectric);
        }
        PcbLayerId::name_to_layer(text).map(StackKey::Layer)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ply {
    pub material: String,
    pub thickness: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub name: String,
    pub kind: Kind,
    pub outline: Kiid,
    pub top: StackKey,
    pub bottom: StackKey,
    pub top_cover: Vec<Ply>,
    pub bottom_cover: Vec<Ply>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Bottom,
}

impl Side {
    pub fn name(self) -> &'static str {
        match self {
            Side::Top => "top",
            Side::Bottom => "bottom",
        }
    }

    fn of_name(name: &str) -> Option<Side> {
        match name {
            "top" => Some(Side::Top),
            "bottom" => Some(Side::Bottom),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stiffener {
    pub name: String,
    pub outline: Kiid,
    pub side: Side,
    pub material: String,
    pub thickness: i32,
    pub adhesive: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Usage {
    Static,
    Dynamic,
}

impl Usage {
    pub fn name(self) -> &'static str {
        match self {
            Usage::Static => "static",
            Usage::Dynamic => "dynamic",
        }
    }

    fn of_name(name: &str) -> Option<Usage> {
        match name {
            "static" => Some(Usage::Static),
            "dynamic" => Some(Usage::Dynamic),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bend {
    pub name: String,
    pub line: Kiid,
    pub angle: f64,
    pub radius: i32,
    pub usage: Usage,
    pub min_radius: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadError {
    pub message: String,
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ReadError {}

fn bad(field: &str, cause: impl Into<String>) -> ReadError {
    ReadError { message: format!("kelvin.rigid_flex {field}: {}", cause.into()) }
}

fn object<'a>(value: &'a Value, field: &str) -> Result<&'a Map<String, Value>, ReadError> {
    value.as_object().ok_or_else(|| bad(field, "is not an object"))
}

fn no_unknown(fields: &Map<String, Value>, known: &[&str], field: &str) -> Result<(), ReadError> {
    for key in fields.keys() {
        if !known.contains(&key.as_str()) {
            return Err(bad(field, &format!("unknown field {key:?}")));
        }
    }
    Ok(())
}

fn text_field(fields: &Map<String, Value>, name: &str, field: &str) -> Result<String, ReadError> {
    match fields.get(name) {
        Some(value) => value.as_str().map(str::to_string).ok_or_else(|| bad(&format!("{field}.{name}"), "is not a string")),
        None => Err(bad(&format!("{field}.{name}"), "is missing")),
    }
}

fn int_field(fields: &Map<String, Value>, name: &str, field: &str) -> Result<i64, ReadError> {
    match fields.get(name) {
        Some(value) => value.as_i64().ok_or_else(|| bad(&format!("{field}.{name}"), "is not an integer")),
        None => Err(bad(&format!("{field}.{name}"), "is missing")),
    }
}

fn uuid_field(fields: &Map<String, Value>, name: &str, field: &str) -> Result<Kiid, ReadError> {
    let text = text_field(fields, name, field)?;
    Kiid::parse(&text).ok_or_else(|| bad(&format!("{field}.{name}"), format!("{text:?} is not a uuid")))
}

fn key_field(fields: &Map<String, Value>, name: &str, field: &str) -> Result<StackKey, ReadError> {
    let at = format!("{field}.{name}");
    let text = text_field(fields, name, field)?;
    StackKey::of_text(&text).ok_or_else(|| bad(&at, format!("{text:?} is not a layer or \"dielectric <n>\"")))
}

fn cover_field(fields: &Map<String, Value>, name: &str, field: &str) -> Result<Vec<Ply>, ReadError> {
    let at = format!("{field}.{name}");
    let Some(value) = fields.get(name) else { return Err(bad(&at, "is missing")) };
    let list = value.as_array().ok_or_else(|| bad(&at, "is not a list"))?;
    let mut plies = Vec::new();
    for (index, entry) in list.iter().enumerate() {
        let ply_at = format!("{at}[{index}]");
        let ply = object(entry, &ply_at)?;
        no_unknown(ply, &["material", "thickness"], &ply_at)?;
        let material = text_field(ply, "material", &ply_at)?;
        let thickness = int_field(ply, "thickness", &ply_at)?;
        let thickness = i32::try_from(thickness).map_err(|_| bad(&format!("{ply_at}.thickness"), "does not fit a board length"))?;
        plies.push(Ply { material, thickness });
    }
    Ok(plies)
}

fn read_region(entry: &Value, index: usize) -> Result<Region, ReadError> {
    let at = format!("regions[{index}]");
    let fields = object(entry, &at)?;
    no_unknown(fields, &["name", "kind", "outline", "top", "bottom", "top_cover", "bottom_cover"], &at)?;
    let name = text_field(fields, "name", &at)?;
    let kind_text = text_field(fields, "kind", &at)?;
    let kind = Kind::of_name(&kind_text).ok_or_else(|| bad(&format!("{at}.kind"), format!("{kind_text:?} is not \"flex\" or \"rigid\"")))?;
    let outline = uuid_field(fields, "outline", &at)?;
    let top = key_field(fields, "top", &at)?;
    let bottom = key_field(fields, "bottom", &at)?;
    let top_cover = cover_field(fields, "top_cover", &at)?;
    let bottom_cover = cover_field(fields, "bottom_cover", &at)?;
    Ok(Region { name, kind, outline, top, bottom, top_cover, bottom_cover })
}

fn read_stiffener(entry: &Value, index: usize) -> Result<Stiffener, ReadError> {
    let at = format!("stiffeners[{index}]");
    let fields = object(entry, &at)?;
    no_unknown(fields, &["name", "outline", "side", "material", "thickness", "adhesive"], &at)?;
    let name = text_field(fields, "name", &at)?;
    let side_text = text_field(fields, "side", &at)?;
    let side = Side::of_name(&side_text).ok_or_else(|| bad(&format!("{at}.side"), format!("{side_text:?} is not \"top\" or \"bottom\"")))?;
    let outline = uuid_field(fields, "outline", &at)?;
    let material = text_field(fields, "material", &at)?;
    let thickness = int_field(fields, "thickness", &at)?;
    let adhesive = int_field(fields, "adhesive", &at)?;
    let thickness = i32::try_from(thickness).map_err(|_| bad(&format!("{at}.thickness"), "does not fit a board length"))?;
    let adhesive = i32::try_from(adhesive).map_err(|_| bad(&format!("{at}.adhesive"), "does not fit a board length"))?;
    Ok(Stiffener { name, outline, side, material, thickness, adhesive })
}

fn read_bend(entry: &Value, index: usize) -> Result<Bend, ReadError> {
    let at = format!("bends[{index}]");
    let fields = object(entry, &at)?;
    no_unknown(fields, &["name", "line", "angle", "radius", "usage", "min_radius"], &at)?;
    let name = text_field(fields, "name", &at)?;
    let line = uuid_field(fields, "line", &at)?;
    let angle = match fields.get("angle") {
        Some(value) => value.as_f64().ok_or_else(|| bad(&format!("{at}.angle"), "is not a number"))?,
        None => return Err(bad(&format!("{at}.angle"), "is missing")),
    };
    let radius = int_field(fields, "radius", &at)?;
    let radius = i32::try_from(radius).map_err(|_| bad(&format!("{at}.radius"), "does not fit a board length"))?;
    let usage_text = text_field(fields, "usage", &at)?;
    let usage = Usage::of_name(&usage_text).ok_or_else(|| bad(&format!("{at}.usage"), format!("{usage_text:?} is not \"static\" or \"dynamic\"")))?;
    let min_radius = match fields.get("min_radius") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let radius = value.as_i64().ok_or_else(|| bad(&format!("{at}.min_radius"), "is not an integer"))?;
            Some(i32::try_from(radius).map_err(|_| bad(&format!("{at}.min_radius"), "does not fit a board length"))?)
        }
    };
    Ok(Bend { name, line, angle, radius, usage, min_radius })
}

fn read_list<T>(fields: &Map<String, Value>, name: &str, read: fn(&Value, usize) -> Result<T, ReadError>) -> Result<Vec<T>, ReadError> {
    match fields.get(name) {
        None => Ok(Vec::new()),
        Some(value) => {
            let list = value.as_array().ok_or_else(|| bad(name, "is not a list"))?;
            list.iter().enumerate().map(|(index, entry)| read(entry, index)).collect()
        }
    }
}

fn validate_name(name: &str, what: &str, problems: &mut Vec<String>) {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        problems.push(format!("a {what} has an empty name"));
    }
    if name.chars().count() > 60 {
        problems.push(format!("the {what} name {name:?} is longer than 60 characters"));
    }
    if name.chars().any(char::is_control) {
        problems.push(format!("the {what} name {name:?} has a control character"));
    }
}

fn validate_unique<'a>(names: impl Iterator<Item = &'a str>, what: &str, problems: &mut Vec<String>) {
    let mut seen: Vec<&str> = Vec::new();
    for name in names {
        if seen.contains(&name) {
            problems.push(format!("two {what} are named {name:?}"));
        }
        seen.push(name);
    }
}

pub fn validate(flex: &RigidFlex) -> Result<(), ReadError> {
    let mut problems = Vec::new();
    for region in &flex.regions {
        validate_name(&region.name, "region", &mut problems);
        for ply in region.top_cover.iter().chain(&region.bottom_cover) {
            if !(1_000..=10_000_000).contains(&ply.thickness) {
                problems.push(format!("the cover of {} is {} nm thick, outside 1000 to 10000000", region.name, ply.thickness));
            }
        }
    }
    validate_unique(flex.regions.iter().map(|region| region.name.as_str()), "regions", &mut problems);
    for stiffener in &flex.stiffeners {
        validate_name(&stiffener.name, "stiffener", &mut problems);
        if !(1_000..=10_000_000).contains(&stiffener.thickness) {
            problems.push(format!("the stiffener {} is {} nm thick, outside 1000 to 10000000", stiffener.name, stiffener.thickness));
        }
        if !(0..=1_000_000).contains(&stiffener.adhesive) {
            problems.push(format!("the adhesive of {} is {} nm, outside 0 to 1000000", stiffener.name, stiffener.adhesive));
        }
    }
    validate_unique(flex.stiffeners.iter().map(|stiffener| stiffener.name.as_str()), "stiffeners", &mut problems);
    for bend in &flex.bends {
        validate_name(&bend.name, "bend", &mut problems);
        if !bend.angle.is_finite() || bend.angle.abs() > 180.0 || bend.angle == 0.0 {
            problems.push(format!("the angle of {} is {}, outside 0 < |angle| <= 180", bend.name, bend.angle));
        }
        if !(1..=1_000_000_000).contains(&bend.radius) {
            problems.push(format!("the radius of {} is {} nm, outside 1 to 1000000000", bend.name, bend.radius));
        }
        if let Some(min_radius) = bend.min_radius.filter(|&min_radius| !(1..=1_000_000_000).contains(&min_radius)) {
            problems.push(format!("the minimum radius of {} is {} nm, outside 1 to 1000000000", bend.name, min_radius));
        }
    }
    validate_unique(flex.bends.iter().map(|bend| bend.name.as_str()), "bends", &mut problems);
    if !(0..=100_000_000).contains(&flex.hole_to_flex) {
        problems.push(format!("hole_to_flex is {} nm, outside 0 to 100000000", flex.hole_to_flex));
    }
    if !(0..=100_000_000).contains(&flex.folded_clearance) {
        problems.push(format!("folded_clearance is {} nm, outside 0 to 100000000", flex.folded_clearance));
    }
    let shapes: Vec<&Kiid> = flex
        .regions
        .iter()
        .map(|region| &region.outline)
        .chain(flex.stiffeners.iter().map(|stiffener| &stiffener.outline))
        .chain(flex.bends.iter().map(|bend| &bend.line))
        .collect();
    for (index, shape) in shapes.iter().enumerate() {
        if shapes[..index].contains(shape) {
            problems.push(format!("the shape {shape} is used by two entries"));
        }
    }
    let ids: std::collections::BTreeSet<_> = flex.derived.values().collect();
    if ids.len() != flex.derived.len() || shapes.iter().any(|id| ids.contains(id)) {
        problems.push("a generated item shares its UUID with another item".into());
    }
    match problems.first() {
        Some(problem) => Err(ReadError { message: format!("kelvin.rigid_flex: {problem}") }),
        None => Ok(()),
    }
}

fn cover_json(cover: &[Ply]) -> Value {
    Value::Array(cover.iter().map(|ply| json!({ "material": ply.material, "thickness": ply.thickness })).collect())
}

impl RigidFlex {
    pub fn empty() -> RigidFlex {
        RigidFlex { regions: Vec::new(), stiffeners: Vec::new(), bends: Vec::new(), hole_to_flex: DEFAULT_HOLE_TO_FLEX, folded_clearance: DEFAULT_FOLDED_CLEARANCE, derived: BTreeMap::new() }
    }

    pub fn is_empty(&self) -> bool {
        self.regions.is_empty() && self.stiffeners.is_empty() && self.bends.is_empty()
    }

    pub fn read(project: Option<&ProjectFile>) -> Result<Option<RigidFlex>, ReadError> {
        let Some(value) = project.and_then(|file| file.get(KEY)) else { return Ok(None) };
        Self::from_json(value).map(Some)
    }

    pub fn from_json(value: &Value) -> Result<RigidFlex, ReadError> {
        let fields = object(value, "")?;
        no_unknown(fields, &["version", "regions", "stiffeners", "bends", "hole_to_flex", "folded_clearance", "derived"], "")?;
        match fields.get("version").and_then(Value::as_i64) {
            Some(1) => {}
            Some(version) => return Err(bad("version", format!("{version} is newer than 1"))),
            None => return Err(bad("version", "is missing")),
        }
        let regions = read_list(fields, "regions", read_region)?;
        let stiffeners = read_list(fields, "stiffeners", read_stiffener)?;
        let bends = read_list(fields, "bends", read_bend)?;
        let setting = |name: &str, default: i32| -> Result<i32, ReadError> {
            match fields.get(name) {
                None | Some(Value::Null) => Ok(default),
                Some(value) => {
                    let length = value.as_i64().ok_or_else(|| bad(name, "is not an integer"))?;
                    i32::try_from(length).map_err(|_| bad(name, "does not fit a board length"))
                }
            }
        };
        let hole_to_flex = setting("hole_to_flex", DEFAULT_HOLE_TO_FLEX)?;
        let folded_clearance = setting("folded_clearance", DEFAULT_FOLDED_CLEARANCE)?;
        let mut derived = BTreeMap::new();
        if let Some(value) = fields.get("derived") {
            let entries = value.as_object().ok_or_else(|| bad("derived", "is not an object"))?;
            for (key, uuid) in entries {
                let Some(text) = uuid.as_str() else { return Err(bad("derived", format!("{key:?} is not a uuid string"))) };
                let Some(uuid) = Kiid::parse(text) else { return Err(bad("derived", format!("{text:?} is not a uuid"))) };
                derived.insert(key.clone(), uuid);
            }
        }
        let flex = RigidFlex { regions, stiffeners, bends, hole_to_flex, folded_clearance, derived };
        validate(&flex)?;
        Ok(flex)
    }

    pub fn json(&self) -> Value {
        let regions = self
            .regions
            .iter()
            .map(|region| {
                json!({
                    "name": region.name,
                    "kind": region.kind.name(),
                    "outline": region.outline.to_string(),
                    "top": region.top.text(),
                    "bottom": region.bottom.text(),
                    "top_cover": cover_json(&region.top_cover),
                    "bottom_cover": cover_json(&region.bottom_cover),
                })
            })
            .collect();
        let stiffeners = self
            .stiffeners
            .iter()
            .map(|stiffener| {
                json!({
                    "name": stiffener.name,
                    "outline": stiffener.outline.to_string(),
                    "side": stiffener.side.name(),
                    "material": stiffener.material,
                    "thickness": stiffener.thickness,
                    "adhesive": stiffener.adhesive,
                })
            })
            .collect();
        let bends = self
            .bends
            .iter()
            .map(|bend| {
                json!({
                    "name": bend.name,
                    "line": bend.line.to_string(),
                    "angle": bend.angle,
                    "radius": bend.radius,
                    "usage": bend.usage.name(),
                    "min_radius": bend.min_radius,
                })
            })
            .collect();
        let derived: Map<String, Value> = self.derived.iter().map(|(key, uuid)| (key.clone(), json!(uuid.to_string()))).collect();
        json!({
            "version": 1,
            "regions": Value::Array(regions),
            "stiffeners": Value::Array(stiffeners),
            "bends": Value::Array(bends),
            "hole_to_flex": self.hole_to_flex,
            "folded_clearance": self.folded_clearance,
            "derived": Value::Object(derived),
        })
    }

    pub fn write(&self, project: &mut ProjectFile) {
        if self.is_empty() {
            project.remove(KEY);
        } else {
            project.set(KEY, self.json());
        }
    }
}
