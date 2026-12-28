use std::sync::mpsc::{Receiver, RecvError, channel};
use std::sync::{Arc, Weak};
use std::thread::Builder;

use rune::Waker;

pub(crate) struct Work<T> {
    result: Receiver<T>,
    running: Weak<()>,
}

impl<T: Send + 'static> Work<T> {
    pub(crate) fn start(builder: Builder, waker: Option<Waker>, work: impl FnOnce() -> T + Send + 'static) -> std::io::Result<Work<T>> {
        let (send, result) = channel();
        let runs = Arc::new(());
        let running = Arc::downgrade(&runs);
        builder.spawn(move || {
            let _ = send.send(work());
            drop(runs);
            if let Some(wake) = waker {
                wake();
            }
        })?;
        Ok(Work { result, running })
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.running.strong_count() == 0
    }

    pub(crate) fn join(self) -> Result<T, RecvError> {
        self.result.recv()
    }
}
