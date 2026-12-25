// Port of KiCad 10.0.8 common/spacenav/libspnav_driver.cpp (LIBSPNAV_DRIVER: Connect, Disconnect, Poll: spnav_open, spnav_poll_event, spnav_close; a motion event gives OnPan and then OnRotate, a button event gives OnButton) and common/spacenav/spacenav_driver.h. The 10 ms wxTimer of the plugins is a thread of the driver here: it polls every 10 ms and wakes the window when an event arrives.

use std::ffi::c_int;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use super::loader::Module;
use super::session::Waker;

#[cfg(target_os = "linux")]
const SYSTEM_LIBRARY: Option<&str> = Some("libspnav.so.0");
#[cfg(not(target_os = "linux"))]
const SYSTEM_LIBRARY: Option<&str> = None;

const POLL_INTERVAL: Duration = Duration::from_millis(10);
const SPNAV_EVENT_MOTION: c_int = 1;
const SPNAV_EVENT_BUTTON: c_int = 2;

#[repr(C)]
#[derive(Clone, Copy)]
struct MotionEvent {
    kind: c_int,
    x: c_int,
    y: c_int,
    z: c_int,
    rx: c_int,
    ry: c_int,
    rz: c_int,
    period: u32,
    data: *mut c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ButtonEvent {
    kind: c_int,
    press: c_int,
    button: c_int,
}

#[repr(C)]
union RawEvent {
    kind: c_int,
    motion: MotionEvent,
    button: ButtonEvent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Pan { x: f64, y: f64, z: f64 },
    Rotate { rx: f64, ry: f64, rz: f64 },
    Button { button: i32, pressed: bool },
}

type Open = unsafe extern "C" fn() -> c_int;
type Close = unsafe extern "C" fn() -> c_int;
type Poll = unsafe extern "C" fn(*mut RawEvent) -> c_int;

pub struct Spnav {
    queue: Arc<Mutex<Vec<Event>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Spnav {
    pub fn system(waker: Waker) -> Result<Spnav, String> {
        Spnav::connect(SYSTEM_LIBRARY.ok_or("this system has no libspnav")?, waker)
    }

    pub fn connect(path: &str, waker: Waker) -> Result<Spnav, String> {
        let module = Module::open(path)?;
        let (open, close, poll) = (|| Some((module.symbol::<Open>("spnav_open")?, module.symbol::<Close>("spnav_close")?, module.symbol::<Poll>("spnav_poll_event")?)))().ok_or_else(|| format!("{path} lacks an entry point of libspnav"))?;
        if unsafe { open() } == -1 {
            return Err("spnav_open failed: spacenavd does not run".to_owned());
        }
        let queue: Arc<Mutex<Vec<Event>>> = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (queue, stop) = (queue.clone(), stop.clone());
            std::thread::Builder::new()
                .name("spnav".into())
                .spawn(move || {
                    while !stop.load(Ordering::SeqCst) {
                        let mut arrived = false;
                        let mut raw = RawEvent { motion: MotionEvent { kind: 0, x: 0, y: 0, z: 0, rx: 0, ry: 0, rz: 0, period: 0, data: std::ptr::null_mut() } };
                        while unsafe { poll(&mut raw) } > 0 {
                            let mut queue = queue.lock().unwrap();
                            match unsafe { raw.kind } {
                                SPNAV_EVENT_MOTION => {
                                    let motion = unsafe { raw.motion };
                                    queue.push(Event::Pan { x: f64::from(motion.x), y: f64::from(motion.y), z: f64::from(motion.z) });
                                    queue.push(Event::Rotate { rx: f64::from(motion.rx), ry: f64::from(motion.ry), rz: f64::from(motion.rz) });
                                    arrived = true;
                                }
                                SPNAV_EVENT_BUTTON => {
                                    let button = unsafe { raw.button };
                                    queue.push(Event::Button { button: button.button, pressed: button.press != 0 });
                                    arrived = true;
                                }
                                _ => {}
                            }
                        }
                        if arrived {
                            waker();
                        }
                        std::thread::sleep(POLL_INTERVAL);
                    }
                    unsafe { close() };
                    drop(module);
                })
                .map_err(|error| error.to_string())?
        };
        Ok(Spnav { queue, stop, thread: Some(thread) })
    }

    pub fn take(&self) -> Vec<Event> {
        std::mem::take(&mut *self.queue.lock().unwrap())
    }
}

impl Drop for Spnav {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
