// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/api/api_sch_sim_run.cpp (consoleProblems).

use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

use super::problem;
use crate::kiapi::backplane::sim::{self, ProblemKind, ProblemSeverity};

const MOST_PROBLEMS: usize = 60;
const PROBE_NODE: &str = "probe_int_";

const NO_CONVERGENCE: &[&str] = &[
    "timestep too small", "iteration limit reached", "no convergence", "convergence problems", "could not be simulated successfully",
    "without convergence", "transient op failed", "trouble with",
];
const MISSING_MODEL: &[&str] = &[
    "unable to find definition of model", "could not find a valid modelname", "can't find model", "cannot find model", "unknown model type",
    "no such model", "model issue on line",
];
const MISSING_LIBRARY: &[&str] = &["could not find include file", "can't find include", "could not open library file"];
const CONSEQUENCES: &[&str] = &[
    "no circuits loaded", "there aren't any circuits loaded", "circuit not parsed", "cannot recover and awaits to be reset",
    "simulation(s) aborted", "simulation interrupted due to error", "analysis failed",
];

static CHECK_NODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)check nodes?\s+(\S+)(?:\s+and\s+(\S+))?").expect("a valid pattern"));
static TROUBLE_NODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)trouble with node\s+"?([^"\s]+)"?"#).expect("a valid pattern"));
static TROUBLE_INSTANCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)trouble with\s+\S*-instance\s+(\S+)").expect("a valid pattern"));
static UNKNOWN_SUBCKT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)unknown subckt:\s*(\S+)").expect("a valid pattern"));

#[derive(Debug, Clone, Default)]
pub(super) struct Names {
    pub item_refs: BTreeMap<String, String>,
    pub node_nets: BTreeMap<String, String>,
    pub devices: i32,
}

impl Names {
    pub fn reference(&self, item: &str) -> Option<&String> {
        let item = item.to_lowercase();
        let inside = item.split_once('.').and_then(|(head, tail)| self.item_refs.get(tail).or_else(|| self.item_refs.get(head)));
        inside.or_else(|| self.item_refs.get(&item))
    }

    fn probed(&self, node: &str) -> Option<(String, Option<String>)> {
        let rest = node.strip_prefix(PROBE_NODE)?;
        let known = self.node_nets.keys().find(|known| rest.strip_prefix(known.as_str()).is_some_and(|device| device.len() > 1 && device.starts_with('_')))?;
        let mut device = &rest[known.len() + 1..];
        loop {
            if let Some(reference) = self.reference(device) {
                return Some((known.clone(), Some(reference.clone())));
            }
            match device.rfind('_') {
                Some(cut) if cut > 0 => device = &device[..cut],
                _ => return Some((known.clone(), None)),
            }
        }
    }
}

struct Found<'n> {
    names: &'n Names,
    seen: HashSet<(i32, String, String)>,
    problems: Vec<sim::Problem>,
}

impl Found<'_> {
    fn add(&mut self, kind: ProblemKind, severity: ProblemSeverity, reference: Option<&String>, node: &str, text: &str) {
        let mut reference = reference.cloned();
        let mut node = node.to_lowercase();
        if let Some((known, device)) = self.names.probed(&node) {
            node = known;
            reference = reference.or(device);
        }
        let reference = reference.unwrap_or_default();
        if !self.seen.insert((kind as i32, reference.clone(), node.clone())) || self.problems.len() >= MOST_PROBLEMS {
            return;
        }
        let net = self.names.node_nets.get(&node).cloned().unwrap_or_default();
        self.problems.push(sim::Problem { reference, node, net, ..problem(kind, severity, text) });
    }

    fn singular(&mut self, text: &str) {
        let names = self.names;
        let told = |found: &mut Self, node: &str| match node.split_once('#') {
            Some((device, _)) => found.add(ProblemKind::PkSingularMatrix, ProblemSeverity::PsError, names.reference(device), "", text),
            None => found.add(ProblemKind::PkSingularMatrix, ProblemSeverity::PsError, None, node, text),
        };
        let named = CHECK_NODE.captures(text);
        told(self, named.as_ref().and_then(|named| named.get(1)).map_or("", |node| node.as_str()));
        if let Some(other) = named.as_ref().and_then(|named| named.get(2)) {
            told(self, other.as_str());
        }
    }
}

pub(super) fn text_lines(log: &str) -> Vec<&str> {
    log.split(['\r', '\n']).map(str::trim_end).filter(|line| !line.is_empty()).collect()
}

pub(super) fn problems(lines: &[&str], load_lines: usize, names: &Names, told: Vec<sim::Problem>) -> (Vec<sim::Problem>, bool) {
    let mut found = Found { names, seen: HashSet::new(), problems: told };
    let mut failed = false;
    let mut last_item: Option<&String> = None;
    for (index, line) in lines.iter().enumerate() {
        let text = line.trim();
        let line = text.to_lowercase();
        if line.is_empty() {
            continue;
        }
        last_item = names.reference(line.split([' ', '\t']).next().unwrap_or_default()).or(last_item);
        let has = |phrases: &[&str]| phrases.iter().any(|phrase| line.contains(phrase));
        let is_error = line.starts_with("error") || line.contains(" error:") || line.starts_with("fatal");
        let capture = |pattern: &Regex| pattern.captures(text).map(|found| found[1].to_owned());
        if has(&["singular matrix"]) {
            found.singular(text);
        } else if has(NO_CONVERGENCE) {
            let node = capture(&TROUBLE_NODE);
            let instance = if node.is_none() { capture(&TROUBLE_INSTANCE) } else { None };
            let reference = instance.and_then(|instance| names.reference(&instance));
            found.add(ProblemKind::PkNoConvergence, ProblemSeverity::PsError, reference, &node.unwrap_or_default(), text);
        } else if has(&["mif-error"]) || (is_error && has(&["code model"])) {
            found.add(ProblemKind::PkCodeModels, ProblemSeverity::PsError, last_item, "", text);
            failed = true;
        } else if has(&["unknown subckt"]) {
            let named = capture(&UNKNOWN_SUBCKT).and_then(|item| names.reference(&item));
            found.add(ProblemKind::PkMissingModel, ProblemSeverity::PsError, named.or(last_item), "", text);
            failed = true;
        } else if has(MISSING_MODEL) {
            found.add(ProblemKind::PkMissingModel, ProblemSeverity::PsError, last_item, "", text);
            failed = true;
        } else if has(MISSING_LIBRARY) || (has(&["include"]) && has(&["no such file"])) {
            found.add(ProblemKind::PkLibraryNotFound, ProblemSeverity::PsError, None, "", text);
            failed = true;
        } else if has(CONSEQUENCES) {
            failed = true;
        } else if is_error && !has(&["measure", "meas "]) {
            let loading = index < load_lines;
            found.add(if loading { ProblemKind::PkNetlist } else { ProblemKind::PkOther }, ProblemSeverity::PsError, last_item, "", text);
            failed |= loading;
        }
    }
    (found.problems, failed)
}
