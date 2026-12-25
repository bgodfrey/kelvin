use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use super::env::needs_met;
use super::run::{DesignSources, checks_root, design_sources, kind_view, list_scenes, remove_quiet, render_one, scene_setup_line};
use super::{EXTRAS, IdenticalLine, SceneRule, decode_rgba, dialog_count, md5_of, parse_contract, parse_identical, parse_two_dialogs, region_difference, tree_texts};

const USAGE: &str = "usage: cargo xtask scenes [--matrix] [--only SUBSTR] [--jobs N] [--out DIR] [--allow-skip]";
const MATRIX: [&str; 6] = ["small-light", "small-dark", "wide-light", "wide-dark", "x2", "x2-dark"];

struct Options {
    only: Option<String>,
    jobs: usize,
    out_dir: Option<PathBuf>,
    allow_skip: bool,
    matrix: bool,
}

struct Checks {
    dir: PathBuf,
    contract: BTreeMap<String, SceneRule>,
    identical: Vec<IdenticalLine>,
    two_dialogs: BTreeSet<String>,
}

struct Renderer<'a> {
    app: &'a Path,
    designs: &'a DesignSources,
    work: &'a Path,
}

struct Rendered {
    scene: String,
    kind: String,
    png: Option<PathBuf>,
    tree: Option<PathBuf>,
    skipped: bool,
    problem: Option<String>,
}

struct Picture {
    png: PathBuf,
    tree: PathBuf,
    digest: String,
}

type Pictures = BTreeMap<String, Picture>;

#[derive(Default)]
pub(super) struct AliasSets {
    parent: HashMap<String, String>,
}

impl AliasSets {
    pub(super) fn find(&mut self, name: &str) -> String {
        let mut root = name.to_string();
        while let Some(next) = self.parent.get(&root).cloned() {
            root = next;
        }
        let mut current = name.to_string();
        while current != root {
            let next = self
                .parent
                .get(&current)
                .cloned()
                .unwrap_or_else(|| root.clone());
            self.parent.insert(current.clone(), root.clone());
            current = next;
        }
        root
    }

    pub(super) fn union(&mut self, first: &str, second: &str) {
        let (a, b) = (self.find(first), self.find(second));
        if a != b {
            self.parent.insert(a, b);
        }
    }

    fn shares(&mut self, members: &[String]) -> bool {
        let Some((first, rest)) = members.split_first() else {
            return true;
        };
        let root = self.find(first);
        rest.iter().all(|member| self.find(member) == root)
    }
}

fn machine_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "unknown".to_string())
}

fn parse_options(args: &[&str]) -> Result<Options, &'static str> {
    let mut options = Options { only: None, jobs: 2, out_dir: None, allow_skip: false, matrix: false };
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match *arg {
            "--matrix" => options.matrix = true,
            "--only" => {
                let value = rest.next().filter(|value| !value.trim().is_empty() && !value.starts_with("--"));
                options.only = Some(value.ok_or("scenes: --only requires a scene name or substring")?.to_string());
            }
            "--jobs" => options.jobs = rest.next().and_then(|value| value.parse().ok()).filter(|&value| value > 0).ok_or(USAGE)?,
            "--out" => options.out_dir = rest.next().map(PathBuf::from),
            "--allow-skip" => options.allow_skip = true,
            _ => return Err(USAGE),
        }
    }
    Ok(options)
}

fn read_checks() -> Result<Checks, String> {
    let dir = checks_root().ok_or("no xtask/checks/scene-contract.tsv above the current directory")?;
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).map_err(|error| format!("cannot read {name}: {error}"));
    let contract = parse_contract(&read("scene-contract.tsv")?)?;
    let identical = parse_identical(&read("scene-identical.txt")?)?;
    let two_dialogs = parse_two_dialogs(&read("scene-two-dialogs.txt")?)?;
    Ok(Checks { dir, contract, identical, two_dialogs })
}

pub fn run(args: &[&str]) -> ExitCode {
    super::env::apply_machine_env();
    let options = match parse_options(args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };
    let work = std::env::temp_dir().join(format!("kelvin-scenes-{}", std::process::id()));
    let passed = check_scenes(&options, &work);
    remove_quiet(&work);
    match passed {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("scenes: {error}");
            ExitCode::FAILURE
        }
    }
}

fn check_scenes(options: &Options, work: &Path) -> Result<bool, String> {
    let started = Instant::now();
    let checks = read_checks()?;
    let target = std::env::var_os("CARGO_TARGET_DIR").ok_or("CARGO_TARGET_DIR is not set; run under cargo with the lane build directory")?;
    let app = PathBuf::from(target).join("debug").join(format!("kelvin-app{}", std::env::consts::EXE_SUFFIX));
    if !app.is_file() {
        return Err(format!("{} is missing; build the app first", app.display()));
    }
    let make = |dir: &Path| std::fs::create_dir_all(dir).map_err(|error| format!("cannot make {}: {error}", dir.display()));
    remove_quiet(work);
    make(work)?;
    let out = options.out_dir.clone().unwrap_or_else(|| std::env::temp_dir().join(format!("kelvin-scene-snapshots-{}", std::process::id())));
    make(&out)?;
    let listed = list_scenes(&app, &work.join("list-config"))?;
    let listed_set: HashSet<&str> = listed.iter().map(String::as_str).collect();
    let unknown = checks.contract.keys().filter(|scene| !listed_set.contains(scene.as_str()));
    let mut failures: Vec<String> = unknown.map(|scene| format!("{scene}: no such scene in --list-scenes (named in scene-contract.tsv)")).collect();
    let designs = design_sources(&checks.dir, work)?;
    let (matrix, only) = (options.matrix, &options.only);
    let selected: Vec<String> = listed
        .iter()
        .filter(|scene| !matrix || checks.contract.get(*scene).is_some_and(|rule| rule.extras.contains("matrix")))
        .filter(|scene| only.as_ref().is_none_or(|substr| scene.contains(substr.as_str())))
        .cloned()
        .collect();
    if selected.is_empty() {
        return Err(format!("no scenes match the selected filters (matrix={matrix}, only={only:?})"));
    }
    println!(
        "scenes: machine {}, {} listed, {} selected, jobs {}, app {}",
        machine_name(),
        listed.len(),
        selected.len(),
        options.jobs,
        app.display()
    );
    let renderer = Renderer { app: &app, designs: &designs, work };
    let records = renderer.render_all(&selected, &checks.contract, options, &out);
    let (mains, skipped) = sort_records(&records, &mut failures);
    let groups = check_identical(&checks, &mains, &mut failures);
    check_dialogs(&checks, &mains, &mut failures);
    check_contract(&checks.contract, &mains, &mut failures);
    let probed = renderer.probe(&selected, &checks.contract, &mains, &out, &mut failures);
    if !skipped.is_empty() && !options.allow_skip {
        failures.push(format!("skipped: {} (rerun with --allow-skip to accept)", skipped.join(" ")));
    }
    let rendered = records.iter().filter(|record| record.png.is_some()).count();
    for failure in &failures {
        println!("FAIL {failure}");
    }
    println!(
        "scenes: {rendered} rendered, {} skipped, {probed} probed, {} failures, {groups}, {}s, out {}",
        skipped.len(),
        failures.len(),
        started.elapsed().as_secs(),
        out.display()
    );
    Ok(failures.is_empty())
}

impl Renderer<'_> {
    fn render(&self, scene: &str, kind: &str, rule: &SceneRule, stem: &Path) -> Result<(), String> {
        let path = |extension: &str| PathBuf::from(format!("{}.{extension}", stem.display()));
        render_one(self.app, self.designs, self.work, &path("png"), &path("json"), &path("err"), scene, kind_view(kind), rule)
    }

    fn render_all(&self, selected: &[String], contract: &BTreeMap<String, SceneRule>, options: &Options, out: &Path) -> Vec<Rendered> {
        let records: Mutex<Vec<Rendered>> = Mutex::new(Vec::new());
        let next = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..options.jobs {
                scope.spawn(|| {
                    while let Some(scene) = selected.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let rule = contract.get(scene).cloned().unwrap_or_default();
                        self.render_kinds(scene, &rule, options.matrix, out, &records);
                    }
                });
            }
        });
        records.into_inner().expect("the record list is not poisoned")
    }

    fn render_kinds(&self, scene: &str, rule: &SceneRule, matrix: bool, out: &Path, records: &Mutex<Vec<Rendered>>) {
        let record = |rendered| records.lock().expect("the record list is not poisoned").push(rendered);
        let missing: Vec<&str> = rule.needs.iter().map(String::as_str).filter(|need| !needs_met(need)).collect();
        if !missing.is_empty() {
            let problem = Some(format!("needs {}", missing.join(" and ")));
            return record(Rendered { scene: scene.to_string(), kind: "main".to_string(), png: None, tree: None, skipped: true, problem });
        }
        let mut kinds = Vec::new();
        if !matrix {
            kinds.push("main");
            kinds.extend(EXTRAS.into_iter().filter(|&kind| kind != "matrix" && rule.extras.contains(kind)));
        }
        if rule.extras.contains("matrix") {
            kinds.extend(MATRIX.into_iter().filter(|&kind| matrix || !rule.extras.contains(kind)));
        }
        for kind in kinds {
            let label = scene_label(scene, kind);
            let result = self.render(scene, kind, rule, &out.join(&label));
            record(Rendered {
                scene: scene.to_string(),
                kind: kind.to_string(),
                png: result.is_ok().then(|| out.join(format!("{label}.png"))),
                tree: Some(out.join(format!("{label}.json"))),
                skipped: false,
                problem: result.err(),
            });
        }
    }

    fn probe(&self, selected: &[String], contract: &BTreeMap<String, SceneRule>, mains: &Pictures, out: &Path, failures: &mut Vec<String>) -> usize {
        let dir = out.join("probe");
        if let Err(error) = std::fs::create_dir_all(&dir) {
            failures.push(format!("probe: cannot make {}: {error}", dir.display()));
        }
        let mut probed = 0;
        for (scene, main) in selected.iter().filter_map(|scene| Some((scene, mains.get(scene)?))).take(20) {
            let rule = contract.get(scene).cloned().unwrap_or_default();
            probed += 1;
            if let Err(detail) = self.render(scene, "main", &rule, &dir.join(scene)) {
                failures.push(format!("{scene}: determinism probe render failed: {detail}"));
            } else if md5_of(&dir.join(format!("{scene}.png"))).as_ref() != Some(&main.digest) {
                failures.push(format!("{scene}: two renders differ (determinism probe)"));
            }
        }
        probed
    }
}

fn scene_label(scene: &str, kind: &str) -> String {
    if kind == "main" { scene.to_string() } else { format!("{scene}-{kind}") }
}

fn sort_records(records: &[Rendered], failures: &mut Vec<String>) -> (Pictures, Vec<String>) {
    let mut mains = Pictures::new();
    let mut skipped: Vec<String> = Vec::new();
    for record in records {
        let label = scene_label(&record.scene, &record.kind);
        if record.skipped {
            skipped.push(record.scene.clone());
            continue;
        }
        if let Some(problem) = &record.problem {
            failures.push(format!("{label}: {problem}"));
            continue;
        }
        let Some(png) = &record.png else {
            failures.push(format!("{label}: wrote no PNG"));
            continue;
        };
        let err = png.with_extension("err");
        if let Some(line) = scene_setup_line(&err) {
            failures.push(format!("{label}: {line}"));
            continue;
        }
        if record.kind == "main" {
            match md5_of(png) {
                Some(digest) => {
                    mains.insert(record.scene.clone(), Picture { png: png.clone(), tree: record.tree.clone().unwrap_or_default(), digest });
                }
                None => failures.push(format!("{label}: cannot read the PNG")),
            }
        }
    }
    skipped.sort();
    skipped.dedup();
    (mains, skipped)
}

fn check_identical(checks: &Checks, mains: &Pictures, failures: &mut Vec<String>) -> String {
    let mut sets = AliasSets::default();
    for (scene, rule) in &checks.contract {
        for alias in &rule.aliases {
            sets.union(scene, alias);
            if let (Some(mine), Some(theirs)) = (mains.get(scene), mains.get(alias))
                && mine.digest != theirs.digest
            {
                failures.push(format!("{scene}: alias {alias} is declared but the pictures differ"));
            }
        }
    }
    let mut by_digest: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (scene, picture) in mains {
        by_digest.entry(picture.digest.as_str()).or_default().push(scene.clone());
    }
    let listed_groups: HashSet<&[String]> = checks.identical.iter().map(|line| line.scenes.as_slice()).collect();
    let (mut alias_groups, mut listed_count) = (0usize, 0usize);
    for members in by_digest.values().filter(|members| members.len() > 1) {
        let names = members.join(" ");
        if sets.shares(members) {
            alias_groups += 1;
            println!("identical group (alias): {names}");
        } else if listed_groups.contains(members.as_slice()) {
            listed_count += 1;
            println!("identical group (listed): {names}");
        } else {
            println!("identical group (unlisted): {names}");
            failures.push(format!("identical pictures: {names} (declare an alias or accept the group in scene-identical.txt)"));
        }
    }
    for line in checks.identical.iter().filter(|line| line.scenes.iter().all(|scene| mains.contains_key(scene))) {
        if !by_digest.values().any(|group| *group == line.scenes) {
            failures.push(format!("{}: scene-identical.txt line for {} is stale; remove it", line.scenes.join(" "), line.package));
        }
    }
    let groups = by_digest.values().filter(|members| members.len() > 1).count();
    format!("{groups} identical groups ({alias_groups} alias, {listed_count} listed)")
}

fn check_dialogs(checks: &Checks, mains: &Pictures, failures: &mut Vec<String>) {
    for (scene, picture) in mains {
        let two = checks.two_dialogs.contains(scene);
        match dialog_count(&picture.tree) {
            Some(count) if count > 1 && !two => failures.push(format!("{scene}: {count} dialogs are open at one time")),
            Some(count) if count <= 1 && two => failures.push(format!("{scene}: scene-two-dialogs.txt line is stale; remove it")),
            Some(_) => {}
            None => failures.push(format!("{scene}: cannot read the tree JSON")),
        }
    }
}

fn check_contract(contract: &BTreeMap<String, SceneRule>, mains: &Pictures, failures: &mut Vec<String>) {
    for (scene, rule) in contract {
        let Some(Picture { png, tree, .. }) = mains.get(scene) else {
            continue;
        };
        for want in &rule.differs {
            let Some(Picture { png: base_png, .. }) = mains.get(&want.base) else {
                continue;
            };
            match (decode_rgba(png), decode_rgba(base_png)) {
                (Some((width, height, mine)), Some((bw, bh, base))) => {
                    if (width, height) != (bw, bh) {
                        failures.push(format!(
                            "{scene}: cannot compare with {} (different picture sizes)",
                            want.base
                        ));
                    } else {
                        let percent = region_difference(&mine, &base, width, height, want.region);
                        if percent < want.min {
                            failures.push(format!("{scene}: differs from {} by {percent:.1}% in the region, needs {:.1}%", want.base, want.min));
                        }
                    }
                }
                _ => failures.push(format!(
                    "{scene}: cannot decode a picture for the differs check against {}",
                    want.base
                )),
            }
        }
        if !rule.shows.is_empty() || !rule.absent.is_empty() {
            match tree_texts(tree) {
                Some(texts) => {
                    for want in &rule.shows {
                        if !texts.iter().any(|text| text.contains(want.as_str())) {
                            failures.push(format!("{scene}: shows {want:?} is not in the tree"));
                        }
                    }
                    for unwanted in &rule.absent {
                        if texts.iter().any(|text| text.contains(unwanted.as_str())) {
                            failures.push(format!("{scene}: absent {unwanted:?} is in the tree"));
                        }
                    }
                }
                None => failures.push(format!("{scene}: cannot read the tree JSON")),
            }
        }
    }
}
