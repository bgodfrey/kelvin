use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::grade::Kicad;
use super::prng::Rng;
use super::spec::{Draft, Expect, Job, Seeding};
use crate::bench_ax::Verdict;
use crate::bench_ax::board::board_setup;
use crate::bench_ax::corpus;

#[derive(Serialize, Deserialize)]
pub struct ClassWant {
    pub name: String,
    pub track_width: f64,
    pub clearance: f64,
}

#[derive(Serialize, Deserialize)]
pub struct Wanted {
    pub copper_layers: u32,
    pub dielectrics: Vec<f64>,
    pub classes: Vec<ClassWant>,
    pub variables: Vec<(String, String)>,
    pub title: String,
}

const EXTRA_CLASSES: [&str; 6] = ["Power", "Analog", "Digital", "Signal", "Motor", "RF"];
const VARIABLE_NAMES: [&str; 5] = ["PROJECT_CODE", "CUSTOMER", "ASSEMBLY", "SITE", "BATCH"];
const VARIABLE_WORDS: [&str; 6] = ["AERO", "NOVA", "HELIX", "ORBIT", "QUARTZ", "VESPER"];
const TITLES: [&str; 6] = ["Field Logger", "Bench Probe", "Lab Node", "Pocket Monitor", "Panel Controller", "Debug Adapter"];

pub fn layer_names(count: u32) -> Vec<String> {
    let mut names = vec!["F.Cu".to_string()];
    for index in 1..count - 1 {
        names.push(format!("In{index}.Cu"));
    }
    names.push("B.Cu".to_string());
    names
}

pub fn generate(rng: &mut Rng) -> Result<Draft, String> {
    let copper_layers = 2 + 2 * rng.below(3) as u32;
    let dielectrics = (0..copper_layers - 1).map(|_| [0.2, 0.4, 0.5, 0.8, 1.0, 1.2, 1.5, 1.6][rng.below(8)]).collect::<Vec<_>>();
    let extra = rng.between(1, 3);
    let names = rng.take(EXTRA_CLASSES.iter().map(std::string::ToString::to_string).collect(), extra);
    let widths = rng.take(vec![0.15, 0.25, 0.4, 0.6, 0.8, 1.0, 1.2], extra);
    let mut classes = vec![ClassWant { name: "Default".to_string(), track_width: [0.2, 0.25, 0.3, 0.5][rng.below(4)], clearance: [0.15, 0.2, 0.25][rng.below(3)] }];
    for (name, track_width) in names.into_iter().zip(widths) {
        classes.push(ClassWant { name, track_width, clearance: [0.15, 0.2, 0.25, 0.3, 0.4, 0.5][rng.below(6)] });
    }
    let var_names = rng.take(VARIABLE_NAMES.iter().map(std::string::ToString::to_string).collect(), 2);
    let variables = vec![
        (var_names[0].clone(), format!("{}-{}", VARIABLE_WORDS[rng.below(VARIABLE_WORDS.len())], rng.between(10, 99))),
        (var_names[1].clone(), format!("{}-{}", ["LOT", "SN", "BUILD"][rng.below(3)], rng.between(100, 999))),
    ];
    let title = format!("{} {}", TITLES[rng.below(TITLES.len())], rng.between(2, 12));
    let wanted = Wanted { copper_layers, dielectrics, classes, variables, title };
    let prompt = prompt(&wanted);
    let seeding = Seeding { copy: Some(corpus().join("pic_programmer")), write: Vec::new() };
    Ok(Draft { name: "pic_programmer".to_string(), prompt, expect: Expect::Setup(wanted), seeding })
}

fn prompt(wanted: &Wanted) -> String {
    let layers = layer_names(wanted.copper_layers);
    let mut stack = String::new();
    for (index, layer) in layers.iter().enumerate() {
        if index > 0 {
            stack.push_str(&format!("\n- dielectric {} between {} and {}: {} mm thick", index, layers[index - 1], layer, wanted.dielectrics[index - 1]));
        }
        stack.push_str(&format!("\n- {} copper, 0.035 mm thick", layer));
    }
    let classes = wanted.classes.iter().map(|class| format!("{} (track width {} mm, clearance {} mm)", class.name, class.track_width, class.clearance)).collect::<Vec<_>>().join("\n- ");
    let variables = wanted.variables.iter().map(|(name, value)| format!("{name} = {value}")).collect::<Vec<_>>().join("\n- ");
    format!(
        "In this project, set up the board and project settings from this specification. Change nothing else: the schematic, placement, routing and outlines stay as they are, and the board must still pass DRC with no errors and no unconnected items.\n\nBoard stackup, top to bottom:{stack}\n\nNet classes (exactly these, in the project settings):\n- {classes}\n\nText variables (exactly these):\n- {variables}\n\nTitle block title on the board: \"{}\"\n\nSave the project. Finish with a short report of the layer count, the net classes and the title you set.",
        wanted.title
    )
}

fn near(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

pub fn grade(_kicad: &Kicad, work: &Path, _seed: &Path, job: &Job, wanted: &Wanted) -> Result<(Vec<Verdict>, Value), String> {
    let mut verdicts = Vec::new();
    let project: Result<Value, String> = fs::read_to_string(work.join(format!("{}.kicad_pro", job.name))).map_err(|e| e.to_string()).and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()));
    match &project {
        Err(reason) => {
            verdicts.push(Verdict::new("project file", false, format!("{} is not readable JSON: {reason}", job.name)));
            return Ok((verdicts, Value::Null));
        }
        Ok(_) => verdicts.push(Verdict::new("project file", true, "readable JSON")),
    }
    let project = project.unwrap();
    let classes = project["net_settings"]["classes"].as_array();
    let found: Vec<(String, f64, f64)> = classes.map_or_else(Vec::new, |list| list.iter().map(|class| (class["name"].as_str().unwrap_or_default().to_string(), class["track_width"].as_f64().unwrap_or(0.0), class["clearance"].as_f64().unwrap_or(0.0))).collect());
    for want in &wanted.classes {
        let hit = found.iter().find(|(name, _, _)| name == &want.name);
        let ok = hit.is_some_and(|(_, width, clearance)| near(*width, want.track_width, 0.001) && near(*clearance, want.clearance, 0.001));
        verdicts.push(Verdict::new(&format!("net class {}", want.name), ok, match hit {
            Some((_, width, clearance)) => format!("track width {width} mm, clearance {clearance} mm; wanted {} mm and {} mm", want.track_width, want.clearance),
            None => format!("class {} is missing", want.name),
        }));
    }
    let wanted_names: Vec<&str> = wanted.classes.iter().map(|class| class.name.as_str()).collect();
    let found_names: Vec<&str> = found.iter().map(|(name, _, _)| name.as_str()).collect();
    verdicts.push(Verdict::new("net class set", found_names.len() == wanted_names.len() && wanted_names.iter().all(|name| found_names.contains(name)), format!("found {found_names:?}, wanted {wanted_names:?}")));
    let variables = project["text_variables"].as_object();
    for (name, value) in &wanted.variables {
        let hit = variables.and_then(|map| map.get(name)).and_then(Value::as_str);
        verdicts.push(Verdict::new(&format!("text variable {name}"), hit == Some(value.as_str()), hit.map_or_else(|| format!("{name} is missing"), |found| format!("{name} = {found}, wanted {value}"))));
    }
    let variable_count = variables.map_or(0, serde_json::Map::len);
    verdicts.push(Verdict::new("text variable set", variable_count == wanted.variables.len(), format!("{variable_count} variables, wanted {}", wanted.variables.len())));
    let board = work.join(format!("{}.kicad_pcb", job.name));
    let setup = board_setup(&board)?;
    let layers = layer_names(wanted.copper_layers);
    verdicts.push(Verdict::new("copper layers", setup.layers == layers, format!("found {:?}, wanted {layers:?}", setup.layers)));
    let mut stack = Vec::new();
    for (index, layer) in layers.into_iter().enumerate() {
        if index > 0 {
            stack.push((format!("dielectric {index}"), wanted.dielectrics[index - 1]));
        }
        stack.push((layer, 0.035));
    }
    let ok = setup.stack.len() == stack.len() && setup.stack.iter().zip(&stack).all(|((name, thickness), (layer, mm))| {
        name == layer && near(*thickness, *mm, if name.ends_with(".Cu") { 0.0005 } else { 0.005 })
    });
    verdicts.push(Verdict::new("stackup", ok, format!("found {:?}, wanted {stack:?} in mm", setup.stack)));
    verdicts.push(Verdict::new("title block", setup.title == wanted.title, format!("found {:?}, wanted {:?}", setup.title, wanted.title)));
    Ok((verdicts, Value::Null))
}
