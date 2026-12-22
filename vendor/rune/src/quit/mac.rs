//! AppKit asks the app delegate `applicationShouldTerminate:` before every quit: ⌘Q, the Dock's
//! Quit, logout, restart and shutdown. winit's delegate doesn't implement it, and Rune adds
//! nothing to winit's classes, so Rune takes the two ways a quit starts instead. The Apple event
//! `quit` (the Dock's Quit, logout, restart, shutdown, a script) goes to a handler object of
//! Rune's own, and the Quit item of the app menu (⌘Q) gets a target of Rune's own class (the
//! item's action stays `terminate:`). Each asks the held windows (`App::guard_close`); if one
//! holds the quit, it is cancelled (the Apple event answers "user canceled", which also refuses a
//! logout). Otherwise the app is marked quitting and `terminate:` goes ahead, with no delegate
//! method answering it; `applicationWillTerminate:` follows at once, where winit ends the loop
//! and `Windows::exiting` runs every window's `App::on_quit`, then its `on_close`.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{ClassType, DeclaredClass, declare_class, msg_send_id, mutability, sel};
use objc2_app_kit::{NSApplication, NSMenu};
use objc2_foundation::{MainThreadMarker, NSObject};

use crate::platform::macos::apple_event;

thread_local! {
    /// Wakes the loop to ask the held windows (`App::guard_close`).
    static ASK: RefCell<Option<Box<dyn Fn() -> bool>>> = const { RefCell::new(None) };
    static TARGET: RefCell<Option<Retained<QuitTarget>>> = const { RefCell::new(None) };
}

declare_class!(
    struct QuitTarget;
    unsafe impl ClassType for QuitTarget {
        type Super = NSObject;
        type Mutability = mutability::MainThreadOnly;
        const NAME: &'static str = "RuneQuitTarget";
    }
    impl DeclaredClass for QuitTarget { type Ivars = (); }
    unsafe impl QuitTarget {
        #[method(terminate:)]
        fn terminate(&self, _sender: *mut AnyObject) { quit() }
    }
);

/// Quits unless a held window asks to stay.
fn quit() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    if !go_ahead() { return; }
    // SAFETY: main thread; with no delegate answer, `terminate:` goes ahead.
    unsafe { NSApplication::sharedApplication(mtm).terminate(None) };
}

/// Whether the quit goes ahead: no window is held, or none asks to stay. Marks the app quitting
/// when it does (Windows::exiting carries out the quit's effects).
fn go_ahead() -> bool {
    if super::held() && ASK.with_borrow(|ask| ask.as_ref().is_some_and(|ask| ask())) { return false; }
    let _ = super::send(super::Event::Start { ending: false, after: super::After::Exit });
    true
}

unsafe extern "C" fn quit_event(_: *mut AnyObject, _: Sel, _event: *mut AnyObject, reply: *mut AnyObject) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    if go_ahead() {
        // SAFETY: main thread; with no delegate answer, `terminate:` goes ahead.
        unsafe { NSApplication::sharedApplication(mtm).terminate(None) };
    } else {
        // SAFETY: AppKit passes the reply descriptor, or nil.
        unsafe { apple_event::refuse(reply) };
    }
}

/// Gives each item of the app's menus whose action is `terminate:` and that has no target the
/// quit target of Rune's own. Main thread; once the menu holds the item.
pub(super) fn claim_menu_items(app: &NSApplication) {
    // SAFETY: main thread; reading the app's menu.
    let Some(root) = (unsafe { app.mainMenu() }) else { return };
    let target = TARGET.with(|t| t.borrow_mut().get_or_insert_with(|| {
        let mtm = MainThreadMarker::from(app);
        // SAFETY: `init` on a freshly allocated main-thread object with no ivars.
        unsafe { msg_send_id![super(mtm.alloc::<QuitTarget>().set_ivars(())), init] }
    }).clone());
    claim(&root, &target);
}

fn claim(menu: &NSMenu, target: &QuitTarget) {
    // SAFETY: AppKit's own menus and items, on the main thread.
    unsafe {
        for index in 0..menu.numberOfItems() {
            let Some(item) = menu.itemAtIndex(index) else { continue };
            if item.action() == Some(sel!(terminate:)) && item.target().is_none() {
                item.setTarget(Some(target));
            }
            if let Some(submenu) = item.submenu() { claim(&submenu, target); }
        }
    }
}

pub(super) fn install(ask: Box<dyn Fn() -> bool>) {
    ASK.set(Some(ask));
    if !apple_event::install("RuneQuitHandler", apple_event::CORE, apple_event::QUIT, quit_event) {
        eprintln!("rune: could not take over the quit event");
    }
    let Some(mtm) = MainThreadMarker::new() else { return };
    claim_menu_items(&NSApplication::sharedApplication(mtm));
}
