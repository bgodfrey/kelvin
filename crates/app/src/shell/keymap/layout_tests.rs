use rune::{Chord, Key, KeyEvent, KeyPlatform, Mods, Tx};

use super::super::{Action, Area, Keymap, Preset, kicad_chord};

const SYMBOLS: &str = "+-=*(){}<>/?~`@#$|\\'\"_:;!%^&";

fn typed(c: &str, mods: Mods) -> KeyEvent {
    KeyEvent { key: Key::Text(c.into()), mods }
}

fn none() -> Mods {
    Mods::default()
}

fn shift() -> Mods {
    Mods { shift: true, ..Mods::default() }
}

fn alt_gr() -> Mods {
    Mods { cmd: true, ctrl: true, alt: true, ..Mods::default() }
}

fn option() -> Mods {
    Mods { alt: true, ..Mods::default() }
}

#[test]
fn a_symbol_hotkey_follows_the_character_that_each_layout_types() {
    use KeyPlatform::{Linux, Mac, Windows};
    let rows: &[(&str, KeyPlatform, &str, char, Mods)] = &[
        ("US shift+8", Windows, "*", '8', shift()),
        ("US shift+9", Windows, "(", '9', shift()),
        ("US shift+comma", Windows, "<", ',', shift()),
        ("US shift+[", Windows, "{", '[', shift()),
        ("US shift+`", Mac, "~", '`', shift()),
        ("US shift+2", Mac, "@", '2', shift()),
        ("US shift+=", Windows, "+", '=', shift()),
        ("US slash", Windows, "/", '/', none()),
        ("Swiss shift+3", Windows, "*", '3', shift()),
        ("Swiss shift+8", Windows, "(", '8', shift()),
        ("Swiss shift+1", Windows, "+", '1', shift()),
        ("Swiss shift+7", Mac, "/", '7', shift()),
        ("Swiss AltGr+2", Windows, "@", '2', alt_gr()),
        ("Swiss AltGr+ä", Windows, "{", 'ä', alt_gr()),
        ("Swiss AltGr+$", Windows, "}", '$', alt_gr()),
        ("Swiss AltGr+2", Linux, "@", '2', none()),
        ("Swiss Mac option+8", Mac, "{", '8', option()),
        ("Swiss Mac option+g", Mac, "@", 'g', option()),
        ("Swiss <", Windows, "<", '<', none()),
        ("Swiss shift+<", Windows, ">", '<', shift()),
        ("German shift++", Windows, "*", '+', shift()),
        ("German +", Windows, "+", '+', none()),
        ("German shift+8", Windows, "(", '8', shift()),
        ("German shift+7", Windows, "/", '7', shift()),
        ("German AltGr+7", Windows, "{", '7', alt_gr()),
        ("German AltGr+0", Windows, "}", '0', alt_gr()),
        ("German AltGr+q", Windows, "@", 'q', alt_gr()),
        ("German AltGr++", Windows, "~", '+', alt_gr()),
        ("German Mac option+8", Mac, "{", '8', option()),
        ("German Mac option+l", Mac, "@", 'l', option()),
        ("French *", Windows, "*", '*', none()),
        ("French (", Windows, "(", '(', none()),
        ("French <", Windows, "<", '<', none()),
        ("French shift+<", Windows, ">", '<', shift()),
        ("French shift+:", Windows, "/", ':', shift()),
        ("French shift+=", Windows, "+", '=', shift()),
        ("French AltGr+4", Windows, "{", '\'', alt_gr()),
        ("French AltGr+0", Windows, "@", 'à', alt_gr()),
        ("French Mac option+5", Mac, "{", '(', option()),
    ];
    for &(name, platform, character, base, mods) in rows {
        let event = typed(character, mods);
        for symbol in SYMBOLS.chars() {
            let chord = Chord::parse(&kicad_chord(symbol as i32).unwrap()).unwrap();
            let matched = chord.matches_key_on(&event, Some(base), None, platform);
            assert_eq!(matched, symbol.to_string() == character, "{name} on {platform:?} types {character}: chord {symbol}");
        }
    }
}

#[test]
fn an_imported_star_key_switches_the_layer_on_a_swiss_keyboard_and_not_on_shift_8() {
    let dir = crate::test_ref::scratch("star-hotkey");
    std::fs::write(dir.join("user.hotkeys"), "pcbnew.Control.layerNext\t+\t*\n").unwrap();
    let keymap = Keymap::in_settings_dir(Preset::KiCad, Some(&dir));
    let next_layer = keymap.binding(Action::LayerNext).keys.chords_on(KeyPlatform::current()).to_vec();
    assert_eq!(next_layer.last().map(|c| c.label_on(KeyPlatform::Windows)).as_deref(), Some("*"));
    let pressed = |c: &str, base| next_layer.iter().any(|chord| chord.matches_key_on(&typed(c, shift()), Some(base), None, KeyPlatform::Windows));
    assert!(pressed("*", '3'), "Swiss German Shift+3");
    assert!(!pressed("(", '8'), "Swiss German Shift+8");
    assert!(keymap.actions(&typed("*", shift()), &Tx::default(), Area::Board).contains(&Action::LayerNext));
    let mut editor = super::super::editor::Editor::new();
    editor.import(&dir.join("user.hotkeys"));
    let written = dir.join("written.hotkeys");
    editor.write(&written).unwrap();
    assert!(std::fs::read_to_string(&written).unwrap().contains("pcbnew.Control.layerNext\t+\t*\n"), "KiCad's file keeps the character");
    std::fs::remove_dir_all(&dir).unwrap();
}
