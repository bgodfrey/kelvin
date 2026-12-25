// Port of KiCad 10.0.8 common/hotkeys_basic.cpp and include/hotkeys_basic.h.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use super::tool_action::BoundAction;

pub const MD_SHIFT: i32 = 0x1000;
pub const MD_CTRL: i32 = 0x2000;
pub const MD_ALT: i32 = 0x4000;
pub const MD_SUPER: i32 = 0x8000;
pub const MD_META: i32 = 0x10000;
pub const MD_ALTGR: i32 = 0x20000;
pub const MD_MODIFIER_MASK: i32 = MD_SHIFT | MD_CTRL | MD_ALT | MD_SUPER | MD_META | MD_ALTGR;

pub const PSEUDO_WXK_CLICK: i32 = 400;
pub const PSEUDO_WXK_DBLCLICK: i32 = 401;
pub const PSEUDO_WXK_WHEEL: i32 = 402;

pub const KEY_NON_FOUND: i32 = -1;

macro_rules! wxk_table {
    ($($name:ident = $value:expr),* $(,)?) => {
        $(pub const $name: i32 = $value;)*
        pub const WXK_NAMES: &[(&str, i32)] = &[$((stringify!($name), $name)),*];
    };
}

wxk_table! {
    WXK_BACK = 8,
    WXK_TAB = 9,
    WXK_RETURN = 13,
    WXK_ESCAPE = 27,
    WXK_SPACE = 32,
    WXK_DELETE = 127,
    WXK_SHIFT = 306,
    WXK_ALT = 307,
    WXK_CONTROL = 308,
    WXK_END = 312,
    WXK_HOME = 313,
    WXK_LEFT = 314,
    WXK_UP = 315,
    WXK_RIGHT = 316,
    WXK_DOWN = 317,
    WXK_INSERT = 322,
    WXK_NUMPAD0 = 324,
    WXK_NUMPAD1 = 325,
    WXK_NUMPAD2 = 326,
    WXK_NUMPAD3 = 327,
    WXK_NUMPAD4 = 328,
    WXK_NUMPAD5 = 329,
    WXK_NUMPAD6 = 330,
    WXK_NUMPAD7 = 331,
    WXK_NUMPAD8 = 332,
    WXK_NUMPAD9 = 333,
    WXK_F1 = 340,
    WXK_F2 = 341,
    WXK_F3 = 342,
    WXK_F4 = 343,
    WXK_F5 = 344,
    WXK_F6 = 345,
    WXK_F7 = 346,
    WXK_F8 = 347,
    WXK_F9 = 348,
    WXK_F10 = 349,
    WXK_F11 = 350,
    WXK_F12 = 351,
    WXK_F13 = 352,
    WXK_F14 = 353,
    WXK_F15 = 354,
    WXK_F16 = 355,
    WXK_F17 = 356,
    WXK_F18 = 357,
    WXK_F19 = 358,
    WXK_F20 = 359,
    WXK_F21 = 360,
    WXK_F22 = 361,
    WXK_F23 = 362,
    WXK_F24 = 363,
    WXK_PAGEUP = 366,
    WXK_PAGEDOWN = 367,
    WXK_NUMPAD_ENTER = 370,
    WXK_NUMPAD_F1 = 371,
    WXK_NUMPAD_F2 = 372,
    WXK_NUMPAD_F3 = 373,
    WXK_NUMPAD_F4 = 374,
    WXK_NUMPAD_MULTIPLY = 387,
    WXK_NUMPAD_ADD = 388,
    WXK_NUMPAD_SEPARATOR = 389,
    WXK_NUMPAD_SUBTRACT = 390,
    WXK_NUMPAD_DIVIDE = 392,
    WXK_WINDOWS_LEFT = 393,
    WXK_WINDOWS_RIGHT = 394,
}

pub const WXK_RAW_CONTROL: i32 = if cfg!(target_os = "macos") { 396 } else { WXK_CONTROL };

const HOTKEY_NAME_LIST: &[(&str, i32)] = &[
    ("F1", WXK_F1),
    ("F2", WXK_F2),
    ("F3", WXK_F3),
    ("F4", WXK_F4),
    ("F5", WXK_F5),
    ("F6", WXK_F6),
    ("F7", WXK_F7),
    ("F8", WXK_F8),
    ("F9", WXK_F9),
    ("F10", WXK_F10),
    ("F11", WXK_F11),
    ("F12", WXK_F12),
    ("F13", WXK_F13),
    ("F14", WXK_F14),
    ("F15", WXK_F15),
    ("F16", WXK_F16),
    ("F17", WXK_F17),
    ("F18", WXK_F18),
    ("F19", WXK_F19),
    ("F20", WXK_F20),
    ("F21", WXK_F21),
    ("F22", WXK_F22),
    ("F23", WXK_F23),
    ("F24", WXK_F24),
    ("Esc", WXK_ESCAPE),
    ("Del", WXK_DELETE),
    ("Tab", WXK_TAB),
    ("Back", WXK_BACK),
    ("Ins", WXK_INSERT),
    ("Home", WXK_HOME),
    ("End", WXK_END),
    ("PgUp", WXK_PAGEUP),
    ("PgDn", WXK_PAGEDOWN),
    ("Up", WXK_UP),
    ("Down", WXK_DOWN),
    ("Left", WXK_LEFT),
    ("Right", WXK_RIGHT),
    ("Return", WXK_RETURN),
    ("Space", WXK_SPACE),
    ("Num Pad 0", WXK_NUMPAD0),
    ("Num Pad 1", WXK_NUMPAD1),
    ("Num Pad 2", WXK_NUMPAD2),
    ("Num Pad 3", WXK_NUMPAD3),
    ("Num Pad 4", WXK_NUMPAD4),
    ("Num Pad 5", WXK_NUMPAD5),
    ("Num Pad 6", WXK_NUMPAD6),
    ("Num Pad 7", WXK_NUMPAD7),
    ("Num Pad 8", WXK_NUMPAD8),
    ("Num Pad 9", WXK_NUMPAD9),
    ("Num Pad +", WXK_NUMPAD_ADD),
    ("Num Pad -", WXK_NUMPAD_SUBTRACT),
    ("Num Pad *", WXK_NUMPAD_MULTIPLY),
    ("Num Pad /", WXK_NUMPAD_DIVIDE),
    ("Num Pad .", WXK_NUMPAD_SEPARATOR),
    ("Num Pad Enter", WXK_NUMPAD_ENTER),
    ("Num Pad F1", WXK_NUMPAD_F1),
    ("Num Pad F2", WXK_NUMPAD_F2),
    ("Num Pad F3", WXK_NUMPAD_F3),
    ("Num Pad F4", WXK_NUMPAD_F4),
    ("", 0),
    ("Click", PSEUDO_WXK_CLICK),
    ("DblClick", PSEUDO_WXK_DBLCLICK),
    ("Wheel", PSEUDO_WXK_WHEEL),
];

const MAC_CMD: bool = cfg!(target_os = "macos");
const MODIFIER_CTRL: &str = if MAC_CMD { "Cmd+" } else { "Ctrl+" };
const MODIFIER_ALT: &str = if MAC_CMD { "Option+" } else { "Alt+" };
const MODIFIER_CMD_MAC: &str = "Cmd+";
const MODIFIER_CTRL_BASE: &str = "Ctrl+";
const MODIFIER_SHIFT: &str = "Shift+";
const MODIFIER_META: &str = "Meta+";
const MODIFIER_WIN: &str = "Win+";
const MODIFIER_SUPER: &str = "Super+";
const MODIFIER_ALTGR: &str = "AltGr+";

pub type HotkeyMap = BTreeMap<String, (i32, i32)>;

fn before_first_plus(text: &str) -> String {
    text.split('+').next().unwrap_or("").to_string()
}

pub fn key_name_from_key_code(keycode: i32) -> String {
    key_name_from_key_code_found(keycode).0
}

pub fn key_name_from_key_code_found(mut keycode: i32) -> (String, bool) {
    if keycode == WXK_CONTROL {
        return (before_first_plus(MODIFIER_CTRL), false);
    } else if keycode == WXK_RAW_CONTROL {
        return (before_first_plus(MODIFIER_CTRL_BASE), false);
    } else if keycode == WXK_SHIFT {
        return (before_first_plus(MODIFIER_SHIFT), false);
    } else if keycode == WXK_ALT {
        return (before_first_plus(MODIFIER_ALT), false);
    } else if keycode == WXK_WINDOWS_LEFT || keycode == WXK_WINDOWS_RIGHT {
        return (before_first_plus(MODIFIER_WIN), false);
    }

    let mut modifier = String::new();

    if keycode & MD_CTRL != 0 {
        modifier.push_str(MODIFIER_CTRL);
    }
    if keycode & MD_ALT != 0 {
        modifier.push_str(MODIFIER_ALT);
    }
    if keycode & MD_SHIFT != 0 {
        modifier.push_str(MODIFIER_SHIFT);
    }
    if keycode & MD_META != 0 {
        modifier.push_str(MODIFIER_META);
    }
    if keycode & MD_SUPER != 0 {
        modifier.push_str(MODIFIER_WIN);
    }
    if keycode & MD_ALTGR != 0 {
        modifier.push_str(MODIFIER_ALTGR);
    }

    keycode &= !MD_MODIFIER_MASK;

    let mut found = false;
    let keyname = if keycode > ' ' as i32 && keycode < 0x7F {
        found = true;
        char::from(keycode as u8).to_string()
    } else if let Some((name, _)) = HOTKEY_NAME_LIST.iter().find(|(_, code)| *code == keycode) {
        found = true;
        name.to_string()
    } else {
        "<unknown>".to_string()
    };

    (modifier + &keyname, found)
}

pub fn key_code_from_key_name(keyname: &str) -> i32 {
    const PREFIXES: [(&str, i32); 8] = [
        (MODIFIER_CTRL_BASE, MD_CTRL),
        (MODIFIER_CMD_MAC, MD_CTRL),
        (MODIFIER_ALT, MD_ALT),
        (MODIFIER_SHIFT, MD_SHIFT),
        (MODIFIER_META, MD_META),
        (MODIFIER_WIN, MD_SUPER),
        (MODIFIER_SUPER, MD_SUPER),
        (MODIFIER_ALTGR, MD_ALTGR),
    ];

    let mut key = keyname;
    let mut modifier = 0;

    while let Some((prefix, flag)) = PREFIXES.iter().find(|(prefix, _)| key.starts_with(prefix)) {
        modifier |= flag;
        key = &key[prefix.len()..];
    }

    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next())
        && c > ' '
        && c < '\x7f'
    {
        return c as i32 + modifier;
    }

    HOTKEY_NAME_LIST
        .iter()
        .find(|(name, _)| key.eq_ignore_ascii_case(name))
        .map_or(KEY_NON_FOUND, |(_, code)| code + modifier)
}

struct Tokenizer<'a> {
    rest: &'a str,
    delimiters: &'a [char],
}

impl<'a> Tokenizer<'a> {
    fn new(text: &'a str, delimiters: &'a [char]) -> Self {
        Tokenizer { rest: text, delimiters }
    }

    fn has_more_tokens(&self) -> bool {
        self.rest.chars().any(|c| !self.delimiters.contains(&c))
    }

    fn get_next_token(&mut self) -> &'a str {
        loop {
            if self.rest.is_empty() {
                return "";
            }
            let (token, rest) = match self.rest.find(self.delimiters) {
                Some(position) => {
                    let delimiter_len = self.rest[position..].chars().next().map_or(0, char::len_utf8);
                    (&self.rest[..position], &self.rest[position + delimiter_len..])
                }
                None => (self.rest, ""),
            };
            self.rest = rest;
            if !token.is_empty() {
                return token;
            }
        }
    }
}

pub fn parse_hot_key_config(input: &str, hot_keys: &mut HotkeyMap) {
    let input = input.replace("\r\n", "\n");
    let mut file_tokenizer = Tokenizer::new(&input, &['\n']);

    while file_tokenizer.has_more_tokens() {
        let mut line_tokenizer = Tokenizer::new(file_tokenizer.get_next_token(), &['\t']);

        let cmd_name = line_tokenizer.get_next_token();
        let primary = line_tokenizer.get_next_token();
        let secondary = line_tokenizer.get_next_token();

        if !cmd_name.is_empty() {
            hot_keys.insert(
                cmd_name.to_string(),
                (key_code_from_key_name(primary), key_code_from_key_name(secondary)),
            );
        }
    }
}

pub fn format_hot_key_config(hot_keys: &HotkeyMap) -> String {
    let mut text = String::new();
    for (name, (primary, secondary)) in hot_keys {
        text.push_str(name);
        text.push('\t');
        text.push_str(&key_name_from_key_code(*primary));
        text.push('\t');
        text.push_str(&key_name_from_key_code(*secondary));
        text.push('\n');
    }
    text
}

pub fn read_hot_key_config(file_name: &Path, hot_keys: &mut HotkeyMap) {
    if let Ok(bytes) = fs::read(file_name) {
        parse_hot_key_config(&String::from_utf8_lossy(&bytes), hot_keys);
    }
}

pub fn read_hot_key_config_into_actions(file_name: &Path, actions: &mut [BoundAction]) {
    let mut hot_keys = HotkeyMap::new();
    read_hot_key_config(file_name, &mut hot_keys);

    for action in actions {
        if let Some(&(primary, secondary)) = hot_keys.get(action.action.name) {
            action.set_hot_key(primary, secondary);
        }
    }
}

pub fn write_hot_key_config(file_name: &Path, actions: &[BoundAction]) -> io::Result<()> {
    let mut hot_keys = HotkeyMap::new();
    read_hot_key_config(file_name, &mut hot_keys);

    for action in actions {
        hot_keys.insert(action.action.name.to_string(), (action.hot_key, action.hot_key_alt));
    }

    crate::atomic_file::write(file_name.as_ref(), format_hot_key_config(&hot_keys).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::table::ACTIONS;

    #[test]
    fn key_names() {
        assert_eq!(key_name_from_key_code(MD_CTRL + MD_SHIFT + 'S' as i32), format!("{MODIFIER_CTRL}Shift+S"));
        assert_eq!(key_name_from_key_code(MD_ALT + WXK_F3), format!("{MODIFIER_ALT}F3"));
        assert_eq!(key_name_from_key_code(WXK_SPACE), "Space");
        assert_eq!(key_name_from_key_code(MD_CTRL + 0x234), format!("{MODIFIER_CTRL}<unknown>"));
        assert_eq!(key_name_from_key_code(0), "");
        assert_eq!(key_code_from_key_name("ctrl+f1"), KEY_NON_FOUND);
        assert_eq!(key_code_from_key_name("Ctrl+pgup"), MD_CTRL + WXK_PAGEUP);
        assert_eq!(key_code_from_key_name("Cmd+Z"), MD_CTRL + 'Z' as i32);
        assert_eq!(key_code_from_key_name("Nothing"), KEY_NON_FOUND);
        assert_eq!(key_code_from_key_name(""), 0);
    }

    #[test]
    fn every_default_hotkey_survives_the_name_round_trip() {
        let mut checked = 0;
        for action in ACTIONS {
            let keys = [
                action.default_hotkey,
                action.default_hotkey_mac.unwrap_or(0),
                action.default_hotkey_alt,
            ];
            for key in keys.into_iter().filter(|key| *key != 0) {
                let (name, found) = key_name_from_key_code_found(key);
                assert!(found, "{}: {key}", action.name);
                assert_eq!(key_code_from_key_name(&name), key, "{}: {name}", action.name);
                checked += 1;
            }
        }
        assert!(checked > 250);
    }

    #[test]
    fn config_file_round_trip() {
        let mut hot_keys = HotkeyMap::new();
        hot_keys.insert("common.Interactive.undo".into(), (MD_CTRL + 'Z' as i32, 0));
        hot_keys.insert("pcbnew.Control.zoomInCenter".into(), (WXK_F1, MD_ALT + 'Q' as i32));
        hot_keys.insert("common.Control.unbound".into(), (0, 0));
        let text = format_hot_key_config(&hot_keys);
        assert_eq!(
            text,
            format!("common.Control.unbound\t\t\ncommon.Interactive.undo\t{MODIFIER_CTRL}Z\t\npcbnew.Control.zoomInCenter\tF1\t{MODIFIER_ALT}Q\n")
        );
        let mut read_back = HotkeyMap::new();
        parse_hot_key_config(&text, &mut read_back);
        assert_eq!(read_back, hot_keys);
    }

    #[test]
    fn hotkey_config_parse_cases() {
        let cases: [(&str, fn()); 2] = [("config_file_with_only_a_secondary_key_reads_it_as_primary", || {
                    let mut hot_keys = HotkeyMap::new();
                    hot_keys.insert("common.test".into(), (0, MD_ALT + 'X' as i32));
                    let mut read_back = HotkeyMap::new();
                    parse_hot_key_config(&format_hot_key_config(&hot_keys), &mut read_back);
                    assert_eq!(read_back["common.test"], (MD_ALT + 'X' as i32, 0));
                                        }),
            ("config_file_reads_windows_line_ends", || {
                    let mut hot_keys = HotkeyMap::new();
                    parse_hot_key_config("a.b\tF2\tShift+F2\r\n\r\nc.d\tCtrl+S\r\n", &mut hot_keys);
                    assert_eq!(hot_keys["a.b"], (WXK_F2, MD_SHIFT + WXK_F2));
                    assert_eq!(hot_keys["c.d"], (MD_CTRL + 'S' as i32, 0));
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
