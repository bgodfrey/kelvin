use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::{
    EXTRAS, FAIL_LINE, SceneRule, decode_rgba, dialog_count, md5_of, parse_contract, parse_identical, parse_two_dialogs, region_difference, tree_texts,
};

use crate::fs_util::copy_tree;

struct DesignSources {
    pic_programmer: PathBuf,
    cm5_minima: PathBuf,
    blank: PathBuf,
    longname: PathBuf,
    reference: PathBuf,
    sim_rc: PathBuf,
}

fn design_sources(checks: &Path, work: &Path) -> Result<DesignSources, String> {
    let reference = std::env::var_os("KELVIN_REF")
        .map(PathBuf::from)
        .unwrap_or_default();
    let demos = reference.join("kicad").join("demos");
    let designs = DesignSources {
        pic_programmer: demos.join("pic_programmer"),
        cm5_minima: demos.join("cm5_minima"),
        reference: reference.clone(),
        sim_rc: checks
            .parent()
            .map(|xtask| xtask.join("fixtures").join("sim-rc"))
            .unwrap_or_default(),
        blank: work.join("blank"),
        longname: work
            .join("longname")
            .join(format!("project-{}", "x".repeat(52))),
    };
    for source in [&designs.pic_programmer, &designs.cm5_minima] {
        if !source.is_dir() {
            return Err(format!("design folder {} is missing (KELVIN_REF={})", source.display(), reference.display()));
        }
    }
    std::fs::create_dir_all(&designs.blank).map_err(|error| error.to_string())?;
    make_project(&designs.blank, "blank")?;
    make_project(&designs.longname, &format!("project-{}", "x".repeat(52)))?;
    Ok(designs)
}

pub(crate) struct SceneFixtures {
    designs: DesignSources,
    rules: BTreeMap<String, SceneRule>,
}

impl SceneFixtures {
    pub(crate) fn load(work: &Path) -> Result<Self, String> {
        super::env::apply_machine_env();
        let checks = checks_root().ok_or("cannot find scene-contract.tsv")?;
        let rules = parse_contract(&std::fs::read_to_string(checks.join("scene-contract.tsv")).map_err(|e| e.to_string())?)?;
        Ok(Self { designs: design_sources(&checks, work)?, rules })
    }

    pub(crate) fn render(&self, app: &Path, work: &Path, scene: &str, size: &str, png: &Path, log: &Path) -> Result<(), String> {
        let rule = self.rules.get(scene).cloned().unwrap_or_default();
        let (ok, detail) = render_one(app, &self.designs, work, png, &work.join("tree.json"), log, scene, (size, "1", "light"), &rule);
        if !ok {
            return Err(format!("{detail}: {}", std::fs::read_to_string(log).unwrap_or_default()));
        }
        if let Some(error) = scene_setup_line(log) {
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn aliases(&self) -> Vec<(String, String)> {
        let mut sets = AliasSets { parent: HashMap::new() };
        let mut names = std::collections::BTreeSet::new();
        for (name, rule) in &self.rules {
            for alias in &rule.aliases {
                sets.union(name, alias);
                names.extend([name, alias]);
            }
        }
        let mut groups = BTreeMap::<String, Vec<String>>::new();
        let mut pairs = Vec::new();
        for name in names {
            let group = groups.entry(sets.find(name)).or_default();
            pairs.extend(group.iter().map(|other| (other.clone(), name.clone())));
            group.push(name.clone());
        }
        pairs
    }
}

pub(super) fn project_file(dir: &Path) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "kicad_pro")
        })
        .collect();
    found.sort();
    found.into_iter().next()
}

fn make_project(dir: &Path, stem: &str) -> Result<(), String> {
    let file = dir.join(format!("{stem}.kicad_pro"));
    let environment = kelvin_engine::project::env_vars::Environment::from_process();
    kelvin_engine::project::create::create_new_project(&file, true, &environment)
        .map_err(|error| error.to_string())
}

fn needs_met(need: &str) -> bool {
    super::env::needs_met(need)
}

fn machine_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "unknown".to_string())
}

fn remove_quiet(path: &Path) {
    if path.exists() {
        match std::fs::remove_dir_all(path) {
            Ok(()) => {}
            Err(error) => eprintln!("scenes: cannot remove {}: {error}", path.display()),
        }
    }
}

struct Rendered {
    scene: String,
    kind: String,
    png: Option<PathBuf>,
    tree: Option<PathBuf>,
    skipped: bool,
    problem: Option<String>,
}

const MATRIX: [&str; 6] = ["small-light", "small-dark", "wide-light", "wide-dark", "x2", "x2-dark"];

fn kind_view(kind: &str) -> (&'static str, &'static str, &'static str) {
    match kind {
        "small-light" => ("960x600", "1", "light"),
        "small-dark" => ("960x600", "1", "dark"),
        "wide-light" => ("2560x1440", "1", "light"),
        "wide-dark" => ("2560x1440", "1", "dark"),
        "x2-dark" => ("1440x900", "2", "dark"),
        "small" => ("960x640", "1", "light"),
        "wide" => ("2200x1200", "1", "light"),
        "dark" => ("1440x900", "1", "dark"),
        "x2" => ("1440x900", "2", "light"),
        _ => ("1440x900", "1", "light"),
    }
}

fn render_one(
    app: &Path,
    designs: &DesignSources,
    work: &Path,
    out_png: &Path,
    out_tree: &Path,
    out_err: &Path,
    scene: &str,
    (size, scale, theme): (&str, &str, &str),
    rule: &SceneRule,
) -> (bool, String) {
    let scratch = work.join(format!("scene-{}", scene.replace('/', "-")));
    remove_quiet(&scratch);
    let fail = |text: String| (false, text);
    let design_arg: Option<PathBuf> = match rule.design() {
        "none" => None,
        name => {
            let source = match name {
                "cm5_minima" => &designs.cm5_minima,
                "blank" => &designs.blank,
                "longname" => &designs.longname,
                "sim-rc" => &designs.sim_rc,
                _ => &designs.pic_programmer,
            };
            let copy = scratch.join("design");
            if let Err(error) = copy_tree(source, &copy) {
                return fail(format!("cannot copy the design: {error}"));
            }
            match project_file(&copy) {
                Some(file) => Some(file),
                None => return fail("the copied design holds no .kicad_pro".to_string()),
            }
        }
    };
    let config = scratch.join("config");
    if let Err(error) = std::fs::create_dir_all(&config) {
        return fail(format!("cannot make the settings folder: {error}"));
    }
    let mut seed_envs: Vec<(String, String)> = Vec::new();
    let design_dir = design_arg
        .as_ref()
        .and_then(|file| file.parent().map(Path::to_path_buf));
    for seed in &rule.seeds {
        let result: Result<(), String> = match seed.as_str() {
            "git" => match &design_dir {
                Some(dir) => {
                    let applied = super::seed_git::apply(dir, &scratch, scene);
                    if applied.is_ok() && scene == "vcs-history-selected" {
                        seed_envs.push((
                            "GIT_AUTHOR_DATE".to_string(),
                            "@1700000000 +0000".to_string(),
                        ));
                        seed_envs.push((
                            "GIT_COMMITTER_DATE".to_string(),
                            "@1700000000 +0000".to_string(),
                        ));
                    }
                    applied
                }
                None => Err("the git seed needs a design copy".to_string()),
            },
            "autosave" => match &design_dir {
                Some(dir) => super::seed_config::apply_autosave(dir),
                None => Err("the autosave seed needs a design copy".to_string()),
            },
            "recents" => super::seed_config::apply_recents(
                &config,
                design_dir.as_deref(),
                &scratch,
                &designs.reference,
            ),
            "templates" => super::seed_config::apply_templates(&designs.reference)
                .map(|envs| seed_envs.extend(envs)),
            "output" => super::seed_config::apply_output(&scratch, design_dir.as_deref()),
            other => Err(format!("seed {other} is not wired")),
        };
        if let Err(error) = result {
            return fail(format!("seed {seed}: {error}"));
        }
    }
    let err_file = match std::fs::File::create(out_err) {
        Ok(file) => file,
        Err(error) => return fail(format!("cannot write the error file: {error}")),
    };
    let output = scratch.join("render");
    if let Err(error) = std::fs::create_dir(&output) {
        return fail(format!("cannot prepare fresh scene output: {error}"));
    }
    let png = output.join("scene.png");
    let tree = output.join("scene.json");
    let mut command = Command::new(app);
    command
        .args([
            "--scene",
            scene,
            "--size",
            size,
            "--scale",
            scale,
            "--theme",
            theme,
            "--at",
            "1",
            "--scroll-bars",
            "always",
        ])
        .arg("--snap")
        .arg(&png)
        .arg("--tree")
        .arg(&tree)
        .env("KELVIN_OFFLINE", "1")
        .env("KELVIN_SCENE_DIR", scratch.join("scene-dir"))
        .env("KICAD_CONFIG_HOME", &config)
        .env("KICAD_CACHE_HOME", scratch.join("cache"))
        .stdout(Stdio::null())
        .stderr(Stdio::from(err_file));
    if let Some(reference) = std::env::var_os("KELVIN_REF") {
        command.env("KELVIN_REF", reference);
    }
    for (key, value) in &rule.envs {
        command.env(key, value);
    }
    for (key, value) in &seed_envs {
        command.env(key, value);
    }
    if let Some(design) = &design_arg {
        command.arg(design);
    }
    for extra in &rule.args {
        command.arg(extra);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return fail(format!("cannot start {app}: {error}", app = app.display())),
    };
    let deadline = Instant::now() + Duration::from_secs(180);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    match child.kill() {
                        Ok(()) => {}
                        Err(error) => eprintln!("scenes: cannot kill a timed-out render: {error}"),
                    }
                    break Err("render timed out after 180 s".to_string());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) => break Err(format!("cannot wait for the app: {error}")),
        }
    };
    let result = match status {
        Err(text) => fail(text),
        Ok(status) if !status.success() => {
            let stage = if png.is_file() { "after writing PNG" } else { "before writing PNG" };
            let code = status.code().map_or_else(|| "signal".into(), |code| code.to_string());
            fail(format!("renderer failed {stage} (exit {code})"))
        }
        Ok(_) if !png.is_file() => fail("wrote no PNG".into()),
        Ok(_) if !tree.is_file() => fail("wrote no tree JSON".into()),
        Ok(_) => match std::fs::copy(&tree, out_tree).and_then(|_| std::fs::copy(&png, out_png)) {
            Ok(_) => (true, String::new()),
            Err(error) => fail(format!("cannot save scene output: {error}")),
        },
    };
    remove_quiet(&scratch);
    result
}

fn scene_setup_line(err_path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(err_path).ok()?;
    text.lines()
        .find(|line| line.contains(FAIL_LINE))
        .map(str::to_string)
}

fn checks_root() -> Option<PathBuf> {
    let mut dir = std::env::current_dir().ok()?;
    loop {
        let candidate = dir.join("xtask").join("checks");
        if candidate.join("scene-contract.tsv").is_file() {
            return Some(candidate);
        }
        if !dir.pop() {
            return None;
        }
    }
}

pub(crate) fn list_scenes(app: &Path, scratch: &Path) -> Result<Vec<String>, String> {
    if let Err(error) = std::fs::create_dir_all(scratch) {
        return Err(format!("cannot make {}: {error}", scratch.display()));
    }
    let mut command = Command::new(app);
    command
        .arg("--list-scenes")
        .env("KELVIN_OFFLINE", "1")
        .env("KICAD_CONFIG_HOME", scratch)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(reference) = std::env::var_os("KELVIN_REF") {
        command.env("KELVIN_REF", reference);
    }
    let output = command
        .output()
        .map_err(|error| format!("cannot run {app}: {error}", app = app.display()))?;
    if !output.status.success() {
        return Err("kelvin-app --list-scenes failed".to_string());
    }
    let text = String::from_utf8(output.stdout)
        .map_err(|_| "kelvin-app --list-scenes printed no UTF-8".to_string())?;
    let mut names = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            if let Some(name) = trimmed.split_whitespace().next() {
                names.push(name.to_string());
            }
        }
    }
    Ok(names)
}

struct AliasSets {
    parent: HashMap<String, String>,
}

impl AliasSets {
    fn find(&mut self, name: &str) -> String {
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

    fn union(&mut self, first: &str, second: &str) {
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

pub fn run(args: &[&str]) -> ExitCode {
    super::env::apply_machine_env();
    let started = Instant::now();
    let mut only: Option<String> = None;
    let mut jobs: usize = 2;
    let mut out_dir: Option<PathBuf> = None;
    let mut allow_skip = false;
    let mut matrix = false;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match *arg {
            "--matrix" => matrix = true,
            "--only" => {
                let Some(value) = rest.next().filter(|value| !value.trim().is_empty() && !value.starts_with("--")) else {
                    eprintln!("scenes: --only requires a scene name or substring");
                    return ExitCode::FAILURE;
                };
                only = Some(value.to_string());
            }
            "--jobs" => match rest.next().and_then(|value| value.parse::<usize>().ok()) {
                Some(value) if value > 0 => jobs = value,
                _ => {
                    eprintln!(
                        "usage: cargo xtask scenes [--matrix] [--only SUBSTR] [--jobs N] [--out DIR] [--allow-skip]"
                    );
                    return ExitCode::FAILURE;
                }
            },
            "--out" => out_dir = rest.next().map(|value| PathBuf::from(*value)),
            "--allow-skip" => allow_skip = true,
            _ => {
                eprintln!(
                    "usage: cargo xtask scenes [--matrix] [--only SUBSTR] [--jobs N] [--out DIR] [--allow-skip]"
                );
                return ExitCode::FAILURE;
            }
        }
    }
    let Some(checks) = checks_root() else {
        eprintln!("scenes: no xtask/checks/scene-contract.tsv above the current directory");
        return ExitCode::FAILURE;
    };
    let contract_text = match std::fs::read_to_string(checks.join("scene-contract.tsv")) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("scenes: cannot read scene-contract.tsv: {error}");
            return ExitCode::FAILURE;
        }
    };
    let contract = match parse_contract(&contract_text) {
        Ok(contract) => contract,
        Err(error) => {
            eprintln!("scenes: {error}");
            return ExitCode::FAILURE;
        }
    };
    let identical_text = match std::fs::read_to_string(checks.join("scene-identical.txt")) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("scenes: cannot read scene-identical.txt: {error}");
            return ExitCode::FAILURE;
        }
    };
    let identical = match parse_identical(&identical_text) {
        Ok(lines) => lines,
        Err(error) => {
            eprintln!("scenes: {error}");
            return ExitCode::FAILURE;
        }
    };
    let two_dialogs = match std::fs::read_to_string(checks.join("scene-two-dialogs.txt")).map_err(|error| format!("cannot read scene-two-dialogs.txt: {error}")).and_then(|text| parse_two_dialogs(&text)) {
        Ok(listed) => listed,
        Err(error) => {
            eprintln!("scenes: {error}");
            return ExitCode::FAILURE;
        }
    };
    let Some(target) = std::env::var_os("CARGO_TARGET_DIR") else {
        eprintln!(
            "scenes: CARGO_TARGET_DIR is not set; run under cargo with the lane build directory"
        );
        return ExitCode::FAILURE;
    };
    let app = PathBuf::from(target)
        .join("debug")
        .join(format!("kelvin-app{}", std::env::consts::EXE_SUFFIX));
    if !app.is_file() {
        eprintln!("scenes: {} is missing; build the app first", app.display());
        return ExitCode::FAILURE;
    }
    let work = std::env::temp_dir().join(format!("kelvin-scenes-{}", std::process::id()));
    remove_quiet(&work);
    if let Err(error) = std::fs::create_dir_all(&work) {
        eprintln!("scenes: cannot make {}: {error}", work.display());
        return ExitCode::FAILURE;
    }
    let out = out_dir.unwrap_or_else(|| {
        std::env::temp_dir().join(format!("kelvin-scene-snapshots-{}", std::process::id()))
    });
    if let Err(error) = std::fs::create_dir_all(&out) {
        eprintln!("scenes: cannot make {}: {error}", out.display());
        return ExitCode::FAILURE;
    }
    let listed = match list_scenes(&app, &work.join("list-config")) {
        Ok(names) => names,
        Err(error) => {
            eprintln!("scenes: {error}");
            remove_quiet(&work);
            return ExitCode::FAILURE;
        }
    };
    let listed_set: HashSet<&str> = listed.iter().map(String::as_str).collect();
    let mut failures: Vec<String> = Vec::new();
    for scene in contract.keys() {
        if !listed_set.contains(scene.as_str()) {
            failures.push(format!(
                "{scene}: no such scene in --list-scenes (named in scene-contract.tsv)"
            ));
        }
    }
    let designs = match design_sources(&checks, &work) {
        Ok(designs) => designs,
        Err(error) => {
            eprintln!("scenes: {error}");
            remove_quiet(&work);
            return ExitCode::FAILURE;
        }
    };
    let selected: Vec<String> = listed
        .iter()
        .filter(|scene| {
            !matrix || contract.get(*scene).is_some_and(|rule| rule.extras.contains("matrix"))
        })
        .filter(|scene| {
            only.as_ref()
                .is_none_or(|substr| scene.contains(substr.as_str()))
        })
        .cloned()
        .collect();
    if selected.is_empty() {
        eprintln!("scenes: no scenes match the selected filters (matrix={matrix}, only={only:?})");
        remove_quiet(&work);
        return ExitCode::FAILURE;
    }
    println!(
        "scenes: machine {}, {} listed, {} selected, jobs {jobs}, app {}",
        machine_name(),
        listed.len(),
        selected.len(),
        app.display()
    );
    let records: Mutex<Vec<Rendered>> = Mutex::new(Vec::new());
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..jobs {
            let (records, next) = (&records, &next);
            let (app, designs, work, out, contract, selected) =
                (&app, &designs, &work, &out, &contract, &selected);
            scope.spawn(move || {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(scene) = selected.get(index) else {
                        return;
                    };
                    let rule = contract.get(scene).cloned().unwrap_or_default();
                    let missing: Vec<&String> =
                        rule.needs.iter().filter(|need| !needs_met(need)).collect();
                    if !missing.is_empty() {
                        records
                            .lock()
                            .expect("the record list is not poisoned")
                            .push(Rendered {
                                scene: scene.clone(),
                                kind: "main".to_string(),
                                png: None,
                                tree: None,
                                skipped: true,
                                problem: Some(format!(
                                    "needs {}",
                                    missing
                                        .iter()
                                        .map(|need| need.as_str())
                                        .collect::<Vec<_>>()
                                        .join(" and ")
                                )),
                            });
                        continue;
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
                        let suffix = if kind == "main" {
                            String::new()
                        } else {
                            format!("-{kind}")
                        };
                        let png = out.join(format!("{scene}{suffix}.png"));
                        let tree = out.join(format!("{scene}{suffix}.json"));
                        let err = out.join(format!("{scene}{suffix}.err"));
                        let (ok, detail) = render_one(
                            app,
                            designs,
                            work,
                            &png,
                            &tree,
                            &err,
                            scene,
                            kind_view(kind),
                            &rule,
                        );
                        records
                            .lock()
                            .expect("the record list is not poisoned")
                            .push(Rendered {
                                scene: scene.clone(),
                                kind: kind.to_string(),
                                png: ok.then_some(png),
                                tree: Some(tree),
                                skipped: false,
                                problem: (!ok).then_some(detail),
                            });
                    }
                }
            });
        }
    });
    let records = records
        .into_inner()
        .expect("the record list is not poisoned");
    let mut mains: BTreeMap<String, (PathBuf, PathBuf, String)> = BTreeMap::new();
    let mut skipped: Vec<String> = Vec::new();
    for record in &records {
        let label = if record.kind == "main" {
            record.scene.clone()
        } else {
            format!("{}-{}", record.scene, record.kind)
        };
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
                    mains.insert(
                        record.scene.clone(),
                        (png.clone(), record.tree.clone().unwrap_or_default(), digest),
                    );
                }
                None => failures.push(format!("{label}: cannot read the PNG")),
            }
        }
    }
    skipped.sort();
    skipped.dedup();
    let mut sets = AliasSets {
        parent: HashMap::new(),
    };
    for (scene, rule) in &contract {
        for alias in &rule.aliases {
            sets.union(scene, alias);
        }
    }
    for (scene, rule) in &contract {
        for alias in &rule.aliases {
            if let (Some((_, _, mine)), Some((_, _, theirs))) = (mains.get(scene), mains.get(alias))
                && mine != theirs
            {
                failures.push(format!(
                    "{scene}: alias {alias} is declared but the pictures differ"
                ));
            }
        }
    }
    let mut by_digest: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (scene, (_, _, digest)) in &mains {
        by_digest
            .entry(digest.as_str())
            .or_default()
            .push(scene.clone());
    }
    let listed_groups: HashSet<Vec<String>> =
        identical.iter().map(|line| line.scenes.clone()).collect();
    let (mut alias_groups, mut listed_count) = (0usize, 0usize);
    for members in by_digest.values().filter(|members| members.len() > 1) {
        let mut sorted = members.clone();
        sorted.sort();
        if sets.shares(&sorted) {
            alias_groups += 1;
            println!("identical group (alias): {}", sorted.join(" "));
        } else if listed_groups.contains(&sorted) {
            listed_count += 1;
            println!("identical group (listed): {}", sorted.join(" "));
        } else {
            println!("identical group (unlisted): {}", sorted.join(" "));
            failures.push(format!("identical pictures: {} (declare an alias or accept the group in scene-identical.txt)", sorted.join(" ")));
        }
    }
    for line in &identical {
        if line.scenes.iter().all(|scene| mains.contains_key(scene)) {
            let digests: HashSet<&str> = line
                .scenes
                .iter()
                .map(|scene| mains[scene].2.as_str())
                .collect();
            let same_group = digests.len() == 1 && {
                let only = digests.iter().next().copied().unwrap_or_default();
                let mut group: Vec<String> = by_digest.get(only).cloned().unwrap_or_default();
                group.sort();
                group == line.scenes
            };
            if !same_group {
                failures.push(format!(
                    "{}: scene-identical.txt line for {} is stale; remove it",
                    line.scenes.join(" "),
                    line.package
                ));
            }
        }
    }
    for (scene, (_, tree, _)) in &mains {
        match dialog_count(tree) {
            Some(count) if count > 1 && !two_dialogs.contains(scene) => failures.push(format!("{scene}: {count} dialogs are open at one time")),
            Some(count) if count <= 1 && two_dialogs.contains(scene) => failures.push(format!("{scene}: scene-two-dialogs.txt line is stale; remove it")),
            Some(_) => {}
            None => failures.push(format!("{scene}: cannot read the tree JSON")),
        }
    }
    for (scene, rule) in &contract {
        let Some((png, tree, _)) = mains.get(scene) else {
            continue;
        };
        for want in &rule.differs {
            let Some((base_png, _, _)) = mains.get(&want.base) else {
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
    let probe_dir = out.join("probe");
    if let Err(error) = std::fs::create_dir_all(&probe_dir) {
        failures.push(format!(
            "probe: cannot make {}: {error}",
            probe_dir.display()
        ));
    }
    let mut probed = 0usize;
    for scene in selected
        .iter()
        .filter(|scene| mains.contains_key(*scene))
        .take(20)
    {
        let rule = contract.get(scene).cloned().unwrap_or_default();
        let png = probe_dir.join(format!("{scene}.png"));
        let tree = probe_dir.join(format!("{scene}.json"));
        let err = probe_dir.join(format!("{scene}.err"));
        let (ok, detail) = render_one(
            &app,
            &designs,
            &work,
            &png,
            &tree,
            &err,
            scene,
            kind_view("main"),
            &rule,
        );
        probed += 1;
        if !ok {
            failures.push(format!(
                "{scene}: determinism probe render failed: {detail}"
            ));
        } else if md5_of(&png) != Some(mains[scene].2.clone()) {
            failures.push(format!("{scene}: two renders differ (determinism probe)"));
        }
    }
    if !skipped.is_empty() && !allow_skip {
        failures.push(format!(
            "skipped: {} (rerun with --allow-skip to accept)",
            skipped.join(" ")
        ));
    }
    let rendered = records.iter().filter(|record| record.png.is_some()).count();
    for failure in &failures {
        println!("FAIL {failure}");
    }
    println!(
        "scenes: {rendered} rendered, {} skipped, {} probed, {} failures, {} identical groups ({alias_groups} alias, {listed_count} listed), {}s, out {}",
        skipped.len(),
        probed,
        failures.len(),
        by_digest
            .values()
            .filter(|members| members.len() > 1)
            .count(),
        started.elapsed().as_secs(),
        out.display()
    );
    remove_quiet(&work);
    if failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
