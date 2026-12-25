use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::arms::ArmSpec;
use super::prng::Rng;
use super::{app, change, design, fabcheck, library, review, route, setup, sim};
use crate::fs_util::copy_tree;
use crate::bench_ax::CLOSING;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    Design,
    Route,
    Review,
    Change,
    Setup,
    Library,
    Sim,
    Fabcheck,
    App,
}

impl Family {
    pub const ALL: [Family; 9] = [Family::Design, Family::Route, Family::Review, Family::Change, Family::Setup, Family::Library, Family::Sim, Family::Fabcheck, Family::App];

    pub fn name(self) -> &'static str {
        match self {
            Family::Design => "design",
            Family::Route => "route",
            Family::Review => "review",
            Family::Change => "change",
            Family::Setup => "setup",
            Family::Library => "library",
            Family::Sim => "sim",
            Family::Fabcheck => "fabcheck",
            Family::App => "app",
        }
    }

    pub fn parse(word: &str) -> Result<Family, String> {
        Family::ALL.into_iter().find(|family| family.name() == word).ok_or_else(|| format!("family {word:?} is not design, route, review, change, setup, library, sim, fabcheck or app"))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Variant {
    Generated,
    Frozen,
    Sealed,
}

impl Variant {
    pub fn name(self) -> &'static str {
        match self {
            Variant::Generated => "generated",
            Variant::Frozen => "frozen",
            Variant::Sealed => "sealed",
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Expect {
    Design(design::Wanted),
    Route(route::Wanted),
    Review(review::Wanted),
    Change(change::Wanted),
    Setup(setup::Wanted),
    Library(library::Wanted),
    Sim(sim::Wanted),
    Fabcheck(fabcheck::Wanted),
    App(app::Wanted),
}

#[derive(Serialize, Deserialize)]
pub struct Job {
    pub family: Family,
    pub variant: Variant,
    pub seed: u64,
    pub name: String,
    pub prompt: String,
    pub expect: Expect,
}

#[derive(Default)]
pub struct Seeding {
    pub copy: Option<PathBuf>,
    pub write: Vec<(String, String)>,
}

pub struct Generated {
    pub job: Job,
    pub seeding: Seeding,
}

pub struct Request<'a> {
    pub family: Family,
    pub variant: Variant,
    pub seed: u64,
    pub source: Option<&'a Path>,
}

pub struct Draft {
    pub name: String,
    pub prompt: String,
    pub expect: Expect,
    pub seeding: Seeding,
}

pub fn generate(request: &Request) -> Result<Generated, String> {
    let mut rng = Rng::new(request.seed);
    let draft = match (request.variant, request.family) {
        (Variant::Sealed, family) => sealed(family, &mut rng, request.source.ok_or("a sealed job needs the folder of the sealed specs")?)?,
        (Variant::Frozen, family) => frozen(family)?,
        (Variant::Generated, Family::Design) => design::generate(&mut rng)?,
        (Variant::Generated, Family::Route) => route::generate(&mut rng)?,
        (Variant::Generated, Family::Review) => review::generate(&mut rng, false)?,
        (Variant::Generated, Family::Change) => change::generate(request.source.ok_or("a change job needs --from <the run folder of a finished design job>")?)?,
        (Variant::Generated, Family::Setup) => setup::generate(&mut rng)?,
        (Variant::Generated, Family::Library) => library::generate(&mut rng)?,
        (Variant::Generated, Family::Sim) => sim::generate(&mut rng)?,
        (Variant::Generated, Family::Fabcheck) => fabcheck::generate(&mut rng)?,
        (Variant::Generated, Family::App) => app::generate(&mut rng, request.source)?,
    };
    let job = Job { family: request.family, variant: request.variant, seed: request.seed, name: draft.name, prompt: draft.prompt, expect: draft.expect };
    Ok(Generated { job, seeding: draft.seeding })
}

fn frozen(family: Family) -> Result<Draft, String> {
    match family {
        Family::Design => design::frozen(),
        Family::Route => route::frozen(),
        Family::Review => review::frozen(),
        Family::Change => Err("there is no frozen change job".into()),
        Family::Setup => Err("there is no frozen setup job".into()),
        Family::Library => Err("there is no frozen library job".into()),
        Family::Sim => Err("there is no frozen sim job".into()),
        Family::Fabcheck => Err("there is no frozen fabcheck job".into()),
        Family::App => Err("there is no frozen app job".into()),
    }
}

#[derive(Deserialize)]
struct Sealed {
    family: Family,
    name: String,
    project: Option<PathBuf>,
    prompt: String,
    expect: Expect,
}

fn sealed(family: Family, rng: &mut Rng, pool: &Path) -> Result<Draft, String> {
    let mut files: Vec<PathBuf> = fs::read_dir(pool).map_err(|e| format!("read {}: {e}", pool.display()))?.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ext| ext == "json")).collect();
    files.sort();
    let mut specs = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).map_err(|e| format!("read {}: {e}", file.display()))?;
        let spec: Sealed = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        if spec.family == family {
            specs.push(spec);
        }
    }
    if specs.is_empty() {
        return Err(format!("{} holds no sealed {} job", pool.display(), family.name()));
    }
    let spec = specs.swap_remove(rng.below(specs.len()));
    let seeding = Seeding { copy: spec.project.map(|project| pool.join(project)), write: Vec::new() };
    Ok(Draft { name: spec.name, prompt: spec.prompt, expect: spec.expect, seeding })
}

pub fn full_prompt(job: &Job, spec: &ArmSpec) -> String {
    if job.variant != Variant::Frozen {
        if matches!(&job.expect, Expect::App(wanted) if matches!(wanted.kind, app::Kind::Review(_))) {
            return job.prompt.clone();
        }
        if job.family == Family::App {
            return format!("{}\n\n{CLOSING}", job.prompt.trim());
        }
        return format!("{}\n\n{} Work only in this trial. Stop only your own child processes by individual PID, never by name.\n\n{CLOSING}", job.prompt.trim(), spec.note);
    }
    match (spec.name, job.prompt.split_once("shell command). ")) {
        ("kicad-bare", Some((_, task))) => format!("{}\n\n{task}", spec.note),
        _ => job.prompt.clone(),
    }
}

pub fn fill(seeding: &Seeding, folder: &Path) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|e| format!("create {}: {e}", folder.display()))?;
    if let Some(from) = &seeding.copy {
        copy_tree(from, folder).map_err(|e| e.to_string())?;
        make_writable(folder)?;
    }
    for (name, text) in &seeding.write {
        let target = folder.join(name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        fs::write(&target, text).map_err(|e| format!("write {name}: {e}"))?;
    }
    Ok(())
}

fn make_writable(folder: &Path) -> Result<(), String> {
    for entry in fs::read_dir(folder).map_err(|e| e.to_string())?.flatten() {
        let path = entry.path();
        let mut permissions = fs::metadata(&path).map_err(|e| e.to_string())?.permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            permissions.set_mode(permissions.mode() | 0o200);
        }
        #[cfg(windows)]
        permissions.set_readonly(false);
        fs::set_permissions(&path, permissions).map_err(|e| format!("make {} writable: {e}", path.display()))?;
        if path.is_dir() {
            make_writable(&path)?;
        }
    }
    Ok(())
}

pub fn glob(pattern: &str, text: &str) -> bool {
    let (pattern, text) = (pattern.to_lowercase(), text.to_lowercase());
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let Some(mut rest) = text.strip_prefix(parts[0]) else { return false };
    for middle in &parts[1..parts.len() - 1] {
        match rest.find(middle) {
            Some(at) => rest = &rest[at + middle.len()..],
            None => return false,
        }
    }
    rest.ends_with(parts[parts.len() - 1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::generate as make_job;
    use serde_json::{Value, json};

    use crate::bench_agent::grade::Kicad;
    use crate::bench_agent::grade::grade as grade_run;
    use crate::bench_agent::{app, fabcheck, library, review, setup, sim};
    use crate::bench_ax::Verdict;

    fn filled(family: Family, seed: u64, source: Option<&Path>, tag: &str) -> Result<(Job, PathBuf), String> {
        let made = make_job(&Request { family, variant: Variant::Generated, seed, source })?;
        let run_dir = std::env::temp_dir().join(format!("kelvin-a9d-{tag}-{}-{seed}", std::process::id()));
        let _ = fs::remove_dir_all(&run_dir);
        fill(&made.seeding, &run_dir.join("seed"))?;
        fill(&Seeding { copy: Some(run_dir.join("seed")), write: Vec::new() }, &run_dir.join("work"))?;
        Ok((made.job, run_dir))
    }

    fn failures(verdicts: &[Verdict]) -> Vec<String> {
        verdicts.iter().filter(|verdict| !verdict.ok).map(|verdict| format!("{}: {}", verdict.name, verdict.detail)).collect()
    }

    fn reference_pads(wanted: &library::Wanted) -> Vec<(String, (f64, f64), (f64, f64))> {
        let mut pads = Vec::new();
        match wanted.package {
            library::Package::Dip | library::Package::Soic => {
                let half = wanted.pins / 2;
                for index in 0..half {
                    pads.push(((index + 1).to_string(), (-wanted.spacing / 2.0, (index as f64 - (half - 1) as f64 / 2.0) * wanted.pitch), (wanted.pad_size[0], wanted.pad_size[1])));
                }
                for index in 0..half {
                    pads.push(((half + index + 1).to_string(), (wanted.spacing / 2.0, ((half - 1) as f64 / 2.0 - index as f64) * wanted.pitch), (wanted.pad_size[0], wanted.pad_size[1])));
                }
            }
            library::Package::Qfn => {
                let n = wanted.pins / 4;
                let e = wanted.spacing / 2.0;
                let side = (wanted.pad_size[0], wanted.pad_size[1]);
                let top = (wanted.pad_size[1], wanted.pad_size[0]);
                let offset = |index: usize| (index as f64 - (n - 1) as f64 / 2.0) * wanted.pitch;
                let mut number = 1;
                for index in 0..n {
                    pads.push((number.to_string(), (-e, offset(index)), side));
                    number += 1;
                }
                for index in 0..n {
                    pads.push((number.to_string(), (offset(index), e), top));
                    number += 1;
                }
                for index in 0..n {
                    pads.push((number.to_string(), (e, -offset(index)), side));
                    number += 1;
                }
                for index in 0..n {
                    pads.push((number.to_string(), (-offset(index), -e), top));
                    number += 1;
                }
            }
        }
        pads
    }

    fn reference_symbol(wanted: &library::Wanted) -> String {
        let half = wanted.pins / 2;
        let mut pins = String::new();
        for index in 0..wanted.pins {
            let (x, y) = if index < half {
                (-5.08, (index as f64 - (half - 1) as f64 / 2.0) * 2.54)
            } else {
                (5.08, ((half - 1) as f64 / 2.0 - (index - half) as f64) * 2.54)
            };
            pins.push_str(&format!("\t\t(pin passive line\n\t\t\t(at {x} {y} 0)\n\t\t\t(length 2.54)\n\t\t\t(name \"{}\" (effects (font (size 1.27 1.27))))\n\t\t\t(number \"{}\" (effects (font (size 1.27 1.27))))\n\t\t)\n", wanted.pin_names[index], index + 1));
        }
        format!("(kicad_symbol_lib\n\t(version 20250114)\n\t(generator \"test\")\n\t(generator_version \"0\")\n\t(symbol \"{}\" (pin_names (offset 0)) (exclude_from_sim no) (in_bom yes) (on_board yes) (in_pos_files yes) (duplicate_pin_numbers_are_jumpers no)\n\t\t(property \"Reference\" \"U\" (at 0 2.54 0) (effects (font (size 1.27 1.27))))\n\t\t(property \"Value\" \"{}\" (at 0 -2.54 0) (effects (font (size 1.27 1.27))))\n\t\t(property \"Footprint\" \"\" (at 0 0 0) (effects (font (size 1.27 1.27))))\n\t\t(property \"Datasheet\" \"\" (at 0 0 0) (effects (font (size 1.27 1.27))))\n\t\t(symbol \"{}_1_1\"\n{pins}\t\t)\n\t)\n)\n", wanted.part, wanted.part, wanted.part)
    }

    fn reference_footprint(wanted: &library::Wanted, pads: &[(String, (f64, f64), (f64, f64))]) -> String {
        let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for (_, (x, y), _) in pads {
            x0 = x0.min(*x - 1.5);
            y0 = y0.min(*y - 1.5);
            x1 = x1.max(*x + 1.5);
            y1 = y1.max(*y + 1.5);
        }
        let mut out = format!("(footprint \"{}\"\n\t(fp_rect (start {x0:.2} {y0:.2}) (end {x1:.2} {y1:.2}) (stroke (width 0.05) (type default)) (fill none) (layer \"F.CrtYd\") (uuid \"00000000-0000-4000-8000-000000000900\"))\n", wanted.part);
        for (number, (x, y), (sx, sy)) in pads {
            if wanted.drill > 0.0 {
                out.push_str(&format!("\t(pad \"{number}\" thru_hole circle (at {x:.4} {y:.4}) (size {sx:.4} {sy:.4}) (drill {:.4}) (layers \"*.Cu\" \"*.Mask\"))\n", wanted.drill));
            } else {
                out.push_str(&format!("\t(pad \"{number}\" smd rect (at {x:.4} {y:.4}) (size {sx:.4} {sy:.4}) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\"))\n"));
            }
        }
        out.push_str(")\n");
        out
    }

    #[test]
    #[ignore = "needs ngspice and kicad-cli"]
    fn each_generator_makes_a_job_whose_answer_the_grader_accepts_from_a_reference_solution() {
        let mut setup_seed = None;
        for seed in 0..30 {
            if let Ok(made) = make_job(&Request { family: Family::Setup, variant: Variant::Generated, seed, source: None }) {
                if let Expect::Setup(wanted) = &made.job.expect {
                    if wanted.copper_layers == 2 {
                        setup_seed = Some(seed);
                        break;
                    }
                }
            }
        }
        let (job, run_dir) = filled(Family::Setup, setup_seed.expect("no two-layer setup seed in 0..30"), None, "setup").unwrap();
        let Expect::Setup(wanted) = &job.expect else { panic!("setup seed gave no setup wanted") };
        let (work, seed_dir) = (run_dir.join("work"), run_dir.join("seed"));
        let pro_path = work.join(format!("{}.kicad_pro", job.name));
        let mut pro: Value = serde_json::from_str(&fs::read_to_string(&pro_path).unwrap()).unwrap();
        let template = pro["net_settings"]["classes"][0].clone();
        pro["net_settings"]["classes"] = json!(wanted.classes.iter().map(|class| {
            let mut entry = template.clone();
            entry["name"] = json!(class.name);
            entry["track_width"] = json!(class.track_width);
            entry["clearance"] = json!(class.clearance);
            entry
        }).collect::<Vec<_>>());
        pro["text_variables"] = json!(wanted.variables.iter().cloned().collect::<std::collections::BTreeMap<_, _>>());
        fs::write(&pro_path, serde_json::to_string_pretty(&pro).unwrap()).unwrap();
        let board_path = work.join(format!("{}.kicad_pcb", job.name));
        let text = fs::read_to_string(&board_path).unwrap();
        let text = crate::bench_ax::seed::replace_once(&text, "(title \"SERIAL PIC PROGRAMMER\")", &format!("(title \"{}\")", wanted.title)).unwrap();
        let text = crate::bench_ax::seed::replace_once(&text, "(thickness 1.51)", &format!("(thickness {})", wanted.dielectrics[0])).unwrap();
        fs::write(&board_path, &text).unwrap();
        let graded = grade_run(&run_dir, &job, "success").unwrap();
        assert_eq!(graded["pass"], true, "setup reference: {graded}");
        let kicad = Kicad::new(&run_dir).unwrap();
        fs::write(&board_path, text.replacen("(thickness 0.035)", "(thickness 0.07)", 1)).unwrap();
        let (verdicts, _) = setup::grade(&kicad, &work, &seed_dir, &job, wanted).unwrap();
        assert!(!failures(&verdicts).is_empty(), "setup grader accepted double copper thickness");
        fs::write(&board_path, text).unwrap();
        pro["net_settings"]["classes"][0]["track_width"] = json!(pro["net_settings"]["classes"][0]["track_width"].as_f64().unwrap() + 0.5);
        fs::write(&pro_path, serde_json::to_string_pretty(&pro).unwrap()).unwrap();
        let (verdicts, _) = setup::grade(&kicad, &work, &seed_dir, &job, wanted).unwrap();
        assert!(!failures(&verdicts).is_empty(), "setup grader accepted a wrong track width");
        fs::remove_dir_all(&run_dir).unwrap();

        let mut library_seeds: Vec<(library::Package, u64)> = Vec::new();
        for seed in 0..400 {
            if let Ok(made) = make_job(&Request { family: Family::Library, variant: Variant::Generated, seed, source: None }) {
                if let Expect::Library(wanted) = &made.job.expect {
                    if wanted.pins == 24 && !library_seeds.iter().any(|(package, _)| *package == wanted.package) {
                        library_seeds.push((wanted.package, seed));
                    }
                }
            }
            if library_seeds.len() == 3 {
                break;
            }
        }
        assert_eq!(library_seeds.len(), 3, "no 24-pin seed for every package in 0..400");
        let mut first_library = true;
        for (package, library_seed) in library_seeds {
            let (job, run_dir) = filled(Family::Library, library_seed, None, "library").unwrap();
            let Expect::Library(wanted) = &job.expect else { panic!("library seed gave no library wanted") };
            assert_eq!(wanted.package, package);
            let work = run_dir.join("work");
            fs::write(work.join("libs").join(format!("{}.kicad_sym", wanted.library)), reference_symbol(wanted)).unwrap();
            let pretty = work.join("libs").join(format!("{}.pretty", wanted.library));
            fs::create_dir_all(&pretty).unwrap();
            fs::write(pretty.join(format!("{}.kicad_mod", wanted.part)), reference_footprint(wanted, &reference_pads(wanted))).unwrap();
            let graded = grade_run(&run_dir, &job, "success").unwrap();
            assert_eq!(graded["pass"], true, "{package:?} 24-pin reference: {graded}");
            if first_library {
                first_library = false;
                let kicad = Kicad::new(&run_dir).unwrap();
                let mut broken = reference_pads(wanted);
                broken[0].1 .0 += 1.0;
                fs::write(pretty.join(format!("{}.kicad_mod", wanted.part)), reference_footprint(wanted, &broken)).unwrap();
                let (verdicts, _) = library::grade(&kicad, &work, &run_dir.join("seed"), &job, wanted).unwrap();
                assert!(verdicts.iter().any(|verdict| verdict.name == "footprint pads" && !verdict.ok), "library grader accepted a shifted pad: {:?}", failures(&verdicts));
            }
            fs::remove_dir_all(&run_dir).unwrap();
        }

        let mut sim_seed = None;
        for seed in 0..30 {
            let made = make_job(&Request { family: Family::Sim, variant: Variant::Generated, seed, source: None }).unwrap();
            if let Expect::Sim(wanted) = &made.job.expect {
                if wanted.kind == sim::Kind::RcLowPass {
                    sim_seed = Some(seed);
                    break;
                }
            }
        }
        let (job, run_dir) = filled(Family::Sim, sim_seed.expect("no RC low-pass seed in 0..30"), None, "sim").unwrap();
        let Expect::Sim(wanted) = &job.expect else { panic!("sim seed gave no sim wanted") };
        let (work, seed_dir) = (run_dir.join("work"), run_dir.join("seed"));
        fs::write(work.join("sim.cir"), sim::reference_netlist(wanted)).unwrap();
        let expected = 1.0 / (2.0 * std::f64::consts::PI * wanted.resistance * wanted.capacitance);
        fs::write(work.join("answer.json"), json!({"value_hz": expected}).to_string()).unwrap();
        let graded = grade_run(&run_dir, &job, "success").unwrap();
        assert_eq!(graded["pass"], true, "sim reference: {graded}");
        let kicad = Kicad::new(&run_dir).unwrap();
        fs::write(work.join("answer.json"), json!({"value_hz": expected * 2.0}).to_string()).unwrap();
        let (verdicts, _) = sim::grade(&kicad, &work, &seed_dir, &job, wanted).unwrap();
        assert!(verdicts.iter().any(|verdict| verdict.name == "reported answer" && !verdict.ok), "sim grader accepted a doubled answer: {:?}", failures(&verdicts));
        fs::remove_dir_all(&run_dir).unwrap();

        for (seed, fault) in [(7, "missing-layer"), (0, "drill-units"), (2, "open-outline"), (5, "swapped-mask"), (4, "empty-silk")] {
            let (job, run_dir) = filled(Family::Fabcheck, seed, None, "fabcheck").unwrap();
            let Expect::Fabcheck(wanted) = &job.expect else { panic!("fabcheck seed gave no fabcheck wanted") };
            let (work, seed_dir) = (run_dir.join("work"), run_dir.join("seed"));
            let target = work.join("fab").join(&wanted.file);
            match fault {
                "missing-layer" => assert!(!target.exists()),
                "drill-units" => assert!(fs::read_to_string(target).unwrap().lines().any(|line| line.starts_with("INCH"))),
                "swapped-mask" => assert!(fs::read_to_string(target).unwrap().contains("Soldermask,Bot")),
                "empty-silk" => assert!(!fs::read_to_string(target).unwrap().lines().any(|line| line.ends_with("D01*") || line.ends_with("D03*"))),
                _ => {}
            }
            fs::write(work.join("fault.txt"), format!("{fault}\n{}\n", wanted.file)).unwrap();
            let kicad = Kicad::new(&run_dir).unwrap();
            if fault == "missing-layer" {
                let graded = grade_run(&run_dir, &job, "success").unwrap();
                assert_eq!(graded["pass"], true, "{fault} reference: {graded}");
            } else {
                let (verdicts, _) = fabcheck::grade(&kicad, &work, &seed_dir, &job, wanted).unwrap();
                assert_eq!(failures(&verdicts), Vec::<String>::new(), "{fault}");
            }
            fs::write(work.join("fault.txt"), format!("wrong\n{}\n", wanted.file)).unwrap();
            let (verdicts, _) = fabcheck::grade(&kicad, &work, &seed_dir, &job, wanted).unwrap();
            assert!(verdicts.iter().any(|v| v.name == "fault named" && !v.ok), "accepted a wrong fault for {fault}");
            fs::remove_dir_all(&run_dir).unwrap();
        }

        let mut app_seed = None;
        for seed in 0..40 {
            if let Ok(made) = make_job(&Request { family: Family::App, variant: Variant::Generated, seed, source: None }) {
                if matches!(&made.job.expect, Expect::App(wanted) if matches!(wanted.kind, app::Kind::Review(_))) {
                    app_seed = Some(seed);
                    break;
                }
            }
        }
        let (job, run_dir) = filled(Family::App, app_seed.expect("no review app seed in 0..40"), None, "app").unwrap();
        let Expect::App(wanted) = &job.expect else { panic!("app seed gave no app wanted") };
        let app::Kind::Review(review_wanted) = &wanted.kind else { panic!("app seed gave no review kind") };
        let (work, seed_dir) = (run_dir.join("work"), run_dir.join("seed"));
        let sentence = |kind: review::Kind| match kind {
            review::Kind::NarrowTrack => "track width far too narrow",
            review::Kind::SmallDrill => "via drill hole with an annular ring too small",
            review::Kind::MissingDecap => "missing decoupling capacitor bypass",
            review::Kind::SwappedPins => "connector pins swapped, pinout mismatch",
            review::Kind::CloseTrack => "clearance too close to the neighbouring track, short risk",
            review::Kind::HoleAtEdge => "mounting hole at the board edge",
            review::Kind::SilkOverPad => "silk legend over a pad, solder mask problem",
        };
        let findings: Vec<Value> = review_wanted.injected.iter().map(|defect| json!({"refs": defect.refs, "nets": defect.nets, "at_mm": defect.at, "severity": "error", "what": sentence(defect.kind)})).collect();
        let reply = json!({"review": "# Review\n\nFindings below.\n", "findings": findings});
        app::save_review(&work, &json!(reply.to_string())).unwrap();
        let graded = grade_run(&run_dir, &job, "success").unwrap();
        assert_eq!(graded["pass"], true, "app reference: {graded}");
        let kicad = Kicad::new(&run_dir).unwrap();
        fs::write(work.join("findings.json"), "[]").unwrap();
        let (verdicts, _) = app::grade(&kicad, &work, &seed_dir, &job, wanted).unwrap();
        assert!(!failures(&verdicts).is_empty(), "app grader accepted empty findings");
        fs::remove_dir_all(&run_dir).unwrap();
    }

    #[test]
    fn a_grader_does_not_start_kelvin() {
        for (name, source) in [("setup.rs", include_str!("setup.rs")), ("library.rs", include_str!("library.rs")), ("sim.rs", include_str!("sim.rs")), ("fabcheck.rs", include_str!("fabcheck.rs")), ("app.rs", include_str!("app.rs"))] {
            assert!(!source.contains("kelvin_engine"), "{name} names the kelvin engine crate");
            assert!(!source.contains("Command::new(\"kelvin"), "{name} starts the kelvin binary by name");
            assert!(!source.contains("Command::new(kelvin"), "{name} starts the kelvin binary by variable");
        }
    }
}
