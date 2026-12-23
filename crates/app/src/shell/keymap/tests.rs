#[path = "manual.rs"]
mod manual;
#[path = "layout_tests.rs"]
mod layouts;
use super::platform::save_preset_in;
use super::*;
use kelvin_engine::action::default_bindings;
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
fn a_user_key_on_a_shifted_symbol_is_kept() {
    let dir = crate::test_ref::scratch("user-shifted-symbol");
    std::fs::write(dir.join("user.hotkeys"), "common.Control.zoomRedraw\t?\t\n").unwrap();
    let keymap = Keymap::in_settings_dir(Preset::KiCad, Some(&dir));
    assert_eq!(bound_chord(&keymap, "common.Control.zoomRedraw"), rune::Chord::parse("?").ok());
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
