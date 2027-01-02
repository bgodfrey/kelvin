use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

const MANIFEST: &str = include_str!("../../data/spice-models/manifest.tsv");
const POINTS: &str = include_str!("../../data/spice-models/points.tsv");

pub(super) enum Example {
    Locked,
    Waveform { setup: &'static str, netlist: &'static str, profile: &'static str, data: &'static str },
    Points(Vec<&'static str>),
}

pub(super) struct Entry {
    pub(super) id: &'static str,
    pub(super) maker: &'static str,
    url: &'static str,
    sha256: &'static str,
    bytes: usize,
    library: &'static str,
    pub(super) model: &'static str,
    pub(super) example: Example,
}

pub(super) struct Point {
    pub(super) quantity: &'static str,
    pub(super) conditions: &'static str,
    pub(super) low: f64,
    pub(super) high: f64,
}

fn rows(table: &'static str) -> impl Iterator<Item = Vec<&'static str>> {
    table.lines().skip(1).map(|line| line.split('\t').collect())
}

pub(super) fn entries() -> Vec<Entry> {
    rows(MANIFEST)
        .map(|row| {
            let [id, maker, url, sha256, bytes, library, model, example] = row[..] else { panic!("manifest.tsv: {row:?}") };
            let example = match example.split('|').collect::<Vec<_>>()[..] {
                ["locked"] => Example::Locked,
                [setup, netlist, profile, data] => Example::Waveform { setup, netlist, profile, data },
                _ => Example::Points(example.strip_prefix("points:").expect("a known example").split(' ').collect()),
            };
            Entry { id, maker, url, sha256, bytes: bytes.parse().expect("a size"), library, model, example }
        })
        .collect()
}

pub(super) fn points(id: &str) -> Vec<Point> {
    rows(POINTS)
        .filter(|row| row[0] == id)
        .map(|row| Point { quantity: row[1], conditions: row[2], low: row[3].parse().expect("a limit"), high: row[4].parse().expect("a limit") })
        .collect()
}

pub(super) struct Files {
    pub(super) folder: PathBuf,
    pub(super) library: PathBuf,
    members: Vec<(String, Vec<u8>)>,
}

impl Files {
    pub(super) fn member(&self, name: &str) -> Result<&[u8], String> {
        self.members.iter().find(|(member, _)| member == name).map(|(_, bytes)| bytes.as_slice()).ok_or_else(|| format!("the archive has no {name}"))
    }
}

impl Entry {
    fn cached(&self, cache: &Path) -> PathBuf {
        cache.join(format!("{}.download", self.id))
    }

    fn verified(&self, bytes: &[u8]) -> Result<(), String> {
        let digest: String = Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect();
        if bytes.len() == self.bytes && digest == self.sha256 { Ok(()) } else { Err(format!("{} now serves another file: {} bytes, {digest}", self.url, bytes.len())) }
    }

    pub(super) fn fetch(&self, cache: &Path) -> Result<(), String> {
        let file = self.cached(cache);
        if !file.is_file() && std::env::var_os("KELVIN_OFFLINE").is_some_and(|value| value == "1") {
            return Err(format!("{} is absent from the offline corpus", self.id));
        }
        if !file.is_file() {
            let part = file.with_extension("part");
            let got = Command::new("curl").args(["-fsSL", "--proto", "=https", "--max-time", "120", "-o"]).arg(&part).arg(self.url).status().map_err(|error| format!("start curl: {error}"))?;
            if !got.success() {
                return Err(format!("{}: curl {got}", self.url));
            }
            self.verified(&fs::read(&part).map_err(|error| error.to_string())?)?;
            fs::rename(&part, &file).map_err(|error| error.to_string())?;
        }
        self.verified(&fs::read(&file).map_err(|error| error.to_string())?)
    }

    pub(super) fn files(&self, cache: &Path, work: &Path) -> Result<Files, String> {
        let bytes = fs::read(self.cached(cache)).map_err(|error| error.to_string())?;
        self.verified(&bytes)?;
        let folder = work.join(self.id);
        fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        if self.library == "-" {
            let library = folder.join("model.lib");
            fs::write(&library, &bytes).map_err(|error| error.to_string())?;
            return Ok(Files { folder, library, members: Vec::new() });
        }
        let members = kelvin_engine::pcb::export::archive::unzip(&bytes).ok_or("the archive cannot be read")?;
        let files = Files { library: folder.join("model.lib"), folder, members };
        fs::write(&files.library, files.member(self.library)?).map_err(|error| error.to_string())?;
        Ok(files)
    }
}
