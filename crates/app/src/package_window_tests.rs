use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible};
use windows::core::BOOL;

struct Search {
    process: u32,
    found: usize,
}

unsafe extern "system" fn count_visible(window: HWND, parameter: LPARAM) -> BOOL {
    let search = unsafe { &mut *(parameter.0 as *mut Search) };
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    if process == search.process && unsafe { IsWindowVisible(window) }.as_bool() {
        search.found += 1;
    }
    BOOL(1)
}

fn visible_windows(process: u32) -> usize {
    let mut search = Search { process, found: 0 };
    let _ = unsafe { EnumWindows(Some(count_visible), LPARAM(&mut search as *mut Search as isize)) };
    search.found
}

#[test]
#[ignore = "opens the packaged kelvin-app on the desktop of the user for about 30 seconds and kills it: run C:/kelvin-build/run-interactive-tests.cmd one interactive_the_packaged_app_opens_a_window; KELVIN_PACKAGE names the folder staged with --with-3dmodels"]
fn interactive_the_packaged_app_opens_a_window() {
    let package = PathBuf::from(std::env::var("KELVIN_PACKAGE").expect("KELVIN_PACKAGE names the staged package"));
    let program = package.join("bin").join("kelvin-app.exe");
    assert!(program.is_file(), "{} does not exist: run cargo xtask package first", program.display());
    let scratch = crate::test_ref::scratch("package-window");
    let demo = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set")).join("kicad").join("demos").join("pic_programmer");
    crate::test_ref::copy_dir(&demo, &scratch.join("pic_programmer"));
    let home = scratch.join("home");
    fs::create_dir_all(&home).unwrap();
    let mut command = Command::new(&program);
    command.arg(scratch.join("pic_programmer").join("pic_programmer.kicad_pro")).env_clear();
    for name in ["SystemRoot", "SYSTEMROOT", "WINDIR"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    for name in ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "TMP", "TEMP", "XDG_CONFIG_HOME"] {
        command.env(name, &home);
    }
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("the packaged program starts");
    let started = Instant::now();
    let mut opened = false;
    while started.elapsed() < Duration::from_secs(60) && child.try_wait().unwrap().is_none() {
        if visible_windows(child.id()) > 0 {
            opened = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let first_window = started.elapsed();
    let mut stays = false;
    if opened {
        std::thread::sleep(Duration::from_secs(15));
        stays = child.try_wait().unwrap().is_none() && visible_windows(child.id()) > 0;
    }
    let exited = child.try_wait().unwrap();
    let _ = child.kill();
    let _ = child.wait();
    let _ = fs::remove_dir_all(&scratch);
    println!("interactive: window after {first_window:?}, still open after 15 s: {stays}, exit before the kill: {exited:?}");
    assert!(opened, "the packaged kelvin-app opened no visible window within 60 s (exit {exited:?})");
    assert!(stays, "the window of the packaged kelvin-app closed or the program ended within 15 s (exit {exited:?})");
}
