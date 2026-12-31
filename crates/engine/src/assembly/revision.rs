use super::{Accepted, Finding, Kind, Loaded, PartRef, PinRef, Place, Report, Severity, wiring};
use crate::pcb::board_outline::board_polygon_outlines;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Deserialize, PartialEq)]
struct Contact {
    net: String,
    kind: String,
    function: String,
    peers: Vec<PinRef>,
}

#[derive(Serialize, Deserialize, PartialEq)]
struct Part {
    at: [i32; 2],
    degrees: f64,
    bottom: bool,
    footprint: String,
    holes: Vec<[i32; 4]>,
}

#[derive(Serialize, Deserialize)]
struct Facts {
    project: String,
    turn: [f64; 3],
    origin: [f64; 3],
    pins: BTreeMap<PinRef, Contact>,
    parts: BTreeMap<PartRef, Part>,
    thickness: i32,
    outline: Vec<Vec<[i32; 2]>>,
}

fn facts(loaded: &Loaded) -> BTreeMap<String, Facts> {
    let mut peers = BTreeMap::<_, Vec<_>>::new();
    let mut connectors = BTreeSet::new();
    for link in &loaded.assembly.links {
        for [a, b] in &link.pins {
            peers.entry(a).or_default().push(b.clone());
            peers.entry(b).or_default().push(a.clone());
        }
        connectors.extend(link.pins.iter().flatten().chain(&link.unused).map(|p| &p.part));
    }
    let mut result = BTreeMap::new();
    for (id, file) in &loaded.boards {
        let Some(link) = loaded.link(id) else { continue };
        let board = &file.board;
        let (_, poly) = board_polygon_outlines(board, false);
        let mut outline = Vec::new();
        for i in 0..poly.outline_count() {
            for j in -1..poly.hole_count(i) {
                let mut points: Vec<_> = (0..poly.vertex_count(i, j))
                    .map(|k| {
                        let p = poly.cvertex(k, i, j);
                        [p.x, p.y]
                    })
                    .collect();
                if let Some((start, _)) = points.iter().enumerate().min_by_key(|(_, p)| *p) {
                    points.rotate_left(start);
                    if points.get(1) > points.last() {
                        points[1..].reverse();
                    }
                }
                outline.push(points);
            }
        }
        outline.sort();
        let parts = board
            .footprints
            .iter()
            .map(|fp| {
                let key = PartRef { board: id.clone(), reference: fp.reference().to_owned() };
                let mut holes = fp
                    .pads
                    .iter()
                    .filter(|pad| pad.padstack.drill.size.x > 0)
                    .map(|pad| {
                        let p = pad.fp_relative_position(Some(&fp.frame()));
                        let size = pad.padstack.drill.size;
                        [p.x, p.y, size.x, size.y]
                    })
                    .collect::<Vec<_>>();
                holes.sort();
                (
                    key,
                    Part {
                        at: [fp.pos.x, fp.pos.y],
                        degrees: fp.orient.degrees(),
                        bottom: fp.is_flipped(),
                        footprint: fp.fpid.format(),
                        holes,
                    },
                )
            })
            .collect();
        result.insert(
            id.clone(),
            Facts {
                project: link.project.clone(),
                origin: link.world(crate::geom::V2 { x: 0, y: 0 }, 0.0),
                turn: link.pose.turn,
                pins: BTreeMap::new(),
                parts,
                outline,
                thickness: board.design.board_thickness,
            },
        );
    }
    for (id, p) in wiring::collect(loaded) {
        if !connectors.contains(&id.part) {
            continue;
        }
        let mut connected = peers.remove(&id).unwrap_or_default();
        connected.sort();
        if let Some(board) = result.get_mut(&id.part.board) {
            board.pins.insert(id, Contact { net: p.net, kind: p.kind, function: p.function, peers: connected });
        }
    }
    result
}

pub fn accept(loaded: &Loaded, report: &Report, at: String) -> Accepted {
    let boards = facts(loaded).into_iter().map(|(id, f)| (id, serde_json::to_value(f).expect("board facts serialize"))).collect();
    Accepted { at, boards, report: serde_json::to_value(report).expect("a report serializes") }
}

fn changed(place: Place, message: String) -> Finding {
    let kind = if matches!(place, Place::Pin(_)) { Kind::ConnectionChanged } else { Kind::ClearanceChanged };
    Finding { kind, severity: Severity::Warning, message, places: vec![place], at: None }
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

fn summary(p: &Contact) -> String {
    let peers = p.peers.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
    let net = if p.net.is_empty() { "no net" } else { &p.net };
    let mut text = net.to_owned();
    for detail in [&p.kind, &p.function] {
        if !detail.is_empty() && detail != net {
            text.push_str(&format!(" ({detail})"));
        }
    }
    if !peers.is_empty() {
        text.push_str(&format!(", linked to {peers}"));
    }
    text
}

fn compare(loaded: &Loaded, id: &str, old: &Facts, new: &Facts, out: &mut Vec<Finding>) {
    for pin in old.pins.keys().chain(new.pins.keys()).collect::<BTreeSet<_>>() {
        let (a, b) = (old.pins.get(pin), new.pins.get(pin));
        if a == b {
            continue;
        }
        let before = a.map(summary).unwrap_or_else(|| "absent".into());
        let after = b.map(summary).unwrap_or_else(|| "absent".into());
        out.push(changed(Place::Pin(pin.clone()), format!("{pin} was {before}. It is now {after}.")));
    }
    for part in old.parts.keys().chain(new.parts.keys()).collect::<BTreeSet<_>>() {
        let message = match (old.parts.get(part), new.parts.get(part)) {
            (Some(a), Some(b)) if a == b => continue,
            (Some(a), Some(b)) => {
                let mut changes = Vec::new();
                if a.at != b.at {
                    let [x, y] = [0, 1].map(|i| f64::from(a.at[i]) - f64::from(b.at[i]));
                    changes.push(format!("moved {:.4} mm", x.hypot(y) / 1e6));
                }
                if a.degrees != b.degrees {
                    changes.push(format!("turned {:.2} degrees", b.degrees - a.degrees));
                }
                if a.bottom != b.bottom {
                    changes.push("changed sides".into());
                }
                if a.holes.len() != b.holes.len() {
                    changes.push(format!("went from {} holes to {}", a.holes.len(), b.holes.len()));
                } else if a.holes != b.holes {
                    for (old, new) in a.holes.iter().zip(&b.holes).filter(|(x, y)| x != y) {
                        let [x, y, w, h] = old.map(|v| f64::from(v) / 1e6);
                        let [u, v, r, s] = new.map(|v| f64::from(v) / 1e6);
                        if (x, y) != (u, v) {
                            changes.push(format!("hole at ({x}, {y}) moved {:.4} mm within the footprint", (x - u).hypot(y - v)));
                        }
                        if (w, h) != (r, s) {
                            changes.push(format!("hole at ({u}, {v}) changed from {w} × {h} to {r} × {s} mm"));
                        }
                    }
                }
                if a.footprint != b.footprint {
                    changes.push(format!("changed from {} to {}", a.footprint, b.footprint));
                }
                format!("{part} {}.", changes.join(", "))
            }
            (Some(_), None) => format!("{part} was removed."),
            _ => format!("{part} was added."),
        };
        let mut issue = changed(Place::Part(part.clone()), message);
        issue.at = loaded.part(part).map(|(link, _, footprint)| link.world(footprint.pos, 0.0));
        out.push(issue);
    }
    let mut board = |text: String| out.push(changed(Place::Board(id.to_owned()), format!("{id}: {text}.")));
    if old.project != new.project {
        board(format!("the project changed from {} to {}", old.project, new.project));
    }
    if old.origin != new.origin {
        board(format!("moved {} mm", (distance(old.origin, new.origin)*1e6).round()/1e6));
    }
    if old.turn != new.turn {
        board(format!("the rotation changed from {:?} to {:?} degrees", old.turn, new.turn));
    }
    if old.thickness != new.thickness {
        board(format!("thickness changed from {} to {} mm", f64::from(old.thickness) / 1e6, f64::from(new.thickness) / 1e6));
    }
    if old.outline != new.outline {
        let bounds = |f: &Facts| {
            let mut points = f.outline.iter().flatten();
            let Some(&first) = points.next() else { return "no closed outline".to_owned() };
            let (mut min, mut max) = (first, first);
            for p in points {
                for i in 0..2 {
                    min[i] = min[i].min(p[i]);
                    max[i] = max[i].max(p[i]);
                }
            }
            format!(
                "{} × {} mm at ({}, {})",
                (f64::from(max[0]) - f64::from(min[0])) / 1e6,
                (f64::from(max[1]) - f64::from(min[1])) / 1e6,
                min[0] as f64 / 1e6,
                min[1] as f64 / 1e6
            )
        };
        let (a, b) = (bounds(old), bounds(new));
        if a != b {
            board(format!("the outline changed from {a} to {b}"));
        } else {
            let before: BTreeSet<_> = old.outline.iter().flatten().collect();
            let after: BTreeSet<_> = new.outline.iter().flatten().collect();
            let location = before
                .symmetric_difference(&after)
                .next()
                .map(|p| format!(" near ({}, {}) mm", p[0] as f64 / 1e6, p[1] as f64 / 1e6))
                .unwrap_or_default();
            board(format!("the outline changed{location}"));
        }
    }
}

pub fn changes(loaded: &Loaded, report: &Report) -> Vec<Finding> {
    let Some(accepted) = &loaded.assembly.accepted else { return Vec::new() };
    let mut out = Vec::new();
    let now = facts(loaded);
    for id in accepted.boards.keys().chain(now.keys()).collect::<BTreeSet<_>>() {
        let before = accepted.boards.get(id).cloned().map(serde_json::from_value::<Facts>);
        let message = match (before, now.get(id)) {
            (Some(Ok(old)), Some(new)) => {
                compare(loaded, id, &old, new, &mut out);
                continue;
            }
            (_, None) => format!("{id} was removed or cannot be read."),
            (None, _) => format!("{id} was added."),
            _ => format!("Review {id} again. Its previous measurements cannot be read."),
        };
        out.push(changed(Place::Board(id.clone()), message));
    }
    let previous = serde_json::from_value::<Report>(accepted.report.clone()).unwrap_or_default();
    for issue in &report.findings {
        if previous.findings.contains(issue) || matches!(issue.kind, Kind::ClearanceChanged | Kind::ConnectionChanged) {
            continue;
        }
        let kind = match issue.kind {
            Kind::ReversedConnector
            | Kind::SwappedPair
            | Kind::SupplyConflict
            | Kind::SignalMismatch
            | Kind::DriveConflict
            | Kind::PinMissing
            | Kind::PinUnmapped => Kind::ConnectionChanged,
            _ => Kind::ClearanceChanged,
        };
        out.push(Finding { kind, message: format!("New since review: {}", issue.message), ..issue.clone() });
    }
    out
}
