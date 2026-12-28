use kelvin_engine::pcb::{
    board::Board,
    board_outline::board_polygon_outlines,
    model3d::{cache::ModelCache, placement::model_instances},
    pad::{PadAttrib, PadProp},
};
use serde::{Deserialize, Serialize};
use std::{
    fmt, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Debug)]
pub enum Error {
    Measure(&'static str),
    Invalid(serde_json::Error),
    Tool(&'static str),
    Io(io::Error),
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Measure(s) | Self::Tool(s) => f.write_str(s),
            Self::Io(e) => e.fmt(f),
            Self::Invalid(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for Error {}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Dimensions {
    pub center: [f64; 2],
    pub width: f64,
    pub depth: f64,
    pub thickness: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hole {
    pub x: f64,
    pub y: f64,
    pub diameter: f64,
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    MinX,
    MaxX,
    MinY,
    MaxY,
}

#[derive(Debug, Serialize)]
pub struct Candidate {
    pub reference: String,
    pub edge: Edge,
    pub along: f64,
    pub z: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Serialize)]
pub struct Measurements {
    pub board: Option<Dimensions>,
    pub holes: Vec<Hole>,
    pub candidates: Vec<Candidate>,
    pub missing_models: Vec<String>,
    pub above: f64,
    pub below: f64,
}

pub(crate) fn dimensions(board: &Board) -> Option<Dimensions> {
    let (ok, poly) = board_polygon_outlines(board, false);
    if !ok || poly.outline_count() != 1 || poly.hole_count(0) != 0 {
        return None;
    }
    let p = poly.coutline(0).cpoints();
    if p.len() != 4
        || (0..4).any(|i| {
            let a = p[i];
            let b = p[(i + 1) % 4];
            (a.x == b.x) == (a.y == b.y)
        })
    {
        return None;
    }
    let a = p[0];
    let b = p[2];
    Some(Dimensions {
        center: [
            (f64::from(a.x) + f64::from(b.x)) / 2e6,
            -(f64::from(a.y) + f64::from(b.y)) / 2e6,
        ],
        width: (f64::from(a.x) - f64::from(b.x)).abs() / 1e6,
        depth: (f64::from(a.y) - f64::from(b.y)).abs() / 1e6,
        thickness: f64::from(board.design.board_thickness) / 1e6,
    })
}

pub fn measure(board: &Board, cache: &mut ModelCache) -> Measurements {
    let mut result = Measurements {
        board: dimensions(board),
        holes: vec![],
        candidates: vec![],
        missing_models: vec![],
        above: 0.,
        below: 0.,
    };
    let half = f64::from(board.design.board_thickness) / 2e6;
    let mut instances = model_instances(board, (0., 0.)).into_iter().peekable();
    for (i, fp) in board.footprints.iter().enumerate() {
        for pad in &fp.pads {
            let d = pad.padstack.drill.size;
            if d.x > 0
                && d.x == d.y
                && matches!(pad.attribute, PadAttrib::Pth | PadAttrib::Npth)
                && (fp.reference().starts_with('H')
                    || pad.property == PadProp::Mechanical
                    || (pad.attribute == PadAttrib::Npth && fp.pads.len() == 1))
            {
                result.holes.push(Hole {
                    x: f64::from(pad.pos.x) / 1e6,
                    y: -f64::from(pad.pos.y) / 1e6,
                    diameter: f64::from(d.x) / 1e6,
                });
            }
        }
        if fp.models.is_empty() && fp.fpid.format().starts_with("MountingHole:MountingHole_") { continue; }
        let origin = cache.origin(board, fp);
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let mut missing = false;
        while let Some(m) = instances.next_if(|m| m.footprint == i) {
            let Some(model) = cache.get_model(&m.filename, &origin) else {
                missing = true;
                continue;
            };
            let (s, c) = m.rotation_angle.sin_cos();
            let a = m.rotation_axis;
            let mut any = false;
            for v in model.meshes.iter().flat_map(|mesh| &mesh.positions) {
                let p: [f64; 3] = std::array::from_fn(|j| f64::from(v[j]) * m.scale[j]);
                let dot = (0..3).map(|j| p[j] * a[j]).sum::<f64>();
                for j in 0..3 {
                    let k = (j + 1) % 3;
                    let l = (j + 2) % 3;
                    let t = m.translation[j]
                        + p[j] * c
                        + (a[k] * p[l] - a[l] * p[k]) * s
                        + a[j] * dot * (1. - c);
                    missing |= !t.is_finite();
                    lo[j] = lo[j].min(t);
                    hi[j] = hi[j].max(t);
                }
                any = true;
            }
            missing |= !any || m.scale.contains(&0.);
        }
        if missing || !lo[0].is_finite() {
            result.missing_models.push(fp.reference().to_owned());
            continue;
        }
        result.above = result.above.max(hi[2] - half);
        result.below = result.below.max(-lo[2] - half);
        if let Some(d) = &result.board {
            for (j, size, min, max) in [
                (0, d.width, Edge::MinX, Edge::MaxX),
                (1, d.depth, Edge::MinY, Edge::MaxY),
            ] {
                for (edge, gap) in [
                    (min, lo[j] - d.center[j] + size / 2.),
                    (max, d.center[j] + size / 2. - hi[j]),
                ] {
                    if gap <= 1. {
                        let k = 1 - j;
                        result.candidates.push(Candidate {
                            reference: fp.reference().to_owned(),
                            edge,
                            along: (lo[k] + hi[k]) / 2.,
                            z: (lo[2] + hi[2]) / 2.,
                            width: hi[k] - lo[k],
                            height: hi[2] - lo[2],
                        });
                    }
                }
            }
        }
    }
    result
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opening {
    pub edge: Edge,
    pub along: f64,
    pub z: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub board: Dimensions,
    #[serde(default)]
    pub measured_missing: bool,
    pub above: f64,
    pub below: f64,
    pub wall: f64,
    pub clearance: f64,
    pub standoff: f64,
    pub headroom: f64,
    pub post_diameter: f64,
    pub bore: f64,
    pub holes: Vec<Hole>,
    pub openings: Vec<Opening>,
}

pub fn check_models(board: &Board, cache: &mut ModelCache, models: &[PathBuf]) -> Result<Vec<String>, String> {
    use kelvin_render::model3d::fit;
    let mut findings = Vec::new();
    for (index, file) in models.iter().enumerate() {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let model = fit::load_case(file).map_err(|_| format!("Could not read a solid from {name}. Choose a STEP file with faces."))?;
        let report = fit::check(board, cache, Some(&model), &[]);
        if report.invalid_case { findings.push(format!("The geometry in {name} could not be checked.")); }
        for part in report.case_hits { findings.push(format!("{part} intersects {name}.")); }
        if index == 0 {
            if !report.missing_models.is_empty() { findings.push(format!("Missing models for {}.", report.missing_models.join(", "))); }
            for (a, b) in report.collisions { findings.push(format!("{a} and {b} overlap.")); }
        }
    }
    Ok(findings)
}

impl Measurements {
    pub fn connectors(&self) -> Vec<usize> {
        self.candidates.iter().enumerate().filter_map(|(i, part)| {
            part.reference.starts_with(['J', 'P']).then_some(i)
        }).collect()
    }

    pub fn draft(&self, wall: f64, clearance: f64, headroom: f64, cutouts: &[usize]) -> Result<Plan, Error> {
        let board = self.board.as_ref().ok_or(Error::Measure("A measured rectangular outline is needed for the two-piece case."))?;
        if !self.missing_models.is_empty() { return Err(Error::Measure("Add the missing 3D models before building the case.")); }
        let bore = self.holes.iter().map(|hole| hole.diameter).reduce(f64::min).unwrap_or(2.2);
        let post = self.holes.iter().map(|hole| hole.diameter).fold(bore, f64::max) + 2.0;
        let openings = cutouts.iter().map(|&index| {
            let part = self.candidates.get(index).ok_or(Error::Measure("Check the selected connector again."))?;
            Ok(Opening { edge: part.edge, along: part.along, z: part.z, width: part.width + 2.0 * clearance, height: part.height + 2.0 * clearance })
        }).collect::<Result<Vec<_>, Error>>()?;
        self.validate(Plan {
            board: board.clone(), above: self.above, below: self.below, wall, clearance,
            headroom, standoff: (self.below + clearance + 1.0).max(3.0),
            measured_missing: false, holes: self.holes.clone(), post_diameter: post, bore, openings,
        })
    }

    pub fn plan(&self, json: &str) -> Result<Plan, Error> {
        use Error::Measure;
        if json.len() > 65536 {
            return Err(Measure("Case plan exceeds 64 KiB."));
        }
        self.validate(serde_json::from_str(json).map_err(Error::Invalid)?)
    }

    fn validate(&self, p: Plan) -> Result<Plan, Error> {
        use Error::Measure;
        if !p.measured_missing && (self.board.is_none() || !self.missing_models.is_empty()) {
            return Err(Measure(
                "Measure the board envelope, missing parts and connector openings before confirming measured_missing.",
            ));
        }
        let d = &p.board;
        if self.board.as_ref().is_some_and(|b| b != d) {
            return Err(Measure(
                "Board dimensions changed. Measure the board again.",
            ));
        }
        if !(1.0..=1500.).contains(&d.width)
            || !(1.0..=1500.).contains(&d.depth)
            || !(0.1..=20.).contains(&d.thickness)
            || d.center.iter().any(|x| x.abs() > 3000.)
        {
            return Err(Measure(
                "Supply the measured rectangular board envelope and thickness in millimetres.",
            ));
        }
        if !(self.above..=500.).contains(&p.above)
            || !(self.below..=500.).contains(&p.below)
            || !(p.below + 0.2..=550.).contains(&p.standoff)
            || !(0.2..=100.).contains(&p.headroom)
        {
            return Err(Measure(
                "Measure both component heights and leave clearance above and below the board.",
            ));
        }
        if !(0.6..=20.).contains(&p.wall)
            || !(0.2..=50.).contains(&p.clearance)
            || p.holes.len() > 64
            || p.openings.len() > 64
            || !(0.5..=30.).contains(&p.bore)
            || !(p.bore + 1.0..=50.).contains(&p.post_diameter)
        {
            return Err(Measure(
                "Check wall thickness, clearance, post and bore diameters, and the 64 opening and post limits.",
            ));
        }
        let [x, y] = d.center;
        for (i, h) in p.holes.iter().enumerate() {
            if !(p.bore..=p.post_diameter - 0.5).contains(&h.diameter)
                || (h.x - x).abs() + p.post_diameter / 2. >= d.width / 2. + p.clearance
                || (h.y - y).abs() + p.post_diameter / 2. >= d.depth / 2. + p.clearance
                || p.holes[..i]
                    .iter()
                    .any(|o| (o.x - h.x).hypot(o.y - h.y) <= p.post_diameter)
            {
                return Err(Measure(
                    "Check mounting hole diameters, spacing and distance from the walls.",
                ));
            }
        }
        for o in &p.openings {
            let (mid, len) = match o.edge {
                Edge::MinX | Edge::MaxX => (y, d.depth),
                _ => (x, d.width),
            };
            if o.width < 0.2
                || o.height < 0.2
                || (o.along - mid).abs() + o.width / 2. >= len / 2. + p.clearance
                || o.z - o.height / 2. <= -d.thickness / 2. - p.standoff
                || o.z + o.height / 2. >= d.thickness / 2. + p.above + p.headroom
            {
                return Err(Measure(
                    "Measure the opening inside the wall, clear of corners, floor and lid.",
                ));
            }
        }
        Ok(p)
    }
}

mod tools;
pub use tools::{install_tools, tools_ready};

const RELEASE: &str = "text-to-cad-505e299a1bfe506a31c20a655f677c1bed951533";
const RECIPE: &str = include_str!("enclosure/recipe.py");

impl Measurements {
    pub fn build(&self, private_copy: &Path, json: &str) -> Result<PathBuf, Error> {
        let plan = self.plan(json)?;
        let tools = tools::locate().ok_or(Error::Tool(
            "Install the case tools before building a case.",
        ))?;
        let mut cmd = Command::new(tools.join(tools::PYTHON));
        cmd.env_clear()
            .current_dir(&tools)
            .args(["-I", "-S", "-B", "-c", RECIPE])
            .env("CAD_NO_UPDATE", "1")
            .env("DO_NOT_TRACK", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        if let Some(root) = std::env::var_os("SystemRoot") {
            cmd.env("SystemRoot", root);
        }
        let mut child = cmd.spawn()?;
        let input = serde_json::to_vec(&plan).map_err(Error::Invalid)?;
        let sent = child.stdin.take().expect("piped stdin").write_all(&input);
        let output = child.wait_with_output()?;
        if output.status.code() == Some(78) {
            return Err(Error::Tool(
                "Case tools require cad 0.11.30 and its build123d dependencies. Repair the Kelvin tool bundle.",
            ));
        }
        sent?;
        if !output.status.success() {
            return Err(Error::Tool(
                "Case construction or solid checks failed. Review the measurements.",
            ));
        }
        let mut bytes = output.stdout.as_slice();
        let bad = Error::Tool("Case tools returned incomplete STEP or STL files.");
        let mut files = Vec::new();
        for name in ["base.step", "base.stl", "lid.step", "lid.stl"] {
            let Some((size, rest)) = bytes.split_first_chunk::<4>() else {
                return Err(bad);
            };
            let len = u32::from_le_bytes(*size) as usize;
            if len < 84 || len > rest.len() {
                return Err(bad);
            }
            let (data, tail) = rest.split_at(len);
            if name.ends_with(".step") && !data.starts_with(b"ISO-10303-21") {
                return Err(bad);
            }
            files.push((name, data));
            bytes = tail;
        }
        if !bytes.is_empty() {
            return Err(bad);
        }
        files.push(("measurements.json", json.as_bytes()));
        fs::create_dir_all(private_copy)?;
        let mut dir = private_copy.join("case");
        for n in 2.. {
            match fs::create_dir(&dir) {
                Ok(()) => break,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    dir = private_copy.join(format!("case-{n}"))
                }
                Err(e) => return Err(e.into()),
            }
        }
        for (name, data) in files {
            fs::File::create_new(dir.join(name))?.write_all(data)?;
        }
        Ok(dir)
    }
}
