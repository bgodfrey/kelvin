use kelvin_engine::action::hotkeys_basic::*;

pub fn kicad_chord(code: i32) -> Option<String> {
    if code <= 0 {
        return None;
    }
    let key = code & !MD_MODIFIER_MASK;
    let name = match key {
        WXK_BACK => "backspace".to_owned(),
        WXK_TAB => "tab".to_owned(),
        WXK_RETURN | WXK_NUMPAD_ENTER => "enter".to_owned(),
        WXK_ESCAPE => "escape".to_owned(),
        WXK_SPACE => "space".to_owned(),
        WXK_DELETE => "delete".to_owned(),
        WXK_END => "end".to_owned(),
        WXK_HOME => "home".to_owned(),
        WXK_LEFT => "left".to_owned(),
        WXK_UP => "up".to_owned(),
        WXK_RIGHT => "right".to_owned(),
        WXK_DOWN => "down".to_owned(),
        WXK_INSERT => "insert".to_owned(),
        WXK_PAGEUP => "pageup".to_owned(),
        WXK_PAGEDOWN => "pagedown".to_owned(),
        WXK_F1..=WXK_F24 => format!("f{}", key - WXK_F1 + 1),
        _ => match u8::try_from(key).ok().map(char::from)? {
            '+' => "plus".to_owned(),
            ',' => "comma".to_owned(),
            c if c.is_ascii_graphic() => c.to_ascii_lowercase().to_string(),
            _ => return None,
        },
    };
    let mut chord = String::new();
    for (bit, word) in [(MD_CTRL, "mod+"), (MD_ALT, "alt+"), (MD_SHIFT, "shift+")] {
        if code & bit != 0 {
            chord.push_str(word);
        }
    }
    chord.push_str(&name);
    Some(chord)
}
