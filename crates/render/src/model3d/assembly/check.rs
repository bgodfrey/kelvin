use super::{
    Assembly, Body, Loaded, PartRef, Place, Point, Pose, Report, Role, Scene, Shape, block,
    distance::Node,
};
use kelvin_engine::assembly::{Face, Finding, Kind, LinkKind, Severity, Thing, mounting_hole};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct Clearance {
    pub pair: [String; 2],
    pub gap: f64,
    pub points: [Point; 2],
}

fn name(place: &Place) -> String {
    match place {
        Place::Board(id) | Place::Thing(id) => id.clone(),
        Place::Part(p) => p.to_string(),
        _ => unreachable!(),
    }
}

struct Placed<'a> {
    body: &'a Body,
    node: Node<'a>,
    thing: Option<&'a Thing>,
}

impl Placed<'_> {
    fn allowed(&self, other: &Self) -> bool {
        if let Some(thing) = self.thing {
            if thing.grips.iter().any(|g| {
                g == other.body.id() && !matches!(other.body.place, Place::Part(_))
                    || *g == name(&other.body.place)
            }) {
                return true;
            }
            if let Place::Board(id) = &other.body.place
                && thing
                    .holes
                    .get(self.body.index)
                    .is_some_and(|h| &h.board == id)
            {
                return true;
            }
        }
        matches!(self.body.place, Place::Board(_))
            && matches!(other.body.place, Place::Part(_))
            && self.body.id() == other.body.id()
    }
    fn is_case(&self) -> bool {
        self.thing.is_some_and(|t| t.role == Role::Case)
    }
}

fn mated(a: &Body, b: &Body, assembly: &Assembly) -> bool {
    let (Place::Part(p), Place::Part(q)) = (&a.place, &b.place) else {
        return false;
    };
    assembly.links.iter().any(|l| {
        l.kind == LinkKind::Mate
            && l.pins
                .iter()
                .any(|[x, y]| (&x.part == p && &y.part == q) || (&x.part == q && &y.part == p))
    })
}

impl Scene {
    fn placed<'a>(&'a self, a: &'a Assembly) -> Vec<Placed<'a>> {
        self.bodies
            .iter()
            .filter_map(|body| {
                Some(Placed {
                    node: Node::new(&body.mesh, body.transform(body.pose(a)?)),
                    thing: if let Place::Thing(id) = &body.place {
                        a.things.iter().find(|t| &t.id == id)
                    } else {
                        None
                    },
                    body,
                })
            })
            .collect()
    }

    pub fn clearances(&self, a: &Assembly) -> Vec<Clearance> {
        let placed = self.placed(a);
        let mut gaps = BTreeMap::new();
        for (i, x) in placed.iter().enumerate() {
            if x.thing.is_some() {
                continue;
            }
            for y in &placed[i + 1..] {
                if x.body.id() == y.body.id() || y.thing.is_some() && !y.is_case() {
                    continue;
                }
                let pair = [x.body.id(), y.body.id()];
                let best = gaps.entry(pair).or_insert_with(|| Clearance {
                    pair: pair.map(str::to_owned),
                    gap: f64::INFINITY,
                    points: [[0.; 3]; 2],
                });
                let limit = best.gap * best.gap;
                if x.node.gap2(y.node) >= limit {
                    continue;
                }
                let d = x.node.measure(y.node, &x.body.mesh, &y.body.mesh, limit);
                if d.squared < limit {
                    best.gap = d.squared.sqrt();
                    best.points = d.points;
                }
            }
        }
        gaps.into_values().collect()
    }

    pub fn fit(&self, loaded: &Loaded) -> Report {
        let a = &loaded.assembly;
        let placed = self.placed(a);
        let mut findings = loaded.missing.clone();
        for place in &self.missing {
            let at = match place {
                Place::Part(p) => loaded.part(p).map(|(l, _, fp)| l.world(fp.pos, 0.)),
                _ => None,
            };
            findings.push(Finding {
                kind: Kind::ModelMissing,
                severity: Severity::Unchecked,
                places: vec![place.clone()],
                at,
                message: format!(
                    "{} has no usable 3D model. Add a model to check the fit.",
                    name(place)
                ),
            });
        }
        holes(loaded, &mut findings);
        openings(loaded, &placed, &mut findings);
        mates(loaded, &placed, &mut findings);
        let mut collisions = Vec::new();
        for (i, x) in placed.iter().enumerate() {
            for y in &placed[i + 1..] {
                if x.node.gap2(y.node) > 1e-16
                    || (x.body.place == y.body.place && x.body.index == y.body.index)
                    || x.allowed(y)
                    || y.allowed(x)
                    || mated(x.body, y.body, a)
                {
                    continue;
                }
                let d = x.node.measure(y.node, &x.body.mesh, &y.body.mesh, 1e-14);
                if d.squared > 1e-16 {
                    continue;
                }
                let [w, h, z]: Point = std::array::from_fn(|i| {
                    (x.node.high[i].min(y.node.high[i]) - x.node.low[i].max(y.node.low[i])).max(0.)
                });
                let label = |v: &Placed| {
                    if v.thing.is_some_and(|t| t.places.len() > 1) {
                        format!("{} #{}", v.body.id(), v.body.index + 1)
                    } else {
                        name(&v.body.place)
                    }
                };
                let owner = |v: &Placed| {
                    v.thing.map_or_else(
                        || Some(v.body.id().to_owned()),
                        |t| {
                            let hole = t.holes.get(v.body.index)?;
                            let (link, _, fp) = loaded.part(hole)?;
                            let expected = link.world(mounting_hole(fp)?.pos, 0.);
                            let actual = t.places.get(v.body.index)?.at;
                            ((expected[0] - actual[0]).hypot(expected[1] - actual[1]) < 1e-6)
                                .then(|| hole.board.clone())
                        },
                    )
                };
                let boards = matches!(
                    (&x.body.place, &y.body.place),
                    (Place::Board(_), Place::Board(_))
                );
                let message = if boards {
                    let (gap, dir) = if w <= h {
                        (
                            w,
                            if x.node.low[0] <= y.node.low[0] {
                                "right"
                            } else {
                                "left"
                            },
                        )
                    } else {
                        (
                            h,
                            if x.node.low[1] <= y.node.low[1] {
                                "back"
                            } else {
                                "forward"
                            },
                        )
                    };
                    let gap = (gap * 1000.).ceil() / 1000.;
                    format!(
                        "{} and {} overlap. Move {} {gap} mm {dir}.",
                        label(x),
                        label(y),
                        label(y)
                    )
                } else {
                    format!(
                        "{} meets {}. Overlap {w:.3} × {h:.3} × {z:.3} mm.",
                        label(x),
                        label(y)
                    )
                };
                let mut owners = [owner(x), owner(y)];
                owners.sort();
                collisions.push((
                    boards,
                    owners,
                    Finding {
                        kind: Kind::Overlap,
                        severity: Severity::Error,
                        places: vec![x.body.place.clone(), y.body.place.clone()],
                        at: Some(d.points[0]),
                        message,
                    },
                ));
            }
        }
        let boards: std::collections::BTreeSet<_> = collisions
            .iter()
            .filter(|c| c.0)
            .map(|c| c.1.clone())
            .collect();
        for (direct, pair, finding) in collisions {
            if direct || !boards.contains(&pair) {
                findings.push(finding);
            }
        }
        Report { findings }
    }
}

fn holes(loaded: &Loaded, out: &mut Vec<Finding>) {
    let mut used = std::collections::BTreeSet::new();
    for t in &loaded.assembly.things {
        let mut shifts = BTreeMap::new();
        for (index, hole) in t.holes.iter().enumerate() {
            let places = vec![Place::Part(hole.clone()), Place::Thing(t.id.clone())];
            let Some((link, board, fp)) = loaded.part(hole) else {
                out.push(Finding {
                    places,
                    kind: Kind::HoleMisaligned,
                    severity: Severity::Unchecked,
                    at: None,
                    message: format!("{} needs a mounting hole at {hole}.", t.id),
                });
                continue;
            };
            let pad = fp
                .pads
                .iter()
                .max_by_key(|p| p.padstack.drill.size.x)
                .filter(|p| p.padstack.drill.size.x > 0);
            let (Some(pad), Some(pose)) = (pad, t.places.get(index)) else {
                out.push(Finding {
                    places,
                    kind: Kind::HoleMisaligned,
                    severity: Severity::Unchecked,
                    at: Some(link.world(fp.pos, 0.)),
                    message: format!("Check the drill and position for {} at {hole}.", t.id),
                });
                continue;
            };
            used.insert(hole.clone());
            let center = link.world(pad.pos, 0.);
            let normal = link.pose.turn_only([0., 0., 1.]);
            let axis = pose.turn_only([0., 0., 1.]);
            use super::super::fit::{dot, sub};

            let along = dot(axis, normal);
            let offset = if along.abs() < 1e-8 {
                None
            } else {
                let miss = |point| {
                    let delta = sub(point, pose.at);
                    let k = dot(delta, normal) / along;
                    let v = std::array::from_fn(|i| delta[i] - axis[i] * k);
                    dot(v, v).sqrt()
                };
                let back = link.world(pad.pos, -f64::from(board.design.board_thickness) / 1e6);
                Some(miss(center).max(miss(back)))
            };
            let thread = match t.shape {
                Some(Shape::Screw { thread, .. }) => thread,
                Some(Shape::Tube { inner, .. }) => inner,
                _ => 0.,
            };
            let play = (f64::from(pad.padstack.drill.size.x) / 1e6 - thread) / 2.;
            if offset.is_some_and(|d| d <= play + 1e-7) {
                continue;
            }
            if let Some(d) = offset
                && along.abs() > 0.999999
                && d > 0.
            {
                let shift = sub(pose.at, center).map(|v| (v * 1e6).round() as i64);
                let key = (&hole.board, shift, (play * 1e6).round() as i64);
                if let Some(&idx) = shifts.get(&key) {
                    let first: &mut Finding = &mut out[idx];
                    first.places.push(Place::Part(hole.clone()));
                    first.message = format!(
                        "{} {} miss the holes of {} by {} mm.",
                        first.places.len() - 1,
                        t.id,
                        hole.board,
                        (d * 1e6).round() / 1e6
                    );
                    continue;
                }
                shifts.insert(key, out.len());
            }
            let detail = offset.map_or_else(
                || "runs parallel to the board".to_owned(),
                |d| format!("is {d:.3} mm off centre with {play:.3} mm of play"),
            );
            out.push(Finding {
                places,
                kind: Kind::HoleMisaligned,
                severity: Severity::Error,
                at: Some(center),
                message: format!("{} at {hole} {detail}.", t.id),
            });
        }
    }
    for (id, one) in &loaded.boards {
        let Some(link) = loaded.link(id) else {
            continue;
        };
        for fp in &one.board.footprints {
            let Some(hole) = mounting_hole(fp) else {
                continue;
            };
            let part = PartRef {
                board: id.clone(),
                reference: fp.reference().into(),
            };
            if !used.contains(&part) {
                out.push(Finding {
                    kind: Kind::HoleMisaligned,
                    severity: Severity::Unchecked,
                    message: format!("{part} has no fastener. Assign a screw or standoff."),
                    places: vec![Place::Part(part)],
                    at: Some(link.world(hole.pos, 0.)),
                });
            }
        }
    }
}

const MATE_GAP: f64 = 0.5;
const MATE_SLIP: f64 = 0.5;
const ROW_SLIP: f64 = 0.9;

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn mates(loaded: &Loaded, placed: &[Placed], out: &mut Vec<Finding>) {
    let mut seen = std::collections::BTreeSet::new();
    let links = loaded.assembly.links.iter().filter(|l| l.kind == LinkKind::Mate);
    for [a, b] in links.flat_map(|l| &l.pins).map(|[x, y]| [&x.part, &y.part]) {
        if !seen.insert([a, b]) {
            continue;
        }
        let mut say = |severity, at, message| {
            out.push(Finding {
                kind: Kind::MateApart,
                severity,
                places: vec![Place::Part(a.clone()), Place::Part(b.clone())],
                at,
                message,
            });
        };
        let bodies = |part: &PartRef| {
            let place = Place::Part(part.clone());
            placed.iter().filter(move |p| p.body.place == place).collect::<Vec<_>>()
        };
        let (first, second) = (bodies(a), bodies(b));
        if !first.is_empty() && !second.is_empty() {
            let mut best = (f64::INFINITY, [0.; 3]);
            for x in &first {
                for y in &second {
                    if x.node.gap2(y.node) < best.0 {
                        let d = x.node.measure(y.node, &x.body.mesh, &y.body.mesh, best.0);
                        if d.squared < best.0 {
                            best = (d.squared, d.points[0]);
                        }
                    }
                }
            }
            let gap = best.0.sqrt();
            if gap > MATE_GAP {
                say(Severity::Error, Some(best.1), format!("{a} and {b} are pushed together in the wiring, but {gap:.2} mm apart. Move {} or choose a cable.", b.board));
                continue;
            }
        }
        let Some((link, _, fp)) = loaded.part(a) else { continue };
        let turned = |x: f64, y: f64| {
            let (sin, cos) = fp.orient.as_radians().sin_cos();
            [x * cos - y * sin, x * sin + y * cos]
        };
        let [wide, deep] = [turned(1., 0.), turned(0., 1.)].map(|axis| {
            let along = |p: &kelvin_engine::pcb::pad::Pad| (f64::from(p.pos.x) * axis[0] - f64::from(p.pos.y) * axis[1]) / 1e6;
            let spots = fp.pads.iter().filter(|p| !p.number.is_empty()).map(along);
            let (low, high) = spots.fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| (l.min(v), h.max(v)));
            (high - low, axis)
        });
        let (long, short) = if wide.0 >= deep.0 { (wide, deep) } else { (deep, wide) };
        if long.0 < 0.1 {
            continue;
        }
        let square = long.0 < short.0 * 1.2;
        let row = link.pose.turn_only([long.1[0], long.1[1], 0.]);
        let across = link.pose.turn_only([short.1[0], short.1[1], 0.]);
        let normal = |link: &kelvin_engine::assembly::BoardLink| link.pose.turn_only([0., 0., 1.]);
        let face = normal(link);
        let level = loaded.link(&b.board).is_some_and(|other| dot(face, normal(other)).abs() > 0.99);
        let pads = loaded.assembly.links.iter().filter(|l| l.kind == LinkKind::Mate).flat_map(|l| &l.pins).filter(|[x, y]| &x.part == a && &y.part == b);
        let spot = |pin: &kelvin_engine::assembly::PinRef| {
            let (link, _, fp) = loaded.part(&pin.part)?;
            Some(link.world(fp.pads.iter().find(|p| p.number == pin.pin)?.pos, 0.))
        };
        let steps: Vec<[f64; 3]> = pads
            .filter_map(|[x, y]| {
                let (p, q) = (spot(x)?, spot(y)?);
                Some(std::array::from_fn(|i| q[i] - p[i]))
            })
            .collect();
        let mean = |axis: [f64; 3]| (steps.iter().map(|step| dot(*step, axis)).sum::<f64>() / steps.len() as f64).abs();
        let mut slip = if square { 0. } else { steps.iter().map(|step| dot(*step, row).abs()).fold(0., f64::max) };
        let aside = if square { mean(across).max(mean(row)) } else { mean(across) };
        if slip <= MATE_SLIP && level && aside > ROW_SLIP && mean(face) > aside {
            slip = aside;
        }
        if slip > MATE_SLIP {
            say(Severity::Error, Some(link.world(fp.pos, 0.)), format!("The pins of {a} and {b} miss each other by {slip:.2} mm. Move or turn {}.", b.board));
        }
    }
}

fn openings(loaded: &Loaded, placed: &[Placed], out: &mut Vec<Finding>) {
    for opening in &loaded.assembly.openings {
        let part = Place::Part(opening.part.clone());
        if !placed.iter().any(|p| p.body.place == part) {
            if loaded.part(&opening.part).is_none() {
                out.push(Finding {
                    kind: Kind::ModelMissing,
                    severity: Severity::Unchecked,
                    message: format!("Choose a connector for the opening at {}.", opening.part),
                    places: vec![part],
                    at: None,
                });
            }
            continue;
        };
        let (axis, sign) = match opening.face {
            Face::Left => (0, -1.),
            Face::Right => (0, 1.),
            Face::Front => (1, -1.),
            Face::Back => (1, 1.),
            Face::Bottom => (2, -1.),
            Face::Top => (2, 1.),
        };
        let axes = match axis {
            0 => [1, 2],
            1 => [0, 2],
            _ => [0, 1],
        };
        let points = || {
            placed
                .iter()
                .filter(|p| p.body.place == part)
                .flat_map(|p| p.node.vertices())
        };
        let front = points()
            .map(|p| p[axis] * sign)
            .fold(f64::NEG_INFINITY, f64::max)
            * sign;
        let edge = placed
            .iter()
            .filter(|p| matches!(p.body.place, Place::Board(_)))
            .map(|p| {
                if sign > 0. {
                    p.node.high[axis]
                } else {
                    -p.node.low[axis]
                }
            })
            .fold(f64::NEG_INFINITY, f64::max);
        let setback = edge - front * sign;
        if setback > 6. {
            let side = match opening.face {
                Face::Left => "left",
                Face::Right => "right",
                Face::Back => "back",
                Face::Front => "front",
                Face::Top => "top",
                Face::Bottom => "bottom",
            };
            let distance = (setback * 100.).round() / 100.;
            out.push(Finding{
                kind:Kind::OpeningBlocked,
                severity:Severity::Error,
                message:format!("{} is {distance} mm from the {side} side of the product. Turn {} or change the opening.",opening.part,opening.part.board),
                places:vec![part.clone(),Place::Board(opening.part.board.clone())],
                at:loaded.part(&opening.part).map(|(link,_,fp)|link.world(fp.pos,0.)),
            });
            continue;
        }
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for p in points().filter(|p| (p[axis] - front).abs() < 0.1) {
            for i in axes {
                low[i] = low[i].min(p[i]);
                high[i] = high[i].max(p[i]);
            }
        }
        let family = loaded
            .part(&opening.part)
            .map(|(_, _, fp)| fp.fpid.format())
            .unwrap_or_default();
        let plug = opening.plug.or_else(|| {
            [
                ("USB_C", [12.4, 6.5]),
                ("USB_Micro", [10.6, 8.5]),
                ("USB_Mini", [12., 9.]),
                ("USB_A", [16., 8.]),
                ("USB3_A", [16., 8.]),
            ]
            .into_iter()
            .find(|(s, _)| family.contains(s))
            .map(|(_, size)| size)
        });
        for case in placed.iter().filter(|p| p.is_case()) {
            let end = if sign > 0. {
                case.node.high[axis]
            } else {
                case.node.low[axis]
            };
            let depth = (end - front) * sign;
            if depth <= 0. {
                continue;
            }
            let mut lo = low;
            let mut hi = high;
            lo[axis] = front.min(end);
            hi[axis] = front.max(end);
            if let Some(size) = plug {
                for (i, width) in axes.into_iter().zip(size) {
                    let middle = (lo[i] + hi[i]) / 2.;
                    lo[i] = middle - width / 2.;
                    hi[i] = middle + width / 2.;
                }
            }
            let sweep = block([lo, hi]);
            let hit = |at| {
                let node = Node::new(&sweep, super::Transform::new(Pose { at, turn: [0.; 3] }));
                if node.gap2(case.node) > 1e-16 {
                    return None;
                }
                let d = node.measure(case.node, &sweep, &case.body.mesh, 1e-14);
                (d.squared <= 1e-16).then_some(d.points[0])
            };
            let places = vec![part.clone(), case.body.place.clone()];
            let id = case.body.id();
            if let Some(p) = hit([0.; 3]) {
                let mut shift = None;
                'search: for step in 1..=80 {
                    for i in axes {
                        for side in [-1., 1.] {
                            let mut at = [0.; 3];
                            at[i] = f64::from(step) * 0.1 * side;
                            if hit(at).is_none() {
                                shift = Some(at[i].abs());
                                break 'search;
                            }
                        }
                    }
                }
                let distance =
                    shift.map_or_else(|| "more than 8 mm".into(), |d| format!("about {d:.1} mm"));
                out.push(Finding {
                    kind: Kind::OpeningBlocked,
                    severity: Severity::Error,
                    places,
                    at: Some(p),
                    message: format!(
                        "{id} blocks the plug at {}. The opening needs {distance} more clearance.",
                        opening.part
                    ),
                });
            } else if depth > 6.
                && axes
                    .iter()
                    .all(|&i| lo[i] < case.node.high[i] && hi[i] > case.node.low[i])
            {
                let mut at = std::array::from_fn(|i| (lo[i] + hi[i]) / 2.);
                at[axis] = front;
                out.push(Finding {
                    kind: Kind::OpeningBlocked,
                    severity: Severity::Warning,
                    places,
                    at: Some(at),
                    message: format!(
                        "{} sits {depth:.2} mm behind {id}. Check that the plug can reach it.",
                        opening.part
                    ),
                });
            }
        }
    }
}
