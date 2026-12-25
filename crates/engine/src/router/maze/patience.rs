use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Clone, Debug, Default)]
pub struct Patience(Arc<AtomicBool>);

impl Patience {
    pub fn end(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn renew(&self) {
        self.0.store(false, Ordering::Relaxed);
    }

    pub(in crate::router) fn is_out(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}
