// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/api/api_sch_sim_run.cpp (KindOf, Wanted, MinMaxPoints, Fill,
// ReadPlot).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use kelvin_engine::sim::simulator::circuit_model::vector_to_signal;
use kelvin_engine::sim::simulator::ngspice::drive::Driven;
use kelvin_engine::sim::simulator::raw::Data;
use kelvin_engine::sim::simulator::{SimType, trace};
use regex::Regex;

use super::console::Names;
use super::netlist::is_ground;
use crate::kiapi::backplane::sim::{self, Thinning, VectorKind};

static S_PARAMETER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[syz]_\d+_\d+$").expect("a valid pattern"));

struct Sent {
    vector: usize,
    real: Vec<f64>,
    imag: Vec<f64>,
    is_axis: bool,
}

pub(super) struct Reader<'r> {
    pub names: &'r Names,
    pub signals: &'r [String],
    pub max_points: usize,
    pub every_nth: bool,
    pub measured: BTreeSet<String>,
    pub matched: BTreeSet<String>,
    pub thinned: Thinning,
    pub axis_end: Option<(String, f64)>,
}

fn inner<'s>(name: &'s str, prefix: &str) -> Option<&'s str> {
    name.strip_prefix(prefix)?.strip_suffix(')').filter(|inner| !inner.is_empty())
}

fn axis_name(kind: SimType, names: &[String]) -> String {
    match kind {
        SimType::Ac | SimType::Sp | SimType::Noise | SimType::Fft => "frequency".to_owned(),
        SimType::Dc => names.iter().map(|name| name.to_lowercase()).find(|name| name.ends_with("-sweep")).unwrap_or_else(|| "sweep".to_owned()),
        SimType::Tran => "time".to_owned(),
        _ => String::new(),
    }
}

fn mark_extremes(marks: &mut [bool], sent: &Sent, buckets: usize) {
    let count = marks.len();
    let complex = sent.imag.len() == count;
    let key = |index: usize| if complex { sent.real[index] * sent.real[index] + sent.imag[index] * sent.imag[index] } else { sent.real[index] };
    for bucket in 0..buckets {
        let (from, to) = (bucket * count / buckets, (bucket + 1) * count / buckets);
        if from >= to {
            continue;
        }
        let (mut lowest, mut highest) = (from, from);
        for index in from + 1..to {
            if key(index) < key(lowest) {
                lowest = index;
            } else if key(index) > key(highest) {
                highest = index;
            }
        }
        marks[lowest] = true;
        marks[highest] = true;
    }
}

fn min_max_points(group: &[Sent], count: usize, most: usize) -> Vec<usize> {
    let curves: Vec<&Sent> = group.iter().filter(|sent| !sent.is_axis).collect();
    let curves = if curves.is_empty() { group.iter().collect() } else { curves };
    let keep = |buckets: usize| -> Vec<usize> {
        let mut marks = vec![false; count];
        marks[0] = true;
        marks[count - 1] = true;
        curves.iter().for_each(|sent| mark_extremes(&mut marks, sent, buckets));
        (0..count).filter(|index| marks[*index]).collect()
    };
    let mut best = Vec::new();
    let (mut low, mut high) = (1, most / 2);
    let mut middle = high;
    while low <= high {
        let points = keep(middle);
        if points.len() <= most {
            best = points;
            low = middle + 1;
        } else {
            high = middle - 1;
        }
        middle = low + high.saturating_sub(low) / 2;
    }
    best
}

fn every_nth_point(count: usize, most: usize) -> Vec<usize> {
    let stride = (count - 1 + most - 2) / (most - 1);
    (0..count - 1).step_by(stride).chain([count - 1]).collect()
}

impl Reader<'_> {
    fn kind_of(&self, name: &str, kind: SimType) -> (VectorKind, String) {
        let none = |kind: VectorKind| (kind, String::new());
        match name {
            "time" => return none(VectorKind::VkTime),
            "frequency" => return none(VectorKind::VkFrequency),
            name if name.ends_with("-sweep") => return none(VectorKind::VkSweep),
            name if name.starts_with("pole(") => return none(VectorKind::VkPole),
            name if name.starts_with("zero(") => return none(VectorKind::VkZero),
            name if name.contains("noise") => return none(VectorKind::VkNoise),
            name if kind == SimType::Sp && S_PARAMETER.is_match(name) => return none(VectorKind::VkSparam),
            _ => {}
        }
        let (found, signal) = vector_to_signal(name);
        if found == trace::CURRENT {
            let reference = name.split_once("#branch").and_then(|(device, _)| self.names.item_refs.get(device));
            return (VectorKind::VkCurrent, reference.map_or(signal, |reference| format!("I({reference})")));
        }
        if found == trace::POWER {
            return (VectorKind::VkPower, signal);
        }
        if found == trace::VOLTAGE && (self.names.node_nets.contains_key(name) || is_ground(name)) {
            return (VectorKind::VkVoltage, signal);
        }
        if let Some(node) = inner(name, "v(") {
            return (VectorKind::VkVoltage, format!("V({node})"));
        }
        let curves = !matches!(kind, SimType::Tf | SimType::Pz | SimType::Sp | SimType::Noise);
        if found == trace::VOLTAGE && curves && !name.contains(['(', '#']) {
            return (VectorKind::VkVoltage, signal);
        }
        none(VectorKind::VkOther)
    }

    fn wanted(&self, signal: &str) -> BTreeSet<String> {
        let request = signal.trim().to_lowercase().replace(' ', "");
        let net = inner(&request, "v(").unwrap_or(&request).to_owned();
        let rooted = format!("/{net}");
        let named = |(node, name): &(&String, &String)| {
            let name = name.to_lowercase();
            name == net || name == rooted || **node == rooted
        };
        let nodes = self.names.node_nets.iter().filter(named).map(|(node, _)| node.clone());
        let nodes: Vec<String> = nodes.chain([net.clone()]).collect();
        nodes.into_iter().flat_map(|node| [format!("v({node})"), node]).chain([request]).collect()
    }

    fn thin(&mut self, group: &[Sent], count: usize) -> Vec<usize> {
        let extremes = if self.every_nth { Vec::new() } else { min_max_points(group, count, self.max_points) };
        if self.thinned != Thinning::ThEveryNth {
            self.thinned = if extremes.is_empty() { Thinning::ThEveryNth } else { Thinning::ThMinMax };
        }
        if extremes.is_empty() { every_nth_point(count, self.max_points) } else { extremes }
    }

    fn fill(&mut self, sent: Vec<Sent>, vectors: &mut [sim::Vector]) {
        let mut by_length: BTreeMap<usize, Vec<Sent>> = BTreeMap::new();
        for sent in sent {
            by_length.entry(sent.real.len()).or_default().push(sent);
        }
        for (count, group) in by_length {
            let keep = (self.max_points >= 2 && count > self.max_points).then(|| self.thin(&group, count));
            for sent in group {
                let put = |values: Vec<f64>| match &keep {
                    Some(keep) => keep.iter().map(|index| values[*index]).collect(),
                    None => values,
                };
                let vector = &mut vectors[sent.vector];
                if sent.imag.len() == count {
                    vector.imag = put(sent.imag);
                }
                vector.real = put(sent.real);
            }
        }
    }

    pub fn read(&mut self, driven: &Driven, out: &mut sim::RunSimulationResponse, kind: SimType, main_plot: bool) {
        let plot = driven.current_plot();
        if plot == "const" {
            return;
        }
        let mut names = driven.vector_names();
        let axis = axis_name(kind, &names);
        names.sort_by_key(|name| name.to_lowercase() != axis);
        let all = self.signals.iter().any(|signal| signal.trim() == "*");
        let wanted: Vec<(String, BTreeSet<String>)> = self.signals.iter().filter(|signal| signal.trim() != "*").map(|signal| (signal.clone(), self.wanted(signal))).collect();
        let any_data = all || !wanted.is_empty();
        let mut sent = Vec::new();
        for name in names {
            let lower = name.to_lowercase();
            let Some(vector) = driven.vector(&name) else { continue };
            let is_axis = !axis.is_empty() && lower == axis;
            let (real, imag): (Vec<f64>, Vec<f64>) = match vector.data {
                Data::Real(values) => (values, Vec::new()),
                Data::Complex(values) => values.into_iter().unzip(),
            };
            let Some(last) = real.last().copied().filter(|_| !self.measured.contains(&lower)) else { continue };
            let complex = !imag.is_empty() && !is_axis;
            let (kind, signal) = self.kind_of(&lower, kind);
            if is_axis && main_plot {
                out.points = real.len() as i32;
                self.axis_end = Some((lower.clone(), last));
            }
            if real.len() == 1 && !is_axis {
                out.values.push(sim::Value { name: lower.clone(), signal: signal.clone(), value: last, kind: kind as i32 });
            }
            let mut send = any_data && (all || is_axis);
            for (asked, _) in wanted.iter().filter(|(_, names)| names.contains(&lower) || names.contains(&signal.to_lowercase())) {
                send = true;
                self.matched.insert(asked.clone());
            }
            if real.len() == 1 && !complex && !send {
                continue;
            }
            if send {
                sent.push(Sent { vector: out.vectors.len(), imag: if complex { imag } else { Vec::new() }, is_axis, real: real.clone() });
            }
            let plot = if main_plot { String::new() } else { plot.clone() };
            out.vectors.push(sim::Vector { name: lower, signal, kind: kind as i32, length: real.len() as u32, complex, plot, ..Default::default() });
        }
        self.fill(sent, &mut out.vectors);
    }
}
