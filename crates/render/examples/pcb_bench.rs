use std::time::Instant;

use kelvin_engine::geom::V2;
use kelvin_render::pcb::paint::board_outline_loops;
use kelvin_render::pcb::{footprint_items, BoardScene, Inputs, ItemId, ViewOptions};
use kelvin_render::{render_timings, Camera, Scene};

const USAGE: &str = "usage: pcb_bench <board.kicad_pcb> [--size WxH] [--frames N] [--zoom F (fit zoom times F, centred)] [--track-opacity F (0 to 1)] [--pan PX (camera moves by PX on every other frame; 0 draws a still view)] [--builds N] [--digest out.txt (write the scene digest and skip the GPU)] [--zoom-steps N (a zoom gesture of N frames, then the rest)] [--resize N (a resize of N frames, then the rest)] [--grow (with --resize: the window grows by 6 x 4 px each frame)] [--split (spread a full draw that is over the frame budget over frames)] [--select x0,y0,x1,y1 (mm; the shapes in the box are highlighted and normal on alternate frames)] [--move x0,y0,x1,y1 (mm; the shapes in the box move by 0.1 mm and back on alternate frames)] [--dim (dim the shapes that are not highlighted, as with a selection)] [--keep x0,y0,x1,y1 (mm; the shapes in the box stay highlighted, as an item selected before)] [--trace (print the GPU time of every frame)] [--first (with --select: dimming turns on and off with the selection, as a first selection and a deselection)] [--rebuild REF,dx,dy (mm; move footprint REF and the first track, then delete REF, and compare BoardScene::patched with a whole build: drawn digests and times, no GPU)] [--connect (with --digest: build without connectivity, then repaint the vias and pads whose flashing follows the connectivity marks, as the app's open does)]";

fn mm_box(value: &str) -> (V2, V2) {
    let v: Vec<i32> = value.split(',').map(|s| (s.parse::<f64>().expect("box number") * 1e6).round() as i32).collect();
    (V2::new(v[0].min(v[2]), v[1].min(v[3])), V2::new(v[0].max(v[2]), v[1].max(v[3])))
}

fn rebuild_bench(board: &kelvin_engine::pcb::board::Board, spec: &str, options: ViewOptions, zoom: f64, rounds: usize) {
    use kelvin_engine::core::pcb_item::{move_item, BoardItem};
    let parts: Vec<&str> = spec.split(',').collect();
    let mm = |v: &str| (v.parse::<f64>().expect("--rebuild number") * 1e6).round() as i32;
    let delta = V2::new(mm(parts[1]), mm(parts[2]));
    let plain = Inputs::default();
    let mut edited = board.clone();
    let f = edited.footprints.iter().position(|fp| fp.reference() == parts[0]).expect("--rebuild reference on the board");
    let mut moved = BoardItem::Footprint((*edited.footprints[f]).clone());
    move_item(&mut moved, delta);
    let BoardItem::Footprint(footprint) = moved else { unreachable!("a footprint stays a footprint") };
    edited.footprints[f] = footprint.into();
    let mut changed = vec![edited.footprints[f].uuid];
    if !edited.tracks.is_empty() {
        let mut track = BoardItem::Track(edited.tracks[0].clone());
        move_item(&mut track, delta);
        let BoardItem::Track(track) = track else { unreachable!("a track stays a track") };
        edited.tracks[0] = track;
        changed.push(edited.tracks[0].uuid());
    }
    let mut deleted = board.clone();
    deleted.footprints.remove(f);
    let removed = [board.footprints[f].uuid];
    let ms = |started: Instant| started.elapsed().as_secs_f64() * 1e3;
    let (mut wholes, mut moves, mut deletes) = (Vec::new(), Vec::new(), Vec::new());
    let (mut moved_equal, mut deleted_equal) = (true, true);
    let gone = BoardScene::build(&deleted, &plain, options.clone(), zoom).drawn_digest();
    for _ in 0..rounds {
        let old = BoardScene::build(board, &plain, options.clone(), zoom);
        let started = Instant::now();
        let whole = BoardScene::build(&edited, &plain, options.clone(), zoom);
        wholes.push(ms(started));
        let started = Instant::now();
        let patched = old.patched(board, &edited, &plain, options.clone(), zoom, &changed).unwrap_or_else(|_| panic!("the move is patched"));
        moves.push(ms(started));
        moved_equal &= patched.drawn_digest() == whole.drawn_digest();
        let old = BoardScene::build(board, &plain, options.clone(), zoom);
        let started = Instant::now();
        let patched = old.patched(board, &deleted, &plain, options.clone(), zoom, &removed).unwrap_or_else(|_| panic!("the delete is patched"));
        deletes.push(ms(started));
        deleted_equal &= patched.drawn_digest() == gone;
    }
    let restored: Vec<ItemId> = footprint_items(board, f).filter(|item| !matches!(item, ItemId::FpZone(..))).collect();
    let (mut shows, mut repaints, mut held_repaints) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..rounds {
        let mut shown = BoardScene::build(board, &plain, options.clone(), zoom);
        shown.scene.build_hit_index();
        let uploaded = shown.scene.clone();
        let mut thread = shown.clone().patched(board, &deleted, &plain, options.clone(), zoom, &removed).unwrap_or_else(|_| panic!("the delete is patched"));
        thread.scene.build_hit_index();
        thread.scene.share_with(&uploaded);
        drop(uploaded);
        let before = std::mem::replace(&mut shown.scene, Scene::new([0.0; 3]));
        thread.scene.inherit_upload(before);
        let started = Instant::now();
        thread.show_items(board, &plain, &restored);
        shows.push(ms(started));
        let mut ui = BoardScene::build(board, &plain, options.clone(), zoom);
        ui.scene.build_hit_index();
        let started = Instant::now();
        ui.update_items(&edited, &plain, &restored);
        repaints.push(ms(started));
        let held = ui.clone();
        let started = Instant::now();
        ui.update_items(board, &plain, &restored);
        held_repaints.push(ms(started));
        drop(held);
    }
    println!("undo of the delete of {}: show of {} items {:.1?} ms; repaint of the move {:.1?} ms, with a copy held by a thread {:.1?} ms", parts[0], restored.len(), shows, repaints, held_repaints);
    println!(
        "patch of {} footprints: move of {} and a track: drawn digest equal to a whole build {moved_equal}; delete of {}: equal {deleted_equal}; whole build {:.0?} ms, move patch {:.0?} ms, delete patch {:.0?} ms",
        board.footprints.len(),
        parts[0],
        parts[0],
        wholes,
        moves,
        deletes
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(input) = args.first() else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    let mut size = (1440u32, 900u32);
    let mut frames = 30usize;
    let mut zoom = 1.0f64;
    let mut build_count = 2usize;
    let mut digest_path: Option<String> = None;
    let mut pan = 1.0f64;
    let mut zoom_steps = 0usize;
    let mut resize = 0usize;
    let mut grow = false;
    let mut split = false;
    let mut select: Option<(V2, V2)> = None;
    let mut moved: Option<(V2, V2)> = None;
    let mut dim = false;
    let mut trace = false;
    let mut first = false;
    let mut keep: Option<(V2, V2)> = None;
    let mut rebuild: Option<String> = None;
    let mut connect = false;
    let mut track_opacity = 1.0f64;
    let mut i = 1;
    while i < args.len() {
        let value = args.get(i + 1).cloned().unwrap_or_default();
        match args[i].as_str() {
            "--size" => {
                let (w, h) = value.split_once('x').expect("--size WxH");
                size = (w.parse().expect("width"), h.parse().expect("height"));
            }
            "--frames" => frames = value.parse().expect("--frames N"),
            "--zoom" => zoom = value.parse().expect("--zoom F"),
            "--track-opacity" => track_opacity = value.parse().expect("--track-opacity F"),
            "--builds" => build_count = value.parse().expect("--builds N"),
            "--digest" => digest_path = Some(value),
            "--pan" => pan = value.parse().expect("--pan PX"),
            "--zoom-steps" => zoom_steps = value.parse().expect("--zoom-steps N"),
            "--resize" => resize = value.parse().expect("--resize N"),
            "--grow" => {
                grow = true;
                i -= 1;
            }
            "--split" => {
                split = true;
                i -= 1;
            }
            "--first" => {
                first = true;
                i -= 1;
            }
            "--trace" => {
                trace = true;
                i -= 1;
            }
            "--connect" => {
                connect = true;
                i -= 1;
            }
            "--dim" => {
                dim = true;
                i -= 1;
            }
            "--select" => select = Some(mm_box(&value)),
            "--move" => moved = Some(mm_box(&value)),
            "--keep" => keep = Some(mm_box(&value)),
            "--rebuild" => rebuild = Some(value),
            other => panic!("unknown option {other}\n{USAGE}"),
        }
        i += 2;
    }
    if digest_path.is_none() {
        println!("adapters: {}", kelvin_render::adapter_names().join("; "));
    }
    let started = Instant::now();
    let text = std::fs::read_to_string(input).expect("read board");
    let mut board = kelvin_engine::pcb::parse_board(&text).expect("parse board");
    let parse_ms = started.elapsed().as_secs_f64() * 1e3;
    let started = Instant::now();
    let connectivity = kelvin_engine::pcb::connectivity::build_connectivity(&mut board);
    let connectivity_ms = started.elapsed().as_secs_f64() * 1e3;
    let started = Instant::now();
    let inputs = Inputs::from_connectivity(&board, &connectivity);
    println!("inputs from connectivity: {:.1} ms, {} unconnected marks", started.elapsed().as_secs_f64() * 1e3, inputs.unconnected.len());
    let pts: Vec<V2> = board_outline_loops(&board, board.design.max_error).into_iter().flatten().collect();
    let lo = pts.iter().fold(V2::new(i32::MAX, i32::MAX), |m, p| V2::new(m.x.min(p.x), m.y.min(p.y)));
    let hi = pts.iter().fold(V2::new(i32::MIN, i32::MIN), |m, p| V2::new(m.x.max(p.x), m.y.max(p.y)));
    let mut camera = Camera::fit(lo, hi, size, 24.0);
    camera.pixels_per_nm *= zoom;
    let mut options = ViewOptions::default();
    options.opacity.track = track_opacity;
    if let Some(spec) = rebuild {
        rebuild_bench(&board, &spec, options, camera.pixels_per_nm, build_count.max(1));
        return;
    }
    let mut builds = Vec::new();
    let mut built = None;
    let marked: Vec<ItemId> = if connect {
        let uuids: std::collections::HashSet<kelvin_engine::kiid::Kiid> = inputs.unconnected.iter().map(|&(uuid, _)| uuid).collect();
        let flashed = |item: ItemId| match item {
            ItemId::Track(t) => match &board.tracks[t] {
                kelvin_engine::pcb::track::BoardTrack::Via(via) => Some(via.uuid),
                kelvin_engine::pcb::track::BoardTrack::Track(_) => None,
            },
            ItemId::FpPad(f, p) => Some(board.footprints[f].pads[p].uuid),
            _ => None,
        };
        kelvin_render::pcb::board_items(&board)
            .into_iter()
            .filter(|&item| flashed(item).is_some_and(|uuid| uuids.contains(&uuid)) && kelvin_render::pcb::flash_reads_connectivity(&board, item))
            .collect()
    } else {
        Vec::new()
    };
    let mut repaints = Vec::new();
    for _ in 0..=build_count.max(2) {
        drop(built.take());
        let started = Instant::now();
        if connect {
            let mut opened = BoardScene::build(&board, &Inputs::default(), options.clone(), camera.pixels_per_nm);
            let repaint = Instant::now();
            opened.update_items(&board, &inputs, &marked);
            repaints.push(repaint.elapsed().as_secs_f64() * 1e3);
            built = Some(opened);
        } else {
            built = Some(BoardScene::build(&board, &inputs, options.clone(), camera.pixels_per_nm));
        }
        builds.push(started.elapsed().as_secs_f64() * 1e3);
    }
    if connect {
        repaints.remove(0);
        println!("repaint of {} marked vias and pads: {repaints:.1?} ms", marked.len());
    }
    builds.remove(0);
    let mut scene = built.expect("a scene is built");
    if let Some(path) = digest_path {
        let started = Instant::now();
        scene.scene.build_hit_index();
        let hit_index_ms = started.elapsed().as_secs_f64() * 1e3;
        let mut text: String = scene.digest().iter().enumerate().map(|(k, h)| format!("{k} {h:016x}\n")).collect();
        text.push_str(&format!("layers {} primitives {}\n", scene.scene.layer_count(), scene.scene.primitive_count()));
        std::fs::write(&path, text).expect("write digest");
        let mut sorted = builds.clone();
        sorted.sort_by(f64::total_cmp);
        println!(
            "parse {parse_ms:.0} ms, connectivity {connectivity_ms:.0} ms, builds {builds:.0?} ms, p50 {:.0} ms, hit index {hit_index_ms:.0} ms, {} layers, {} primitives",
            sorted[sorted.len() / 2],
            scene.scene.layer_count(),
            scene.scene.primitive_count()
        );
        return;
    }
    let rest_frames = 64;
    let warm = 3;
    scene.scene.dim_normal = dim;
    let pick = |area: Option<(V2, V2)>| -> Vec<kelvin_render::Handle> {
        area.map_or(Vec::new(), |(lo, hi)| {
            let inside = |h: &kelvin_render::Handle| scene.scene.bounds(*h).is_some_and(|(a, b)| a.x >= lo.x && a.y >= lo.y && b.x <= hi.x && b.y <= hi.y);
            scene.scene.query(lo, hi).into_iter().filter(inside).collect()
        })
    };
    let picked = pick(select.or(moved));
    for h in pick(keep) {
        scene.scene.set_emphasis(h, kelvin_render::Emphasis::Highlight);
    }
    let editing = select.is_some() || moved.is_some();
    if editing {
        pan = 0.0;
    }
    let mut edit_ms: Vec<f64> = Vec::new();
    let mut edit = |frame: usize, s: &mut kelvin_render::Scene| {
        if frame < warm {
            return;
        }
        let started = Instant::now();
        let period = if first { 8 } else { 1 };
        if (frame - warm) % period != 0 {
            return;
        }
        let on = (frame - warm) / period % 2 == 0;
        if first {
            s.dim_normal = on;
        }
        if select.is_some() {
            for &h in &picked {
                s.set_emphasis(h, if on { kelvin_render::Emphasis::Highlight } else { kelvin_render::Emphasis::Normal });
            }
        } else {
            s.translate_all(&picked, V2::new(if on { 100_000 } else { -100_000 }, 0));
        }
        edit_ms.push(started.elapsed().as_secs_f64() * 1e3);
    };
    let sequence: Vec<(Camera, (u32, u32))> = if zoom_steps > 0 || resize > 0 {
        let mut at = camera;
        let start = std::iter::repeat_n((camera, size), warm);
        let half = [f64::from(size.0) / 2.0, f64::from(size.1) / 2.0];
        let gesture: Vec<(Camera, (u32, u32))> = (1..=zoom_steps.max(resize))
            .map(|k| {
                if zoom_steps > 0 {
                    at.zoom_about([half[0] + 37.0, half[1] - 23.0], size, if k % 8 < 4 { 1.12 } else { 1.0 / 1.12 });
                    (at, size)
                } else {
                    let k = k as u32;
                    (at, if grow { (size.0 + 6 * k, size.1 + 4 * k) } else { (size.0 - 6 * (k % 40), size.1 - 4 * (k % 40)) })
                }
            })
            .collect();
        let last = *gesture.last().expect("a gesture of one frame or more");
        start.chain(gesture).chain(std::iter::repeat_n(last, rest_frames)).collect()
    } else {
        (0..frames)
            .map(|frame| {
                let step = if frame % 2 == 0 { pan } else { 0.0 };
                (Camera { center: [camera.center[0] + step / camera.pixels_per_nm, camera.center[1]], pixels_per_nm: camera.pixels_per_nm, rotation_deg: 0.0 }, size)
            })
            .collect()
    };
    let mut times = render_timings(&mut scene.scene, &sequence, split, &mut edit);
    if trace {
        let line: Vec<String> = times.iter().map(|t| format!("{:.2}{}", t.gpu.unwrap_or(f64::NAN), if t.pending { "p" } else { "" })).collect();
        println!("frames GPU ms (p: pending): {}", line.join(" "));
    }
    if editing {
        let mut gpu: Vec<f64> = times[warm..].iter().filter_map(|t| t.gpu).collect();
        gpu.sort_by(f64::total_cmp);
        let mut cpu: Vec<f64> = times[warm..].iter().zip(&edit_ms).map(|(t, e)| t.encoded + e).collect();
        cpu.sort_by(f64::total_cmp);
        println!(
            "{} frames ({} shapes): GPU p50 {:.2} ms, max {:.2} ms; CPU (edit, sync, encode) p50 {:.2} ms, max {:.2} ms; first frame {:.2} ms; at {}x{} zoom {zoom} dim {dim}",
            if select.is_some() { "selection" } else { "move" },
            picked.len(),
            gpu[gpu.len() / 2],
            gpu[gpu.len() - 1],
            cpu[cpu.len() / 2],
            cpu[cpu.len() - 1],
            times[0].gpu.unwrap_or(f64::NAN),
            size.0,
            size.1
        );
        return;
    }
    println!("first frame GPU {:.2} ms", times[0].gpu.unwrap_or(f64::NAN));
    if zoom_steps > 0 || resize > 0 {
        let gesture = &times[warm..warm + zoom_steps.max(resize)];
        let mut gpu: Vec<f64> = gesture.iter().filter_map(|t| t.gpu).collect();
        gpu.sort_by(f64::total_cmp);
        let rest = &times[warm + gesture.len()..];
        let settle = rest.iter().position(|t| !t.pending).map_or(rest.len(), |k| k + 1);
        let rest_gpu: Vec<f64> = rest[..settle].iter().filter_map(|t| t.gpu).collect();
        println!(
            "{} frames: GPU p50 {:.2} ms, max {:.2} ms; exact after {} more frames, their GPU max {:.2} ms, sum {:.2} ms; at {}x{} zoom {zoom} split {split}",
            if zoom_steps > 0 { "zoom gesture" } else { "resize gesture" },
            gpu[gpu.len() / 2],
            gpu[gpu.len() - 1],
            settle,
            rest_gpu.iter().copied().fold(0.0, f64::max),
            rest_gpu.iter().sum::<f64>(),
            size.0,
            size.1
        );
        return;
    }
    times.remove(0);
    let median = |pick: &dyn Fn(&kelvin_render::FrameTiming) -> Option<f64>| {
        let mut values: Vec<f64> = times.iter().filter_map(pick).collect();
        values.sort_by(f64::total_cmp);
        values.get(values.len() / 2).copied()
    };
    let show = |value: Option<f64>| value.map_or("n/a".to_string(), |v| format!("{v:.2}"));
    println!(
        "parse {parse_ms:.0} ms, connectivity {connectivity_ms:.0} ms, build {:.0} / {:.0} ms, {} layers, {} primitives; encode p50 {} ms, submitted p50 {} ms, wall p50 {} ms, GPU p50 {} ms (layers {} ms) at {}x{} zoom {zoom} pan {pan}",
        builds[0],
        builds[1],
        scene.scene.layer_count(),
        scene.scene.primitive_count(),
        show(median(&|t| Some(t.encoded))),
        show(median(&|t| Some(t.submitted))),
        show(median(&|t| Some(t.wall))),
        show(median(&|t| t.gpu)),
        show(median(&|t| t.scene)),
        size.0,
        size.1
    );
}
