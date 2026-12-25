use std::path::PathBuf;

use serde_json::json;

use super::super::{State, View, dock, net_navigator, open};
use super::{activate, bom, circuit, park_and_add, split, sync};
use crate::shell::feedback::Kind;

fn copy_of(name: &str) -> Option<PathBuf> {
    let source = PathBuf::from(std::env::var_os("KELVIN_REF")?).join("kicad/demos").join(name);
    let copy = std::env::temp_dir().join(format!("kelvin-scene-{name}"));
    let _ = std::fs::remove_dir_all(&copy);
    std::fs::create_dir_all(&copy).ok()?;
    crate::shell::scene_dir::copy_files(&source, &copy).ok()?;
    open::project_file(&copy).ok()
}

fn add_tab(s: &mut State, name: &str) -> bool {
    let Some(file) = copy_of(name) else {
        s.say(Kind::Info, "Scene", format!("KELVIN_REF holds no demo {name}"));
        return false;
    };
    park_and_add(s);
    match open::open(&file, s.look(), None) {
        Ok(opened) => {
            s.install(opened);
            true
        }
        Err(message) => {
            s.say(Kind::Info, "Scene", message);
            false
        }
    }
}

pub fn tabs(s: &mut State) {
    s.set_view(View::Board);
    let id = s.board().and_then(|board| board.footprints.first().map(|footprint| footprint.uuid));
    if let Some(id) = id {
        s.run_command("item.delete", json!({ "ids": [id.to_string()] }));
    }
    if add_tab(s, "ecc83") {
        add_tab(s, "cm5_minima");
        activate(s, 1);
        s.set_view(View::Board);
    }
}

pub fn many_tabs(s: &mut State) {
    tabs(s);
    for name in ["pic_programmer", "interf_u", "complex_hierarchy", "stickhub", "video", "sonde xilinx", "test_pads_inside_pads"] {
        add_tab(s, name);
    }
}

pub fn tabs_start(s: &mut State) {
    tabs(s);
    super::new_tab(s);
}

pub fn project_menu(s: &mut State) {
    tabs(s);
    crate::shell::project_menu::toggle(s);
}

fn select_reference(s: &mut State, reference: &str) {
    let ids = s.doc.components.iter().find(|component| component.reference == reference).map(|component| component.symbols.iter().map(|symbol| symbol.id).chain(component.footprint_id).collect());
    if let Some(ids) = ids {
        s.set_selection(ids);
        s.probe_other = true;
    }
}

fn probe_u3(s: &mut State) {
    select_reference(s, "U3");
    s.cross_probe(false);
    split::follow(s);
}

pub fn split_view(s: &mut State) {
    s.set_view(View::Schematic);
    split::toggle(s);
    net_navigator::toggle(s);
    s.run_erc();
    s.wait_for_check();
    if let Some(finished) = &mut s.checks.erc {
        finished.seconds = 0.0;
    }
    dock::set_open(s, dock::Side::Bottom, false, dock::Via::Key);
    probe_u3(s);
}

pub fn split_board(s: &mut State) {
    split_view(s);
    s.set_view(View::Board);
}

pub fn split_model(s: &mut State) {
    s.set_view(View::Board);
    split::toggle_model(s);
    s.viewer3d.camera.zoom(0.5);
}

pub fn split_model_selected(s: &mut State) {
    split_model(s);
    probe_u3(s);
}

pub fn sync_off(s: &mut State) {
    sync::toggle(s);
    s.ui.toasts.clear();
    change_schematic(s);
}

pub fn sync_off_open(s: &mut State) {
    sync_off(s);
    s.sync.open = true;
}

pub fn sync_off_checked(s: &mut State) {
    sync_off_open(s);
    sync::check_now(s);
}

pub fn split_schematic_3d(s: &mut State) {
    s.set_view(View::Schematic);
    split::toggle_schematic_model(s);
    s.viewer3d.camera.zoom(0.5);
    probe_u3(s);
}

pub fn split_3d_focused(s: &mut State) {
    split_model(s);
    split::focus(s, View::Board3d);
}

pub fn split_swapped(s: &mut State) {
    s.set_view(View::Board);
    split::toggle(s);
    split::swap(s);
}

pub fn split_full(s: &mut State) {
    split_view(s);
    split::full_width(s);
}

pub fn split_checks(s: &mut State) {
    s.set_view(View::Board);
    split::toggle(s);
    s.run(super::super::keymap::Action::RunDrc);
    s.wait_for_check();
    if let Some(result) = &mut s.checks.drc {
        result.seconds = 0.0;
    }
    s.ui.toasts.clear();
    s.ui.selected_violation = s.doc.violations.first().map(|violation| violation.id);
}

pub fn split_menu(s: &mut State) {
    s.set_view(View::Board);
    split::toggle(s);
    super::super::titlebar::toggle_split_menu(s);
}

fn change_schematic(s: &mut State) {
    s.set_view(View::Board);
    sync::poll(s, 0.0);
    let edits = json!([{ "reference": "R1", "field": "Value", "value": "4k7" }, { "reference": "C2", "field": "Footprint", "value": "Capacitor_SMD:C_0805_2012Metric" }]);
    s.run_command("symbol.set_fields", json!({ "edits": edits }));
    sync::poll(s, 1.0);
    sync::poll(s, 2.0);
}

pub fn board_edits(s: &mut State) {
    s.set_view(View::Board);
    sync::poll(s, 0.0);
    let id = s.board().and_then(|board| board.footprints.iter().find(|footprint| footprint.reference().starts_with('R')).map(|footprint| footprint.uuid));
    s.set_selection(id.into_iter().collect());
}

pub fn sync_badge(s: &mut State) {
    change_schematic(s);
}

pub fn sync_open(s: &mut State) {
    change_schematic(s);
    s.sync.open = true;
}

pub fn sync_split(s: &mut State) {
    change_schematic(s);
    s.set_view(View::Schematic);
    split::toggle(s);
    s.sync.open = true;
}

pub fn bom_panel(s: &mut State) {
    s.set_view(View::Board);
    bom::toggle(s);
    select_reference(s, "R1");
    let picked = s.selected.clone();
    let line = s.workspace.bom.lines().iter().find(|line| line.symbols.iter().any(|id| picked.contains(id))).map(|line| line.symbols.clone());
    if let Some(symbols) = line {
        s.set_selection(symbols.into_iter().collect());
    }
}

pub fn circuit_pasted(s: &mut State) {
    s.set_view(View::Schematic);
    let ids = ["U3", "C4", "C5", "R1"].into_iter().flat_map(|reference| s.doc.components.iter().filter(move |component| component.reference == reference).flat_map(|component| component.symbols.iter().map(|symbol| symbol.id)));
    s.set_selection(ids.collect());
    circuit::copy(s);
    if add_tab(s, "ecc83") {
        s.set_view(View::Board);
        s.run_command(sync::COMMAND, json!({}));
        s.set_view(View::Schematic);
        circuit::paste(s);
        s.set_view(View::Board);
        s.zoom_to_selection(false);
    }
}
