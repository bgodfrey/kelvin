use std::cell::{Cell, RefCell};

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    static TOUCHES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub fn touch(kind: &str, what: impl FnOnce() -> String) {
    if WATCHING.with(Cell::get) {
        TOUCHES.with(|touches| touches.borrow_mut().push(format!("{kind}: {}", what())));
    }
}

pub fn watching<T>(work: impl FnOnce() -> T) -> (T, Vec<String>) {
    let before = WATCHING.with(|watching| watching.replace(true));
    let kept = TOUCHES.with(|touches| std::mem::take(&mut *touches.borrow_mut()));
    let result = work();
    WATCHING.with(|watching| watching.set(before));
    let found = TOUCHES.with(|touches| std::mem::replace(&mut *touches.borrow_mut(), kept));
    (result, found)
}
