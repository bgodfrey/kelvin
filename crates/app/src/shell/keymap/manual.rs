use std::fmt::Write;
use std::path::PathBuf;

use kelvin_engine::action::find_action;
use rune::{Chord, KeyPlatform};

use crate::shell::keymap::differs::lacks_kicad_key;
use crate::shell::keymap::{Keymap, Preset, Scope, kicad_chord, sets};

const START: &str = "<!-- shortcuts:start -->";
const END: &str = "<!-- shortcuts:end -->";

const SCOPES: &[(Scope, &str)] = &[
    (Scope::Everywhere, "Everywhere"),
    (Scope::Design, "Board and schematic editors"),
    (Scope::Board, "Board editor"),
    (Scope::BoardOrGerber, "Board editor and Gerber viewer"),
    (Scope::Schematic, "Schematic and symbol editor"),
    (Scope::Sheet, "Schematic editor only"),
    (Scope::Symbol, "Symbol editor only"),
    (Scope::Gerber, "Gerber viewer"),
    (Scope::DrawingSheet, "Drawing sheet editor"),
    (Scope::Manager, "Project manager"),
    (Scope::Viewer3d, "3D viewer"),
];

fn code_span(text: &str) -> String {
    if text.contains('`') { format!("`` {text} ``") } else { format!("`{text}`") }
}

fn labels(chords: &[Chord], platform: KeyPlatform) -> String {
    chords.iter().map(|chord| code_span(&chord.label_on(platform))).collect::<Vec<_>>().join(" or ")
}

fn kicad_key(id: &str, platform: KeyPlatform) -> Option<Chord> {
    let action = find_action(id)?;
    let code = if platform == KeyPlatform::Mac { action.default_hotkey_mac.unwrap_or(action.default_hotkey) } else { action.default_hotkey };
    kicad_chord(code)?.parse().ok()
}

fn tables() -> String {
    let keymap = Keymap::with_hotkeys(Preset::Kelvin, None);
    let (windows, mac) = (KeyPlatform::Windows, KeyPlatform::Mac);
    let mut out = String::new();
    for (scope, title) in SCOPES {
        let rows: Vec<String> = keymap
            .binds
            .iter()
            .filter(|bind| bind.scope == *scope)
            .filter(|bind| !bind.keys.chords_on(windows).is_empty() || !bind.keys.chords_on(mac).is_empty())
            .map(|bind| {
                let name = if bind.name.is_empty() { bind.id } else { bind.name.as_str() };
                let (win, mac_keys) = (labels(bind.keys.chords_on(windows), windows), labels(bind.keys.chords_on(mac), mac));
                format!("| {} | {} | {} |\n", name.replace('|', "\\|"), if win.is_empty() { "none" } else { &win }, if mac_keys.is_empty() { "none" } else { &mac_keys })
            })
            .collect();
        if rows.is_empty() {
            continue;
        }
        let _ = write!(out, "## {title}\n\n| Action | Windows and Linux | macOS |\n| --- | --- | --- |\n{}\n", rows.concat());
    }
    let mut seen = std::collections::HashSet::new();
    let differing: Vec<String> = keymap
        .binds
        .iter()
        .filter(|bind| seen.insert(bind.id) && lacks_kicad_key(&keymap, bind.id, windows))
        .filter_map(|bind| {
            let kicad = kicad_key(bind.id, windows)?;
            let name = if bind.name.is_empty() { bind.id } else { bind.name.as_str() };
            let own: Vec<Chord> = keymap.binds.iter().filter(|other| other.id == bind.id).flat_map(|other| other.keys.chords_on(windows).iter().copied()).collect();
            let own = if own.is_empty() { "none".to_owned() } else { labels(&own, windows) };
            Some(format!("| {} | {} | {} |\n", name.replace('|', "\\|"), code_span(&kicad.label_on(windows)), own))
        })
        .collect();
    let _ = write!(out, "## Where Kelvin keys differ from KiCad 10 keys\n\n| Action | KiCad 10 | Kelvin |\n| --- | --- | --- |\n{}", differing.concat());
    for (preset, title) in [(Preset::Altium, "Altium keys"), (Preset::Eagle, "Eagle keys")] {
        let _ = write!(out, "\n## {title}\n\nOnly the keys that differ from the Kelvin keys are listed. A comma means one key, then the next.\n\n| Action | Windows and Linux | macOS |\n| --- | --- | --- |\n{}", set_rows(preset));
    }
    out
}

fn set_rows(preset: Preset) -> String {
    let keymap = Keymap::with_hotkeys(preset, None);
    let mut seen = std::collections::HashSet::new();
    let mut rows: Vec<String> = keymap
        .set_ids()
        .into_iter()
        .filter(|id| seen.insert(*id))
        .map(|id| {
            let bind = keymap.binds.iter().rev().find(|bind| bind.id == id).expect("a set names a command Kelvin has");
            let of = |platform| {
                let single = bind.keys.chords_on(platform).iter().map(|chord| code_span(&chord.label_on(platform)));
                let double = bind.seq.iter().map(|&two| code_span(&sets::label(two, platform)));
                single.chain(double).collect::<Vec<_>>().join(" or ")
            };
            let name = if bind.name.is_empty() { id } else { bind.name.as_str() };
            format!("| {} | {} | {} |\n", name.replace('|', "\\|"), of(KeyPlatform::Windows), of(KeyPlatform::Mac))
        })
        .collect();
    let mut listed = std::collections::HashSet::new();
    rows.retain(|row| listed.insert(row.clone()));
    rows.concat()
}

fn manual_file() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/manual/keyboard-shortcuts.md")
}

#[test]
fn the_manual_shortcut_tables_list_exactly_the_keys_the_keymap_binds() {
    let generated = tables();
    let path = manual_file();
    let text = std::fs::read_to_string(&path).expect("docs/manual/keyboard-shortcuts.md");
    let (from, to) = (text.find(START).expect("start marker") + START.len(), text.find(END).expect("end marker"));
    if std::env::var_os("KELVIN_WRITE_MANUAL").is_some() {
        std::fs::write(&path, format!("{}\n\n{}\n{}", &text[..from], generated.trim_end(), &text[to..])).unwrap();
        return;
    }
    assert_eq!(text[from..to].trim(), generated.trim(), "docs/manual/keyboard-shortcuts.md is out of date: run this test with KELVIN_WRITE_MANUAL=1");
}
