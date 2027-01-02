// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/backplane/plan_tool.cpp (MoveToLayer, SplitGroup,
// AddNote, DrawCorridor, DrawPlane): the questions the plan view asks before an edit.

use kelvin_engine::geom::V2;
use kelvin_engine::library::pattern::PatternMatch;
use kelvin_engine::pcb::plan::{DrawnGroup, Ids, layer_chip, poured_planes};

use super::mouse::board_at;
use super::{edit, go_to_layer, look, plan, view, view_mut};
use crate::shell::confirm::{ask_list, ask_text, mark_many};
use crate::shell::feedback::Kind;
use crate::shell::State;

fn select_only(s: &mut State, id: Option<String>) {
    if let (Some(view), Some(id)) = (view_mut(s), id) {
        view.selected = [id].into();
    }
}

fn nets(s: &State) -> Vec<String> {
    let board = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref());
    board.map(|(_, board)| board.nets.iter().filter(|net| !net.is_empty()).cloned().collect()).unwrap_or_default()
}

fn rows(names: impl IntoIterator<Item = String>) -> Vec<Vec<String>> {
    names.into_iter().map(|name| vec![name]).collect()
}

pub fn layer(s: &mut State) {
    let Some((_, board)) = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()) else { return };
    let copper = board.enabled_layers.cu_stack();
    let chips = rows(copper.iter().map(|layer| layer_chip(board, *layer)));
    ask_list(s, "Move the selected plan items to a layer", &["Layer"], chips, "", false, move |s, choice| {
        let (Some(layer), Some(view)) = (choice.and_then(|index| copper.get(index)), view(s)) else { return };
        let (name, ids) = (layer.standard_name(), view.selected.clone());
        edit(s, "Move Plan Items to Layer", "layer", ids.iter().cloned().collect(), |plan| plan.move_to_layer(&ids, &name));
        go_to_layer(s, &name);
    });
}

pub fn split(s: &mut State) {
    let (Some(plan), Some(id)) = (plan(s), view(s).filter(|view| view.selected.len() == 1).and_then(|view| view.selected.first().cloned())) else { return };
    let group = plan.corridor(&id).and_then(|corridor| plan.group(&corridor.group));
    let Some(nets) = group.map(|group| group.nets.clone()).filter(|nets| nets.len() >= 2) else { return };
    let names = rows(nets.iter().cloned());
    mark_many(s, "Split Group", "Nets to move into a new group:", &["Net"], names, false, move |s, marked| {
        let Some(marked) = marked.filter(|marked| !marked.is_empty() && marked.len() < nets.len()) else { return };
        let moving: Ids = marked.iter().map(|index| nets[*index].clone()).collect();
        let mut new = None;
        edit(s, "Split Plan Group", "split", vec![id.clone()], |plan| new = plan.split_group(&id, &moving));
        select_only(s, new);
    });
}

pub fn note(s: &mut State) {
    let point = s.ui.pointer_held.unwrap_or_default();
    let at = board_at(s, point);
    ask_text(s, "Note for the agent (e.g. \"keep away from U2\"):", "Add Plan Note", "", true, move |s, answer| {
        let Some(words) = answer.map(|words| words.trim_end().to_owned()).filter(|words| !words.is_empty()) else { return };
        let target = view(s).filter(|view| view.selected.len() == 1).and_then(|view| view.selected.first().cloned()).unwrap_or_default();
        let layer = look::layer_name(s);
        edit(s, "Add Plan Note", "note", vec![target.clone()], |plan| plan.add_note(at, &layer, &target, &words));
    });
}

fn add_corridor(s: &mut State, path: Vec<V2>, group: DrawnGroup) {
    let layer = look::layer_name(s);
    let mut new = None;
    edit(s, "Draw Corridor", "add", Vec::new(), |plan| new = plan.draw_corridor(path, &layer, group));
    select_only(s, new);
}

pub fn corridor_group(s: &mut State, path: Vec<V2>) {
    let Some(plan) = plan(s) else { return };
    let named = plan.groups.iter().map(|group| format!("{} ({} nets)", group.name, group.nets.len()));
    let choices = rows(std::iter::once("New group from a net pattern...".to_owned()).chain(named));
    let ids: Vec<String> = plan.groups.iter().map(|group| group.id.clone()).collect();
    ask_list(s, "Route which group along this corridor?", &["Group"], choices, "", false, move |s, choice| match choice {
        Some(0) => new_group(s, path),
        Some(index) => add_corridor(s, path, DrawnGroup::Known(ids[index - 1].clone())),
        None => {}
    });
}

fn new_group(s: &mut State, path: Vec<V2>) {
    ask_text(s, "Nets (wildcards, e.g. DDR_DQ*):", "New Group", "", false, move |s, answer| {
        let Some(name) = answer.filter(|pattern| !pattern.is_empty()) else { return };
        let patterns = [PatternMatch::wildcard_anchored(&name), PatternMatch::wildcard_anchored(&format!("*/{name}"))];
        let nets: Vec<String> = nets(s).into_iter().filter(|net| patterns.iter().any(|pattern| pattern.find(net).is_some())).collect();
        if nets.is_empty() {
            return s.say(Kind::Refusal { near: None }, "New Group", "No net matches that pattern.");
        }
        add_corridor(s, path, DrawnGroup::New { name, nets });
    });
}

pub fn plane_net(s: &mut State, outline: Vec<V2>) {
    let mut names = nets(s);
    names.sort();
    let choices = rows(names.iter().cloned());
    ask_list(s, "Plane net", &["Net"], choices, "", false, move |s, choice| {
        let Some(net) = choice.map(|index| names[index].clone()) else { return };
        let layer = look::layer_name(s);
        let poured = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).map(|(_, board)| poured_planes(board)).unwrap_or_default();
        let mut new = None;
        edit(s, "Draw Plane Region", "add", Vec::new(), |plan| new = Some(plan.draw_plane(outline, &layer, &net, &poured)));
        select_only(s, new);
    });
}
