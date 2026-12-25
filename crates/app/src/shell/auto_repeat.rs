// Port of KiCad 10.0.8 common/tool/tool_dispatcher.cpp (TOOL_DISPATCHER::isStaleAutoRepeat, and the reset of m_lastKeyCode at the start of DispatchWxEvent): the state of the key comes from the operating system, as wxGetKeyState does.

use kelvin_engine::action::tool_dispatcher::{LastKey, should_drop_auto_repeat};
use rune::Key;

const MAX_MOUSE_BUTTON: i32 = 0x04;

pub struct AutoRepeat {
    last: LastKey,
    down: fn(i32) -> Option<bool>,
}

impl Default for AutoRepeat {
    fn default() -> AutoRepeat {
        AutoRepeat { last: LastKey::default(), down: if cfg!(test) { |_| None } else { os_key_is_down } }
    }
}

fn virtual_key(key: &Key) -> Option<i32> {
    let alphanumeric = |c: char| c.is_ascii_alphanumeric().then(|| c.to_ascii_uppercase() as i32);
    match key {
        Key::Command(c) => alphanumeric(*c),
        Key::Text(text) => match (text.chars().next(), text.chars().nth(1)) {
            (Some(c), None) => alphanumeric(c),
            _ => None,
        },
        Key::Function(n @ 1..=24) => Some(0x6F + i32::from(*n)),
        Key::Enter => Some(0x0D),
        Key::Backspace => Some(0x08),
        Key::Tab => Some(0x09),
        Key::PageUp => Some(0x21),
        Key::PageDown => Some(0x22),
        Key::End => Some(0x23),
        Key::Home => Some(0x24),
        Key::Left => Some(0x25),
        Key::Up => Some(0x26),
        Key::Right => Some(0x27),
        Key::Down => Some(0x28),
        Key::Insert => Some(0x2D),
        Key::Delete => Some(0x2E),
        _ => None,
    }
}

#[cfg(windows)]
fn os_key_is_down(code: i32) -> Option<bool> {
    let state = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(code) };
    Some(state as u16 & 0x8000 != 0)
}

#[cfg(not(windows))]
fn os_key_is_down(_: i32) -> Option<bool> {
    None
}

impl AutoRepeat {
    pub fn released(&mut self) {
        if self.last.key_code > MAX_MOUSE_BUTTON && (self.down)(self.last.key_code) == Some(false) {
            self.last.key_code = 0;
        }
    }

    pub fn stale(&mut self, key: &Key, now_ms: i64) -> bool {
        let Some(code) = virtual_key(key) else { return false };
        let Some(down) = (self.down)(code) else { return false };
        should_drop_auto_repeat(code, now_ms, down, &mut self.last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(down: bool) -> AutoRepeat {
        AutoRepeat { last: LastKey::default(), down: if down { |_| Some(true) } else { |_| Some(false) } }
    }

    #[test]
    fn auto_repeat_cases() {
        let cases: &[(&str, fn())] = &[
            ("a_repeat_of_a_key_that_the_system_reports_released_is_dropped_and_a_held_one_runs", || {
        let r = Key::Text("r".to_owned());
        let mut released = probe(false);
        assert!(!released.stale(&r, 1000), "the first press runs");
        assert!(released.stale(&r, 1030), "a backlogged repeat after the release is dropped");
        assert!(!released.stale(&r, 1030 + 251), "after the window a press runs");
        let mut held = probe(true);
        assert!(!held.stale(&r, 1000) && !held.stale(&r, 1030) && !held.stale(&r, 1060), "a held key repeats");
        let mut cannot_tell = AutoRepeat { last: LastKey::default(), down: |_| None };
        assert!(!cannot_tell.stale(&r, 1000) && !cannot_tell.stale(&r, 1030), "a system that cannot report a key keeps every press");
    }),
            ("the_last_key_is_forgotten_when_the_system_reports_it_released", || {
        let mut state = probe(false);
        state.stale(&Key::Function(5), 1000);
        assert_eq!(state.last.key_code, 0x74);
        state.released();
        assert_eq!(state.last.key_code, 0);
        assert!(!state.stale(&Key::Function(5), 1010), "the next press is a first press");
    }),
            ("the_key_path_swallows_a_repeat_of_a_key_that_is_released_between_the_reset_and_the_check", || {
        use crate::shell::{State, View, on_key};
        let mut s = State::blank();
        s.set_view(View::Board);
        static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        s.auto_repeat = Box::new(AutoRepeat { last: LastKey::default(), down: |_| Some(CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2) });
        let press = rune::KeyEvent { key: Key::Text("j".to_owned()), mods: rune::Mods::default() };
        let mut tx = rune::Tx::default();
        assert!(!on_key(&mut s, &press, &mut tx), "the first press reaches the key map, which has no action for it");
        assert!(on_key(&mut s, &press, &mut tx), "the repeat of the key that is down at the reset and up at the check is swallowed");
    }),
        ];
        crate::test_cases::run_cases(cases);
    }


    #[cfg(windows)]
    #[test]
    #[ignore = "release: holds and releases the key F24 on the desktop of the user with SendInput (no program uses F24): run C:/kelvin-build/run-interactive-tests.cmd one interactive_the_key_state_of_windows"]
    fn interactive_the_key_state_of_windows_keeps_a_held_key_repeating_and_drops_a_repeat_after_the_release() {
        use crate::shell::send_input::{key_down, key_up};
        use std::time::Duration;
        use windows::Win32::UI::Input::KeyboardAndMouse::VK_F24;
        let mut real = AutoRepeat { last: LastKey::default(), down: os_key_is_down };
        let f24 = Key::Function(24);
        assert_eq!(os_key_is_down(0x87), Some(false), "the key is up before the test");
        key_down(VK_F24);
        std::thread::sleep(Duration::from_millis(40));
        assert_eq!(os_key_is_down(0x87), Some(true), "the system reports the held key");
        assert!(!real.stale(&f24, 1000), "the first press runs");
        assert!(!real.stale(&f24, 1030), "a repeat of a held key runs");
        key_up(VK_F24);
        std::thread::sleep(Duration::from_millis(40));
        assert_eq!(os_key_is_down(0x87), Some(false), "the system reports the released key");
        assert!(real.stale(&f24, 1060), "a repeat that arrives after the release is dropped");
        real.released();
        assert!(!real.stale(&f24, 1070), "after the reset the next press is a first press");
    }
}
