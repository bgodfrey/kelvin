// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/backplane/plan_panel.cpp: the list of the plan's items
// with their progress, what the audit found, and the buttons that approve a layer and route the plan.

use kelvin_api::kiapi::backplane::plan as bp;
use kelvin_api::kiapi::common::types::{DocumentSpecifier, DocumentType, document_specifier::Identifier};
use kelvin_api::server::{ApiServer, request_bytes, response_message};
use kelvin_engine::pcb::plan::PERSON;
use rune::{Cursor, El, Tx, col, row, text};

use super::look::{Look, look};
use super::paint::VERIFIED;
use super::{APPROVE_LAYER, REJECT_LAYER, REPLAN, plan, run, select};
use crate::shell::chrome::{Cut, Weight, button_if, scrolled};
use crate::shell::layers_panel::check_row;
use crate::shell::{BoardChange, State};
use crate::theme::{srgb, text as ty};

const NETS_IN_A_STEP: i32 = 2;
const BETWEEN: f64 = 0.03;
const ROW: f32 = 24.0;
const WIDTHS: [f32; 4] = [64.0, 72.0, 64.0, 64.0];

#[derive(Default)]
pub struct Panel {
    hide_done: bool,
    routing: Option<Box<(ApiServer, f64)>>,
}

struct Line {
    id: String,
    cells: [String; 5],
    problems: bool,
    verified: bool,
}

fn lines(look: &Look, hide_done: bool) -> Vec<Line> {
    let line = |id: &str, name: String, layer: &str| {
        let item = look.progress.items.get(id)?;
        let problems = item.problem_count();
        let counted = |shown: bool, words: String| if shown { words } else { String::new() };
        let cells = [name, layer.to_owned(), item.state.to_owned(), counted(item.total > 0, format!("{}/{}", item.routed, item.total)), counted(problems > 0, problems.to_string())];
        Some(Line { id: id.to_owned(), cells, problems: problems > 0, verified: item.state == "verified" })
    };
    let mut corridors: Vec<_> = look.plan.corridors.iter().collect();
    corridors.sort_by_key(|corridor| corridor.order);
    let corridors = corridors.into_iter().filter_map(|corridor| {
        let group = look.plan.group(&corridor.group);
        let name = format!("{}  {} ({})", corridor.order, group.map_or(&corridor.id, |group| &group.name), group.map_or(0, |group| group.nets.len()));
        line(&corridor.id, name, &corridor.layer)
    });
    let planes = look.plan.planes.iter().filter_map(|plane| line(&plane.id, format!("{} plane", plane.net), &plane.layer));
    corridors.chain(planes).filter(|line| !(hide_done && line.verified)).collect()
}

fn cells(cells: &[String; 5], color: rune::Color) -> Vec<El> {
    let cell = |index: usize| Cut::Tail.text(cells[index].clone()).font(ty::LABEL).color(color).min_w(0.0);
    std::iter::once(row().grow(1.0).min_w(0.0).child(cell(0))).chain((1..5).map(|index| row().w(WIDTHS[index - 1]).min_w(0.0).child(cell(index)))).collect()
}

pub fn body(s: &State) -> Option<El> {
    let look = look(s).filter(|look| !look.plan.is_empty())?;
    let c = &s.theme.c;
    let panel = &s.tools.plan;
    let titles = ["Group", "Layer", "State", "Progress", "Problems"].map(str::to_owned);
    let mut list = col().w_full().child(row().h(ROW).px(12.0).gap(8.0).items_center().children(cells(&titles, c.ink_muted)));
    for line in lines(&look, panel.hide_done) {
        let color = if line.problems { c.error } else if line.verified { srgb(VERIFIED) } else { c.ink };
        let id = line.id.clone();
        let item = row().key(format!("plan-row-{id}")).h(ROW).px(12.0).gap(8.0).items_center().cursor(Cursor::Pointer).hover(c.hover).press(c.pressed).focusable(true).role("button");
        list = list.child(item.children(cells(&line.cells, color)).on_press(move |s: &mut State| {
            select(s, std::slice::from_ref(&id), true);
        }));
    }
    let warnings = look.audit.warnings.iter().map(|warning| (format!("\u{26a0} {}", warning.text), c.error));
    let buses = look.audit.buses.iter().map(|bus| {
        let name = look.plan.group(&bus.group).map_or(&bus.group, |group| &group.name);
        (format!("{name}: {:.1}\u{2013}{:.1} mm, skew {:.2} mm", bus.min_length / 1e6, bus.max_length / 1e6, (bus.max_length - bus.min_length) / 1e6), c.ink_muted)
    });
    let found = warnings.chain(buses).map(|(words, color)| row().px(12.0).py(2.0).child(text(words).font(ty::LABEL).color(color).wrap()));
    let k = &s.theme.kit;
    let act = |id: &'static str| move |s: &mut State| run(s, id);
    let buttons = row()
        .px(12.0)
        .py(4.0)
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .child(button_if(k, "plan-approve", "Approve layer", Weight::Secondary, true).on_press(act(APPROVE_LAYER)))
        .child(button_if(k, "plan-reject", "Reject layer", Weight::Secondary, true).on_press(act(REJECT_LAYER)))
        .child(button_if(k, "plan-route", "Route approved", Weight::Primary, panel.routing.is_none()).on_press(route))
        .child(button_if(k, "plan-stop", "Stop / back to planning", Weight::Secondary, true).on_press(stop))
        .child(check_row(s, "plan-hide-done", "Hide done", panel.hide_done, Vec::new(), |s: &mut State| s.tools.plan.hide_done ^= true));
    Some(col().h_full().min_h(0.0).w_full().child(buttons).child(scrolled(col().key("plan-list").w_full().grow(1.0).min_h(0.0)).child(list).children(found)))
}

fn route(s: &mut State) {
    if let Some(engine) = s.engine.as_ref() {
        s.tools.plan.routing = Some(Box::new((ApiServer::for_session(engine, ""), s.ui.now)));
    }
}

fn stop(s: &mut State) {
    s.tools.plan.routing = None;
    run(s, REPLAN);
}

pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let Some(mut routing) = s.tools.plan.routing.take() else { return false };
    if now < routing.1 {
        tx.wake_at(routing.1);
        s.tools.plan.routing = Some(routing);
        return false;
    }
    if plan(s).is_none() || s.board_lock().is_some() {
        return false;
    }
    let Some(engine) = s.engine.as_mut() else { return false };
    let file = engine.design().board.as_ref().and_then(|(path, _)| path.file_name()).unwrap_or_default().to_string_lossy().into_owned();
    let board = DocumentSpecifier { r#type: DocumentType::DoctypePcb as i32, identifier: Some(Identifier::BoardFilename(file)), ..DocumentSpecifier::default() };
    let step = bp::RoutePlan { board: Some(board), max_nets: NETS_IN_A_STEP, ..bp::RoutePlan::default() };
    let reply = routing.0.handle_with(engine, 0, &request_bytes("", PERSON, &step));
    if response_message::<bp::RoutePlanResponse>(&reply).is_some_and(|reply| !reply.done) {
        routing.1 = now + BETWEEN;
        tx.wake_at(routing.1);
        s.tools.plan.routing = Some(routing);
    }
    s.refresh(BoardChange::Whole);
    true
}
