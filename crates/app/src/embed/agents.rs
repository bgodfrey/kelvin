// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/backplane/agents_panel.cpp, agent_edit_flash.cpp
// (Flash, SetZones, ViewDraw), PCB_EDIT_FRAME::RefreshAgentZones, and PostControl of common/backplane_coedit.cpp.

use std::collections::HashSet;
use std::sync::PoisonError;

use kelvin_api::kiapi::backplane::embed::EventType;
use kelvin_engine::core::pcb_item_reads::{item_bounding_box, with_expr_board};
use kelvin_engine::core::{Activity, Change, Engine, now_ms};
use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::kiid::Kiid;
use rune::{Cursor, El, Shape, Tx, canvas, col, el, row, text};
use serde_json::json;

use super::{SESSION, Session, on_side};
use crate::shell::chrome::{Cut, Weight, button, button_if, scrolled};
use crate::shell::confirm::ask_text;
use crate::shell::dock::{BottomTab, Via, open_tab};
use crate::shell::feedback::Kind;
use crate::shell::tools::draw_marks::dashed;
use crate::shell::tools::screen;
use crate::shell::{State, View};
use crate::theme::{srgb, text as ty};
use crate::vcs::when;

const RECENT_MS: u64 = 10 * 60 * 1000;
const FLASH_SECONDS: f64 = 1.5;
const LISTED: usize = 200;
const ROW: f32 = 24.0;
const WHEN_W: f32 = 110.0;
const AGENT_W: f32 = 140.0;
const AGENT: [f32; 3] = [0.61, 0.45, 1.0];
const PAUSED: [f32; 3] = [0.6, 0.6, 0.6];

struct Zone {
    around: Box2I,
    label: String,
    paused: bool,
}

struct Flash {
    boxes: Vec<Box2I>,
    label: String,
    until: f64,
}

#[derive(Default)]
pub struct Agents {
    seen: u64,
    at_work: Vec<(String, Activity)>,
    zones: Vec<Zone>,
    flashes: Vec<Flash>,
    opened: bool,
    chosen: Option<u64>,
}

fn label(actor: &str) -> String {
    actor.replace("#rebased", "").replace("#resolved", "").replace(':', " ")
}

fn is_agent(actor: &str) -> bool {
    actor.starts_with("agent:")
}

fn boxes<'a>(engine: &Engine, ids: impl IntoIterator<Item = &'a String>) -> Vec<Box2I> {
    let ids: Vec<Kiid> = ids.into_iter().filter_map(|id| Kiid::parse(id)).collect();
    if ids.is_empty() {
        return Vec::new();
    }
    with_expr_board(engine, |expr, _| ids.iter().filter_map(|id| Some(item_bounding_box(expr, expr.item_by_uuid(id)?, true))).collect()).unwrap_or_default()
}

fn zone(engine: &Engine, actor: &str, activity: &Activity) -> Option<Zone> {
    let items: Vec<String> = engine.coedit().log().recent_items(actor, RECENT_MS).into_iter().cloned().collect();
    let around = boxes(engine, &items).into_iter().reduce(|mut all, one| {
        all.merge(&one);
        all
    })?;
    let paused = activity.state == "paused";
    let task = if activity.task.is_empty() { String::new() } else { format!(" \u{b7} {}", activity.task) };
    Some(Zone { around, label: format!("{}{task}{}", label(actor), if paused { " (paused)" } else { "" }), paused })
}

pub(super) fn poll(s: &mut State, session: &Session, now: f64, tx: &mut Tx) -> bool {
    let Some(engine) = s.engine.as_ref() else { return false };
    let mut agents = session.agents.lock().unwrap_or_else(PoisonError::into_inner);
    let flashing = agents.flashes.len();
    agents.flashes.retain(|flash| flash.until > now);
    let mut changed = agents.flashes.len() != flashing;
    let (last, fresh, at_work) = {
        let log = engine.coedit().log();
        let fresh: Vec<Change> = log.of_agents().take_while(|change| change.seq > agents.seen).cloned().collect();
        (log.last(), fresh, log.at_work().map(|(actor, activity)| (actor.clone(), activity.clone())).collect::<Vec<_>>())
    };
    if last != agents.seen || at_work != agents.at_work {
        for change in fresh.iter().filter(|change| change.doc == "pcb") {
            let boxes = boxes(engine, change.created.iter().chain(&change.modified));
            if !boxes.is_empty() {
                agents.flashes.push(Flash { boxes, label: format!("{} \u{b7} {}", label(&change.actor), change.description), until: now + FLASH_SECONDS });
            }
        }
        agents.zones = at_work.iter().filter(|(actor, _)| is_agent(actor)).filter_map(|(actor, activity)| zone(engine, actor, activity)).collect();
        (agents.seen, agents.at_work) = (last, at_work);
        changed = true;
    }
    if let Some(next) = agents.flashes.iter().map(|flash| flash.until).reduce(f64::min) {
        tx.wake_at(next);
    }
    let first = !agents.opened && matches!(s.ui.view, View::Board | View::Schematic) && (agents.at_work.iter().any(|(actor, _)| is_agent(actor)) || fresh.iter().any(|change| is_agent(&change.actor)));
    agents.opened |= first;
    drop(agents);
    if first {
        open_tab(s, BottomTab::Agents, Via::Pointer);
    }
    changed || first
}

fn frame(s: &State, around: &Box2I, pad: f32) -> [f32; 4] {
    let corner = |at: V2| screen(s, on_side(s, View::Board, at));
    let (a, b) = (corner(around.origin()), corner(around.end()));
    [a[0].min(b[0]) - pad, a[1].min(b[1]) - pad, a[0].max(b[0]) + pad, a[1].max(b[1]) + pad]
}

fn filled([left, top, right, bottom]: [f32; 4], color: rune::Color) -> El {
    el().pin(Some(left), Some(top), None, None).size(right - left, bottom - top).fill(color).a11y_hidden()
}

fn chip([left, top, ..]: [f32; 4], words: &str, color: rune::Color) -> El {
    row().pin(Some(left), Some(top - 20.0), None, None).h(20.0).px(6.0).items_center().fill(color.alpha(0.92)).child(text(words.to_owned()).font(ty::LABEL).color(srgb([1.0; 3])))
}

pub fn marks(s: &State) -> Vec<El> {
    let Some(session) = SESSION.get().filter(|_| s.ui.view == View::Board) else { return Vec::new() };
    let agents = session.agents.lock().unwrap_or_else(PoisonError::into_inner);
    let (mut out, mut lines) = (Vec::new(), Shape::new());
    for zone in &agents.zones {
        let color = srgb(if zone.paused { PAUSED } else { AGENT });
        let [left, top, right, bottom] = frame(s, &zone.around, 10.0);
        lines = dashed(lines, &[[left, top], [right, top], [right, bottom], [left, bottom]], true, 1.5, color.alpha(0.8));
        out.extend([filled([left, top, right, bottom], color.alpha(0.06)), chip([left, top, right, bottom], &zone.label, color)]);
    }
    for flash in &agents.flashes {
        let color = srgb(AGENT);
        let frames: Vec<[f32; 4]> = flash.boxes.iter().map(|around| frame(s, around, 4.0)).collect();
        out.extend(frames.iter().map(|&around| filled(around, color.alpha(0.25)).border(2.0, color)));
        out.extend(frames.first().map(|&around| chip(around, &flash.label, color)));
    }
    if !out.is_empty() {
        out.push(canvas(lines).key("agents-zones").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
    }
    out
}

fn control(s: &mut State, actor: &str, action: &str, words: &str) {
    let (Some(session), Some(engine)) = (SESSION.get(), s.engine.as_ref()) else { return };
    match action {
        "pause" => engine.coedit().log().set_state(actor, "paused"),
        "resume" => engine.coedit().log().set_state(actor, "working"),
        _ => {}
    }
    session.link.post(EventType::EtAgentControl, None, json!({ "actor": actor, "action": action, "text": words }).to_string());
}

fn steer(s: &mut State, actor: String) {
    ask_text(s, "Tell the agent (it keeps working):", &label(&actor), "", true, move |s, words| {
        if let Some(words) = words.filter(|words| !words.trim().is_empty()) {
            control(s, &actor, "steer", words.trim_end());
        }
    });
}

fn choose(s: &mut State, change: &Change) {
    if let Some(session) = SESSION.get() {
        session.agents.lock().unwrap_or_else(PoisonError::into_inner).chosen = Some(change.seq);
    }
    let view = match change.doc {
        "pcb" => View::Board,
        "sch" => View::Schematic,
        _ => return,
    };
    s.set_view(view);
    let ids: HashSet<Kiid> = change.created.iter().chain(&change.modified).filter_map(|id| Kiid::parse(id)).collect();
    s.select_from_the_host(ids, true);
}

fn undo(s: &mut State, seq: u64) {
    let Some(engine) = s.engine.as_mut() else { return };
    let depth = engine.undo_depth();
    let done = if engine.drafting() { Err("an edit is in progress") } else { engine.undo_change(seq).map(|_| ()) };
    let also = depth.saturating_sub(engine.undo_depth() + 1);
    match done {
        Ok(()) => {
            s.show_layers();
            s.rebuild_sheet();
            if also > 0 {
                s.say(Kind::Info, "Undo this change", format!("{also} later {} of the same items went back with it. Redo brings yours back.", if also == 1 { "change" } else { "changes" }));
            }
        }
        Err(why) => s.say(Kind::Refusal { near: None }, "Undo this change", why),
    }
}

pub fn panel(s: &State) -> Option<El> {
    let session = SESSION.get()?;
    let log = s.engine.as_ref()?.coedit().log();
    let chosen = session.agents.lock().unwrap_or_else(PoisonError::into_inner).chosen;
    let (c, k) = (&s.theme.c, &s.theme.kit);
    let workers = log.at_work().map(|(actor, activity)| {
        let paused = activity.state == "paused";
        let task = if activity.task.is_empty() { "working" } else { &activity.task };
        let touching = log.recent_items(actor, RECENT_MS).len();
        let touching = if touching == 0 { String::new() } else { format!(", touching {touching} items") };
        let words = format!("{}{} \u{2014} {task}{touching}", label(actor), if paused { " (paused)" } else { "" });
        let (turned, steered) = (actor.clone(), actor.clone());
        row()
            .key(format!("agent-{actor}"))
            .px(12.0)
            .py(2.0)
            .gap(8.0)
            .items_center()
            .child(row().grow(1.0).min_w(0.0).child(Cut::Tail.text(words).font(ty::LABEL_STRONG).color(c.ink)))
            .child(button(k, format!("agent-pause-{actor}"), if paused { "Resume" } else { "Pause" }, Weight::Secondary).on_press(move |s: &mut State| control(s, &turned, if paused { "resume" } else { "pause" }, "")))
            .child(button(k, format!("agent-steer-{actor}"), "Steer...", Weight::Secondary).on_press(move |s: &mut State| steer(s, steered.clone())))
    });
    let workers: Vec<El> = workers.collect();
    let now = (now_ms() / 1000) as i64;
    let rows: Vec<El> = log.of_agents().filter(|change| matches!(change.doc, "pcb" | "sch" | "rules" | "project")).take(LISTED).map(|change| {
        let cell = |words: String| Cut::Tail.text(words).font(ty::LABEL).color(c.ink).min_w(0.0);
        let what = format!("{}{}", change.description, if change.rebased { " (after your edit)" } else { "" });
        let picked = change.clone();
        let line = row().key(format!("agent-change-{}", change.seq)).h(ROW).px(12.0).gap(8.0).items_center().cursor(Cursor::Pointer).hover(c.hover).press(c.pressed).focusable(true).role("button");
        let line = if chosen == Some(change.seq) { line.fill(c.pressed) } else { line };
        line.child(row().w(WHEN_W).min_w(0.0).child(cell(when((change.at / 1000) as i64, now, "Earlier"))))
            .child(row().w(AGENT_W).min_w(0.0).child(cell(label(&change.actor))))
            .child(row().grow(1.0).min_w(0.0).child(cell(what)))
            .on_press(move |s: &mut State| choose(s, &picked))
    }).collect();
    if workers.is_empty() && rows.is_empty() {
        return None;
    }
    let take_back = button_if(k, "agent-undo", "Undo this change", Weight::Secondary, chosen.is_some()).on_press(move |s: &mut State| {
        if let Some(seq) = chosen {
            undo(s, seq);
        }
    });
    let list = scrolled(col().key("agent-changes").w_full().grow(1.0).min_h(0.0)).child(col().w_full().children(rows));
    Some(col().h_full().min_h(0.0).w_full().children(workers).child(list).child(row().px(12.0).py(4.0).child(take_back)))
}
