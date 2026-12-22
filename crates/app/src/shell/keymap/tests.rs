#[path = "manual.rs"]
mod manual;
#[path = "layout_tests.rs"]
mod layouts;
use super::platform::save_preset_in;
use super::*;
use kelvin_engine::action::{default_bindings, hotkeys_basic::*};
use rune::{KeyEvent, Tx};

#[test]
fn a_saved_kicad_choice_brings_the_users_keys_back_at_start() {
    let dir = crate::test_ref::scratch("keymap-at-start");
    let routes_on_q = |keymap: &Keymap| keymap.actions(&key_event("q"), &Tx::default(), Area::Board).contains(&Action::RouteSingleTrack);
    assert!(!routes_on_q(&Keymap::at_start(Some(&dir))), "nothing saved starts on the keys of Kelvin");
    std::fs::write(dir.join("user.hotkeys"), "pcbnew.InteractiveRouter.SingleTrack\tQ\t\n").unwrap();
    save_preset_in(&dir, Preset::KiCad);
    let start = Keymap::at_start(Some(&dir));
    assert_eq!(start.preset, Preset::KiCad);
    assert!(routes_on_q(&start), "the start reads the saved choice and then the user's hotkey file");
    save_preset_in(&dir, Preset::Kelvin);
    assert!(!routes_on_q(&Keymap::at_start(Some(&dir))));
}

#[test]
fn a_settings_folder_with_user_hotkeys_starts_in_kicad_keys_when_nothing_is_saved() {
    let dir = crate::test_ref::scratch("veteran-default");
    assert_eq!(Keymap::at_start(Some(&dir)).preset, Preset::Kelvin, "an empty folder starts on the keys of Kelvin");
    std::fs::write(dir.join("user.hotkeys"), "pcbnew.InteractiveRouter.SingleTrack\tQ\t\n").unwrap();
    assert_eq!(Keymap::at_start(Some(&dir)).preset, Preset::KiCad, "a folder with the user's KiCad hotkeys starts on KiCad keys");
    std::fs::write(dir.join("kelvin.json"), "{\"keymap\":{\"preset\":42}}").unwrap();
    assert_eq!(Keymap::at_start(Some(&dir)).preset, Preset::Kelvin, "a bad saved value starts on the keys of Kelvin");
    save_preset_in(&dir, Preset::Kelvin);
    assert_eq!(Keymap::at_start(Some(&dir)).preset, Preset::Kelvin, "a saved choice of Kelvin keys wins over the folder");
}

fn bound_chord(keymap: &Keymap, id: &str) -> Option<rune::Chord> {
    keymap.binds.iter().find(|bind| bind.id == id).unwrap().keys.chords_on(KeyPlatform::Windows).first().copied()
}

#[test]
fn the_via_keys_with_less_than_bind_in_the_kicad_preset() {
    let dir = crate::test_ref::scratch("less-than-via-keys");
    let keymap = Keymap::in_settings_dir(Preset::KiCad, Some(&dir));
    assert_eq!(bound_chord(&keymap, "pcbnew.InteractiveRouter.SelLayerAndPlaceVia"), rune::Chord::parse("<").ok());
    assert_eq!(bound_chord(&keymap, "pcbnew.InteractiveRouter.SelLayerAndPlaceBlindVia"), rune::Chord::parse("alt+<").ok());
    assert_eq!(bound_chord(&keymap, "pcbnew.InteractiveRouter.SettingsDialog"), rune::Chord::parse("mod+<").ok());
}

#[test]
fn a_user_key_on_a_shifted_symbol_is_kept() {
    let dir = crate::test_ref::scratch("user-shifted-symbol");
    std::fs::write(dir.join("user.hotkeys"), "common.Control.zoomRedraw\t?\t\n").unwrap();
    let keymap = Keymap::in_settings_dir(Preset::KiCad, Some(&dir));
    assert_eq!(bound_chord(&keymap, "common.Control.zoomRedraw"), rune::Chord::parse("?").ok());
}

#[test]
fn kicad_chord_converts_every_default_key_of_the_action_table() {
    let numpad = |code: i32| matches!(code & !MD_MODIFIER_MASK, WXK_NUMPAD0..=WXK_NUMPAD9 | WXK_NUMPAD_F1..=WXK_NUMPAD_F4 | WXK_NUMPAD_MULTIPLY | WXK_NUMPAD_ADD | WXK_NUMPAD_SEPARATOR | WXK_NUMPAD_SUBTRACT | WXK_NUMPAD_DIVIDE);
    for action in kelvin_engine::action::table::ACTIONS {
        for code in [action.default_hotkey, action.default_hotkey_mac.unwrap_or(0), action.default_hotkey_alt] {
            assert!(code == 0 || numpad(code) || kicad_chord(code).is_some(), "{} has key code {}", action.name, code);
        }
    }
    for bound in default_bindings() {
        for code in [bound.hot_key, bound.hot_key_alt] {
            assert!(code == 0 || numpad(code) || kicad_chord(code).is_some(), "{} has key code {}", bound.action.name, code);
        }
    }
}

#[test]
fn kicad_key_codes_become_chords() {
    assert_eq!(kicad_chord(MD_CTRL + 'Z' as i32).as_deref(), Some("mod+z"));
    assert_eq!(kicad_chord(MD_ALT + WXK_LEFT).as_deref(), Some("alt+left"));
    assert_eq!(kicad_chord(WXK_F1).as_deref(), Some("f1"));
    assert_eq!(kicad_chord('}' as i32).as_deref(), Some("}"));
    assert_eq!(kicad_chord('`' as i32).as_deref(), Some("`"));
    assert_eq!(kicad_chord(0), None);
}

fn mac_chords(keymap: &Keymap, id: &str) -> Vec<rune::Chord> {
    keymap.binds.iter().filter(|bind| bind.id == id).flat_map(|bind| bind.keys.chords_on(KeyPlatform::Mac).iter().copied()).collect()
}

#[test]
fn a_kicad_veteran_key_works_in_kelvin_keys() {
    let keymap = Keymap::with_hotkeys(Preset::Kelvin, None);
    let added: &[(&str, &str)] = &[
        ("common.Control.zoomFitScreen", "mod+0"),
        ("common.Control.zoomIn", "mod+plus"),
        ("common.Control.zoomRedraw", "mod+r"),
        ("pcbnew.InteractiveDrawing.incWidth", "mod+plus"),
        ("pcbnew.InteractiveDrawing.decWidth", "mod+minus"),
        ("eeschema.InteractiveEdit.repeatDrawItem", "f1"),
        ("pcbnew.PointEditor.addCorner", "f1"),
        ("kicad.Control.viewGerbers", "mod+g"),
    ];
    for (id, spec) in added {
        let want = spec.parse::<rune::Chord>().unwrap();
        assert!(mac_chords(&keymap, id).contains(&want), "{id} lacks {spec} on the Mac");
    }
    let kept: &[(&str, &str)] = &[
        ("common.Control.zoomFitScreen", "shift+1"),
        ("common.Control.zoomIn", "mod+equal"),
        ("common.Control.zoomRedraw", "f5"),
        ("pcbnew.InteractiveDrawing.incWidth", "bracketright"),
        ("pcbnew.InteractiveDrawing.decWidth", "bracketleft"),
        ("kicad.Control.viewGerbers", "mod+3"),
    ];
    for (id, spec) in kept {
        let want = spec.parse::<rune::Chord>().unwrap();
        assert!(mac_chords(&keymap, id).contains(&want), "{id} lost its Kelvin key {spec}");
    }
    let repeat = keymap.binds.iter().find(|bind| bind.id == "eeschema.InteractiveEdit.repeatDrawItem").unwrap();
    assert!(repeat.keys.chords_on(KeyPlatform::Windows).contains(&"insert".parse().unwrap()), "Insert stays off the Mac");
    assert!(mac_chords(&keymap, "common.Control.showContextMenu").is_empty(), "the menu key is unbound on the Mac");
}

#[test]
fn no_default_key_on_a_macbook_needs_insert_or_menu() {
    use rune::ChordKey;
    for (preset, keymap) in [
        (Preset::Kelvin, Keymap::with_hotkeys(Preset::Kelvin, None)),
        (Preset::KiCad, Keymap::with_hotkeys(Preset::KiCad, Some(kicad_hotkeys_of(default_bindings())))),
    ] {
        for bind in &keymap.binds {
            for chord in bind.keys.chords_on(KeyPlatform::Mac) {
                assert!(!matches!(chord.key(), ChordKey::Insert | ChordKey::ContextMenu), "{} holds {chord} on the Mac ({preset:?})", bind.name);
            }
        }
    }
}

fn key_event(chord: &str) -> KeyEvent {
    let mut mods = rune::Mods::default();
    let mut key = None;
    for part in chord.split('+') {
        match part {
            "mod" => (mods.cmd, mods.ctrl, mods.logo) = (true, !cfg!(target_os = "macos"), cfg!(target_os = "macos")),
            "alt" => mods.alt = true,
            "shift" => mods.shift = true,
            text => key = Some(rune::Key::Text(text.to_owned())),
        }
    }
    KeyEvent { key: key.expect("the chord names a key"), mods }
}

#[test]
fn a_frame_action_that_the_user_bound_to_a_key_goes_before_a_common_action_on_that_key() {
    let common = ROWS.iter().position(|row| row.1.starts_with("common.") && row.4 == Scope::Everywhere && find_action(row.1).is_some_and(|action| kicad_chord(action.get_default_hot_key()).is_some_and(|chord| chord.len() == 1 || chord.starts_with("mod+") && chord.len() == 5))).expect("a common action with a key");
    let frame = ROWS.iter().rposition(|row| row.1.starts_with("pcbnew.") && row.4 == Scope::Everywhere && row.5.is_empty()).expect("a board action without a key");
    assert!(common < frame);
    let (common_id, frame_id) = (ROWS[common].1, ROWS[frame].1);
    let key = find_action(common_id).unwrap().get_default_hot_key();
    let chord = kicad_chord(key).expect("the key of the common action has a chord");
    let mut bound = default_bindings();
    bound.iter_mut().find(|bound| bound.action.name == frame_id).unwrap().set_hot_key(key, 0);
    let keymap = Keymap::with_hotkeys(Preset::KiCad, Some(kicad_hotkeys_of(bound)));
    let ids = |keymap: &Keymap| -> Vec<&'static str> { keymap.actions(&key_event(&chord), &Tx::default(), Area::Board).into_iter().map(|action| keymap.binding(action).id).collect() };
    assert_eq!(ids(&keymap).first(), Some(&frame_id), "the user bound board action comes first: {:?}", ids(&keymap));
    let stock = Keymap::with_hotkeys(Preset::KiCad, Some(kicad_hotkeys_of(default_bindings())));
    assert_eq!(ids(&stock).first(), Some(&common_id), "without the user binding the common action keeps its place");
}


#[test]
fn no_key_in_either_preset_is_reserved_on_mac() {
    for (preset, keymap) in [
        (Preset::Kelvin, Keymap::with_hotkeys(Preset::Kelvin, None)),
        (Preset::KiCad, Keymap::with_hotkeys(Preset::KiCad, Some(kicad_hotkeys_of(default_bindings())))),
    ] {
        for bind in &keymap.binds {
            for chord in bind.keys.chords_on(KeyPlatform::Mac) {
                let spec = chord.to_string();
                if !MAC_RESERVED.contains(&spec.as_str()) {
                    continue;
                }
                let allowed = (bind.action == Action::CloseProject && spec == "mod+w")
                    || (bind.action == Action::OpenPreferences && spec == "mod+comma");
                assert!(allowed, "{} holds {spec} on the Mac ({preset:?})", bind.name);
            }
        }
        let specs = |action: Action| {
            keymap
                .binding(action)
                .keys
                .chords_on(KeyPlatform::Mac)
                .iter()
                .map(|chord| chord.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(specs(Action::CloseProject), ["mod+w"], "{preset:?}");
        assert_eq!(specs(Action::OpenPreferences), ["mod+comma"], "{preset:?}");
    }
}

#[test]
fn no_two_rows_of_one_view_share_a_key() {
    use kelvin_engine::action::ActionScope;
    const DOUBLE_BOUND: &[&[&str]] = &[
        &["pcbnew.InteractiveDrawing.incWidth", "pcbnew.Control.changeTrackLayerNext"],
        &["pcbnew.InteractiveDrawing.decWidth", "pcbnew.Control.changeTrackLayerPrev"],
        &["pcbnew.Control.layerToggle", "pcbnew.InteractiveRouter.PlaceVia"],
        &["pcbnew.InteractiveRouter.ContinueFromEnd", "pcbnew.PadTool.explodePad", "pcbnew.PadTool.recombinePad", "pcbnew.EditorControl.EditFpInFpEditor", "pcbnew.TableEditor.editTable"],
        &["pcbnew.InteractiveEdit.flip", "pcbnew.InteractiveRouter.AttemptFinish"],
        &["pcbnew.InteractiveEdit.rotateCw", "pcbnew.InteractiveRouter.CycleRouterMode"],
        &["common.Control.saveAs", "eeschema.Simulation.saveWorkbookAs"],
        &["common.Control.new", "pcbnew.ModuleEditor.newFootprint", "eeschema.Simulation.newAnalysisTab"],
        &["pcbnew.InteractiveSelection.unrouteSegment", "pcbnew.InteractiveRouter.UndoLastSegment", "pcbnew.InteractiveDrawing.deleteLastPoint"],
        &["pcbnew.LengthTuner.Settings", "common.Control.libraryTreeSearch"],
    ];
    for preset in [Preset::Kelvin, Preset::KiCad] {
        let keymap = Keymap::new(preset);
        for platform in [KeyPlatform::Windows, KeyPlatform::Mac] {
            for area in [Area::Board, Area::Schematic, Area::Symbol, Area::Manager, Area::Gerber, Area::DrawingSheet, Area::Viewer3d] {
                let shown: Vec<&Binding> = keymap.binds.iter().filter(|b| b.scope.applies(area)).collect();
                for (i, a) in shown.iter().enumerate() {
                    for b in &shown[i + 1..] {
                        let tool = |x: &Binding| ROWS.iter().find(|r| r.0 == x.action).and_then(|r| find_action(r.1)).map(|k| (k.scope, k.get_tool_name()));
                        if let (Some((ActionScope::Context, ta)), Some((ActionScope::Context, tb))) = (tool(a), tool(b))
                            && ta != tb
                        {
                            continue;
                        }
                        if DOUBLE_BOUND.iter().any(|pair| pair.contains(&a.id) && pair.contains(&b.id)) {
                            continue;
                        }
                        if (a.scope == Scope::Everywhere) != (b.scope == Scope::Everywhere) {
                            continue;
                        }
                        for chord in a.keys.chords_on(platform) {
                            let clash = b.keys.chords_on(platform).iter().any(|other| other.to_string() == chord.to_string());
                            assert!(!clash, "{} and {} share {chord} ({preset:?}, {platform:?}, {area:?})", a.name, b.name);
                        }
                    }
                }
            }
        }
    }
}
