use std::collections::{HashMap, HashSet};

use kelvin_engine::geom::V2;
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::xray::{DcResult, PinRole, Setup, ThermalOptions, ThermalResult};

use super::numbers::{HOT_END_C, LIMIT};

pub(super) const BARELY: f64 = 0.1;
const CARRIES: f64 = 1e-4;
const BUCKETS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unit {
    Millivolts,
    Celsius,
}

pub(in crate::shell) fn rounded(value: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (value * scale).round() / scale
}

impl Unit {
    pub(super) fn say(self, value: f64) -> String {
        match self {
            Unit::Millivolts if value >= 1000.0 => format!("{} V", rounded(value / 1000.0, 2)),
            Unit::Millivolts if value >= 10.0 => format!("{} mV", rounded(value, 0)),
            Unit::Millivolts => format!("{} mV", rounded(value, 1)),
            Unit::Celsius => format!("{} \u{b0}C", rounded(value, 1)),
        }
    }
}

pub(super) struct Patch {
    pub layer: PcbLayerId,
    pub layer_name: String,
    pub net: String,
    pub points: Vec<[i32; 2]>,
    pub triangles: Vec<[u32; 3]>,
    pub values: Vec<f64>,
    pub bounds: [i32; 4],
    pub limit: f64,
    buckets: Vec<Vec<u32>>,
}

impl Patch {
    fn new(layer: PcbLayerId, layer_name: String, net: String, points: Vec<[i32; 2]>, triangles: Vec<[u32; 3]>, values: Vec<f64>) -> Patch {
        let mut bounds = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for &[x, y] in &points {
            bounds = [bounds[0].min(x), bounds[1].min(y), bounds[2].max(x), bounds[3].max(y)];
        }
        let mut patch = Patch { layer, layer_name, net, points, triangles, values, bounds, limit: 0.0, buckets: vec![Vec::new(); BUCKETS * BUCKETS] };
        for (index, triangle) in patch.triangles.iter().enumerate() {
            let corners = triangle.map(|corner| patch.points[corner as usize]);
            let [columns, rows] = [0, 1].map(|axis| {
                let ends = corners.map(|corner| patch.bucket(axis, f64::from(corner[axis])));
                ends[0].min(ends[1]).min(ends[2])..=ends[0].max(ends[1]).max(ends[2])
            });
            for row in rows {
                for column in columns.clone() {
                    patch.buckets[row * BUCKETS + column].push(index as u32);
                }
            }
        }
        patch
    }

    fn bucket(&self, axis: usize, at: f64) -> usize {
        let (low, high) = (f64::from(self.bounds[axis]), f64::from(self.bounds[axis + 2]));
        (((at - low) / (high - low).max(1.0) * BUCKETS as f64).max(0.0) as usize).min(BUCKETS - 1)
    }

    fn value_at(&self, [at_x, at_y]: [f64; 2]) -> Option<f64> {
        let [x0, y0, x1, y1] = self.bounds.map(f64::from);
        if at_x < x0 || at_x > x1 || at_y < y0 || at_y > y1 {
            return None;
        }
        self.buckets[self.bucket(1, at_y) * BUCKETS + self.bucket(0, at_x)].iter().find_map(|&index| {
            let corners = &self.triangles[index as usize];
            let [a, b, c] = corners.map(|index| self.points[index as usize].map(f64::from));
            let twice = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if twice == 0.0 {
                return None;
            }
            let v = ((at_x - a[0]) * (c[1] - a[1]) - (at_y - a[1]) * (c[0] - a[0])) / twice;
            let w = ((b[0] - a[0]) * (at_y - a[1]) - (b[1] - a[1]) * (at_x - a[0])) / twice;
            let u = 1.0 - v - w;
            (u >= -1e-9 && v >= -1e-9 && w >= -1e-9).then(|| {
                let [i, j, k] = corners.map(|index| self.values[index as usize]);
                u * i + v * j + w * k
            })
        })
    }

    pub(super) fn corners(&self, triangle: &[u32; 3]) -> [V2; 3] {
        triangle.map(|index| {
            let [x, y] = self.points[index as usize];
            V2::new(x, y)
        })
    }

    pub(super) fn outline_bits(&self) -> Vec<u32> {
        let mut uses: HashMap<(u32, u32), u8> = HashMap::with_capacity(self.triangles.len() * 2);
        let key = |a: u32, b: u32| (a.min(b), a.max(b));
        for t in &self.triangles {
            for k in 0..3 {
                let count = uses.entry(key(t[k], t[(k + 1) % 3])).or_default();
                *count = count.saturating_add(1);
            }
        }
        self.triangles.iter().map(|t| (0..3).filter(|&k| uses[&key(t[k], t[(k + 1) % 3])] == 1).fold(0, |bits, k| bits | 1 << k)).collect()
    }
}

pub(super) struct Picture {
    pub patches: Vec<Patch>,
    pub floor: f64,
    pub unit: Unit,
    pub veiled: bool,
}

impl Picture {
    pub(super) fn share(&self, patch: &Patch, value: f64) -> f64 {
        if patch.limit > self.floor { ((value - self.floor) / (patch.limit - self.floor)).clamp(0.0, 1.0) } else { 0.0 }
    }

    pub(super) fn blank(&self) -> bool {
        (self.veiled || self.unit == Unit::Celsius) && self.patches.iter().all(|patch| patch.triangles.iter().all(|triangle| self.share(patch, triangle.iter().map(|&at| patch.values[at as usize]).sum::<f64>() / 3.0) < BARELY))
    }

    pub(super) fn bounds(&self) -> Option<[i32; 4]> {
        self.patches.iter().filter(|patch| !patch.triangles.is_empty()).map(|patch| patch.bounds).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
    }

    pub(super) fn draw_order(&self, on_top: PcbLayerId) -> Vec<PcbLayerId> {
        let mut layers: Vec<PcbLayerId> = self.patches.iter().map(|patch| patch.layer).collect::<HashSet<_>>().into_iter().collect();
        let depth = |layer: PcbLayerId| match layer {
            kelvin_engine::pcb::layer::F_CU => i32::MAX,
            kelvin_engine::pcb::layer::B_CU => i32::MIN,
            inner => -i32::from(inner.0),
        };
        layers.sort_by_key(|&layer| (layer == on_top, depth(layer)));
        layers
    }

    pub(super) fn value_at(&self, at: [f64; 2], on_top: PcbLayerId) -> Option<(f64, &Patch)> {
        self.draw_order(on_top).into_iter().rev().find_map(|layer| self.patches.iter().filter(|patch| patch.layer == layer).find_map(|patch| Some((patch.value_at(at)?, patch))))
    }
}

fn carrying(dc: &DcResult) -> HashSet<&str> {
    let most = dc.layers.iter().flat_map(|field| field.amps_per_mm2.iter().copied()).fold(0.0, f64::max);
    dc.layers.iter().filter(|field| most > 0.0 && field.amps_per_mm2.iter().any(|&density| density > most * CARRIES)).map(|field| field.net.as_str()).collect()
}

fn picture_of(dc: &DcResult, nets: &HashSet<&str>, value: impl Fn(&str, f64) -> f64, limit: impl Fn(&str) -> f64) -> Vec<Patch> {
    dc.layers
        .iter()
        .filter(|field| nets.contains(field.net.as_str()))
        .map(|field| {
            let values: Vec<f64> = field.volts.iter().map(|&volts| value(&field.net, volts)).collect();
            let triangles = field.triangles.iter().copied().filter(|t| t.iter().all(|&index| values[index as usize].is_finite())).collect();
            let mut patch = Patch::new(field.layer_id, field.layer.clone(), field.net.clone(), field.points.clone(), triangles, values);
            patch.limit = limit(&field.net);
            patch
        })
        .collect()
}

fn limit_mv(volts: f64) -> f64 {
    volts * LIMIT * 1e3
}

pub(super) fn chip_picture(dc: &DcResult, supply_volts: f64) -> Picture {
    let nets = carrying(dc);
    let source = dc.layers.iter().filter(|field| nets.contains(field.net.as_str())).flat_map(|field| field.volts.iter().copied()).filter(|v| v.is_finite()).fold(f64::NEG_INFINITY, f64::max);
    let patches = picture_of(dc, &nets, |_, volts| (source - volts) * 1e3, |_| limit_mv(supply_volts));
    Picture { patches, floor: 0.0, unit: Unit::Millivolts, veiled: false }
}

fn root(parents: &mut HashMap<String, String>, net: &str) -> String {
    let mut at = net.to_string();
    while let Some(up) = parents.get(&at).filter(|up| **up != at) {
        at = up.clone();
    }
    at
}

pub(super) fn source_volts(dc: &DcResult, setup: &Setup) -> HashMap<String, f64> {
    let net_of = |pin| dc.pins.iter().find(|found| &found.pin == pin).map(|found| found.net.as_str());
    let mut parents = HashMap::new();
    for link in &setup.links {
        let (Some(a), Some(b)) = (link.a.first().and_then(net_of), link.b.first().and_then(net_of)) else { continue };
        let (a, b) = (root(&mut parents, a), root(&mut parents, b));
        if a != b {
            parents.insert(a, b);
        }
    }
    let mut highest: HashMap<String, f64> = HashMap::new();
    for pin in dc.pins.iter().filter(|pin| pin.role == PinRole::Supply) {
        let Some(volts) = pin.volts else { continue };
        let best = highest.entry(root(&mut parents, &pin.net)).or_insert(volts);
        *best = best.max(volts);
    }
    dc.layers.iter().filter_map(|field| Some((field.net.clone(), *highest.get(&root(&mut parents, &field.net))?))).collect()
}

pub(super) fn board_picture(dc: &DcResult, setup: &Setup) -> Picture {
    let sources = source_volts(dc, setup);
    let mut nets = carrying(dc);
    nets.retain(|net| sources.get(*net).is_some_and(|&volts| volts > 0.0));
    let patches = picture_of(dc, &nets, |net, volts| (sources[net] - volts).abs() * 1e3, |net| limit_mv(sources[net]));
    Picture { patches, floor: 0.0, unit: Unit::Millivolts, veiled: true }
}

pub(super) fn heat_picture(thermal: &ThermalResult, layer_of: impl Fn(&str) -> PcbLayerId) -> Picture {
    let peak = &thermal.peak;
    let found = thermal.layers.iter().find(|layer| layer.layer == peak.layer).or_else(|| thermal.layers.first());
    let mut patches = Vec::new();
    if let Some(layer) = found {
        let columns = thermal.x_edges.len().saturating_sub(1);
        let across = thermal.x_edges.len();
        let points: Vec<[i32; 2]> = thermal.y_edges.iter().flat_map(|&y| thermal.x_edges.iter().map(move |&x| [x, y])).collect();
        let mut sums = vec![(0.0, 0u32); points.len()];
        let mut triangles = Vec::new();
        for (index, cell) in layer.celsius.iter().enumerate() {
            let Some(celsius) = *cell else { continue };
            let first = index / columns * across + index % columns;
            let [a, b, c, d] = [first, first + 1, first + across + 1, first + across];
            for corner in [a, b, c, d] {
                sums[corner].0 += f64::from(celsius);
                sums[corner].1 += 1;
            }
            triangles.extend([[a, b, c], [a, c, d]].map(|t| t.map(|corner| corner as u32)));
        }
        let values = sums.iter().map(|&(sum, count)| sum / f64::from(count.max(1))).collect();
        let mut patch = Patch::new(layer_of(&layer.layer), layer.layer.clone(), String::new(), points, triangles, values);
        patch.limit = HOT_END_C;
        patches.push(patch);
    }
    Picture { patches, floor: ThermalOptions::default().ambient_c, unit: Unit::Celsius, veiled: false }
}
