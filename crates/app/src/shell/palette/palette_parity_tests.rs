use kelvin_engine::action::find_action;
use rune::TextEdit;

use super::menubar::{self, Item};
use super::menu::target_of;
use super::Target;
use crate::shell::{State, View};

const VIEWS: [View; 6] = [View::Board, View::Schematic, View::Symbol, View::Footprint, View::Gerber, View::Board3d];

fn entries(s: &State, path: &str, items: &[Item], out: &mut Vec<(String, &'static str, &'static str)>) {
    for item in items {
        match item {
            Item::S(title, sub) => entries(s, &format!("{path}{}{}", s.tr(title), menubar::STEP), sub, out),
            Item::A(name) => {
                if let Some(action) = find_action(name) {
                    out.push((format!("{path}{}", action.get_menu_label()), name, action.get_menu_label()));
                }
            }
            Item::L(name, label) => out.push((format!("{path}{label}"), name, label)),
            _ => {}
        }
    }
}

fn menu_entries(s: &State) -> Vec<(String, &'static str, &'static str)> {
    let mut out = Vec::new();
    for menu in menubar::bar(s) {
        entries(s, &format!("{}{}", s.tr(menu.0), menubar::STEP), menu.1, &mut out);
    }
    out
}

const KNOWN_STUBS: [(&str, &str); 1] = [("pcbnew.EditorControl.rescueAutosave", "KiCad binds the action to no handler; Kelvin offers to recover a newer autosave when the project opens")];

#[test]
fn every_menu_entry_resolves_and_is_listed_once_in_its_palette() {
    let mut s = State::blank();
    s.ui.advanced.extra_zone_display_modes = true;
    s.ui.advanced.enable_pcb_design_blocks = true;
    let mut failures = Vec::new();
    for view in VIEWS {
        s.set_view(view);
        for (path, id, label) in menu_entries(&s) {
            let target = target_of(&s, id);
            if KNOWN_STUBS.iter().any(|(stub, _)| *stub == id) {
                if !matches!(target, None | Some(Target::Menu(_))) {
                    failures.push(format!("{view:?} {path} {id}: stub now resolves to {target:?}, remove it from KNOWN_STUBS"));
                }
                continue;
            }
            let Some(target) = target else {
                failures.push(format!("{view:?} {path} {id}: does not resolve"));
                continue;
            };
            if matches!(target, Target::Menu(_)) {
                failures.push(format!("{view:?} {path} {id}: resolves to the inert Menu target"));
                continue;
            }
            let shown = crate::shell::chrome::ellipsis(s.tr(label));
            s.ui.query = TextEdit::new(&format!(">{shown}"));
            let hits = super::hits(&s);
            let found: Vec<_> = hits.iter().filter(|hit| hit.target == target).collect();
            if found.len() != 1 {
                failures.push(format!("{view:?} {path} {id} label={label:?}: palette lists {target:?} {} times; hits: {:?}", found.len(), hits.iter().map(|hit| (hit.target.clone(), hit.label.clone())).collect::<Vec<_>>()));
                continue;
            }
            let shown = crate::shell::chrome::ellipsis(s.tr(label));
            if !found[0].label.ends_with(&shown) {
                failures.push(format!("{view:?} {path} {id}: palette label {:?} does not end with the menu label {shown:?}", found[0].label));
            }
        }
    }
    s.ui.query = TextEdit::new("");
    assert!(failures.is_empty(), "menu entries the palette does not list once under their menu label:\n{}", failures.join("\n"));
}
