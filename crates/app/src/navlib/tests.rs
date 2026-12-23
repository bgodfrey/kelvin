use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use super::host::{Navlib, poll};
use super::loader::Library;
use super::spnav::{Event, Spnav};
use crate::shell::{State, View, open};

use crate::test_ref::pic_project as pic_path;

type Drive = unsafe extern "C" fn(*const std::ffi::c_char);
type LogOf = unsafe extern "C" fn(*mut u8, usize) -> usize;
type Done = extern "C" fn() -> i32;

struct StandIn {
    _one_at_a_time: MutexGuard<'static, ()>,
    library: Arc<Library>,
    drive: Drive,
    log_of: LogOf,
    done: Done,
}

fn stand_in_path() -> &'static PathBuf {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/navlib_stand_in/lib.rs");
        let directory = crate::test_ref::scratch("navlib-stand-in");
        let name = if cfg!(windows) { "kelvin_navlib_stand_in.dll" } else { "libkelvin_navlib_stand_in.so" };
        let library = directory.join(name);
        let output = Command::new("rustc").args(["--edition", "2021", "--crate-type", "cdylib", "-C", "opt-level=0", "--crate-name", "navlib_stand_in", "-o"]).arg(&library).arg(&source).output().expect("rustc starts");
        assert!(output.status.success(), "the stand-in did not compile: {}", String::from_utf8_lossy(&output.stderr));
        library
    })
}

fn stand_in() -> StandIn {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let guard = ONE_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let library = Library::open(stand_in_path().to_str().unwrap()).expect("the stand-in loads");
    {
        library.symbol::<extern "C" fn()>("StandInReset").unwrap()();
        StandIn {
            _one_at_a_time: guard,
            drive: library.symbol::<Drive>("StandInDrive").unwrap(),
            log_of: library.symbol::<LogOf>("StandInLog").unwrap(),
            done: library.symbol::<Done>("StandInDone").unwrap(),
            library: Arc::new(library),
        }
    }
}

impl StandIn {
    fn log(&self) -> Vec<String> {
        let mut buffer = vec![0u8; 1 << 20];
        let length = unsafe { (self.log_of)(buffer.as_mut_ptr(), buffer.len()) };
        String::from_utf8_lossy(&buffer[..length]).lines().map(str::to_owned).collect()
    }

    fn play(&self, s: &mut State, script: &str) {
        let script = std::ffi::CString::new(script).unwrap();
        unsafe { (self.drive)(script.as_ptr()) };
        let started = Instant::now();
        while (self.done)() == 0 {
            assert!(started.elapsed() < Duration::from_secs(20), "the script did not end");
            poll(s);
            std::thread::sleep(Duration::from_millis(2));
        }
        poll(s);
    }
}

fn opened_3d() -> State {
    let mut s = State::blank();
    s.navlib = Navlib::without_library();
    s.install(open::open(Path::new(pic_path()), s.look(), None).unwrap());
    s.run(crate::shell::keymap::Action::View3d);
    assert_eq!(s.ui.view, View::Board3d);
    s
}

fn find<'a>(log: &'a [String], start: &str) -> &'a str {
    log.iter().rev().find(|line| line.starts_with(start)).unwrap_or_else(|| panic!("no log line `{start}` in {log:#?}"))
}

#[test]
fn a_command_of_the_device_runs_the_action_of_that_name_and_is_refused_while_a_dialog_is_open() {
    let driver = stand_in();
    let mut s = opened_3d();
    s.navlib = Navlib::with_library(driver.library.clone());
    poll(&mut s);
    let before = s.viewer3d.camera.projection_type;
    driver.play(&mut s, "set commands.activeCommand string 3DViewer.Control.toggleOrtho");
    assert_eq!(find(&driver.log(), "set commands.activeCommand"), "set commands.activeCommand code=0x0");
    assert_ne!(s.viewer3d.camera.projection_type, before, "the action ran");
    s.open_preferences();
    let again = s.viewer3d.camera.projection_type;
    driver.play(&mut s, "set commands.activeCommand string 3DViewer.Control.toggleOrtho");
    assert_eq!(find(&driver.log(), "set commands.activeCommand"), "set commands.activeCommand code=0x80040001", "invalid_operation while a modal dialog is open");
    assert_eq!(s.viewer3d.camera.projection_type, again);
}

fn queue_motion(driver: &StandIn, values: [i32; 6]) {
    let queue = driver.library.symbol::<extern "C" fn(i32, i32, i32, i32, i32, i32)>("StandInQueueMotion").unwrap();
    queue(values[0], values[1], values[2], values[3], values[4], values[5]);
}

fn wait_for(spnav: &Spnav, count: usize) -> Vec<Event> {
    let started = Instant::now();
    let mut events = Vec::new();
    while events.len() < count {
        assert!(started.elapsed() < Duration::from_secs(10), "the driver thread gave no event");
        events.extend(spnav.take());
        std::thread::sleep(Duration::from_millis(5));
    }
    events
}

#[test]
fn libspnav_gives_a_pan_and_a_rotation_for_each_motion_and_a_press_for_each_button_from_the_thread_of_the_driver() {
    let driver = stand_in();
    let spnav = Spnav::connect(stand_in_path().to_str().unwrap(), Arc::new(|| {})).expect("the stand-in answers as libspnav");
    queue_motion(&driver, [10, 20, 30, 1, 2, 3]);
    driver.library.symbol::<extern "C" fn(i32, i32)>("StandInQueueButton").unwrap()(4, 1);
    let events = wait_for(&spnav, 3);
    assert_eq!(events, [Event::Pan { x: 10.0, y: 20.0, z: 30.0 }, Event::Rotate { rx: 1.0, ry: 2.0, rz: 3.0 }, Event::Button { button: 4, pressed: true }]);
    drop(spnav);
    assert!(driver.log().iter().any(|line| line == "spnav_close"), "dropping the driver closes the connection");
}
