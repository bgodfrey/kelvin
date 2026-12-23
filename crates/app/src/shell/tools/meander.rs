// Port of KiCad 10.0.8 pcbnew/tools/drawing_tool.cpp DRAWING_TOOL::PlaceTuningPattern with pcbnew/generators/pcb_tuning_pattern.cpp (the first click picks the track, the cursor sets the end and the side of the pattern, the second click places it).

use std::collections::HashSet;

use kelvin_engine::core::{Call, Engine};
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::drc::describe::track_length;
use kelvin_engine::pcb::generator::{self, TuningMode, TuningPattern, TuningStatus};
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::pcb::track::{BoardTrack, Track};
use rune::{Drag, El, LineCap, Mods, Phase, Shape, canvas};
use serde_json::{Value, json};

use super::super::keymap::Action;
use super::super::State;
use super::grid::{self, Snapper};
use super::measure::{dimension_label, readout, units};
use super::select::DRAG_SLOP;
use super::draw_marks;
use super::{Active, editor, per_point, screen, world};
use crate::shell::palette::form::Creating;

const PICK_SLOP: f64 = 3.0;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Single,
    DiffPair,
    DiffPairSkew,
}

impl Mode {
    fn arg(self) -> &'static str {
        match self {
            Mode::Single => "single",
            Mode::DiffPair => "diff_pair",
            Mode::DiffPairSkew => "diff_pair_skew",
        }
    }

    fn action(self) -> Action {
        match self {
            Mode::Single => Action::TuneSingleTrack,
            Mode::DiffPair => Action::TuneDiffPair,
            Mode::DiffPairSkew => Action::TuneDiffPairSkew,
        }
    }

    fn of(action: Action) -> Option<Mode> {
        [Mode::Single, Mode::DiffPair, Mode::DiffPairSkew].into_iter().find(|mode| mode.action() == action)
    }
}

struct Stroke {
    points: Vec<V2>,
    width: i32,
    layer: i32,
}

pub(super) struct MovedPattern {
    old: Vec<Stroke>,
    new: Vec<Stroke>,
}

struct Pattern {
    strokes: Vec<Stroke>,
    call: Call,
    result: TuningPattern,
    added: i64,
    skew: Option<i64>,
}

#[derive(Default)]
pub struct Meander {
    mode: Mode,
    picked: Option<(Kiid, V2)>,
    hover: Option<Kiid>,
    cursor: V2,
    snapper: Snapper,
    preview: Option<Result<Box<Pattern>, String>>,
    masked: Option<Stroke>,
}

impl Meander {
    pub fn picked(&self) -> bool {
        self.picked.is_some()
    }
}

fn state_of(s: &mut State) -> Option<&mut Meander> {
    match &mut s.tools.active {
        Some(Active::Meander(m)) => Some(m),
        _ => None,
    }
}

pub fn action(s: &mut State, a: Action) -> bool {
    match a {
        Action::TuneSpacingUp => step_by(s, "spacing_steps", 1),
        Action::TuneSpacingDown => step_by(s, "spacing_steps", -1),
        Action::TuneAmplitudeUp => step_by(s, "amplitude_steps", 1),
        Action::TuneAmplitudeDown => step_by(s, "amplitude_steps", -1),
        Action::TuneSettings => open_settings(s),
        _ => {
            let Some(mode) = Mode::of(a) else { return false };
            start(s, mode);
        }
    }
    true
}

fn options(s: &State) -> Value {
    s.tools.tuning.as_deref().cloned().unwrap_or_else(|| json!({}))
}

fn step_by(s: &mut State, key: &str, by: i64) {
    if state_of(s).is_none() {
        return;
    }
    let mut now = options(s);
    now[key] = json!(now[key].as_i64().unwrap_or(0) + by);
    s.tools.tuning = Some(Box::new(now));
    refresh(s);
}

fn settings_in_force(s: &mut State) -> Value {
    let mode = state_of(s).map_or(Mode::Single, |m| m.mode);
    let mut now = s.engine.as_ref().map_or_else(|| json!({}), |engine| engine.tuning_defaults(mode.arg()));
    if let (Some(now), Some(set)) = (now.as_object_mut(), options(s).as_object()) {
        now.extend(set.iter().map(|(key, value)| (key.clone(), value.clone())));
    }
    now
}

fn track_target(s: &State) -> Option<(i64, Option<i32>)> {
    let engine = s.engine.as_ref()?;
    let board = &engine.design().board.as_ref()?.1;
    let (id, preview) = match &s.tools.active {
        Some(Active::Meander(m)) if m.mode == Mode::DiffPairSkew => return None,
        Some(Active::Meander(m)) => (m.picked.map(|p| p.0).or(m.hover), m.preview.as_ref().and_then(|p| p.as_ref().ok())),
        _ => (None, None),
    };
    let id = id.or_else(|| s.selected.iter().copied().next().filter(|_| s.selected.len() == 1))?;
    let track = board.tracks.iter().find_map(|t| match t {
        BoardTrack::Track(t) if t.uuid == id => Some(t),
        _ => None,
    })?;
    let length = preview.filter(|p| p.result.tuning_mode == TuningMode::Single && p.result.tuning_length > p.added)
        .map_or_else(|| track_length(track).round() as i64, |p| p.result.tuning_length - p.added);
    let delay = engine.project.as_ref().and_then(|project| {
        let settings = kelvin_engine::pcb::net_settings::NetSettings::load(Some(&project.file), &board.legacy);
        let name = settings.effective_net_class(board.net_name(track.net)).tuning_profile;
        let profiles = kelvin_engine::pcb::length_delay::tuning_profiles::read_tuning_profiles(&project.file);
        Some(profiles.iter().find(|p| p.profile_name == name)?.track_propagation_entries_map.get(&track.layer)?.get_delay(false))
    }).filter(|&rate| rate > 0);
    Some((length, delay))
}

pub(crate) fn target_caption(s: &State, values: &crate::dialogs::Values, field: &str) -> Option<String> {
    let value = values.get(field)?.as_i64()?;
    let Some((length, rate)) = track_target(s) else {
        return (field == "target_delay").then(|| "Pick a track with a tuning profile to see the equivalent length.".into());
    };
    if field == "target_length" {
        return (value == length).then(|| "From this track".into());
    }
    let Some(rate) = rate else { return Some("No delay profile for this layer.".into()) };
    let equivalent = length_text(s, value as f64 * 1e12 / f64::from(rate));
    Some(format!("{equivalent} at {} ps/mm", f64::from(rate) / 1e6))
}

fn open_settings(s: &mut State) {
    if s.ui.view != super::super::View::Board || s.engine.is_none() {
        return;
    }
    let mut current = settings_in_force(s);
    if state_of(s).is_some_and(|m| m.mode == Mode::DiffPairSkew) {
        let (skew, skew_delay) = (current["target_skew"].take(), current["target_skew_delay"].take());
        current["target_length"] = skew;
        current["target_delay"] = skew_delay;
    }
    if let Some((length, rate)) = track_target(s) {
        current["target_length"] = json!(length);
        if let Some(rate) = rate {
            let ps = (length as f64 * f64::from(rate) / 1e12).round() as i64;
            if ps <= 2147 {
                current["target_delay"] = json!(ps);
            }
        }
    }
    let creating = Creating { command: "board.place_tuning_pattern", base: json!({}), layer: PcbLayerId(0), net: 0, flat: true };
    crate::dialogs::open_new(s, &crate::dialogs::pcb::TUNING_SETTINGS, creating);
    if let Some(form) = s.palette.form.as_mut() {
        crate::dialogs::pcb::fill_tuning_settings(form, &current);
    }
    crate::shell::palette::form::check(s);
}

pub fn settings_settled(s: &mut State, settings: Value) {
    let mut now = options(s);
    let mut settings = settings;
    let skew_mode = state_of(s).is_some_and(|m| m.mode == Mode::DiffPairSkew);
    if skew_mode {
        for (key, skew) in [("target_length", "target_skew"), ("target_delay", "target_skew_delay")] {
            if let Some(value) = settings.as_object_mut().and_then(|map| map.remove(key)) {
                settings[skew] = value;
            }
        }
    }
    let other_targets = if skew_mode { ["target_length", "target_delay"] } else { ["target_skew", "target_skew_delay"] };
    for key in ["target_length", "target_delay", "target_skew", "target_skew_delay", "time_domain", "min_amplitude", "max_amplitude", "spacing", "corner_style", "corner_radius_percentage", "override_custom_rules", "single_sided"] {
        if other_targets.contains(&key) {
            continue;
        }
        match settings.get(key) {
            Some(value) => now[key] = value.clone(),
            None => {
                if let Some(map) = now.as_object_mut() {
                    map.remove(key);
                }
            }
        }
    }
    s.tools.tuning = Some(Box::new(now));
    refresh(s);
}

pub fn settings_scene(s: &mut State, target: bool) {
    s.ui.view = super::super::View::Board;
    if target {
        let mut now = options(s);
        now["override_custom_rules"] = json!(true);
        scene(s, "hover");
        s.tools.tuning = Some(Box::new(now));
    }
    open_settings(s);
}

pub fn delay_scene(s: &mut State) {
    s.ui.view = super::super::View::Board;
    let mut now = options(s);
    now["override_custom_rules"] = json!(true);
    now["time_domain"] = json!(true);
    scene(s, "hover");
    now["target_delay"] = json!(750);
    s.tools.tuning = Some(Box::new(now));
    open_settings(s);
}

pub fn start(s: &mut State, mode: Mode) {
    if s.ui.view != super::super::View::Board || s.engine.is_none() {
        return;
    }
    if !matches!(s.tools.active, Some(Active::Meander(_))) {
        if s.tools.active.is_some() {
            super::cancel(s);
            s.tools.active = None;
        }
        s.tools.select.cancel();
        s.tools.active = Some(Active::Meander(Meander::default()));
    }
    if let Some(m) = state_of(s) {
        m.mode = mode;
        m.picked = None;
        m.preview = None;
        m.masked = None;
    }
    if let Some(point) = s.ui.pointer {
        moved(s, point, Mods::default());
    }
}

pub fn cancel(s: &mut State) {
    match state_of(s) {
        Some(m) if m.picked.is_some() => {
            m.picked = None;
            m.preview = None;
            m.masked = None;
        }
        _ => s.tools.active = None,
    }
}

fn stroke(track: &Track) -> Stroke {
    let points = match track.mid {
        None => vec![track.start, track.end],
        Some(mid) => arc_points(track.start, mid, track.end),
    };
    Stroke { points, width: track.width, layer: track.layer.0 }
}

fn arc_points(start: V2, mid: V2, end: V2) -> Vec<V2> {
    let (ax, ay, bx, by, cx, cy) = (f64::from(start.x), f64::from(start.y), f64::from(mid.x), f64::from(mid.y), f64::from(end.x), f64::from(end.y));
    let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    if d.abs() < 1e-9 {
        return vec![start, end];
    }
    let ux = ((ax * ax + ay * ay) * (by - cy) + (bx * bx + by * by) * (cy - ay) + (cx * cx + cy * cy) * (ay - by)) / d;
    let uy = ((ax * ax + ay * ay) * (cx - bx) + (bx * bx + by * by) * (ax - cx) + (cx * cx + cy * cy) * (bx - ax)) / d;
    let radius = (ax - ux).hypot(ay - uy);
    let angle = |x: f64, y: f64| (y - uy).atan2(x - ux);
    let (a0, a1, a2) = (angle(ax, ay), angle(bx, by), angle(cx, cy));
    let tau = std::f64::consts::TAU;
    let ccw = |from: f64, to: f64| (to - from).rem_euclid(tau);
    let sweep = if ccw(a0, a1) <= ccw(a0, a2) { ccw(a0, a2) } else { ccw(a0, a2) - tau };
    let steps = ((sweep.abs() / tau * 64.0).ceil() as usize).max(4);
    (0..=steps)
        .map(|k| {
            let a = a0 + sweep * k as f64 / steps as f64;
            V2::new((ux + radius * a.cos()).round() as i32, (uy + radius * a.sin()).round() as i32)
        })
        .collect()
}

pub(super) fn track_at(s: &State, at: V2) -> Option<Kiid> {
    let board = s.engine.as_ref()?.design().board.as_ref().map(|(_, board)| &**board)?;
    let accuracy = (per_point(s) * PICK_SLOP) as i32;
    let active = i32::from(s.doc.active_layer.0);
    let hits: Vec<&Track> = board.tracks.iter().filter_map(|track| match track {
        BoardTrack::Track(track) if track.hit_test(at, accuracy) => Some(track),
        _ => None,
    }).collect();
    hits.iter().find(|track| track.layer.0 == active).or(hits.first()).map(|track| track.uuid)
}

fn snap(s: &mut State, point: [f32; 2], mods: Mods) -> V2 {
    let at = world(s, point);
    let Some(m) = state_of(s) else { return at };
    let mut snapper = m.snapper.clone();
    let (pos, _) = grid::best_snap(s, at, mods, &mut snapper, &|_| true);
    if let Some(m) = state_of(s) {
        m.snapper = snapper;
    }
    editor(s).mirror(s, pos)
}

fn place_call(mode: Mode, track: Kiid, at: V2, to: V2, options: &Value) -> Call {
    let mut args = json!({ "track": track.to_string(), "at": [at.x, at.y], "to": [to.x, to.y], "mode": mode.arg() });
    if let (Some(args), Some(options)) = (args.as_object_mut(), options.as_object()) {
        args.extend(options.iter().map(|(key, value)| (key.clone(), value.clone())));
    }
    Call { command: "board.place_tuning_pattern".into(), args }
}

fn preview(engine: &mut Engine, call: Call) -> Result<Pattern, String> {
    let before = engine.design().pcb().tracks.clone();
    let (_, preview) = engine.preview_batch_with(std::slice::from_ref(&call), |design, diff| {
        let ids = |changes: &[kelvin_engine::core::ItemChange]| changes.iter().filter_map(|change| Kiid::parse(&change.id)).collect::<HashSet<_>>();
        let added = ids(&diff.added);
        let board = design.pcb();
        let result = board.generators.iter().find(|g| added.contains(&g.uuid))?.pattern.clone();
        let mut lengths = std::collections::BTreeMap::<i32, f64>::new();
        let mut strokes = Vec::new();
        let mut delta = 0.0;
        for item in board.tracks.iter() {
            let BoardTrack::Track(track) = item else { continue };
            if added.contains(&track.uuid) {
                strokes.push(stroke(track));
                delta += track_length(track);
                lengths.entry(track.net).or_default();
            }
        }
        let removed = ids(&diff.removed);
        for item in before.iter() {
            if let BoardTrack::Track(track) = item && removed.contains(&track.uuid) {
                delta -= track_length(track);
            }
        }
        let skew = if result.tuning_mode == TuningMode::DiffPair && lengths.len() == 2 {
            for item in board.tracks.iter() {
                if let BoardTrack::Track(track) = item && let Some(total) = lengths.get_mut(&track.net) {
                    *total += track_length(track);
                }
            }
            Some((lengths.first_key_value()?.1 - lengths.last_key_value()?.1).abs().round() as i64)
        } else {
            None
        };
        Some((strokes, result, delta.round() as i64, skew))
    }).map_err(|failure| failure.error.to_string())?;
    let (strokes, result, added, skew) = preview.ok_or("No tuning pattern at this point.")?;
    Ok(Pattern { strokes, call, result, added, skew })
}

pub(super) fn moved_pattern(engine: &mut Engine, generator: Kiid, dx: i64, dy: i64) -> Option<MovedPattern> {
    let board = engine.design().pcb();
    let members = &board.generators.iter().find(|candidate| candidate.uuid == generator)?.members;
    let old = board.tracks.iter().filter_map(|track| match track {
        BoardTrack::Track(track) if members.contains(&track.uuid) => Some(stroke(track)),
        _ => None,
    });
    let old: Vec<Stroke> = old.collect();
    let call = Call { command: "board.move_tuning_pattern".into(), args: json!({ "id": generator.to_string(), "dx": dx, "dy": dy }) };
    let (_, new) = engine
        .preview_batch_with(&[call], |design, diff| {
            let changed: HashSet<&String> = diff.added.iter().chain(&diff.modified).map(|change| &change.id).collect();
            design.pcb().tracks.iter().filter_map(|track| match track {
                BoardTrack::Track(track) if changed.contains(&track.uuid.to_string()) => Some(stroke(track)),
                _ => None,
            }).collect::<Vec<Stroke>>()
        })
        .ok()?;
    Some(MovedPattern { old, new })
}

pub(super) fn moved_overlay(s: &State, moved: &MovedPattern) -> El {
    let c = &s.theme.c;
    let scale = super::canvas(s).points_per_nm as f32;
    let mut shape = Shape::new();
    for part in &moved.old {
        shape = stroke_line(s, shape, part, part.width as f32 * scale + 2.0, c.ground);
    }
    for part in &moved.new {
        shape = stroke_line(s, shape, part, part.width as f32 * scale + 8.0, rune::Color { a: 0.22, ..c.accent });
    }
    for part in &moved.new {
        shape = stroke_line(s, shape, part, draw_marks::stroke(part.width as f32, scale), s.layer_color(super::super::model::LayerId(part.layer as u8)));
    }
    canvas(shape).key("tune-move").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
}

fn stroke_line(s: &State, shape: Shape, stroke: &Stroke, width: f32, color: rune::Color) -> Shape {
    shape.stroke_with(stroke.points.iter().map(|&p| screen(s, editor(s).mirror(s, p))).collect::<Vec<_>>(), false, width.max(1.0), LineCap::Round, color)
}

fn refresh(s: &mut State) {
    let Some((mode, Some((track, at)), to)) = state_of(s).map(|m| (m.mode, m.picked, m.cursor)) else { return };
    let masked = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).and_then(|(_, board)| {
        board.tracks.iter().find_map(|candidate| match candidate {
            BoardTrack::Track(candidate) if candidate.uuid == track => Some(stroke(candidate)),
            _ => None,
        })
    });
    let options = options(s);
    let Some(engine) = s.engine.as_mut() else { return };
    let result = preview(engine, place_call(mode, track, at, to, &options));
    if let Some(m) = state_of(s) {
        m.preview = Some(result.map(Box::new));
        m.masked = masked;
    }
}

pub fn moved(s: &mut State, point: [f32; 2], mods: Mods) -> bool {
    let at = snap(s, point, mods);
    let hover = track_at(s, at);
    let Some(m) = state_of(s) else { return false };
    let changed = m.cursor != at || m.hover != hover;
    m.cursor = at;
    m.hover = hover;
    if changed && m.picked.is_some() {
        refresh(s);
    }
    true
}

pub fn primary(s: &mut State, d: &Drag, mods: Mods) {
    let at = snap(s, [d.x, d.y], mods);
    if !matches!(d.phase, Phase::Up) || d.cancelled() || d.dx.hypot(d.dy) > DRAG_SLOP {
        return;
    }
    click(s, at);
}

fn click(s: &mut State, at: V2) {
    let Some(m) = state_of(s) else { return };
    m.cursor = at;
    match m.picked {
        None => {
            if let Some(track) = track_at(s, at)
                && let Some(m) = state_of(s)
            {
                m.picked = Some((track, at));
                m.preview = None;
                refresh(s);
            }
        }
        Some(_) => {
            let Some(Ok(pattern)) = m.preview.take() else {
                refresh(s);
                return;
            };
            let applied = s.engine_apply(pattern.call);
            s.say_applied(&["board.place_tuning_pattern"], applied);
            if let Some(m) = state_of(s) {
                m.picked = None;
                m.preview = None;
                m.masked = None;
            }
        }
    }
}

pub fn overlay(s: &State, m: &Meander) -> Vec<El> {
    let c = &s.theme.c;
    let scale = super::canvas(s).points_per_nm as f32;
    let to_screen = |p: V2| screen(s, editor(s).mirror(s, p));
    let mut out = Vec::new();
    let mut shape = Shape::new();
    let line = |shape: Shape, stroke: &Stroke, width: f32, color: rune::Color| stroke_line(s, shape, stroke, width, color);
    if m.picked.is_none() {
        let hovered = m.hover.and_then(|id| {
            let board = s.engine.as_ref()?.design().board.as_ref().map(|(_, board)| &**board)?;
            board.tracks.iter().find_map(|track| match track {
                BoardTrack::Track(track) if track.uuid == id => Some(stroke(track)),
                _ => None,
            })
        });
        if let Some(hovered) = hovered {
            shape = line(shape, &hovered, hovered.width as f32 * scale + 8.0, rune::Color { a: 0.9, ..c.accent });
            shape = line(shape, &hovered, draw_marks::stroke(hovered.width as f32, scale), s.layer_color(super::super::model::LayerId(hovered.layer as u8)));
        }
    }
    if matches!(m.preview, Some(Ok(_))) && let Some(masked) = &m.masked {
        shape = line(shape, masked, masked.width as f32 * scale + 2.0, c.ground);
    }
    if let Some(Ok(pattern)) = &m.preview {
        for part in &pattern.strokes {
            shape = line(shape, part, part.width as f32 * scale + 8.0, rune::Color { a: 0.22, ..c.accent });
        }
        for part in &pattern.strokes {
            shape = line(shape, part, draw_marks::stroke(part.width as f32, scale), s.layer_color(super::super::model::LayerId(part.layer as u8)));
        }
    }
    out.push(canvas(shape).key("tune").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
    if let Some(Ok(pattern)) = &m.preview {
        let p = &pattern.result;
        let achieved = achieved(s, p);
        let first = match p.tuning_mode {
            TuningMode::Single => achieved,
            TuningMode::DiffPair => match pattern.skew {
                Some(skew) => format!("{achieved} · copper skew {}", length_text(s, skew as f64)),
                None => achieved,
            },
            TuningMode::DiffPairSkew => format!("{} added · {achieved}", signed(s, pattern.added)),
        };
        let lines = vec![first, target(s, p)];
        out.push(readout(s, lines, p.origin, p.end, to_screen(p.end)));
    }
    out
}

fn signed(s: &State, length: i64) -> String {
    let prefix = if length > 0 { "+" } else { "" };
    format!("{prefix}{}", length_text(s, length as f64))
}

fn achieved(s: &State, p: &TuningPattern) -> String {
    let value = length_text(s, p.tuning_length as f64);
    match p.tuning_mode {
        TuningMode::Single => value,
        TuningMode::DiffPair => format!("{value} longer path"),
        TuningMode::DiffPairSkew => format!("skew {value}"),
    }
}

fn target(s: &State, p: &TuningPattern) -> String {
    let skew = p.tuning_mode == TuningMode::DiffPairSkew;
    let unset = i64::from(generator::SKEW_UNCONSTRAINED);
    let (value, limit) = if skew { (i64::from(p.target_skew.opt), unset) } else { (p.target_length.opt, generator::LENGTH_UNCONSTRAINED) };
    if p.is_time_domain {
        let (delay, limit) = if skew { (i64::from(p.target_skew_delay.opt), unset) } else { (p.target_delay.opt, generator::DELAY_UNCONSTRAINED) };
        if delay != limit {
            return format!("Target {} ps · {}", delay as f64 / 1e6, status_word(p.status));
        }
    }
    if value == limit {
        return "No length target".into();
    }
    format!("Target {} ({})", length_text(s, value as f64), signed(s, p.tuning_length - value))
}

pub(crate) fn tuning_detail(s: &State, moved: bool) -> Option<String> {
    let id = Kiid::parse(s.last_output["id"].as_str()?)?;
    let board = s.engine.as_ref()?.design().pcb();
    let generator = board.generators.iter().find(|g| g.uuid == id)?;
    let p = &generator.pattern;
    let value = achieved(s, p);
    let targeted = p.is_time_domain || p.target_length.opt != generator::LENGTH_UNCONSTRAINED || p.tuning_mode != TuningMode::Single;
    if moved || !targeted {
        let members: HashSet<_> = generator.members.iter().copied().collect();
        let count = board.tracks.iter().filter(|t| matches!(t, BoardTrack::Track(track) if members.contains(&track.uuid))).count();
        Some(format!("Track retuned to {value} ({count} segments/arcs)"))
    } else {
        Some(format!("{value} · {}", target(s, p)))
    }
}

fn length_text(s: &State, length: f64) -> String {
    let text = dimension_label("", length, units(s), true);
    match text.strip_prefix('-') {
        Some(rest) if rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').all(|c| c == '0' || c == '.') => rest.to_owned(),
        _ => text,
    }
}

fn status_word(status: TuningStatus) -> &'static str {
    match status {
        TuningStatus::TooLong => "too long",
        TuningStatus::TooShort => "too short",
        TuningStatus::Tuned => "tuned",
    }
}

pub(super) fn pointer_hint(m: &Meander) -> Option<&'static str> {
    match &m.preview {
        Some(Ok(_)) => Some("Click to place · Esc to cancel"),
        Some(Err(_)) => None,
        None => Some("Click a track to tune"),
    }
}

pub fn status(s: &State, m: &Meander) -> String {
    let name = s.keymap.binding(m.mode.action()).name.clone();
    match (m.picked, &m.preview) {
        (None, _) => format!("{name} · click the track to tune"),
        (Some(_), Some(Err(reason))) => format!("{name} · {reason} · Esc picks again"),
        (Some(_), _) => format!("{name} · move to set the end and the side · click places it · Esc picks again"),
    }
}

fn candidate(s: &mut State, mode: Mode, only: Option<&[Kiid]>) -> Option<(Kiid, V2, V2)> {
    let engine = s.engine.as_mut()?;
    let board = engine.design().board.as_ref().map(|(_, board)| &**board)?;
    let mut straight: Vec<(Kiid, V2, V2, i64)> = board
        .tracks
        .iter()
        .filter_map(|track| match track {
            BoardTrack::Track(track) if track.mid.is_none() && only.is_none_or(|only| only.contains(&track.uuid)) && !board.generators.iter().any(|generator| generator.members.contains(&track.uuid)) => {
                let length = i64::from((track.end - track.start).euclidean_norm());
                Some((track.uuid, track.start, track.end, length))
            }
            _ => None,
        })
        .filter(|(_, _, _, length)| *length > 8_000_000)
        .collect();
    straight.sort_by_key(|(_, _, _, length)| std::cmp::Reverse(*length));
    for (track, start, end, _) in straight.into_iter().take(40) {
        let along = |t: f64| V2::new((f64::from(start.x) + f64::from(end.x - start.x) * t) as i32, (f64::from(start.y) + f64::from(end.y - start.y) * t) as i32);
        let (dx, dy) = (f64::from(end.x - start.x), f64::from(end.y - start.y));
        let norm = dx.hypot(dy);
        let side = V2::new((-dy / norm * 1_500_000.0) as i32, (dx / norm * 1_500_000.0) as i32);
        let (at, to) = (along(0.25), along(0.8) + side);
        if preview(engine, place_call(mode, track, at, to, &json!({}))).is_ok_and(|pattern| pattern.strokes.len() > 3) {
            return Some((track, at, to));
        }
    }
    None
}

pub fn place_patterns(s: &mut State, count: usize) {
    for _ in 0..count {
        let Some((track, at, to)) = candidate(s, Mode::Single, None) else { return };
        s.engine_call(place_call(Mode::Single, track, at, to, &json!({})));
    }
}

fn scene_drag(s: &mut State) {
    place_patterns(s, 1);
    let Some(generator) = s.engine.as_ref().and_then(|engine| engine.design().pcb().generators.last().cloned()) else { return };
    let origin = generator.pattern.origin;
    let canvas = &mut s.canvases[super::super::BOARD];
    canvas.center = [f64::from(origin.x), f64::from(origin.y)];
    canvas.points_per_nm = 700.0 / 24_000_000.0;
    s.set_selection(generator.members.iter().take(1).copied().collect());
    s.ui.pointer = Some(screen(s, origin));
    s.run(Action::Move);
    super::edit::moved(s, screen(s, origin + V2::new(4_000_000, 4_000_000)), Mods::default());
}

fn scene_click(s: &mut State) {
    place_patterns(s, 1);
    let Some(generator) = s.engine.as_ref().and_then(|engine| engine.design().pcb().generators.last().cloned()) else { return };
    let Some(BoardTrack::Track(member)) = s.engine.as_ref().and_then(|engine| engine.design().pcb().tracks.iter().find(|track| track.uuid() == generator.members[0]).cloned()) else { return };
    let middle = V2::new((member.start.x + member.end.x) / 2, (member.start.y + member.end.y) / 2);
    let canvas = &mut s.canvases[super::super::BOARD];
    canvas.center = [f64::from(generator.pattern.origin.x), f64::from(generator.pattern.origin.y)];
    canvas.points_per_nm = 700.0 / 24_000_000.0;
    super::select::select_point(s, screen(s, middle), super::select::Modifiers::default());
}

pub fn scene(s: &mut State, state: &str) {
    s.ui.view = super::super::View::Board;
    match state {
        "drag" => return scene_drag(s),
        "click" => return scene_click(s),
        _ => {}
    }
    let (mode, state) = match state.split_once('-') {
        Some(("pair", rest)) => (Mode::DiffPair, rest),
        Some(("skew", rest)) => (Mode::DiffPairSkew, rest),
        _ => (Mode::Single, state),
    };
    let fixture = if mode == Mode::Single { Vec::new() } else { super::pair_fixture::add(s) };
    start(s, mode);
    let Some((track, at, to)) = candidate(s, mode, Some(&fixture).filter(|fixture| !fixture.is_empty()).map(Vec::as_slice)) else { return };
    let centre = V2::new((at.x + to.x) / 2, (at.y + to.y) / 2);
    let canvas = &mut s.canvases[super::super::BOARD];
    canvas.center = [f64::from(centre.x), f64::from(centre.y)];
    canvas.points_per_nm = 700.0 / f64::from((to - at).euclidean_norm().max(8_000_000) as i32) / 1.4;
    match state {
        "hover" => {
            let point = screen(s, at);
            s.ui.pointer = Some(point);
            moved(s, point, Mods::default());
        }
        _ => {
            s.ui.pointer = Some(screen(s, editor(s).mirror(s, to)));
            let Some(m) = state_of(s) else { return };
            m.picked = Some((track, at));
            m.cursor = to;
            refresh(s);
            if mode != Mode::DiffPairSkew && let Some(Ok(preview)) = state_of(s).and_then(|m| m.preview.as_ref()) {
                let target = preview.result.tuning_length / 1_000_000 * 1_000_000;
                s.tools.tuning = Some(Box::new(json!({ "override_custom_rules": true, "target_length": target })));
                refresh(s);
            }
            if state == "commit" {
                click(s, to);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_clicks_place_a_tuning_pattern_in_one_step_and_escape_goes_back_one_stage() {
        let path = std::path::Path::new(crate::test_ref::corpus("kicad/qa/data/pcbnew/tuning_generators_load_save.kicad_pcb"));
        let mut s = State::blank();
        s.install(crate::shell::open::open(path, s.look(), None).unwrap());
        s.ui.view = crate::shell::View::Board;
        let generators = |s: &State| s.engine.as_ref().unwrap().design().pcb().generators.len();
        let before = generators(&s);
        start(&mut s, Mode::Single);
        let (track, at, to) = candidate(&mut s, Mode::Single, None).expect("the board has a track that takes a pattern");
        click(&mut s, at + V2::new(0, 0));
        assert_eq!(state_of(&mut s).unwrap().picked.map(|(id, _)| id), Some(track), "the first click picks the track under it");
        assert!(matches!(state_of(&mut s).unwrap().preview, Some(Ok(_))), "the picked track shows a preview");
        cancel(&mut s);
        assert!(state_of(&mut s).is_some_and(|m| m.picked.is_none()), "Esc goes back to picking");
        click(&mut s, at);
        state_of(&mut s).unwrap().cursor = to;
        refresh(&mut s);
        let preview = state_of(&mut s).unwrap().preview.as_ref().unwrap().as_ref().unwrap().result.clone();
        click(&mut s, at);
        let placed = &s.engine.as_ref().unwrap().design().pcb().generators.last().unwrap().pattern;
        assert_eq!((placed.end, placed.tuning_length), (preview.end, preview.tuning_length), "release jitter must not change the preview");
        assert_eq!(generators(&s), before + 1);
        assert!(state_of(&mut s).is_some_and(|m| m.picked.is_none()), "the tool waits for the next track");
        s.engine.as_mut().unwrap().undo().unwrap();
        assert_eq!(generators(&s), before, "the pattern and its tracks are one undo step");
        cancel(&mut s);
        assert!(s.tools.active.is_none(), "a second Esc ends the tool");
    }

}
