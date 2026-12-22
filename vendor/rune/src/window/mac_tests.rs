use super::*;

#[test]
fn the_titlebar_guard_is_a_class_of_its_own_and_leaves_nsview_alone() {
    use objc2::ffi;
    let guard = guard_class().expect("AppKit is linked");
    assert_eq!(guard.name(), GUARD_CLASS);
    let view = AnyClass::get("NSView").unwrap();
    unsafe {
        let selector = sel!(mouseDownCanMoveWindow).as_ptr();
        let before = ffi::class_getInstanceMethod(view as *const AnyClass as *const _, selector);
        assert_eq!(ffi::class_getSuperclass(guard as *const AnyClass as *const _), view as *const AnyClass as *const _);
        let instance: Retained<AnyObject> = msg_send_id![msg_send_id![guard, alloc], init];
        let moves: Bool = msg_send![&*instance, mouseDownCanMoveWindow];
        assert!(!moves.as_bool());
        let first: Bool = msg_send![&*instance, acceptsFirstMouse: std::ptr::null::<AnyObject>()];
        assert!(first.as_bool());
        assert_eq!(ffi::class_getInstanceMethod(view as *const AnyClass as *const _, selector), before);
    }
}
