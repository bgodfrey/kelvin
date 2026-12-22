//! macOS titlebar behaviour: drag regions, the full-screen watch, the titlebar inset and the
//! double-click action.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel};
use objc2::{msg_send, msg_send_id, sel, ClassType};
use objc2_app_kit::{NSEvent, NSPanel, NSView, NSWindowButton, NSWindowStyleMask};
use objc2_foundation::{NSRect, NSString, NSUserDefaults};
use winit::window::Window;
use crate::platform::macos::{content_view, ns_window};

#[cfg(test)]
#[path = "mac_tests.rs"]
mod tests;

const GUARD_CLASS: &str = "RuneTitlebarGuard";

/// `NSViewWidthSizable`, and `NSViewMinYMargin` for the top edge of an unflipped parent.
const WIDTH_SIZABLE: usize = 2;
const MIN_Y_MARGIN: usize = 8;

unsafe extern "C" fn cannot_move_window(_: &AnyObject, _: Sel) -> Bool {
    Bool::NO
}

unsafe extern "C" fn accepts_first_mouse(_: &AnyObject, _: Sel, _: *mut AnyObject) -> Bool {
    Bool::YES
}

/// A view of Rune's own, with no handlers, that sits over the titlebar band of winit's content
/// view: AppKit asks the view a press lands on whether it may move the window, and this one says
/// no, so only `.window_drag()` regions move it. Every event it doesn't handle goes up the
/// responder chain to winit's view as before. Registered classes live for the process lifetime.
fn guard_class() -> Option<&'static AnyClass> {
    if let Some(class) = AnyClass::get(GUARD_CLASS) { return Some(class); }
    let mut builder = ClassBuilder::new(GUARD_CLASS, AnyClass::get("NSView")?)?;
    // SAFETY: the signatures match -[NSView mouseDownCanMoveWindow] and -[NSView acceptsFirstMouse:].
    unsafe {
        builder.add_method(sel!(mouseDownCanMoveWindow), cannot_move_window as unsafe extern "C" fn(_, _) -> _);
        builder.add_method(sel!(acceptsFirstMouse:), accepts_first_mouse as unsafe extern "C" fn(_, _, _) -> _);
    }
    Some(builder.register())
}

/// The window's titlebar guard, if it has one.
fn drag_guard(view: &NSView) -> Option<Retained<NSView>> {
    // SAFETY: reading the view's subviews on the main thread.
    unsafe { view.subviews() }.to_vec_retained().into_iter().find(|v| v.class().name() == GUARD_CLASS)
}

/// The content view stops AppKit from moving the window when the titlebar band is pressed;
/// only `.window_drag()` regions move it. A guard subview of Rune's own class covers the band
/// of this window's content view; winit's view and its class are not touched.
pub fn own_window_dragging(window: &Window) {
    let Some(view) = content_view(window) else { return };
    let Some(win) = view.window() else { return };
    let panel: Bool = unsafe { msg_send![&*win, isKindOfClass: NSPanel::class()] };
    let full_size = win.styleMask().contains(NSWindowStyleMask::FullSizeContentView);
    let borderless = !win.styleMask().contains(NSWindowStyleMask::Titled);
    let chrome = super::Chrome { full_size_content: full_size, drag_regions: true, ..super::Chrome::DEFAULT };
    if !super::uses_drag_regions(chrome, borderless, panel.as_bool()) { return; }
    if drag_guard(&view).is_none() {
        let Some(class) = guard_class() else { return };
        // SAFETY: a new view of Rune's class, added to a live view on the main thread.
        unsafe {
            let guard: Retained<NSView> = msg_send_id![msg_send_id![class, alloc], initWithFrame: view.bounds()];
            let mask = if view.isFlipped() { WIDTH_SIZABLE } else { WIDTH_SIZABLE | MIN_Y_MARGIN };
            let _: () = msg_send![&*guard, setAutoresizingMask: mask];
            view.addSubview(&guard);
        }
    }
    sync_drag_guard(window);
}

/// Sizes the guard to the titlebar band (the window's height less its content layout rect), and
/// hides it in full screen, where there is no titlebar to move the window from.
pub fn sync_drag_guard(window: &Window) {
    let (Some(view), Some(win)) = (content_view(window), ns_window(window)) else { return };
    let Some(guard) = drag_guard(&view) else { return };
    let full_screen = win.styleMask().contains(NSWindowStyleMask::FullScreen);
    // SAFETY: reading the window's geometry and setting a Rune view's frame on the main thread.
    unsafe {
        let band = (win.frame().size.height - win.contentLayoutRect().size.height).max(0.0);
        let bounds = view.bounds();
        let height = band.min(bounds.size.height);
        let y = if view.isFlipped() { bounds.origin.y } else { bounds.origin.y + bounds.size.height - height };
        let frame = NSRect::new(objc2_foundation::NSPoint::new(bounds.origin.x, y), objc2_foundation::NSSize::new(bounds.size.width, height));
        if guard.frame() != frame { guard.setFrame(frame); }
        if guard.isHidden() != full_screen { guard.setHidden(full_screen); }
    }
}

/// Redraws the window once it has entered or left full screen, so the redraw can place the
/// traffic lights and read the new `titlebar_inset`: winit sends no event for either, and
/// resizes during the transition arrive while the style mask still says full screen.
pub struct FullScreenWatch {
    observers: Vec<objc2::rc::Retained<objc2_foundation::NSObject>>,
    changed: std::rc::Rc<std::cell::Cell<bool>>,
}

impl FullScreenWatch {
    pub fn new(window: &Window) -> Self {
        use objc2::rc::{Retained, Weak};
        use objc2_foundation::NSObject;
        let changed = std::rc::Rc::new(std::cell::Cell::new(false));
        let none = || Self { observers: Vec::new(), changed: changed.clone() };
        let (Some(win), Some(view)) = (ns_window(window), content_view(window)) else { return none() };
        let Some(center) = AnyClass::get("NSNotificationCenter") else { return none() };
        let weak = Weak::from_retained(&view);
        let flag = changed.clone();
        let block = block2::RcBlock::new(move |_: *mut AnyObject| {
            flag.set(true);
            if let Some(view) = weak.load() { unsafe { view.setNeedsDisplay(true) }; }
        });
        let names = ["NSWindowDidEnterFullScreenNotification", "NSWindowDidExitFullScreenNotification"];
        // SAFETY: main thread; the block outlives the observers, which `Drop` removes.
        let observers = names.into_iter().filter_map(|name| unsafe {
            let center: Retained<AnyObject> = objc2::msg_send_id![center, defaultCenter];
            let name = NSString::from_str(name);
            let token: Option<Retained<NSObject>> = objc2::msg_send_id![&*center, addObserverForName: &*name, object: &*win,
                queue: std::ptr::null::<AnyObject>(), usingBlock: &*block];
            token
        }).collect();
        Self { observers, changed }
    }

    /// Whether full screen started or ended since the last call.
    pub fn take(&self) -> bool {
        self.changed.replace(false)
    }
}

impl Drop for FullScreenWatch {
    fn drop(&mut self) {
        let Some(center) = AnyClass::get("NSNotificationCenter") else { return };
        for token in &self.observers {
            // SAFETY: removes an observer this watch added.
            unsafe {
                let center: objc2::rc::Retained<AnyObject> = objc2::msg_send_id![center, defaultCenter];
                let _: () = msg_send![&*center, removeObserver: &**token];
            }
        }
    }
}

/// Whether the traffic lights sit at the window's right: a right-to-left app's titlebar
/// (`traffic_lights::place`).
pub fn traffic_lights_right(window: &Window) -> bool {
    let Some(win) = ns_window(window) else { return false };
    let Some(close) = win.standardWindowButton(NSWindowButton::NSWindowCloseButton) else { return false };
    // SAFETY: AppKit's own button, on the main thread.
    let r = unsafe { close.convertRect_toView(close.bounds(), None) };
    r.origin.x > win.frame().size.width * 0.5
}

/// How far in from their edge the traffic lights reach, in window points: the zoom button's
/// trailing edge from the left, or its leading edge from the right where they sit at the right
/// (`traffic_lights_right`); 0 when the buttons don't sit over the content: full screen, a
/// standard titlebar, or hidden buttons.
pub fn titlebar_inset(window: &Window) -> f32 {
    let Some(win) = ns_window(window) else { return 0.0 };
    let mask = win.styleMask();
    if mask.contains(NSWindowStyleMask::FullScreen) || !mask.contains(NSWindowStyleMask::FullSizeContentView) {
        return 0.0;
    }
    let Some(zoom) = win.standardWindowButton(NSWindowButton::NSWindowZoomButton) else { return 0.0 };
    // SAFETY: AppKit's own button, on the main thread.
    let r = unsafe {
        if zoom.isHiddenOrHasHiddenAncestor() { return 0.0; }
        zoom.convertRect_toView(zoom.bounds(), None)
    };
    if traffic_lights_right(window) {
        return (win.frame().size.width - r.origin.x) as f32;
    }
    (r.origin.x + r.size.width) as f32
}

/// How far down, in window points, AppKit moves the window itself from presses on the content
/// view: a full-size-content titlebar the app didn't take over with drag regions. 0 in full
/// screen and for standard titled, borderless and drag-region windows.
pub fn native_titlebar_band(window: &Window) -> f32 {
    let Some(win) = ns_window(window) else { return 0.0 };
    let mask = win.styleMask();
    if !mask.contains(NSWindowStyleMask::Titled | NSWindowStyleMask::FullSizeContentView) || mask.contains(NSWindowStyleMask::FullScreen) {
        return 0.0;
    }
    if content_view(window).is_some_and(|v| drag_guard(&v).is_some()) { return 0.0; }
    // SAFETY: reading the window's geometry on the main thread.
    let content = unsafe { win.contentLayoutRect() };
    (win.frame().size.height - content.size.height).max(0.0) as f32
}

pub fn double_click_interval() -> f64 {
    unsafe { NSEvent::doubleClickInterval() }
}

/// System Settings › Desktop & Dock › "Double-click a window's title bar to".
pub fn titlebar_double_click(window: &Window) {
    // SAFETY: reading a user default on the main thread.
    let action = unsafe { NSUserDefaults::standardUserDefaults().stringForKey(&NSString::from_str("AppleActionOnDoubleClick")) };
    match action.map(|s| s.to_string()).as_deref() {
        Some("Minimize") => window.set_minimized(true),
        Some("None") => {}
        _ => window.set_maximized(!window.is_maximized()),
    }
}
