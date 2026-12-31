use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kelvin_engine::assembly::{self, Assembly, Face, Loaded, PartRef, Pose, Role, Shape, Thing};
use kelvin_engine::core::Engine;
use kelvin_render::model3d::fit;
use serde_json::{Value, json};

use super::measure::{Form, bounds, polygon, short};
use super::plan::Named;
use super::script::{Table, refused};
use super::{Built, Dimensions, Edge, Hole, Join, Measurements, OpeningAsk, Outline, Plan, Request};
use crate::assembly::{Pending, confined, locate, validate};
use crate::error::Failure;
use crate::policy::{Job, Permission, Permissions};

pub(super) enum Input {
    Single(Table),
    Product(PathBuf),
}

pub(super) struct Scene {
    pub measured: Measurements,
    tables: Vec<(Table, Measurements)>,
    product: Option<Product>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub(super) struct Plate(String, Vec<[f64; 2]>, f64, f64, usize);

#[derive(Clone, Debug, serde::Serialize)]
pub(super) struct Mount(f64, f64, Option<[f64; 4]>);

struct Product {
    path: PathBuf,
    model: Assembly,
    origin: [f64; 3],
    boards: Value,
    mounts: Vec<Mount>,
    plates: Vec<Plate>,
    openings: Vec<OpeningAsk>,
    floor_cuts: Vec<Value>,
}

fn extent(pose: Pose, low: [f64; 3], high: [f64; 3]) -> [[f64; 3]; 2] {
    let mut corners = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    for mask in 0..8 {
        let point = pose.place(std::array::from_fn(|i| if mask & (1 << i) == 0 { low[i] } else { high[i] }));
        for i in 0..3 {
            corners[0][i] = corners[0][i].min(point[i]);
            corners[1][i] = corners[1][i].max(point[i]);
        }
    }
    corners
}

impl Input {
    pub fn of(engine: &Engine, permissions: &Permissions, op: &str) -> Result<Self, Failure> {
        if engine.design().board.is_some() {
            return Table::of(engine, op).map(Self::Single);
        }
        permissions.require(Permission::FilesRead, op)?;
        if op == "kelvin.case.build" && !(permissions.task == Some(Job::Case) && permissions.task_output == Some("case")) {
            permissions.require(Permission::ProjectWrite, op)?;
            permissions.require(Permission::FilesWrite, op)?;
        }
        let dir = engine.design().dir.canonicalize().map_err(|e| refused(op, e.to_string()))?;
        Ok(Self::Product(dir))
    }

    pub fn measured(self, op: &str) -> Result<Scene, Failure> {
        match self {
            Self::Single(table) => {
                let (table, measured) = table.measured();
                Ok(Scene { measured: measured.clone(), tables: vec![(table, measured)], product: None })
            }
            Self::Product(dir) => Scene::open(&dir).map_err(|e| refused(op, e)),
        }
    }
}

impl Scene {
    fn open(dir: &Path) -> Result<Self, String> {
        let path = locate(dir)?;
        confined(dir, &path)?;
        let model = assembly::read(&path).map_err(|e| e.to_string())?;
        validate(dir, &model)?;
        let loaded = Loaded::of(dir.to_owned(), model);
        if let Some(finding) = loaded.missing.first() {
            return Err(finding.message.clone());
        }
        let model = loaded.assembly;
        let mut tables = Vec::new();
        let mut boards = json!({});
        let mut all = Vec::new();
        let mut plates = Vec::new();
        let mut top = f64::NEG_INFINITY;
        let mut bottom = f64::INFINITY;
        for link in &model.boards {
            let board = &loaded.boards[&link.id];
            let cache = kelvin_engine::pcb::model3d::cache::ModelCache::new(board.project.as_deref(), board.file.parent().unwrap_or(dir));
            let (table, m) = Table { board: board.board.clone(), cache }.measured();
            let size = m.board.as_ref().ok_or_else(|| format!("Close the outline on {}.", link.id))?;
            let points = polygon(&board.board).ok_or_else(|| format!("Close the outline on {}.", link.id))?;
            let mut surfaces = Vec::with_capacity(2 * points.len());
            let mut low = f64::INFINITY;
            let mut high = f64::NEG_INFINITY;
            for z in [0.0, -size.thickness] {
                for [x, y] in &points {
                    let [x, y, z] = link.pose.place([x - link.origin[0], y + link.origin[1], z]);
                    low = low.min(z);
                    high = high.max(z);
                    surfaces.push([x, y]);
                }
            }
            top = top.max(high);
            bottom = bottom.min(low);
            boards[&link.id] = json!({
                "box": bounds(&surfaces).map(short), "z":[short(low),short(high)],
                "above":short(m.above), "below":short(m.below), "holes":m.holes.len(), "missing":m.missing_models,
            });
            all.extend_from_slice(&surfaces);
            surfaces.truncate(points.len());
            plates.push((link.id.clone(), surfaces, low, high, m.holes.len()));
            tables.push((table, m));
        }
        if tables.is_empty() {
            return Err("Add a board before measuring a case.".into());
        }
        let [a, b, d, e] = bounds(&all);
        let origin = [(a + d) / 2.0, (b + e) / 2.0, top];
        let (w, h) = (d - a, e - b);
        let mut measured = Measurements {
            board: Some(Dimensions { center: [origin[0], origin[1]], width: w, depth: h, thickness: top - bottom }),
            outline: Some(Outline { form: Form::Rect([w, h, 0.0]), bounds: [-w / 2.0, -h / 2.0, w / 2.0, h / 2.0] }),
            holes: vec![],
            hole_names: vec![],
            pads: vec![],
            parts: vec![],
            candidates: vec![],
            missing_models: vec![],
            above: 0.0,
            below: 0.0,
        };
        let plates: Vec<Plate> = plates
            .into_iter()
            .map(|(id, points, low, high, count)| {
                let points: Vec<_> = points.iter().map(|[x, y]| [x - origin[0], y - origin[1]]).collect();
                Plate(id, points, low - top, high - top, count)
            })
            .collect();
        let mut mounts = Vec::new();
        for (link, (_, m)) in model.boards.iter().zip(&tables) {
            let size = m.board.as_ref().expect("outline checked");
            let center = link.pose.place([size.center[0] - link.origin[0], size.center[1] + link.origin[1], 0.0]);
            let pose = Pose { at: std::array::from_fn(|i| center[i] - origin[i]), turn: link.pose.turn };
            let z = pose.at[2];
            let other = pose.place([0.0, 0.0, -size.thickness])[2];
            for (hole, name) in m.holes.iter().zip(&m.hole_names) {
                let [x, y, _] = pose.place([hole.x, hole.y, 0.0]);
                let key = format!("{}:{name}", link.id);
                let existing = model.things.iter().find_map(|thing| {
                    if thing.id.starts_with("case-") {
                        return None;
                    }
                    let Shape::Screw { thread, length, head, head_height } = thing.shape.as_ref()? else { return None };
                    thing.holes.iter().any(|hole| hole.to_string() == key).then_some([*thread, *length, *head, *head_height])
                });
                mounts.push(Mount(z.min(other), z.max(other), existing));
                measured.holes.push(Hole { x, y, diameter: hole.diameter });
                measured.hole_names.push(key);
            }
            for &[a, b, d, e] in &m.pads {
                let [lo, hi] = extent(pose, [a, b, 0.0], [d, e, 0.0]);
                measured.pads.push([lo[0], lo[1], hi[0], hi[1]]);
            }
            for mut part in m.parts.clone() {
                [part.low, part.high] = extent(pose, part.low, part.high);
                part.reference = format!("{}:{}", link.id, part.reference);
                measured.above = measured.above.max(part.high[2]);
                measured.below = measured.below.max(bottom - top - part.low[2]);
                measured.parts.push(part);
            }
            measured.missing_models.extend(m.missing_models.iter().map(|name| format!("{}:{name}", link.id)));
        }
        let mut openings = Vec::new();
        let mut floor_cuts = Vec::new();
        for o in &model.openings {
            let name = o.part.to_string();
            let part = measured
                .parts
                .iter_mut()
                .find(|p| p.reference == name)
                .ok_or_else(|| format!("Check the opening for {name}. Its part is missing."))?;
            if o.plug.is_some() {
                part.plug = o.plug;
            }
            let size = |i: usize| part.high[i] - part.low[i];
            let center = |i: usize| (part.high[i] + part.low[i]) / 2.0;
            let edge = match o.face {
                Face::Left => Edge::MinX,
                Face::Right => Edge::MaxX,
                Face::Front => Edge::MinY,
                Face::Back => Edge::MaxY,
                Face::Top => Edge::Top,
                Face::Bottom => {
                    let plug = o.plug.unwrap_or_default();
                    let rect = [size(0).max(plug[0]) + 1.0, size(1).max(plug[1]) + 1.0];
                    floor_cuts.push(json!({"cut":[{"on":"bottom","at":[center(0),center(1)],"rect":rect,"r":0.5,"depth":200}]}));
                    continue;
                }
            };
            let mut named = Named { part: Some(name), side: Some(edge), r: Some(0.8), ..Named::default() };
            if edge == Edge::Top {
                let plug = o.plug.unwrap_or_default();
                named.size = Some([size(0).max(plug[0]) + 1.0, size(1).max(plug[1]) + 1.0]);
            } else {
                let across = 1 - edge.axis().0;
                let plug = part.plug.unwrap_or_default();
                let plate =
                    plates.iter().find(|plate| plate.0 == o.part.board).ok_or_else(|| format!("Check the board for {}.", o.part))?;
                let (low, high) = if part.high[2] > plate.3 + 0.5 {
                    (part.low[2].max(plate.3), part.high[2])
                } else {
                    (part.low[2], part.high[2].min(plate.2))
                };
                named.at = Some([center(across), (low + high) / 2.0]);
                named.size = Some([size(across).max(plug[0]) + 1.0, (high - low).max(plug[1]) + 1.0]);
            }
            openings.push(OpeningAsk::Named(named));
        }
        Ok(Self { measured, tables, product: Some(Product { path, model, origin, boards, mounts, plates, openings, floor_cuts }) })
    }

    pub fn changed(&self, saved: &super::Saved) -> Vec<String> {
        let mut changes = self.measured.changed(&saved.board);
        if let Some(product) = &self.product
            && saved.board["assembly_origin"] != json!(product.origin)
        {
            changes.push("The boards moved relative to the case.".into());
        }
        changes
    }

    pub fn describe(&self, reply: &mut Value) {
        if let Some(product) = &self.product {
            reply["boards"] = product.boards.clone();
            reply["origin"] = json!(product.origin);
            if reply.get("parts").is_some() {
                reply["connectors"] =
                    json!(product.model.openings.iter().map(|o| json!({"part":o.part,"side":o.face})).collect::<Vec<_>>());
                for row in reply["parts"].as_array_mut().into_iter().flatten() {
                    for i in 1..=6 {
                        row[i] = json!(short(row[i].as_f64().unwrap_or_default() + product.origin[(i - 1) % 3]));
                    }
                }
                for hole in reply["holes"].as_array_mut().into_iter().flatten() {
                    for i in 0..2 {
                        hole[i] = json!(short(hole[i].as_f64().unwrap_or_default() + product.origin[i]));
                    }
                }
            }
        }
    }

    pub fn plan(&self, request: &Request, op: &str) -> Result<Plan, Failure> {
        let mut ask = request.clone();
        if let Some(product) = &self.product {
            if ask.shell != Some(false) {
                if let Some(link) = product.model.boards.iter().find(|link| link.pose.turn_only([0.0, 0.0, 1.0])[2].abs() < 0.999999) {
                    return Err(refused(
                        op,
                        format!("{} needs angled supports. Lay it flat or shape the supports with shell off.", link.id),
                    ));
                }
                if product.plates.iter().any(|plate| plate.4 == 0) {
                    ask.join.get_or_insert(Join::Snap);
                }
                ask.headroom.get_or_insert(6.0);
                ask.standoff.get_or_insert((self.measured.below + 1.0).max(5.0));
                if ask.openings.is_none() && !product.floor_cuts.is_empty() {
                    ask.pieces.entry("base".into()).or_default().extend(product.floor_cuts.clone());
                }
                ask.openings.get_or_insert_with(|| product.openings.clone());
                if product.mounts.iter().any(|m| m.2.is_some()) {
                    ask.join.get_or_insert(Join::Snap);
                }
            }
        }
        let mut plan = self.measured.plan(&ask).map_err(|e| refused(op, e.to_string()))?;
        if let Some(product) = &self.product {
            if request.openings.is_none() && plan.on() {
                plan.opened.extend(product.model.openings.iter().filter(|o| o.face == Face::Bottom).map(|o| o.part.to_string()));
            }
            plan.world_z = Some(product.origin[2]);
            plan.mounts = product.mounts.clone();
            plan.plates = product.plates.clone();
        }
        Ok(plan)
    }

    pub fn hits(
        &mut self,
        op: &str,
        files: &[PathBuf],
        shift: [f64; 3],
        turn: f64,
        heights: &BTreeMap<String, f64>,
    ) -> Result<Vec<Value>, Failure> {
        let Some(product) = &self.product else {
            let table = &mut self.tables[0].0;
            let boxes =
                self.measured.boxes(heights).or_else(|_| self.measured.boxes(&BTreeMap::new())).map_err(|e| refused(op, e.to_string()))?;
            return super::script::hits(op, &table.board, &mut table.cache, files, (shift, turn), &boxes);
        };
        let mut out = Vec::new();
        for file in files {
            let mut model = fit::load_case(file).map_err(|_| refused(op, "Choose a STEP file with solid faces."))?;
            fit::place(&mut model, shift, turn);
            let bounds = fit::bounds(&model).map(|p| p.map(short));
            let mut hits = Vec::new();
            for (link, (table, m)) in product.model.boards.iter().zip(&mut self.tables) {
                let mut local = model.clone();
                let basis = [0, 1, 2].map(|axis| link.pose.turn_only(std::array::from_fn(|i| if axis == i { 1.0 } else { 0.0 })));
                let offset = [link.origin[0], -link.origin[1], m.board.as_ref().expect("outline checked").thickness / 2.0];
                for v in local.meshes.iter_mut().flat_map(|mesh| &mut mesh.positions) {
                    *v = std::array::from_fn(|i| {
                        (offset[i] + (0..3).map(|j| basis[i][j] * (f64::from(v[j]) - link.pose.at[j])).sum::<f64>()) as f32
                    });
                }
                let local_heights =
                    heights.iter().filter_map(|(key, h)| key.strip_prefix(&format!("{}:", link.id)).map(|k| (k.to_owned(), *h))).collect();
                let boxes = m.boxes(&local_heights).or_else(|_| m.boxes(&BTreeMap::new())).map_err(|e| refused(op, e.to_string()))?;
                let found = fit::case_hits(&table.board, &mut table.cache, &[&local], &boxes)
                    .ok_or_else(|| refused(op, format!("Check the outline of {}.", link.id)))?;
                hits.extend(found.into_iter().flatten().map(|name| format!("{}:{name}", link.id)));
            }
            out.push(json!({"file":file.file_name().unwrap_or_default().to_string_lossy(),"box":bounds.concat(),"hits":hits}));
        }
        Ok(out)
    }
}

impl Scene {
    pub fn attach(
        &self,
        built: &Built,
        before: Option<&super::Saved>,
        saved: &mut super::Saved,
        reply: &mut Value,
        op: &str,
    ) -> Result<Option<Pending>, Failure> {
        let Some(product) = &self.product else { return Ok(None) };
        let mut after = product.model.clone();
        let origin = product.origin;
        let mut things = Vec::new();
        for name in built.report.pieces.keys() {
            things.push(Thing {
                id: format!("case-{name}"),
                name: format!("Case {name}"),
                role: Role::Case,
                shape: Some(Shape::Step { file: format!("case/{name}.step") }),
                places: vec![Pose { at: [0.0; 3], turn: [0.0; 3] }],
                quantity: None,
                holes: vec![],
                grips: match name.as_str() {
                    "base" if built.report.levels.is_some() => product.model.boards.iter().map(|board| board.id.clone()).collect(),
                    "lid" if built.report.pieces.contains_key("base") => vec!["case-base".into()],
                    _ => vec![],
                },
                supply: None,
            });
        }
        for &(index, thread, length, head, head_height, z) in &built.report.hardware {
            let hole = &self.measured.holes[index];
            let key = &self.measured.hole_names[index];
            let reference = key.parse::<PartRef>().map_err(|_| refused(op, format!("Check the hole {key}.")))?;
            let pose = Pose { at: [hole.x + origin[0], hole.y + origin[1], z + origin[2]], turn: [180.0, 0.0, 0.0] };
            let id = format!("case-screw-{thread}-{length}");
            if let Some(thing) = things.iter_mut().find(|t| t.id == id && t.role == Role::Screw) {
                thing.places.push(pose);
                thing.holes.push(reference);
            } else {
                things.push(Thing {
                    id,
                    name: format!("M{thread} × {length} mm"),
                    role: Role::Screw,
                    shape: Some(Shape::Screw { thread, length, head, head_height }),
                    places: vec![pose],
                    quantity: None,
                    holes: vec![reference],
                    grips: vec!["case-base".into(), "case-lid".into()],
                    supply: None,
                });
            }
        }
        let prior: Vec<Thing> = before.and_then(|s| serde_json::from_value(s.board["case_things"].clone()).ok()).unwrap_or_default();
        after.things.retain(|t| {
            let generated = match &t.shape {
                Some(Shape::Step { file }) => {
                    t.role == Role::Case && t.id.strip_prefix("case-").is_some_and(|name| file == &format!("case/{name}.step"))
                }
                Some(Shape::Screw { thread, length, .. }) => t.role == Role::Screw && t.id == format!("case-screw-{thread}-{length}"),
                _ => false,
            };
            !generated || !prior.contains(t)
        });
        saved.board["case_things"] = json!(things);
        saved.board["assembly_origin"] = json!(origin);
        for thing in &mut after.things {
            if things.iter().any(|new| new.id == thing.id) {
                return Err(refused(op, format!("Rename {} before building the case.", thing.id)));
            }
            if built.report.pieces.contains_key("base")
                && thing.role == Role::Screw
                && thing.holes.iter().any(|h| self.measured.hole_names.contains(&h.to_string()))
                && !thing.grips.iter().any(|id| id == "case-base")
            {
                thing.grips.push("case-base".into());
            }
        }
        reply["things"] = json!(things.iter().map(|t| &t.id).collect::<Vec<_>>());
        reply["boards"] = product.boards.clone();
        reply["origin"] = json!(origin);
        after.things.extend(things);
        Ok(Some(Pending::case(product.path.clone(), product.model.clone(), after)))
    }
}
