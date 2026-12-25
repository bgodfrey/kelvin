use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, FindWindowW, GetWindowTextW, IsWindowVisible, PostMessageW, WM_CLOSE};
use windows::core::{BOOL, PCWSTR};

fn send(inputs: &[INPUT]) {
    let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    assert_eq!(sent as usize, inputs.len(), "SendInput was blocked: run this test on the desktop of the user");
}

fn keyboard(key: VIRTUAL_KEY, unit: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, wScan: unit, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

pub fn type_text(text: &str) {
    for unit in text.encode_utf16() {
        send(&[keyboard(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE), keyboard(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)]);
        std::thread::sleep(Duration::from_millis(4));
    }
}

pub fn key_down(key: VIRTUAL_KEY) {
    send(&[keyboard(key, 0, KEYBD_EVENT_FLAGS(0))]);
}

pub fn key_up(key: VIRTUAL_KEY) {
    send(&[keyboard(key, 0, KEYEVENTF_KEYUP)]);
}

pub fn key_press(key: VIRTUAL_KEY) {
    key_down(key);
    key_up(key);
}

pub fn wait_for_window(title: &str, seconds: u64) -> bool {
    let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(seconds) {
        if unsafe { FindWindowW(PCWSTR::null(), PCWSTR(wide.as_ptr())) }.is_ok() {
            std::thread::sleep(Duration::from_millis(400));
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

pub struct TopWindow {
    pub window: HWND,
    pub title: String,
    pub visible: bool,
}

pub fn top_windows() -> Vec<TopWindow> {
    unsafe extern "system" fn visit(window: HWND, parameter: LPARAM) -> BOOL {
        let found = unsafe { &mut *(parameter.0 as *mut Vec<TopWindow>) };
        let mut title = [0u16; 512];
        let title_length = unsafe { GetWindowTextW(window, &mut title) }.max(0) as usize;
        found.push(TopWindow {
            window,
            title: String::from_utf16_lossy(&title[..title_length]),
            visible: unsafe { IsWindowVisible(window) }.as_bool(),
        });
        BOOL(1)
    }
    let mut found = Vec::new();
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&mut found as *mut Vec<TopWindow> as isize)) };
    found
}

pub fn visible_titles_containing(fragment: &str) -> Vec<String> {
    top_windows().into_iter().filter(|top| top.visible && top.title.contains(fragment)).map(|top| top.title).collect()
}

pub fn wait_for_title_containing(fragment: &str, seconds: u64) -> Option<String> {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(seconds) {
        if let Some(title) = visible_titles_containing(fragment).into_iter().next() {
            std::thread::sleep(Duration::from_millis(400));
            return Some(title);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

pub fn close_windows_titled_containing(fragment: &str) -> usize {
    let windows = top_windows().into_iter().filter(|top| top.visible && top.title.contains(fragment));
    windows.filter(|top| unsafe { PostMessageW(Some(top.window), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok()).count()
}
