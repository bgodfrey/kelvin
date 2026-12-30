use std::path::{Path, PathBuf};

use kelvin_engine::gerber::{self, Viewport};
use kelvin_render::gerber::{DisplayOptions, Look, build};
use kelvin_render::{Camera, render_rgba};

const LONG_SIDE: f64 = 3000.0;

fn plot_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    files.retain(|p| p.is_file() && p.extension().is_some_and(|e| e != "gbrjob" && e != "done"));
    files.sort();
    files
}

struct Count {
    pixels: u64,
    reference: u64,
    differ: u64,
    far: u64,
}

fn compare(path: &Path, png: Option<&Path>) -> Option<Count> {
    let (_, image) = gerber::read_file(path).ok()?;
    let reference = image.scene();
    let bounds = reference.bounds();
    if bounds.is_empty() {
        return None;
    }
    let pitch = ((bounds.max_x - bounds.min_x).max(bounds.max_y - bounds.min_y) / LONG_SIDE).max(1.0);
    let view = Viewport::covering(&bounds, pitch);
    let bitmap = reference.render(&view);
    let (scene_image, size) = (&image, (view.width, view.height));
    let (mut scene, drawn) = build(&[scene_image], [0.0; 3], &DisplayOptions::default());
    drawn.show(&mut scene, &Look { colors: &[[1.0; 3]], opacity: 1.0, visible: &[true], diff: &[false], order: &[0], ghost: None, dcodes: None, page: &[] });
    let camera = Camera { center: [view.origin_x + f64::from(size.0) * pitch / 2.0, view.origin_y + f64::from(size.1) * pitch / 2.0], pixels_per_nm: 1.0 / pitch, rotation_deg: 0.0 };
    let rgba = render_rgba(&scene, &camera, size);
    let gpu = |x: u32, y: u32| rgba[((y * size.0 + x) * 4) as usize] >= 128;
    let cpu = |x: i64, y: i64| x >= 0 && y >= 0 && x < i64::from(size.0) && y < i64::from(size.1) && bitmap.get(x as u32, y as u32);
    let mut count = Count { pixels: u64::from(size.0) * u64::from(size.1), reference: 0, differ: 0, far: 0 };
    let mut diff = vec![0u8; (size.0 * size.1) as usize];
    for y in 0..size.1 {
        for x in 0..size.0 {
            let want = cpu(i64::from(x), i64::from(y));
            count.reference += u64::from(want);
            if gpu(x, y) == want {
                continue;
            }
            count.differ += 1;
            let near_edge = (-1..=1).any(|dy| (-1..=1).any(|dx| cpu(i64::from(x) + dx, i64::from(y) + dy) != want));
            diff[(y * size.0 + x) as usize] = if near_edge { 100 } else { 255 };
            if !near_edge {
                count.far += 1;
            }
        }
    }
    if let Some(png) = png.filter(|_| count.far > 0) {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, size.0, size.1);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().and_then(|mut w| w.write_image_data(&diff)).ok()?;
        std::fs::write(png, out).ok()?;
    }
    Some(count)
}

fn main() {
    let args: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    let (out, dirs) = args.split_first().expect("usage: gerber_gate OUT_DIR SET_DIR...");
    std::fs::create_dir_all(out).expect("output directory");
    let mut failed = 0;
    for dir in dirs {
        let set = dir.display().to_string().replace([':', '/', '\\'], "_");
        let (mut files, mut differ, mut far) = (0, 0u64, 0u64);
        for file in plot_files(dir) {
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            let Some(c) = compare(&file, Some(&out.join(format!("{set}-{name}.png")))) else { continue };
            files += 1;
            differ += c.differ;
            far += c.far;
            if c.far > 0 {
                failed += 1;
                println!("  FAIL {name}: {} px, {} set, {} differ, {} more than 1 px from an edge", c.pixels, c.reference, c.differ, c.far);
            }
        }
        println!("{}: {files} files, {differ} pixels differ at edges, {far} pixels differ more than 1 px from an edge", dir.display());
    }
    println!("{failed} files fail");
    std::process::exit(i32::from(failed > 0));
}
