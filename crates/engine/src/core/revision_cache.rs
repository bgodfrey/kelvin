use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub struct RevisionCache<T>(Mutex<Option<(u64, Arc<T>)>>);

impl<T> Default for RevisionCache<T> {
    fn default() -> Self {
        RevisionCache(Mutex::new(None))
    }
}

impl<T> std::fmt::Debug for RevisionCache<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RevisionCache")
    }
}

impl<T> RevisionCache<T> {
    fn lock(&self) -> MutexGuard<'_, Option<(u64, Arc<T>)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn prepare(&self, revision: u64, build: impl FnOnce() -> T) {
        self.prepare_from(revision, |_| Arc::new(build()));
    }

    pub(super) fn prepare_from(&self, revision: u64, build: impl FnOnce(Option<(u64, Arc<T>)>) -> Arc<T>) {
        let mut guard = self.lock();
        if guard.as_ref().is_some_and(|(built_at, _)| *built_at >= revision) {
            return;
        }
        let previous = guard.take();
        *guard = Some((revision, build(previous)));
    }

    pub(super) fn get_from(&self, revision: u64, build: impl FnOnce(Option<(u64, Arc<T>)>) -> Arc<T>) -> Arc<T> {
        let mut guard = self.lock();
        if let Some((built_at, value)) = guard.as_ref()
            && *built_at == revision
        {
            return value.clone();
        }
        let previous = guard.take();
        let value = build(previous);
        *guard = Some((revision, value.clone()));
        value
    }

    pub(super) fn forget_after(&self, revision: u64) {
        let mut guard = self.lock();
        if guard.as_ref().is_some_and(|(built_at, _)| *built_at > revision) {
            *guard = None;
        }
    }

    pub(super) fn take(&self, revision: u64) -> Option<Arc<T>> {
        let mut guard = self.lock();
        if guard.as_ref().is_some_and(|(built_at, _)| *built_at == revision) {
            return guard.take().map(|(_, value)| value);
        }
        None
    }

    pub fn get(&self, revision: u64, build: impl FnOnce() -> T) -> Arc<T> {
        self.get_from(revision, |_| Arc::new(build()))
    }

    pub fn peek(&self, revision: u64) -> Option<Arc<T>> {
        let guard = self.lock();
        guard.as_ref().filter(|(built_at, _)| *built_at == revision).map(|(_, value)| value.clone())
    }

    pub fn put(&self, revision: u64, value: T) {
        *self.lock() = Some((revision, Arc::new(value)));
    }
}
