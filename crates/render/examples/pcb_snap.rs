use std::collections::HashSet;
use std::time::Instant;

use kelvin_engine::geom::V2;
use kelvin_engine::pcb::layer::{Lset, PcbLayerId};
use kelvin_engine::settings::layer_ids::*;
use kelvin_render::pcb::paint::board_outline_loops;
use kelvin_render::pcb::{BoardScene, HighContrastMode, Inputs, Palette, ViewOptions, ZoneDisplayMode};
use kelvin_render::{render_png, render_png_moves, render_rgba, Camera, LayerStyle};

const TILE_FINE_PX: u32 = 4096;

const USAGE: &str = "usage: pcb_snap <board.kicad_pcb> <out.png> [--size WxH] [--scale N] [--palette kelvin|porcelain|kicad|classic] [--track-opacity F (0 to 1)] \
[--layers L1,L2,..] [--hide-elements id,..] [--active LAYER] [--contrast normal|dimmed|hidden] [--flip] \
[--zones filled|outline|fracture|triangulation] [--view x0,y0,x1,y1 (mm)] [--plot] [--holes] [--mono] [--margin PX] [--pitch UM] [--supersample N] [--pans dx,dy;dx,dy;.. (draw the view, then one frame for each camera move in pixels)] [--redraw-all (draw each of those frames whole)] [--zooms f;f;.. (one frame for each zoom by f about the centre)] [--split-ms MS (spread a full draw over frames as if it cost MS)] [--rest (draw the last view until nothing is pending)] [--last (draw only the last view, in one fresh frame)] [--select x0,y0,x1,y1 (mm; highlight the shapes in the box after the first frame)] [--move dx,dy (mm; move the shapes of the box after the first frame)] [--dim (dim the shapes that are not highlighted)] [--keep x0,y0,x1,y1 (mm; highlight the shapes in the box from the start)] [--first (the selection also turns dimming on, as a first selection)] [--edit-at N (the frame of the edit; 1 when not given)] [--clear (the shapes of --select start highlighted and dimmed, and the edit clears both, as a deselection)]";

fn layer(name: &str) -> PcbLayerId {
    PcbLayerId::name_to_layer(name).unwrap_or_else(|| panic!("unknown layer {name}"))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }
    let (input, output) = (&args[0], &args[1]);
    let mut size = (1600u32, 1200u32);
    let mut scale = 1u32;
    let mut view = ViewOptions::default();
    let mut box_mm: Option<[f64; 4]> = None;
    let mut margin = 24.0;
    let mut plot = false;
    let mut mono = false;
    let mut holes = false;
    let mut pitch_um: Option<f64> = None;
    let mut supersample = 1u32;
    let mut pans: Vec<[f64; 2]> = Vec::new();
    let mut redraw_all = false;
    let mut zooms: Vec<f64> = Vec::new();
    let mut split_ms: Option<f32> = None;
    let mut rest = false;
    let mut last = false;
    let mut select: Option<[f64; 4]> = None;
    let mut shift: Option<V2> = None;
    let mut dim = false;
    let mut toggle: Option<bool> = None;
    let mut edit_at = 1usize;
    let mut keep: Option<[f64; 4]> = None;
    let mut i = 2;
    while i < args.len() {
        let value = args.get(i + 1).cloned().unwrap_or_default();
        match args[i].as_str() {
            "--size" => {
                let (w, h) = value.split_once('x').expect("--size WxH");
                size = (w.parse().expect("width"), h.parse().expect("height"));
            }
            "--scale" => scale = value.parse().expect("--scale N"),
            "--palette" => {
                view.palette = match value.as_str() {
                    "kicad" => Palette::KiCad,
                    "classic" => Palette::KiCadClassic,
                    "porcelain" => Palette::Porcelain,
                    _ => Palette::Kelvin,
                }
            }
            "--track-opacity" => view.opacity.track = value.parse().expect("--track-opacity F"),
            "--layers" => view.visibility.layers = Lset::of(&value.split(',').map(layer).collect::<Vec<_>>()),
            "--hide-elements" => view.visibility.hidden_elements.extend(value.split(',').map(|v| v.parse::<i32>().expect("element id"))),
            "--active" => view.active_layer = layer(&value).0,
            "--contrast" => {
                view.high_contrast = match value.as_str() {
                    "dimmed" => HighContrastMode::Dimmed,
                    "hidden" => HighContrastMode::Hidden,
                    _ => HighContrastMode::Normal,
                }
            }
            "--zones" => {
                view.display.zone_display = match value.as_str() {
                    "outline" => ZoneDisplayMode::ShowZoneOutline,
                    "fracture" => ZoneDisplayMode::ShowFractureBorders,
                    "triangulation" => ZoneDisplayMode::ShowTriangulation,
                    _ => ZoneDisplayMode::ShowFilled,
                }
            }
            "--view" => {
                let v: Vec<f64> = value.split(',').map(|s| s.parse().expect("--view number")).collect();
                box_mm = Some([v[0], v[1], v[2], v[3]]);
            }
            "--margin" => margin = value.parse().expect("--margin PX"),
            "--pitch" => pitch_um = Some(value.parse().expect("--pitch UM")),
            "--supersample" => supersample = value.parse().expect("--supersample N"),
            "--pans" => {
                pans = value
                    .split(';')
                    .map(|pan| {
                        let (x, y) = pan.split_once(',').expect("--pans dx,dy;..");
                        [x.parse().expect("pan dx"), y.parse().expect("pan dy")]
                    })
                    .collect()
            }
            "--zooms" => zooms = value.split(';').map(|f| f.parse().expect("--zooms f;f;..")).collect(),
            "--split-ms" => split_ms = Some(value.parse().expect("--split-ms MS")),
            "--select" => {
                let v: Vec<f64> = value.split(',').map(|s| s.parse().expect("--select number")).collect();
                select = Some([v[0], v[1], v[2], v[3]]);
            }
            "--move" => {
                let (x, y) = value.split_once(',').expect("--move dx,dy");
                let mm = |v: &str| (v.parse::<f64>().expect("--move number") * 1e6).round() as i32;
                shift = Some(V2::new(mm(x), mm(y)));
            }
            "--dim" => {
                dim = true;
                i -= 1;
            }
            "--edit-at" => edit_at = value.parse().expect("--edit-at N"),
            "--first" => {
                toggle = Some(true);
                i -= 1;
            }
            "--clear" => {
                toggle = Some(false);
                i -= 1;
            }
            "--keep" => {
                let v: Vec<f64> = value.split(',').map(|s| s.parse().expect("--keep number")).collect();
                keep = Some([v[0], v[1], v[2], v[3]]);
            }
            "--last" => {
                last = true;
                i -= 1;
            }
            "--rest" => {
                rest = true;
                i -= 1;
            }
            "--redraw-all" => {
                redraw_all = true;
                i -= 1;
            }
            "--flip" => {
                view.flipped = true;
                i -= 1;
            }
            "--plot" => {
                plot = true;
                i -= 1;
            }
            "--mono" => {
                mono = true;
                i -= 1;
            }
            "--holes" => {
                holes = true;
                i -= 1;
            }
            other => panic!("unknown option {other}\n{USAGE}"),
        }
        i += 2;
    }
    if plot {
        view.visibility.hidden_elements.extend(plot_hidden_elements());
        if !holes {
            view.visibility.hidden_elements.extend(HOLE_LAYERS);
        }
        view.display.net_names = 0;
        view.display.pad_numbers = false;
        view.display.pad_clearance = false;
        view.display.printing = true;
        view.display.plotting = true;
    }
    let size = (size.0 * scale, size.1 * scale);
    let t0 = Instant::now();
    let text = std::fs::read_to_string(input).expect("read board");
    let mut board = kelvin_engine::pcb::parse_board(&text).expect("parse board");
    let t_parse = t0.elapsed();
    let connectivity = kelvin_engine::pcb::connectivity::build_connectivity(&mut board);
    let inputs = Inputs::from_connectivity(&board, &connectivity);
    let flipped = view.flipped;
    let flip = move |p: V2| if flipped { V2::new(-p.x, p.y) } else { p };
    let (lo, hi) = match box_mm {
        Some([x0, y0, x1, y1]) => {
            let mm = |v: f64| (v * 1e6).round() as i32;
            let (a, b) = (flip(V2::new(mm(x0), mm(y0))), flip(V2::new(mm(x1), mm(y1))));
            (V2::new(a.x.min(b.x), a.y.min(b.y)), V2::new(a.x.max(b.x), a.y.max(b.y)))
        }
        None => {
            let pts: Vec<V2> = board_outline_loops(&board, board.design.max_error).into_iter().flatten().map(flip).collect();
            if pts.is_empty() {
                let probe = BoardScene::build(&board, &inputs, view.clone(), 1e-5);
                probe.bounds().expect("board has items")
            } else {
                let lo = pts.iter().fold(V2::new(i32::MAX, i32::MAX), |m, p| V2::new(m.x.min(p.x), m.y.min(p.y)));
                let hi = pts.iter().fold(V2::new(i32::MIN, i32::MIN), |m, p| V2::new(m.x.max(p.x), m.y.max(p.y)));
                (lo, hi)
            }
        }
    };
    let mut coarsened = false;
    let (lo, hi, size, margin) = match pitch_um {
        None => (lo, hi, size, margin * f64::from(scale)),
        Some(um) => {
            let span = f64::from((hi.x - lo.x).max(hi.y - lo.y));
            let pitch = (um * 1e3).max((span / 6000.0).ceil());
            coarsened = pitch > um * 1e3;
            let pad = (margin * pitch).round() as i32;
            let cells = |d: i32| (f64::from(d + 2 * pad) / pitch).ceil();
            let (w, h) = (cells(hi.x - lo.x), cells(hi.y - lo.y));
            let lo = lo - V2::new(pad, pad);
            let hi = lo + V2::new((w * pitch) as i32, (h * pitch) as i32);
            (lo, hi, (w as u32, h as u32), 0.0)
        }
    };
    let camera = Camera::fit(lo, hi, size, margin);
    let factor = if coarsened { supersample.max(1) } else { 1 };
    let t1 = Instant::now();
    let mut scene = BoardScene::build(&board, &inputs, view, camera.pixels_per_nm * f64::from(factor));
    if mono {
        for (_, _, id) in scene.layers().collect::<Vec<_>>() {
            let visible = scene.scene.layer_style(id).visible;
            scene.scene.set_layer_style(id, LayerStyle { color: [1.0; 3], opacity: 1.0, visible });
        }
        scene.scene.background = [0.0; 3];
    }
    if plot {
        scene.scene.min_line_px = 0.0;
    }
    let t_build = t1.elapsed();
    let t2 = Instant::now();
    let pick = |area: Option<[f64; 4]>| -> Vec<kelvin_render::Handle> { area.map_or(Vec::new(), |[x0, y0, x1, y1]| {
        let mm = |v: f64| (v * 1e6).round() as i32;
        let (a, b) = (flip(V2::new(mm(x0), mm(y0))), flip(V2::new(mm(x1), mm(y1))));
        let (lo, hi) = (V2::new(a.x.min(b.x), a.y.min(b.y)), V2::new(a.x.max(b.x), a.y.max(b.y)));
        let inside = |h: &kelvin_render::Handle| scene.scene.bounds(*h).is_some_and(|(a, b)| a.x >= lo.x && a.y >= lo.y && b.x <= hi.x && b.y <= hi.y);
        scene.scene.query(lo, hi).into_iter().filter(inside).collect()
    }) };
    let picked = pick(select);
    for h in pick(keep) {
        scene.scene.set_emphasis(h, kelvin_render::Emphasis::Highlight);
    }
    scene.scene.dim_normal = dim || toggle == Some(false);
    if toggle == Some(false) {
        for &h in &picked {
            scene.scene.set_emphasis(h, kelvin_render::Emphasis::Highlight);
        }
    }
    let mut edit = |frame: usize, s: &mut kelvin_render::Scene| {
        if frame != edit_at {
            return;
        }
        if let Some(on) = toggle {
            s.dim_normal = on;
        }
        let emphasis = if toggle == Some(false) { kelvin_render::Emphasis::Normal } else { kelvin_render::Emphasis::Highlight };
        match shift {
            Some(by) => s.translate_all(&picked, by),
            None => picked.iter().for_each(|&h| s.set_emphasis(h, emphasis)),
        }
    };
    if last && select.is_some() {
        edit(edit_at, &mut scene.scene);
    }
    let png = if !pans.is_empty() || !zooms.is_empty() || (select.is_some() && !last) {
        let half = [f64::from(size.0) / 2.0, f64::from(size.1) / 2.0];
        let cameras: Vec<Camera> = std::iter::once(camera)
            .chain(pans.iter().scan(camera, |at, pan| {
                at.center = [at.center[0] + pan[0] / at.pixels_per_nm, at.center[1] + pan[1] / at.pixels_per_nm];
                Some(*at)
            }))
            .chain(zooms.iter().scan(camera, |at, &f| {
                at.zoom_about([half[0] + 37.0, half[1] - 23.0], size, f);
                Some(*at)
            }))
            .collect();
        if last {
            render_png(&scene.scene, cameras.last().expect("one camera or more"), size)
        } else {
            let cameras = if cameras.len() == 1 { vec![camera, camera] } else { cameras };
            render_png_moves(&mut scene.scene, &cameras, size, redraw_all, split_ms, rest, &mut edit)
        }
    } else if select.is_some() {
        render_png(&scene.scene, &camera, size)
    } else if factor > 1 {
        supersampled_png(&scene.scene, &camera, size, factor)
    } else {
        render_png(&scene.scene, &camera, size)
    };
    let t_render = t2.elapsed();
    std::fs::write(output, png).expect("write png");
    eprintln!(
        "{output}: {}x{} view ({:.6},{:.6})-({:.6},{:.6}) mm, parse {:.0} ms, build {:.0} ms, render {:.0} ms, {} layers, {} primitives",
        size.0,
        size.1,
        f64::from(lo.x) / 1e6,
        f64::from(lo.y) / 1e6,
        f64::from(hi.x) / 1e6,
        f64::from(hi.y) / 1e6,
        t_parse.as_secs_f64() * 1e3,
        t_build.as_secs_f64() * 1e3,
        t_render.as_secs_f64() * 1e3,
        scene.scene.layer_count(),
        scene.scene.primitive_count()
    );
}

fn supersampled_png(scene: &kelvin_render::Scene, camera: &Camera, size: (u32, u32), factor: u32) -> Vec<u8> {
    let (width, height) = (size.0 as usize, size.1 as usize);
    let fine = Camera { center: camera.center, pixels_per_nm: camera.pixels_per_nm * f64::from(factor), rotation_deg: 0.0 };
    let tile = (TILE_FINE_PX / factor) as usize;
    let mut sum = vec![0u32; width * height * 4];
    let f = factor as usize;
    for y0 in (0..height).step_by(tile) {
        for x0 in (0..width).step_by(tile) {
            let (tw, th) = (tile.min(width - x0), tile.min(height - y0));
            let at = |origin: usize, extent: usize, whole: usize, centre: f64| centre + ((origin * f + extent * f / 2) as f64 - (whole * f / 2) as f64) / fine.pixels_per_nm;
            let tile_camera = Camera { center: [at(x0, tw, width, fine.center[0]), at(y0, th, height, fine.center[1])], pixels_per_nm: fine.pixels_per_nm, rotation_deg: 0.0 };
            let rgba = render_rgba(scene, &tile_camera, ((tw * f) as u32, (th * f) as u32));
            for fy in 0..th * f {
                for fx in 0..tw * f {
                    let (x, y) = (x0 + fx / f, y0 + fy / f);
                    for c in 0..4 {
                        sum[(y * width + x) * 4 + c] += u32::from(rgba[(fy * tw * f + fx) * 4 + c]);
                    }
                }
            }
        }
    }
    let divisor = factor * factor;
    let pixels: Vec<u8> = sum.iter().map(|v| ((v + divisor / 2) / divisor) as u8).collect();
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, size.0, size.1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("PNG header into memory");
    writer.write_image_data(&pixels).expect("PNG data into memory");
    writer.finish().expect("PNG end into memory");
    png
}

fn plot_hidden_elements() -> HashSet<i32> {
    HashSet::from([
        LAYER_ANCHOR,
        LAYER_LOCKED_ITEM_SHADOW,
        LAYER_PAD_NETNAMES,
        LAYER_VIA_NETNAMES,
        LAYER_PAD_FR_NETNAMES,
        LAYER_PAD_BK_NETNAMES,
        LAYER_BOARD_OUTLINE_AREA,
        LAYER_RATSNEST,
        LAYER_DRAWINGSHEET,
        LAYER_POINTS,
        LAYER_DRAW_BITMAPS,
        LAYER_NON_PLATEDHOLES,
        LAYER_PAD_HOLEWALLS,
        LAYER_VIA_HOLEWALLS,
    ])
}

const HOLE_LAYERS: [i32; 2] = [LAYER_PAD_PLATEDHOLES, LAYER_VIA_HOLES];
