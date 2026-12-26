use std::collections::HashMap;

use crate::font::strings::unescape_string;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::project::project_file::ProjectFile;

use super::board::Board;
use super::design_settings::BoardDesignSettings;
use super::drc::dp_suffix::match_dp_suffix;
use super::impedance::pours;
use super::item_bbox::pad_bbox;
use super::layer::{PcbLayerId, UNDEFINED_LAYER};
use super::length_delay::tuning_profiles::{DelayProfileTrackPropagationEntry, ProfileType, TuningProfile};
use super::net_settings::NetSettings;
use super::pad::Pad;
use super::track::{BoardTrack, Track};
use super::zone::Zone;

const WIDTH_TOLERANCE: f64 = 0.05;
const GAP_TOLERANCE: f64 = 0.10;
const LEAST_DIFFERENCE: f64 = 5_000.0;
const NECK: f64 = 1_000_000.0;
const STUB: f64 = 100_000.0;
const COUPLED_LEAST: f64 = 500_000.0;
const SAMPLE: f64 = 100_000.0;
const HOLE_LEAST: f64 = 250_000.0;
const HOLE_REACH: f64 = 600_000.0;
const SAME_SPOT: f64 = 1_500_000.0;
const BANDS: i64 = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    Width,
    Gap,
    NoPlane,
}

impl MarkKind {
    pub fn id(self) -> &'static str {
        match self {
            MarkKind::Width => "width",
            MarkKind::Gap => "gap",
            MarkKind::NoPlane => "no_plane",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub kind: MarkKind,
    pub net: i32,
    pub layer: PcbLayerId,
    pub at: V2,
    pub item: Kiid,
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    pub marks: Vec<Mark>,
    pub nets: Vec<i32>,
    pub unfilled: bool,
}

struct Fill {
    low: i64,
    step: i64,
    bands: Vec<Vec<(V2, V2)>>,
}

impl Fill {
    fn of<'a>(outlines: impl Iterator<Item = &'a [V2]> + Clone) -> Option<Fill> {
        let ys = || outlines.clone().flatten().map(|point| i64::from(point.y));
        let (low, high) = (ys().min()?, ys().max()?);
        let step = (high - low) / BANDS + 1;
        let mut bands = vec![Vec::new(); BANDS as usize];
        for points in outlines {
            for i in 0..points.len() {
                let (a, b) = (points[i], points[(i + 1) % points.len()]);
                if a.y == b.y {
                    continue;
                }
                let from = (i64::from(a.y.min(b.y)) - low) / step;
                let to = (i64::from(a.y.max(b.y)) - low) / step;
                for band in &mut bands[from as usize..=to as usize] {
                    band.push((a, b));
                }
            }
        }
        Some(Fill { low, step, bands })
    }

    fn holds(&self, x: f64, y: f64) -> bool {
        let band = (y as i64 - self.low).div_euclid(self.step);
        let Some(edges) = usize::try_from(band).ok().and_then(|band| self.bands.get(band)) else { return false };
        edges.iter().fold(false, |inside, &(a, b)| {
            let (ax, ay, bx, by) = (f64::from(a.x), f64::from(a.y), f64::from(b.x), f64::from(b.y));
            if (ay > y) == (by > y) {
                return inside;
            }
            inside != (x < (bx - ax) * (y - ay) / (by - ay) + ax)
        })
    }
}

#[derive(Default)]
struct Plane {
    copper: Vec<Fill>,
    outlines: Vec<Fill>,
}

impl Plane {
    fn of(zones: &[&Zone], layer: PcbLayerId) -> Plane {
        let mut plane = Plane::default();
        for zone in zones.iter().filter(|zone| zone.layers.contains(layer)) {
            let drawn = || zone.outline.iter().map(|chain| chain.points.as_slice());
            let outline = Fill::of(drawn());
            match zone.fills.get(&layer) {
                Some(fill) => plane.copper.extend(Fill::of(fill.outlines.iter().map(|chain| chain.points.as_slice()))),
                None if !zone.is_filled => plane.copper.extend(Fill::of(drawn())),
                None => {}
            }
            plane.outlines.extend(outline);
        }
        plane
    }
}

#[derive(Clone, Copy)]
struct Line {
    a: [f64; 2],
    b: [f64; 2],
}

fn point(p: V2) -> [f64; 2] {
    [f64::from(p.x), f64::from(p.y)]
}

fn at(p: [f64; 2]) -> V2 {
    V2::new(p[0].round() as i32, p[1].round() as i32)
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn lerp(a: [f64; 2], b: [f64; 2], t: f64) -> [f64; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

fn path(track: &Track) -> (Vec<[f64; 2]>, f64) {
    let Some(mid) = track.mid else {
        let (a, b) = (point(track.start), point(track.end));
        let length = distance(a, b);
        let steps = (length / SAMPLE).ceil().max(1.0) as usize;
        return ((0..=steps).map(|i| lerp(a, b, i as f64 / steps as f64)).collect(), length);
    };
    let arc = ShapeArc::new(track.start, mid, track.end, track.width);
    let (centre, radius, length) = (point(arc.center()), arc.radius(), arc.length());
    let (from, sweep) = (arc.start_angle().as_radians(), arc.central_angle().as_radians());
    let steps = (length / SAMPLE).ceil().max(1.0) as usize;
    let points = (0..=steps).map(|i| {
        let angle = from + sweep * i as f64 / steps as f64;
        [centre[0] + radius * angle.cos(), centre[1] + radius * angle.sin()]
    });
    (points.collect(), length)
}

pub fn mm(nm: f64) -> String {
    let text = format!("{:.3}", nm / 1e6);
    format!("{} mm", text.trim_end_matches('0').trim_end_matches('.'))
}

fn overlap(p: Line, q: Line) -> Option<(f64, f64, [f64; 2])> {
    let length = distance(p.a, p.b);
    let other = distance(q.a, q.b);
    if length <= 0.0 || other <= 0.0 {
        return None;
    }
    let u = [(p.b[0] - p.a[0]) / length, (p.b[1] - p.a[1]) / length];
    let v = [(q.b[0] - q.a[0]) / other, (q.b[1] - q.a[1]) / other];
    if (u[0] * v[1] - u[1] * v[0]).abs() > 0.02 {
        return None;
    }
    let along = |point: [f64; 2]| (point[0] - p.a[0]) * u[0] + (point[1] - p.a[1]) * u[1];
    let (x, y) = (along(q.a), along(q.b));
    let (from, to) = (x.min(y).max(0.0), x.max(y).min(length));
    if to <= from {
        return None;
    }
    let across = ((q.a[0] - p.a[0]) * -u[1] + (q.a[1] - p.a[1]) * u[0]).abs();
    Some((to - from, across, lerp(p.a, p.b, (from + to) / 2.0 / length)))
}

struct Hole<'a> {
    at: [f64; 2],
    reach: f64,
    pad: Option<&'a Pad>,
}

struct Wanted<'a> {
    profile: &'a TuningProfile,
    partner: Option<i32>,
}

fn wanted<'a>(board: &Board, settings: &'a BoardDesignSettings, classes: &NetSettings) -> HashMap<i32, Wanted<'a>> {
    let codes: HashMap<&str, i32> = board.nets.iter().zip(0..).skip(1).map(|(name, code)| (name.as_str(), code)).collect();
    board
        .nets
        .iter()
        .zip(0..)
        .skip(1)
        .filter_map(|(name, code)| {
            let class = classes.effective_net_class(name);
            let profile = settings.tuning_profiles.iter().find(|profile| class.has_tuning_profile() && profile.profile_name == class.tuning_profile && profile.target_impedance > 0.0)?;
            let (polarity, complement, _) = match_dp_suffix(name);
            let partner = codes.get(complement.as_str()).copied().filter(|_| polarity != 0);
            Some((code, Wanted { profile, partner }))
        })
        .collect()
}

pub fn signal_marks(board: &Board, project: Option<&ProjectFile>, length_text: impl Fn(f64) -> String) -> Marks {
    let settings = BoardDesignSettings::load(project, board);
    let classes = NetSettings::load(project, &board.legacy);
    let wanted = wanted(board, &settings, &classes);
    let mut result = Marks { nets: wanted.keys().copied().collect(), ..Marks::default() };
    result.nets.sort_unstable();
    if wanted.is_empty() {
        return result;
    }
    let zones: Vec<&Zone> = pours(board).collect();
    let tracks: Vec<&Track> = board
        .tracks
        .iter()
        .filter_map(|track| match track {
            BoardTrack::Track(track) if wanted.contains_key(&track.net) => Some(track),
            _ => None,
        })
        .collect();
    let mut planes: HashMap<PcbLayerId, Plane> = HashMap::new();
    let mut holes: HashMap<i32, Vec<Hole>> = HashMap::new();
    let mut pads: HashMap<i32, Vec<([f64; 2], [f64; 2])>> = HashMap::new();
    for track in &board.tracks {
        if let BoardTrack::Via(via) = track
            && wanted.contains_key(&via.net)
        {
            holes.entry(via.net).or_default().push(Hole { at: point(via.pos), reach: f64::from(via.width(via.top_layer())) / 2.0 + HOLE_REACH, pad: None });
        }
    }
    for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| wanted.contains_key(&pad.net)) {
        let bounds = pad_bbox(pad, board.design.max_error);
        let (lo, hi) = (V2::new(bounds.left(), bounds.top()), V2::new(bounds.right(), bounds.bottom()));
        pads.entry(pad.net).or_default().push((point(lo), point(hi)));
        let middle = lerp(point(lo), point(hi), 0.5);
        holes.entry(pad.net).or_default().push(Hole { at: middle, reach: distance(point(lo), point(hi)) / 2.0 + HOLE_REACH, pad: Some(pad) });
    }
    let name = |net: i32| unescape_string(board.net_name(net).trim_start_matches('/'));
    let mut marks = Vec::new();
    for track in &tracks {
        let want = &wanted[&track.net];
        let (points, length) = path(track);
        let middle = at(points[points.len() / 2]);
        let mut push = |kind, at, title: String, detail: String| marks.push(Mark { kind, net: track.net, layer: track.layer, at, item: track.uuid, title, detail });
        let layer = board.layer_name(track.layer);
        let ohms = want.profile.target_impedance;
        let Some(entry) = want.profile.track_propagation_entries.iter().find(|entry| entry.signal_layer == track.layer && entry.width > 0) else {
            push(MarkKind::NoPlane, middle, format!("{} has no ground plane to run over on {layer}", name(track.net)), format!("The {ohms} ohm rule has no width for {layer}. Route it on a layer next to a plane."));
            continue;
        };
        let target = f64::from(entry.width);
        let width = f64::from(track.width);
        if length >= STUB && (width - target).abs() > (target * WIDTH_TOLERANCE).max(LEAST_DIFFERENCE) {
            let near_pad = |p: V2| {
                let p = point(p);
                pads.get(&track.net).is_some_and(|pads| pads.iter().any(|(lo, hi)| p[0] >= lo[0] && p[0] <= hi[0] && p[1] >= lo[1] && p[1] <= hi[1]))
            };
            let neck = width < target && length <= NECK && (near_pad(track.start) || near_pad(track.end));
            if !neck {
                push(MarkKind::Width, middle, format!("{} is {} wide, not {}", name(track.net), length_text(width), length_text(target)), format!("On {layer}, {} of track. {ohms} ohm needs {} here.", length_text(length), length_text(target)));
            }
        }
        if let Some((gap, place)) = gap_at(want, entry, track, &tracks) {
            let target = f64::from(entry.diff_pair_gap);
            push(MarkKind::Gap, at(place), format!("{} and its pair are {} apart, not {}", name(track.net), length_text(gap), length_text(target)), format!("On {layer}. {ohms} ohm needs a gap of {}.", length_text(target)));
        }
        let references = [entry.top_reference_layer, entry.bottom_reference_layer];
        for reference in references.into_iter().filter(|&layer| layer != UNDEFINED_LAYER) {
            let plane = planes.entry(reference).or_insert_with(|| Plane::of(&zones, reference));
            let under = board.layer_name(reference);
            if plane.outlines.is_empty() {
                push(MarkKind::NoPlane, middle, format!("{} has no plane under it", name(track.net)), format!("{under} holds no copper zone, so there is no plane below this {layer} track."));
                continue;
            }
            let near: Vec<&Hole> = [Some(track.net), want.partner].into_iter().flatten().filter_map(|net| holes.get(&net)).flatten().filter(|hole| hole.pad.is_none_or(|pad| pad.is_on_layer(reference))).collect();
            let step = length / (points.len() - 1).max(1) as f64;
            let mut run: Vec<[f64; 2]> = Vec::new();
            for (i, &p) in points.iter().chain([&[f64::NAN; 2]]).enumerate() {
                let open = i < points.len() && !plane.copper.iter().any(|fill| fill.holds(p[0], p[1])) && !near.iter().any(|hole| distance(hole.at, p) <= hole.reach);
                if open {
                    run.push(p);
                    continue;
                }
                let gap = run.len().saturating_sub(1) as f64 * step;
                if gap >= HOLE_LEAST {
                    let middle = run[run.len() / 2];
                    let inside = plane.outlines.iter().any(|fill| fill.holds(middle[0], middle[1]));
                    let why = if inside { format!("There is a gap in the plane on {under}.") } else { format!("The plane on {under} does not reach here.") };
                    push(MarkKind::NoPlane, at(middle), format!("{} has no solid plane under {}", name(track.net), length_text(gap)), why);
                }
                run.clear();
            }
        }
    }
    result.unfilled = !planes.is_empty() && zones.iter().any(|zone| !zone.is_filled && planes.keys().any(|&layer| zone.layers.contains(layer)));
    for mark in marks {
        let near = |known: &Mark| known.kind == mark.kind && known.net == mark.net && known.layer == mark.layer && distance(point(known.at), point(mark.at)) <= SAME_SPOT;
        if !result.marks.iter().any(near) {
            result.marks.push(mark);
        }
    }
    result
}

fn gap_at(want: &Wanted, entry: &DelayProfileTrackPropagationEntry, track: &Track, tracks: &[&Track]) -> Option<(f64, [f64; 2])> {
    let partner = want.partner.filter(|_| want.profile.type_ == ProfileType::Differential && entry.diff_pair_gap > 0 && track.mid.is_none())?;
    if track.net > partner {
        return None;
    }
    let line = |track: &Track| Line { a: point(track.start), b: point(track.end) };
    let target = f64::from(entry.diff_pair_gap);
    let (gap, place) = tracks
        .iter()
        .filter(|other| other.net == partner && other.layer == track.layer && other.mid.is_none())
        .filter_map(|other| {
            let (shared, across, place) = overlap(line(track), line(other))?;
            (shared >= COUPLED_LEAST).then(|| (across - f64::from(track.width + other.width) / 2.0, place))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))?;
    let coupled = gap <= (target * 4.0).max(1_000_000.0);
    (coupled && (gap - target).abs() > (target * GAP_TOLERANCE).max(LEAST_DIFFERENCE)).then_some((gap, place))
}
