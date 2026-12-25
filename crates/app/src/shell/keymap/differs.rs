use kelvin_engine::action::find_action;
use rune::{Chord, KeyPlatform};

use super::{Keymap, kicad_chord};

pub(in crate::shell) const DIFFERENCES: &[(&str, &str)] = &[
    ("eeschema.EditorTool.showHierarchy", "Cmd+H hides the app on macOS."),
    ("common.Interactive.cycleArcEditMode", "Cmd+Space opens Spotlight."),
    ("pcbnew.InteractiveRouter.SwitchRounding45", "Cmd+W closes the project on macOS."),
    ("pcbnew.InteractiveMove.moveIndividually", "Cmd+M minimizes the window on macOS."),
    ("kicad.Control.pluginContentManager", "Cmd+M minimizes the window on macOS."),
    ("common.Control.zoomTool", "Cmd+F5 needs the Fn key and the system takes it; use the palette."),
    ("common.SuiteControl.listHotKeys", "Cmd+F1 needs the Fn key and the system takes it; use the palette."),
];

pub(in crate::shell) fn lacks_kicad_key(keymap: &Keymap, id: &str, platform: KeyPlatform) -> bool {
    let Some(action) = find_action(id) else { return false };
    let code = match platform {
        KeyPlatform::Mac => action.default_hotkey_mac.unwrap_or(action.default_hotkey),
        _ => action.default_hotkey,
    };
    let Some(want) = kicad_chord(code).and_then(|spec| spec.parse::<Chord>().ok()) else { return false };
    let mut held = keymap
        .binds
        .iter()
        .filter(|bind| bind.id == id)
        .flat_map(|bind| bind.keys.chords_on(platform).iter().copied())
        .chain(crate::simulator::keys::SIMULATOR_KEYS.iter().filter(|(sim, _, _)| *sim == id).filter_map(|(_, _, spec)| spec.parse::<Chord>().ok()));
    !held.any(|chord| chord.same_keys(&want, platform))
}
