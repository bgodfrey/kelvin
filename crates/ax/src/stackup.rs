use std::path::PathBuf;

use kelvin_engine::core::{Call, Engine};
use kelvin_engine::fab::stackup::{default_planes, widths, Line, Preset, PRESETS};
use serde_json::json;

use crate::cli::Outcome;
use crate::fab::failure;

const USAGE: &str = "usage: kelvin pcb stackup --list\n\
       kelvin pcb stackup [BOARD] --preset ID [--planes LAYER,LAYER] [--gap MM] [-o FILE.kicad_pcb]\n\
       kelvin pcb stackup BOARD [--preset ID] --target CLASS=OHMS[d] ... [--planes LAYER,LAYER] [-o FILE]\n\
\n\
Lists the board house stackups, and for one of them the track widths for 50 ohm single and 90 and\n\
100 ohm differential lines on each signal layer, from KiCad's transmission line calculator at 1 GHz.\n\
With a BOARD the stackup is also written into the board's setup (in place, or to -o FILE).\n\
--planes names the reference planes; by default the two outer layers of a 2 layer board reference\n\
each other, and the second and next to last layers are planes otherwise. --gap is the space between\n\
the two tracks of a pair, for the table and for the differential targets: by default the gap of the\n\
first differential target's net class, else 0.15 mm.\n\
--target binds a net class to an impedance (50, or 90d for a differential pair): a tuning profile with\n\
the width for each signal layer of the board's stackup, so that routing takes that width on each layer.\n\
A class with its own track width keeps it.";

const DEFAULT_GAP: i32 = 150_000;
const ASYMMETRIC: f64 = 0.2;

struct Options {
    board: Option<PathBuf>,
    output: Option<PathBuf>,
    preset: Option<&'static Preset>,
    planes: Vec<usize>,
    named_planes: Option<String>,
    gap: Option<i32>,
    targets: Vec<serde_json::Value>,
}

fn target(text: &str) -> Result<serde_json::Value, String> {
    let (class, ohms) = text.rsplit_once('=').ok_or_else(|| format!("--target takes CLASS=OHMS, not {text:?}"))?;
    let (ohms, differential) = match ohms.strip_suffix('d') {
        Some(ohms) => (ohms, true),
        None => (ohms, false),
    };
    let ohms: f64 = ohms.parse().map_err(|_| format!("--target takes CLASS=OHMS, not {text:?}"))?;
    Ok(json!({ "netclass": class, "ohms": ohms, "type": if differential { "differential" } else { "single" } }))
}

fn planes(preset: &Preset, names: &str) -> Result<Vec<usize>, String> {
    names
        .split(',')
        .map(|name| (0..preset.copper.len()).find(|&index| preset.layer(index).name() == name.trim()).ok_or_else(|| format!("{} has no copper layer {name:?}", preset.id)))
        .collect()
}

fn options(args: &[String]) -> Result<Options, String> {
    let (mut board, mut output, mut preset, mut named, mut gap, mut targets) = (None, None, None, None, None, Vec::new());
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--preset" => {
                let id = value()?;
                preset = Some(Preset::find(id).ok_or_else(|| format!("no stackup preset is named {id:?}, see --list"))?);
            }
            "--planes" => named = Some(value()?.clone()),
            "--target" => targets.push(target(value()?)?),
            "--gap" => {
                let text = value()?;
                let millimetres: f64 = text.parse().ok().filter(|gap| (0.01..=5.0).contains(gap)).ok_or_else(|| format!("--gap takes 0.01 to 5 mm, not {text:?}"))?;
                gap = Some((millimetres * 1e6).round() as i32);
            }
            "-o" | "--output" => output = Some(PathBuf::from(value()?)),
            other if other.starts_with('-') || board.is_some() => return Err(format!("unknown argument {other}")),
            other => board = Some(PathBuf::from(other)),
        }
    }
    if preset.is_none() && targets.is_empty() {
        return Err("no preset given".to_string());
    }
    if !targets.is_empty() && board.is_none() {
        return Err("--target needs a board".to_string());
    }
    let planes = match (preset, &named) {
        (Some(preset), Some(names)) => planes(preset, names)?,
        (Some(preset), None) => default_planes(preset.copper.len()),
        (None, _) => Vec::new(),
    };
    if output.is_some() && board.is_none() {
        return Err("-o needs a board".to_string());
    }
    if output.is_some() && !targets.is_empty() {
        return Err("--target writes the tuning profiles into the board's own project file; leave out -o".to_string());
    }
    if let Some(gap) = gap {
        for target in targets.iter_mut().filter(|target| target["type"] == "differential") {
            target["gap"] = json!(gap);
        }
    }
    Ok(Options { board, output, preset, planes, named_planes: named, gap, targets })
}

fn millimetres(iu: i32) -> String {
    format!("{:.4}", f64::from(iu) / 1e6)
}

fn width(found: Option<i32>) -> String {
    found.map_or_else(|| "not reachable".to_string(), |width| format!("{} mm", millimetres(width)))
}

fn listing() -> String {
    PRESETS.iter().map(|preset| format!("{:<15} {}\n", preset.id, preset.name)).collect()
}

fn table(preset: &Preset, planes: &[usize], gap: i32) -> String {
    let mut text = format!("{}\nsource: {}\n", preset.name, preset.source);
    if !preset.note.is_empty() {
        text.push_str(&format!("{}\n", preset.note));
    }
    text.push_str("\nstackup\n");
    for index in 0..preset.copper.len() {
        text.push_str(&format!("  {:<8} copper   {} mm\n", preset.layer(index).name(), millimetres(preset.copper[index])));
        if let Some(dielectric) = preset.between.get(index) {
            let kind = if dielectric.core { "core" } else { "prepreg" };
            text.push_str(&format!("           {kind:<8} {} mm  {}, Dk {}\n", millimetres(dielectric.thickness), dielectric.material, dielectric.epsilon_r));
        }
    }
    text.push_str(&format!("  board {} mm\n", millimetres(preset.thickness())));
    let named: Vec<String> = planes.iter().map(|&index| preset.layer(index).name()).collect();
    let references = if named.is_empty() { "each outer layer over the other".to_string() } else { format!("planes {}", named.join(", ")) };
    text.push_str(&format!("\nwidths ({references}; pair gap {} mm; 1 GHz; without solder mask)\n", millimetres(gap)));
    let mut asymmetric = false;
    let found = widths(preset, planes, gap);
    let unreferenced: Vec<usize> = (0..preset.copper.len()).filter(|index| !planes.contains(index) && found.iter().all(|layer| layer.index != *index)).collect();
    for layer in found {
        let name = preset.layer(layer.index).name();
        let line = match layer.line {
            Line::Microstrip { reference, height } => format!("microstrip over {}, {} mm", preset.layer(reference).name(), millimetres(height)),
            Line::Stripline { above, below, height_above, height_below } => {
                let difference = f64::from((height_above - height_below).abs()) / f64::from(height_above.max(height_below));
                let mark = if difference > ASYMMETRIC { " *" } else { "" };
                asymmetric |= difference > ASYMMETRIC;
                format!("stripline, {} {} mm and {} {} mm{mark}", preset.layer(above).name(), millimetres(height_above), preset.layer(below).name(), millimetres(height_below))
            }
        };
        text.push_str(&format!("  {name:<8} {line}, Dk {:.2}\n", layer.epsilon_r));
        text.push_str(&format!("             50 ohm single        {}\n", width(layer.single)));
        for pair in layer.differential {
            text.push_str(&format!("            {:>3} ohm differential  {}\n", pair.ohm, width(pair.width)));
        }
    }
    for index in unreferenced {
        text.push_str(&format!("  {:<8} no widths: an inner layer needs a plane above and below it\n", preset.layer(index).name()));
    }
    if asymmetric {
        text.push_str("  * off centre: KiCad's tuning calculator takes a pair as centred between its planes, and so do\n    these widths; confirm them with the house before ordering controlled impedance.\n");
    }
    text
}

fn impedance_report(output: &serde_json::Value) -> String {
    let planes: Vec<&str> = output["planes"].as_array().into_iter().flatten().filter_map(|layer| layer.as_str()).collect();
    let mut text = format!("\nimpedance targets (reference planes {}; KiCad's tuning profile calculator, 1 GHz)\n", planes.join(", "));
    let unpoured: Vec<&str> = output["planes_without_zone"].as_array().into_iter().flatten().filter_map(|layer| layer.as_str()).collect();
    if !unpoured.is_empty() {
        let verb = if unpoured.len() == 1 { "holds" } else { "hold" };
        text.push_str(&format!("  {} {verb} no plane zone yet: pour one there (usually GND) or the tracks will not have these impedances\n", unpoured.join(", ")));
    }
    let stranded: Vec<&str> = output["pours_on_signal_layers"].as_array().into_iter().flatten().filter_map(|layer| layer.as_str()).collect();
    if !stranded.is_empty() {
        let words = if stranded.len() == 1 { "holds a pour on a signal layer: the layers next to it are solved against that pour" } else { "hold pours on signal layers: the layers next to them are solved against those pours" };
        text.push_str(&format!("  {} {words}\n", stranded.join(", ")));
    }
    for target in output["targets"].as_array().into_iter().flatten() {
        let kept = match target["kept_own_width_mm"].as_f64() {
            Some(width) => format!(", not bound: the class keeps its own width {width} mm"),
            None => String::new(),
        };
        text.push_str(&format!("  {} -> profile {:?}{kept}\n", target["netclass"].as_str().unwrap_or_default(), target["profile"].as_str().unwrap_or_default()));
        for layer in target["layers"].as_array().into_iter().flatten() {
            let gap = layer["diff_pair_gap"].as_i64().filter(|gap| *gap > 0).map(|gap| format!(", gap {} mm", millimetres(gap as i32))).unwrap_or_default();
            text.push_str(&format!("    {:<8} {} mm{gap}\n", layer["signal_layer"].as_str().unwrap_or_default(), millimetres(layer["width"].as_i64().unwrap_or(0) as i32)));
        }
        for skipped in target["skipped"].as_array().into_iter().flatten() {
            text.push_str(&format!("    {:<8} no width: {}\n", skipped["layer"].as_str().unwrap_or_default(), skipped["reason"].as_str().unwrap_or_default()));
        }
    }
    text
}

pub fn run(args: &[String]) -> Outcome {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        return Outcome { stdout: format!("{USAGE}\n"), ..Outcome::default() };
    }
    if args == ["--list"] {
        return Outcome { stdout: listing(), ..Outcome::default() };
    }
    let options = match options(args) {
        Ok(options) => options,
        Err(message) => return failure(1, format!("{message}\n{USAGE}")),
    };
    let Some(board) = &options.board else {
        let stdout = options.preset.map(|preset| table(preset, &options.planes, options.gap.unwrap_or(DEFAULT_GAP))).unwrap_or_default();
        return Outcome { stdout, ..Outcome::default() };
    };
    let writes = options.preset.is_some() || !options.targets.is_empty();
    let _claim = match writes.then(|| crate::claim::take(board)).transpose() {
        Ok(claim) => claim,
        Err(message) => return failure(1, message),
    };
    let mut engine = match Engine::open(board) {
        Ok(engine) => engine,
        Err(error) => return failure(3, format!("{}: {error}", board.display())),
    };
    let mut calls = Vec::new();
    if let Some(preset) = options.preset {
        calls.push(Call { command: "board_stackup.apply_preset".to_string(), args: json!({ "preset": preset.id }) });
    }
    if !options.targets.is_empty() {
        let mut args = json!({ "targets": options.targets });
        if let Some(preset) = options.preset.filter(|_| !options.planes.is_empty()) {
            args["planes"] = json!(options.planes.iter().map(|&index| preset.layer(index).name()).collect::<Vec<_>>());
        } else if let Some(names) = &options.named_planes {
            args["planes"] = json!(names.split(',').map(str::trim).collect::<Vec<_>>());
        }
        calls.push(Call { command: "board_stackup.impedance_targets".to_string(), args });
    }
    let reports: Vec<serde_json::Value> = match engine.apply_batch(&calls) {
        Ok(applied) => applied.output.into_iter().filter(|output| output.get("targets").is_some()).collect(),
        Err(error) => return failure(1, error.error.to_string()),
    };
    let class_gap = reports.iter().flat_map(|output| output["targets"].as_array().into_iter().flatten()).flat_map(|target| target["layers"].as_array().into_iter().flatten()).find_map(|layer| layer["diff_pair_gap"].as_i64().filter(|gap| *gap > 0));
    let gap = options.gap.or(class_gap.map(|gap| gap as i32)).unwrap_or(DEFAULT_GAP);
    let mut stdout = options.preset.map(|preset| table(preset, &options.planes, gap)).unwrap_or_default();
    for output in &reports {
        stdout.push_str(&impedance_report(output));
    }
    let mut project_line = String::new();
    if !options.targets.is_empty() {
        match engine.save_project() {
            Ok(Some(project)) => project_line = format!("Saved {}\n", project.display()),
            Ok(None) if engine.project.is_some() => project_line = "The project already holds these profiles\n".to_string(),
            Ok(None) => return failure(1, "the board has no project file to hold the tuning profiles".to_string()),
            Err(error) => return failure(1, error.to_string()),
        }
    }
    if options.preset.is_some() {
        match crate::stitch::save(&mut engine, options.output.as_deref()) {
            Ok(written) if written.is_empty() => stdout.push_str("\nThe board already holds this stackup\n"),
            Ok(written) => written.iter().for_each(|path| stdout.push_str(&format!("\nSaved {}\n", path.display()))),
            Err(message) => return failure(1, message),
        }
    }
    stdout.push_str(&project_line);
    Outcome { stdout, ..Outcome::default() }
}

#[cfg(test)]
mod tests {
    #[test]
    fn targets_land_in_the_project_file_of_the_board() {
        let dir = crate::ax::tests::scratch("stackup-targets");
        let board = dir.join("t.kicad_pcb");
        std::fs::write(&board, "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\") (general (thickness 1.6) (legacy_teardrops no)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0)) (net 0 \"\"))\n").unwrap();
        std::fs::write(dir.join("t.kicad_pro"), "{\"net_settings\": {\"classes\": [{\"name\": \"Default\", \"track_width\": 0.2}], \"meta\": {\"version\": 4}}}\n").unwrap();
        let args: Vec<String> = ["--preset", "jlcpcb-4-7628", "--target", "Default=50", board.to_str().unwrap()].iter().map(|arg| arg.to_string()).collect();
        let outcome = super::run(&args);
        assert_eq!(outcome.code, 0, "{}{}", outcome.stdout, outcome.stderr);
        let project: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("t.kicad_pro")).unwrap()).unwrap();
        assert_eq!(project["tuning_profiles"]["tuning_profiles_impedance_geometric"][0]["profile_name"], "50 ohm", "{}", outcome.stdout);
        let classes = project["net_settings"]["classes"].as_array().unwrap();
        assert!(classes.iter().any(|class| class["name"] == "Default" && class["tuning_profile"] == "50 ohm"), "{classes:?}");
        let with_output: Vec<String> = ["--preset", "jlcpcb-4-7628", "--target", "Default=50", "-o", "x.kicad_pcb", board.to_str().unwrap()].iter().map(|arg| arg.to_string()).collect();
        assert_ne!(super::run(&with_output).code, 0, "the profiles belong to the board's own project");
        let before = std::fs::read(&board).unwrap();
        let targets_only: Vec<String> = ["--target", "Default=60", board.to_str().unwrap()].iter().map(|arg| arg.to_string()).collect();
        let outcome = super::run(&targets_only);
        assert_eq!(outcome.code, 0, "{}{}", outcome.stdout, outcome.stderr);
        assert_eq!(std::fs::read(&board).unwrap(), before, "targets alone leave the board file as it was");
        assert!(std::fs::read_to_string(dir.join("t.kicad_pro")).unwrap().contains("60 ohm"), "{}", outcome.stdout);
        let again = super::run(&targets_only);
        assert_eq!(again.code, 0, "{}{}", again.stdout, again.stderr);
        assert!(again.stdout.contains("already holds"), "{}", again.stdout);
        let _ = std::fs::remove_dir_all(&dir);
    }

}
