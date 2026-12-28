mod dc;

use std::collections::BTreeSet;

use kelvin_engine::ax::Checked;
use kelvin_engine::core::{Engine, checks::erc_input};
use kelvin_engine::sch::netlist::{refuse_unread_netlist, spice::SpiceExporter, with_loaded};
use kelvin_engine::sim::simulator::circuit_model::sch_text_sim_command;
use kelvin_engine::xray::{self, Schematic, ThermalOptions};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Report {
    pub erc: Check,
    pub drc: Check,
    pub parity: Check,
    pub opens: Check,
    pub xray: Check,
    pub simulation: Check,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Check {
    pub status: Status,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum Status {
    Passed,
    Failed(Vec<String>),
    Unavailable(String),
}

impl Check {
    fn unavailable(reason: impl ToString) -> Self {
        Self { status: Status::Unavailable(reason.to_string()), warnings: Vec::new() }
    }

    fn finish(errors: Vec<String>, mut warnings: Vec<String>, gaps: Vec<String>) -> Self {
        let status = if !errors.is_empty() {
            warnings.extend(gaps);
            Status::Failed(errors)
        } else if !gaps.is_empty() {
            Status::Unavailable(gaps.join("\n"))
        } else {
            Status::Passed
        };
        Self { status, warnings }
    }
}

pub fn inspect(engine: &mut Engine) -> Report {
    inspect_with(engine, None)
}

#[derive(Serialize)]
pub(crate) struct PlanReport {
    #[serde(flatten)]
    pub checks: Report,
    #[serde(skip_serializing_if = "Option::is_none")]
    dc_load: Option<dc::LoadBank>,
}

impl PlanReport {
    pub fn simulation_name(&self) -> String {
        match &self.dc_load { Some(model) => format!("Simulation at {} V DC", model.volts), None => "Simulation".into() }
    }
}

pub(crate) fn inspect_plan(engine: &mut Engine, plan: &kelvin_engine::parts::plan::Plan, power: &str) -> PlanReport {
    let mut dc_load = dc::LoadBank::from_plan(plan, power);
    let checks = inspect_with(engine, dc_load.as_mut());
    PlanReport { checks, dc_load }
}

fn inspect_with(engine: &mut Engine, mut model: Option<&mut dc::LoadBank>) -> Report {
    let erc_list = engine.ax().listed_check(true);
    let erc = match &erc_list {
        Ok(list) => page(engine, list, Checked::Erc, 0),
        Err(error) => Check::unavailable(error),
    };
    let drc_list = engine.ax().listed_check(false);
    let (drc, parity) = match &drc_list {
        Ok(list) => (page(engine, list, Checked::Drc, 0), page(engine, list, Checked::Drc, 2)),
        Err(error) => (Check::unavailable(error), Check::unavailable(error)),
    };
    let opens = opens(engine, drc_list.as_ref().ok()).unwrap_or_else(Check::unavailable);
    if model.is_some() && [&erc, &drc, &parity, &opens].iter().any(|check| check.status != Status::Passed) {
        return Report {
            erc, drc, parity, opens,
            xray: Check::unavailable("Resolve the circuit and board checks before measuring power."),
            simulation: Check::unavailable("Resolve the circuit and board checks before simulation."),
        };
    }
    Report {
        erc,
        drc,
        parity,
        opens,
        xray: power(engine, model.as_deref_mut()).unwrap_or_else(Check::unavailable),
        simulation: simulate(engine, erc_list.as_ref().ok(), model).unwrap_or_else(Check::unavailable),
    }
}

fn parity_rule(code: &str) -> bool {
    matches!(
        code,
        "missing_footprint"
            | "duplicate_footprints"
            | "extra_footprint"
            | "net_conflict"
            | "footprint_symbol_mismatch"
            | "footprint_filters_mismatch"
            | "footprint_symbol_field_mismatch"
    )
}

fn page(engine: &Engine, list: &Value, kind: Checked, index: usize) -> Check {
    let Some(report) = engine.ax().last_check(kind) else {
        return Check::unavailable("The check returned no report.");
    };
    let (Some(markers), Some(ignored)) = (list["pages"][index]["markers"].as_array(), list["ignored"]["tests"].as_array()) else {
        return Check::unavailable("The check returned no markers or rule settings.");
    };
    let mut gaps = Vec::new();
    let mut warnings = Vec::new();
    let mut errors = Vec::new();
    if index == 2 {
        match list["coverage"]["parity"].as_str() {
            Some("compared" | "compared_to_file") => (),
            Some("no_schematic") => gaps.push("There is no schematic to compare.".into()),
            _ => gaps.push(report.not_checked.unwrap_or("The schematic and board were not compared.").into()),
        }
    } else if let Some(note) = &report.library_checks {
        if note.starts_with("skipped") {
            gaps.push(format!("Library checks {note}"));
        }
    }
    gaps.extend(report.incomplete.iter().cloned());
    gaps.extend(report.note.map(str::to_owned));
    if list["coverage"]["zones"] == "may_be_stale" {
        gaps.push("The saved zone fills may be stale.".into());
    }
    for test in ignored {
        let Some(code) = test["code"].as_str() else {
            return Check::unavailable("A disabled rule has no identifier.");
        };
        if kind == Checked::Erc || (code != "unconnected_items" && parity_rule(code) == (index == 2)) {
            gaps.push(format!("Disabled rule: {code}"));
        }
    }
    for marker in markers {
        let Some(text) = marker["text"].as_str() else {
            return Check::unavailable("A finding has no description.");
        };
        let mut detail = text.to_owned();
        for item in marker["items"].as_array().into_iter().flatten() {
            if let Some(name) = item["text"].as_str() {
                detail.push_str(&format!(" ({name})"));
            }
        }
        match marker["severity"].as_str() {
            Some("warning") => warnings.push(detail),
            Some("error") => errors.push(detail),
            _ => gaps.push(format!("Unknown severity for {detail}")),
        }
    }
    Check::finish(errors, warnings, gaps)
}

fn opens(engine: &Engine, rules: Option<&Value>) -> Result<Check, String> {
    let reply = engine.query("board.ratsnest", &json!({})).map_err(|e| e.to_string())?;
    let edges = reply["edges"].as_array().ok_or("The ratsnest returned no edge list.")?;
    let mut errors = Vec::new();
    for edge in edges {
        let end = |side: &str| edge[side]["pad"].as_str().unwrap_or_else(|| edge[side]["id"].as_str().unwrap_or("?"));
        errors.push(format!("{}: {} to {}", edge["net"].as_str().unwrap_or("?"), end("source"), end("target")));
    }
    let mut gaps = copper_gaps(engine);
    if let Some(reason) = disabled(rules, "unconnected_items") {
        gaps.push(reason);
    }
    Ok(Check::finish(errors, Vec::new(), gaps))
}

fn copper_gaps(engine: &Engine) -> Vec<String> {
    let mut gaps = Vec::new();
    if let Some(report) = engine.ax().last_check(Checked::Drc) {
        gaps.extend(report.incomplete.iter().cloned());
    }
    if engine.stale_pours().next().is_some() {
        gaps.push("The saved zone fills may be stale.".into());
    }
    gaps
}

fn power(engine: &Engine, model: Option<&mut dc::LoadBank>) -> Result<Check, String> {
    let design = engine.design();
    let (path, board) = design.board.as_ref().ok_or("X-ray needs a board.")?;
    design.loaded_schematic().map_err(|e| e.to_string())?;
    let schematic = Schematic::read(&path.with_extension("kicad_sch")).map_err(|e| e.to_string())?;
    let guessed;
    let setup = match model.as_ref() {
        Some(model) => &model.setup,
        None => {
            guessed = xray::guess_setup_with(board, &schematic, &[])?;
            &guessed
        }
    };
    let result = xray::analyze(board, setup, Some(&ThermalOptions::default())).map_err(|e| e.to_string())?;
    let mut gaps = copper_gaps(engine);
    gaps.extend(setup.supplies.iter().filter_map(|s| s.guessed.clone()));
    if let Some(model) = model {
        model.thermal(&result)?;
    }
    gaps.extend(result.incomplete);
    gaps.extend(result.nothing);
    gaps.extend(result.missing);
    if !result.measured || result.paths.is_empty() || !result.total_amps.is_finite() || result.total_amps <= 0.0 {
        gaps.push("X-ray needs known loads and a solved current path.".into());
    }
    let mut errors = Vec::new();
    for path in result.paths {
        match path.copper_limit_amps {
            Some(limit) if limit.is_finite() && path.amps.is_finite() => {
                if path.amps.abs() > limit {
                    errors.push(format!("{} on {} draws {} A above the {} A copper limit.", path.part, path.net, path.amps.abs(), limit));
                }
            }
            _ => gaps.push(format!("No current limit for {} on {}.", path.part, path.net)),
        }
    }
    if result.thermal.is_none() {
        gaps.push("X-ray returned no thermal solution.".into());
    }
    let mut warnings = result.notes;
    warnings.extend(result.heat_left_out.into_iter().map(|part| format!("Heat from {part} is not included.")));
    warnings.extend(result.heat_overstated.into_iter().map(|part| format!("X-ray may overestimate the heat from {part}.")));
    if !gaps.is_empty() {
        warnings.append(&mut errors);
    }
    Ok(Check::finish(errors, warnings, gaps))
}

fn disabled(list: Option<&Value>, code: &str) -> Option<String> {
    match list.and_then(|v| v["ignored"]["tests"].as_array()) {
        None => Some(format!("Cannot determine whether {code} is enabled.")),
        Some(tests) if tests.iter().any(|test| test["code"] == code) => Some(format!("Disabled rule: {code}")),
        _ => None,
    }
}

fn simulate(engine: &mut Engine, rules: Option<&Value>, model: Option<&mut dc::LoadBank>) -> Result<Check, String> {
    let loaded = erc_input(engine).map_err(|e| e.to_string())?;
    refuse_unread_netlist(&loaded).map_err(|e| e.to_string())?;
    let (command, parts) = with_loaded(&loaded, |netlist| {
        let command = sch_text_sim_command(&mut SpiceExporter::new(netlist, false));
        let mut parts = BTreeSet::new();
        for sheet in netlist.hierarchy() {
            for symbol in netlist.sheet_symbols(sheet) {
                let reference = netlist.reference(symbol, sheet);
                if !reference.starts_with('#') {
                    parts.insert(reference.to_ascii_lowercase());
                }
            }
        }
        Ok((command, parts))
    })
    .map_err(|e| e.to_string())?;
    if model.is_none() && command.trim().is_empty() {
        return Err("The schematic specifies no simulation analysis.".into());
    }
    if parts.is_empty() {
        return Err("The schematic has no components to simulate.".into());
    }
    if let Some(reason) = disabled(rules, "simulation_model_issue") {
        return Err(reason);
    }
    if let Some(report) = engine.ax().last_check(Checked::Erc) {
        if let Some(group) = report.rules.iter().find(|g| g.rule == "simulation_model_issue") {
            return Err(group.violations.iter().map(|v| v.detail.as_str()).collect::<Vec<_>>().join("\n"));
        }
    }
    if let Some(model) = model {
        return model.simulate(engine);
    }
    let reply = crate::sim_worker::query(engine, "sim.run", &json!({"timeout": 30}), &|| false).map_err(|e| e.to_string())?;
    let netlist = reply["netlist"].as_str().ok_or("The simulator returned no netlist.")?;
    let elements: BTreeSet<_> = netlist
        .lines()
        .skip(1)
        .filter_map(|line| line.split_whitespace().next())
        .filter(|name| name.starts_with(|c: char| c.is_ascii_alphabetic()))
        .map(str::to_ascii_lowercase)
        .collect();
    let missing: Vec<_> = parts
        .into_iter()
        .filter(|part| !elements.contains(part) && !elements.iter().any(|name| name.get(1..) == Some(part.as_str())))
        .collect();
    if !missing.is_empty() {
        return Err(format!("No simulated element for {}.", missing.join(", ")));
    }
    let log = reply["log"].as_str().ok_or("The simulator returned no log.")?;
    let mut warnings = Vec::new();
    for line in log.lines() {
        let lower = line.to_ascii_lowercase();
        if ["error", "fatal", "aborted", "can't find", "not found", "no model", "unknown model"].iter().any(|term| lower.contains(term)) {
            return Err(line.to_owned());
        }
        if lower.contains("warning") {
            warnings.push(line.to_owned());
        }
    }
    if reply["command"].as_str().map(str::trim) != Some(command.trim())
        || !reply["points"].as_u64().is_some_and(|n| n > 0)
        || !reply["vectors"].as_array().is_some_and(|v| !v.is_empty())
        || !reply["plot"].as_str().is_some_and(|p| !p.is_empty() && p != "const")
        || !reply["problems"].as_array().is_some_and(Vec::is_empty)
    {
        return Err(format!("No complete simulation result for {command}."));
    }
    Ok(Check::finish(Vec::new(), warnings, Vec::new()))
}
