use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kelvin_engine::core::import_stays_inside;
use kelvin_engine::geom::V2;
use kelvin_engine::gerber::{Circuit, read_circuit};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::error::Failure;
use crate::policy::{Level, Permissions, boundary};

const CALL: &str = "kelvin.fab.read(\"gerbers\")";

#[derive(Deserialize, Clone, Copy, Default)]
#[serde(rename_all = "lowercase")]
enum Shown {
    #[default]
    Full,
    Summary,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReadArgs {
    folder: PathBuf,
    #[serde(default)]
    detail: Shown,
}

pub(crate) fn run(open: &Path, folder: Option<&Path>, permissions: &Permissions, args: ReadArgs) -> Result<Value, Failure> {
    let base = if open.as_os_str().is_empty() { folder.unwrap_or(Path::new("")) } else { open };
    let path = if base.as_os_str().is_empty() { args.folder.clone() } else { base.join(&args.folder) };
    if permissions.level().is_none_or(|level| level < Level::All) {
        let limit = boundary(base).ok_or_else(|| Failure::new("needs level all", "kelvin.fab.read", "no design is open and this session was not started in a project folder", "start kelvin in the folder of the files, or ask the user to run it with `kelvin mcp --level all`"))?;
        import_stays_inside(&path, &path, &limit).map_err(|cause| Failure::new("needs level all", "kelvin.fab.read", cause, "copy the files into the project folder, or ask the user to run `kelvin mcp --level all`"))?;
    }
    if !path.exists() {
        return Err(Failure::new("no such folder", "kelvin.fab.read", format!("{} does not exist", path.display()), "name a folder or a zip of Gerber and drill files; kelvin.files() lists the project's files"));
    }
    let circuit = read_circuit(&path).map_err(|error| Failure::new("cannot read the files", "kelvin.fab.read", error.to_string(), CALL))?;
    Ok(facts(&circuit, args.detail))
}

fn mm(value: i32) -> f64 {
    (f64::from(value) / 100.0).round() / 10_000.0
}

fn put(row: &mut Map<String, Value>, key: &str, value: impl Into<Value>) {
    row.insert(key.to_owned(), value.into());
}

fn at(row: &mut Map<String, Value>, point: V2) {
    put(row, "x", mm(point.x));
    put(row, "y", mm(point.y));
}

pub fn fabrication_summary(path: &Path) -> Result<Value, String> {
    let circuit = read_circuit(path).map_err(|error| error.to_string())?;
    Ok(facts(&circuit, Shown::Summary))
}

fn facts(circuit: &Circuit, shown: Shown) -> Value {
    let mut out = Map::new();
    if let Some((min, max)) = circuit.extent {
        put(&mut out, "size_mm", json!([mm(max.x - min.x), mm(max.y - min.y)]));
    }
    if let Some((min, max)) = circuit.outline {
        put(&mut out, "outline", json!({ "x1": mm(min.x), "y1": mm(min.y), "x2": mm(max.x), "y2": mm(max.y) }));
    }
    put(&mut out, "copper", circuit.copper.iter().map(|file| file.layer.name()).collect::<Vec<_>>());
    let layers: Map<String, Value> = circuit.copper.iter().chain(&circuit.graphics).map(|file| (file.layer.name(), Value::from(file.name.clone()))).collect();
    put(&mut out, "layers", layers);
    put(&mut out, "drill_files", circuit.drill_files.clone());
    put(&mut out, "unknown", circuit.unknown.clone());
    if !circuit.warnings.is_empty() {
        put(&mut out, "warnings", circuit.warnings.clone());
    }
    put(
        &mut out,
        "counts",
        json!({ "holes": circuit.holes.len(), "pads": circuit.pads.len(), "vias": circuit.pads.iter().filter(|pad| pad.via).count(), "nets": circuit.nets.len(), "copper_islands_without_pad": circuit.bare_islands }),
    );
    let mut drills: BTreeMap<(i32, i32, bool), usize> = BTreeMap::new();
    for hole in &circuit.holes {
        *drills.entry((hole.drill, hole.slot_length().unwrap_or(0), hole.plated)).or_default() += 1;
    }
    let drills: Vec<Value> = drills
        .into_iter()
        .map(|((drill, slot, plated), count)| {
            let mut row = Map::new();
            put(&mut row, "drill", mm(drill));
            if slot > 0 {
                put(&mut row, "slot", json!([mm(slot), mm(drill)]));
            }
            put(&mut row, "plated", plated);
            put(&mut row, "count", count);
            Value::Object(row)
        })
        .collect();
    put(&mut out, "drills", drills);
    if matches!(shown, Shown::Summary) {
        return Value::Object(out);
    }
    let holes: Vec<Value> = circuit
        .holes
        .iter()
        .map(|hole| {
            let mut row = Map::new();
            at(&mut row, hole.centre());
            put(&mut row, "drill", mm(hole.drill));
            put(&mut row, "plated", hole.plated);
            if let Some(length) = hole.slot_length() {
                put(&mut row, "slot", json!([mm(length), mm(hole.drill)]));
            }
            Value::Object(row)
        })
        .collect();
    put(&mut out, "holes", holes);
    let nets: Vec<Value> = circuit
        .nets
        .iter()
        .enumerate()
        .map(|(index, net)| {
            let mut row = Map::new();
            put(&mut row, "net", index + 1);
            if !net.name.is_empty() {
                put(&mut row, "name", net.name.clone());
            }
            put(&mut row, "pads", net.pads.clone());
            let pins: Vec<String> = net.pads.iter().map(|&pad| &circuit.pads[pad]).filter(|pad| !pad.part.is_empty() && !pad.pin.is_empty()).map(|pad| format!("{}.{}", pad.part, pad.pin)).collect();
            if !pins.is_empty() {
                put(&mut row, "pins", pins);
            }
            Value::Object(row)
        })
        .collect();
    put(&mut out, "nets", nets);
    let pads: Vec<Value> = circuit
        .pads
        .iter()
        .map(|pad| {
            let mut row = Map::new();
            at(&mut row, pad.at);
            put(&mut row, "w", mm(pad.size.x));
            put(&mut row, "h", mm(pad.size.y));
            put(&mut row, "shape", pad.shape.name());
            put(&mut row, "side", pad.side.name());
            if let Some(hole) = pad.hole {
                put(&mut row, "drill", mm(circuit.holes[hole].drill));
            }
            put(&mut row, "net", pad.net);
            let name = &circuit.nets[pad.net as usize - 1].name;
            if !name.is_empty() {
                put(&mut row, "name", name.clone());
            }
            if !pad.part.is_empty() {
                put(&mut row, "ref", pad.part.clone());
            }
            if !pad.pin.is_empty() {
                put(&mut row, "pin", pad.pin.clone());
            }
            if pad.via {
                put(&mut row, "via", true);
            }
            Value::Object(row)
        })
        .collect();
    put(&mut out, "pads", pads);
    Value::Object(out)
}
