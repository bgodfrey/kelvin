use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Instant;

const DEFAULT_APP: &str = "C:/kelvin-build/interactive-bin/kelvin-app.exe";
const ADAPTERS: [&str; 2] = ["4070", "UHD"];
const RUNS: usize = 3;

struct Opened {
    first_frame_ms: Option<f64>,
    full_frame_ms: Option<f64>,
    wall_ms: f64,
    gpu: String,
}

fn copy_board(source: &PathBuf, destination: &PathBuf) -> PathBuf {
    let _ = std::fs::remove_dir_all(destination);
    std::fs::create_dir_all(destination).expect("the scratch board folder is made");
    let mut project = None;
    for entry in std::fs::read_dir(source).expect("the bench board folder exists").flatten() {
        let path = entry.path();
        if path.is_file() {
            std::fs::copy(&path, destination.join(entry.file_name())).expect("a board file is copied");
            if path.extension().is_some_and(|extension| extension == "kicad_pro") {
                project = Some(destination.join(entry.file_name()));
            }
        }
    }
    project.expect("the bench board folder holds a project")
}

fn number_after(line: &str, key: &str) -> Option<f64> {
    line.split(key).nth(1)?.split_whitespace().next()?.trim_end_matches(',').parse().ok()
}

fn open_window(app: &str, project: Option<&PathBuf>, adapter: &str) -> Opened {
    let started = Instant::now();
    let mut command = Command::new(app);
    if let Some(project) = project {
        command.arg(project);
    }
    let mut child = command.env("WGPU_ADAPTER_NAME", adapter).env("RUNE_GPU_LOG", "1").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().expect("kelvin-app starts");
    let mut opened = Opened { first_frame_ms: None, full_frame_ms: None, wall_ms: 0.0, gpu: String::new() };
    let stderr = child.stderr.take().expect("stderr is piped");
    for line in BufReader::new(stderr).lines().map_while(Result::ok) {
        if let Some(rest) = line.strip_prefix("rune: GPU ") {
            opened.gpu = rest.to_owned();
        }
        if line.starts_with("kelvin: first frame ") {
            opened.first_frame_ms = number_after(&line, "first frame ");
            opened.wall_ms = started.elapsed().as_secs_f64() * 1000.0;
            if project.is_none() {
                break;
            }
        }
        if line.starts_with("kelvin: first full frame ") {
            opened.full_frame_ms = number_after(&line, "first full frame ");
            opened.wall_ms = started.elapsed().as_secs_f64() * 1000.0;
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    opened
}
