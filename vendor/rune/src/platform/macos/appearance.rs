//! winit 0.30 (and master) observes `effectiveAppearance` on each window and treats both KVO
//! values as `NSAppearance`. AppKit reports `NSNull` while a window's frame view is rebuilt
//! (ReplayKit, which ScreenCaptureKit starts, calls `setStyleMask:` on every app window), so
//! winit messages `NSNull` inside a callback that cannot unwind and the process aborts.
//!
//! Rune takes the observation over for each window it creates, with public key-value observing
//! alone: winit's registration is removed and an observer of Rune's own class is added in its
//! place. A change between two real appearances goes on to winit's delegate as the same
//! `observeValueForKeyPath:ofObject:change:context:` message AppKit would have sent it, so winit
//! still decides and queues `ThemeChanged`. A nil transition is held back, and the last real
//! appearance stands in for a nil old value. No method of winit's classes is replaced. The
//! guard puts winit's registration back when it drops, since winit's delegate removes it when
//! it goes.

use std::{cell::RefCell, collections::HashSet, ffi::c_void};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{ClassType, DeclaredClass, declare_class, msg_send, msg_send_id, mutability};
use objc2_app_kit::NSWindow;
use objc2_foundation::{MainThreadMarker, NSObject, ns_string};
use winit::window::Window;

use crate::platform::macos::ns_window;

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {
    static NSKeyValueChangeOldKey: *mut AnyObject;
    static NSKeyValueChangeNewKey: *mut AnyObject;
}

const NEW_AND_OLD: usize = 1 | 2;

thread_local! {
    static GUARDED: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
}

struct Winit {
    delegate: Retained<NSObject>,
    last: RefCell<Option<Retained<AnyObject>>>,
}

declare_class!(
    struct AppearanceObserver;
    unsafe impl ClassType for AppearanceObserver {
        type Super = NSObject;
        type Mutability = mutability::MainThreadOnly;
        const NAME: &'static str = "RuneAppearanceObserver";
    }
    impl DeclaredClass for AppearanceObserver { type Ivars = Winit; }
    unsafe impl AppearanceObserver {
        #[method(observeValueForKeyPath:ofObject:change:context:)]
        fn observe(&self, key_path: *mut AnyObject, window: *mut AnyObject, change: *mut AnyObject, context: *mut c_void) {
            // SAFETY: AppKit passes live objects, or nil, on the main thread.
            unsafe { self.forward(key_path, window, change, context) }
        }
    }
);

impl AppearanceObserver {
    unsafe fn forward(&self, key_path: *mut AnyObject, window: *mut AnyObject, change: *mut AnyObject, context: *mut c_void) {
        let winit = self.ivars();
        let key: &AnyObject = ns_string!("effectiveAppearance");
        let watched = !key_path.is_null() && !change.is_null() && unsafe { msg_send![key_path, isEqualToString: key] };
        let send = |change: *mut AnyObject| unsafe {
            let _: () = msg_send![&*winit.delegate, observeValueForKeyPath: key_path, ofObject: window, change: change, context: context];
        };
        if !watched { return send(change) }
        unsafe {
            let old: *mut AnyObject = msg_send![change, objectForKey: NSKeyValueChangeOldKey];
            let new: *mut AnyObject = msg_send![change, objectForKey: NSKeyValueChangeNewKey];
            match (appearance(old), appearance(new)) {
                (true, true) => {
                    *winit.last.borrow_mut() = Retained::retain(new);
                    send(change);
                }
                (old_known, false) => if old_known { *winit.last.borrow_mut() = Retained::retain(old) },
                (false, true) => {
                    let last = winit.last.borrow().clone();
                    let patched: Option<Retained<AnyObject>> = msg_send_id![change, mutableCopy];
                    let Some(patched) = patched else { return };
                    let stand_in = last.as_deref().map_or(new, |last| last as *const AnyObject as *mut AnyObject);
                    let _: () = msg_send![&*patched, setObject: stand_in, forKey: NSKeyValueChangeOldKey];
                    *winit.last.borrow_mut() = Retained::retain(new);
                    send(Retained::as_ptr(&patched) as *mut AnyObject);
                }
            }
        }
    }
}

unsafe fn appearance(value: *mut AnyObject) -> bool {
    let Some(class) = AnyClass::get("NSAppearance") else { return false };
    !value.is_null() && unsafe { msg_send![value, isKindOfClass: class] }
}

/// A window's appearance observer, for as long as the window lives.
pub(crate) struct AppearanceGuard {
    window: Retained<NSWindow>,
    winit: Retained<NSObject>,
    observer: Retained<AppearanceObserver>,
}

impl AppearanceGuard {
    /// Main thread, once per window, after winit created it. `None` when the window's delegate
    /// is not winit's, so nothing of winit's is taken over.
    pub(crate) fn new(window: &Window) -> Option<AppearanceGuard> {
        let mtm = MainThreadMarker::new()?;
        let win = ns_window(window)?;
        // SAFETY: AppKit calls on the main thread.
        let delegate: Option<Retained<NSObject>> = unsafe { msg_send_id![&*win, delegate] };
        let delegate = delegate?;
        if delegate.class().name() != "WinitWindowDelegate" { return None; }
        let key = Retained::as_ptr(&win) as usize;
        if !GUARDED.with(|g| g.borrow_mut().insert(key)) { return None; }
        let observer: Retained<AppearanceObserver> = unsafe {
            msg_send_id![super(mtm.alloc().set_ivars(Winit { delegate: delegate.clone(), last: RefCell::new(None) })), init]
        };
        // SAFETY: winit registered its delegate for this key path when it made the window.
        unsafe {
            let _: () = msg_send![&*win, removeObserver: &*delegate, forKeyPath: ns_string!("effectiveAppearance")];
            let _: () = msg_send![&*win, addObserver: &*observer, forKeyPath: ns_string!("effectiveAppearance"),
                options: NEW_AND_OLD, context: std::ptr::null_mut::<c_void>()];
        }
        Some(AppearanceGuard { window: win, winit: delegate, observer })
    }
}

impl Drop for AppearanceGuard {
    fn drop(&mut self) {
        // SAFETY: undoes `new` on the main thread; winit's delegate removes its own registration when it goes.
        unsafe {
            let _: () = msg_send![&*self.window, removeObserver: &*self.observer, forKeyPath: ns_string!("effectiveAppearance")];
            let _: () = msg_send![&*self.window, addObserver: &*self.winit, forKeyPath: ns_string!("effectiveAppearance"),
                options: NEW_AND_OLD, context: std::ptr::null_mut::<c_void>()];
        }
        let key = Retained::as_ptr(&self.window) as usize;
        let _ = GUARDED.try_with(|g| g.borrow_mut().remove(&key));
    }
}
