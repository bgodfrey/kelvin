// Port of KiCad 10.0.8 pcbnew/tools/edit_tool_move_fct.cpp doMoveSelection, pcbnew/tools/edit_tool.cpp Rotate, Flip and
// Mirror, and eeschema/tools/sch_move_tool.cpp doMoveSelection and handleMoveToolActions: a rotate, flip or mirror during
// a move joins the commit of the move, and a delete ends the move first.

use std::collections::HashSet;

use kelvin_engine::core::Call;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use serde_json::{Value, json};

use super::{Move, Placing, offset, refresh_shades, wired};
use crate::shell::keymap::Action;
use crate::shell::tools::{Active, editor, footprint_place, on_top, revision, symbol_draw};
use crate::shell::{BoardChange, State, View, bell, palette};
use crate::shell::feedback::Kind;

const SHEET_ASIDE: i32 = 100_000_000;

fn moving(s: &mut State) -> Option<&mut Move> {
    match &mut s.tools.active {
        Some(Active::Move(m)) => Some(m),
        _ => None,
    }
}

fn turn_call(s: &State, turn: &Call, ids: &[Kiid], pivot: Option<V2>) -> Option<Call> {
    if s.ui.view == View::Symbol {
        return s.symbol_parts_call(&turn.command, ids, turn.args.clone());
    }
    let mut args = turn.args.clone();
    args["ids"] = json!(ids.iter().map(Kiid::to_string).collect::<Vec<_>>());
    if let Some(pivot) = pivot.filter(|_| turn.command != "item.mirror") {
        let real = editor(s).mirror(s, pivot);
        let nm = editor(s).nm_per_iu();
        args["center"] = json!([(f64::from(real.x) * nm).round() as i64, (f64::from(real.y) * nm).round() as i64]);
    }
    Some(Call { command: turn.command.clone(), args })
}

pub fn turn(s: &mut State, command: &str, args: Value) -> bool {
    let Some(m) = moving(s) else { return false };
    if m.pin_wiring() || m.patterned {
        bell::ring();
        return true;
    }
    if let Some(preview) = m.preview.take() {
        preview.withdraw(s);
    }
    let Some(m) = moving(s) else { return true };
    let (ids, pivot, held) = (m.ids.clone(), m.pivot, m.held);
    let turn = Call { command: command.into(), args };
    let Some(call) = turn_call(s, &turn, &ids, pivot) else { return true };
    let append = on_top(s, held);
    match s.engine_apply_with(call, append) {
        Ok(Some(_)) => {
            let held = revision(s);
            if let Some(m) = moving(s) {
                m.held = held;
                m.turns.push(turn);
            }
            show_turned(s);
        }
        Ok(None) => {}
        Err(error) => s.say(Kind::Refusal { near: None }, "Not done", error),
    }
    true
}

fn settle(s: &mut State) {
    s.finish_edit();
    s.finish_board_rebuild();
    if s.ui.view == View::Symbol {
        s.refresh(BoardChange::None);
    }
}

fn show_turned(s: &mut State) {
    settle(s);
    let handles = editor(s).moving(s).handles;
    let index = editor(s).canvas();
    let Some(m) = moving(s) else { return };
    m.handles = handles.clone();
    m.boxes = None;
    m.guides = Default::default();
    let (shown, keep_connections) = (m.shown, m.keep_connections);
    if keep_connections {
        wired::preview_drag(s);
    } else {
        s.canvases[index].scene.translate_all(&handles, shown);
    }
    refresh_shades(s);
}

pub fn delete(s: &mut State) {
    let Some(m) = moving(s) else { return };
    if matches!(m.placing, Some(Placing::Footprint(_) | Placing::Command(_) | Placing::Symbol(_))) {
        return super::cancel(s);
    }
    if let Some(each) = &mut m.individually {
        each.items.truncate(each.index + 1);
    }
    let moved = m.placing.is_none().then(|| m.ids.clone());
    super::commit(s);
    s.once_back(move |s| {
        if let Some(ids) = moved {
            s.set_selection(ids.into_iter().collect());
        }
        s.run(Action::Delete);
    });
}

pub(super) fn take_back(s: &mut State, m: &Move, history: Option<super::PlacementHistory>) {
    if on_top(s, m.held) {
        s.put_back();
        if let (Some(engine), Some(history)) = (&mut s.engine, history) {
            engine.restore_cancelled_placement(history);
            s.mark_the_window_unsaved_or_saved();
        }
        return;
    }
    if s.ui.view == View::Symbol {
        s.symbol_edit_parts("lib_item.delete", &m.ids, json!({}));
    } else {
        let command = if s.ui.view == View::Footprint { "footprint_item.delete" } else { "item.delete" };
        let ids: Vec<String> = m.ids.iter().map(Kiid::to_string).collect();
        s.run_command(command, json!({ "ids": ids }));
    }
    s.set_selection(HashSet::new());
}

pub(super) fn apply_move(s: &mut State, call: Call, held: Option<u64>) {
    if !on_top(s, held) {
        return s.engine_call(call);
    }
    if let Err(error) = s.engine_apply_with(call, true) {
        s.say(Kind::Refusal { near: None }, "Not done", error);
    }
}

fn drop_where_shown(s: &mut State, m: &Move) {
    let (dx, dy) = offset(s, m);
    if s.ui.view == View::Symbol {
        s.symbol_edit_parts("lib_item.move", &m.ids, json!({ "dx": dx, "dy": dy }));
        return;
    }
    let command = if s.ui.view == View::Footprint { "footprint_item.move" } else { "item.move" };
    let ids: Vec<String> = m.ids.iter().map(Kiid::to_string).collect();
    s.run_command(command, json!({ "ids": ids, "dx": dx, "dy": dy }));
}

fn positioned(s: &State, placing: &Placing, m: &Move, at: V2) -> Call {
    match placing {
        Placing::Footprint(placement) => {
            let real = editor(s).mirror(s, at);
            let mut call = placement.call.clone();
            call.args["at"] = json!([real.x, real.y]);
            call
        }
        Placing::Command(call) => {
            let mut call = call.clone();
            call.args["at"] = json!([at.x, at.y]);
            call
        }
        Placing::Symbol(call) => {
            let mut call = call.clone();
            call.args["at"] = json!([i64::from(at.x) * 100, i64::from(at.y) * 100]);
            call
        }
        Placing::Duplicate(call, ..) | Placing::PinWire(call) => {
            let (dx, dy) = offset(s, m);
            let mut call = call.clone();
            call.args["dx"] = json!(dx);
            call.args["dy"] = json!(dy);
            call
        }
        Placing::Paste(call) => {
            let nm = editor(s).nm_per_iu();
            let mut call = call.clone();
            call.args["at"] = json!([(f64::from(at.x) * nm).round() as i64, (f64::from(at.y) * nm).round() as i64]);
            call
        }
    }
}

fn select_added(s: &mut State) {
    let added = std::mem::take(&mut s.last_added).into_iter().collect();
    s.set_selection(added);
}

fn reopen_form(s: &mut State, command: &str) {
    s.ui.palette_open = true;
    palette::open_form(s, command);
}

fn after_symbol(s: &mut State, command: &str) {
    s.set_selection(HashSet::new());
    if command == "lib_text.add" {
        symbol_draw::start(s, symbol_draw::Kind::Text);
    }
}

pub(super) fn place(s: &mut State, mut m: Move, placing: Placing) {
    if !on_top(s, m.held) {
        return drop_where_shown(s, &m);
    }
    if s.ui.view == View::Schematic && let Placing::Duplicate(_, originals, _) = &placing {
        if m.shown != V2::ZERO {
            let (dx, dy) = offset(s, &m);
            let ids: Vec<_> = m.ids.iter().map(Kiid::to_string).collect();
            let call = Call { command: "item.move".into(), args: json!({ "ids": ids, "dx": dx, "dy": dy }) };
            if let Err(error) = s.engine_apply_with(call, true) {
                let history = m.history.take();
                take_back(s, &m, history);
                s.set_selection(originals.iter().copied().collect());
                s.say(Kind::Refusal { near: None }, "Couldn’t place copy", error);
            }
        }
        return;
    }
    if !m.turns.is_empty() {
        return place_turned(s, m, placing);
    }
    let call = positioned(s, &placing, &m, m.origin + m.shown);
    match placing {
        Placing::Footprint(placement) => s.engine_send_after_undo(call, move |s| footprint_place::placed(s, placement)),
        Placing::Command(_) => {
            let command = call.command.clone();
            s.engine_send_after_undo(call, move |s| {
                select_added(s);
                reopen_form(s, &command);
            });
        }
        Placing::Symbol(_) => {
            s.put_back();
            let command = call.command.clone();
            s.symbol_call(&call.command, call.args);
            after_symbol(s, &command);
        }
        Placing::Duplicate(..) | Placing::Paste(_) => s.engine_send_after_undo(call, select_added),
        Placing::PinWire(_) => s.engine_send_after_undo(call, |s| {
            let added: HashSet<Kiid> = s.last_output["added"].as_array().into_iter().flatten().filter_map(|id| Kiid::parse(id.as_str()?)).collect();
            s.set_selection(added);
        }),
    }
}

fn place_turned(s: &mut State, m: Move, placing: Placing) {
    let at = m.origin + m.shown;
    let aside = if s.ui.view == View::Schematic { V2::new(SHEET_ASIDE, SHEET_ASIDE) } else { V2::ZERO };
    let call = positioned(s, &placing, &m, at + aside);
    let command = call.command.clone();
    if s.history_apply(false).is_err() {
        return;
    }
    s.set_selection(HashSet::new());
    let added: HashSet<Kiid> = if matches!(placing, Placing::Symbol(_)) {
        let before: HashSet<Kiid> = s.symbol_editor.parts.iter().map(|part| part.id).collect();
        if !s.symbol_call(&call.command, call.args) {
            return;
        }
        s.symbol_editor.parts.iter().map(|part| part.id).filter(|id| !before.contains(id)).collect()
    } else {
        if let Err(error) = s.engine_apply(call) {
            return s.say(Kind::Refusal { near: None }, "Not done", error);
        }
        std::mem::take(&mut s.last_added).into_iter().collect()
    };
    settle(s);
    s.set_selection(added);
    let ids = editor(s).moving(s).ids;
    let pivot = m.pivot.map(|pivot| pivot + m.shown + aside);
    for turn in &m.turns {
        let Some(call) = turn_call(s, turn, &ids, pivot) else { continue };
        if let Err(error) = s.engine_apply_with(call, true) {
            s.say(Kind::Refusal { near: None }, "Not done", error);
        }
    }
    if aside != V2::ZERO {
        let nm = editor(s).nm_per_iu();
        let (dx, dy) = ((f64::from(-aside.x) * nm).round() as i64, (f64::from(-aside.y) * nm).round() as i64);
        let moved: Vec<String> = ids.iter().map(Kiid::to_string).collect();
        if let Err(error) = s.engine_apply_with(Call { command: "item.move".into(), args: json!({ "ids": moved, "dx": dx, "dy": dy }) }, true) {
            s.say(Kind::Refusal { near: None }, "Not done", error);
        }
    }
    settle(s);
    s.set_selection(ids.into_iter().collect());
    match placing {
        Placing::Footprint(placement) => {
            s.set_selection(HashSet::new());
            footprint_place::placed(s, placement);
        }
        Placing::Command(_) => reopen_form(s, &command),
        Placing::Symbol(_) => after_symbol(s, &command),
        Placing::Duplicate(..) | Placing::Paste(_) | Placing::PinWire(_) => {}
    }
}
