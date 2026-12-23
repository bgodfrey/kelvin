use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs, io};

use kelvin_app::canvas::{CANVAS_MARK, slot_rect};
use rune::compose::Frame;
use rune::{Key, KeyEvent, Mods};
use serde_json::{Value, json};

use crate::shell::{self, State};

const PROJECT: &str = "KELVIN_SMOKE_PROJECT";

pub fn start() -> Option<Smoke> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "--smoke") {
        let (project, first, output) = match args.as_slice() {
            [_, project, flag, out] if flag == "--smoke-out" => (project, false, out),
            [_, project, first, flag, out] if first == "--smoke-first-run" && flag == "--smoke-out" => (project, true, out),
            _ => {
                eprintln!("usage: kelvin-app --smoke PROJECT [--smoke-first-run] --smoke-out FILE.json");
                process::exit(2);
            }
        };
        match launch(Path::new(project), first, Path::new(output)) {
            Ok(passed) => process::exit(i32::from(!passed)),
            Err(error) => {
                eprintln!("smoke: {error}");
                process::exit(1);
            }
        }
    }
    let project = PathBuf::from(env::var_os(PROJECT)?);
    Some(Smoke { project, step: if args.is_empty() { Step::First } else { Step::Board }, frames: 0, first_ms: None })
}

fn launch(project: &Path, first: bool, output: &Path) -> io::Result<bool> {
    let project = project.canonicalize()?;
    let board = fs::read_to_string(project.with_extension("kicad_pcb"))?;
    let expected = kelvin_engine::sexpr::parse(&board).map_err(io::Error::other)?.children()
        .filter(|item| matches!(item.name(), "footprint" | "module")).count();
    let home = env::temp_dir().join(format!("kelvin-smoke-{}", process::id()));
    fs::create_dir(&home)?;
    let result = run(&project, first, expected, output, &home);
    fs::remove_dir_all(home)?;
    result
}

fn run(project: &Path, first: bool, expected: usize, output: &Path, home: &Path) -> io::Result<bool> {
    let mut command = Command::new(env::current_exe()?);
    for key in ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "XDG_CONFIG_HOME", "KICAD_CONFIG_HOME", "KICAD_CACHE_HOME"] {
        command.env(key, home);
    }
    if !first {
        command.arg(project);
    }
    let stderr = home.join("stderr.log");
    let stdout = home.join("stdout.log");
    let mut child = command.env(PROJECT, project).env("KELVIN_OFFLINE", "1").stdin(Stdio::null())
        .stderr(fs::File::create(&stderr)?).stdout(fs::File::create(&stdout)?).spawn()?;
    let start = Instant::now();
    let mut errors = Vec::new();
    while child.try_wait()?.is_none() {
        if start.elapsed() > Duration::from_secs(45) {
            child.kill()?;
            errors.push("window did not finish within 45 seconds".to_owned());
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if !child.wait()?.success() {
        errors.push("window process failed".into());
    }
    let log = fs::read_to_string(stderr)?;
    for line in log.lines() {
        let lower = line.to_lowercase();
        if ["error", "panic", "failed"].iter().any(|word| lower.contains(word)) {
            errors.push(line.to_owned());
        }
    }
    let text = fs::read_to_string(stdout)?;
    let mut report: Value = text.lines().find_map(|line| line.strip_prefix("kelvin-smoke: "))
        .and_then(|json| serde_json::from_str(json).ok()).unwrap_or_else(|| json!({}));
    if report["adapter"].as_str().is_none_or(str::is_empty) {
        errors.push("no GPU adapter reported".into());
    }
    if report["first_frame_ms"].as_u64().is_none_or(|ms| ms >= 10000) {
        errors.push("no full frame within 10 seconds".into());
    }
    if expected == 0 || report["board_footprints"] != expected {
        errors.push(format!("expected {expected} footprints"));
    }
    if !visible(report["distinct_colors_in_canvas"].as_u64().unwrap_or_default()) {
        errors.push("fewer than eight canvas colors".into());
    }
    report["errors"] = json!(errors);
    fs::write(output, serde_json::to_vec_pretty(&report)?)?;
    if !errors.is_empty() {
        eprintln!("{}", errors.join("\n"));
    }
    Ok(errors.is_empty())
}

fn visible(colors: u64) -> bool {
    colors >= 8
}

fn colors(bytes: &[u8], width: u32, pitch: u32) -> u64 {
    let mut distinct = HashSet::new();
    for row in bytes.chunks_exact(pitch as usize) {
        distinct.extend(row[..width as usize * 4].chunks_exact(4));
    }
    distinct.len() as u64
}

pub struct Smoke {
    project: PathBuf,
    step: Step,
    frames: u32,
    first_ms: Option<u128>,
}

enum Step {
    First,
    Welcome,
    Board,
    Read(wgpu::Buffer, u32, u32),
}

impl Smoke {
    pub fn frame(&mut self, frame: &mut Frame<'_, State>) {
        let rt = &mut *frame.rt;
        rt.invalidate();
        match &self.step {
            Step::First => {
                if rt.state.intro.is_some() {
                    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
                    return;
                }
                if rt.state.first_run.as_ref().is_some_and(|open| open.busy()) {
                    return;
                }
                if rt.find("first-run-panel").is_none() || rt.find("first-run-primary").is_none() {
                    eprintln!("smoke error: first-run panel or primary missing");
                    process::exit(1);
                }
                rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
                if rt.state.first_run.is_some() {
                    rt.state.first_run_start_fresh();
                }
                self.step = Step::Welcome;
            }
            Step::Welcome => {
                if rt.find("welcome").is_none() {
                    return;
                }
                crate::project_manager::open(&mut rt.state, &self.project, false);
                self.step = Step::Board;
            }
            Step::Board => {
                if rt.state.first_run.is_some() {
                    if rt.state.intro.is_some() {
                        rt.state.end_intro();
                    }
                    rt.state.first_run_start_fresh();
                    return;
                }
                if !rt.state.first_frame || !rt.state.board_drawn() || rt.state.engine.is_none() {
                    return;
                }
                self.first_ms.get_or_insert_with(|| shell::STARTED.get().unwrap().elapsed().as_millis());
                self.frames += 1;
                if self.frames <= 60 {
                    return;
                }
                let Some(rect) = slot_rect(&rt.instances, CANVAS_MARK + shell::BOARD as u32) else { return };
                let [x, y, width, height] = rect.map(|v| v.round() as u32);
                let width = width.min(frame.size.0.saturating_sub(x));
                let height = height.min(frame.size.1.saturating_sub(y));
                let texture = frame.target.texture();
                if width == 0 || height == 0 || !texture.usage().contains(wgpu::TextureUsages::COPY_SRC) || frame.format.block_copy_size(None) != Some(4) {
                    eprintln!("smoke error: window surface does not support canvas readback");
                    process::exit(1);
                }
                let pitch = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
                let buffer = frame.device.create_buffer(&wgpu::BufferDescriptor { label: Some("smoke"), size: u64::from(pitch) * u64::from(height), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
                frame.encoder.copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d { x, y, z: 0 }, aspect: wgpu::TextureAspect::All },
                    wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pitch), rows_per_image: None } },
                    wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                );
                self.step = Step::Read(buffer, width, pitch);
            }
            Step::Read(buffer, width, pitch) => {
                let slice = buffer.slice(..);
                slice.map_async(wgpu::MapMode::Read, |_| {});
                frame.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(Duration::from_secs(5)) }).expect("smoke readback");
                let pixels = slice.get_mapped_range().expect("mapped smoke buffer");
                let info = frame.device.adapter_info();
                let report = json!({
                    "adapter": info.name, "backend": format!("{:?}", info.backend), "driver": info.driver,
                    "os": env::consts::OS, "window_size": frame.size, "first_frame_ms": self.first_ms,
                    "board_footprints": rt.state.engine.as_ref().unwrap().design().pcb().footprints.len(),
                    "distinct_colors_in_canvas": colors(&pixels, *width, *pitch),
                });
                println!("kelvin-smoke: {report}");
                process::exit(0);
            }
        }
    }
}
