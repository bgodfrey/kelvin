use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;
use std::{env, fs};

use crate::scenes::{SceneFixtures, decode_rgba, list_scenes};

const BASE: &str = "_base";

fn render(fixtures: &SceneFixtures, app: &Path, dir: &Path, scene: &str, size: &str) -> Result<u64, String> {
    let png = dir.join(format!("{scene}.png"));
    let log = dir.join("stderr.log");
    if scene == BASE {
        let mut command = Command::new(app);
        command.args(["--size", size, "--scale", "1", "--theme", "light", "--at", "1", "--scroll-bars", "always", "--snap"]).arg(&png)
            .env("KELVIN_OFFLINE", "1").env("KICAD_CONFIG_HOME", dir.join(scene)).env("KICAD_CACHE_HOME", dir.join("cache"))
            .stdout(Stdio::null()).stderr(fs::File::create(&log).map_err(|e| e.to_string())?);
        let status = crate::oracle_run::run_child(&mut command, Duration::from_secs(180))?;
        if status != 0 {
            return Err(format!("exit {status}: {}", fs::read_to_string(log).unwrap_or_default()));
        }
    } else {
        fixtures.render(app, dir, scene, size, &png, &log)?;
    }
    let stderr = fs::read_to_string(log).map_err(|e| e.to_string())?;
    if stderr.to_ascii_lowercase().contains("panic") {
        return Err(stderr);
    }
    let frame = decode_rgba(&png).ok_or_else(|| format!("cannot decode {}", png.display()))?;
    let mut hash = DefaultHasher::new();
    frame.hash(&mut hash);
    fs::remove_file(png).map_err(|e| e.to_string())?;
    Ok(hash.finish())
}

fn compare(frames: &BTreeMap<&str, u64>, allowed: &str, filter: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let mut twins = BTreeSet::new();
    for line in allowed.lines().map(str::trim).filter(|s| !s.is_empty() && !s.starts_with('#')) {
        let words: Vec<_> = line.split_whitespace().collect();
        let (a, b) = match words.as_slice() {
            [scene, _id] => (BASE, *scene),
            [left, right, _id] => (*left, *right),
            _ => {
                errors.push(format!("invalid scene-twins line: {line}"));
                continue;
            }
        };
        if [a, b].iter().any(|s| *s != BASE && !s.contains(filter)) {
            continue;
        }
        if a == b || !frames.contains_key(a) || frames.get(a) != frames.get(b) || !twins.insert((a.min(b), a.max(b))) {
            errors.push(format!("stale scene-twins line: {line}"));
        }
    }
    let mut groups: BTreeMap<u64, Vec<&str>> = BTreeMap::new();
    for (&scene, &hash) in frames {
        let group = groups.entry(hash).or_default();
        for &other in group.iter() {
            if !twins.contains(&(other, scene)) {
                errors.push(format!("identical: {other} {scene}"));
            }
        }
        group.push(scene);
    }
    errors
}

fn check(args: &[&str], dir: &Path) -> Result<(), String> {
    let (size, rest) = match args {
        ["--size", size, rest @ ..] => (*size, rest),
        _ => ("1440x900", args),
    };
    let filter = match rest {
        [] => "",
        [word] if !word.starts_with('-') => *word,
        _ => return Err("usage: scene-honesty [--size WxH] [filter]".into()),
    };
    let app = PathBuf::from(env::var_os("CARGO_TARGET_DIR").ok_or("set CARGO_TARGET_DIR")?)
        .join("debug").join(format!("kelvin-app{}", env::consts::EXE_SUFFIX));
    let fixtures = SceneFixtures::load(dir)?;
    let mut allowed = fs::read_to_string("xtask/checks/scene-twins.txt").map_err(|e| e.to_string())?;
    for (left, right) in fixtures.aliases() {
        allowed.push_str(&format!("\n{left} {right} scene-contract"));
    }
    let names = list_scenes(&app, &dir.join("list"))?;
    let mut frames = BTreeMap::new();
    let mut errors = Vec::new();
    for scene in std::iter::once(BASE).chain(names.iter().map(String::as_str).filter(|s| s.contains(filter))) {
        match render(&fixtures, &app, dir, scene, size) {
            Ok(hash) => {
                if frames.insert(scene, hash).is_some() {
                    errors.push(format!("duplicate scene name: {scene}"));
                }
            }
            Err(e) => errors.push(format!("{scene}: {e}")),
        }
    }
    if frames.len() <= 1 {
        errors.push(format!("no scenes rendered for {filter:?}"));
    }
    errors.extend(compare(&frames, &allowed, filter));
    println!("scene-honesty: {} pictures including baseline, {} problems", frames.len(), errors.len());
    if errors.is_empty() { Ok(()) } else { Err(errors.join("\n")) }
}

pub fn run(args: &[&str]) -> ExitCode {
    let dir = env::temp_dir().join(format!("kelvin-scene-honesty-{}", std::process::id()));
    let result = fs::create_dir(&dir).map_err(|e| e.to_string()).and_then(|()| {
        let checked = check(args, &dir);
        fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
        checked
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("scene-honesty: {e}");
            ExitCode::FAILURE
        }
    }
}
