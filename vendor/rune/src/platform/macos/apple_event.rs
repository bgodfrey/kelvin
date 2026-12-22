//! Apple event handlers, of classes of Rune's own, for what AppKit would otherwise tell the app
//! delegate: reopening (`rapp`), quitting (`quit`) and opening documents (`odoc`). winit's
//! delegate answers none of them, and Rune adds nothing to winit's classes. A handler made
//! here replaces AppKit's own for that event, so it is installed after AppKit's launch has
//! installed the defaults, and again whenever the caller asks.

use std::collections::HashMap;
use std::sync::Mutex;

use objc2::runtime::{AnyClass, AnyObject, ClassBuilder, NSObject, Sel};
use objc2::{ClassType, class, msg_send, sel};

pub(crate) type Handler = unsafe extern "C" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject);

const fn code(name: &[u8; 4]) -> u32 { u32::from_be_bytes(*name) }

pub(crate) const CORE: u32 = code(b"aevt");
pub(crate) const REOPEN: u32 = code(b"rapp");
pub(crate) const QUIT: u32 = code(b"quit");
pub(crate) const OPEN_DOCUMENTS: u32 = code(b"odoc");
pub(crate) const DIRECT_OBJECT: u32 = code(b"----");
const ERROR_NUMBER: u32 = code(b"errn");
const USER_CANCELED: i32 = -128;

/// The handler objects made so far, by class name. The event manager doesn't retain them, so each
/// lives for the process.
static OBJECTS: Mutex<Option<HashMap<&'static str, usize>>> = Mutex::new(None);

/// Makes `handler` the app's handler of the Apple event (`class`, `id`), through an object of the
/// class `name`. Main thread only; false when it can't.
pub(crate) fn install(name: &'static str, class: u32, id: u32, handler: Handler) -> bool {
    if objc2_foundation::MainThreadMarker::new().is_none() { return false; }
    let selector = sel!(handleAppleEvent:withReplyEvent:);
    let object = {
        let mut objects = OBJECTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let objects = objects.get_or_insert_with(HashMap::new);
        match objects.get(name) {
            Some(&object) => object as *mut AnyObject,
            None => {
                let class = AnyClass::get(name).or_else(|| {
                    let mut builder = ClassBuilder::new(name, NSObject::class())?;
                    // SAFETY: the function takes the two event descriptors, as the selector does.
                    unsafe { builder.add_method(selector, handler); }
                    Some(builder.register())
                });
                let Some(class) = class else { return false };
                // SAFETY: `new` on an NSObject subclass; the +1 reference is kept for the process.
                let object: *mut AnyObject = unsafe { msg_send![class, new] };
                objects.insert(name, object as usize);
                object
            }
        }
    };
    // SAFETY: Foundation calls on the main thread, with the handler alive for the process.
    unsafe {
        let manager: *mut AnyObject = msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
        let Some(manager) = manager.as_ref() else { return false };
        let _: () = msg_send![manager, setEventHandler: object, andSelector: selector, forEventClass: class, andEventID: id];
    }
    true
}

/// Answers an event's reply with "user canceled", which refuses a logout, restart or shutdown.
///
/// # Safety
/// `reply` is the reply descriptor AppKit passed, or nil.
pub(crate) unsafe fn refuse(reply: *mut AnyObject) {
    // SAFETY: the caller's; the descriptor class method returns an autoreleased object.
    unsafe {
        let Some(reply) = reply.as_ref() else { return };
        let number: *mut AnyObject = msg_send![class!(NSAppleEventDescriptor), descriptorWithInt32: USER_CANCELED];
        let _: () = msg_send![reply, setParamDescriptor: number, forKeyword: ERROR_NUMBER];
    }
}
