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
    zone_fill_toggle_regression();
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

fn zone_fill_toggle_regression() {
    use crate::shell::keymap::{Action, Area, Keymap, Preset, action_named, editor::Editor};
    use kelvin_engine::action::{default_bindings, hotkey_store::HotkeyStore};
    use kelvin_engine::action::hotkeys_basic::{MD_SHIFT, read_hot_key_config_into_actions};
    use kelvin_render::pcb::ZoneDisplayMode;

    let mut s = State::blank();
    s.set_view(View::Board);
    let id = "pcbnew.Control.zoneDisplayEnable";
    let target = target_of(&s, id).unwrap();
    assert_eq!(target, Target::Command(Action::ZoneFilled));
    for initial in [ZoneDisplayMode::ShowFilled, ZoneDisplayMode::ShowZoneOutline, ZoneDisplayMode::ShowFractureBorders, ZoneDisplayMode::ShowTriangulation] {
        s.appearance.zone_display = initial;
        let expected = if initial == ZoneDisplayMode::ShowFilled { ZoneDisplayMode::ShowZoneOutline } else { ZoneDisplayMode::ShowFilled };
        s.run(Action::ZoneFilled);
        assert_eq!(s.board_display_options().zone_display, expected);
        assert_eq!(s.board_display_checked(Action::ZoneFilled), Some(expected == ZoneDisplayMode::ShowFilled));
        s.run(Action::ZoneFilled);
        assert_eq!(s.board_display_options().zone_display, if expected == ZoneDisplayMode::ShowFilled { ZoneDisplayMode::ShowZoneOutline } else { ZoneDisplayMode::ShowFilled });
    }
    let entries = menu_entries(&s);
    assert_eq!(entries.iter().filter(|(_, name, _)| *name == id).count(), 1);
    let flyout: Vec<_> = crate::shell::board_strip::FLYOUT.iter().chain(crate::shell::board_strip::BOARD_FLYOUT.iter()).flat_map(|(_, names)| *names).copied().collect();
    assert_eq!(flyout.iter().filter(|&&name| name == id).count(), 1);
    for removed in ["pcbnew.Control.zoneDisplayDisable", "pcbnew.Control.zoneDisplayToggle"] {
        assert!(!entries.iter().any(|(_, name, _)| *name == removed));
        assert!(!flyout.contains(&removed));
        assert!(!s.keymap.binds.iter().any(|binding| binding.id == removed));
        assert_eq!(action_named(removed), Some(Action::ZoneFilled));
        assert_eq!(crate::shell::toolbar_config::action_of(&s, removed), Some(Action::ZoneFilled));
    }
    let commands = super::runnables(&s, |scope| scope.applies(Area::Board));
    assert_eq!(commands.iter().filter(|command| command.target == target).count(), 1);
    assert!(!commands.iter().any(|command| command.label == "Draw Zone Outlines" || command.label == "Toggle Zone Display"));

    let dir = crate::test_ref::scratch("issue-282-zone-hotkeys");
    let file = dir.join("user.hotkeys");
    for (saved, primary) in [(id, "Q"), ("pcbnew.Control.zoneDisplayDisable", "Q"), ("pcbnew.Control.zoneDisplayToggle", "Q"), ("pcbnew.Control.zoneDisplayDisable", "")] {
        let config = [id, "pcbnew.Control.zoneDisplayDisable", "pcbnew.Control.zoneDisplayToggle"].map(|name| {
            if name == saved { format!("{name}\t{primary}\tShift+Q\n") } else { format!("{name}\t\t\n") }
        }).join("");
        std::fs::write(&file, format!("{config}unknown.future.command\tF12\t\n")).unwrap();
        let original = Keymap::at_start(Some(&dir));
        let mut bound = default_bindings();
        read_hot_key_config_into_actions(&file, &mut bound);
        let mut editor = Editor {
            store: HotkeyStore::init(default_bindings(), false),
            filter: TextEdit::new(""),
            shown: Vec::new(),
            selected: None,
            capture: None,
            conflict: None,
            differs: false,
            notice: None,
            translations: kelvin_engine::i18n::Translations::english(),
            set: None,
        };
        editor.import(&file);
        let store = HotkeyStore::init(bound, false);
        let zone_entries: Vec<_> = store.get_sections().iter().flat_map(|section| &section.hot_keys).filter(|key| key.actions.iter().any(|&index| store.actions[index].action.name == id)).collect();
        assert_eq!(zone_entries.len(), 1);
        assert_eq!(zone_entries[0].actions.len(), 3);
        let expected_keys = if primary.is_empty() { (MD_SHIFT | 'Q' as i32, 0) } else { ('Q' as i32, MD_SHIFT | 'Q' as i32) };
        assert_eq!((zone_entries[0].edit_keycode, zone_entries[0].edit_keycode_alt), expected_keys);
        editor.store = store.clone();
        let row = store.get_sections().iter().enumerate().find_map(|(section, keys)| keys.hot_keys.iter().position(|key| key.actions == zone_entries[0].actions).map(|key| (section, key))).unwrap();
        for undo in [|editor: &mut Editor, row| editor.undo_changes(row), |editor: &mut Editor, _| editor.reset_all(false)] {
            undo(&mut editor, row);
            let kept = &editor.store.get_sections()[row.0].hot_keys[row.1];
            assert_eq!((kept.edit_keycode, kept.edit_keycode_alt), expected_keys, "undo keeps a key saved under an old name");
        }
        let imported: Vec<_> = editor.store.get_sections().iter().flat_map(|section| &section.hot_keys).filter(|key| key.actions.iter().any(|&index| editor.store.actions[index].action.name == id)).collect();
        assert_eq!(imported.len(), 1);
        assert_eq!((imported[0].edit_keycode, imported[0].edit_keycode_alt), (zone_entries[0].edit_keycode, zone_entries[0].edit_keycode_alt));
        editor.write(&file).unwrap();
        for keymap in [original, Keymap::at_start(Some(&dir))] {
            assert_eq!(keymap.preset, Preset::KiCad);
            let chords: &[&str] = if primary.is_empty() { &["shift+q"] } else { &["q", "shift+q"] };
            for chord in chords {
                let event = crate::shell::test_keys::event_of(chord);
                assert_eq!(keymap.actions(&event, &rune::Tx::default(), Area::Board).first(), Some(&Action::ZoneFilled));
            }
        }
        assert!(std::fs::read_to_string(&file).unwrap().contains("unknown.future.command\tF12"));
    }
    std::fs::remove_dir_all(dir).unwrap();
}
