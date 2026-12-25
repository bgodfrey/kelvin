use std::fs;
use std::path::{Path, PathBuf};

use kelvin_engine::project::backup::sha256_hex;
use serde::{Deserialize, Serialize};

use super::copper::{self, Variant};
use super::referee::{self, Report};

const JUDGE: &str = "arena-2";

pub(super) struct Prepared {
    pub(super) dir: PathBuf,
    pub(super) about: About,
}

#[derive(Serialize, Deserialize)]
pub(super) struct About {
    pub(super) source_sha256: String,
    pub(super) input_sha256: String,
    pub(super) layers: usize,
    pub(super) pads: usize,
    pub(super) nets: usize,
    pub(super) original: Report,
    pub(super) input: Report,
}

impl Prepared {
    pub(super) fn original(&self) -> PathBuf {
        self.dir.join("original.kicad_pcb")
    }

    pub(super) fn input(&self) -> PathBuf {
        self.dir.join("input.kicad_pcb")
    }

    pub(super) fn copy_input(&self, dir: &Path, name: &str) -> Result<PathBuf, String> {
        copy_named(&self.input(), dir, name)
    }
}

pub(super) fn read(file: &Path) -> Result<String, String> {
    fs::read_to_string(file).map_err(|e| format!("read {}: {e}", file.display()))
}

pub(super) fn write(file: &Path, text: &str) -> Result<(), String> {
    fs::write(file, text).map_err(|e| format!("write {}: {e}", file.display()))
}

pub(super) fn make_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))
}

fn copy_named(board: &Path, dir: &Path, name: &str) -> Result<PathBuf, String> {
    make_dir(dir)?;
    for extension in ["kicad_pcb", "kicad_pro", "kicad_dru"] {
        let from = board.with_extension(extension);
        if from.is_file() {
            fs::copy(&from, dir.join(name).with_extension(extension)).map_err(|e| format!("copy {}: {e}", from.display()))?;
        }
    }
    Ok(dir.join(name).with_extension("kicad_pcb"))
}

fn source_digest(source: &Path) -> Result<String, String> {
    let mut digests = String::new();
    for extension in ["kicad_pcb", "kicad_pro", "kicad_dru"] {
        let file = source.with_extension(extension);
        if file.is_file() {
            let bytes = fs::read(&file).map_err(|e| format!("read {}: {e}", file.display()))?;
            digests.push_str(&format!("{extension} {}\n", sha256_hex(&bytes)));
        }
    }
    Ok(sha256_hex(digests.as_bytes()))
}

fn build(source: &Path, variant: Variant, dir: &Path, source_sha256: String) -> Result<(), String> {
    let original = copy_named(source, dir, "original")?;
    let project = original.with_extension("kicad_pro");
    let rules = if project.is_file() { read(&project)? } else { "{}".to_string() };
    write(&project, &referee::judged_rules(&rules)?)?;
    let original_report = referee::fill_and_check(&original)?;
    let text = read(&original)?;
    let input = copy_named(&original, dir, "input")?;
    write(&input, &copper::stripped(&text, variant))?;
    let input_report = referee::fill_and_check(&input)?;
    let input_text = read(&input)?;
    let pads = copper::pads_by_net(&input_text);
    let about = About {
        source_sha256,
        input_sha256: sha256_hex(input_text.as_bytes()),
        layers: copper::copper_layers(&input_text),
        pads: pads.values().sum(),
        nets: pads.len(),
        original: original_report,
        input: input_report,
    };
    write(&dir.join("about.json"), &serde_json::to_string(&about).map_err(|e| e.to_string())?)
}

pub(super) fn prepare(source: &Path, variant: Variant, kicad: &str, cache: &Path) -> Result<Prepared, String> {
    let source_sha256 = source_digest(source)?;
    let key = sha256_hex(format!("{JUDGE} {kicad} {} {source_sha256}", variant.name()).as_bytes());
    let dir = cache.join(&key[..24]);
    if !dir.join("about.json").is_file() {
        let draft = cache.join(format!("{}-{}", &key[..24], std::process::id()));
        build(source, variant, &draft, source_sha256)?;
        if let Err(e) = fs::rename(&draft, &dir) && !dir.join("about.json").is_file() {
            return Err(format!("keep the prepared board {}: {e}", dir.display()));
        }
    }
    let mut about: About = serde_json::from_str(&read(&dir.join("about.json"))?).map_err(|e| format!("the prepared board: {e}"))?;
    about.original.one_bridge_per_opening();
    about.input.one_bridge_per_opening();
    Ok(Prepared { dir, about })
}
