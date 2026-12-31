use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::measure::{Edge, Measurements, Outline};
use super::{Error, Material, Process, Saved};

const MOST_STEPS: usize = 400;
const MOST_BYTES: usize = 256 << 10;
const MOST_PLACES: usize = 200;
const MARGIN: f64 = 0.5;
const SOFT_CORNER: f64 = 0.15;
const CORNER_GAIN: f64 = 1.0 + std::f64::consts::SQRT_2;
const CORNER_AIR: f64 = 0.5;
const LID_EDGE: f64 = 0.8;
const SHARP_PLUG: f64 = 3.4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Join {
    Screws,
    Snap,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Named {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<Edge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OpeningAsk {
    Part(String),
    Named(Named),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headroom: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standoff: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corner: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join: Option<Join>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permanent: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub openings: Option<Vec<OpeningAsk>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub heights: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pieces: BTreeMap<String, Vec<Value>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub materials: BTreeMap<String, Material>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub process: BTreeMap<String, Process>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub place: BTreeMap<String, Vec<Pose>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bought: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apart: Option<Vec<String>>,
}

impl Request {
    pub(super) fn made_by(&self, name: &str) -> Option<Process> {
        self.process.get(name).copied().or_else(|| self.materials.get(name).is_some_and(|material| material.is_metal()).then_some(Process::Cnc))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pose {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rotate: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    r#move: Option<[f64; 3]>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Shell {
    on: bool,
    pub wall: f64,
    pub floor: f64,
    pub gap: f64,
    pub standoff: f64,
    rim: f64,
    crown: f64,
    corner: Option<f64>,
    edge: f64,
    fit: f64,
    pub join: Join,
}

#[derive(Debug, Clone, Serialize)]
pub struct Opening {
    part: Option<String>,
    #[serde(rename = "side")]
    pub edge: Edge,
    pub at: [f64; 2],
    pub size: [f64; 2],
    plug: [f64; 2],
    face: f64,
    from: f64,
    open: bool,
    r: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    center: [f64; 2],
    pub thickness: f64,
    pub outline: Outline,
    pub holes: Vec<[f64; 3]>,
    parts: Vec<Value>,
    pads: Vec<[f64; 4]>,
    permanent: bool,
    snap_process: Process,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) world_z: Option<f64>,
    pub(super) mounts: Vec<super::product::Mount>,
    pub(super) plates: Vec<super::product::Plate>,
    pub openings: Vec<Opening>,
    pub shell: Shell,
    pieces: BTreeMap<String, Vec<Value>>,
    drops: bool,
    colors: BTreeMap<String, String>,
    pub(super) font: usize,
    place: BTreeMap<String, Vec<Pose>>,
    densities: BTreeMap<String, f64>,
    machined: Vec<String>,
    bought: Vec<String>,
    #[serde(skip)]
    pub opened: BTreeSet<String>,
}

pub(super) fn piece_name(name: &str) -> bool {
    (1..=24).contains(&name.len()) && name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"-_".contains(&c)) && !["con", "nul", "aux", "prn"].contains(&name)
}

fn wrong(text: impl Into<String>) -> Error {
    Error::Measure(text.into())
}

fn within(name: &str, value: f64, low: f64, high: f64) -> Result<f64, Error> {
    if (low..=high).contains(&value) { Ok(value) } else { Err(wrong(format!("{name} is {value} mm. Use {low} to {high}."))) }
}

impl Plan {
    pub fn on(&self) -> bool {
        self.shell.on
    }

    pub fn outside(&self) -> [f64; 3] {
        let [x0, y0, x1, y1] = self.outline.bounds;
        let around = 2.0 * (self.shell.gap + self.shell.wall);
        [x1 - x0 + around, y1 - y0 + around, self.shell.rim + self.shell.crown + 2.0 * self.shell.floor + self.shell.standoff + self.thickness]
    }
}

impl Measurements {
    fn opening(&self, ask: &OpeningAsk, gap: f64, lid: &mut Vec<Value>) -> Result<Option<Opening>, Error> {
        let ask = match ask {
            OpeningAsk::Part(name) => Named { part: Some(name.clone()), ..Named::default() },
            OpeningAsk::Named(ask) => ask.clone(),
        };
        let bounds = self.outline.as_ref().ok_or_else(|| wrong(NO_OUTLINE))?.bounds;
        let Some(name) = &ask.part else {
            let (Some(edge), Some(at), Some(size)) = (ask.side, ask.at, ask.size) else {
                return Err(wrong("An opening needs a part, or side, at and size."));
            };
            for side in size { within("size", side, 0.5, 1000.0)?; }
            if edge == Edge::Top {
                lid.push(json!({ "cut": [{ "on": "top", "at": at, "rect": size, "r": ask.r.unwrap_or(0.5) }] }));
                return Ok(None);
            }
            let (axis, sign) = edge.axis();
            let limit = if sign > 0.0 { bounds[axis + 2] } else { bounds[axis] };
            return Ok(Some(Opening { part: None, edge, at, size, plug: size, face: limit, from: limit, open: false, r: ask.r.unwrap_or(0.5) }));
        };
        let part = self.part(name).ok_or_else(|| wrong(format!("There is no part called {name} on the board.")))?;
        if let Some(size) = ask.size { for side in size { within("size", side, 0.5, 1000.0)?; } }
        let margin = within("margin", ask.margin.unwrap_or(MARGIN), 0.0, 20.0)?;
        let at_edge = match ask.side {
            Some(side) => self.candidates.iter().find(|one| one.reference == *name && one.edge == side),
            None => self.exit(name),
        };
        if ask.side == Some(Edge::Top) || ask.side.is_none() && (part.upright || at_edge.is_none()) {
            let (l, h) = (part.low, part.high);
            let shape = match ask.size {
                Some(size) => size,
                None => [h[0] - l[0] + 2.0 * margin, h[1] - l[1] + 2.0 * margin],
            };
            let shape = json!({ "on": "top", "at": ask.at.unwrap_or([(l[0] + h[0]) / 2.0, (l[1] + h[1]) / 2.0]), "rect": shape, "r": ask.r.unwrap_or(0.8), "depth": 200 });
            lid.push(json!({ "cut": [shape] }));
            return Ok(None);
        }
        let edge = ask.side.or(at_edge.map(|one| one.edge)).ok_or_else(|| wrong(format!("Say which side {name} opens to.")))?;
        let (axis, sign) = edge.axis();
        let across = 1 - axis;
        let face = if sign > 0.0 { part.high[axis] } else { part.low[axis] };
        let overhang = at_edge.map_or_else(|| (face - if sign > 0.0 { bounds[axis + 2] } else { bounds[axis] }) * sign, |one| one.overhang);
        let (bottom, top) = if part.high[2] > 0.5 { (part.low[2].max(0.0), part.high[2]) } else { (part.low[2], part.high[2].min(-self.board.as_ref().map_or(0.0, |size| size.thickness))) };
        let body = [part.high[across] - part.low[across], top - bottom];
        let plug = part.plug.map_or(body, |plug| [plug[0].max(body[0]), plug[1].max(body[1])]);
        Ok(Some(Opening {
            part: Some(name.clone()), edge,
            at: ask.at.unwrap_or([(part.low[across] + part.high[across]) / 2.0, (bottom + top) / 2.0]),
            size: ask.size.unwrap_or([plug[0] + 2.0 * margin, plug[1] + 2.0 * margin]),
            plug, face, from: face - sign * overhang.max(1.0), open: overhang > gap - 0.3,
            r: ask.r.unwrap_or(if part.plug.is_some() { (margin * SHARP_PLUG).min(2.5) } else { 0.8 }),
        }))
    }

    fn raised(&self, heights: &BTreeMap<String, f64>) -> Result<Measurements, Error> {
        let board = self.board.as_ref().ok_or_else(|| wrong(NO_OUTLINE))?;
        let mut me = self.clone();
        for (name, height) in heights {
            let part = me.parts.iter_mut().find(|part| part.reference == *name).ok_or_else(|| wrong(format!("There is no part called {name} on the board.")))?;
            within(name, *height, 0.1, 200.0)?;
            if part.high[2] > 0.0 { part.high[2] = *height } else { part.low[2] = -board.thickness - height }
        }
        Ok(me)
    }

    pub(super) fn boxes(&self, heights: &BTreeMap<String, f64>) -> Result<Vec<(String, [[f64; 3]; 2])>, Error> {
        const SEATED: f64 = 0.05;
        let board = self.board.as_ref().ok_or_else(|| wrong(NO_OUTLINE))?;
        let raised = self.raised(heights)?;
        let shift = [board.center[0], board.center[1], board.thickness / 2.0];
        Ok(self.parts.iter().zip(&raised.parts).filter_map(|(modelled, part)| {
            let (mut low, mut high) = (part.low, part.high);
            if !heights.contains_key(&part.reference) && ["TP", "JP", "FID"].iter().any(|word| part.reference.starts_with(word)) { return None; }
            if !self.missing_models.contains(&part.reference) {
                if part.high[2] > modelled.high[2] { low[2] = modelled.high[2]; }
                else if part.low[2] < modelled.low[2] { high[2] = modelled.low[2]; }
                else { return None; }
            }
            let bounds = [std::array::from_fn(|i| low[i] + shift[i] + SEATED), std::array::from_fn(|i| high[i] + shift[i] - SEATED)];
            (0..3).all(|i| bounds[0][i] < bounds[1][i]).then(|| (part.reference.clone(), bounds))
        }).collect())
    }

    pub fn plan(&self, ask: &Request) -> Result<Plan, Error> {
        let (Some(board), Some(outline)) = (&self.board, &self.outline) else { return Err(wrong(NO_OUTLINE)) };
        let me = self.raised(&ask.heights)?;
        let above = me.parts.iter().map(|part| part.high[2]).fold(1.0, f64::max);
        let below = me.parts.iter().map(|part| -part.low[2] - board.thickness).fold(0.0, f64::max);
        let on = ask.shell.unwrap_or(true);
        let wall = within("wall", ask.wall.unwrap_or(2.0), 0.8, 20.0)?;
        let floor = within("floor", ask.floor.unwrap_or(wall), 0.8, 20.0)?;
        let headroom = within("headroom", ask.headroom.unwrap_or(2.0), 0.2, 300.0)?;
        let edge = within("edge", ask.edge.unwrap_or(2.2), 0.0, 20.0)?;
        let standoff = within("standoff", ask.standoff.unwrap_or((below + 1.0).max(3.0)), (below + 0.2).max(0.5), 300.0)?;
        let holes: Vec<[f64; 3]> = self.holes.iter().map(|hole| [hole.x, hole.y, hole.diameter]).collect();
        let join = ask.join.unwrap_or(if holes.len() >= 2 { Join::Screws } else { Join::Snap });
        if join == Join::Screws && holes.is_empty() {
            return Err(wrong("The board has no mounting holes for screws. Use join: \"snap\"."));
        }
        let mut gap = within("gap", ask.gap.unwrap_or(1.0), 0.2, 100.0)?;
        let mut corner = ask.corner;
        if let super::measure::Form::Rect([w, d, r]) = outline.form {
            let shorter = w.min(d);
            let wanted = ask.corner.unwrap_or((SOFT_CORNER * (shorter + 2.0 * (gap + wall))).clamp(3.0, 10.0));
            if ask.gap.is_none() { gap = ((wanted - wall - r + CORNER_AIR * CORNER_GAIN) / (1.0 + CORNER_GAIN)).clamp(gap, if ask.corner.is_some() { 2.5 } else { 1.8 }); }
            let most = (wall + r + gap + (gap - CORNER_AIR).max(0.0) * CORNER_GAIN).min(shorter / 2.0 + gap + wall);
            let most = (most * 10.0).floor() / 10.0;
            corner = Some(match ask.corner {
                Some(corner) => within("corner", corner, 0.0, most).map_err(|error| wrong(format!("{error} A larger gap or wall allows more.")))?,
                None => wanted.max(r + gap + wall).min(most.max(r + gap + wall)),
            });
        }
        let snap = on && join == Join::Snap;
        if snap && ask.gap.is_none() { gap = gap.max(3.2); }
        let snap_process = ask.made_by("lid").or(ask.made_by("base")).unwrap_or(Process::Fdm);
        if snap {
            for name in ["base", "lid"] {
                if ask.materials.get(name).is_some_and(|m| m.is_metal()) { return Err(wrong("A metal base or lid cannot snap. Choose screws or plastic.")); }
                if matches!(ask.made_by(name), Some(Process::Resin | Process::Cnc | Process::Cast)) {
                    return Err(wrong("The hook needs a flexible grade and a cut behind the tip. Use FDM, nylon or molded plastic, or choose screws."));
                }
                if ask.materials.get(name) == Some(&Material::Rubber) {
                    return Err(wrong("Rubber cannot hold the stop. Choose rigid plastic."));
                }
            }
        }
        let crown = if on { (edge + LID_EDGE - floor).clamp(0.0, (headroom - 0.3).max(0.0)) } else { 0.0 };
        let steps: usize = ask.pieces.values().map(Vec::len).sum();
        if steps > MOST_STEPS || json!(ask.pieces).to_string().len() > MOST_BYTES {
            return Err(wrong("Use at most 400 steps and 256 KB of shapes."));
        }
        for (name, steps) in &ask.pieces {
            if !piece_name(name) {
                return Err(wrong(format!("Name the piece {name:?} with lower case letters, digits, - or _.")));
            }
            for (i, step) in steps.iter().enumerate() {
                const VERBS: [&str; 6] = ["add", "cut", "keep", "round", "bevel", "hollow"];
                let object = step.as_object().filter(|step| step.keys().filter(|key| VERBS.contains(&key.as_str())).count() == 1 && step.keys().all(|key| key == "where" || key == "open" || VERBS.contains(&key.as_str())));
                let shapes = object.is_some_and(|step| ["add", "cut", "keep"].iter().filter_map(|verb| step.get(*verb)).all(|list| list.as_array().is_some_and(|list| !list.is_empty())));
                if !shapes { return Err(wrong(format!("{name}, step {}: use one of add, cut or keep with a list of shapes, or round or bevel with a size and where, or hollow with a wall.", i + 1))); }
            }
        }
        let mut colors: BTreeMap<String, String> = [("base", "#33383d"), ("lid", "#a3a29d")].map(|(name, tone)| (name.to_owned(), tone.to_owned())).into();
        let named = |name: &String| on && (name == "base" || name == "lid") || ask.pieces.contains_key(name);
        let asked = ask.materials.keys().chain(ask.process.keys()).chain(ask.colors.keys()).chain(ask.place.keys()).chain(ask.bought.iter().flatten()).chain(ask.apart.iter().flatten());
        if let Some(name) = asked.into_iter().find(|name| !named(name)) {
            return Err(wrong(format!("There is no piece called {name}.")));
        }
        if ask.place.values().any(Vec::is_empty) || ask.place.values().map(Vec::len).sum::<usize>() > MOST_PLACES {
            return Err(wrong("place takes 1 to 200 places in all."));
        }
        for (name, process) in &ask.process {
            if let Some(reason) = ask.materials.get(name).copied().unwrap_or(Material::Plastic).unfit(*process) {
                return Err(wrong(format!("{name}: {reason}")));
            }
        }
        let machined = ask.process.keys().chain(ask.materials.keys()).filter(|name| ask.made_by(name) == Some(Process::Cnc)).cloned().collect::<BTreeSet<_>>().into_iter().collect();
        let fit = ["base", "lid"].iter().filter_map(|name| ask.made_by(name)).map(Process::air).fold(0.15, f64::max);
        for (name, material) in &ask.materials {
            if let Some(tone) = material.tone() { colors.insert(name.clone(), tone.to_owned()); }
        }
        for (name, tone) in &ask.colors {
            if !tone.strip_prefix('#').is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|c| c.is_ascii_hexdigit())) {
                return Err(wrong(format!("colors takes tones such as \"#33383d\", not {tone:?}.")));
            }
            colors.insert(name.clone(), tone.clone());
        }
        let mut lid = Vec::new();
        let mut opened = BTreeSet::new();
        let mut openings = Vec::new();
        if on {
            let asked = ask.openings.clone().unwrap_or_else(|| self.connectors().into_iter().map(|i| OpeningAsk::Part(self.candidates[i].reference.clone())).collect());
            for one in &asked {
                match one {
                    OpeningAsk::Part(name) | OpeningAsk::Named(Named { part: Some(name), .. }) => { opened.insert(name.clone()); }
                    OpeningAsk::Named(_) => {}
                }
                openings.extend(me.opening(one, gap, &mut lid)?);
            }
        }
        let highest = openings.iter().map(|one: &Opening| one.at[1] + one.size[1] / 2.0).fold(0.0, f64::max);
        let rim = above + headroom - crown;
        let rim = if ask.headroom.is_some() { rim } else { rim.max(highest) };
        let rim = if snap && ask.headroom.is_none() { rim.max(5.5) } else { rim };
        let mut pieces = ask.pieces.clone();
        if !lid.is_empty() {
            lid.extend(pieces.remove("lid").unwrap_or_default());
            pieces.insert("lid".into(), lid);
        }
        Ok(Plan {
            world_z: None, mounts: Vec::new(), plates: Vec::new(),
            pads: if snap { me.pads } else { vec![] }, permanent: ask.permanent.unwrap_or(false), snap_process,
            center: board.center, thickness: board.thickness, outline: outline.clone(), holes,
            parts: me.parts.iter().map(|part| json!([part.reference, part.low[0], part.low[1], part.low[2], part.high[0], part.high[1], part.high[2]])).collect(),
            font: if pieces.values().flatten().any(|step| step.to_string().contains("\"text\"")) { super::FONT.len() } else { 0 },
            openings, pieces, drops: on, opened, colors, machined,
            densities: ask.materials.iter().map(|(name, material)| (name.clone(), material.density())).collect(),
            place: ask.place.clone(), bought: ask.bought.clone().unwrap_or_default(),
            shell: Shell { on, wall, floor, gap, standoff, rim, crown, corner, edge, fit, join },
        })
    }

    pub fn request(&self, wall: f64, gap: f64, headroom: f64, cutouts: &[usize]) -> Result<Request, Error> {
        if !self.missing_models.is_empty() { return Err(wrong("Add the missing 3D models before building the case.")); }
        let openings = cutouts.iter().map(|&index| {
            let one = self.candidates.get(index).ok_or_else(|| wrong("Check the selected connector again."))?;
            Ok(OpeningAsk::Named(Named { part: Some(one.reference.clone()), side: Some(one.edge), ..Named::default() }))
        }).collect::<Result<_, Error>>()?;
        Ok(Request { wall: Some(wall), gap: Some(gap), headroom: Some(headroom), openings: Some(openings), ..Request::default() })
    }

    pub fn saved(&self, ask: &Request, built: &super::Built) -> Saved {
        Saved { request: json!(ask), board: self.state(), files: built.files.iter().map(|(name, _)| name.clone()).collect(), pieces: built.report.pieces.iter().map(|(name, piece)| (name.clone(), piece.bounds)).collect() }
    }
}

const NO_OUTLINE: &str = "The case needs one closed board outline on Edge.Cuts.";
