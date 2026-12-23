use kelvin_engine::pcb::track::BoardTrack;

use super::super::{Action, State};
use crate::theme::Appearance;

fn open(s: &mut State) {
    s.finish_board_rebuild();
    s.toggle_xray();
    loop {
        if let Some(job) = s.xray.job.take() {
            if let Ok(found) = job.recv() {
                s.take_base(found);
            }
        } else if let Some((index, job)) = s.xray.chip_job.take() {
            if let Ok(found) = job.recv() {
                s.take_chip(index, found);
            }
        } else {
            return;
        }
    }
}

pub fn found(s: &mut State) {
    open(s);
}

pub fn found_dark(s: &mut State) {
    s.show_appearance_of_app(Appearance::Cold);
    open(s);
}

pub fn narrowest(s: &mut State) {
    open(s);
    if let Some([x, y]) = s.xray.route().and_then(|route| route.narrowest.as_ref()).map(|narrow| narrow.at) {
        s.xray_show_area([x, y, x, y]);
    }
}

pub fn heat(s: &mut State) {
    open(s);
    s.xray_show_heat(true);
}

pub fn heat_dark(s: &mut State) {
    s.show_appearance_of_app(Appearance::Cold);
    heat(s);
}

pub fn found_3d(s: &mut State) {
    open(s);
    s.run(Action::View3d);
}

pub fn found_3d_dark(s: &mut State) {
    s.show_appearance_of_app(Appearance::Cold);
    found_3d(s);
}

pub fn bottom_3d(s: &mut State) {
    found_3d(s);
    s.run(Action::V3dViewBottom);
}

pub fn heat_3d(s: &mut State) {
    heat(s);
    s.run(Action::View3d);
}

pub fn stale(s: &mut State) {
    open(s);
    let track = s.engine.as_ref().and_then(|engine| engine.design().pcb().tracks.iter().find_map(|track| if let BoardTrack::Track(t) = track { Some(t.uuid.to_string()) } else { None }));
    if let Some(id) = track {
        s.engine_call(kelvin_engine::core::Call { command: "item.delete".into(), args: serde_json::json!({ "ids": [id] }) });
        s.ui.toasts.clear();
    }
    s.finish_board_rebuild();
    s.poll_xray();
}

pub fn supply(s: &mut State) {
    open(s);
    s.ask_supply();
}

pub fn supply_dark(s: &mut State) {
    s.show_appearance_of_app(Appearance::Cold);
    supply(s);
}

pub fn running(s: &mut State) {
    s.finish_board_rebuild();
    s.toggle_xray();
}
