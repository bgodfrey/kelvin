use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_DELETE, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetForegroundWindow, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, SetForegroundWindow, WM_CLOSE};
use windows::core::BOOL;

const DEFAULT_APP: &str = "C:/kelvin-build/interactive-bin/kelvin-app.exe";
const DEFAULT_CONFIG: &str = "C:/kelvin-build/kicad-config";

struct Search {
    process: u32,
    window: Option<HWND>,
}

unsafe extern "system" fn first_visible(window: HWND, parameter: LPARAM) -> BOOL {
    let search = unsafe { &mut *(parameter.0 as *mut Search) };
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    if process == search.process && unsafe { IsWindowVisible(window) }.as_bool() {
        search.window = Some(window);
        return BOOL(0);
    }
    BOOL(1)
}

fn window_of(process: u32) -> Option<HWND> {
    let mut search = Search { process, window: None };
    let _ = unsafe { EnumWindows(Some(first_visible), LPARAM(&mut search as *mut Search as isize)) };
    search.window
}

fn key(code: VIRTUAL_KEY, unit: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: code, wScan: unit, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

fn send(inputs: &[INPUT]) {
    unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
}

fn tap(code: VIRTUAL_KEY) {
    send(&[key(code, 0, KEYBD_EVENT_FLAGS(0)), key(code, 0, KEYEVENTF_KEYUP)]);
}

fn type_text(text: &str) {
    for unit in text.encode_utf16() {
        send(&[key(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE), key(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)]);
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn board_files(project: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files: Vec<_> = std::fs::read_dir(project).unwrap().flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|extension| extension == "kicad_pcb" || extension == "kicad_sch")).map(|path| (path.clone(), std::fs::read(&path).unwrap())).collect();
    files.sort();
    files
}

fn chord(modifier: VIRTUAL_KEY, letter: u8) {
    let code = VIRTUAL_KEY(u16::from(letter));
    send(&[key(modifier, 0, KEYBD_EVENT_FLAGS(0)), key(code, 0, KEYBD_EVENT_FLAGS(0)), key(code, 0, KEYEVENTF_KEYUP), key(modifier, 0, KEYEVENTF_KEYUP)]);
}

fn wait_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < limit {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    false
}

fn pause(seconds: u64) {
    std::thread::sleep(Duration::from_secs(seconds));
}

fn practice_boards(temp: &Path) -> usize {
    std::fs::read_dir(temp).map_or(0, |entries| entries.flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with("kelvin-tour-")).count())
}

#[derive(Clone, Copy, PartialEq)]
enum Scenario {
    CloseDuringPractice,
    CloseAfterRepair,
    CancelTheCloseQuestion,
}

fn drive(scenario: Scenario) {
    let program = PathBuf::from(std::env::var("KELVIN_TOUR_APP").unwrap_or_else(|_| DEFAULT_APP.to_owned()));
    let config = PathBuf::from(std::env::var("KELVIN_TOUR_CONFIG").unwrap_or_else(|_| DEFAULT_CONFIG.to_owned()));
    let scratch = crate::test_ref::scratch("tour-window");
    let demo = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set")).join("kicad").join("demos").join("pic_programmer");
    crate::test_ref::copy_dir(&demo, &scratch.join("pic_programmer"));
    crate::test_ref::copy_dir(&config, &scratch.join("config"));
    let temp = scratch.join("temp");
    std::fs::create_dir_all(&temp).unwrap();
    let project = scratch.join("pic_programmer");
    let before = board_files(&project);
    let mut child = Command::new(&program)
        .arg(project.join("pic_programmer.kicad_pro"))
        .env("KICAD_CONFIG_HOME", scratch.join("config"))
        .env("TMP", &temp)
        .env("TEMP", &temp)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("kelvin-app starts");
    let mut window = None;
    wait_until(Duration::from_secs(60), || {
        window = window_of(child.id());
        window.is_some() || child.try_wait().unwrap().is_some()
    });
    let window = window.expect("kelvin-app opened a window within 60 s");
    pause(5);
    let _ = unsafe { SetForegroundWindow(window) };
    let in_front = wait_until(Duration::from_secs(10), || unsafe { GetForegroundWindow() } == window);
    let mut failure = (!in_front).then_some("the window of kelvin-app did not come to the front, so the keys would go elsewhere");
    if failure.is_none() {
        if scenario == Scenario::CancelTheCloseQuestion {
            chord(VK_CONTROL, b'A');
            tap(VK_DELETE);
            pause(1);
        }
        chord(VK_CONTROL, b'K');
        pause(1);
        type_text("take the tour");
        pause(1);
        tap(VK_RETURN);
        if !wait_until(Duration::from_secs(30), || practice_boards(&temp) == 1) {
            failure = Some("the tour did not start: no practice board was extracted into the private temp folder");
        }
    }
    if failure.is_none() && scenario != Scenario::CloseDuringPractice {
        pause(3);
        tap(VK_RETURN);
        pause(3);
        tap(VK_RETURN);
        pause(1);
        type_text("drc");
        pause(1);
        tap(VK_RETURN);
        pause(8);
        for _ in 0..3 {
            tap(VK_RETURN);
            pause(3);
        }
    }
    let mut ended = None;
    if failure.is_none() {
        let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if scenario == Scenario::CancelTheCloseQuestion {
            pause(3);
            if child.try_wait().unwrap().is_some() {
                failure = Some("the program ended although the original project had unsaved work and the question was not answered");
            } else {
                tap(VK_ESCAPE);
                pause(3);
                if child.try_wait().unwrap().is_some() {
                    failure = Some("the program ended after the question was cancelled");
                }
            }
        } else if !wait_until(Duration::from_secs(20), || child.try_wait().unwrap().is_some()) {
            failure = Some("the program did not end within 20 s of the close request");
        } else {
            ended = child.try_wait().unwrap();
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    let after = board_files(&project);
    let _ = std::fs::remove_dir_all(&scratch);
    if let Some(failure) = failure {
        panic!("{failure}");
    }
    if let Some(status) = ended {
        assert!(status.success(), "the program ended cleanly: {status:?}");
    }
    assert_eq!(after, before, "no board or schematic file changed");
}

#[test]
#[ignore = "interactive: opens kelvin-app on the desktop of the user, starts the tour from the command palette, then closes the window; run C:/kelvin-build/run-interactive-tests.cmd one interactive_closing_the_window_during_the_tour; KELVIN_TOUR_APP names the program, KELVIN_TOUR_CONFIG the settings folder that is copied"]
fn interactive_closing_the_window_during_the_tour_ends_the_program_and_changes_no_board_or_schematic_file() {
    drive(Scenario::CloseDuringPractice);
}

#[test]
#[ignore = "interactive: as the repair test, with the original project made dirty first (Ctrl+A, Delete); the close ends the tour, asks about the original, Escape cancels, and the program must stay open; run C:/kelvin-build/run-interactive-tests.cmd one interactive_cancelling_the_close_question"]
fn interactive_cancelling_the_close_question_after_a_tour_keeps_the_program_open_and_changes_no_file() {
    drive(Scenario::CancelTheCloseQuestion);
}
