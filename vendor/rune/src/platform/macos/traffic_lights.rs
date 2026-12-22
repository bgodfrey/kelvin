//! The traffic lights at the app's own spot (`Chrome::traffic_lights`).
//!
//! Since macOS 26, AppKit puts the buttons back at (9, 9) and the titlebar container back to
//! its own height whenever it lays the titlebar out again, which it does on its own (a title
//! or appearance change, a zoom), not only on the resizes the shell sees. Rune puts them back
//! from public notifications alone, as Electron and Tauri do: the window's own (resize, end of a
//! live resize, full screen in and out, key and main changes, screen and backing changes,
//! deminiaturizing, update), and the frame changes of the three buttons and of the titlebar
//! container, which AppKit posts when its layout moves them. No method of an AppKit class is
//! replaced or added and no view gets a class of Rune's.
//!
//! Kelvin 0.2.1 gave AppKit's two titlebar views a subclass of Rune's each, and on macOS 26.1 the
//! app aborted when its window first became key, in the titlebar's material update
//! (`-[NSTitlebarView updateMaterialForSection:atIndex:]`, `Assertion failed: (imp != NULL),
//! function NSDP_getComputedPropertyValue`). The fix of #43 wrapped `-layout` on those classes
//! instead, which still patched AppKit's private classes.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2::{msg_send, msg_send_id};
use objc2_app_kit::{NSView, NSWindow, NSWindowButton, NSWindowStyleMask};
use objc2_foundation::{NSObject, NSPoint, NSString};
use winit::window::Window;

use crate::platform::macos::ns_window;

const WINDOW_NOTIFICATIONS: [&str; 10] = [
    "NSWindowDidResizeNotification",
    "NSWindowDidEndLiveResizeNotification",
    "NSWindowDidEnterFullScreenNotification",
    "NSWindowDidExitFullScreenNotification",
    "NSWindowDidBecomeKeyNotification",
    "NSWindowDidResignKeyNotification",
    "NSWindowDidChangeScreenNotification",
    "NSWindowDidChangeBackingPropertiesNotification",
    "NSWindowDidDeminiaturizeNotification",
    "NSWindowDidUpdateNotification",
];
const FRAME_CHANGED: &str = "NSViewFrameDidChangeNotification";

struct Watch {
    tokens: Vec<Retained<NSObject>>,
    views: Vec<usize>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        let Some(center) = center() else { return };
        for token in &self.tokens {
            // SAFETY: removes an observer this watch added, on the main thread.
            unsafe { let _: () = msg_send![&*center, removeObserver: &**token]; }
        }
    }
}

thread_local! {
    /// Each window's spot, by its `NSWindow` pointer.
    static SPOTS: RefCell<HashMap<usize, (f64, f64)>> = RefCell::new(HashMap::new());
    /// Each window's notification observers, with the views the frame observers watch.
    static WATCHES: RefCell<HashMap<usize, Watch>> = RefCell::new(HashMap::new());
    /// Each window's pitch between the buttons, measured once while AppKit's own layout holds them.
    static PITCHES: RefCell<HashMap<usize, f64>> = RefCell::new(HashMap::new());
    /// Set while Rune places, so the frames it sets don't place again.
    static PLACING: Cell<bool> = const { Cell::new(false) };
    /// Set while one more placement waits for the main loop's next turn (`settle`).
    static SETTLING: Cell<bool> = const { Cell::new(false) };
}

/// Drops its window's spot and observers when the window goes, so a later window at the same
/// address doesn't inherit them.
pub(crate) struct Spot(usize);

impl Spot {
    pub(crate) fn new(window: &Window) -> Spot {
        Spot(ns_window(window).map_or(0, |w| Retained::as_ptr(&w) as usize))
    }
}

impl Drop for Spot {
    fn drop(&mut self) {
        let _ = SPOTS.try_with(|s| s.borrow_mut().remove(&self.0));
        let _ = PITCHES.try_with(|p| p.borrow_mut().remove(&self.0));
        let _ = WATCHES.try_with(|w| w.borrow_mut().remove(&self.0));
    }
}

fn center() -> Option<Retained<AnyObject>> {
    let class = objc2::runtime::AnyClass::get("NSNotificationCenter")?;
    // SAFETY: a class method returning the process's default center.
    unsafe { msg_send_id![class, defaultCenter] }
}

/// Electron's `trafficLightPosition`: the titlebar container grows to the buttons' height
/// plus twice `y`, and the buttons sit `x, y` from the top-left at AppKit's own pitch.
pub(crate) fn place(window: &Window, (x, y): (f32, f32)) {
    let Some(win) = ns_window(window) else { return };
    let spot = (f64::from(x), f64::from(y));
    let key = Retained::as_ptr(&win) as usize;
    SPOTS.with(|s| s.borrow_mut().insert(key, spot));
    place_in(&win, spot);
    watch(&win, key);
}

fn titlebar_views(win: &NSWindow) -> Option<[Retained<NSView>; 4]> {
    let buttons = [NSWindowButton::NSWindowCloseButton, NSWindowButton::NSWindowMiniaturizeButton, NSWindowButton::NSWindowZoomButton]
        .map(|b| win.standardWindowButton(b));
    let [Some(close), Some(mini), Some(zoom)] = buttons else { return None };
    // SAFETY: AppKit's own view hierarchy, on the main thread.
    let container = unsafe { close.superview()?.superview()? };
    // SAFETY: the buttons are NSViews.
    let [close, mini, zoom] = [close, mini, zoom].map(|b| unsafe { Retained::cast::<NSView>(b) });
    Some([close, mini, zoom, container])
}

fn place_in(win: &NSWindow, (x, y): (f64, f64)) {
    if win.styleMask().contains(NSWindowStyleMask::FullScreen) {
        return;
    }
    let Some([close, mini, zoom, container]) = titlebar_views(win) else { return };
    // SAFETY: AppKit's own view hierarchy, on the main thread.
    let Some(parent) = (unsafe { close.superview() }) else { return };
    if PLACING.with(|p| p.replace(true)) {
        return;
    }
    // A right-to-left app's titlebar lays out from the right (`labels::set_direction`), as AppKit
    // lays out a right-to-left localization's: `x` in from the right edge, Close outermost (on macOS
    // 27 a native window's Close sits at 687-701 of 720 points, against 19-33 left to right). AppKit's
    // own `windowTitlebarLayoutDirection` follows the localization and has no setter, so Rune places
    // them, as it does the spot.
    let rtl = crate::labels::rtl();
    let key = win as *const NSWindow as usize;
    let pitch = match PITCHES.with(|p| p.borrow().get(&key).copied()) {
        Some(pitch) => pitch,
        None => {
            let measured = (mini.frame().origin.x - close.frame().origin.x).abs();
            if measured < close.frame().size.width {
                PLACING.with(|p| p.set(false));
                return;
            }
            PITCHES.with(|p| p.borrow_mut().insert(key, measured));
            measured
        }
    };
    let mut frame = container.frame();
    frame.size.height = close.frame().size.height + 2.0 * y;
    frame.origin.y = win.frame().size.height - frame.size.height;
    let width = parent.frame().size.width;
    let mut refused = false;
    // SAFETY: frame setters on AppKit's own views, on the main thread; each is set only when it differs.
    unsafe {
        if container.frame() != frame { container.setFrame(frame); }
        for (i, b) in [close, mini, zoom].iter().enumerate() {
            let at = x + i as f64 * pitch;
            let at = if rtl { width - at - b.frame().size.width } else { at };
            let origin = NSPoint::new(at, y);
            if b.frame().origin != origin { b.setFrameOrigin(origin); }
            refused |= b.frame().origin != origin;
        }
    }
    PLACING.with(|p| p.set(false));
    if refused { settle(win); }
}

/// Places once more on the main loop's next turn. A title change makes AppKit move the three
/// buttons in turn and post each one's frame change from inside its own move, where that button
/// ignores a new origin: Zoom, the last, would stay at AppKit's spot until something else moved.
fn settle(win: &NSWindow) {
    if SETTLING.with(|w| w.replace(true)) { return; }
    // SAFETY: main thread, and `win` is a live window: retaining it for the weak reference is sound.
    let Some(weak) = (unsafe { Retained::retain(win as *const NSWindow as *mut NSWindow) }).map(|w| Weak::from_retained(&w)) else { return };
    let block = RcBlock::new(move || {
        if let Some(win) = weak.load() { replace(&win); }
        SETTLING.with(|w| w.set(false));
    });
    // SAFETY: main thread; the run loop copies the block and runs it once.
    unsafe {
        let run_loop: Retained<AnyObject> = msg_send_id![objc2::class!(NSRunLoop), mainRunLoop];
        let _: () = msg_send![&*run_loop, performBlock: &*block];
    }
}

/// Puts `win`'s buttons back at its spot, if it has one and Rune isn't placing.
fn replace(win: &NSWindow) {
    if PLACING.with(Cell::get) {
        return;
    }
    let Some(spot) = SPOTS.with(|s| s.borrow().get(&(win as *const NSWindow as usize)).copied()) else { return };
    place_in(win, spot);
}

/// Observes what moves the buttons back, once for the window and its current titlebar views.
fn watch(win: &Retained<NSWindow>, key: usize) {
    let Some([close, mini, zoom, container]) = titlebar_views(win) else { return };
    let views: Vec<usize> = [&close, &mini, &zoom, &container].map(|v| Retained::as_ptr(v) as usize).to_vec();
    if WATCHES.with(|w| w.borrow().get(&key).is_some_and(|w| w.views == views)) { return; }
    let Some(center) = center() else { return };
    let weak = Weak::from_retained(win);
    let block = RcBlock::new(move |_: *mut AnyObject| {
        if let Some(win) = weak.load() { replace(&win); }
    });
    let observe = |name: &str, object: &AnyObject| -> Option<Retained<NSObject>> {
        // SAFETY: main thread; the center copies the block, and the token is removed when the watch drops.
        unsafe {
            msg_send_id![&*center, addObserverForName: &*NSString::from_str(name), object: object,
                queue: std::ptr::null::<AnyObject>(), usingBlock: &*block]
        }
    };
    let mut tokens: Vec<Retained<NSObject>> = WINDOW_NOTIFICATIONS.iter().filter_map(|name| observe(name, win)).collect();
    for view in [&close, &mini, &zoom, &container] {
        view.setPostsFrameChangedNotifications(true);
        tokens.extend(observe(FRAME_CHANGED, view));
    }
    WATCHES.with(|w| w.borrow_mut().insert(key, Watch { tokens, views }));
}
