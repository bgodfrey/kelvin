use std::sync::mpsc::channel;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{State, View};

fn shown(s: &mut State, args: Value) -> Option<Value> {
    let (tx, answer) = channel();
    s.show_in_window(args, tx.into());
    let canvas = s.ui.view.canvas();
    s.canvases[canvas].land();
    answer.recv().ok()?.ok()
}

fn pads_of(s: &State, part: &str) -> Option<(Vec<[f64; 2]>, String, [f64; 2])> {
    let engine = s.engine.as_ref()?;
    let board = &engine.design().board.as_ref()?.1;
    let footprint = &board.footprints[engine.ax().names().part(part).ok()? as usize];
    let at = |pad: &kelvin_engine::pcb::pad::Pad| [f64::from(pad.pos.x) / 1e6, f64::from(pad.pos.y) / 1e6];
    let pads_on = |code: i32| board.footprints.iter().flat_map(|part| &part.pads).filter(|pad| pad.net == code).count();
    let rarest = footprint.pads.iter().filter(|pad| pad.net > 0 && pads_on(pad.net) > 1).min_by_key(|pad| pads_on(pad.net))?;
    Some((footprint.pads.iter().map(at).collect(), board.net_name(rarest.net).to_owned(), at(rarest)))
}

pub(in crate::shell) fn part(s: &mut State) {
    s.set_view(View::Board);
    let Some((pads, ..)) = pads_of(s, "U1") else { return };
    let (first, second) = (pads[0], pads[pads.len() - 1]);
    shown(s, json!({ "to": "window", "focus": "U1", "marks": [{ "at": first, "label": "pin 1" }, { "from": first, "to": second, "label": "one side", "color": "cyan" }] }));
}

pub(in crate::shell) fn net(s: &mut State) {
    s.set_view(View::Board);
    let Some((_, net, pad)) = pads_of(s, "U1") else { return };
    shown(s, json!({ "to": "window", "focus": net, "marks": [{ "at": pad, "label": "U1 pin", "color": "green" }] }));
}

pub(in crate::shell) fn sheet(s: &mut State) {
    s.set_view(View::Board);
    let Some(framed) = shown(s, json!({ "to": "window", "view": "schematic", "focus": "U1", "format": "json" })) else { return };
    let text = framed["text"].as_str().and_then(|text| serde_json::from_str::<Value>(text).ok());
    let Some([x1, y1, x2, y2]) = text.and_then(|text| <[f64; 4]>::deserialize(&text["box_mm"]).ok()) else { return };
    let (w, h) = ((x2 - x1) / 8.0, (y2 - y1) / 8.0);
    shown(s, json!({ "to": "window", "view": "schematic", "focus": "U1", "marks": [{ "box": [x1 + 2.5 * w, y1 + 2.5 * h, x2 - 2.5 * w, y2 - 2.5 * h], "label": "check this part" }] }));
}

pub(in crate::shell) fn dismissed(s: &mut State) {
    part(s);
    s.agents.pointing = None;
}

fn attached_edit(s: &mut State, args: Value) {
    s.agents.seat(1, "Claude");
    let (tx, _answer) = channel();
    s.agent_call(1, "edit", &args, tx.into());
}

fn auto_move(s: &mut State, id: &str) {
    s.ui.outside_review = super::AgentMode::ApplyThenReview;
    attached_edit(s, json!({ "calls": [{ "command": "item.move", "args": { "ids": [id], "dx": "1mm" } }] }));
}

pub(in crate::shell) fn cursor(s: &mut State) {
    s.set_view(View::Board);
    auto_move(s, "pcb:U1");
}

pub(in crate::shell) fn cursor_follow(s: &mut State) {
    cursor(s);
    s.follow_agent(1);
}

pub(in crate::shell) fn cursor_sheet(s: &mut State) {
    s.set_view(View::Board);
    auto_move(s, "sch:U1");
    s.follow_agent(1);
}

pub(in crate::shell) fn outside_proposal(s: &mut State) {
    s.set_view(View::Board);
    attached_edit(s, json!({ "calls": [{ "command": "item.move", "args": { "ids": ["pcb:U1"], "dx": "3mm" } }] }));
    crate::shell::agentbar::scenes::show_edits(s);
}
