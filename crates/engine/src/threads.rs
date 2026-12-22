use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::thread::{Builder, JoinHandle};

type Task = Box<dyn FnOnce() + Send>;

pub struct Worker {
    name: &'static str,
    queue: Option<Option<Sender<Task>>>,
}

struct Shared<T> {
    result: Mutex<Option<std::thread::Result<T>>>,
    ready: Condvar,
    finished: AtomicBool,
}

pub struct Job<T>(Arc<Shared<T>>);

impl<T> Job<T> {
    pub fn is_finished(&self) -> bool {
        self.0.finished.load(Ordering::Acquire)
    }

    pub fn join(self) -> std::thread::Result<T> {
        let mut result = self.0.result.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(done) = result.take() {
                return done;
            }
            result = self.0.ready.wait(result).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Worker {
    pub fn new(name: &'static str) -> Worker {
        Worker { name, queue: None }
    }

    pub fn warm(&mut self) {
        if self.queue.is_none() {
            let (send, tasks) = channel::<Task>();
            let started = Builder::new().name(self.name.to_owned()).spawn(move || tasks.into_iter().for_each(|task| task()));
            self.queue = Some(started.ok().map(|_| send));
        }
    }

    pub fn queue<T: Send + 'static>(&mut self, work: impl FnOnce() -> T + Send + 'static) -> Job<T> {
        self.warm();
        let shared = Arc::new(Shared { result: Mutex::new(None), ready: Condvar::new(), finished: AtomicBool::new(false) });
        let held = shared.clone();
        let task: Task = Box::new(move || {
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            *held.result.lock().unwrap_or_else(PoisonError::into_inner) = Some(done);
            held.finished.store(true, Ordering::Release);
            held.ready.notify_all();
        });
        match self.queue.as_ref().and_then(Option::as_ref) {
            Some(send) => {
                if let Err(failed) = send.send(task) {
                    (failed.0)();
                }
            }
            None => task(),
        }
        Job(shared)
    }
}

pub fn panic_message(payload: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "no message".to_owned()
    }
}

pub fn spawn_or_give_back_with_stack<T, F>(name: &str, stack_size: usize, work: F) -> Result<JoinHandle<T>, F>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    start(Builder::new().name(name.to_owned()).stack_size(stack_size), work)
}

pub fn spawn_or_give_back<T, F>(name: &str, work: F) -> Result<JoinHandle<T>, F>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    start(Builder::new().name(name.to_owned()), work)
}

fn start<T, F>(builder: Builder, work: F) -> Result<JoinHandle<T>, F>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let slot = Arc::new(Mutex::new(Some(work)));
    let held = slot.clone();
    let started = builder.spawn(move || {
        let work = held.lock().unwrap_or_else(PoisonError::into_inner).take();
        work.expect("the work is taken once")()
    });
    started.map_err(|_| slot.lock().unwrap_or_else(PoisonError::into_inner).take().expect("a thread that did not start left the work behind"))
}

pub struct DropLater<T: Send + 'static>(Option<T>);

impl<T: Send + 'static> DropLater<T> {
    pub fn new(value: T) -> DropLater<T> {
        DropLater(Some(value))
    }

    pub fn into_inner(mut self) -> T {
        self.0.take().expect("a value is held until it is taken or dropped")
    }
}

impl<T: Send + 'static> std::ops::Deref for DropLater<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0.as_ref().expect("a value is held until it is taken or dropped")
    }
}

impl<T: Send + 'static> std::ops::DerefMut for DropLater<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.0.as_mut().expect("a value is held until it is taken or dropped")
    }
}

impl<T: Send + 'static> Drop for DropLater<T> {
    fn drop(&mut self) {
        if let Some(value) = self.0.take() {
            drop_later(value);
        }
    }
}

pub struct Pending<T>(std::sync::mpsc::Receiver<T>);

pub fn pooled<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Pending<T> {
    let (sender, receiver) = std::sync::mpsc::channel();
    rayon::spawn(move || {
        let _ = sender.send(work());
    });
    Pending(receiver)
}

impl<T> Pending<T> {
    pub fn wait(self) -> T {
        loop {
            match self.0.try_recv() {
                Ok(value) => return value,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    if rayon::yield_now().is_none() {
                        return self.0.recv().expect("pooled work sends its result");
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => panic!("pooled work sends its result"),
            }
        }
    }
}

pub fn lower_priority() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST};
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
    }
}

const BACKGROUND_STACK: usize = 16 << 20;

pub fn background_pool() -> &'static rayon::ThreadPool {
    static POOL: OnceLock<rayon::ThreadPool> = OnceLock::new();
    POOL.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .stack_size(BACKGROUND_STACK)
            .thread_name(|index| format!("kelvin-background-{index}"))
            .start_handler(|_| lower_priority())
            .build()
            .expect("the background thread pool starts")
    })
}

pub fn run_on_thread_or_here(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(work) = spawn_or_give_back(name, work) {
        work();
    }
}

pub fn drop_later<T: Send + 'static>(value: T) {
    static WORKER: OnceLock<Option<std::sync::mpsc::Sender<Box<dyn Send>>>> = OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (send, receive) = std::sync::mpsc::channel::<Box<dyn Send>>();
        let started = Builder::new().name("kelvin-drop".into()).spawn(move || {
            for value in receive {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(value)));
            }
        });
        started.ok().map(|_| send)
    });
    match worker {
        Some(send) => {
            if let Err(std::sync::mpsc::SendError(value)) = send.send(Box::new(value)) {
                drop(value);
            }
        }
        None => drop(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worker_runs_its_jobs_in_order_on_one_thread_and_survives_a_job_that_panics() {
        let mut worker = Worker::new("kelvin-test-worker");
        worker.warm();
        let first = worker.queue(|| std::thread::current().name().map(str::to_owned));
        let broken = worker.queue(|| -> u8 { panic!("a job fails") });
        let last = worker.queue(|| std::thread::current().name().map(str::to_owned));
        assert_eq!(first.join().unwrap().as_deref(), Some("kelvin-test-worker"));
        assert!(broken.join().is_err());
        let last_name = last.join().unwrap();
        assert_eq!(last_name.as_deref(), Some("kelvin-test-worker"));
    }

    #[test]
    fn a_value_held_for_a_later_drop_is_dropped_on_another_thread() {
        let (sender, receiver) = std::sync::mpsc::channel();
        struct Probe(std::sync::mpsc::Sender<Option<String>>);
        impl Drop for Probe {
            fn drop(&mut self) {
                let _ = self.0.send(std::thread::current().name().map(str::to_owned));
            }
        }
        let held = DropLater::new(Probe(sender));
        drop(held);
        assert_eq!(receiver.recv().unwrap().as_deref(), Some("kelvin-drop"));
        let kept = DropLater::new(vec![1, 2, 3]);
        assert_eq!(kept.len(), 3);
        assert_eq!(kept.into_inner(), vec![1, 2, 3]);
    }

    struct Counted {
        dropped: Arc<std::sync::atomic::AtomicUsize>,
        on: Arc<Mutex<std::collections::HashSet<(std::thread::ThreadId, Option<String>)>>>,
    }

    impl Drop for Counted {
        fn drop(&mut self) {
            let thread = std::thread::current();
            self.on.lock().unwrap().insert((thread.id(), thread.name().map(str::to_owned)));
            self.dropped.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    fn wait_for(counter: &std::sync::atomic::AtomicUsize, count: usize) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while counter.load(std::sync::atomic::Ordering::SeqCst) < count && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn a_hundred_values_dropped_later_are_all_dropped_by_one_worker_thread() {
        let dropped = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let on = Arc::new(Mutex::new(std::collections::HashSet::new()));
        for _ in 0..100 {
            drop_later(Counted { dropped: dropped.clone(), on: on.clone() });
        }
        wait_for(&dropped, 100);
        assert_eq!(dropped.load(std::sync::atomic::Ordering::SeqCst), 100);
        let on = on.lock().unwrap();
        assert_eq!(on.len(), 1, "every drop ran on the same thread: {on:?}");
        assert_eq!(on.iter().next().unwrap().1.as_deref(), Some("kelvin-drop"));
    }

    #[test]
    fn a_value_whose_drop_panics_does_not_stop_the_worker_or_the_caller() {
        struct Panics;
        impl Drop for Panics {
            fn drop(&mut self) {
                panic!("a drop that panics");
            }
        }
        drop(DropLater::new(Panics));
        drop_later(Panics);
        let dropped = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        drop(DropLater::new(Counted { dropped: dropped.clone(), on: Arc::default() }));
        wait_for(&dropped, 1);
        assert_eq!(dropped.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn a_panicking_destructor_is_printed_and_leaves_the_exit_code_of_the_process() {
        const CHILD: &str = "KELVIN_PANICKING_DROP_CHILD";
        if std::env::var_os(CHILD).is_some() {
            struct Panics;
            impl Drop for Panics {
                fn drop(&mut self) {
                    panic!("a drop that panics in a child process");
                }
            }
            drop(DropLater::new(Panics));
            let dropped = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            drop_later(Counted { dropped: dropped.clone(), on: Arc::default() });
            wait_for(&dropped, 1);
            std::process::exit(7);
        }
        let name = format!("{}::a_panicking_destructor_is_printed_and_leaves_the_exit_code_of_the_process", module_path!());
        let name = name.split_once("::").expect("the module path starts with the crate").1;
        let child = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", name, "--nocapture"]).env(CHILD, "1").output().unwrap();
        let errors = String::from_utf8_lossy(&child.stderr);
        assert!(errors.contains("a drop that panics in a child process"), "{errors}");
        assert_eq!(child.status.code(), Some(7), "{errors}");
    }

    #[test]
    fn a_started_thread_runs_the_work_and_a_failed_start_gives_it_back() {
        let handle = spawn_or_give_back("kelvin-test", || std::thread::current().name().map(str::to_owned)).ok().expect("a thread starts");
        assert_eq!(handle.join().unwrap().as_deref(), Some("kelvin-test"));

        let counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = counter.clone();
        let work = move || {
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            7
        };
        let Err(given_back) = start(Builder::new().stack_size(usize::MAX >> 1), work) else { panic!("a stack of that size cannot start") };
        assert_eq!(counter.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert_eq!(given_back(), 7);
        assert_eq!(counter.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
}
