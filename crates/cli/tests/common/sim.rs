use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kelvin_engine::core::Engine;
use kelvin_engine::sim::worker::{Gate, Limits, Request, Stop, Worker};
use serde_json::Value;

pub const MB: u64 = 1 << 20;

pub fn worker() -> Worker {
    Worker { program: PathBuf::from(env!("CARGO_BIN_EXE_kelvin")) }
}

pub fn limits() -> Limits {
    Limits::since(Instant::now(), Duration::from_secs(60), 2048 * MB)
}

pub fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("sim-worker-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

pub fn project(name: &str, fixture: &str) -> (Engine, PathBuf) {
    let folder = folder(name);
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/tests/fixtures").join(fixture);
    for file in std::fs::read_dir(from).unwrap() {
        let file = file.unwrap();
        std::fs::copy(file.path(), folder.join(file.file_name())).unwrap();
    }
    (Engine::open(&folder.join(format!("{fixture}.kicad_sch"))).unwrap(), folder)
}

pub fn run(request: &Request, folder: &Path, limits: Limits, cancelled: &dyn Fn() -> bool) -> Result<Value, Stop> {
    worker().run_with(request, Gate::new(&[folder.to_path_buf()], &[]), &[], limits, cancelled)
}
