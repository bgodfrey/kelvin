use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use kelvin_engine::ax::review::{ReviewArgs, Severity};
use kelvin_engine::core::{Engine, share_of};
use kelvin_engine::geom::V2;
use kelvin_engine::geom::seg::Seg;
use kelvin_engine::geom::shape::ErrorLoc;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::drc::dp_suffix::match_dp_suffix;
use kelvin_engine::pcb::footprint_courtyard::courtyard;
use kelvin_engine::pcb::layer::{B_CRTYD, F_CRTYD, PcbLayerId};
use kelvin_engine::pcb::pad::{Pad, PadAttrib};
use kelvin_engine::pcb::track::{BoardTrack, ViaType};
use kelvin_engine::sch::connectivity::netclass::NetClasses;
use serde_json::{Value, json};

use super::geometry::{self, Area, Obstacle, Obstacles, Shape};
use crate::route_bench::track_length;

mod power;
pub(super) mod spacing;

const SAMPLE_NM: f64 = 250_000.0;
const MARGIN_CAP: f64 = 3.0;
const ACUTE_BELOW_DEGREES: f64 = 89.0;

struct Piece {
    net: i32,
    layer: PcbLayerId,
    seg: Seg,
    length: f64,
    arc: bool,
    first: V2,
    last: V2,
}

pub(super) fn codes(board: &Board, names: &BTreeSet<String>) -> BTreeSet<i32> {
    names.iter().filter_map(|name| board.find_net_by_name(name)).collect()
}

pub(super) fn changed(before: &Board, after: &Board) -> usize {
    let codes: BTreeMap<&str, i32> = before.nets.iter().enumerate().map(|(code, name)| (name.as_str(), code as i32)).collect();
    let now: BTreeMap<_, BoardTrack> = after
        .tracks
        .iter()
        .map(|track| {
            let code = codes.get(after.nets[track.net() as usize].as_str()).copied().unwrap_or(-1);
            let mut track = track.clone();
            match &mut track {
                BoardTrack::Track(t) => t.net = code,
                BoardTrack::Via(v) => v.net = code,
            }
            (track.uuid(), track)
        })
        .collect();
    before.tracks.iter().filter(|track| now.get(&track.uuid()) != Some(*track)).count()
}

fn pieces(board: &Board, nets: Option<&BTreeSet<i32>>) -> Vec<Piece> {
    let mut found = Vec::new();
    for track in &board.tracks {
        let BoardTrack::Track(t) = track else { continue };
        if nets.is_some_and(|nets| !nets.contains(&t.net)) {
            continue;
        }
        found.push(Piece { net: t.net, layer: t.layer, seg: Seg::new(t.start, t.end), length: track_length(track), arc: t.mid.is_some(), first: t.mid.unwrap_or(t.end), last: t.mid.unwrap_or(t.start) });
    }
    found
}

fn shares(pieces: &[Piece], out: &mut BTreeMap<&'static str, f64>) {
    let (mut hv, mut diagonal, mut total) = (0.0, 0.0, 0.0);
    for piece in pieces {
        total += piece.length;
        if piece.arc {
            continue;
        }
        let (dx, dy) = ((piece.seg.b.x - piece.seg.a.x).abs(), (piece.seg.b.y - piece.seg.a.y).abs());
        if dx == 0 || dy == 0 {
            hv += piece.length;
        } else if dx == dy {
            diagonal += piece.length;
        }
    }
    let share = |part: f64| if total > 0.0 { part / total } else { 0.0 };
    out.insert("hv_share", share(hv));
    out.insert("diag45_share", share(diagonal));
    out.insert("other_share", share(total - hv - diagonal));
    out.insert("segment_count", pieces.len() as f64);
}

fn corners(pieces: &[Piece], out: &mut BTreeMap<&'static str, f64>) {
    let mut ends: BTreeMap<(i32, PcbLayerId, i32, i32), Vec<V2>> = BTreeMap::new();
    for piece in pieces {
        ends.entry((piece.net, piece.layer, piece.seg.a.x, piece.seg.a.y)).or_default().push(piece.first - piece.seg.a);
        ends.entry((piece.net, piece.layer, piece.seg.b.x, piece.seg.b.y)).or_default().push(piece.last - piece.seg.b);
    }
    let (mut bends, mut acute) = (0, 0);
    for directions in ends.values().filter(|directions| directions.len() > 1) {
        let angles: Vec<f64> = directions.iter().enumerate().flat_map(|(i, &a)| directions[i + 1..].iter().map(move |&b| geometry::angle_between(a, b))).collect();
        if angles.iter().any(|&angle| angle > 0.5 && angle < 179.5) {
            bends += 1;
        }
        if angles.iter().any(|&angle| angle < ACUTE_BELOW_DEGREES) {
            acute += 1;
        }
    }
    out.insert("bend_count", f64::from(bends));
    out.insert("acute_junctions", f64::from(acute));
}

fn self_crossings(pieces: &[Piece]) -> usize {
    let mut by_net: BTreeMap<(i32, PcbLayerId), Vec<Seg>> = BTreeMap::new();
    for piece in pieces {
        by_net.entry((piece.net, piece.layer)).or_default().push(piece.seg);
    }
    by_net.values().map(|segs| segs.iter().enumerate().map(|(i, &a)| segs[i + 1..].iter().filter(|&&b| geometry::properly_intersect(a, b)).count()).sum::<usize>()).sum()
}

fn courtyard_areas(board: &Board) -> Vec<(Area, f64, BTreeSet<i32>)> {
    let mut areas = Vec::new();
    for footprint in &board.footprints {
        let nets: BTreeSet<i32> = footprint.pads.iter().map(|pad| pad.net).collect();
        for layer in [F_CRTYD, B_CRTYD] {
            let polygon = courtyard(footprint, layer);
            areas.extend((0..polygon.outline_count()).filter_map(|at| Area::new(polygon.coutline(at).cpoints())).map(|area| (area, footprint.orient.degrees(), nets.clone())));
        }
    }
    areas
}

fn courtyard_crossings(board: &Board, pieces: &[Piece], out: &mut BTreeMap<&'static str, f64>) {
    let areas = courtyard_areas(board);
    let (mut crossing_mm, mut unrelated, mut skew) = (0.0, 0, 0);
    for piece in pieces {
        let direction = piece.seg.b - piece.seg.a;
        let degrees = f64::from(direction.y).atan2(f64::from(direction.x)).to_degrees();
        let (mut foreign, mut slanted) = (false, false);
        for (area, orientation, nets) in &areas {
            if !area.touches(piece.seg) {
                continue;
            }
            let off = (degrees - orientation).rem_euclid(45.0);
            foreign |= !nets.contains(&piece.net);
            slanted |= off > 0.5 && off < 44.5;
        }
        unrelated += usize::from(foreign);
        skew += usize::from(slanted);
        if foreign || slanted {
            crossing_mm += piece.length / 1e6;
        }
    }
    out.insert("courtyard_diagonal_crossing_mm", crossing_mm);
    out.insert("courtyard_unrelated_segments", unrelated as f64);
    out.insert("courtyard_off_angle_segments", skew as f64);
}

fn pad_areas(pad: &Pad, layer: PcbLayerId, max_error: i32) -> Vec<Area> {
    let mut polygon = ShapePolySet::new();
    pad.transform_shape_to_polygon(&mut polygon, layer, 0, max_error, ErrorLoc::Inside, max_error);
    (0..polygon.outline_count()).filter_map(|at| Area::new(polygon.coutline(at).cpoints())).collect()
}

fn via_layers(board: &Board, track: &BoardTrack) -> Vec<PcbLayerId> {
    let stack = board.enabled_layers.cu_stack();
    let BoardTrack::Via(via) = track else { return Vec::new() };
    if via.via_type == ViaType::Through {
        return stack;
    }
    let at = |layer| stack.iter().position(|&known| known == layer).unwrap_or(0);
    let (a, b) = (at(via.padstack.drill.start), at(via.padstack.drill.end));
    stack[a.min(b)..=a.max(b)].to_vec()
}

fn obstacles(board: &Board) -> BTreeMap<PcbLayerId, Obstacles> {
    let stack = board.enabled_layers.cu_stack();
    let mut items: BTreeMap<PcbLayerId, Vec<Obstacle>> = stack.iter().map(|&layer| (layer, Vec::new())).collect();
    for track in &board.tracks {
        match track {
            BoardTrack::Track(t) => {
                if let Some(list) = items.get_mut(&t.layer) {
                    list.push(Obstacle { net: t.net, shape: Shape::Segment(Seg::new(t.start, t.end), t.width / 2) });
                }
            }
            BoardTrack::Via(via) => {
                for layer in via_layers(board, track) {
                    if let Some(list) = items.get_mut(&layer) {
                        list.push(Obstacle { net: via.net, shape: Shape::Segment(Seg::new(via.pos, via.pos), via.width(layer) / 2) });
                    }
                }
            }
        }
    }
    for pad in board.footprints.iter().flat_map(|footprint| footprint.pads.iter()).filter(|pad| pad.attribute != PadAttrib::Npth) {
        for &layer in stack.iter().filter(|&&layer| pad.is_on_layer(layer)) {
            let areas = pad_areas(pad, layer, board.design.max_error);
            if let Some(list) = items.get_mut(&layer) {
                list.extend(areas.into_iter().map(|area| Obstacle { net: pad.net, shape: Shape::Area(area) }));
            }
        }
    }
    items.into_iter().map(|(layer, items)| (layer, Obstacles::new(items))).collect()
}

fn minimum_clearance(project: &Path) -> Option<i32> {
    let text = std::fs::read_to_string(project).ok()?;
    let file: Value = serde_json::from_str(&text).ok()?;
    let board = file["board"]["design_settings"]["rules"]["min_clearance"].as_f64().filter(|&mm| mm > 0.0);
    let default_class = || file["net_settings"]["classes"].as_array()?.iter().find(|class| class["name"] == "Default")?["clearance"].as_f64().filter(|&mm| mm > 0.0);
    board.or_else(default_class).map(|millimetres| (millimetres * 1e6).round() as i32)
}

fn margins(board: &Board, clearance: i32, nets: Option<&BTreeSet<i32>>, out: &mut BTreeMap<&'static str, f64>) {
    let layers = obstacles(board);
    let reach = (f64::from(clearance) * MARGIN_CAP) as i32;
    let mut found: Vec<f64> = board
        .tracks
        .iter()
        .filter_map(|track| match track {
            BoardTrack::Track(t) if nets.is_none_or(|nets| nets.contains(&t.net)) => {
                let gap = layers.get(&t.layer)?.nearest_gap(Seg::new(t.start, t.end), t.width / 2, t.net, reach);
                Some(gap.map_or(MARGIN_CAP, |gap| (gap / f64::from(clearance)).min(MARGIN_CAP)))
            }
            _ => None,
        })
        .collect();
    found.sort_by(f64::total_cmp);
    if !found.is_empty() {
        out.insert("dfm_margin_median", crate::route_bench::percentile(&found, 0.5));
        out.insert("dfm_margin_p10", crate::route_bench::percentile(&found, 0.1));
    }
}

fn plane_crossings(board: &Board, pieces: &[Piece]) -> usize {
    let mut fills: BTreeMap<PcbLayerId, Vec<(i32, Area)>> = BTreeMap::new();
    for zone in board.zones.iter().filter(|zone| !zone.is_rule_area && zone.net > 0) {
        for (&layer, fill) in &zone.fills {
            fills.entry(layer).or_default().extend(fill.outlines.iter().filter_map(|outline| Area::new(&outline.points)).map(|area| (zone.net, area)));
        }
    }
    let pour_nets: BTreeSet<i32> = fills.values().flatten().map(|(net, _)| *net).collect();
    let stack = board.enabled_layers.cu_stack();
    let mut events = 0;
    for piece in pieces.iter().filter(|piece| !pour_nets.contains(&piece.net)) {
        let Some(at) = stack.iter().position(|&layer| layer == piece.layer) else { continue };
        let planes: Vec<&Vec<(i32, Area)>> = [at.checked_sub(1), Some(at + 1)].into_iter().flatten().filter_map(|i| stack.get(i)).filter_map(|layer| fills.get(layer)).filter(|areas| !areas.is_empty()).collect();
        if planes.is_empty() {
            continue;
        }
        let steps = (geometry::length(piece.seg) / SAMPLE_NM).ceil().max(1.0) as usize;
        let mut previous: Option<Option<i32>> = None;
        for step in 0..=steps {
            let at = geometry::point_at(piece.seg, step as f64 / steps as f64);
            let under = planes.iter().find_map(|areas| areas.iter().find(|(_, area)| area.contains(at)).map(|(net, _)| *net));
            let crossed = match (previous, under) {
                (None, None) => true,
                (Some(Some(_)), None) => true,
                (Some(Some(before)), Some(now)) => before != now,
                _ => false,
            };
            events += usize::from(crossed);
            previous = Some(under);
        }
    }
    events
}

fn tombstones(engine: &Engine) -> Option<usize> {
    let args = ReviewArgs { checks: Some(vec!["thermal".to_string()]), ..ReviewArgs::default() };
    let review = engine.ax().review(&args).ok()?;
    Some(review.all.iter().filter(|finding| finding.severity == Severity::Advisory).count())
}

fn net_lengths(board: &Board) -> BTreeMap<String, f64> {
    let mut found: BTreeMap<String, f64> = BTreeMap::new();
    for track in board.tracks.iter().filter(|track| matches!(track, BoardTrack::Track(_))) {
        *found.entry(board.nets[track.net() as usize].clone()).or_default() += track_length(track);
    }
    found
}

fn die_length(board: &Board, net: i32) -> f64 {
    board.footprints.iter().flat_map(|footprint| footprint.pads.iter()).filter(|pad| pad.net == net).map(|pad| f64::from(pad.pad_to_die_length)).sum()
}

fn pitch(engine: &Engine, net_name: &str) -> i32 {
    let settings = engine.design().net_settings.as_ref();
    let classes = settings.map(|settings| NetClasses::new(settings, BTreeMap::new()).effective_name(net_name)).unwrap_or_default();
    let first = classes.split(',').next().unwrap_or_default();
    let class = settings.and_then(|settings| settings.classes.iter().find(|class| class.name == first)).or_else(|| settings.and_then(|settings| settings.classes.iter().find(|class| class.name == "Default")));
    let width = class.and_then(|class| class.diff_pair_width).unwrap_or(0.2);
    let gap = class.and_then(|class| class.diff_pair_gap).unwrap_or(0.25);
    ((width + gap) * 1e6) as i32
}

fn pairs(engine: &Engine, nets: Option<&BTreeSet<i32>>) -> Vec<Value> {
    let board = engine.design().pcb();
    let lengths = net_lengths(board);
    let mut found = Vec::new();
    for (code, name) in board.nets.iter().enumerate().skip(1) {
        let (polarity, complement, _) = match_dp_suffix(name);
        let Some(partner) = board.find_net_by_name(&complement).filter(|_| polarity > 0) else { continue };
        let code = code as i32;
        let (Some(p), Some(n)) = (lengths.get(name), lengths.get(&complement)) else { continue };
        if nets.is_some_and(|nets| !nets.contains(&code) || !nets.contains(&partner)) {
            continue;
        }
        let skew = ((p + die_length(board, code)) - (n + die_length(board, partner))).abs() / 1e6;
        let share = share_of(board, &[], [code, partner], pitch(engine, name));
        found.push(json!({ "p": name, "n": complement, "skew_mm": skew, "coupled_share": share }));
    }
    found
}

struct Measured {
    decoupling: Result<Vec<Value>, String>,
    values: BTreeMap<&'static str, f64>,
    layer_mm: BTreeMap<String, f64>,
    pairs: Vec<Value>,
    lengths: BTreeMap<String, f64>,
}

fn via_keepouts(board: &Board, nets: Option<&BTreeSet<i32>>, values: &mut BTreeMap<&'static str, f64>) {
    use kelvin_engine::pcb::item_bbox::text_bbox;
    use kelvin_engine::pcb::layer::{B_CU, B_SILKS, F_CU, F_SILKS};
    use kelvin_engine::pcb::text::FieldId;
    let mut silk = Vec::new();
    let mut holes = Vec::new();
    for fp in &board.footprints {
        for field in &fp.fields {
            let text = &field.text;
            if matches!(field.id, FieldId::Reference | FieldId::Value)
                && text.base.visible
                && !text.base.text.is_empty()
                && matches!(text.layer, F_SILKS | B_SILKS)
            {
                silk.push((
                    if text.layer == F_SILKS { F_CU } else { B_CU },
                    text_bbox(board, Some(fp), text).inflated_by(100_000),
                ));
            }
        }
        for pad in &fp.pads {
            let size = pad.padstack.drill.size;
            if pad.attribute == PadAttrib::Npth || fp.reference().starts_with('H') && size.x > 0 {
                holes.push((pad.pos, size.x.max(size.y) / 2 + 500_000));
            }
        }
    }
    let (mut on_silk, mut near_hole) = (0, 0);
    for track in &board.tracks {
        let BoardTrack::Via(via) = track else { continue };
        if nets.is_some_and(|set| !set.contains(&via.net)) {
            continue;
        }
        let layers = via_layers(board, track);
        on_silk += usize::from(silk.iter().any(|(layer, area)| layers.contains(layer) && area.contains(via.pos)));
        near_hole += usize::from(
            holes
                .iter()
                .any(|&(at, r)| (via.pos - at).squared_euclidean_norm() < i64::from(r) * i64::from(r)),
        );
    }
    values.insert("via_on_silk", on_silk as f64);
    values.insert("via_near_hole", near_hole as f64);
}

fn measure(engine: &Engine, clearance: Option<i32>, names: Option<&BTreeSet<String>>) -> Measured {
    let board = engine.design().pcb();
    let codes = names.map(|names| codes(board, names));
    let nets = codes.as_ref();
    let pieces = pieces(board, nets);
    let mut values = BTreeMap::new();
    shares(&pieces, &mut values);
    corners(&pieces, &mut values);
    courtyard_crossings(board, &pieces, &mut values);
    if let Some(clearance) = clearance {
        margins(board, clearance, nets, &mut values);
    }
    values.insert("self_crossings", self_crossings(&pieces) as f64);
    values.insert("plane_gap_crossings", plane_crossings(board, &pieces) as f64);
    let smd: Vec<&Pad> = board.footprints.iter().flat_map(|footprint| footprint.pads.iter()).filter(|pad| pad.attribute == PadAttrib::Smd).collect();
    let mut vias = 0;
    let (mut inside_pad, mut blind) = (0, 0);
    for track in &board.tracks {
        let BoardTrack::Via(via) = track else { continue };
        if nets.is_some_and(|nets| !nets.contains(&via.net)) {
            continue;
        }
        vias += 1;
        inside_pad += usize::from(smd.iter().any(|pad| pad.hit_test(via.pos, 0, board.design.max_error)));
        blind += usize::from(via.via_type != ViaType::Through);
    }
    via_keepouts(board,nets,&mut values);
    values.insert("via_count", f64::from(vias));
    values.insert("via_in_pad", inside_pad as f64);
    values.insert("non_through_vias", blind as f64);
    values.insert("length_mm", pieces.iter().map(|piece| piece.length).sum::<f64>() / 1e6);
    if let Some(count) = tombstones(engine) {
        values.insert("tombstone", count as f64);
    }
    let mut layer_mm = BTreeMap::new();
    for piece in &pieces {
        *layer_mm.entry(board.layer_name(piece.layer)).or_default() += piece.length / 1e6;
    }
    let found_pairs = pairs(engine, nets);
    let worst = found_pairs.iter().filter_map(|pair| pair["skew_mm"].as_f64()).fold(None, |most: Option<f64>, skew| Some(most.map_or(skew, |m| m.max(skew))));
    if let Some(worst) = worst {
        values.insert("skew_mm", worst);
    }
    let least = found_pairs.iter().filter_map(|pair| pair["coupled_share"].as_f64()).fold(None, |least: Option<f64>, share| Some(least.map_or(share, |l| l.min(share))));
    if let Some(least) = least {
        values.insert("coupled_share", least);
    }
    let lengths = net_lengths(board);
    let decoupling = power::measure(engine, nets, &mut values);
    Measured { values, layer_mm, pairs: found_pairs, lengths, decoupling }
}

fn relative(result: &mut Measured, designer: &Measured, open: &BTreeSet<String>) {
    for (name, of) in [("decap_loop_ratio", "decap_loop_mm_median"), ("bend_ratio", "bend_count"), ("diag_cross_ratio", "courtyard_diagonal_crossing_mm"), ("length_ratio", "length_mm"), ("via_ratio", "via_count")] {
        if let (Some(&part), Some(&whole)) = (result.values.get(of), designer.values.get(of))
            && let Some(ratio) = super::record::ratio(part, whole)
        {
            result.values.insert(name, ratio);
        }
    }
    if let (Some(&after), Some(&before)) = (result.values.get("dfm_margin_p10"), designer.values.get("dfm_margin_p10")) {
        result.values.insert("dfm_margin_p10_change", after - before);
    }
    if let (Some(&after), Some(&before)) = (result.values.get("tombstone"), designer.values.get("tombstone")) {
        result.values.insert("tombstone_new", after - before);
    }
    let mut detours: Vec<f64> = result.lengths.iter().filter(|(net, _)| !open.contains(*net)).filter_map(|(net, length)| super::record::ratio(*length, *designer.lengths.get(net)?)).collect();
    detours.sort_by(f64::total_cmp);
    if let Some(&worst) = detours.last() {
        result.values.insert("detour_worst", worst);
        result.values.insert("detour_p95", crate::route_bench::percentile(&detours, 0.95));
    }
}

fn shown(measured: &Measured, loops: Vec<Value>) -> Value {
    let mut out = json!(measured.values);
    if let Err(message) = &measured.decoupling {
        out["power_error"] = json!(message);
    }
    out["decoupling"] = Value::Array(loops);
    out["layer_mm"] = json!(measured.layer_mm);
    out["pairs"] = json!(measured.pairs);
    out
}

pub(crate) fn score(designer: &Engine, result: &Engine, project: &Path, nets: Option<&BTreeSet<String>>, open: &BTreeSet<String>) -> Value {
    let started = std::time::Instant::now();
    let clearance = minimum_clearance(project);
    let mut reference = measure(designer, clearance, nets);
    let mut routed = measure(result, clearance, nets);
    let [before, after] = power::compare_loops(
        designer.design().pcb(), result.design().pcb(), reference.decoupling.as_deref().unwrap_or_default(), &mut reference.values, &mut routed.values,
    );
    relative(&mut routed, &reference, open);
    json!({ "designer": shown(&reference, before), "result": shown(&routed, after), "scorer_s": started.elapsed().as_secs_f64() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board_file(name: &str, nets: &str, items: &str) -> (std::path::PathBuf, Engine) {
        let text = format!(
            "(kicad_pcb (version 20240108) (generator \"pcbnew\")\n(general (thickness 1.6)) (paper \"A4\")\n(layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (44 \"Edge.Cuts\" user))\n(net 0 \"\") {nets}\n{items})\n"
        );
        let dir = std::env::temp_dir().join(format!("router-bench-score-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let path = dir.join("score.kicad_pcb");
        std::fs::write(&path, text).expect("write the scratch board");
        let engine = Engine::open(&path).expect("the scratch board opens");
        (dir, engine)
    }

    fn segment_of(n: u8, net: u8, from: (f64, f64), to: (f64, f64)) -> String {
        format!("(segment (start {} {}) (end {} {}) (width 0.2) (layer \"F.Cu\") (net {net}) (uuid \"00000000-0000-0000-0000-00000000000{n}\"))\n", from.0, from.1, to.0, to.1)
    }

    fn segment(n: u8, from: (f64, f64), to: (f64, f64)) -> String {
        segment_of(n, 1, from, to)
    }

    #[test]
    fn a_four_mm_rail_with_three_and_two_mm_plane_legs_is_a_nine_mm_loop() {
        let pads = r#"
            (footprint "p" (layer "F.Cu") (at 2 0) (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
                (pad "1" thru_hole circle (at 0 0) (size 1 1) (drill 0.5) (layers "*.Cu" "*.Mask") (net 1 "VDD")))
            (footprint "p" (layer "F.Cu") (at 0 0) (property "Reference" "U1" (at 0 0) (layer "F.SilkS"))
                (pad "1" smd rect (at 0 0) (size 1 1) (layers "B.Cu") (net 1 "VDD")))
            (footprint "p" (layer "F.Cu") (at 2 2) (property "Reference" "C1" (at 0 0) (layer "F.SilkS"))
                (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "VDD"))
                (pad "2" smd rect (at 0 4) (size 1 1) (layers "F.Cu") (net 2 "GND")))
            (via (at 5 2) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1))
            (via (at 2 8) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 2))"#;
        let zone = |net, name, points| format!(r#"(zone (net {net}) (net_name "{name}") (layer "B.Cu") (hatch edge 0.5)
            (connect_pads (clearance 0.2)) (min_thickness 0.2) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3))
            (polygon (pts {points})) (filled_polygon (layer "B.Cu") (pts {points})))"#);
        let items = pads.to_string() + &segment(1, (0.,0.), (4.,0.)).replace("F.Cu", "B.Cu") + &segment(2, (2.,0.), (2.,2.)) + &segment(4, (2.,2.), (5.,2.))
            + &segment_of(3, 2, (2.,6.), (2.,8.)) + &zone(2,"GND","(xy 1 7)(xy 3 7)(xy 3 9)(xy 1 9)");
        let names = r#"(net 1 "VDD")(net 2 "GND")"#;
        let (one_dir, one) = board_file("one-plane", names, &items);
        let (two_dir, two) = board_file("two-planes", names, &(items + &zone(1,"VDD","(xy 4 1)(xy 6 1)(xy 6 3)(xy 4 3)")));
        let pairs = [json!({"ic_pad":"U1.1","cap_pad":"C1.1","rail":"VDD","ground":"GND"})];
        let (mut before, mut after) = (BTreeMap::new(), BTreeMap::new());
        let [a,b] = power::compare_loops(two.design().pcb(), one.design().pcb(), &pairs, &mut before, &mut after);
        assert_eq!(a[0]["loop_mm"], 9.0);
        assert_eq!(b[0]["loop_mm"], Value::Null);
        assert_eq!(after["decap_missing_supply_vias"], 1.0);
        assert_eq!(after["decap_missing_ground_vias"], 0.0);
        assert_eq!(before["decap_loops_matched"], 0.0);
        assert!(!before.contains_key("decap_loop_mm_median"));
        assert_eq!(after["decap_rail_mm_median"], 4.0);
        drop((one, two));
        for dir in [one_dir,two_dir] {
            std::fs::remove_dir_all(dir).expect("remove the scratch folder");
        }
    }

    #[test]
    fn only_copper_that_moved_counts_as_changed_when_two_files_number_their_nets_differently() {
        let (before_dir, before) = board_file("before", "(net 1 \"A\") (net 2 \"B\")", &format!("{}{}", segment_of(1, 1, (0.0, 0.0), (10.0, 0.0)), segment_of(2, 2, (0.0, 5.0), (2.0, 5.0))));
        let (after_dir, after) = board_file("after", "(net 1 \"B\") (net 2 \"A\")", &format!("{}{}", segment_of(1, 2, (0.0, 0.0), (10.0, 0.0)), segment_of(2, 1, (0.0, 5.0), (3.0, 5.0))));
        assert_eq!(changed(before.design().pcb(), after.design().pcb()), 1);
        drop((before, after));
        for dir in [before_dir, after_dir] {
            std::fs::remove_dir_all(&dir).expect("remove the scratch folder");
        }
    }

    #[test]
    fn a_hand_drawn_board_scores_to_the_numbers_worked_out_on_paper() {
        let items = [
            segment(1, (0.0, 0.0), (10.0, 0.0)),
            segment(2, (10.0, 0.0), (5.0, 5.0)),
            segment(3, (20.0, 0.0), (25.0, 0.0)),
            segment(4, (22.0, -2.0), (22.0, 3.0)),
            segment(5, (30.0, 0.0), (33.0, 1.0)),
            "(footprint \"p\" (layer \"F.Cu\") (uuid \"00000000-0000-0000-0000-000000000009\") (at 30 0) (property \"Reference\" \"R1\" (at 0 0) (layer \"F.SilkS\")) (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net 1 \"A\")))\n".to_string(),
            "(via (at 30 0) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 1) (uuid \"00000000-0000-0000-0000-000000000008\"))\n".to_string(),
        ]
        .concat();
        let (dir, engine) = board_file("paper", "(net 1 \"A\")", &items);
        let measured = measure(&engine, None, None);
        let value = |name: &str| measured.values[name];
        assert!((value("hv_share") - 20.0 / 30.2334).abs() < 1e-4, "{}", value("hv_share"));
        assert!((value("diag45_share") - 7.0711 / 30.2334).abs() < 1e-4, "{}", value("diag45_share"));
        assert!((value("other_share") - 3.1623 / 30.2334).abs() < 1e-4, "{}", value("other_share"));
        assert_eq!((value("acute_junctions"), value("via_in_pad"), value("self_crossings"), value("non_through_vias")), (1.0, 1.0, 1.0, 0.0));
        drop(engine);
        std::fs::remove_dir_all(&dir).expect("remove the scratch folder");
    }
}

pub(super) fn compare_margins(engine: &Engine, file: &Path, slug: &str) -> Result<bool, String> {
    let board = engine.design().pcb();
    let clearance = minimum_clearance(&file.with_extension("kicad_pro")).ok_or("missing project minimum")?;
    let reach = (f64::from(clearance) * MARGIN_CAP) as i32;
    let gaps = engine.route_margin_gaps_nm(reach);
    let layers = obstacles(board);
    let mut tracks: Vec<_> = board.tracks.iter().enumerate().filter_map(|(i, item)| match item {
        BoardTrack::Track(t) if t.net > 0 => Some((i, t)),
        _ => None,
    }).collect();
    tracks.sort_by_cached_key(|(i, _)| kelvin_engine::project::backup::sha256_hex(format!("1:{}", board.tracks[*i].uuid()).as_bytes()));
    tracks.truncate(200);
    if slug == "sonde" && tracks.len() != 200 {
        return Err(format!("expected 200 Sonde segments, found {}", tracks.len()));
    }
    let mut max_delta = 0.0_f64;
    let mut mismatches = 0;
    for &(i, t) in &tracks {
        let measured = gaps[i].ok_or_else(|| format!("no engine gap for track {i}"))?;
        let layer = layers.get(&t.layer).ok_or("missing scorer layer")?;
        let expected = layer.nearest_gap(Seg::new(t.start, t.end), t.width / 2, t.net, reach).unwrap_or(f64::from(reach));
        let delta = (f64::from(measured) - expected).abs();
        max_delta = max_delta.max(delta);
        if delta > 1_000.0 {
            if mismatches < 5 {
                eprintln!("track {i} engine {measured} nm scorer {expected} nm");
            }
            mismatches += 1;
        }
    }
    println!("{}", json!({"board":slug,"seed":1,"tracks":tracks.len(),"reach_nm":reach,"max_delta_nm":max_delta,"mismatches":mismatches}));
    Ok(!tracks.is_empty() && mismatches == 0)
}
