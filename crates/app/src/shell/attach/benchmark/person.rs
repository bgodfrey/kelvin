use std::collections::{HashSet, VecDeque};

use kelvin_engine::core::{Author, Call, Transaction};
use serde_json::Value;

use crate::shell::{State, View};

pub(super) struct Person {
    steps: VecDeque<(u64, Value)>,
    decisions: VecDeque<bool>,
    saves_at_end: bool,
}

impl Person {
    pub(super) fn new(job: &Value) -> Result<Person, String> {
        let mut steps: Vec<(u64, Value)> = job["person"].as_array().into_iter().flatten().map(|step| (step["after"].as_u64().unwrap_or(0), step.clone())).collect();
        steps.sort_by_key(|step| step.0);
        if let Some(unknown) = steps.iter().filter_map(|step| step.1.as_object()).flat_map(|step| step.keys()).find(|key| !["after", "view", "sheet", "select", "calls", "undo", "save"].contains(&key.as_str())) {
            return Err(format!("the person cannot do a step of kind {unknown}"));
        }
        let decisions = job["decisions"].as_array().into_iter().flatten().map(|one| one.as_bool().ok_or("decisions are true or false")).collect::<Result<_, _>>()?;
        Ok(Person { steps: steps.into(), decisions, saves_at_end: job["save_at_end"] == true })
    }

    pub(super) fn accepts(&mut self, usual: bool) -> bool {
        self.decisions.pop_front().unwrap_or(usual)
    }

    pub(super) fn act(&mut self, state: &mut State, calls: u64) -> Result<(), String> {
        while self.steps.front().is_some_and(|step| step.0 <= calls) {
            if state.engine.as_ref().is_some_and(|engine| engine.drafting()) {
                break;
            }
            let (_, step) = self.steps.pop_front().expect("checked above");
            perform(state, &step).map_err(|error| format!("the person could not do {step}: {error}"))?;
            eprintln!("person step done at call {}", calls.min(9999));
        }
        Ok(())
    }

    pub(super) fn finish(&mut self, state: &mut State) -> Result<(), String> {
        while state.engine.as_ref().is_some_and(|engine| engine.drafting()) {
            state.agent_events();
            state.plugins_poll();
            state.take_plugin_run();
        }
        self.act(state, u64::MAX)?;
        if self.saves_at_end {
            save(state);
        }
        Ok(())
    }
}

fn save(state: &mut State) {
    state.request_save(crate::shell::project_less_save::editor(state));
    state.finish_saving();
}

fn component<'a>(state: &'a State, reference: &str) -> Result<&'a crate::shell::model::ComponentEntry, String> {
    state.doc.components.iter().find(|one| one.reference == reference).ok_or_else(|| format!("no part {reference}"))
}

fn named(state: &State, value: &mut Value) -> Result<(), String> {
    match value {
        Value::String(text) => {
            if let Some(reference) = text.strip_prefix('@') {
                *text = component(state, reference)?.footprint_id.ok_or_else(|| format!("{reference} has no footprint"))?.to_string();
            } else if let Some(reference) = text.strip_prefix('$') {
                *text = component(state, reference)?.symbols.first().ok_or_else(|| format!("{reference} has no symbol"))?.id.to_string();
            }
        }
        Value::Array(items) => items.iter_mut().try_for_each(|item| named(state, item))?,
        Value::Object(fields) => fields.values_mut().try_for_each(|item| named(state, item))?,
        _ => {}
    }
    Ok(())
}

fn perform(state: &mut State, step: &Value) -> Result<(), String> {
    if let Some(view) = step["view"].as_str() {
        state.set_view(match view {
            "board" => View::Board,
            "schematic" => View::Schematic,
            _ => return Err("view is board or schematic".into()),
        });
    }
    if let Some(page) = step["sheet"].as_str() {
        let at = state.sheets.as_ref().and_then(|sheets| sheets.entries.iter().position(|entry| entry.page == page || entry.name == page)).ok_or("no such sheet")?;
        state.go_to_sheet(at);
    }
    if let Some(refs) = step["select"].as_array() {
        let mut ids = HashSet::new();
        for reference in refs.iter().filter_map(Value::as_str) {
            let part = component(state, reference)?;
            match state.ui.view {
                View::Schematic => ids.extend(part.symbols.iter().map(|symbol| symbol.id)),
                _ => ids.extend(part.footprint_id),
            }
        }
        state.set_selection(ids);
    }
    if let Some(calls) = step["calls"].as_array() {
        let mut calls = Value::Array(calls.clone());
        named(state, &mut calls)?;
        let calls: Vec<Call> = serde_json::from_value(calls).map_err(|error| error.to_string())?;
        let engine = state.engine.as_mut().ok_or("no project")?;
        let applied = engine.apply(Transaction { label: "Edit by the person".into(), author: Author::Human, calls }).map_err(|error| error.to_string())?;
        let board = state.board_change(&applied.diff);
        state.refresh(board);
    }
    if step["undo"] == true {
        let engine = state.engine.as_mut().ok_or("no project")?;
        let applied = engine.undo().ok_or("nothing to undo")?;
        let board = state.board_change(&applied.diff);
        state.refresh(board);
    }
    if step["save"] == true {
        save(state);
    }
    Ok(())
}
