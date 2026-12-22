// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/backplane/board_plan.cpp (PLAN_AUDIT): what a plan and its
// board do not agree on, and estimates of the length and skew of each bus.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::pcb::board::Board;
use crate::pcb::net_settings::NetSettings;

use super::json::point;
use super::{BoardPlan, Corridor, NM_PER_MM, Status};

const DEFAULT_SPACE: i32 = 150_000;

#[derive(Debug, Clone, Copy)]
pub struct TrackSpace {
    pub track: i32,
    pub clearance: i32,
}

impl TrackSpace {
    pub fn of(net_settings: &NetSettings, track_min_width: i32, min_clearance: i32) -> TrackSpace {
        let class = &net_settings.default_net_class;
        let or_default = |value: i32| if value > 0 { value } else { DEFAULT_SPACE };
        TrackSpace {
            track: if class.track_width.has() { class.track_width.get() } else { or_default(track_min_width) },
            clearance: if class.clearance.has() { class.clearance.get() } else { or_default(min_clearance) },
        }
    }
}

#[derive(Debug, Clone)]
pub struct Warning {
    pub kind: &'static str,
    pub layer: String,
    pub items: Vec<String>,
    pub text: String,
    pub at: V2,
}

#[derive(Debug, Clone)]
pub struct Bus {
    pub group: String,
    pub nets: usize,
    pub min_length: f64,
    pub max_length: f64,
}

#[derive(Debug, Clone, Default)]
pub struct Audit {
    pub warnings: Vec<Warning>,
    pub buses: Vec<Bus>,
}

fn first_hit(a: &[V2], b: &[V2]) -> Option<V2> {
    let segs = |path: &[V2]| path.windows(2).map(|ends| Seg::new(ends[0], ends[1])).collect::<Vec<_>>();
    let others = segs(b);
    segs(a).iter().find_map(|seg| others.iter().find_map(|other| seg.intersect(other, false, false)))
}

fn mm(nm: f64) -> String {
    format!("{:.1} mm", nm / NM_PER_MM)
}

fn distance(a: V2, b: V2) -> f64 {
    f64::from((a - b).euclidean_norm())
}

type PadsByNet<'a> = BTreeMap<(&'a str, &'a str), Vec<V2>>;

fn reach(pads: &PadsByNet, refs: &[String], net: &str, end: V2) -> f64 {
    let found = refs.iter().filter_map(|reference| pads.get(&(reference.as_str(), net))).flatten();
    found.map(|&pad| distance(pad, end)).reduce(f64::min).unwrap_or_default()
}

impl Audit {
    pub fn run(plan: &BoardPlan, board: &Board, space: TrackSpace) -> Audit {
        let mut audit = Audit::default();
        let live: Vec<&Corridor> = plan.corridors.iter().filter(|corridor| corridor.status != Status::Rejected).collect();
        audit.crossings(&live);
        audit.congestion(plan, &live, space);
        audit.splits(plan, &live);
        audit.nets(plan, board);
        audit
    }

    fn warn(&mut self, kind: &'static str, layer: &str, items: &[&str], text: String, at: V2) {
        self.warnings.push(Warning { kind, layer: layer.to_owned(), items: items.iter().map(|&id| id.to_owned()).collect(), text, at });
    }

    fn crossings(&mut self, live: &[&Corridor]) {
        for (index, a) in live.iter().enumerate() {
            for b in live[index + 1..].iter().filter(|b| b.layer == a.layer) {
                if let Some(hit) = first_hit(&a.path, &b.path) {
                    self.warn("crossing", &a.layer, &[&a.id, &b.id], format!("{} crosses {} on {}", a.id, b.id, a.layer), hit);
                }
            }
        }
    }

    fn congestion(&mut self, plan: &BoardPlan, live: &[&Corridor], space: TrackSpace) {
        for corridor in live {
            let nets = plan.group(&corridor.group).map_or(0, |group| group.nets.len());
            let need = nets as f64 * f64::from(space.track + space.clearance);
            if nets > 0 && need > f64::from(corridor.width) * 1.02 {
                let text = format!("{}: {nets} nets need about {}, the corridor is {}", corridor.id, mm(need), mm(f64::from(corridor.width)));
                self.warn("congestion", &corridor.layer, &[&corridor.id], text, corridor.path[corridor.path.len() / 2]);
            }
        }
    }

    fn splits(&mut self, plan: &BoardPlan, live: &[&Corridor]) {
        for split in &plan.splits {
            for corridor in live {
                if let Some(hit) = first_hit(&corridor.path, &split.path) {
                    let text = format!("{} crosses the plane split {} on {}", corridor.id, split.id, split.layer);
                    self.warn("split", &corridor.layer, &[&corridor.id, &split.id], text, hit);
                }
            }
        }
    }

    fn nets(&mut self, plan: &BoardPlan, board: &Board) {
        let mut pads = PadsByNet::new();
        for footprint in &board.footprints {
            for pad in footprint.pads.iter().filter(|pad| pad.net > 0) {
                pads.entry((footprint.reference(), board.net_name(pad.net))).or_default().push(pad.pos);
            }
        }
        for group in &plan.groups {
            let missing: Vec<&String> = group.nets.iter().filter(|net| board.find_net_by_name(net).is_none()).collect();
            if let Some(first) = missing.first() {
                let more = if missing.len() > 1 { ", ..." } else { "" };
                self.warn("missing_net", "", &[&group.id], format!("{}: {} net(s) not on the board ({first}{more})", group.name, missing.len()), V2::ZERO);
            }
            let own = plan.corridors.iter().filter(|corridor| corridor.group == group.id);
            let lengths: Vec<f64> = own
                .flat_map(|corridor| {
                    let (first, last) = (corridor.path[0], corridor.path[corridor.path.len() - 1]);
                    let along: f64 = corridor.path.windows(2).map(|ends| distance(ends[1], ends[0])).sum();
                    let pads = &pads;
                    group.nets.iter().map(move |net| along + (reach(pads, &corridor.from, net, first) + reach(pads, &corridor.to, net, last)))
                })
                .collect();
            if let (Some(min_length), Some(max_length)) = (lengths.iter().copied().reduce(f64::min), lengths.iter().copied().reduce(f64::max)) {
                self.buses.push(Bus { group: group.id.clone(), nets: group.nets.len(), min_length, max_length });
            }
        }
    }

    pub fn to_json(&self) -> Value {
        let warnings: Vec<Value> = self.warnings.iter().map(|w| json!({ "kind": w.kind, "layer": w.layer, "items": w.items, "text": w.text, "at": point(w.at) })).collect();
        let bus = |b: &Bus| {
            let [min_length, max_length, skew] = [b.min_length, b.max_length, b.max_length - b.min_length].map(|length| length / NM_PER_MM);
            json!({ "group": b.group, "nets": b.nets, "min_length": min_length, "max_length": max_length, "skew": skew })
        };
        json!({ "warnings": warnings, "buses": self.buses.iter().map(bus).collect::<Vec<_>>() })
    }
}
