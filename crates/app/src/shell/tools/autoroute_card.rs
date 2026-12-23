use std::collections::VecDeque;

use crate::shell::chrome::{Cut, scrolled};
use crate::shell::net_name::display_net;
use kelvin_engine::core::job::{Job, Stop};
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board_connected_item::ItemRef;
use rune::{Color, Cursor, El, Shape, canvas, col, el, row, spacer, text};
use rune_kit::glyphs;
use serde_json::Value;

use super::super::chrome::{Weight, button, button_if, icon_button, panel};
use super::super::{State, View};
use super::draw::{circle, halo_stroke};
use super::route::{hand_over, stop_autoroute};
use super::{editor, screen};
use crate::theme::{motion, radius, space, text as ty};

const LIST_ROWS: f32 = 8.0;
const NECK_RING: f32 = 9.0;
const NECK_DOT: f32 = 2.0;

pub(super) struct Failure {
    pub(super) net: String,
    pub(super) from_name: String,
    pub(super) to_name: String,
    reason: String,
    at: V2,
    to: Option<V2>,
    neck: Option<Neck>,
    joined: bool,
}

struct Neck {
    at: V2,
    layer: Option<String>,
    short_um: i64,
    blocker: Option<String>,
}

pub struct AutorouteCard {
    routed: u64,
    failed: Vec<Failure>,
    nets: Vec<String>,
    depth: usize,
}

impl Failure {
    fn open_neck(&self) -> Option<&Neck> {
        self.neck.as_ref().filter(|_| !self.joined)
    }
}

pub(super) fn point_of(value: &Value) -> Option<V2> {
    Some(V2::new(i32::try_from(value[0].as_i64()?).ok()?, i32::try_from(value[1].as_i64()?).ok()?))
}

fn neck(entry: &Value) -> Option<Neck> {
    let value = &entry["neck"];
    Some(Neck {
        at: point_of(&value["at"])?,
        layer: value["layer"].as_str().map(str::to_owned),
        short_um: match (entry["need_um"].as_i64(), entry["gap_um"].as_i64()) {
            (Some(need), Some(gap)) => (need - gap).max(0),
            _ => (value["short_nm"].as_i64()?.max(0) + 999) / 1000,
        },
        blocker: value["blocker_net"].as_str().filter(|net| !net.is_empty()).map(str::to_owned),
    })
}

pub(super) fn failure_of(entry: &Value) -> Option<Failure> {
    Some(Failure {
        net: entry["net"].as_str().unwrap_or_default().to_owned(),
        from_name: entry["from_name"].as_str().unwrap_or_default().to_owned(),
        to_name: entry["to_name"].as_str().unwrap_or_default().to_owned(),
        reason: entry["reason"].as_str().unwrap_or_default().to_owned(),
        at: point_of(&entry["at"])?,
        to: point_of(&entry["to"]),
        neck: neck(entry),
        joined: false,
    })
}

pub(super) fn rows_of(output: &Value) -> Vec<Value> {
    let mut rows: Vec<Value> = output["failed"].as_array().cloned().unwrap_or_default();
    if let Some(skipped) = output["skipped"].as_array() {
        for entry in skipped {
            rows.push(serde_json::json!({ "net": entry["net"], "from_name": entry["from_name"], "to_name": entry["to_name"], "reason": entry["reason"], "at": entry["from"], "to": entry["to"] }));
        }
    }
    rows
}

pub(super) fn failure_target(failure: &Failure) -> (V2, Option<V2>) {
    (failure.at, failure.open_neck().map(|neck| neck.at))
}

pub(super) fn fly_to_point(s: &mut State, at: V2, narrow: Option<V2>) {
    let seen = editor(s).mirror(s, narrow.unwrap_or(at));
    let canvas = &mut s.canvases[super::super::BOARD];
    canvas.fly_to(([f64::from(seen.x), f64::from(seen.y)], canvas.points_per_nm), motion::MODERATE.into());
}

pub fn report(s: &mut State, routed: u64, failed: &[Value]) {
    if s.ui.view == View::Board {
        crate::shell::dock::open_tab(s, crate::shell::dock::BottomTab::Autoroute, crate::shell::dock::Via::Key);
    }
    let failed: Vec<Failure> = failed.iter().filter_map(failure_of).collect();
    let mut nets: Vec<String> = Vec::new();
    for failure in &failed {
        if !failure.net.is_empty() && !nets.contains(&failure.net) {
            nets.push(failure.net.clone());
        }
    }
    let depth = s.engine.as_ref().map_or(0, |engine| engine.undo_depth());
    s.tools.autoroute_card = (!failed.is_empty()).then_some(AutorouteCard { routed, failed, nets, depth });
}

pub fn follow_board(s: &mut State) {
    let depth = s.engine.as_ref().map_or(0, |engine| engine.undo_depth());
    if s.tools.autoroute_card.as_ref().is_some_and(|card| depth < card.depth) {
        return close(s);
    }
    let Some(card) = s.tools.autoroute_card.as_mut() else { return };
    let Some(design) = s.engine.as_ref().map(|engine| engine.design()) else { return };
    let Some((connectivity, board)) = design.connectivity().zip(design.board.as_ref().map(|(_, board)| &**board)) else { return };
    for failure in card.failed.iter_mut().filter(|failure| failure.neck.is_some()) {
        let pad_at = |at: V2| {
            board.footprints.iter().enumerate().find_map(|(footprint, held)| {
                let pad = held.pads.iter().position(|pad| pad.pos == at && usize::try_from(pad.net).ok().and_then(|net| board.nets.get(net)) == Some(&failure.net))?;
                Some(ItemRef::Pad { footprint: footprint as u32, pad: pad as u32 })
            })
        };
        let joined = match (pad_at(failure.at), failure.to.and_then(pad_at)) {
            (Some(from), Some(to)) => connectivity.connected_items_clean(board, from, false, false).contains(&to),
            _ => !connectivity.unconnected_edges().iter().any(|edge| edge.source_pos == failure.at || edge.target_pos == failure.at),
        };
        failure.joined = joined;
    }
}

pub fn again(s: &mut State) {
    let Some(card) = &s.tools.autoroute_card else { return };
    super::autoroute_panel::open_again(s, card.nets.clone());
}

pub fn close(s: &mut State) {
    s.tools.autoroute_card = None;
}

pub fn reach(s: &mut State, index: usize) {
    let Some((at, narrow)) = s.tools.autoroute_card.as_ref().and_then(|card| card.failed.get(index)).map(|failure| (failure.at, failure.open_neck().map(|neck| neck.at))) else { return };
    fly_to_point(s, at, narrow);
    if s.tools.active.is_none() {
        hand_over(s, VecDeque::from([at]));
    }
}

pub(super) fn why(failure: &Failure) -> String {
    match failure.open_neck() {
        Some(neck) => {
            let place = neck.layer.as_ref().map_or_else(|| "for a via".to_owned(), |layer| format!("on {layer}"));
            let by = neck.blocker.as_ref().map(|net| format!(" by {}", display_net(net))).unwrap_or_default();
            format!("no room {place}{by} ({} µm)", neck.short_um)
        }
        None if failure.reason.is_empty() => "no route found".to_owned(),
        None => failure.reason.clone(),
    }
}

#[cfg(test)]
fn label(failure: &Failure) -> String {
    if failure.net.is_empty() { why(failure) } else { format!("{} · {}", display_net(&failure.net), why(failure)) }
}

fn failure_row(s: &State, index: usize, failure: &Failure) -> El {
    let c = &s.theme.c;
    row()
        .key(format!("autoroute-failed-{index}"))
        .h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .role("menuitem")
        .hover(c.hover)
        .press(c.pressed)
        .motion(motion::FAST)
        .help(failure.reason.clone())
        .on_press(move |s: &mut State| reach(s, index))
        .children((!failure.net.is_empty()).then(|| text(display_net(&failure.net)).font(ty::MONO).color(c.ink)))
        .children((!failure.from_name.is_empty() || !failure.to_name.is_empty()).then(|| Cut::Tail.text(format!("{} to {}", display_net(&failure.from_name), display_net(&failure.to_name))).font(ty::FIGURE).color(c.ink)))
        .child(Cut::Tail.text(why(failure)).font(ty::FIGURE).color(c.ink_muted).grow(1.0).min_w(0.0))
}

pub fn necks(s: &State) -> Vec<(V2, String)> {
    let Some(card) = s.tools.autoroute_card.as_ref().filter(|_| s.ui.view == View::Board) else { return Vec::new() };
    card.failed.iter().filter_map(Failure::open_neck).map(|neck| (neck.at, format!("{} µm too narrow", neck.short_um))).collect()
}

pub fn overlay(s: &State) -> Vec<El> {
    let necks = necks(s);
    if necks.is_empty() {
        return Vec::new();
    }
    let c = &s.theme.c;
    let halo = Color { a: 0.7, ..c.ground };
    let mut shape = Shape::new();
    let mut labels = Vec::new();
    for (i, (at, short)) in necks.into_iter().enumerate() {
        let at = screen(s, editor(s).mirror(s, at));
        shape = shape.fill(circle(at, NECK_DOT), c.warning);
        shape = halo_stroke(shape, circle(at, NECK_RING), true, 1.5, c.warning, halo);
        labels.push(
            row()
                .key(format!("autoroute-neck-{i}"))
                .pin(Some(at[0] + NECK_RING + 4.0), Some(at[1] - 9.0), None, None)
                .px(crate::theme::step::S1H)
                .py(crate::theme::step::HALF)
                .radius(radius::KEYCAP)
                .fill(c.raised)
                .border(0.5, c.edge)
                .child(text(short).font(ty::FIGURE).color(c.ink)),
        );
    }
    let mut out = vec![canvas(shape).key("autoroute-necks").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))];
    out.extend(labels);
    out
}

pub fn running(s: &State) -> bool {
    s.tools.autoroute_run.is_some()
}

fn progress_view(s: &State, job: &Job) -> El {
    let c = &s.theme.c;
    let (done, total) = job.progress();
    let counted = job.stop() == Stop::Run && job.phase().counts_connections() && total > 0;
    let title = match job.stop() {
        Stop::Run => job.label().to_owned(),
        Stop::Finish => "Stopping: checking what is routed (Esc again to drop it)".to_owned(),
        Stop::Discard => "Stopping".to_owned(),
    };
    let count = counted.then_some((done as u64, total as u64));
    let fraction = counted.then_some(done as f32 / total as f32);
    let cancel: El = match job.stop() {
        Stop::Run => button(&s.theme.kit, "autoroute-stop", "Stop", Weight::Secondary).help("Stop and keep the checked routes (Esc)").on_press(|s: &mut State| { stop_autoroute(s); }),
        Stop::Finish => button(&s.theme.kit, "autoroute-discard-run", "Discard", Weight::Secondary).help("Drop everything and return now (Esc)").on_press(|s: &mut State| { stop_autoroute(s); }),
        Stop::Discard => button_if(&s.theme.kit, "autoroute-discard-run", "Discard", Weight::Secondary, false).help("Drop everything and return now (Esc)"),
    };
    panel(c)
        .key("autoroute-progress")
        .w_full()
        .padding(4.0)
        .role("status")
        .child(row().px(space::ROW_PAD).py(4.0).child(super::super::progress::progress_row(c, &title, count, fraction, Some(job.elapsed()), Some(cancel)).grow(1.0)))
        .children(job.latest().map(|checkpoint| {
            let message = if checkpoint.unfilled {
                format!("{} laid, fill pending", checkpoint.routed)
            } else {
                format!("{} routed and checked", checkpoint.routed)
            };
            row().px(space::ROW_PAD).py(4.0).child(text(message).font(ty::FIGURE).color(c.ink).wrap())
        }))
}

fn held_view(s: &State) -> El {
    let c = &s.theme.c;
    let panel = panel(c)
        .key("autoroute-held")
        .w_full()
        .padding(4.0)
        .role("status")
        .child(col().px(space::ROW_PAD).py(4.0).child(text("Routing finished. Finish or cancel your tool to keep the routes.").font(ty::LABEL).color(c.ink).wrap()));
    panel
}

pub fn body(s: &State) -> Option<El> {
    if let Some(run) = s.tools.autoroute_run.as_ref().filter(|_| s.ui.view == View::Board) {
        if run.ready() && s.tools.active.is_some() {
            return Some(held_view(s));
        }
        return Some(progress_view(s, &run.job));
    }
    let card = s.tools.autoroute_card.as_ref()?;
    if s.ui.view != View::Board {
        return None;
    }
    let c = &s.theme.c;
    let head = format!("Autoroute: {} routed, {} failed", card.routed, card.failed.len());
    let rows = card.failed.iter().enumerate().map(|(i, failure)| failure_row(s, i, failure));
    let another = col()
        .key("autoroute-another")
        .child(el().h(1.0).mx(space::ROW_PAD).my(4.0).fill(c.rule))
        .child(row().px(space::ROW_PAD).py(4.0).justify_end().child(button(&s.theme.kit, "autoroute-again", "Route again", Weight::Secondary).on_press(again)));
    let panel = panel(c)
        .key("autoroute-card")
        .w_full()
        .padding(4.0)
        .role("region")
        .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
        .child(
            row()
                .h(space::ROW_H)
                .px(space::ROW_PAD)
                .items_center()
                .child(text(head).font(ty::LABEL_STRONG).color(c.ink))
                .child(spacer())
                .child(icon_button(c, "autoroute-close".into(), &glyphs::CLOSE, 24.0, false).help("Close").label("Close").on_press(|s: &mut State| close(s))),
        )
        .child(el().h(1.0).mx(space::ROW_PAD).my(4.0).fill(c.rule))
        .child(scrolled(col().key("autoroute-failures").max_h(space::ROW_H * LIST_ROWS)).children(rows))
        .child(another);
    Some(panel)
}
