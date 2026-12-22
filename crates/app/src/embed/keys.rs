// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/backplane_embed.cpp (reserved chords).

use x11rb::connection::Connection;
use x11rb::errors::ReplyError;
use x11rb::protocol::xproto::ConnectionExt;
use x11rb::rust_connection::RustConnection;

const SHIFT: u16 = 1;
const CONTROL: u16 = 4;
const ALT: u16 = 8;
const META: u16 = 0x40;
const TAB: u32 = 0xff09;
const RETURN: u32 = 0xff0d;
const ESCAPE: u32 = 0xff1b;
const F1: u32 = 0xffbe;
pub const DEFAULT_RESERVED: [&str; 5] = ["Ctrl+K", "Ctrl+J", "Ctrl+Tab", "Ctrl+Shift+Tab", "Ctrl+`"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chord {
    pub keysym: u32,
    pub mask: u16,
    pub name: String,
}

impl Chord {
    pub fn parse(text: &str) -> Option<Chord> {
        let (modifiers, key) = match text.strip_suffix("++") {
            Some(modifiers) => (modifiers, "+"),
            None => text.rsplit_once('+').filter(|(_, key)| !key.is_empty()).unwrap_or(("", text)),
        };
        let mut mask = 0;
        for modifier in modifiers.split('+').filter(|part| !part.is_empty()) {
            mask |= match modifier.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "control" => CONTROL,
                "shift" => SHIFT,
                "alt" => ALT,
                "meta" | "super" | "cmd" | "win" => META,
                _ => return None,
            };
        }
        let (keysym, key) = named(key.trim())?;
        let parts = [(CONTROL, "Ctrl+"), (ALT, "Alt+"), (SHIFT, "Shift+"), (META, "Meta+")];
        let name = parts.iter().filter(|(bit, _)| mask & bit != 0).map(|(_, name)| *name).chain([key.as_str()]).collect();
        Some(Chord { keysym, mask, name })
    }
}

fn named(key: &str) -> Option<(u32, String)> {
    let mut letters = key.chars();
    if let (Some(letter), None) = (letters.next(), letters.next()) {
        return letter.is_ascii_graphic().then(|| (u32::from(letter.to_ascii_lowercase()), letter.to_ascii_uppercase().to_string()));
    }
    let lower = key.to_ascii_lowercase();
    Some(match lower.as_str() {
        "tab" => (TAB, "Tab".to_owned()),
        "enter" | "return" => (RETURN, "Return".to_owned()),
        "esc" | "escape" => (ESCAPE, "Esc".to_owned()),
        _ => {
            let number = lower.strip_prefix('f')?.parse::<u32>().ok().filter(|number| (1..=12).contains(number))?;
            (F1 + number - 1, format!("F{number}"))
        }
    })
}

pub fn keycodes(conn: &RustConnection) -> Result<Vec<(u8, u32)>, ReplyError> {
    let (low, high) = (conn.setup().min_keycode, conn.setup().max_keycode);
    let map = conn.get_keyboard_mapping(low, high - low + 1)?.reply()?;
    let first = map.keysyms.chunks(usize::from(map.keysyms_per_keycode)).map(|syms| syms.first().copied().unwrap_or(0));
    Ok((low..=high).zip(first).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chord_gives_the_keysym_and_mask_that_the_host_is_told() {
        let of = |text| Chord::parse(text).map(|chord| (chord.keysym, chord.mask, chord.name));
        assert_eq!(of("ctrl+shift+tab"), Some((TAB, 5, "Ctrl+Shift+Tab".to_owned())));
        assert_eq!(of("Ctrl+K"), Some((0x6b, 4, "Ctrl+K".to_owned())));
        assert_eq!(of("Ctrl+`"), Some((0x60, 4, "Ctrl+`".to_owned())));
        assert_eq!(of("Ctrl++"), Some((0x2b, 4, "Ctrl++".to_owned())));
        assert_eq!(of("Alt+F4"), Some((F1 + 3, 8, "Alt+F4".to_owned())));
        assert_eq!(of("Hyper+K"), None);
        assert_eq!(of("Ctrl+Nope"), None);
    }
}
