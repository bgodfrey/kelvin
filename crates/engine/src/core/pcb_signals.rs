mod coupling;
mod native;
mod planes;

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::ax::review::{Rails, ground_named, interface_of, limit_of, volts_of};
use crate::geom::{V2, rtree::RTree, seg::Seg, shape_arc::ShapeArc};
use crate::libeval::drc_rule::Severity;
use crate::pcb::board::Board;
use crate::pcb::drc::report::severity_string;
use crate::pcb::drc::dp_suffix::match_dp_suffix;
use crate::pcb::layer::{PcbLayerId, copper_stack};
use crate::pcb::net_settings::NetSettings;
use crate::pcb::track::{BoardTrack, Track, Via};

use super::args::{ArgDef, ArgKind, Args};
use super::pcb_net_query::{missing_net, named_net};
use super::queries::QueryDef;
use super::{CommandError, Engine, ReadScope};

pub(super) const CHECK_SIGNALS: QueryDef = QueryDef {
    name: "board.check_signals",
    effects: &[],
    scope: ReadScope::Board,
    title: "Check fast signals",
    description: "Finds fast nets by name and project class. Checks explicit KiCad 11 return path and stub length rules separately on all named chains. Marks gaps in ground, distant return vias, unused via barrels, coupled traces, forks and impedance changes. Positions are in millimetres.",
    args: &[ArgDef::new("nets", ArgKind::Texts, "Replace automatic selection with these net names. An empty list skips automatic checks. Explicit board rules always apply.")],
    run: check,
};

fn fast(name: &str) -> bool {
    let upper = name.rsplit('/').next().unwrap_or_default().to_ascii_uppercase();
    let compact: String = upper.chars().filter(char::is_ascii_alphanumeric).collect();
    ["HIGHSPEED", "FASTSIGNAL", "DIFFPAIR", "CONTROLLEDIMPEDANCE", "50OHM", "90OHM", "100OHM"].iter().any(|word| compact.contains(word))
        || upper.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| {
            let stem = word.trim_end_matches(|c: char| c.is_ascii_digit());
            stem.ends_with("CLK")
                || stem.ends_with("CLOCK")
                || matches!(
                    stem,
                    "FAST"
                        | "HS"
                        | "SCK"
                        | "SCLK"
                        | "DQ"
                        | "DQS"
                        | "MOSI"
                        | "MISO"
                        | "RGMII"
                        | "RMII"
                        | "MII"
                        | "SDIO"
                        | "SDMMC"
                        | "SERDES"
                        | "MDI"
                        | "SATA"
                        | "TMDS"
                        | "LVDS"
                        | "MIPI"
                        | "HDMI"
                        | "SPI"
                        | "QSPI"
                        | "OSPI"
                        | "ETH"
                        | "PCIE"
                        | "USB"
                        | "DDR"
                        | "LPDDR"
                )
                || ["DDR", "LPDDR", "USB", "PCIE", "HDMI", "LVDS", "MIPI", "RGMII", "RMII"].iter().any(|prefix| word.starts_with(prefix))
        })
}

fn fast_name(board: &Board, name: &str) -> bool {
    if name.starts_with("unconnected-") {
        return false;
    }
    let leaf = name.rsplit('/').next().unwrap_or_default().to_ascii_uppercase();
    let (polarity, mate, _) = match_dp_suffix(name);
    if polarity != 0 && limit_of(interface_of(name)).is_some() && board.find_net_by_name(&mate).is_some() {
        return true;
    }
    fast(&leaf)
        && volts_of(&leaf).is_none()
        && !leaf.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| {
            matches!(
                word,
                "VBUS"
                    | "VCC"
                    | "VDD"
                    | "PWR"
                    | "SCL"
                    | "SDA"
                    | "CEC"
                    | "HOTPLUG"
                    | "ID"
                    | "EN"
                    | "RESET"
                    | "RST"
                    | "NRST"
                    | "NWAKE"
                    | "NCLKREQ"
                    | "LED"
                    | "NLED"
            )
        })
}

fn ground(name: &str) -> bool {
    ground_named(name)
        || name
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| matches!(word.trim_end_matches(|c: char| c.is_ascii_digit()), "GND" | "AGND" | "DGND" | "PGND" | "VSS" | "GROUND" | "0V"))
}

pub struct SignalFinding {
    pub nets: Vec<String>,
    pub at: V2,
    pub layer: String,
    pub message: String,
    pub severity: Severity,
    kind: &'static str,
    rule: Option<String>,
}

impl SignalFinding {
    fn json(self) -> Value {
        let mut finding = json!({
            "kind": self.kind, "nets": self.nets, "x": mm(self.at.x), "y": mm(self.at.y),
            "layer": self.layer, "message": self.message, "severity": severity_string(self.severity),
        });
        if let Some(name) = self.rule {
            finding["rule"] = Value::String(name);
        }
        finding
    }
}

pub struct SignalCheck {
    pub nets: Vec<String>,
    pub warnings: Vec<SignalFinding>,
    pub rules: Vec<SignalFinding>,
    pub notes: BTreeSet<String>,
}

impl SignalCheck {
    pub fn findings(&self) -> impl Iterator<Item = &SignalFinding> {
        self.warnings.iter().chain(&self.rules)
    }
}

struct Report<'a> {
    board: &'a Board,
    warnings: Vec<SignalFinding>,
    notes: BTreeSet<String>,
}

impl Report<'_> {
    fn warn(&mut self, kind: &'static str, nets: &[i32], at: V2, layer: PcbLayerId, message: String) {
        let nets = nets.iter().map(|&net| self.board.net_name(net).to_owned()).collect();
        self.warnings.push(SignalFinding { kind, nets, at, layer: self.board.layer_name(layer), message, severity: Severity::Warning, rule: None });
    }
}

fn mm(nm: i32) -> f64 {
    f64::from(nm) / 1e6
}

fn check(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let report = check_signals(engine, args.gives("nets").then(|| args.texts("nets")))?;
    let rows = |items: Vec<SignalFinding>| items.into_iter().map(SignalFinding::json).collect::<Vec<_>>();
    Ok(json!({"nets":report.nets, "warnings":rows(report.warnings), "notes":report.notes, "rules":rows(report.rules)}))
}

pub fn check_signals(engine: &Engine, selection: Option<&[String]>) -> Result<SignalCheck, CommandError> {
    let board = engine.design().open_board()?;
    let mut nets = BTreeSet::new();
    if let Some(names) = selection {
        for name in names {
            nets.insert(named_net(board, name).ok_or_else(|| missing_net(board, "nets", name))?);
        }
    } else {
        let rails = Rails::of(engine.design(), board);
        let settings = NetSettings::load(engine.project.as_ref().map(|project| &project.file), &board.legacy);
        for (id, name) in board.nets.iter().enumerate().skip(1) {
            if !name.is_empty()
                && !ground(name)
                && !rails.is_ground(id as i32)
                && (fast(&settings.effective_net_class(name).name()) || (!rails.is_power(id as i32) && fast_name(board, name)))
            {
                nets.insert(id as i32);
            }
        }
    }
    let mut report = Report { board, warnings: Vec::new(), notes: BTreeSet::new() };
    if !nets.is_empty() {
        let mut routes = BTreeMap::<i32, Route>::new();
        let mut returns = Vec::new();
        for item in &board.tracks {
            match item {
                BoardTrack::Via(via) if ground(board.net_name(via.net)) => returns.push(via),
                BoardTrack::Via(via) if nets.contains(&via.net) => routes.entry(via.net).or_default().vias.push(via),
                BoardTrack::Track(track) if nets.contains(&track.net) => routes.entry(track.net).or_default().tracks.push(track),
                _ => {}
            }
        }
        let planes = planes::Planes::new(board, &mut report);
        for (net, route) in routes {
            route.inspect(net, &planes, &returns, &mut report);
        }
        coupling::inspect(&nets, &mut report);
    }
    let nets = nets.iter().map(|&id| board.net_name(id).to_owned()).collect();
    Ok(SignalCheck { nets, warnings: report.warnings, notes: report.notes, rules: native::findings(engine, board)? })
}

#[derive(Default)]
struct Route<'a> {
    tracks: Vec<&'a Track>,
    vias: Vec<&'a Via>,
}

fn interior(track: &Track, point: V2) -> bool {
    let cap = f64::from(track.width) / 2.0;
    point.distance(track.start) > cap
        && point.distance(track.end) > cap
        && match track.mid {
            Some(mid) => ShapeArc::new(track.start, mid, track.end, 0).nearest_point(point).distance(point) <= 1.0,
            None => Seg::new(track.start, track.end).contains(point),
        }
}

impl Route<'_> {
    fn inspect(&self, net: i32, planes: &planes::Planes, returns: &[&Via], report: &mut Report) {
        let mut nodes = BTreeMap::<(V2, PcbLayerId), Vec<i32>>::new();
        let mut index = RTree::<usize, i32>::new();
        for (i, t) in self.tracks.iter().enumerate() {
            let (lo, hi) = if let Some(mid) = t.mid {
                let bounds = ShapeArc::new(t.start, mid, t.end, 0).bbox(1);
                ([bounds.left(), bounds.top()], [bounds.right(), bounds.bottom()])
            } else {
                ([t.start.x.min(t.end.x), t.start.y.min(t.end.y)], [t.start.x.max(t.end.x), t.start.y.max(t.end.y)])
            };
            index.insert(lo, hi, i);
            for at in [t.start, t.end] {
                nodes.entry((at, t.layer)).or_default().push(t.width);
            }
        }
        let stack = copper_stack(report.board.copper_layer_count);
        for via in &self.vias {
            let span = via.layer_set(report.board.copper_layer_count, false, false);
            for &layer in &stack {
                if span.contains(layer) {
                    nodes.entry((via.pos, layer)).or_default();
                }
            }
        }
        for (&(at, layer), widths) in &mut nodes {
            index.search([at.x, at.y], [at.x, at.y], |i| {
                let t = self.tracks[i];
                if t.layer == layer && interior(t, at) {
                    widths.extend([t.width; 2]);
                }
                true
            });
            if widths.is_empty() {
                continue;
            }
            if widths.len() >= 3 {
                report.warn("branch", &[net], at, layer, format!("{} trace arms meet here.", widths.len()));
            }
            widths.sort_unstable();
            if widths.first() != widths.last() {
                report.warn(
                    "impedance",
                    &[net],
                    at,
                    layer,
                    format!("Trace width changes from {:.3} to {:.3} mm.", mm(widths[0]), mm(widths[widths.len() - 1])),
                );
            }
        }
        planes.inspect(&self.tracks, &nodes, report);
        for via in &self.vias {
            let at = via.pos;
            let used: Vec<_> = stack
                .iter()
                .copied()
                .filter(|&layer| {
                    nodes.get(&(at, layer)).is_some_and(|w| !w.is_empty())
                        && via.layer_set(report.board.copper_layer_count, false, false).contains(layer)
                })
                .collect();
            let Some(&first) = used.first() else { continue };
            let last = used[used.len() - 1];
            let (top, bottom) = via.layer_pair();
            if top != first || bottom != last {
                report.warn("stub", &[net], at, first, "Part of the via extends beyond the routed layers.".into());
            }
            if first == last {
                continue;
            }
            if !returns.iter().any(|v| {
                let layers = v.layer_set(report.board.copper_layer_count, false, false);
                at.distance(v.pos) <= 2e6 && layers.contains(first) && layers.contains(last)
            }) {
                report.warn("return_via", &[net], at, first, "No ground via spans this layer change within 2 mm.".into());
            }
            let arms: usize = used.iter().map(|&layer| nodes[&(at, layer)].len()).sum();
            if arms > 2 && used.iter().all(|&layer| nodes[&(at, layer)].len() < 3) {
                report.warn("branch", &[net], at, first, format!("{arms} trace arms meet at this via."));
            }
            let a = nodes[&(at, first)][0];
            let b = nodes[&(at, last)][0];
            if a != b || planes.height(first) != planes.height(last) {
                report.warn("impedance", &[net], at, first, "Trace width or distance to ground changes at this via.".into());
            }
        }
    }
}
