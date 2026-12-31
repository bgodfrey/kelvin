use kelvin_engine::action::action_manager::promote_user_bound_frame_action;
use kelvin_engine::action::{ActionScope, BoundAction, find_action};
use rune::{KeyEvent, Keybind, Tx};

use super::{Action, Area, Binding, Keymap, Scope, frame_of, kicad_chord};

fn delete_takes_the_place_of_its_name(ordered: &mut [&Binding]) {
    let Some(delete) = ordered.iter().position(|b| b.action == Action::Delete) else { return };
    let name = ordered[delete].id;
    let global_with_a_later_name = |b: &&Binding| find_action(b.id).is_some_and(|action| action.scope == ActionScope::Global && action.name > name);
    if let Some(first) = ordered[..delete].iter().position(global_with_a_later_name) {
        ordered[first..=delete].rotate_right(1);
    }
}

impl Keymap {
    pub fn opens_panel(&self, plugin: &kelvin_plugins::Plugin) -> bool {
        plugin.scope == kelvin_plugins::Scope::BuiltIn && self.binds.iter().any(|bind| matches!(bind.action, Action::Panel(id) if id == plugin.manifest.id))
    }

    pub fn actions(&self, ev: &KeyEvent, tx: &Tx, area: Area) -> Vec<Action> {
        let hits = || self.binds.iter().filter(|b| b.scope.applies(area) && b.keys.matches_tx(ev, tx));
        let mut ordered: Vec<&Binding> = hits().filter(|b| b.scope != Scope::Everywhere).collect();
        ordered.extend(hits().filter(|b| b.scope == Scope::Everywhere));
        delete_takes_the_place_of_its_name(&mut ordered);
        self.promote_user_bound(&mut ordered, ev, tx, area);
        let mut actions: Vec<Action> = ordered.into_iter().map(|b| b.action).collect();
        actions.dedup();
        actions
    }

    fn promote_user_bound<'a>(&self, ordered: &mut [&'a Binding], ev: &KeyEvent, tx: &Tx, area: Area) {
        let Some(frame) = frame_of(area) else { return };
        let slots: Vec<(usize, BoundAction<'static>)> = ordered.iter().enumerate().filter_map(|(slot, b)| Some((slot, *self.user.iter().find(|bound| bound.action.name == b.id)?))).collect();
        let matched = slots.iter().flat_map(|(_, bound)| [bound.hot_key, bound.hot_key_alt]).find(|&code| code != 0 && kicad_chord(code).is_some_and(|chord| Keybind::new(&chord).matches_tx(ev, tx)));
        let Some(code) = matched else { return };
        let mut list: Vec<BoundAction<'static>> = slots.iter().map(|(_, bound)| *bound).collect();
        promote_user_bound_frame_action(&mut list, frame, code);
        let originals: Vec<&'a Binding> = slots.iter().map(|&(slot, _)| ordered[slot]).collect();
        for ((slot, _), bound) in slots.iter().zip(&list) {
            if let Some(original) = originals.iter().find(|b| b.id == bound.action.name) {
                ordered[*slot] = original;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Preset;
    use super::*;

    #[test]
    fn a_key_that_delete_shares_with_a_later_named_global_action_deletes_first_as_the_name_order_of_kicad_has_it() {
        for preset in [Preset::Kelvin, Preset::KiCad] {
            let keymap = Keymap::new(preset);
            let event = crate::shell::test_keys::event_of(if cfg!(target_os = "macos") { "backspace" } else { "delete" });
            for (area, later) in [(Area::Board, "pcbnew.InteractiveSelection.unrouteSegment"), (Area::Schematic, "eeschema.InteractiveDrawingLineWireBus.undoLastSegment")] {
                let found: Vec<&str> = keymap.actions(&event, &Tx::default(), area).into_iter().map(|action| keymap.binding(action).id).collect();
                let at = |wanted: &str| found.iter().position(|&id| id == wanted);
                let delete = at("common.Interactive.delete").expect("the key deletes");
                assert!(at(later).is_none_or(|other| delete < other), "{preset:?} {area:?}: {found:?}");
                assert!(!cfg!(target_os = "macos") || at(later).is_some(), "on macOS both actions hold the key: {preset:?} {area:?}: {found:?}");
            }
        }
    }
}
