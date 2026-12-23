// Port of KiCad 10.0.8 eeschema/dialogs/dialog_sch_find.cpp as the Find and Replace bar of the schematic editor (`shell/find_bar.rs`),
// with SCH_FIND_REPLACE_TOOL::FindNext (eeschema/tools/sch_find_replace_tool.cpp) over the matches of the query
// `schematic.find`.

use std::collections::{HashMap, HashSet};

use kelvin_engine::core::Call;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::settings::eeschema_settings::{EeschemaSettings, new_eeschema_settings};
use serde_json::{Value, json};

use crate::dialogs::save_app_settings;
use crate::shell::State;
use crate::shell::model::Place;
use crate::shell::keymap::Action;
use crate::shell::palette::form;
use crate::shell::feedback::Kind;

const PLAIN: i32 = 0;
const WHOLE_WORD: i32 = 1;
const WILDCARD: i32 = 2;
const REGEX: i32 = 3;

#[derive(Default)]
pub struct Tool {
    after: Option<Value>,
    last: String,
    pub selected_only: bool,
    pub net_names: bool,
    after_marker: Option<(u32, String)>,
    pub pcb: Box<PcbFind>,
}

#[derive(Default)]
pub struct PcbFind {
    pub hit: Option<(String, String)>,
    pub text: String,
    pub history: Vec<String>,
}

pub const PCB_HISTORY: usize = 10;

pub fn replace_and_find_next(s: &mut State) {
    if s.ui.eeschema.base.params.find_replace_find_string.is_empty() {
        s.run(Action::Find);
        return;
    }
    let Some(hit) = s.find.after.clone() else { return };
    let mut args = query(&s.ui.eeschema, false);
    if let Some(fields) = args.as_object_mut() {
        fields.remove("search_all_pins");
        fields.remove("search_net_names");
    }
    args["replace"] = json!(s.ui.eeschema.base.params.find_replace_replace_string);
    args["replace_references"] = json!(s.ui.eeschema.find_replace_replace_references);
    for key in ["document", "sheet", "item"] {
        args[key] = hit[key].clone();
    }
    if hit["kind"] == "field" {
        args["field"] = hit["name"].clone();
    }
    let before = matches_now(s);
    let call = Call { command: "schematic.replace".into(), args };
    if let Err(error) = s.engine_apply(call) {
        s.say(Kind::Refusal { near: None }, "Replace", error);
        return;
    }
    let after = matches_now(s);
    let at = before.iter().position(|m| *m == hit).unwrap_or(0);
    s.find.after = before[..at].iter().rev().find(|m| after.contains(m)).cloned();
    next(s, false);
}

fn matches_now(s: &State) -> Vec<Value> {
    let Some(engine) = s.engine.as_ref() else { return Vec::new() };
    match engine.query("schematic.find", &query(&s.ui.eeschema, s.find.net_names)) {
        Ok(mut answer) => answer["matches"].as_array_mut().map(|list| list.drain(..).map(found).collect()).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

pub struct Bar {
    pub find: String,
    pub match_case: bool,
    pub whole_word: bool,
    pub wildcards: bool,
    pub regex: bool,
    pub hidden: bool,
    pub pins: bool,
    pub sheet_only: bool,
    pub selected_only: bool,
    pub net_names: bool,
    pub references: bool,
}

pub fn bar_settings(s: &State) -> Bar {
    let (cfg, params) = (&s.ui.eeschema, &s.ui.eeschema.base.params);
    Bar {
        find: params.find_replace_find_string.clone(),
        match_case: params.find_replace_match_case,
        whole_word: params.find_replace_match_mode == WHOLE_WORD,
        wildcards: params.find_replace_match_mode == WILDCARD,
        regex: params.find_replace_match_mode == REGEX,
        hidden: cfg.find_replace_search_all_fields,
        pins: cfg.find_replace_search_all_pins,
        sheet_only: cfg.find_replace_search_current_sheet_only,
        selected_only: s.find.selected_only,
        net_names: s.find.net_names,
        references: cfg.find_replace_replace_references,
    }
}

const HISTORY_LENGTH: usize = 10;

fn remember(history: &mut Vec<String>, text: &str) {
    if text.is_empty() {
        return;
    }
    history.retain(|entry| entry != text);
    history.insert(0, text.to_owned());
    history.truncate(HISTORY_LENGTH);
}

pub fn bar_store(s: &mut State, bar: &Bar) {
    let cfg = &mut s.ui.eeschema;
    remember(&mut cfg.base.params.find_replace_find_history, &bar.find);
    cfg.base.params.find_replace_find_string = bar.find.clone();
    cfg.base.params.find_replace_match_case = bar.match_case;
    cfg.base.params.find_replace_match_mode = if bar.whole_word {
        WHOLE_WORD
    } else if bar.wildcards {
        WILDCARD
    } else if bar.regex {
        REGEX
    } else {
        PLAIN
    };
    cfg.find_replace_search_all_fields = bar.hidden;
    cfg.find_replace_search_all_pins = bar.pins;
    cfg.find_replace_search_current_sheet_only = bar.sheet_only;
    s.find.selected_only = bar.selected_only;
    s.find.net_names = bar.net_names;
    cfg.find_replace_replace_references = bar.references;
}

pub fn bar_search(s: &mut State, bar: &Bar, reversed: bool) -> Option<(usize, usize)> {
    bar_store(s, bar);
    next(s, reversed);
    position(s)
}

pub fn position(s: &State) -> Option<(usize, usize)> {
    let hit = s.find.after.clone()?;
    let all = matches_now(s);
    Some((all.iter().position(|m| *m == hit)? + 1, all.len()))
}

pub fn bar_replace(s: &mut State, replace: &str, all: bool) -> Option<usize> {
    remember(&mut s.ui.eeschema.base.params.find_replace_replace_history, replace);
    s.ui.eeschema.base.params.find_replace_replace_string = replace.to_owned();
    if !all {
        if s.find.after.is_none() {
            next(s, false);
        } else {
            replace_and_find_next(s);
        }
        return None;
    }
    let mut args = query(&s.ui.eeschema, false);
    if let Some(fields) = args.as_object_mut() {
        fields.remove("search_all_pins");
        fields.remove("search_net_names");
    }
    args["replace"] = json!(replace);
    args["replace_references"] = json!(s.ui.eeschema.find_replace_replace_references);
    if s.ui.eeschema.find_replace_search_current_sheet_only {
        args["document"] = json!(form::sheet_of(s).0);
    }
    let changed = match s.engine_apply(Call { command: "schematic.replace_all".into(), args }) {
        Ok(applied) => applied.map_or(0, |(_, count)| count),
        Err(error) => {
            s.say(Kind::Refusal { near: None }, "Replace", error);
            return None;
        }
    };
    s.find.after = None;
    Some(changed)
}

pub fn replace_all(s: &mut State) {
    let params = &s.ui.eeschema.base.params;
    if params.find_replace_find_string.is_empty() {
        s.run(Action::Find);
        return;
    }
    let replacement = params.find_replace_replace_string.clone();
    if let Some(count) = bar_replace(s, &replacement, true) {
        s.say(Kind::HiddenEdit { undo: false }, "Replace All", format!("{count} replaced"));
    }
}

pub fn bar_closed(s: &State) {
    save_app_settings(new_eeschema_settings, &s.ui.eeschema);
}

fn query(cfg: &EeschemaSettings, net_names: bool) -> Value {
    let params = &cfg.base.params;
    let mode = match params.find_replace_match_mode {
        WHOLE_WORD => "whole_word",
        WILDCARD => "wildcard",
        REGEX => "regex",
        _ => "plain",
    };
    json!({
        "find": params.find_replace_find_string,
        "mode": mode,
        "match_case": params.find_replace_match_case,
        "search_all_fields": cfg.find_replace_search_all_fields,
        "search_all_pins": cfg.find_replace_search_all_pins,
        "search_net_names": net_names,
    })
}

fn found(mut value: Value) -> Value {
    if let Some(fields) = value.as_object_mut() {
        fields.remove("text");
    }
    value
}

fn sheet_of(found: &Value) -> &str {
    found["sheet"].as_str().unwrap_or_default()
}

pub fn next(s: &mut State, reversed: bool) {
    let find = s.ui.eeschema.base.params.find_replace_find_string.clone();
    if find.is_empty() {
        s.run(Action::Find);
        return;
    }
    let Some(current) = s.sheets.as_ref().map(|sheets| sheets.entries[sheets.current].path.clone()) else { return };
    let Some(engine) = s.engine.as_ref() else { return };
    if s.find.after.as_ref().is_some_and(|after| sheet_of(after) != current) || find != s.find.last {
        s.find.after = None;
        s.find.last = find;
    }
    let mut matches: Vec<Value> = match engine.query("schematic.find", &query(&s.ui.eeschema, s.find.net_names)) {
        Ok(mut answer) => answer["matches"].as_array_mut().map(|list| list.drain(..).map(found).collect()).unwrap_or_default(),
        Err(error) => {
            s.say(Kind::Refusal { near: None }, "Find", s.refusal_words(&error));
            return;
        }
    };
    if s.find.selected_only {
        let selected: HashSet<String> = s.selected.iter().map(|id| id.to_string()).collect();
        matches.retain(|m| m["item"].as_str().is_some_and(|item| selected.contains(item)));
    }
    if reversed {
        matches.reverse();
    }
    let Some(sheets) = s.sheets.as_ref() else { return };
    let rank: HashMap<&str, usize> = sheets.page_order().into_iter().enumerate().map(|(rank, k)| (sheets.entries[k].path.as_str(), rank)).collect();
    let here = rank.get(current.as_str()).copied().unwrap_or(0);
    let later = |m: &Value| rank.get(sheet_of(m)).is_some_and(|&r| if reversed { r < here } else { r > here });
    let all_sheets = !s.ui.eeschema.find_replace_search_current_sheet_only && !s.find.selected_only;
    let mut after = s.find.after.clone();
    let mut wrapped = false;
    let mut hit = None;
    for attempt in 0..2 {
        if attempt == 1 {
            if after.is_none() {
                break;
            }
            after = None;
            wrapped = true;
        }
        let fresh = after.is_none();
        if attempt == 0 || !all_sheets {
            let past = after.as_ref().map_or(0, |a| matches.iter().position(|m| m == a).map_or(matches.len(), |i| i + 1));
            hit = matches[past..].iter().find(|m| sheet_of(m) == current).cloned();
        }
        if hit.is_none() && all_sheets {
            hit = matches.iter().find(|m| fresh || later(m)).cloned();
        }
        if hit.is_some() {
            break;
        }
    }
    let Some(hit) = hit else {
        s.find.after = None;
        s.say(Kind::Info, "Find", "No matches found.");
        return;
    };
    let sheet = sheets.entries.iter().position(|e| e.path == sheet_of(&hit));
    if let Some(index) = sheet {
        s.go_to_sheet(index);
    }
    if let Some(id) = hit["item"].as_str().and_then(Kiid::parse) {
        s.set_selection(HashSet::from([id]));
        s.focus_on_selection();
    }
    s.find.after = Some(hit);
    if wrapped {
        s.say(Kind::Info, "Find", if all_sheets { "Reached end of schematic." } else { "Reached end of sheet." });
    }
}

pub fn next_marker(s: &mut State) {
    let Some(sheets) = s.sheets.as_ref() else { return };
    let selected_only = s.find.selected_only;
    let current = sheets.entries[sheets.current].path.as_str();
    let all_sheets = !s.ui.eeschema.find_replace_search_current_sheet_only && !s.find.selected_only;
    let rank: HashMap<&str, usize> = sheets.page_order().into_iter().enumerate().map(|(rank, k)| (sheets.entries[k].path.as_str(), rank)).collect();
    let mut markers: Vec<(usize, i32, i32, u32)> = s
        .doc
        .violations
        .iter()
        .filter_map(|v| match &v.place {
            Place::Sheet(path) if (all_sheets || path == current) && (!selected_only || s.ui.selected_violation == Some(v.id)) => rank.get(path.as_str()).map(|&r| (r, v.at.x, v.at.y, v.id)),
            _ => None,
        })
        .collect();
    markers.sort_unstable();
    let after_id = s.find.after_marker.as_ref().filter(|(_, sheet)| sheet == current).map(|(id, _)| *id);
    let after = after_id.and_then(|id| markers.iter().position(|m| m.3 == id));
    let (index, wrapped) = match after {
        Some(i) if i + 1 < markers.len() => (i + 1, false),
        Some(_) => (0, true),
        None => (markers.iter().position(|m| rank.get(current).is_some_and(|&here| m.0 == here)).unwrap_or(0), false),
    };
    let Some(&(.., id)) = markers.get(index) else {
        s.say(Kind::Info, "Find", "No matches found.");
        return;
    };
    let sheet = s.doc.violations.iter().find(|v| v.id == id).and_then(|v| if let Place::Sheet(path) = &v.place { Some(path.clone()) } else { None }).unwrap_or_default();
    s.find.after_marker = Some((id, sheet));
    s.travel_to_violation(id);
    if wrapped {
        s.say(Kind::Info, "Find", if all_sheets { "Reached end of schematic." } else { "Reached end of sheet." });
    }
}

#[cfg(test)]
impl State {
}
