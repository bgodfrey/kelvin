use kelvin_engine::core::job::Phase;

use super::*;

pub fn unrouted_pad(s: &mut State) -> (Kiid, usize) {
    let track = {
        let board = s.board().unwrap();
        board.tracks.iter().find_map(|t| match t {
            BoardTrack::Track(t) if t.mid.is_none() && t.start.y == t.end.y && (t.end.x - t.start.x).abs() > 3_000_000 => Some(t.uuid),
            _ => None,
        })
    }
    .expect("the board has a horizontal track");
    remove_tracks(s, vec![track.to_string()]);
    let design = s.engine.as_ref().unwrap().design();
    let edge = design.connectivity().unwrap().unconnected_edges().into_iter().next().expect("the deleted track left an unrouted connection");
    let board = design.board.as_ref().map(|(_, board)| &**board).unwrap();
    (board.item_uuid(edge.source), board.tracks.len())
}

pub fn scene(s: &mut State, kind: &str) {
    s.ui.view = super::super::super::View::Board;
    s.tools.router_mode = match kind {
        "shove" => Mode::Shove,
        "highlight" => Mode::MarkObstacles,
        _ => Mode::Walkaround,
    };
    s.tools.active = Some(Active::Route(Route { dragging: kind.starts_with("drag"), free_angle: kind == "drag-free", diff_pair: kind == "pair", ..Route::default() }));
    let Some(layer) = s.doc.layer(s.doc.active_layer).map(|l| l.name.clone()) else {
        eprintln!("kelvin: scene set-up route {kind}: no active layer");
        return;
    };
    let mode = s.tools.router_mode.name();
    match kind {
        "idle" => {}
        "selected" => scene_selected(s),
        "autoroute-intent" | "autoroute-read-collapsed" | "autoroute-intent-changed" | "autoroute-hv-banner" => {
            s.tools.active = None;
            if kind == "autoroute-hv-banner" {
                route_fixture(s, true);
            } else {
                delete_open_tracks(s, 3);
            }
            s.set_selection(Default::default());
            super::super::autoroute_panel::open(s);
            wait_plan(s);
            let a = &mut s.tools.autoroute;
            a.options.intent.expanded = Some(kind != "autoroute-read-collapsed");
            if kind == "autoroute-intent-changed" {
                let name = a.found().unwrap()["intent"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|e| e["role"] != "signal")
                    .unwrap()["net"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                a.options.intent.set(&name, "protect", json!(true));
                a.options.intent.editing = Some(name);
            }
        }
        "autoroute-repair-toast" => {
            s.tools.active = None;
            let id = s
                .engine
                .as_ref()
                .unwrap()
                .design()
                .pcb()
                .footprints
                .iter()
                .find(|fp| fp.reference() == "U5")
                .unwrap()
                .uuid;
            scene_edit(s, "item.move", json!({"ids":[id.to_string()],"dx":500000,"dy":0}));
        }
        "autoroute-running-preview" | "autoroute-review-fix" | "autoroute-keep-area" => scene_autoroute_review(s, kind),
        "autoroute" => scene_autoroute(s),
        "autoroute-running" => scene_autoroute_running(s, Phase::Routing, false),
        "autoroute-checking" => scene_autoroute_running(s, Phase::Checking, false),
        "autoroute-stopping" => scene_autoroute_running(s, Phase::Checking, true),
        "autoroute-setup" | "autoroute-setup-pairs" | "autoroute-setup-nothing" | "autoroute-setup-nets" | "autoroute-setup-reading" => scene_autoroute_setup(s, kind),
        "autoroute-review" | "autoroute-review-open" | "autoroute-review-stopped" | "autoroute-review-shoved" => scene_autoroute_review(s, kind),
        "pair" => scene_pair(s, &layer, mode),
        "drag" | "drag-free" => scene_drag(s, kind == "drag-free", mode),
        "drag-footprint" => scene_drag_footprint(s, &layer, mode),
        "pad-exit" => scene_pad_exit(s, &layer, mode),
        _ => {
            let pairs = scene_pairs(s, kind == "highlight");
            let chosen = if kind == "shove" { pairs.iter().position(|&(a, b)| scene_shoves(s, a, b, &layer)) } else { Some(0).filter(|_| !pairs.is_empty()) };
            if let Some(&(start, head)) = chosen.and_then(|i| pairs.get(i)) {
                if step(s, "route.start", json!({ "at": [start.x, start.y], "layer": layer, "mode": mode })) {
                    step(s, "route.move", json!({ "at": [head.x, head.y] }));
                    if let Some(r) = route(s) {
                        r.cursor = Some((head, None));
                        r.start = Some(start);
                    }
                }
            }
        }
    }
}

fn add_obstacles(s: &mut State, text: String, fill: bool) {
    let mut calls = vec![Call { command: "item.add".into(), args: json!({ "document": "pic_programmer.kicad_pcb", "text": text }) }];
    if fill {
        calls.push(Call { command: "zone.fill".into(), args: json!({}) });
    }
    s.engine_apply_all(&calls).unwrap();
}

fn bar_the_way(s: &mut State) {
    let edge = s.engine.as_ref().unwrap().design().connectivity().unwrap().unconnected_edges().into_iter().next().unwrap();
    let (a, b) = (edge.source_pos, edge.target_pos);
    let (x, y) = (f64::from(a.x + b.x) / 2e6, f64::from(a.y + b.y) / 2e6);
    let (half_x, half_y) = if (a.x - b.x).abs() >= (a.y - b.y).abs() { (0.25, 100.0) } else { (100.0, 0.25) };
    let text = format!(
        "(zone (net \"\") (layers \"F.Cu\" \"B.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000501\") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25) (filled_areas_thickness no) \
         (keepout (tracks not_allowed) (vias not_allowed) (pads allowed) (copperpour allowed) (footprints allowed)) (polygon (pts (xy {l} {t}) (xy {r} {t}) (xy {r} {d}) (xy {l} {d}))))",
        l = x - half_x,
        r = x + half_x,
        t = y - half_y,
        d = y + half_y,
    );
    add_obstacles(s, text, false);
}

fn wait_plan(s: &mut State) {
    let began = std::time::Instant::now();
    while s.tools.autoroute.reading {
        super::super::autoroute_panel::take_plan(s);
        assert!(began.elapsed() < std::time::Duration::from_secs(60), "the describe ends");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn scene_autoroute(s: &mut State) {
    s.tools.active = None;
    let (id, _) = unrouted_pad(s);
    bar_the_way(s);
    s.set_selection(std::iter::once(id).collect());
    super::super::autoroute_panel::open(s);
    s.tools.autoroute.options.preview = false;
    super::super::autoroute_panel::start_run(s);
    let began = std::time::Instant::now();
    while s.tools.autoroute_run.is_some() {
        take_autoroute(s);
        assert!(began.elapsed() < std::time::Duration::from_secs(120), "the scene run ends");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    if s.tools.active.is_none() {
        finish_by_hand(s);
    }
    if let Some(target) = s.engine.as_ref().and_then(|engine| engine.design().connectivity()).and_then(|connectivity| connectivity.unconnected_edges().into_iter().next()).map(|edge| edge.target_pos) {
        step(s, "route.move", json!({ "at": [target.x, target.y] }));
    }
}

fn scene_autoroute_running(s: &mut State, phase: Phase, stopped: bool) {
    s.tools.active = None;
    let (id, _) = unrouted_pad(s);
    s.set_selection(std::collections::HashSet::from([id]));
    let job = std::sync::Arc::new(kelvin_engine::core::job::Job::default());
    job.begin_phase(phase, 12);
    for _ in 0..5 {
        job.step();
    }
    job.freeze_elapsed(std::time::Duration::from_millis(2400));
    if stopped {
        job.cancel();
    }
    s.tools.autoroute_run = Some(super::AutorouteRun::shown(job));
    crate::shell::dock::open_tab(s, crate::shell::dock::BottomTab::Autoroute, crate::shell::dock::Via::Key);
}

fn scene_autoroute_setup(s: &mut State, kind: &str) {
    s.tools.active = None;
    match kind {
        "autoroute-setup-pairs" => {
            let path = crate::test_ref::demo("stickhub/StickHub.kicad_pro");
            s.install(crate::shell::open::open(std::path::Path::new(path), s.look(), None).unwrap());
            s.ui.view = super::super::super::View::Board;
            s.tools.active = None;
            let ids: Vec<String> = {
                let board = s.engine.as_ref().unwrap().design().pcb();
                board.tracks.iter().filter(|track| ["/D+", "/D-"].contains(&board.nets[track.net() as usize].as_str())).map(|track| track.uuid().to_string()).collect()
            };
            remove_tracks(s, ids);
            s.set_selection(Default::default());
        }
        "autoroute-setup-nothing" => {
            unrouted_pad(s);
            s.set_selection(Default::default());
        }
        "autoroute-setup-nets" => {
            delete_open_tracks(s, 18);
            s.set_selection(Default::default());
        }
        _ => {
            let (id, _) = unrouted_pad(s);
            s.set_selection(std::iter::once(id).collect());
        }
    }
    super::super::autoroute_panel::open(s);
    if kind == "autoroute-setup-reading" {
        let a = &mut s.tools.autoroute;
        a.whole = None;
        a.selected_desc = None;
        a.nets_desc = None;
        a.plan = None;
        a.reading = true;
        return;
    }
    wait_plan(s);
    match kind {
        "autoroute-setup-pairs" | "autoroute-setup-nothing" | "autoroute-setup" => {
            s.tools.autoroute.more = true;
            s.ui.docks[crate::shell::dock::kind_of(super::super::super::View::Board)].bottom_h = 492.0;
        }
        "autoroute-setup-nets" => {
            s.ui.docks[crate::shell::dock::kind_of(super::super::super::View::Board)].bottom_h = 404.0;
            let all: Vec<String> = s.tools.autoroute.whole.as_ref().map_or_else(Vec::new, |whole| whole["nets"].as_array().map_or_else(Vec::new, |nets| nets.iter().filter_map(|net| net["net"].as_str().map(str::to_owned)).collect()));
            s.tools.autoroute.filter = rune::TextEdit::new("Net-");
            let names: Vec<String> = all.into_iter().filter(|net| net.starts_with("Net-")).take(3).collect();
            s.tools.autoroute.options.scope = super::super::autoroute_options::Scope::Nets(names.into_iter().collect());
            super::super::autoroute_panel::refresh(s);
            wait_plan(s);
        }
        _ => {}
    }
}

fn scene_edit(s: &mut State, command: &str, args: serde_json::Value) {
    s.engine_apply(Call { command: command.into(), args }).unwrap();
}

fn remove_tracks(s: &mut State, ids: Vec<String>) {
    scene_edit(s, "board_item.delete", json!({ "ids": ids }));
}

pub(super) fn delete_open_tracks(s: &mut State, nets_wanted: usize) {
    let mut tracks: Vec<(Kiid, i32)> = Vec::new();
    for track in &s.engine.as_ref().unwrap().design().pcb().tracks {
        if let BoardTrack::Track(track) = track
            && track.mid.is_none()
            && track.start.y == track.end.y
            && (track.end.x - track.start.x).abs() > 3_000_000
            && !tracks.iter().any(|&(_, net)| net == track.net)
        {
            tracks.push((track.uuid, track.net));
            if tracks.len() == nets_wanted {
                break;
            }
        }
    }
    remove_tracks(s, tracks.iter().map(|(id, _)| id.to_string()).collect());
}

fn scene_open_board(s: &mut State) {
    bar_the_way(s);
    let pads = [
        (87.0, 48.0, 0.3, "SENSE"),
        (86.05, 48.0, 1.0, "BIAS"),
        (95.0, 48.0, 1.5, "SENSE"),
        (162.0, 65.0, 1.0, "RETURN"),
        (162.0, 69.0, 1.0, "RETURN"),
        (162.0, 77.0, 1.0, "RETURN"),
        (167.0, 60.0, 1.0, "SYNC"),
        (167.0, 74.0, 1.0, "SYNC"),
    ];
    let mut text = String::new();
    for (index, (x, y, size, net)) in pads.into_iter().enumerate() {
        text.push_str(&format!(
            r#"(footprint "P" (layer "F.Cu") (uuid "eeeeeeee-0001-4000-8000-{index:012}") (at {x} {y})
            (property "Reference" "TP{index}" (at 0 -2 0) (layer "F.Fab") (uuid "eeeeeeee-0002-4000-8000-{index:012}") (effects (font (size 1 1) (thickness 0.15))))
            (pad "1" smd rect (at 0 0) (size {size} {size}) (layers "F.Cu") (net "{net}") (uuid "eeeeeeee-0003-4000-8000-{index:012}"))) "#
        ));
    }
    text.push_str(r#"(zone (net "RETURN") (layer "F.Cu") (uuid "eeeeeeee-0000-4000-8000-000000000502")
        (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (filled_areas_thickness no)
        (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3) (island_removal_mode 1) (island_area_min 10))
        (polygon (pts (xy 161 62) (xy 171 62) (xy 171 72) (xy 161 72))))"#);
    add_obstacles(s, text, true);
}

fn scene_autoroute_review(s: &mut State, kind: &str) {
    s.tools.active = None;
    delete_open_tracks(s, 3);
    let args = match kind {
        "autoroute-review-fix" => {
            route_fixture(s, false);
            s.canvases[crate::shell::BOARD].jump_to(([105_000_000., 100_000_000.], 0.00005));
            json!({"nets":["A"],"vias":false,"variants":false,"intent":false})
        }
        "autoroute-review-open" => {
            scene_open_board(s);
            s.ui.docks[crate::shell::dock::kind_of(super::super::super::View::Board)].bottom_h = 392.0;
            json!({ "vias": false })
        }
        "autoroute-review-shoved" => json!({ "shove": true }),
        _ => json!({}),
    };
    s.set_selection(Default::default());
    s.ui.toasts.clear();
    let input = s.engine.as_ref().unwrap().autoroute_input(&args).unwrap();
    let pairs = super::super::autoroute_panel::pairs_of(&input.describe().unwrap());
    let job = std::sync::Arc::new(kelvin_engine::core::job::Job::default());
    job.freeze_elapsed(std::time::Duration::from_millis(4200));
    let done = if kind == "autoroute-review-stopped" {
        let mut result = None;
        std::thread::scope(|scope| {
            let run = std::thread::Builder::new().stack_size(8 << 20).spawn_scoped(scope, || result = Some(input.run(&job))).unwrap();
            while !run.is_finished() {
                if job.phase() == Phase::Routing && job.progress().0 > 0 {
                    job.cancel();
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        });
        result.expect("the scoped router returned")
    } else {
        input.run(&job)
    }.unwrap();
    if kind == "autoroute-running-preview" {
        let checkpoint = job.latest().expect("router published a checked prefix");
        job.begin_phase(Phase::Routing, done.output()["connections"].as_u64().unwrap() as usize);
        for _ in 0..checkpoint.routed {
            job.step();
        }
        s.tools.autoroute_run = Some(super::AutorouteRun::shown(job));
        assert!(take_autoroute(s), "the first checked preview must request a frame");
        assert!(!take_autoroute(s), "an unchanged preview must not request another frame");
        let frame = s.tools.autoroute_run.as_ref().unwrap().preview.as_ref().unwrap().2.frame;
        crate::shell::dock::open_tab(s, crate::shell::dock::BottomTab::Autoroute, crate::shell::dock::Via::Key);
        frame_routes(s, frame);
        return;
    }
    super::super::autoroute_review::store(s, done, pairs);
    if kind == "autoroute-keep-area" {
        let (area, _) = two_route_box(s);
        frame_routes(s, area);
        super::super::autoroute_keep::select(s, area.origin(), area.end());
    }
    if kind == "autoroute-review-open"
        && let Some(first) = s.tools.autoroute.review.as_ref().and_then(|review| review.ticked.first().cloned())
    {
        s.tools.autoroute.review.as_mut().unwrap().ticked.remove(&first);
    }
}

fn frame_routes(s: &mut State, area: kelvin_engine::geom::box2::Box2I) {
    let centre = area.centre();
    let span = area.width().max(area.height()).max(8_000_000) as f64;
    s.canvases[crate::shell::BOARD].jump_to(([centre.x.into(), centre.y.into()], 390. / span));
}

pub(super) fn two_route_box(s: &State) -> (kelvin_engine::geom::box2::Box2I, std::collections::BTreeSet<String>) {
    let entries = s.tools.autoroute.review.as_ref().unwrap().done.entries();
    let frames: Vec<_> = entries
        .iter()
        .map(|e| super::super::autoroute_review::piece(String::new(), &e.changes).frame)
        .collect();
    for (i, first) in frames.iter().enumerate() {
        for (j, second) in frames.iter().enumerate().skip(i + 1) {
            let mut area = first.inflated_by(300_000);
            area.merge(&second.inflated_by(300_000));
            if frames.iter().filter(|frame| area.contains_box(frame)).count() == 2 {
                return (area, [entries[i].net_name.clone(), entries[j].net_name.clone()].into());
            }
        }
    }
    panic!("No box encloses exactly two routes")
}

fn scene_selected(s: &mut State) {
    s.tools.active = None;
    let track = s.board().and_then(|board| board.tracks.iter().find_map(|track| match track {
        BoardTrack::Track(track) if track.mid.is_none() && track.start.y == track.end.y && (track.end.x - track.start.x).abs() > 3_000_000 => Some(track.uuid),
        _ => None,
    }));
    let Some(track) = track else {
        eprintln!("kelvin: scene set-up route-selected: the board has no long track");
        return;
    };
    s.set_selection(std::collections::HashSet::from([track]));
    s.zoom_to_selection(false);
}

fn scene_pairs(s: &State, across: bool) -> Vec<(V2, V2)> {
    let Some(board) = s.board() else { return Vec::new() };
    let pads = || board.footprints.iter().flat_map(|f| f.pads.iter().map(move |p| (f.reference() == "P1", p))).filter(|(_, p)| p.net > 0);
    let squared = |a: V2, b: V2| i64::from(a.x - b.x) * i64::from(a.x - b.x) + i64::from(a.y - b.y) * i64::from(a.y - b.y);
    let mut out: Vec<(bool, i64, V2, V2)> = Vec::new();
    for (from_p1, from) in pads() {
        for (_, to) in pads() {
            let distance = squared(from.pos, to.pos);
            if (across && to.net == from.net) || (!across && (to.net != from.net || to.uuid == from.uuid)) {
                continue;
            }
            if (3_000_000i64 * 3_000_000..40_000_000i64 * 40_000_000).contains(&distance) {
                out.push((!from_p1, distance, from.pos, to.pos));
            }
        }
    }
    out.sort_by_key(|&(not_p1, distance, ..)| (not_p1, distance));
    out.into_iter().take(60).map(|(_, _, a, b)| (a, b)).collect()
}

fn scene_pad_exit(s: &mut State, layer: &str, mode: &str) {
    let Some(&(start, head)) = scene_pairs(s, false).first() else {
        eprintln!("kelvin: scene set-up route pad-exit: no pad pair");
        return;
    };
    let found = s.board().and_then(|board| {
        board.footprints.iter().find_map(|f| f.pads.iter().find(|p| p.pos == start).map(|p| (f.uuid, p.uuid)))
    });
    let Some((footprint, pad)) = found else { return };
    scene_edit(s, "board_item.rotate", json!({ "ids": [footprint.to_string()], "angle": 30 }));
    let turned = s.board().and_then(|board| {
        board.footprints.iter().flat_map(|f| f.pads.iter()).find(|p| p.uuid == pad).map(|p| p.pos)
    });
    let Some(start) = turned else { return };
    if step(s, "route.start", json!({ "at": [start.x, start.y], "layer": layer, "mode": mode })) {
        step(s, "route.move", json!({ "at": [head.x, head.y] }));
        if let Some(r) = route(s) {
            r.cursor = Some((head, None));
            r.start = Some(start);
        }
    }
}

fn scene_pair(s: &mut State, layer: &str, mode: &str) {
    let Some(start) = super::super::pair_fixture::add_pads(s) else {
        eprintln!("kelvin: scene set-up route-pair: the pair fixture made no pads");
        return;
    };
    if step(s, "route.start", json!({ "at": [start.x, start.y], "layer": layer, "mode": mode, "diff_pair": true })) {
        step(s, "route.move", json!({ "at": [start.x + 14_000_000, start.y + 400_000] }));
    }
}

fn scene_shoves(s: &mut State, a: V2, b: V2, layer: &str) -> bool {
    let Some(engine) = s.engine.as_mut() else { return false };
    let started = engine.route_step("route.start", &json!({ "at": [a.x, a.y], "layer": layer, "mode": "shove" })).is_ok()
        && engine.route_step("route.move", &json!({ "at": [b.x, b.y] })).is_ok();
    let pushed = started && engine.route_preview().is_some_and(|p| !p.hidden.is_empty() && p.items.iter().any(|i| !i.head));
    engine.route_step("route.cancel", &json!({})).expect("scene route shove: route.cancel");
    pushed
}

fn scene_drag(s: &mut State, free_angle: bool, mode: &str) {
    let Some((id, layer, at, to)) = s.board().and_then(|board| {
        board.tracks.iter().find_map(|t| match t {
            BoardTrack::Track(t) if t.mid.is_none() && V2::new(t.end.x - t.start.x, t.end.y - t.start.y).squared_euclidean_norm() > 8_000_000i64 * 8_000_000 => {
                let fraction = if free_angle { 0.0 } else { 0.5 };
                let at = V2::new(t.start.x + ((t.end.x - t.start.x) as f64 * fraction) as i32, t.start.y + ((t.end.y - t.start.y) as f64 * fraction) as i32);
                Some((t.uuid, board.layer_name(t.layer).to_string(), at, V2::new(at.x, at.y + 2_500_000)))
            }
            _ => None,
        })
    }) else {
        return;
    };
    if step(s, "route.drag", json!({ "at": [at.x, at.y], "items": [id.to_string()], "layer": layer, "free_angle": free_angle, "mode": mode })) {
        step(s, "route.move", json!({ "at": [to.x, to.y] }));
    }
}

fn scene_drag_footprint(s: &mut State, layer: &str, mode: &str) {
    let Some((id, at)) = s.board().and_then(|board| {
        board.footprints.iter().find_map(|footprint| {
            let joined = footprint.pads.iter().any(|pad| {
                board.tracks.iter().any(|t| matches!(t, BoardTrack::Track(t) if t.start == pad.pos || t.end == pad.pos))
            });
            joined.then_some((footprint.uuid, footprint.pos))
        })
    }) else {
        return;
    };
    s.set_selection(std::iter::once(id).collect());
    if step(s, "route.drag", json!({ "at": [at.x, at.y], "items": [id.to_string()], "layer": layer, "free_angle": false, "mode": mode })) {
        step(s, "route.move", json!({ "at": [at.x + 2_000_000, at.y + 1_500_000] }));
    }
}

pub fn settings_scene(s: &mut State, mode: &str) {
    s.ui.view = super::super::super::View::Board;
    open_settings(s);
    s.fill_form(|form| {
        form.choose("mode", mode);
    });
}

pub fn pair_dimensions_scene(s: &mut State) {
    s.ui.view = super::super::super::View::Board;
    open_pair_dimensions(s);
}

pub(super) fn route_fixture(s: &mut State, voltage: bool) {
    let root = std::path::Path::new(if cfg!(debug_assertions) { env!("CARGO_MANIFEST_DIR") } else { "crates/app" });
    let project = root.join(if voltage {
        "../../xtask/fixtures/router/synth_hv_creepage.kicad_pro"
    } else {
        "tests/fixtures/autoroute/b.kicad_pro"
    });
    s.install(crate::shell::open::open(&project, s.look(), None).unwrap());
    s.ui.view = crate::shell::View::Board;
    s.tools.active = None;
    s.ui.docks[crate::shell::dock::kind_of(crate::shell::View::Board)].bottom_h = 392.;
}
