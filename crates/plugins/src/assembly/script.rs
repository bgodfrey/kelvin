use super::*;
use crate::check::{Made, Work};
use crate::error::Failure;
use crate::host::{HostState, parse};
use crate::policy::Permission;
use kelvin_engine::assembly::{BoardLink, Kind, Link, Opening, Severity, Thing, bom};
use kelvin_engine::core::Engine;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Move {
    id: String,
    at: Option<[f64; 3]>,
    turn: Option<[f64; 3]>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Patch {
    add: Vec<BoardLink>,
    r#move: Vec<Move>,
    link: Vec<Link>,
    unlink: Vec<String>,
    thing: Vec<Thing>,
    opening: Vec<Opening>,
}

impl Patch {
    fn apply(self, product: &mut Assembly) -> Result<(), String> {
        product.boards.extend(self.add);
        for edit in self.r#move {
            let index = product.boards.iter().position(|b| b.id == edit.id).ok_or_else(|| format!("No board named {}.", edit.id))?;
            let mut pose = product.boards[index].pose;
            if let Some(at) = edit.at { pose.at = at; }
            if let Some(turn) = edit.turn { pose.turn = turn; }
            product.place_board(index, pose);
        }
        for id in self.unlink {
            let index = product.links.iter().position(|link| link.id == id).ok_or_else(|| format!("No link named {id}."))?;
            product.links.remove(index);
        }
        for link in self.link {
            if let Some(old) = product.links.iter_mut().find(|old| old.id == link.id) { *old = link; }
            else { product.links.push(link); }
        }
        for thing in self.thing {
            if let Some(old) = product.things.iter_mut().find(|old| old.id == thing.id) { *old = thing; }
            else { product.things.push(thing); }
        }
        for opening in self.opening {
            if let Some(old) = product.openings.iter_mut().find(|old| old.part == opening.part) { *old = opening; }
            else { product.openings.push(opening); }
        }
        Ok(())
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Request {
    file: Option<String>,
    board: Option<String>,
    show: Vec<String>,
    patch: Option<Patch>,
    scope: Option<Scope>,
    severity: Option<Severity>,
    kind: Option<Kind>,
    query: Option<String>,
    units: Option<u32>,
    letter: bool,
}

fn read(product: &Loaded, args: &Request) -> Result<Value, String> {
    let mut out = json!({});
    let model = &product.assembly;
    let selected = |id: &str| args.board.as_deref().is_none_or(|name| name == id);
    if args.show.is_empty() { return Err("Choose boards, connectors, links, things or openings.".into()); }
    for name in &args.show {
        out[name] = match name.as_str() {
            "boards" => json!(model.boards.iter().filter(|b| selected(&b.id)).collect::<Vec<_>>()),
            "links" => json!(model.links),
            "things" => json!(model.things),
            "openings" => json!(model.openings),
            "connectors" => {
                let mut rows = vec![];
                for (id, one) in &product.boards {
                    if !selected(id) { continue; }
                    for part in &one.board.footprints {
                        let reference = part.reference();
                        let key = format!("{id}:{reference}");
                        if !reference.starts_with(['J','P']) && !model.links.iter().flat_map(|l| l.pins.iter().flatten()).any(|p| p.part.to_string() == key) { continue; }
                        let pins: Vec<_> = part.pads.iter().filter(|pad| !pad.number.is_empty()).map(|pad| (&pad.number, one.board.net_name(pad.net.max(0)))).collect();
                        let mut seen = std::collections::BTreeSet::new();
                        let unique: Vec<_> = pins.into_iter().filter(|pair| seen.insert(*pair)).collect();
                        rows.push(json!([key, unique]));
                    }
                }
                json!(rows)
            }
            _ => return Err(format!("Unknown section {name}. Choose boards, connectors, links, things or openings.")),
        };
    }
    Ok(out)
}

pub(crate) struct Pending {
    path: PathBuf,
    before: Assembly,
    after: Assembly,
}

fn failed(error: impl std::fmt::Display) -> Failure {
    Failure::new("assembly", "kelvin.assembly", error.to_string(), "check the assembly path and board names")
}

impl Pending {
    pub(crate) fn case(path: PathBuf, before: Assembly, after: Assembly) -> Self {
        Self { path, before, after }
    }

    pub(crate) fn save(self, state: &mut HostState) -> Result<(), Failure> {
        let op = "kelvin.assembly.change";
        if state.reach.dry { return Ok(()); }
        if assembly::read(&self.path).map_err(failed)? != self.before {
            return Err(failed("The assembly changed. Read it again before editing."));
        }
        state.outputs.provisional(op, &self.path)?;
        assembly::write(&self.path, &self.after).map_err(failed)?;
        state.outputs.record(&self.path);
        Ok(())
    }
}

fn run(dir: PathBuf, op: &str, args: Request) -> Result<Made, String> {
    let path = match &args.file {
        Some(name) if Path::new(name).file_name().is_some_and(|n| n == name.as_str()) && is_file(Path::new(name)) => dir.join(name),
        Some(_) => return Err("Give the .kelvin-assembly file name in this folder.".into()),
        None => locate(&dir)?,
    };
    confined(&dir, &path)?;
    let model = assembly::read(&path).map_err(|e| e.to_string())?;
    validate(&dir, &model)?;
    if op == "assembly_read" && !args.show.iter().any(|s| s == "connectors") {
        return read(&Loaded { dir, assembly: model, boards: Default::default(), missing: vec![] }, &args).map(Made::said);
    }
    let product = Loaded::of(dir.clone(), model);
    if !product.missing.is_empty() && op != "assembly_check" { return Err(product.missing[0].message.clone()); }
    let reply = match op {
        "assembly_read" => read(&product, &args)?,
        "assembly_trace" => json!(trace(&product, args.query.as_deref().ok_or("Give a pin or net.")?)),
        "assembly_bom" => json!(bom::rows(&product, std::num::NonZeroU32::new(args.units.unwrap_or(1)).ok_or("Give a positive quantity.")?.get())),
        "assembly_check" => {
            let mut report = scoped(&product, args.scope);
            report.findings.retain(|f| args.severity.is_none_or(|s| f.severity == s) && args.kind.is_none_or(|k| f.kind == k));
            json!(report.findings)
        }
        "assembly_guide" | "assembly_package" => {
            let (files, steps) = crate::assembly_guide::generate(&product, args.units.unwrap_or(1), args.letter, op == "assembly_package")?;
            let mut made = Made::said(json!({"steps":steps.len()}));
            made.files = files.into_iter().collect();
            return Ok(made);
        }
        "assembly_change" => {
            let mut after = product.assembly.clone();
            args.patch.ok_or("Give a patch.")?.apply(&mut after)?;
            validate(&dir, &after)?;
            let prior = check(&product).findings;
            let next = check(&Loaded::of(dir, after.clone())).findings;
            let mut made = Made::said(json!({
                "caused": next.iter().filter(|f| !prior.contains(f)).collect::<Vec<_>>(),
                "cleared": prior.iter().filter(|f| !next.contains(f)).collect::<Vec<_>>(),
            }));
            made.assembly = Some(Pending { path, before: product.assembly, after });
            return Ok(made);
        }
        _ => return Err("Choose read, trace, bom, check or change.".into()),
    };
    Ok(Made::said(reply))
}

pub(crate) fn begin(op: &str, engine: &Engine, state: &HostState, args: Value) -> Result<Work, Failure> {
    state.permissions.require(Permission::BoardRead, op)?;
    state.permissions.require(Permission::FilesRead, op)?;
    if matches!(op, "assembly_guide" | "assembly_package") {
        state.gate(op)?;
        state.permissions.require(Permission::FilesWrite, op)?;
    }
    if op == "assembly_change" {
        state.gate(op)?;
        state.permissions.require(Permission::ProjectWrite, op)?;
        if !matches!(state.permissions.task, Some(crate::policy::Job::Whole | crate::policy::Job::Design)) {
            state.permissions.require(Permission::FilesWrite, op)?;
        }
    }
    let args = parse(op, args)?;
    let dir = engine.design().dir.canonicalize().map_err(failed)?;
    let op = op.to_owned();
    Ok(Box::new(move |_| run(dir, &op, args).map_err(failed)))
}
