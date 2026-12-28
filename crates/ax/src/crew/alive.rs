use std::path::PathBuf;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

const EVERY: Duration = Duration::from_millis(500);

pub struct Alive {
    end: Option<(Sender<()>, JoinHandle<()>)>,
}

impl Alive {
    pub fn during_a_call(file: PathBuf) -> Alive {
        if let Some(folder) = file.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let (send, receive) = channel::<()>();
        let thread = std::thread::Builder::new().name("kelvin-crew-alive".into()).spawn(move || {
            loop {
                let touched = std::fs::write(&file, b"");
                if touched.is_err() || receive.recv_timeout(EVERY) != Err(RecvTimeoutError::Timeout) {
                    break;
                }
            }
        });
        Alive { end: thread.ok().map(|thread| (send, thread)) }
    }
}

impl Drop for Alive {
    fn drop(&mut self) {
        if let Some((send, thread)) = self.end.take() {
            drop(send);
            let _ = thread.join();
        }
    }
}
