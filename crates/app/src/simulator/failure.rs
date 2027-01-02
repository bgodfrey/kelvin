use rune::{El, col, el, row, text};

use super::{Bottom, Simulator, sim};
use crate::shell::State;
use crate::shell::chrome::{self, Weight};
use crate::theme::{Colors, radius, space, text as ty};

pub(super) struct Failure {
    pub title: String,
    pub subject: Option<(&'static str, String)>,
    pub cause: String,
    pub recovery: String,
    pub owner: Option<String>,
    pub needs_ground: bool,
}

fn quoted(line: &str, after: &str) -> Option<String> {
    let rest = &line[line.find(after)? + after.len()..];
    let end = rest.find('\'')?;
    Some(rest[..end].to_owned())
}

fn last_word(line: &str) -> Option<String> {
    line.split_whitespace().last().map(str::to_owned)
}

fn word_after(line: &str, low: &str, after: &str) -> Option<String> {
    line[low.find(after)? + after.len()..].split_whitespace().next().map(|word| word.trim_matches(|c: char| matches!(c, '\'' | '"' | '.' | ',')).to_owned()).filter(|word| !word.is_empty())
}


fn owner(line: &str) -> Option<String> {
    [": Model '", ": Library '"].iter().find_map(|marker| line.find(marker).map(|at| line[..at].to_owned())).filter(|owner| !owner.is_empty())
}

fn locked_program(line: &str) -> Option<String> {
    let (_, rest) = line.split_once(" is locked to ")?;
    rest.split('.').next().map(str::to_owned).filter(|program| !program.is_empty())
}

fn locked_failure(line: &str) -> Option<Failure> {
    let program = locked_program(line)?;
    let recovery = "Use the maker's unencrypted version or another model, then run again.";
    let cause = format!("Its maker encrypted it, so only {program} can run it.");
    if let Some(name) = quoted(line, "Model '") {
        if !line.contains("' is locked to ") {
            return None;
        }
        return Some(Failure {
            title: format!("{name} is locked to {program}"),
            subject: Some(("Model", name)),
            cause,
            recovery: recovery.to_owned(),
            owner: owner(line),
            needs_ground: false,
        });
    }
    let path = quoted(line, "Library '")?;
    if !line.contains("' is locked to ") {
        return None;
    }
    Some(Failure {
        title: format!("Model library locked to {program}"),
        subject: Some(("Library", path)),
        cause,
        recovery: recovery.to_owned(),
        owner: owner(line),
        needs_ground: false,
    })
}

fn not_a_model_failure(line: &str) -> Option<Failure> {
    let path = quoted(line, "Library '")?;
    let marker = ", not a SPICE model. ";
    let at = line.find(marker)?;
    let kind = line[..at].rsplit_once(" is ")?.1;
    let recovery = match kind {
        "a web page" => "Open the maker's page in a browser and download the model again.",
        "a ZIP archive" => "Extract it and choose the .lib file inside.",
        "a PDF document" => "Choose the maker's .lib file.",
        "a TINA file" => "Choose the maker's PSpice model.",
        "an OrCAD file" => "Choose the .lib file beside it.",
        _ => return None,
    };
    if line[at + marker.len()..].trim_end() != recovery {
        return None;
    }
    Some(Failure {
        title: "Not a SPICE model file".to_owned(),
        subject: Some(("Library", path)),
        cause: format!("The library is {kind}."),
        recovery: recovery.to_owned(),
        owner: owner(line),
        needs_ground: false,
    })
}

fn from_line(line: &str) -> Option<Failure> {
    let low = line.to_ascii_lowercase();
    if let Some(reference) = quoted(line, "No simulation model definition found for symbol '") {
        return Some(Failure {
            title: format!("{reference} has no simulation model"),
            owner: Some(reference.clone()),
            subject: Some(("Symbol", reference)),
            cause: "A symbol in the netlist has no model, so ngspice cannot build the circuit.".to_owned(),
            recovery: "Give the symbol a model in its simulation fields, then run again.".to_owned(),
            needs_ground: false,
        });
    }
    if low.contains("no simulation model definition found") {
        return Some(Failure {
            title: "A symbol has no simulation model".to_owned(),
            subject: None,
            cause: "A symbol in the netlist has no model, so ngspice cannot build the circuit.".to_owned(),
            recovery: "Give each simulated symbol a model in its simulation fields, then run again.".to_owned(),
            owner: None,
            needs_ground: false,
        });
    }
    if let Some(path) = quoted(line, "Simulation model library not found at '") {
        return Some(Failure {
            title: "Model library not found".to_owned(),
            subject: Some(("Library", path)),
            cause: "A symbol points at a model library that is not on disk.".to_owned(),
            recovery: "Restore the file or point the symbol's library field at one that exists, then run again.".to_owned(),
            owner: None,
            needs_ground: false,
        });
    }
    if let Some(failure) = locked_failure(line) {
        return Some(failure);
    }
    if let Some(failure) = not_a_model_failure(line) {
        return Some(failure);
    }
    if let Some(base) = quoted(line, "could not find base model '") {
        let library = quoted(line, "in library '").unwrap_or_default();
        return Some(Failure {
            title: format!("Model {base} not found"),
            subject: Some(("Model", base)),
            cause: if library.is_empty() { "The model library does not define this model.".to_owned() } else { format!("The library '{library}' does not define this model.") },
            recovery: "Choose a model that the library defines, or add the library that does, then run again.".to_owned(),
            owner: None,
            needs_ground: false,
        });
    }
    if let Some(at) = low.find(" submodel not found") {
        let name = line[..at].trim().to_owned();
        return Some(Failure {
            title: format!("Submodel {name} not found"),
            subject: Some(("Model", name)),
            cause: "A model refers to a submodel that no library defines.".to_owned(),
            recovery: "Add the library that defines the submodel, then run again.".to_owned(),
            owner: None,
            needs_ground: false,
        });
    }
    if low.contains("unknown subckt") {
        let name = last_word(line)?;
        return Some(Failure {
            title: format!("Subcircuit {name} not found"),
            subject: Some(("Model", name)),
            cause: "ngspice found no .subckt with this name in the netlist or its libraries.".to_owned(),
            recovery: "Add the library that defines it, or change the symbol's model, then run again.".to_owned(),
            owner: None,
            needs_ground: false,
        });
    }
    if let Some(name) = word_after(line, &low, "unable to find definition of model ") {
        return Some(Failure {
            title: format!("Model {name} not found"),
            subject: Some(("Model", name)),
            cause: "ngspice found no .model line with this name in the netlist or its libraries.".to_owned(),
            recovery: "Add the library that defines it, or change the symbol's model, then run again.".to_owned(),
            owner: None,
            needs_ground: false,
        });
    }
    if low.contains("could not find a valid modelname") {
        return Some(Failure {
            title: "A device has no valid model".to_owned(),
            subject: None,
            cause: "ngspice could not match a device in the netlist to a model.".to_owned(),
            recovery: "Open the netlist, find the device named in the log and give it a model, then run again.".to_owned(),
            owner: None,
            needs_ground: false,
        });
    }
    None
}

fn is_element(line: &str) -> bool {
    !line.trim_start().starts_with(['*', '.', '+']) && !line.trim().is_empty()
}

fn element_using(netlist: &[String], model: &str) -> Option<String> {
    netlist.iter().filter(|line| is_element(line)).find_map(|line| {
        let mut words = line.split_whitespace();
        let name = words.next()?;
        words.any(|word| word.eq_ignore_ascii_case(model)).then(|| name.to_owned())
    })
}

fn has_ground(netlist: &[String]) -> bool {
    netlist.iter().filter(|line| is_element(line)).any(|line| line.split_whitespace().skip(1).any(|word| word == "0" || word.eq_ignore_ascii_case("gnd")))
}

fn no_ground() -> Failure {
    Failure {
        title: "The circuit has no ground".to_owned(),
        subject: None,
        cause: "ngspice measures every voltage against node 0, and no part of the netlist is connected to it.".to_owned(),
        recovery: "Connect a ground symbol to the circuit, then run again.".to_owned(),
        owner: None,
        needs_ground: true,
    }
}

pub(super) fn classify(message: Option<&str>, log: &[String], netlist: &[String]) -> Option<Failure> {
    let lines = || message.into_iter().flat_map(str::lines).chain(log.iter().map(String::as_str));
    if let Some(mut failure) = lines().find_map(from_line) {
        if failure.owner.is_none() {
            failure.owner = failure.subject.as_ref().filter(|(label, _)| *label == "Model").and_then(|(_, model)| element_using(netlist, model));
        }
        return Some(failure);
    }
    (!netlist.is_empty() && !has_ground(netlist) && lines().any(|line| line.to_ascii_lowercase().contains("singular matrix"))).then(no_ground)
}

pub(super) fn last_failure(simulator: &Simulator) -> Option<String> {
    if let Some(message) = simulator.error.as_ref() {
        return Some(message.clone());
    }
    let run = simulator.run.as_ref().filter(|run| run.traces.is_empty() && run.points.is_empty())?;
    classify(None, &run.log, &run.netlist).map(|failure| failure.title).or_else(|| run.problems.first().cloned())
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Fix {
    ChooseModel(String),
    ShowSymbol(String),
    AddGround,
}

impl Fix {
    fn button(&self) -> (&'static str, &'static str) {
        match self {
            Fix::ChooseModel(_) => ("sim-failure-model", "Choose model"),
            Fix::ShowSymbol(_) => ("sim-failure-show", "Show symbol"),
            Fix::AddGround => ("sim-failure-ground", "Add ground"),
        }
    }
}

fn fixes(s: &State, failure: &Failure) -> Vec<Fix> {
    if failure.needs_ground {
        return super::failure_fix::ground_target(s).map(|_| Fix::AddGround).into_iter().collect();
    }
    let Some(reference) = failure.owner.as_deref().and_then(|owner| super::failure_fix::reference_of(s, owner)) else { return Vec::new() };
    vec![Fix::ChooseModel(reference.clone()), Fix::ShowSymbol(reference)]
}

impl State {
    pub fn simulator_show_netlist(&mut self) {
        let simulator = sim(self);
        simulator.console = true;
        simulator.bottom = Bottom::Netlist;
    }
}

fn mark(c: &Colors) -> El {
    el().size(8.0, 8.0).radius(radius::FULL).fill(c.error)
}

fn subject_row(c: &Colors, label: &'static str, value: String) -> El {
    row().gap(8.0).items_start().child(text(label).font(ty::LABEL).color(c.ink_muted).w(56.0)).child(text(value).font(ty::MONO).color(c.ink).wrap().min_w(0.0).shrink())
}

pub(super) fn card(s: &State, simulator: &Simulator, failure: Failure, copy: String, w: f32, h: f32) -> El {
    let diagnosis = simulator.diagnosis.as_ref().filter(|(stamp, _)| s.engine.as_ref().is_some_and(|engine| engine.stamp() == *stamp));
    let fixes = if simulator.diagnosis.is_some() { Vec::new() } else { fixes(s, &failure) };
    let c = &s.theme.c;
    let k = &s.theme.kit;
    let can_netlist = simulator.run.as_ref().is_some_and(|run| !run.netlist.is_empty());
    let wrap = (w - 48.0).clamp(0.0, 560.0);
    let mut buttons = row().gap(space::BUTTON_GAP).flex_wrap();
    let mut failure = failure;
    if let Some((stamp, problem)) = diagnosis {
        let words = |key: &str| problem[key].as_str().unwrap_or_default().to_owned();
        failure.title = words("title");
        failure.cause = words("cause");
        failure.recovery = words("recovery");
        let net = problem["nets"][0].as_str();
        let part = problem["parts"][0].as_str();
        failure.subject = net.map(|name| ("Net", name.to_owned())).or_else(|| part.map(|name| ("Part", name.to_owned())));
        for (i, repair) in problem["repairs"].as_array().into_iter().flatten().enumerate() {
            let (stamp, repair) = (stamp.clone(), repair.clone());
            let label = repair["label"].as_str().unwrap_or_default().to_owned();
            let key = format!("sim-repair-{i}");
            buttons = buttons.child(chrome::button(k, &key, &label, Weight::Primary).on_press(move |s: &mut State| s.simulator_repair(&stamp, &repair)));
        }
        if let Some(net) = net {
            let net = net.to_owned();
            buttons = buttons.child(chrome::button(k, "sim-show-wire", "Show wire", Weight::Secondary).on_press(move |s: &mut State| s.show_simulation_wire(&net)));
        }
        if let Some(part) = part {
            let fix = Fix::ChooseModel(part.to_owned());
            buttons = buttons.child(chrome::button(k, "sim-choose-model", "Choose model", Weight::Secondary).on_press(move |s: &mut State| s.simulator_apply_fix(&fix)));
        }
    }
    for (at, fix) in fixes.iter().enumerate() {
        let (key, label) = fix.button();
        let fix = fix.clone();
        buttons = buttons.child(chrome::button(k, key, label, if at == 0 { Weight::Primary } else { Weight::Secondary }).on_press(move |s: &mut State| s.simulator_apply_fix(&fix)));
    }
    buttons = buttons.child(chrome::button(k, "sim-failure-run", "Run again", if fixes.is_empty() { Weight::Primary } else { Weight::Secondary }).on_press(|s: &mut State| s.simulator_run()));
    if can_netlist {
        buttons = buttons.child(chrome::button(k, "sim-failure-netlist", "Show netlist", Weight::Secondary).on_press(|s: &mut State| s.simulator_show_netlist()));
    }
    buttons = buttons.child(chrome::button(k, "sim-failure-copy", "Copy error", Weight::Secondary).on_press_tx(move |_: &mut State, tx| tx.copy(&copy)));
    let body = col()
        .key("sim-failure")
        .w(w)
        .px(24.0)
        .py(20.0)
        .gap(8.0)
        .role("status")
        .label(&failure.title)
        .child(row().gap(8.0).items_center().child(mark(c)).child(text(failure.title).font(ty::BODY_STRONG).color(c.ink).wrap().max_w(wrap).min_w(0.0).shrink()))
        .children(failure.subject.map(|(label, value)| subject_row(c, label, value).max_w(wrap)))
        .child(text(failure.cause).font(ty::LABEL).color(c.ink_muted).wrap().max_w(wrap))
        .child(text(failure.recovery).font(ty::LABEL).color(c.ink).wrap().max_w(wrap))
        .child(buttons.pt(4.0));
    chrome::scrolled(col().w(w).h(h).min_h(0.0)).child(body)
}

pub(super) fn generic(message: &str) -> Failure {
    Failure {
        title: "The simulation did not run".to_owned(),
        subject: None,
        cause: message.to_owned(),
        recovery: "Fix the cause above, then run again. The output panel keeps ngspice's log.".to_owned(),
        owner: None,
        needs_ground: false,
    }
}
