//! Installs the standard items in `NSApp.mainMenu` (`default_macos::add_standard`) with a target
//! of Rune's own class, so a focused Rune window answers them instead of AppKit swallowing the
//! keys. AppKit consumes a key equivalent whose item is disabled (no responder implements its
//! action), so without a target ⌘C would never reach Rune's own text editing. The target runs the
//! action on the key window's view when that is a Rune window's, and otherwise sends it down the
//! responder chain as an item without a target would. Nothing is added to winit's view class.
//! Main thread only.
use super::{default_macos, standard::{self, KeyDown, Standard}};
use crate::runtime::Unhandled;
use std::{cell::{Cell, RefCell}, sync::Arc};
use objc2::{ClassType, DeclaredClass, declare_class, msg_send, msg_send_id, mutability, rc::Retained, runtime::{AnyClass, AnyObject}};
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSMenuItem, NSPanel, NSView, NSWindow, NSWindowButton};
use objc2_foundation::{MainThreadMarker, NSObject, NSObjectProtocol, NSPoint, NSProcessInfo, NSString};

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    /// Whether a window start has looked for winit's default menu yet.
    static CHECKED: Cell<bool> = const { Cell::new(false) };
    static TARGET: RefCell<Option<Retained<StandardTarget>>> = const { RefCell::new(None) };
    /// What the key a menu item is handing Rune does if no handler takes it: a standard item's
    /// own ⌘-letter, or whatever key an app's `keys_first` item was picked by.
    static UNHANDLED: Cell<Option<(Option<char>, Unhandled)>> = const { Cell::new(None) };
}

declare_class!(
    pub(super) struct StandardTarget;
    unsafe impl ClassType for StandardTarget {
        type Super = NSObject;
        type Mutability = mutability::MainThreadOnly;
        const NAME: &'static str = "RuneStandardTarget";
    }
    impl DeclaredClass for StandardTarget { type Ivars = (); }
    unsafe impl StandardTarget {
        #[method(undo:)]
        fn undo(&self, sender: *mut AnyObject) { act("undo:", sender) }
        #[method(redo:)]
        fn redo(&self, sender: *mut AnyObject) { act("redo:", sender) }
        #[method(cut:)]
        fn cut(&self, sender: *mut AnyObject) { act("cut:", sender) }
        #[method(copy:)]
        fn copy(&self, sender: *mut AnyObject) { act("copy:", sender) }
        #[method(paste:)]
        fn paste(&self, sender: *mut AnyObject) { act("paste:", sender) }
        #[method(selectAll:)]
        fn select_all(&self, sender: *mut AnyObject) { act("selectAll:", sender) }
        #[method(performMiniaturize:)]
        fn minimize(&self, sender: *mut AnyObject) { act("performMiniaturize:", sender) }
        #[method(performClose:)]
        fn close(&self, sender: *mut AnyObject) { act("performClose:", sender) }
        #[method(validateMenuItem:)]
        fn validate(&self, item: &NSMenuItem) -> bool {
            let Some(mtm) = MainThreadMarker::new() else { return false.into() };
            if rune_view().is_some() {
                // SAFETY: main thread; reading a retained item.
                let role = unsafe { item.action() }.and_then(|a| standard::by_action(a.name())).map(|s| s.role);
                let event = NSApplication::sharedApplication(mtm).currentEvent();
                // SAFETY: main thread; reading a retained event.
                let by_command_key = event.is_some_and(|e| unsafe { e.r#type() } == NSEventType::KeyDown && key_down(&e).cmd);
                return role.is_none_or(|role| super::offers(role, by_command_key)).into();
            }
            // SAFETY: main thread; asks the responder chain who would take the action.
            unsafe {
                let Some(action) = item.action() else { return false.into() };
                let target: *mut AnyObject = msg_send![&*NSApplication::sharedApplication(mtm), targetForAction: action, to: std::ptr::null::<AnyObject>(), from: item];
                (!target.is_null()).into()
            }
        }
    }
);

/// The target the standard items take, made once.
pub(super) fn target(mtm: MainThreadMarker) -> Retained<StandardTarget> {
    // SAFETY: `init` on a freshly allocated main-thread object with no ivars.
    TARGET.with(|t| t.borrow_mut().get_or_insert_with(|| unsafe { msg_send_id![super(mtm.alloc::<StandardTarget>().set_ivars(())), init] }).clone())
}

/// The key window's view, when it is a Rune window's: the first responder of a window that is not a panel.
fn rune_view() -> Option<Retained<NSView>> {
    let (mtm, class) = (MainThreadMarker::new()?, AnyClass::get("WinitView")?);
    // SAFETY: main thread (a menu action or validation); the window and view are retained.
    unsafe {
        let window = NSApplication::sharedApplication(mtm).keyWindow().filter(|w| !w.isKindOfClass(NSPanel::class()))?;
        let responder = window.firstResponder().filter(|r| r.isKindOfClass(class))?;
        Some(Retained::cast(responder))
    }
}

/// At a window's start: the standard items, when the app asked (`App::standard_menus`) or the
/// menu bar is still winit's default for a regular app as the first window starts. Once per
/// process.
pub(crate) fn install(opt_in: bool) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    if INSTALLED.with(Cell::get) { return; }
    let app = NSApplication::sharedApplication(mtm);
    let default = !CHECKED.with(|c| c.replace(true)) && default_macos::is_winit_default(&app);
    if !opt_in && !default { return; }
    INSTALLED.with(|i| i.set(true));
    default_macos::add_standard(&app);
}

/// The window host, for a key press it maps to `key`: what to do if no handler takes it, when
/// a menu item is handing Rune that very key.
pub(crate) fn take_unhandled(key: &crate::KeyEvent) -> Option<Unhandled> {
    let (c, then) = UNHANDLED.with(Cell::take)?;
    c.is_none_or(|c| key.key == crate::Key::Command(c) && !key.mods.alt && !key.mods.ctrl).then_some(then)
}

/// An app's `keys_first` item picked by its key equivalent while a Rune window's view has the
/// keyboard: the key goes to that view, so the window's handlers see it first, and `run`
/// happens only if none takes it. False when a click picked the item, or the keyboard is
/// elsewhere (another view, an overlay panel): the caller runs it.
pub(super) fn defer_key(run: Arc<dyn Fn() + Send + Sync>) -> bool {
    let Some(mtm) = MainThreadMarker::new() else { return false };
    let Some(view) = rune_view() else { return false };
    // SAFETY: main thread (a menu action); the event, window and view are retained.
    unsafe {
        let app = NSApplication::sharedApplication(mtm);
        let Some(event) = app.currentEvent().filter(|e| e.r#type() == NSEventType::KeyDown) else { return false };
        UNHANDLED.with(|u| u.set(Some((None, Unhandled::Menu(run.clone())))));
        commit_composition(&view);
        view.keyDown(&event);
        // Nothing took the press (winit made no logical key of it): the item runs as before.
        if UNHANDLED.with(Cell::take).is_some() { run(); }
    }
    true
}

/// A standard item's action: on the key window's Rune view, else down the responder chain.
fn act(action: &str, sender: *mut AnyObject) {
    let Some(item) = standard::by_action(action) else { return };
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(view) = rune_view() else {
        // SAFETY: main thread; the sender is the menu item AppKit passed.
        unsafe {
            let _: bool = msg_send![&*NSApplication::sharedApplication(mtm), sendAction: objc2::runtime::Sel::register(action), to: std::ptr::null::<AnyObject>(), from: sender];
        }
        return;
    };
    // SAFETY: AppKit sends menu actions on the main thread; the view is a live Rune window's.
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { perform(&view, item) })).is_err() {
        eprintln!("rune: standard menu action panicked");
    }
}

unsafe fn perform(view: &NSView, item: &Standard) {
    // SAFETY: main thread (a menu action); the view, its window and the events are retained.
    unsafe {
        let mtm = MainThreadMarker::from(view);
        let window = view.window();
        let (kind, then) = match item.role {
            standard::Role::Close => (Some(NSWindowButton::NSWindowCloseButton), Some(Unhandled::Close)),
            standard::Role::Minimize => (Some(NSWindowButton::NSWindowMiniaturizeButton), Some(Unhandled::Minimize)),
            _ => (None, None),
        };
        // A titled panel can show an enabled miniaturize button, but Rune never minimizes one.
        let panel = window.as_ref().is_some_and(|w| w.isKindOfClass(NSPanel::class()));
        let button = !panel && window.as_ref().zip(kind).and_then(|(w, kind)| w.standardWindowButton(kind)).is_some_and(|b| b.isEnabled());
        let current = NSApplication::sharedApplication(mtm).currentEvent().filter(|e| e.r#type() == NSEventType::KeyDown);
        let route = standard::route(item, button, current.as_deref().map(key_down).as_ref());
        // winit hands the press to the host synchronously, which takes this; clear it anyway.
        UNHANDLED.with(|u| u.set(then.filter(|_| route.then_button).map(|then| (Some(item.key), then))));
        commit_composition(view);
        match current.filter(|_| route.current) {
            Some(event) => view.keyDown(&event),
            None => press(view, item, window.as_deref()),
        }
        UNHANDLED.with(|u| u.set(None));
    }
}

/// An IME composition (or a dead key's accent) in the view ends before the command, as in an
/// NSTextView: the input method commits it, so the text lands in the field first; one that
/// doesn't is dropped. Then the key reaches Rune instead of the input method, which would
/// otherwise swallow it as part of the composition.
unsafe fn commit_composition(view: &NSView) {
    // SAFETY: main thread; the view is a live WinitView, which implements NSTextInputClient.
    unsafe {
        let marked: bool = msg_send![view, hasMarkedText];
        if !marked { return; }
        // The input method answers with `insertText:`, which winit reports as `Ime::Commit`.
        let context: *mut AnyObject = msg_send![view, inputContext];
        if let Some(context) = context.as_ref() { let _: () = msg_send![context, discardMarkedText]; }
        // Back to winit's ground state whether or not it committed: right after a commit winit
        // treats the next key as part of it and drops it.
        let _: () = msg_send![view, unmarkText];
    }
}

fn key_down(event: &NSEvent) -> KeyDown {
    // SAFETY: reading a retained key event on the main thread.
    unsafe {
        let flags = event.modifierFlags();
        KeyDown {
            chars: event.charactersIgnoringModifiers().map(|s| s.to_string()).unwrap_or_default(),
            cmd: flags.contains(NSEventModifierFlags::NSEventModifierFlagCommand),
            shift: flags.contains(NSEventModifierFlags::NSEventModifierFlagShift),
            alt: flags.contains(NSEventModifierFlags::NSEventModifierFlagOption),
            ctrl: flags.contains(NSEventModifierFlags::NSEventModifierFlagControl),
        }
    }
}

/// A click picked the item (or its equivalent was remapped): press and release its ⌘-key in
/// the view, releasing with the modifiers actually held so Rune doesn't see ⌘ stuck down.
unsafe fn press(view: &NSView, item: &Standard, window: Option<&NSWindow>) {
    // SAFETY: main-thread AppKit calls; the made-up events are retained for the calls.
    unsafe {
        let number = window.map_or(0, |w| w.windowNumber());
        let key = if item.shift { item.key.to_ascii_uppercase() } else { item.key };
        let chars = NSString::from_str(&key.to_string());
        let time = NSProcessInfo::processInfo().systemUptime();
        let event = |kind, flags| NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            kind, NSPoint::new(0.0, 0.0), flags, time, number, None, &chars, &chars, false, item.key_code);
        let mut flags = NSEventModifierFlags::NSEventModifierFlagCommand;
        if item.shift { flags |= NSEventModifierFlags::NSEventModifierFlagShift; }
        if let Some(down) = event(NSEventType::KeyDown, flags) { view.keyDown(&down); }
        if let Some(up) = event(NSEventType::KeyUp, NSEvent::modifierFlags_class()) { view.keyUp(&up); }
    }
}
