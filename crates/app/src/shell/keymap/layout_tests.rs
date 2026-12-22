use kelvin_engine::action::hotkeys_basic::*;
use rune::{Chord, Key, KeyEvent, KeyPlatform, Mods, PhysicalKeyCode, Tx};

use super::super::editor::keycode_of_on;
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
fn a_symbol_hotkey_with_ctrl_or_alt_takes_the_shift_or_alt_gr_that_types_it() {
    let chord = |code: i32| Chord::parse(&kicad_chord(code).unwrap()).unwrap();
    let ctrl_less = chord(MD_CTRL + '<' as i32);
    let ctrl_shift = Mods { cmd: true, ctrl: true, shift: true, ..Mods::default() };
    let us = KeyEvent { key: Key::Command('<'), mods: ctrl_shift };
    assert!(ctrl_less.matches_key_on(&us, Some(','), None, KeyPlatform::Windows), "US Ctrl+Shift+comma types <");
    let german = KeyEvent { key: Key::Command('<'), mods: Mods { cmd: true, ctrl: true, ..Mods::default() } };
    assert!(ctrl_less.matches_key_on(&german, Some('<'), None, KeyPlatform::Windows), "German Ctrl+<");
    let russian = typed("Б", shift());
    assert!(chord('<' as i32).matches_key_on(&russian, Some('б'), Some(PhysicalKeyCode::Comma), KeyPlatform::Windows), "a Cyrillic layout keeps the key in its US place");
    assert!(!chord('*' as i32).matches_key_on(&typed("*", Mods { alt: true, shift: true, ..Mods::default() }), Some('8'), None, KeyPlatform::Windows), "Alt is not part of typing without Ctrl on Windows");
}

#[test]
fn letter_digit_and_function_chords_do_not_take_alt_gr_or_option() {
    let chord = |spec: &str| Chord::parse(spec).unwrap();
    assert!(chord("shift+3").matches_key_on(&typed("#", shift()), Some('3'), None, KeyPlatform::Windows));
    assert!(chord("alt+8").matches_key_on(&typed("•", option()), Some('8'), None, KeyPlatform::Mac));
    assert!(!chord("q").matches_key_on(&typed("@", alt_gr()), Some('q'), None, KeyPlatform::Windows));
    assert!(!chord("8").matches_key_on(&typed("8", option()), Some('8'), None, KeyPlatform::Mac));
}

#[test]
fn a_captured_symbol_is_stored_as_the_character_without_the_modifiers_that_typed_it() {
    let code = |c: &str, mods: Mods, platform| keycode_of_on(&typed(c, mods), platform);
    assert_eq!(code("*", shift(), KeyPlatform::Windows), Some('*' as i32));
    assert_eq!(code("{", alt_gr(), KeyPlatform::Windows), Some('{' as i32));
    assert_eq!(code("{", option(), KeyPlatform::Mac), Some('{' as i32));
    assert_eq!(code("-", option(), KeyPlatform::Windows), Some(MD_ALT + '-' as i32));
    assert_eq!(code("8", option(), KeyPlatform::Mac), Some(MD_ALT + '8' as i32));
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
