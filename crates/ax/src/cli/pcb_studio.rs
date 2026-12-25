use std::path::{Path, PathBuf};
use std::time::Instant;

use kelvin_engine::jobs::{Job, PcbRender, RenderBackground};
use kelvin_engine::pcb::export::jobs::{full_output_path, get_board};
use kelvin_engine::pcb::export::{Reporter, Severity};
use kelvin_engine::pcb::model3d::viewer::board_adapter::FOLLOW_PCB;
use kelvin_render::model3d::pbr::scene::model_arrays;
use kelvin_render::model3d::pbr::{instances, place_key, Backdrop, ModelArrays, Preset, StudioHeadless, StudioScene, View};
use kelvin_render::model3d::encode_png;
use kelvin_render::model3d::turntable::turntable_camera;

use super::common::ERR_ARGS;
use super::pcb_render::{with_scene, MissingModels};
use super::{execute_to_job, Outcome};

pub fn wanted(argv: &[String]) -> bool {
    argv.get(1).is_some_and(|word| word == "pcb") && argv.get(2).is_some_and(|word| word == "render") && argv.iter().any(|word| word == "--studio")
}

fn take_value(argv: &mut Vec<String>, flag: &str) -> Result<Option<String>, String> {
    let Some(at) = argv.iter().position(|word| word == flag) else { return Ok(None) };
    if at + 1 >= argv.len() {
        return Err(format!("{flag} needs a value"));
    }
    let value = argv.remove(at + 1);
    argv.remove(at);
    Ok(Some(value))
}

fn take_preset(argv: &mut Vec<String>) -> Result<Preset, String> {
    let Some(at) = argv.iter().position(|word| word == "--studio") else { return Ok(Preset::default()) };
    argv.remove(at);
    let Some(word) = argv.get(at) else { return Ok(Preset::default()) };
    if word.starts_with('-') || word.contains('.') || word.contains(['/', '\\']) {
        return Ok(Preset::default());
    }
    let preset = Preset::from_key(word).ok_or_else(|| {
        let keys: Vec<&str> = Preset::ALL.iter().map(|preset| preset.key()).collect();
        format!("Unknown studio preset '{word}'. Options: {}", keys.join(", "))
    })?;
    argv.remove(at);
    Ok(preset)
}

const CLASSIC_ONLY: [&str; 7] = ["--quality", "--floor", "--light-top", "--light-bottom", "--light-side", "--light-camera", "--light-side-elevation"];

pub fn run(argv: &[String]) -> Outcome {
    let mut argv = argv.to_vec();
    let preset = match take_preset(&mut argv) {
        Ok(preset) => preset,
        Err(message) => return Outcome::failed(ERR_ARGS, message),
    };
    let missing = match argv.iter().position(|word| word == "--no-synth") {
        Some(at) => {
            argv.remove(at);
            MissingModels::Installed
        }
        None => MissingModels::Synthesized,
    };
    let ignored: Vec<&str> = CLASSIC_ONLY.into_iter().filter(|flag| argv.iter().any(|word| word == flag)).collect();
    let turntable = match take_value(&mut argv, "--turntable") {
        Ok(None) => None,
        Ok(Some(frames)) => match frames.parse::<u32>() {
            Ok(frames) if (2..=1440).contains(&frames) => Some(frames),
            _ => return Outcome::failed(ERR_ARGS, format!("--turntable takes a frame count from 2 to 1440, not '{frames}'")),
        },
        Err(message) => return Outcome::failed(ERR_ARGS, message),
    };
    let bench = match take_value(&mut argv, "--bench") {
        Ok(None) => None,
        Ok(Some(frames)) => match frames.parse::<u32>() {
            Ok(frames) if (1..=10_000).contains(&frames) => Some(frames),
            _ => return Outcome::failed(ERR_ARGS, format!("--bench takes a frame count from 1 to 10000, not '{frames}'")),
        },
        Err(message) => return Outcome::failed(ERR_ARGS, message),
    };
    if !argv.iter().any(|word| word == "--preset") {
        argv.extend(["--preset".to_owned(), FOLLOW_PCB.to_owned()]);
    }
    let (outcome, job) = execute_to_job(&argv);
    let Some(Job::PcbRender(job)) = job else { return outcome };
    let mut reporter = Reporter::default();
    let code = render(&job, preset, missing, turntable, bench, &mut reporter);
    let mut out = Outcome { code, ..Outcome::default() };
    if !ignored.is_empty() {
        out.stderr.push_str(&format!("Ignored with --studio, which has its own lighting and quality: {}\n", ignored.join(", ")));
    }
    for (severity, message) in reporter.messages {
        let target = if severity == Severity::Error { &mut out.stderr } else { &mut out.stdout };
        target.push_str(&message);
        target.push('\n');
    }
    out
}

fn frame_path(path: &Path, frame: u32) -> PathBuf {
    let stem = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    path.with_file_name(format!("{stem}-{frame:04}.png"))
}

fn render(job: &PcbRender, preset: Preset, missing: MissingModels, turntable: Option<u32>, bench: Option<u32>, reporter: &mut Reporter) -> i32 {
    if job.width <= 0 || job.height <= 0 || job.width > 7680 || job.height > 4320 {
        reporter.report("Image size must be from 1x1 to 7680x4320", Severity::Error);
        return ERR_ARGS;
    }
    let size = (job.width as u32, job.height as u32);
    let out_path = PathBuf::from(full_output_path(&job.base));
    let Some((board, board_file)) = get_board(&job.filename, reporter) else { return 3 };
    let backdrop = if job.bg_style == RenderBackground::Transparent { Backdrop::Clear } else { Backdrop::Studio };
    let written = with_scene(job, &board, &board_file, missing, reporter, |adapter, scene, camera| {
        let started = Instant::now();
        let studio_scene = StudioScene::new(adapter, scene, None);
        let scene_seconds = started.elapsed().as_secs_f64();
        let (vertices, indices) = model_arrays(scene);
        let mut headless = StudioHeadless::new(&studio_scene, ModelArrays { vertices: &vertices, indices: &indices }, size);
        let mut lines = vec![format!(
            "Studio scene {:.0} ms, surface {}x{} px, {} shapes, {} board triangles, bake {:.0} ms",
            scene_seconds * 1000.0,
            studio_scene.surface_size[0],
            studio_scene.surface_size[1],
            studio_scene.shape_count(),
            (studio_scene.board.len() + studio_scene.metal.len()) / 3,
            headless.bake_seconds() * 1000.0
        )];
        if let Some(frames) = bench {
            let view = View { camera, preset, key: place_key(adapter, &studio_scene, &[]), backdrop, selection: [0.0; 3] };
            let ms = headless.bench(&studio_scene, &view, &|| instances(adapter, &studio_scene, &[]), frames);
            lines.push(format!("Frame time over {frames} frames submitted back to back: {ms:.2} ms ({:.0} fps)", 1000.0 / ms));
        }
        let frames = turntable.unwrap_or(1);
        if turntable.is_some() {
            *camera = turntable_camera(camera.clone(), studio_scene.bounds_min, studio_scene.bounds_max, frames);
        }
        let mut paths = Vec::new();
        let mut times = Vec::new();
        for frame in 0..frames {
            if frame > 0 {
                camera.rotate_z(std::f32::consts::TAU / frames as f32);
            }
            let view = View { camera, preset, key: place_key(adapter, &studio_scene, &[]), backdrop, selection: [0.0; 3] };
            let drawn = Instant::now();
            headless.draw(&studio_scene, &view, &|| instances(adapter, &studio_scene, &[]));
            let spent = drawn.elapsed().as_secs_f64() * 1000.0;
            let rgba = headless.rgba();
            if frame == 0 {
                lines.push(format!("First frame {spent:.0} ms"));
            } else {
                times.push(spent);
            }
            let path = if turntable.is_some() { frame_path(&out_path, frame + 1) } else { out_path.clone() };
            if kelvin_engine::atomic_file::write(&path, &encode_png(&rgba, size)).is_err() {
                return (lines, Err(path));
            }
            paths.push(path);
        }
        if !times.is_empty() {
            times.sort_by(f64::total_cmp);
            let mean = times.iter().sum::<f64>() / times.len() as f64;
            let p95 = times[(times.len() * 95 / 100).min(times.len() - 1)];
            lines.push(format!("Frames 2 to {frames}: mean {mean:.1} ms, p95 {p95:.1} ms, max {:.1} ms", times[times.len() - 1]));
        }
        (lines, Ok(paths))
    });
    let Some((lines, written)) = written else { return 3 };
    for line in lines {
        reporter.report(line, Severity::Info);
    }
    let paths = match written {
        Ok(paths) => paths,
        Err(path) => {
            reporter.report(format!("Could not write {}", path.display()), Severity::Error);
            return 5;
        }
    };
    if turntable.is_some() {
        reporter.report(format!("Wrote {} frames: {} to {}", paths.len(), paths[0].display(), paths[paths.len() - 1].display()), Severity::Info);
        match encode_mp4(&out_path) {
            Some(mp4) => reporter.report(format!("Wrote {}", mp4.display()), Severity::Info),
            None => reporter.report("ffmpeg is not on the PATH: no MP4, the PNG frames are written", Severity::Info),
        }
    } else {
        reporter.report(format!("Wrote {}", out_path.display()), Severity::Info);
    }
    0
}

pub fn encode_mp4(first_frame_base: &Path) -> Option<PathBuf> {
    let stem = first_frame_base.file_stem()?.to_string_lossy().into_owned();
    let pattern = first_frame_base.with_file_name(format!("{stem}-%04d.png"));
    let mp4 = first_frame_base.with_extension("mp4");
    let status = std::process::Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-framerate", "30", "-i"])
        .arg(&pattern)
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "16", "-vf", "pad=ceil(iw/2)*2:ceil(ih/2)*2"])
        .arg(&mp4)
        .status()
        .ok()?;
    status.success().then_some(mp4)
}

#[cfg(test)]
mod tests {
    use super::take_preset;
    use kelvin_render::model3d::pbr::Preset;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    #[test]
    fn studio_takes_an_optional_preset() {
        let mut argv = args(&["kelvin", "pcb", "render", "--studio", "board.kicad_pcb"]);
        assert_eq!(take_preset(&mut argv), Ok(Preset::Porcelain));
        assert_eq!(argv, args(&["kelvin", "pcb", "render", "board.kicad_pcb"]));
        let mut argv = args(&["kelvin", "pcb", "render", "board.kicad_pcb", "--studio"]);
        assert_eq!(take_preset(&mut argv), Ok(Preset::Porcelain));
        let mut argv = args(&["kelvin", "pcb", "render", "--studio", "dark", "-o", "x.png", "b.kicad_pcb"]);
        assert_eq!(take_preset(&mut argv), Ok(Preset::DarkLab));
        assert_eq!(argv, args(&["kelvin", "pcb", "render", "-o", "x.png", "b.kicad_pcb"]));
        assert!(take_preset(&mut args(&["kelvin", "pcb", "render", "--studio", "neon", "b.kicad_pcb"])).is_err());
    }
}
