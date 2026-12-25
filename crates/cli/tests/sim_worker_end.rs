use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use kelvin_engine::sim::worker::{Limits, Request, Stop};
use serde_json::json;

#[path = "common/sim.rs"]
mod sim;
#[path = "common/watch.rs"]
mod watch;

use sim::*;
use watch::{WORKER_IS_GONE_WITHIN, WorkerWatch};

#[test]
fn contract_the_worker_process_is_gone_after_a_cancel_and_the_deadline_and_an_analysis_ends_at_its_timeout() {
    let (engine, folder) = project("end", "sim-divider");
    let request = Request::of(&engine, "probe.hang", json!({})).unwrap();
    let cancel = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let running = scope.spawn(|| {
            let said = run(&request, &folder, limits(), &|| cancel.load(Ordering::Relaxed));
            (said, Instant::now())
        });
        let worker = WorkerWatch::of_the_running_worker();
        assert!(worker.0.try_recv() == Err(std::sync::mpsc::TryRecvError::Empty));
        let asked = Instant::now();
        cancel.store(true, Ordering::Relaxed);
        let (said, answered) = running.join().unwrap();
        let ended = worker.ended_since(asked);
        assert_eq!(said, Err(Stop::Cancelled));
        let answered = answered - asked;
        assert!(answered < Duration::from_secs(1) && ended < WORKER_IS_GONE_WITHIN, "answered after {answered:?}, process gone after {ended:?}");
    });

    let whole_call = Duration::from_secs(12);
    let started = Instant::now() - Duration::from_secs(2);
    let limits = Limits::since(started, whole_call, 2048 * MB);
    std::thread::scope(|scope| {
        let running = scope.spawn(|| (run(&request, &folder, limits, &|| false), started.elapsed()));
        let worker = WorkerWatch::of_the_running_worker();
        let (said, answered) = running.join().unwrap();
        let ended = worker.ended_since(started);
        assert!(matches!(&said, Err(Stop::Broken(why)) if why.contains("did not finish within 12 s")), "{said:?}");
        assert!(answered >= whole_call && answered < whole_call + Duration::from_secs(1), "the time before the start counts: {answered:?}");
        assert!(ended < whole_call + WORKER_IS_GONE_WITHIN, "process gone after {ended:?}");
    });

    let (endless, sheet) = project("timeout", "sim-lowpass");
    let analysis = Request::of(&endless, "sim.run", json!({ "command": ".tran 10m 1000 0 1n", "timeout": 5 })).unwrap();
    let said = run(&analysis, &sheet, Limits::since(Instant::now(), Duration::from_secs(120), 2048 * MB), &|| false);
    assert!(matches!(said, Err(Stop::Failed(_))), "the timeout of the analysis ends it, not the end of the call: {said:?}");
}
