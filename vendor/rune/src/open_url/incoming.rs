//! Receiving links the system opens with this app (`myapp://...`): `App::on_open_url`, and
//! files the system opens with it on macOS (a double-clicked document, a Dock drop):
//! `App::on_open_file`.
//!
//! winit 0.30 doesn't forward them, so on macOS Rune listens for the get-URL Apple event itself
//! (`kInternetEventClass`/`kAEGetURL`) and for the open-documents event (`odoc`), through handler
//! objects of its own classes; nothing is added to winit's app delegate. The event loop
//! installs both before it starts (`prepare`; a window that listens installs the open-documents
//! one again, since AppKit's launch replaces it with its own) and keeps the links and files that arrive until a
//! window whose app has the hook starts (`listen`), so the link or file that launched the app
//! arrives too, whichever window has the hook. Once every window has started (`settle`), the
//! get-URL handler goes again if none had a hook. An app that installed its own handler before
//! the loop keeps it unless one of its windows has the hook.
//!
//! The first listening window that's still running with the hook receives the arrival; when
//! it goes the next one does. An arrival becomes an `AppHandle::update` running the hook: it
//! runs before the window's first frame when it arrived first, in arrival order on the main
//! thread in a normal transaction (state commits and the window redraws), and wakes an idle
//! loop. The link or path is passed through as the system gave it; it comes from outside the
//! app, so the hook must parse and validate it.
//!
//! Windows hands a link to a new process as a launch argument: the links among the first
//! process's arguments are kept as the launching link is on macOS, and `single_instance` sends
//! a later launch's links and file paths here from the first process's pipe (`instance`); the
//! first process's own file arguments are not delivered again, as `rune::extra_args()` keeps
//! them. Links that arrive before the loop starts are kept too. Linux does the same through a
//! Unix socket. iOS (winit owns the scene delegate) is a follow-up.
// The web build runs no native window, so nothing here is reached there.
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]
use std::sync::{Arc, Mutex};

use crate::app::{App, AppHandle};
use crate::el::Tx;

/// `App::on_open_url`'s hook.
pub(crate) type OnOpenUrl<S> = fn(&mut S, &str, &mut Tx);

/// `App::on_open_file`'s hook.
pub(crate) type OnOpenFile<S> = fn(&mut S, &std::path::Path, &mut Tx);

/// What the system opened with the app: a link, or a file.
#[derive(Clone)]
enum Incoming {
    Link(String),
    File(std::path::PathBuf),
}

/// A listening window's sink: delivers an arrival to its hook, returning whether it had the
/// hook for that kind (the inbox then keeps the arrival for a later window instead).
type Sink = Arc<dyn Fn(Incoming) -> bool + Send + Sync>;

/// The platform's get-URL handler and file delivery.
pub(crate) trait Glue {
    /// Something else (the app itself) already handles get-URL events.
    fn handled_elsewhere(&self) -> bool;
    /// Makes Rune's handler the one; false when it can't (off the main thread, another platform).
    fn install(&self) -> bool;
    fn remove(&self);
    /// Makes the files the system opens with the app arrive here (macOS; Windows and Linux
    /// deliver them without a handler).
    fn install_documents(&self) {}
}

/// Where a link or file goes, from launch until every window has started.
enum Funnel {
    /// Nothing installed here (or the handler can't be): an arrival is kept for the first
    /// window whose app has the hook, as on Windows before the loop starts.
    Unprepared { kept: Vec<Incoming> },
    /// The get-URL handler is Rune's; arrivals wait here for the first window with the hook.
    Launch { kept: Vec<Incoming> },
    /// A window listens: an arrival goes to the first listener still running that has its
    /// hook, in start order. One no listener takes is kept for a later window until every
    /// window has started (`accepting`); after that it is dropped.
    Listening { listeners: Vec<(u64, Sink)>, kept: Vec<Incoming>, accepting: bool },
    /// No handler is installed and no window listens: an arrival is dropped.
    Closed,
}

struct State {
    funnel: Funnel,
    next: u64,
}

/// Where links go.
pub(crate) struct Inbox {
    state: Mutex<State>,
}

impl Inbox {
    pub(crate) const fn new() -> Self {
        Inbox { state: Mutex::new(State { funnel: Funnel::Unprepared { kept: Vec::new() }, next: 0 }) }
    }

    /// Before the event loop: install the handlers and keep arrivals until a window listens,
    /// unless something else handles links already.
    pub(crate) fn prepare(&self, glue: &dyn Glue) {
        glue.install_documents();
        let mut state = self.state.lock().unwrap();
        state.funnel = match std::mem::replace(&mut state.funnel, Funnel::Closed) {
            Funnel::Unprepared { kept } if !glue.handled_elsewhere() && glue.install() => Funnel::Launch { kept },
            funnel => funnel,
        };
    }

    /// The links the app was launched with, ahead of any that arrived since.
    #[cfg_attr(not(any(target_os = "windows", target_os = "linux")), allow(dead_code))]
    pub(crate) fn launched(&self, urls: Vec<String>) {
        if urls.is_empty() { return; }
        let mut state = self.state.lock().unwrap();
        let links = urls.into_iter().map(Incoming::Link);
        if let Funnel::Unprepared { kept } | Funnel::Launch { kept } = &mut state.funnel { kept.splice(0..0, links); }
    }

    /// Sends arrivals to `app`'s hooks while the returned guard lives, after the arrivals
    /// kept so far, if the app has either hook. Installs the get-URL handler if `prepare`
    /// didn't.
    pub(crate) fn listen<S: 'static>(&'static self, app: &App<S>, glue: &dyn Glue) -> Option<Listening> {
        let url_hook = app.on_open_url;
        let file_hook = app.on_open_file;
        if url_hook.is_none() && file_hook.is_none() { return None; }
        if file_hook.is_some() { glue.install_documents(); }
        let mut state = self.state.lock().unwrap();
        let (mut listeners, kept, accepting) = match std::mem::replace(&mut state.funnel, Funnel::Closed) {
            // `Listening` and `Launch` already have the handlers; `Unprepared` and `Closed`
            // install them here.
            Funnel::Listening { listeners, kept, accepting } => (listeners, kept, accepting),
            Funnel::Launch { kept } => (Vec::new(), kept, true),
            Funnel::Unprepared { kept } => {
                if !glue.install() {
                    state.funnel = Funnel::Unprepared { kept };
                    return None;
                }
                (Vec::new(), kept, true)
            }
            Funnel::Closed => {
                if !glue.install() {
                    state.funnel = Funnel::Closed;
                    return None;
                }
                (Vec::new(), Vec::new(), true)
            }
        };
        let handle: AppHandle<S> = app.handle();
        let sink: Sink = Arc::new(move |incoming: Incoming| match incoming {
            Incoming::Link(url) => match url_hook {
                Some(hook) => { handle.update(move |s, tx| hook(s, &url, tx)); true }
                None => false,
            },
            Incoming::File(path) => match file_hook {
                Some(hook) => { handle.update(move |s, tx| hook(s, &path, tx)); true }
                None => false,
            },
        });
        let id = state.next;
        state.next += 1;
        listeners.push((id, sink));
        state.funnel = Funnel::Listening { listeners: listeners.clone(), kept: Vec::new(), accepting };
        drop(state);
        let mut retained = Vec::new();
        for incoming in kept {
            if !deliver(&listeners, &incoming) { retained.push(incoming); }
        }
        if !retained.is_empty()
            && let Ok(mut state) = self.state.lock()
            && let Funnel::Listening { kept, .. } = &mut state.funnel {
            kept.splice(0..0, retained);
        }
        Some(Listening { inbox: self, id })
    }

    /// Every window has started: stop keeping arrivals, and remove the get-URL handler if
    /// none listens.
    pub(crate) fn settle(&self, glue: &dyn Glue) {
        let mut state = self.state.lock().unwrap();
        state.funnel = match std::mem::replace(&mut state.funnel, Funnel::Closed) {
            Funnel::Listening { listeners, .. } if !listeners.is_empty() => {
                Funnel::Listening { listeners, kept: Vec::new(), accepting: false }
            }
            Funnel::Launch { .. } | Funnel::Listening { .. } => { glue.remove(); Funnel::Closed },
            Funnel::Unprepared { .. } | Funnel::Closed => Funnel::Closed,
        };
    }

    /// A link arrived.
    #[cfg_attr(not(any(test, target_os = "macos", target_os = "windows", target_os = "linux")), allow(dead_code))]
    pub(crate) fn receive(&self, url: String) { self.arrive(Incoming::Link(url)); }

    /// An arrival: to the first listener with its hook, kept before one exists (or for a
    /// later window, until every window has started), else dropped.
    #[cfg_attr(not(any(test, target_os = "macos", target_os = "windows", target_os = "linux")), allow(dead_code))]
    fn arrive(&self, incoming: Incoming) {
        let listeners = {
            let mut state = self.state.lock().unwrap();
            match &mut state.funnel {
                Funnel::Unprepared { kept } | Funnel::Launch { kept } => {
                    kept.push(incoming);
                    return;
                }
                Funnel::Listening { listeners, .. } => listeners.clone(),
                Funnel::Closed => return,
            }
        };
        if deliver(&listeners, &incoming) { return; }
        let mut state = self.state.lock().unwrap();
        if let Funnel::Listening { kept, accepting, .. } = &mut state.funnel
            && *accepting {
            kept.push(incoming);
        }
    }
}

/// Hands an arrival to the first listener with its hook, in start order.
fn deliver(listeners: &[(u64, Sink)], incoming: &Incoming) -> bool {
    listeners.iter().any(|(_, sink)| sink(incoming.clone()))
}

/// A window's place among the listeners, held by its host; dropping it stops its links.
pub(crate) struct Listening {
    inbox: &'static Inbox,
    id: u64,
}

impl Drop for Listening {
    fn drop(&mut self) {
        if let Ok(mut state) = self.inbox.state.lock()
            && let Funnel::Listening { listeners, .. } = &mut state.funnel {
            listeners.retain(|(id, _)| *id != self.id);
        }
    }
}

static INBOX: Inbox = Inbox::new();

struct Native;

impl Glue for Native {
    fn handled_elsewhere(&self) -> bool { platform::handled_elsewhere() }
    fn install(&self) -> bool { platform::install() }
    fn remove(&self) { platform::remove() }
    fn install_documents(&self) { platform::install_documents() }
}

/// Before the event loop starts (see the module docs).
pub(crate) fn prepare() {
    INBOX.prepare(&Native);
    #[cfg(target_os = "macos")]
    mac::observe_launch();
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    INBOX.launched(super::instance::launch_links());
}

/// A link from a later launch of the app (Windows, Linux, `single_instance`).
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(crate) fn receive(url: String) { INBOX.receive(url); }

/// A file from a later launch of the app (Windows, Linux, `single_instance`).
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(crate) fn receive_file(path: std::path::PathBuf) { INBOX.arrive(Incoming::File(path)); }

/// For a starting window: its app's links, while the guard lives.
pub(crate) fn listen<S: 'static>(app: &App<S>) -> Option<Listening> { INBOX.listen(app, &Native) }

/// After every window at launch has started.
pub(crate) fn settle() { INBOX.settle(&Native); }

#[cfg(target_os = "macos")]
use mac as platform;

/// Windows and Linux: links and files come in launch arguments and down `single_instance`'s
/// pipe or socket, so there is no handler to install, and nothing else can have taken it.
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod platform {
    pub(super) fn handled_elsewhere() -> bool { false }
    pub(super) fn install() -> bool { true }
    pub(super) fn remove() {}
    pub(super) fn install_documents() {}
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod platform {
    pub(super) fn handled_elsewhere() -> bool { false }
    pub(super) fn install() -> bool { false }
    pub(super) fn remove() {}
    pub(super) fn install_documents() {}
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::c_void;
    use std::sync::OnceLock;
    use objc2::rc::autoreleasepool;
    use objc2::runtime::{AnyClass, AnyObject, ClassBuilder, NSObject, Sel};
    use objc2::{ClassType, class, msg_send, sel};
    use objc2_foundation::{MainThreadMarker, NSString, NSURL};
    use crate::platform::macos::apple_event;

    /// `'GURL'`: `kInternetEventClass` and `kAEGetURL`.
    const GET_URL: u32 = u32::from_be_bytes(*b"GURL");
    /// `'----'`: `keyDirectObject`, the event's URL string.
    const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        fn AEGetEventHandler(class: u32, id: u32, handler: *mut *const c_void, refcon: *mut *mut c_void, system: u8) -> i16;
    }

    /// The URL string of a get-URL event.
    pub(super) fn url_of(event: &AnyObject) -> Option<String> {
        // SAFETY: `event` is an NSAppleEventDescriptor; both messages are nil-safe and return
        // an autoreleased object or nil, released with the pool.
        autoreleasepool(|_| unsafe {
            let param: *mut AnyObject = msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT];
            let string: *mut NSString = msg_send![param.as_ref()?, stringValue];
            Some(string.as_ref()?.to_string())
        })
    }

    extern "C" fn get_url(_: &AnyObject, _: Sel, event: *mut AnyObject, _reply: *mut AnyObject) {
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: AppKit passes the event, or nil.
            if let Some(url) = unsafe { event.as_ref() }.and_then(url_of) { super::INBOX.receive(url); }
        }));
        if caught.is_err() { eprintln!("rune: open-url handler panicked"); }
    }

    /// The open-documents Apple event (`odoc`): each file URL in its direct object is a file.
    unsafe extern "C" fn open_documents(_: *mut AnyObject, _: Sel, event: *mut AnyObject, _reply: *mut AnyObject) {
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            autoreleasepool(|_| {
                // SAFETY: AppKit passes the event, or nil.
                let Some(event) = (unsafe { event.as_ref() }) else { return };
                // SAFETY: Foundation reads of a live descriptor, which return autoreleased objects or nil.
                unsafe {
                    let list: *mut AnyObject = msg_send![event, paramDescriptorForKeyword: apple_event::DIRECT_OBJECT];
                    let Some(list) = list.as_ref() else { return };
                    let count: isize = msg_send![list, numberOfItems];
                    let items: Vec<*mut AnyObject> = if count == 0 { vec![list as *const AnyObject as *mut AnyObject] }
                        else { (1..=count).map(|i| msg_send![list, descriptorAtIndex: i]).collect() };
                    for item in items {
                        let Some(item) = item.as_ref() else { continue };
                        let url: *mut NSURL = msg_send![item, fileURLValue];
                        let Some(url) = url.as_ref() else { continue };
                        let path = url.filePathURL().and_then(|url| url.path());
                        if let Some(path) = path { super::INBOX.arrive(super::Incoming::File(path.to_string().into())); }
                    }
                }
            })
        }));
        if caught.is_err() { eprintln!("rune: open-documents handler panicked"); }
    }

    pub(super) fn observe_launch() {
        let block = block2::RcBlock::new(|_: *mut AnyObject| install_documents());
        unsafe {
            let center: *mut AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
            let _: *mut AnyObject = msg_send![center, addObserverForName: objc2_app_kit::NSApplicationWillFinishLaunchingNotification,
                object: std::ptr::null::<AnyObject>(), queue: std::ptr::null::<AnyObject>(), usingBlock: &*block];
        }
    }

    /// Makes Rune's object the handler of open-documents Apple events, which replaces AppKit's
    /// own. Main thread only.
    pub(super) fn install_documents() {
        if !apple_event::install("RuneOpenDocumentsHandler", apple_event::CORE, apple_event::OPEN_DOCUMENTS, open_documents) {
            eprintln!("rune: could not take over the open-documents event");
        }
    }

    pub(super) fn handled_elsewhere() -> bool {
        let (mut handler, mut refcon) = (std::ptr::null(), std::ptr::null_mut());
        // SAFETY: reads the installed handler into the two out-pointers; 0 is noErr.
        unsafe { AEGetEventHandler(GET_URL, GET_URL, &mut handler, &mut refcon, 0) == 0 }
    }

    /// Rune's handler object, made once and never released (the event manager doesn't retain it).
    fn handler() -> Option<*mut AnyObject> {
        static HANDLER: OnceLock<usize> = OnceLock::new();
        let made = *HANDLER.get_or_init(|| {
            const NAME: &str = "RuneOpenUrlHandler";
            let class = AnyClass::get(NAME).or_else(|| {
                let mut builder = ClassBuilder::new(NAME, NSObject::class())?;
                // SAFETY: the function matches `handleGetURLEvent:withReplyEvent:` (two objects, void).
                unsafe { builder.add_method(sel!(handleGetURLEvent:withReplyEvent:), get_url as extern "C" fn(_, _, _, _)); }
                Some(builder.register())
            });
            let Some(class) = class else { return 0 };
            // SAFETY: `new` on an NSObject subclass; the +1 reference is kept for the process.
            let made: *mut AnyObject = unsafe { msg_send![class, new] };
            made as usize
        });
        (made != 0).then_some(made as *mut AnyObject)
    }

    fn manager() -> *mut AnyObject {
        // SAFETY: a class method returning the process's shared manager.
        unsafe { msg_send![class!(NSAppleEventManager), sharedAppleEventManager] }
    }

    /// Makes Rune's object the handler of get-URL Apple events. Main thread only.
    pub(super) fn install() -> bool {
        if MainThreadMarker::new().is_none() { return false; }
        let Some(handler) = handler() else { return false };
        // SAFETY: Foundation calls on the main thread, with the handler alive for the process.
        autoreleasepool(|_| unsafe {
            let Some(manager) = manager().as_ref() else { return false };
            let _: () = msg_send![manager, setEventHandler: handler, andSelector: sel!(handleGetURLEvent:withReplyEvent:),
                forEventClass: GET_URL, andEventID: GET_URL];
            true
        })
    }

    pub(super) fn remove() {
        if MainThreadMarker::new().is_none() { return; }
        // SAFETY: Foundation calls on the main thread.
        autoreleasepool(|_| unsafe {
            if let Some(manager) = manager().as_ref() {
                let _: () = msg_send![manager, removeEventHandlerForEventClass: GET_URL, andEventID: GET_URL];
            }
        })
    }
}

#[cfg(test)]
#[path = "incoming_tests.rs"]
mod tests;
