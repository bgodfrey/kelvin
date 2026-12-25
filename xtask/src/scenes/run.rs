use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::gate::AliasSets;
use super::{FAIL_LINE, SceneRule, parse_contract};

use crate::fs_util::copy_tree;

pub(super) struct DesignSources {
    pic_programmer: PathBuf,
    cm5_minima: PathBuf,
    blank: PathBuf,
    longname: PathBuf,
    reference: PathBuf,
    sim_rc: PathBuf,
}

pub(super) fn design_sources(checks: &Path, work: &Path) -> Result<DesignSources, String> {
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
        let rendered = render_one(app, &self.designs, work, png, &work.join("tree.json"), log, scene, (size, "1", "light"), &rule);
        if let Err(detail) = rendered {
            return Err(format!("{detail}: {}", std::fs::read_to_string(log).unwrap_or_default()));
        }
        if let Some(error) = scene_setup_line(log) {
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn aliases(&self) -> Vec<(String, String)> {
        let mut sets = AliasSets::default();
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

pub(super) fn remove_quiet(path: &Path) {
    if path.exists() {
        match std::fs::remove_dir_all(path) {
            Ok(()) => {}
            Err(error) => eprintln!("scenes: cannot remove {}: {error}", path.display()),
        }
    }
}

pub(super) fn kind_view(kind: &str) -> (&'static str, &'static str, &'static str) {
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

pub(super) fn render_one(
    app: &Path,
    designs: &DesignSources,
    work: &Path,
    out_png: &Path,
    out_tree: &Path,
    out_err: &Path,
    scene: &str,
    (size, scale, theme): (&str, &str, &str),
    rule: &SceneRule,
) -> Result<(), String> {
    let scratch = work.join(format!("scene-{}", scene.replace('/', "-")));
    remove_quiet(&scratch);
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
            copy_tree(source, &copy).map_err(|error| format!("cannot copy the design: {error}"))?;
            Some(project_file(&copy).ok_or("the copied design holds no .kicad_pro")?)
        }
    };
    let config = scratch.join("config");
    std::fs::create_dir_all(&config).map_err(|error| format!("cannot make the settings folder: {error}"))?;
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
        result.map_err(|error| format!("seed {seed}: {error}"))?;
    }
    let err_file = std::fs::File::create(out_err).map_err(|error| format!("cannot write the error file: {error}"))?;
    let output = scratch.join("render");
    std::fs::create_dir(&output).map_err(|error| format!("cannot prepare fresh scene output: {error}"))?;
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
    let mut child = command.spawn().map_err(|error| format!("cannot start {app}: {error}", app = app.display()))?;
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
        Err(text) => Err(text),
        Ok(status) if !status.success() => {
            let stage = if png.is_file() { "after writing PNG" } else { "before writing PNG" };
            let code = status.code().map_or_else(|| "signal".into(), |code| code.to_string());
            Err(format!("renderer failed {stage} (exit {code})"))
        }
        Ok(_) if !png.is_file() => Err("wrote no PNG".into()),
        Ok(_) if !tree.is_file() => Err("wrote no tree JSON".into()),
        Ok(_) => std::fs::copy(&tree, out_tree)
            .and_then(|_| std::fs::copy(&png, out_png))
            .map(drop)
            .map_err(|error| format!("cannot save scene output: {error}")),
    };
    remove_quiet(&scratch);
    result
}

pub(super) fn scene_setup_line(err_path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(err_path).ok()?;
    text.lines()
        .find(|line| line.contains(FAIL_LINE))
        .map(str::to_owned)
}

pub(super) fn checks_root() -> Option<PathBuf> {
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
