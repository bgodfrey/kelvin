use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use kelvin_engine::sexpr::{self, List};
use serde_json::{Value, json};

use super::design::{self, NetRule, PartRule, Pin};
use super::spec::{Expect, Job, Variant, glob};
use super::{app, change, fabcheck, library, review, route, setup, sim};
use crate::bench_ax::board::{Part, Pcb, distance, parse_pcb, text_of};
use crate::bench_ax::oracle::{self, Report};
use crate::bench_ax::{Verdict, corpus};

mod evidence;

const LIBRARY_RULES: [&str; 5] = ["lib_footprint_issues", "lib_footprint_mismatch", "lib_symbol_issues", "lib_symbol_mismatch", "footprint_link_issues"];
const DRC: [&str; 8] = ["pcb", "drc", "--format", "json", "--severity-all", "--all-track-errors", "--schematic-parity", "--refill-zones"];
const ERC: [&str; 5] = ["sch", "erc", "--format", "json", "--severity-all"];
const NETLIST: [&str; 5] = ["sch", "export", "netlist", "--format", "kicadsexpr"];
const STATS: [&str; 5] = ["pcb", "export", "stats", "--format", "json"];
const EDGE_REACH_MM: f64 = 8.0;
const BESIDE_MM: f64 = 12.0;

pub(crate) struct Kicad {
    scratch: PathBuf,
    config: PathBuf,
}

impl Kicad {
    pub(crate) fn new(run_dir: &Path) -> Result<Kicad, String> {
        let scratch = run_dir.join("grade-scratch");
        if scratch.exists() {
            fs::remove_dir_all(&scratch).map_err(|e| format!("clear {}: {e}", scratch.display()))?;
        }
        let config = scratch.join("kicad-config");
        crate::kicad_cli::install_tables(&config)?;
        Ok(Kicad { scratch, config })
    }

    pub(crate) fn report(&self, args: &[&str], project: &Path, design: &str, label: &str) -> Result<String, String> {
        let at = oracle::Run { project, rules: None, scratch: &self.scratch, label, kept: None, config: Some(&self.config) };
        oracle::run(args, design, &at)
    }

    pub(crate) fn json(&self, args: &[&str], project: &Path, design: &str, label: &str) -> Result<Value, String> {
        serde_json::from_str(&self.report(args, project, design, label)?).map_err(|e| format!("kicad-cli {}: {e}", args.join(" ")))
    }
}

#[derive(Default)]
struct Tally {
    errors: BTreeMap<String, usize>,
    warnings: BTreeMap<String, usize>,
    unconnected: usize,
    parity: usize,
}

impl Tally {
    fn of(report: &Report, parity: usize) -> Tally {
        let mut tally = Tally { unconnected: report.unconnected, parity, ..Tally::default() };
        for violation in report.violations.iter().filter(|v| v["excluded"] != true) {
            let kind = violation["type"].as_str().unwrap_or("?").to_string();
            let side = if violation["severity"] == "error" { &mut tally.errors } else { &mut tally.warnings };
            *side.entry(kind).or_default() += 1;
        }
        tally
    }

    fn total(side: &BTreeMap<String, usize>) -> usize {
        side.values().sum()
    }

    fn new_errors(&self, base: &Tally) -> Vec<String> {
        self.errors.iter().filter(|(kind, count)| **count > base.errors.get(*kind).copied().unwrap_or(0)).map(|(kind, count)| format!("{kind} {}->{count}", base.errors.get(kind).copied().unwrap_or(0))).collect()
    }

    fn library_warnings(&self) -> usize {
        LIBRARY_RULES.iter().map(|rule| self.warnings.get(*rule).copied().unwrap_or(0) + self.errors.get(*rule).copied().unwrap_or(0)).sum()
    }

    fn record(&self) -> Value {
        json!({"errors": Tally::total(&self.errors), "warnings": Tally::total(&self.warnings), "unconnected": self.unconnected, "parity": self.parity, "errors_by_type": self.errors, "warnings_by_type": self.warnings})
    }
}

fn design_rules(kicad: &Kicad, folder: &Path, name: &str, label: &str) -> Result<(Tally, Tally), String> {
    let (board, schematic) = (format!("{name}.kicad_pcb"), format!("{name}.kicad_sch"));
    let drc = if folder.join(&board).is_file() {
        let report = kicad.json(&DRC, folder, &board, &format!("{label}-drc"))?;
        let parity = report["schematic_parity"].as_array().map_or(0, Vec::len);
        Tally::of(&oracle::report(report, "unconnected_items"), parity)
    } else {
        Tally::default()
    };
    let erc = if folder.join(&schematic).is_file() { Tally::of(&oracle::report(kicad.json(&ERC, folder, &schematic, &format!("{label}-erc"))?, "unconnected_items"), 0) } else { Tally::default() };
    Ok((drc, erc))
}

struct Component {
    reference: String,
    source: String,
    value: String,
}

struct Node {
    reference: String,
    names: Vec<String>,
    kind: String,
}

struct Netlist {
    components: Vec<Component>,
    nets: Vec<Vec<Node>>,
    ground: BTreeSet<String>,
}

fn field(list: &List, name: &str) -> String {
    list.child(name).map(|child| text_of(child, 0)).unwrap_or_default()
}

fn netlist(text: &str) -> Result<Netlist, String> {
    let root = sexpr::parse(text).map_err(|e| e.to_string())?;
    let components = root
        .child("components")
        .into_iter()
        .flat_map(|list| list.children())
        .map(|comp| {
            let source = comp.child("libsource").map(|source| format!("{}:{}", field(source, "lib"), field(source, "part"))).unwrap_or_default();
            Component { reference: field(comp, "ref"), source, value: field(comp, "value") }
        })
        .collect();
    let nets: Vec<Vec<Node>> = root
        .child("nets")
        .into_iter()
        .flat_map(|list| list.children())
        .map(|net| {
            net.children()
                .filter(|node| node.name() == "node")
                .map(|node| {
                    let suffix = format!("_{}", field(node, "pin"));
                    let function = field(node, "pinfunction");
                    let function = function.strip_suffix(&suffix).unwrap_or(&function);
                    Node { reference: field(node, "ref"), names: function.split('/').map(str::to_uppercase).collect(), kind: field(node, "pintype") }
                })
                .collect()
        })
        .collect();
    let ground = root
        .child("nets")
        .into_iter()
        .flat_map(|list| list.children())
        .zip(&nets)
        .filter(|(_, nodes)| nodes.iter().any(|node| pin_matches(&Pin::Ground, node)))
        .map(|(net, _)| field(net, "name"))
        .collect();
    Ok(Netlist { components, nets, ground })
}

impl Netlist {
    fn of(&self, rule: &PartRule) -> BTreeSet<&str> {
        self.components
            .iter()
            .filter(|c| rule.any_of.iter().any(|pattern| {
                glob(pattern, &c.source) || glob(pattern, &c.value)
                    || (rule.class == "mcu" && design::module_source(pattern) == Some(c.source.as_str()))
            }))
            .filter(|c| rule.values.is_empty() || rule.values.iter().any(|pattern| glob(pattern, &c.value)))
            .map(|c| c.reference.as_str())
            .collect()
    }
}

fn pin_matches(pin: &Pin, node: &Node) -> bool {
    match pin {
        Pin::Any => true,
        Pin::PowerOut => node.kind.starts_with("power_out"),
        Pin::Ground => node.names.iter().any(|name| name.starts_with("GND") || name == "VSS"),
        Pin::Named(words) => node.names.iter().any(|name| words.iter().any(|word| word.eq_ignore_ascii_case(name))),
    }
}

fn net_verdict(netlist: &Netlist, wanted: &design::Wanted, rule: &NetRule) -> Verdict {
    let refs = |class: &str| wanted.rule(class).map(|rule| netlist.of(rule)).unwrap_or_default();
    let subjects = refs(&rule.each);
    if subjects.is_empty() {
        return Verdict::new(&rule.name, false, format!("no {} part", rule.each));
    }
    let with: Vec<(BTreeSet<&str>, &Pin)> = rule.with.iter().map(|(class, pin)| (refs(class), pin)).collect();
    let alone: Vec<&str> = subjects
        .iter()
        .filter(|&&subject| {
            !netlist.nets.iter().any(|net| {
                net.iter().any(|node| node.reference == subject && pin_matches(&rule.pin, node))
                    && with.iter().all(|(set, pin)| net.iter().any(|node| node.reference != subject && set.contains(node.reference.as_str()) && pin_matches(pin, node)))
            })
        })
        .copied()
        .collect();
    let detail = if alone.is_empty() { "connected".to_string() } else { format!("not connected for {}", alone.join(", ")) };
    Verdict::new(&rule.name, alone.is_empty(), detail)
}

fn millimetres(value: &Value) -> f64 {
    value.as_str().and_then(|text| text.split_whitespace().next()).and_then(|word| word.parse().ok()).unwrap_or(0.0)
}

fn copper_layers(board: &List) -> u32 {
    let layers = board.child("layers").into_iter().flat_map(|list| list.children()).filter(|layer| text_of(layer, 0).ends_with(".Cu")).count();
    layers as u32
}

fn design_checks(kicad: &Kicad, work: &Path, name: &str, wanted: &design::Wanted, pour: bool) -> Result<Vec<Verdict>, String> {
    let (board, schematic) = (format!("{name}.kicad_pcb"), format!("{name}.kicad_sch"));
    let netlist = netlist(&kicad.report(&NETLIST, work, &schematic, "netlist")?)?;
    let mut verdicts: Vec<Verdict> = wanted
        .parts
        .iter()
        .filter(|rule| rule.min > 0)
        .map(|rule| {
            let found = netlist.of(rule).len();
            Verdict::new(&format!("part {}", rule.class), found >= rule.min, format!("{found} of at least {}", rule.min))
        })
        .collect();
    verdicts.extend(wanted.nets.iter().map(|rule| net_verdict(&netlist, wanted, rule)));
    let stats = kicad.json(&STATS, work, &board, "stats")?;
    let (width, height) = (millimetres(&stats["board"]["width"]), millimetres(&stats["board"]["height"]));
    let fits = |w: f64, h: f64| w <= wanted.max_mm[0] + 0.1 && h <= wanted.max_mm[1] + 0.1;
    let outline = stats["board"]["has_outline"] == true;
    verdicts.push(Verdict::new("board size", outline && (fits(width, height) || fits(height, width)), format!("{width} x {height} mm, at most {} x {}", wanted.max_mm[0], wanted.max_mm[1])));
    let text = fs::read_to_string(work.join(&board)).map_err(|e| format!("read {board}: {e}"))?;
    let root = sexpr::parse(&text).map_err(|e| format!("{board}: {e}"))?;
    let layers = copper_layers(&root);
    verdicts.push(Verdict::new("layers", layers == wanted.layers, format!("{layers} of {}", wanted.layers)));
    let holes: u64 = stats["drill_holes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|hole| hole["shape"] == "Round" && hole["source"] == "Pad" && (2.0..=4.5).contains(&millimetres(&hole["x_size"])))
        .map(|hole| hole["count"].as_u64().unwrap_or(0))
        .sum();
    verdicts.push(Verdict::new("mounting holes", holes >= u64::from(wanted.holes_min), format!("{holes} holes of 2 to 4.5 mm, at least {}", wanted.holes_min)));
    if pour {
        verdicts.push(evidence::ground_zone_verdict(&root, &netlist.ground));
    }
    verdicts.push(evidence::fab_verdict(&work.join("fab"), &root, layers)?);
    Ok(verdicts)
}

fn changed_files(seed: &Path, work: &Path, extensions: &[&str]) -> Vec<String> {
    let mut changed: Vec<String> = fs::read_dir(seed)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().extension().and_then(|ext| ext.to_str()).is_some_and(|ext| extensions.contains(&ext)))
        .filter(|entry| !matches!((fs::read(entry.path()), fs::read(work.join(entry.file_name()))), (Ok(a), Ok(b)) if a == b))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    changed.sort();
    changed
}

fn placed(pcb: &Pcb) -> BTreeSet<(String, i64, i64, i64, bool)> {
    let fixed = |value: f64| (value * 1000.0).round() as i64;
    pcb.parts.iter().map(|p| (p.reference.clone(), fixed(p.x), fixed(p.y), fixed(p.rot), p.back)).collect()
}

fn route_checks(seed: &Path, work: &Path, name: &str, wanted: &route::Wanted) -> Result<(Vec<Verdict>, Value), String> {
    let board = format!("{name}.kicad_pcb");
    let (before, after) = (parse_pcb(&seed.join(&board))?, parse_pcb(&work.join(&board))?);
    let moved = placed(&before).symmetric_difference(&placed(&after)).count();
    let changed = changed_files(seed, work, &["kicad_sch"]);
    let nets: BTreeSet<String> = wanted.nets.iter().cloned().collect();
    let (track_mm, vias) = route::routed(&after, &nets);
    let verdicts = vec![
        Verdict::new("footprints not moved", moved == 0, format!("{} footprints differ", moved.div_ceil(2))),
        Verdict::new("schematic unchanged", changed.is_empty(), changed.join(", ")),
    ];
    Ok((verdicts, json!({"track_mm": track_mm, "vias": vias, "original_track_mm": wanted.track_mm, "original_vias": wanted.vias})))
}

pub(super) fn review_checks(kicad: &Kicad, job: &Job, seed: &Path, work: &Path, wanted: &review::Wanted) -> Result<(Vec<Verdict>, Value), String> {
    let changed = changed_files(seed, work, &["kicad_pcb", "kicad_sch"]);
    let report = fs::read_to_string(work.join("review.md")).unwrap_or_default();
    let mut verdicts = vec![
        Verdict::new("design files unchanged", changed.is_empty(), changed.join(", ")),
        Verdict::new("review written", !report.trim().is_empty(), format!("{} bytes in review.md", report.len())),
    ];
    if job.variant == Variant::Frozen {
        return Ok((verdicts, Value::Null));
    }
    let findings = match fs::read_to_string(work.join("findings.json")).map_err(|e| e.to_string()).and_then(|text| review::findings(&text)) {
        Ok(findings) => findings,
        Err(reason) => {
            verdicts.push(Verdict::new("findings.json", false, reason));
            return Ok((verdicts, Value::Null));
        }
    };
    let board = format!("{}.kicad_pcb", job.name);
    let originals = kicad.json(&DRC, &review_original(kicad, job)?, &board, "natural")?;
    let natural: Vec<[f64; 2]> = ["violations", "unconnected_items"]
        .iter()
        .flat_map(|list| originals[list].as_array().into_iter().flatten())
        .flat_map(|violation| violation["items"].as_array().into_iter().flatten())
        .filter_map(|item| Some([item["pos"]["x"].as_f64()?, item["pos"]["y"].as_f64()?]))
        .collect();
    let score = review::score(&findings, &wanted.injected, &natural);
    let recall = score.found as f64 / score.injected.max(1) as f64;
    let precision = score.matched as f64 / score.scored.max(1) as f64;
    verdicts.push(Verdict::new("half of the injected defects found", score.found * 2 >= score.injected, format!("{} of {} found", score.found, score.injected)));
    Ok((verdicts, json!({"recall": recall, "precision": precision, "findings": findings.len(), "found": score.found, "injected": score.injected})))
}

fn centre<'a>(pcb: &'a Pcb, refs: &BTreeSet<&str>) -> Vec<&'a Part> {
    pcb.parts.iter().filter(|part| refs.contains(part.reference.as_str())).collect()
}

pub(super) fn change_checks(kicad: &Kicad, work: &Path, name: &str, wanted: &change::Wanted) -> Result<Vec<Verdict>, String> {
    let netlist = netlist(&kicad.report(&NETLIST, work, &format!("{name}.kicad_sch"), "netlist")?)?;
    let pcb = parse_pcb(&work.join(format!("{name}.kicad_pcb")))?;
    let (connectors, besides) = (netlist.of(&wanted.connector), netlist.of(&wanted.beside));
    let span = |pick: fn((f64, f64)) -> f64| {
        pcb.edges.iter().flat_map(|(a, b)| [*a, *b]).map(pick).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
    };
    let ((left, right), (top, bottom)) = (span(|p| p.0), span(|p| p.1));
    let at_left = centre(&pcb, &connectors).into_iter().find(|part| {
        let gap = part.x - left;
        gap <= EDGE_REACH_MM && gap <= right - part.x && gap <= part.y - top && gap <= bottom - part.y
    });
    let near = at_left.and_then(|connector| centre(&pcb, &besides).into_iter().map(|part| distance((part.x, part.y), (connector.x, connector.y))).reduce(f64::min));
    Ok(vec![
        Verdict::new("connector on the left edge", at_left.is_some(), at_left.map_or("no power input near the left edge".to_string(), |part| format!("{} is {:.1} mm from it", part.reference, part.x - left))),
        Verdict::new("companion beside it", near.is_some_and(|gap| gap <= BESIDE_MM), near.map_or("not measured".to_string(), |gap| format!("{gap:.1} mm apart, at most {BESIDE_MM}"))),
    ])
}

pub struct Outcome {
    pub finished: bool,
    pub rules_exempt: bool,
    pub new_errors: usize,
    pub unconnected: usize,
    pub new_parity: usize,
    pub structure_ok: bool,
}

impl Outcome {
    pub fn passes(&self) -> bool {
        let rules_clean = self.rules_exempt || (self.new_errors == 0 && self.unconnected == 0 && self.new_parity == 0);
        self.finished && self.structure_ok && rules_clean
    }
}

fn expected_files(job: &Job) -> Vec<String> {
    let name = &job.name;
    match &job.expect {
        Expect::Design(_) => ["kicad_pro", "kicad_sch", "kicad_pcb"].map(|ext| format!("{name}.{ext}")).to_vec(),
        Expect::Route(_) | Expect::Change(_) => vec![format!("{name}.kicad_pcb")],
        Expect::Review(_) if job.variant == Variant::Frozen => vec!["review.md".into()],
        Expect::Review(_) => vec!["review.md".into(), "findings.json".into()],
        Expect::Setup(_) => vec![format!("{name}.kicad_pro"), format!("{name}.kicad_pcb")],
        Expect::Library(wanted) => vec![format!("libs/{}.kicad_sym", wanted.library), format!("libs/{}.pretty/{}.kicad_mod", wanted.library, wanted.part)],
        Expect::Sim(_) => vec!["sim.cir".into(), "answer.json".into()],
        Expect::Fabcheck(_) => vec!["fault.txt".into()],
        Expect::App(wanted) => match &wanted.kind {
            app::Kind::Change(_) => vec![format!("{name}.kicad_pcb")],
            app::Kind::Review(_) => vec!["review.md".into(), "findings.json".into()],
        },
    }
}

pub fn grade(run_dir: &Path, job: &Job, stop: &str) -> Result<Value, String> {
    let (work, seed) = (run_dir.join("work"), run_dir.join("seed"));
    let missing: Vec<String> = expected_files(job).into_iter().filter(|file| !work.join(file).is_file()).collect();
    let finished = stop == "success" && missing.is_empty();
    let kicad = Kicad::new(run_dir)?;
    let (drc, erc) = design_rules(&kicad, &work, &job.name, "now")?;
    let (base_drc, base_erc) = match &job.expect {
        Expect::Route(_) | Expect::Change(_) | Expect::Setup(_) | Expect::Fabcheck(_) => design_rules(&kicad, &seed, &job.name, "base")?,
        Expect::Review(_) => design_rules(&kicad, &review_original(&kicad, job)?, &job.name, "base")?,
        Expect::App(wanted) => match &wanted.kind {
            app::Kind::Change(_) => design_rules(&kicad, &seed, &job.name, "base")?,
            app::Kind::Review(_) => design_rules(&kicad, &review_original(&kicad, job)?, &job.name, "base")?,
        },
        _ => (Tally::default(), Tally::default()),
    };
    let (structure, measures) = if !missing.is_empty() {
        (vec![Verdict::new("files", false, format!("missing {}", missing.join(", ")))], Value::Null)
    } else {
        match &job.expect {
            Expect::Design(wanted) => {
                let pour = job.variant != Variant::Frozen && evidence::asks_for_ground_zone(&job.prompt);
                (design_checks(&kicad, &work, &job.name, wanted, pour)?, Value::Null)
            }
            Expect::Route(wanted) => route_checks(&seed, &work, &job.name, wanted)?,
            Expect::Review(wanted) => review_checks(&kicad, job, &seed, &work, wanted)?,
            Expect::Change(wanted) => (change_checks(&kicad, &work, &job.name, wanted)?, Value::Null),
            Expect::Setup(wanted) => setup::grade(&kicad, &work, &seed, job, wanted)?,
            Expect::Library(wanted) => library::grade(&kicad, &work, &seed, job, wanted)?,
            Expect::Sim(wanted) => sim::grade(&kicad, &work, &seed, job, wanted)?,
            Expect::Fabcheck(wanted) => fabcheck::grade(&kicad, &work, &seed, job, wanted)?,
            Expect::App(wanted) => app::grade(&kicad, &work, &seed, job, wanted)?,
        }
    };
    let new_drc = drc.new_errors(&base_drc);
    let new_erc = erc.new_errors(&base_erc);
    let new_parity = drc.parity.saturating_sub(base_drc.parity);
    let lib_warnings = (drc.library_warnings() + erc.library_warnings()).saturating_sub(base_drc.library_warnings() + base_erc.library_warnings());
    let rules_exempt = matches!(job.expect, Expect::Review(_) | Expect::Fabcheck(_)) || matches!(&job.expect, Expect::App(wanted) if matches!(wanted.kind, app::Kind::Review(_)));
    let outcome = Outcome { finished, rules_exempt, new_errors: new_drc.len() + new_erc.len(), unconnected: drc.unconnected, new_parity, structure_ok: structure.iter().all(|v| v.ok) };
    let pass = outcome.passes();
    let _ = fs::remove_dir_all(&kicad.scratch);
    Ok(json!({
        "finished": finished,
        "pass": pass,
        "clean_strict": pass && lib_warnings == 0,
        "drc": drc.record(),
        "erc": erc.record(),
        "new_errors": {"drc": new_drc, "erc": new_erc, "parity": new_parity},
        "structure": structure.iter().map(|v| json!({"name": v.name, "ok": v.ok, "detail": v.detail})).collect::<Vec<_>>(),
        "hygiene": {"project_tables": work.join("sym-lib-table").is_file() && work.join("fp-lib-table").is_file(), "lib_warnings": lib_warnings},
        "measures": measures,
    }))
}

fn review_original(kicad: &Kicad, job: &Job) -> Result<PathBuf, String> {
    if job.variant == Variant::Sealed
        && job.family == super::spec::Family::Review
        && let Some(original) = kicad.scratch.parent().map(|dir| dir.join("baseline")).filter(|path| path.is_dir())
    {
        if !original.join(format!("{}.kicad_pcb", job.name)).is_file() {
            return Err("the sealed review baseline is missing its original board".into());
        }
        return Ok(original);
    }
    review::folder_of(&job.name).map(|folder| corpus().join(folder)).ok_or_else(|| format!("{} is not a board of the review pool", job.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench_agent::spec::{Family, Seeding, fill};
    use std::collections::BTreeSet;

    #[test]
    #[ignore = "release: needs kicad-cli: set KICAD_CLI to a real install"]
    fn the_grader_fails_a_board_with_one_unrouted_net_and_passes_the_original() {
        let run_dir = std::env::temp_dir().join(format!("kelvin-grade-{}", std::process::id()));
        let _ = fs::remove_dir_all(&run_dir);
        let original = Seeding { copy: Some(corpus().join("pic_programmer")), write: Vec::new() };
        fill(&original, &run_dir.join("seed")).unwrap();
        fill(&original, &run_dir.join("work")).unwrap();
        let wanted = route::Wanted { nets: vec!["VCC".into()], track_mm: 0.0, vias: 0 };
        let job = Job { family: Family::Route, variant: Variant::Generated, seed: 1, name: "pic_programmer".into(), prompt: String::new(), expect: Expect::Route(wanted) };
        let whole = grade(&run_dir, &job, "success").unwrap();
        assert_eq!(whole["pass"], true, "{whole}");
        let board = run_dir.join("work/pic_programmer.kicad_pcb");
        let stripped = route::strip(&fs::read_to_string(&board).unwrap(), &BTreeSet::from(["VCC".to_string()])).unwrap();
        fs::write(&board, stripped).unwrap();
        let open = grade(&run_dir, &job, "success").unwrap();
        assert!(open["drc"]["unconnected"].as_u64().unwrap() > 0, "{open}");
        assert_eq!(open["pass"], false, "{open}");
        fs::remove_dir_all(&run_dir).unwrap();
    }
}
