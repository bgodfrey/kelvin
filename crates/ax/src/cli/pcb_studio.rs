use std::path::{Path, PathBuf};
use std::time::Instant;

use kelvin_engine::jobs::{Job, PcbRender, RenderBackground};
use kelvin_engine::pcb::export::jobs::{full_output_path, get_board};
use kelvin_engine::pcb::export::{Reporter, Severity};
use kelvin_engine::pcb::model3d::viewer::board_adapter::FOLLOW_PCB;
use kelvin_render::model3d::pbr::scene::model_arrays;
use kelvin_render::export::Composition;
use kelvin_render::model3d::pbr::{instances, place_key, Backdrop, ModelArrays, Preset, StudioHeadless, StudioScene, View, PHOTO_SAMPLES};
use kelvin_render::model3d::pbr::Effects;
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
    let manual = argv.iter().any(|arg| matches!(arg.split('=').next(), Some("--side" | "--rotate" | "--pivot" | "--pan" | "--zoom" | "--perspective")));
    let reference = match take_value(&mut argv, "--reference") {
        Ok(name) => name,
        Err(message) => return Outcome::failed(ERR_ARGS, message),
    };
    let paired = !manual && reference.is_none() && !argv.iter().any(|arg| matches!(arg.as_str(), "--shot" | "--bench" | "--turntable"));
    let composition = match take_value(&mut argv, "--shot") {
        Ok(None) if manual => None,
        Ok(Some(_)) if manual => return Outcome::failed(ERR_ARGS, "Choose either --shot or manual camera options"),
        Ok(None) if reference.is_some() => Some(Composition::Hero),
        Ok(None) if paired || argv.iter().any(|arg| arg == "--turntable") => Some(Composition::Product),
        Ok(None) => Some(Composition::for_preset(preset)),
        Ok(Some(name)) => match name.as_str() {
            "product" => Some(Composition::Product),
            "hero" => Some(Composition::Hero),
            "rim" => Some(Composition::Rim),
            "macro" => Some(Composition::Macro),
            "diagonal" => Some(Composition::Diagonal),
            "editorial" => Some(Composition::Editorial),
            _ => return Outcome::failed(ERR_ARGS, "Choose --shot product, hero, rim, macro, diagonal or editorial"),
        },
        Err(message) => return Outcome::failed(ERR_ARGS, message),
    };
    if reference.is_some() && (composition != Some(Composition::Hero) || argv.iter().any(|arg| arg == "--turntable")) {
        return Outcome::failed(ERR_ARGS, "--reference needs a hero still");
    }
    let fill = match take_value(&mut argv, "--fill") {
        Ok(None) => Composition::DEFAULT_FILL,
        Ok(Some(_)) if manual => return Outcome::failed(ERR_ARGS, "--fill needs an automatic camera"),
        Ok(Some(value)) => match value.parse::<u8>() {
            Ok(n @ 50..=95) => n,
            _ => return Outcome::failed(ERR_ARGS, "--fill takes a percentage from 50 to 95"),
        },
        Err(message) => return Outcome::failed(ERR_ARGS, message),
    };
    let samples = match take_value(&mut argv, "--samples") {
        Ok(None) => PHOTO_SAMPLES,
        Ok(Some(value)) => match value.parse::<u32>() {
            Ok(n @ 1..=4096) => n,
            _ => return Outcome::failed(ERR_ARGS, "--samples takes a number from 1 to 4096"),
        },
        Err(message) => return Outcome::failed(ERR_ARGS, message),
    };
    if argv.iter().any(|word| word == "--synth") && argv.iter().any(|word| word == "--no-synth") {
        return Outcome::failed(ERR_ARGS, "Choose either --synth or --no-synth");
    }
    let missing = if argv.iter().any(|word| word == "--synth") { MissingModels::Synthesized } else { MissingModels::Installed };
    let black_mask = match take_value(&mut argv, "--finish") {
        Ok(None) => false,
        Ok(Some(name)) if name == "as-built" || name == "black" => name == "black",
        _ => return Outcome::failed(ERR_ARGS, "--finish takes as-built or black"),
    };
    let glow = match (argv.iter().any(|s| s == "--glow"), argv.iter().any(|s| s == "--no-glow")) {
        (true, true) => return Outcome::failed(ERR_ARGS, "Choose either --glow or --no-glow"),
        (false, false) => None,
        (on, _) => Some(on),
    };
    if glow.is_some() && !paired && composition != Some(Composition::Hero) {
        return Outcome::failed(ERR_ARGS, "Glow needs a Hero still");
    }
    let effects = Effects { black_mask, glow };
    let dress_parts = !argv.iter().any(|arg| matches!(arg.as_str(), "--no-dress-parts" | "--no-chip-names"));
    argv.retain(|arg| !matches!(arg.as_str(), "--no-dress-parts" | "--no-chip-names" | "--glow" | "--no-glow" | "--no-synth" | "--synth"));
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
        if !argv.iter().any(|word| word == "--use-board-stackup-colors") {
            argv.push("--use-board-stackup-colors".to_owned());
        }
    }
    let (outcome, job) = execute_to_job(&argv);
    let Some(Job::PcbRender(job)) = job else { return outcome };
    let mut reporter = Reporter::default();
    let code = render(&job, preset, missing, composition, paired, reference.as_deref(), fill, turntable, bench, samples, dress_parts, effects, &mut reporter);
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

fn render(job: &PcbRender, preset: Preset, missing: MissingModels, composition: Option<Composition>, paired: bool, reference: Option<&str>, fill: u8, turntable: Option<u32>, bench: Option<u32>, samples: u32, dress_parts: bool, effects: Effects, reporter: &mut Reporter) -> i32 {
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
        let placed = instances(adapter, &studio_scene, &[]);
        let requested = adapter.board.footprints.iter()
            .filter(|fp| adapter.is_footprint_shown(fp))
            .flat_map(|fp| &fp.models)
            .filter(|m| m.show && !m.filename.is_empty() && m.opacity > f64::from(f32::EPSILON))
            .count();
        if let Some(shot) = composition && let Err(reason) = shot.compose(camera, &studio_scene, &placed, fill, reference) {
            return (Vec::new(), Err(reason));
        }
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
        lines.push(format!("Placed {} of {requested} visible 3D models", placed.data.len()));
        if let Some(frames) = bench {
            let view = View { camera, effects, preset, key: place_key(adapter, &studio_scene, &[]), backdrop, selection: [0.0; 3] };
            let ms = headless.bench(&studio_scene, &view, &|| instances(adapter, &studio_scene, &[]), frames);
            lines.push(format!("Frame time over {frames} frames submitted back to back: {ms:.2} ms ({:.0} fps)", 1000.0 / ms));
        }
        let frames = turntable.unwrap_or(if paired { 2 } else { 1 });
        let hero = out_path.with_file_name(format!("{}-hero.png", out_path.file_stem().unwrap_or_default().to_string_lossy()));
        if paired && hero.exists() {
            return (lines, Err(format!("{} already exists. Choose a new output name or a single --shot.", hero.display())));
        }
        if turntable.is_some() {
            *camera = turntable_camera(camera.clone(), placed.bounds_min, placed.bounds_max, frames);
        }
        let mut paths = Vec::new();
        let mut times = Vec::new();
        let mut photo = if bench.is_none() {
            let arrays = ModelArrays { vertices: &vertices, indices: &indices };
            match headless.photographer(&studio_scene, arrays, &placed, place_key(adapter, &studio_scene, &[]).layers, dress_parts && turntable.is_none()) {
                Ok(photo) => {
                    let traversal = if photo.ray_queries() { "ray queries" } else { "compute BVH" };
                    lines.push(format!("Studio photo: {samples} samples, {traversal}"));
                    Some(photo)
                }
                Err(reason) => return (lines, Err(reason)),
            }
        } else {
            None
        };
        for frame in 0..frames {
            let second = paired && frame == 1;
            if second {
                if let Err(reason) = Composition::Hero.compose(camera, &studio_scene, &placed, fill, None) {
                    return (lines, Err(reason));
                }
            } else if frame > 0 {
                camera.rotate_z(std::f32::consts::TAU / frames as f32);
            }
            let view = View { camera, effects, preset, key: place_key(adapter, &studio_scene, &[]), backdrop, selection: [0.0; 3] };
            let drawn = Instant::now();
            let rgba = if let Some(photo) = &mut photo {
                let mut last = 0;
                photo.picture(&view, if second { Some(Composition::Hero) } else { composition }, samples, |fraction| {
                    let percent = (fraction * 100.0) as u32;
                    if percent >= last + 10 {
                        eprintln!("Studio {}/{}: {percent}%", frame + 1, frames);
                        last = percent;
                    }
                    true
                }).expect("uninterrupted exposure")
            } else {
                headless.draw(&studio_scene, &view, &|| placed.clone());
                headless.rgba()
            };
            let spent = drawn.elapsed().as_secs_f64() * 1000.0;
            if frame == 0 {
                lines.push(format!("First frame {spent:.0} ms"));
            } else {
                times.push(spent);
            }
            let path = if second { hero.clone() } else if turntable.is_some() { frame_path(&out_path, frame + 1) } else { out_path.clone() };
            let png = effects.png(&rgba, size);
            let failed = if second {
                use std::io::Write;
                std::fs::File::create_new(&path).and_then(|mut f| f.write_all(&png)).is_err()
            } else { kelvin_engine::atomic_file::write(&path, &png).is_err() };
            if failed {
                return (lines, Err(format!("Could not write {}", path.display())));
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
        Err(reason) => {
            reporter.report(reason, Severity::Error);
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
        for path in paths { reporter.report(format!("Wrote {}", path.display()), Severity::Info); }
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
        assert_eq!(take_preset(&mut argv), Ok(Preset::Auto));
        assert_eq!(argv, args(&["kelvin", "pcb", "render", "board.kicad_pcb"]));
        let mut argv = args(&["kelvin", "pcb", "render", "board.kicad_pcb", "--studio"]);
        assert_eq!(take_preset(&mut argv), Ok(Preset::Auto));
        let mut argv = args(&["kelvin", "pcb", "render", "--studio", "dark", "-o", "x.png", "b.kicad_pcb"]);
        assert_eq!(take_preset(&mut argv), Ok(Preset::DarkLab));
        assert_eq!(argv, args(&["kelvin", "pcb", "render", "-o", "x.png", "b.kicad_pcb"]));
        assert!(take_preset(&mut args(&["kelvin", "pcb", "render", "--studio", "neon", "b.kicad_pcb"])).is_err());
    }
}
