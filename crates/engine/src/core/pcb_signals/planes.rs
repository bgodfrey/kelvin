use super::{BTreeMap, Board, PcbLayerId, Report, ShapeArc, Track, V2, copper_stack, ground, mm};
use crate::pcb::board_stackup::board_stackup;
use crate::pcb::setup::StackupItemType;

#[derive(Default)]
struct Fill {
    rows: BTreeMap<i32, Vec<(V2, V2)>>,
}

impl Fill {
    fn add(&mut self, points: &[V2]) {
        for (&a, &b) in points.iter().zip(points.iter().cycle().skip(1)) {
            if a.y == b.y {
                continue;
            }
            for row in a.y.min(b.y).div_euclid(1_000_000)..=a.y.max(b.y).div_euclid(1_000_000) {
                self.rows.entry(row).or_default().push((a, b));
            }
        }
    }

    fn covers(&self, p: V2) -> bool {
        self.rows.get(&p.y.div_euclid(1_000_000)).is_some_and(|edges| {
            edges.iter().fold(false, |inside, &(a, b)| {
                inside
                    ^ ((a.y > p.y) != (b.y > p.y)
                        && f64::from(p.x)
                            < f64::from(a.x)
                                + (f64::from(b.x) - f64::from(a.x)) * (f64::from(p.y) - f64::from(a.y)) / (f64::from(b.y) - f64::from(a.y)))
            })
        })
    }
}

pub(super) struct Planes {
    fills: BTreeMap<PcbLayerId, Vec<Fill>>,
    references: BTreeMap<PcbLayerId, Vec<(i32, PcbLayerId)>>,
}

impl Planes {
    pub(super) fn new(board: &Board, report: &mut Report) -> Self {
        let mut fills = BTreeMap::<_, Vec<Fill>>::new();
        for zone in &board.zones {
            if zone.is_rule_area || zone.is_teardrop_area() || !ground(board.net_name(zone.net)) {
                continue;
            }
            for layer in zone.layers.cu_stack() {
                if let Some(pour) = zone.fills.get(&layer) {
                    for outline in &pour.outlines {
                        let mut fill = Fill::default();
                        fill.add(&outline.points);
                        fills.entry(layer).or_default().push(fill);
                    }
                } else if !zone.is_filled {
                    let mut fill = Fill::default();
                    for outline in &zone.outline {
                        fill.add(&outline.points);
                    }
                    fills.entry(layer).or_default().push(fill);
                    report.notes.insert("Unfilled ground zones use their outlines. Refill for actual clearances.".into());
                }
            }
        }
        let mut depth = BTreeMap::new();
        let mut thickness = 0;
        for item in board_stackup(board).items {
            if item.item_type == StackupItemType::Copper {
                depth.insert(item.layer, thickness);
            } else if item.item_type == StackupItemType::Dielectric {
                thickness += item.sublayers.iter().map(|s| s.thickness).sum::<i32>();
            }
        }
        let mut references = BTreeMap::new();
        for layer in copper_stack(board.copper_layer_count) {
            let mut refs: Vec<_> = fills
                .keys()
                .copied()
                .filter(|&other| other != layer)
                .filter_map(|other| Some((i32::abs(*depth.get(&layer)? - *depth.get(&other)?), other)))
                .collect();
            refs.sort_unstable();
            references.insert(layer, refs);
        }
        Self { fills, references }
    }

    pub(super) fn height(&self, layer: PcbLayerId) -> Option<i32> {
        self.references.get(&layer)?.first().map(|r| r.0)
    }

    pub(super) fn inspect(&self, tracks: &[&Track], nodes: &BTreeMap<(V2, PcbLayerId), Vec<i32>>, report: &mut Report) {
        let mut ends = BTreeMap::new();
        for (i, t) in tracks.iter().enumerate() {
            for at in [t.start, t.end] {
                if nodes[&(at, t.layer)].len() == 2 {
                    ends.entry((at, t.layer)).or_insert_with(Vec::new).push(i);
                }
            }
        }
        let mut visited = vec![false; tracks.len()];
        for closed in [false, true] {
            for (i, t) in tracks.iter().enumerate() {
                if visited[i] {
                    continue;
                }
                let layer = t.layer;
                let start = [t.start, t.end].into_iter().find(|&at| !ends.contains_key(&(at, layer)));
                if !closed && start.is_none() {
                    continue;
                }
                let Some(height) = self.height(layer) else {
                    visited[i] = true;
                    report.notes.insert(format!("No ground plane found for {}.", report.board.layer_name(layer)));
                    report.warn("gap", &[t.net], t.start, layer, "No ground plane beneath this trace.".into());
                    continue;
                };
                let mut at = start.unwrap_or(t.start);
                let mut next = Some(i);
                let mut samples = Vec::new();
                while let Some(j) = next {
                    visited[j] = true;
                    let track = tracks[j];
                    let end = if at == track.start { track.end } else { track.start };
                    self.sample(track, at, end, &mut samples);
                    at = end;
                    next = ends.get(&(at, layer)).and_then(|ids| ids.iter().copied().find(|&id| !visited[id]));
                }
                if closed && let Some(split) = samples.iter().position(|s| s.1 == Some(height)) {
                    samples.rotate_left(split);
                }
                let length = |run: &[(V2, Option<i32>, f64)]| run.iter().map(|s| s.2).sum::<f64>().round();
                for run in samples.split(|s| s.1 == Some(height)) {
                    let distance = length(run);
                    if distance < 1e6 {
                        continue;
                    }
                    let at = run[run.len() / 2].0;
                    report.warn("gap", &[t.net], at, layer, format!("The nearest ground plane is missing for {:.2} mm.", distance / 1e6));
                    for part in run.chunk_by(|a, b| a.1 == b.1) {
                        if let Some(h) = part[0].1 && length(part) >= 1e6 {
                            report.warn(
                                "impedance",
                                &[t.net],
                                part[0].0,
                                layer,
                                format!("Distance to ground increases from {:.3} to {:.3} mm.", mm(height), mm(h)),
                            );
                        }
                    }
                }
            }
        }
    }

    fn sample(&self, track: &Track, start: V2, end: V2, samples: &mut Vec<(V2, Option<i32>, f64)>) {
        let layer = track.layer;
        let mut sample = |a: V2, b: V2| {
            let distance = a.distance(b);
            let steps = (distance / 200_000.0).ceil().max(1.0) as usize;
            for i in 0..steps {
                let t = (i as f64 + 0.5) / steps as f64;
                let lerp = |a, b| (f64::from(a) * (1.0 - t) + f64::from(b) * t).round() as i32;
                let p = V2::new(lerp(a.x, b.x), lerp(a.y, b.y));
                let reference = self.references[&layer].iter().find(|(_, id)| self.fills[id].iter().any(|fill| fill.covers(p))).map(|r| r.0);
                samples.push((p, reference, distance / steps as f64));
            }
        };
        if let Some(mid) = track.mid {
            let curve = ShapeArc::new(start, mid, end, 0).convert_to_polyline(10_000, None);
            for edge in curve.cpoints().windows(2) {
                sample(edge[0], edge[1]);
            }
        } else {
            sample(start, end);
        }
    }
}
