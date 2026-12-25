// Port of KiCad 10.0.8 pcbnew/ratsnest/ratsnest_view_item.cpp (ViewDraw: which unconnected edges are drawn, the cross of a zero edge, the curve) and pcbnew/tools/pcb_control.cpp (RatsnestModeCycle, NetColorModeCycle).

use std::collections::{HashMap, HashSet};

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::connectivity::UnconnectedEdge;
use kelvin_engine::pcb::layer::Lset;

pub const CROSS_SIZE: i32 = 200_000;
const CURVE_BOW: f64 = 0.1;
const CURVE_SEGMENTS: usize = 24;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    All,
    Visible,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NetColorMode {
    All,
    #[default]
    Ratsnest,
    Off,
}

impl NetColorMode {
    pub fn from_index(index: i64) -> NetColorMode {
        match index {
            0 => NetColorMode::All,
            2 => NetColorMode::Off,
            _ => NetColorMode::Ratsnest,
        }
    }

    pub fn index(self) -> i64 {
        match self {
            NetColorMode::All => 0,
            NetColorMode::Ratsnest => 1,
            NetColorMode::Off => 2,
        }
    }

    pub fn cycle(self) -> NetColorMode {
        match self {
            NetColorMode::All => NetColorMode::Ratsnest,
            NetColorMode::Ratsnest => NetColorMode::Off,
            NetColorMode::Off => NetColorMode::All,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            NetColorMode::All => "All nets",
            NetColorMode::Ratsnest => "Ratsnest only",
            NetColorMode::Off => "Off",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Edge {
    pub net: i32,
    pub source: V2,
    pub target: V2,
    pub source_item: Kiid,
    pub target_item: Kiid,
    pub source_layers: Lset,
    pub target_layers: Lset,
    pub visible: bool,
}

impl Edge {
    pub fn new(edge: &UnconnectedEdge, source_item: Kiid, target_item: Kiid, source_layers: Lset, target_layers: Lset) -> Edge {
        Edge { net: edge.net, source: edge.source_pos, target: edge.target_pos, source_item, target_item, source_layers, target_layers, visible: edge.visible }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    pub global: bool,
    pub mode: Mode,
    pub curved: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Local {
    base: bool,
    overrides: HashMap<Kiid, bool>,
}

impl Local {
    pub fn new(base: bool) -> Local {
        Local { base, overrides: HashMap::new() }
    }

    pub fn reset(&mut self, shown: bool) {
        self.base = shown;
        self.overrides.clear();
    }

    pub fn visible(&self, item: Kiid) -> bool {
        self.overrides.get(&item).copied().unwrap_or(self.base)
    }

    pub fn set(&mut self, item: Kiid, visible: bool) {
        self.overrides.insert(item, visible);
    }
}

pub fn cycle(rules: Rules) -> Rules {
    match (rules.global, rules.mode) {
        (false, _) => Rules { global: true, mode: Mode::All, ..rules },
        (true, Mode::All) => Rules { mode: Mode::Visible, ..rules },
        (true, Mode::Visible) => Rules { global: false, ..rules },
    }
}

pub fn curve_control_point(source: V2, target: V2) -> [f64; 2] {
    let [span_x, span_y] = [f64::from(target.x) - f64::from(source.x), f64::from(target.y) - f64::from(source.y)];
    [f64::from(source.x) + 0.5 * span_x - CURVE_BOW * span_y, f64::from(source.y) + 0.5 * span_y + CURVE_BOW * span_x]
}

fn curve(source: V2, target: V2) -> Vec<[V2; 2]> {
    let control = curve_control_point(source, target);
    let (a, b) = ([f64::from(source.x), f64::from(source.y)], [f64::from(target.x), f64::from(target.y)]);
    let point = |t: f64| {
        let u = 1.0 - t;
        let at = |i: usize| u * u * u * a[i] + 3.0 * u * u * t * control[i] + 3.0 * u * t * t * control[i] + t * t * t * b[i];
        V2::new(at(0).round() as i32, at(1).round() as i32)
    };
    let points: Vec<V2> = (0..=CURVE_SEGMENTS).map(|step| if step == 0 { source } else if step == CURVE_SEGMENTS { target } else { point(step as f64 / CURVE_SEGMENTS as f64) }).collect();
    points.array_windows().map(|&[a, b]| [a, b]).collect()
}

fn cross(at: V2) -> [[V2; 2]; 2] {
    let (d, e) = (V2::new(CROSS_SIZE, CROSS_SIZE), V2::new(CROSS_SIZE, -CROSS_SIZE));
    [[at - d, at + d], [at - e, at + e]]
}

pub fn segments(rules: Rules, edges: &[Edge], hidden_nets: &HashSet<i32>, local: &Local, visible_layers: Lset) -> Vec<(i32, [V2; 2])> {
    let mut lines = Vec::new();
    for edge in edges {
        if !edge.visible || hidden_nets.contains(&edge.net) {
            continue;
        }
        let (source, target) = (local.visible(edge.source_item), local.visible(edge.target_item));
        let mut show = if rules.global { source && target } else { source || target };
        if rules.mode == Mode::Visible && show {
            show = edge.source_layers.and(visible_layers).any() && edge.target_layers.and(visible_layers).any();
        }
        if !show {
            continue;
        }
        let drawn = if edge.source == edge.target {
            cross(edge.source).to_vec()
        } else if rules.curved {
            curve(edge.source, edge.target)
        } else {
            vec![[edge.source, edge.target]]
        };
        lines.extend(drawn.into_iter().map(|line| (edge.net, line)));
    }
    lines
}
