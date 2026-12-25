use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use rayon::prelude::*;

use super::run_dag;
use crate::pcb::zone_fill::inner_pool;

thread_local! {
    static RUNNING_HERE: Cell<usize> = const { Cell::new(0) };
}

fn no_dependencies(count: usize) -> (Vec<Vec<usize>>, Vec<AtomicUsize>, Vec<usize>) {
    (vec![Vec::new(); count], (0..count).map(|_| AtomicUsize::new(0)).collect(), (0..count).collect())
}

#[test]
fn a_zone_waiting_on_the_inner_pool_never_runs_another_zone_on_its_stack() {
    let (successors, in_degree, seeds) = no_dependencies(256);
    let deepest = AtomicUsize::new(0);
    let work = |_: usize| {
        let depth = RUNNING_HERE.with(|running| {
            running.set(running.get() + 1);
            running.get()
        });
        deepest.fetch_max(depth, Ordering::Relaxed);
        inner_pool().install(|| {
            std::thread::sleep(Duration::from_millis(2));
            (0..256u64).into_par_iter().map(|i| i * i).sum::<u64>()
        });
        RUNNING_HERE.with(|running| running.set(running.get() - 1));
    };
    run_dag(&successors, &in_degree, &seeds, &work);
    assert_eq!(deepest.load(Ordering::Relaxed), 1);
}

#[test]
fn every_zone_runs_once_and_after_the_zones_it_reads() {
    let successors = vec![vec![2], vec![2, 3], vec![4], vec![4], Vec::new()];
    let in_degree: Vec<AtomicUsize> = [0, 0, 2, 1, 2].into_iter().map(AtomicUsize::new).collect();
    let finished = Mutex::new(Vec::new());
    let work = |item: usize| finished.lock().expect("no test panics").push(item);
    run_dag(&successors, &in_degree, &[1, 0], &work);
    let finished = finished.into_inner().expect("no test panics");
    let at = |item: usize| finished.iter().position(|&done| done == item).expect("each zone runs");
    assert_eq!(finished.len(), 5);
    assert!(at(0) < at(2) && at(1) < at(2) && at(1) < at(3) && at(2) < at(4) && at(3) < at(4));
}

#[test]
fn a_panic_in_one_zone_reaches_the_caller_and_no_zone_that_reads_it_runs() {
    let successors = vec![vec![1], Vec::new(), Vec::new(), Vec::new()];
    let in_degree: Vec<AtomicUsize> = [0, 1, 0, 0].into_iter().map(AtomicUsize::new).collect();
    let finished = Mutex::new(Vec::new());
    let work = |item: usize| {
        assert_ne!(item, 0, "zone 0 fails");
        finished.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(item);
    };
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_dag(&successors, &in_degree, &[0, 2, 3], &work)));
    assert!(outcome.is_err());
    assert!(!finished.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner()).contains(&1));
}

#[test]
fn an_inner_pool_thread_has_room_for_the_fills_of_every_zone_thread_nested_on_it() {
    let zone_threads = rayon::ThreadPoolBuilder::new().num_threads(32).stack_size(256 << 10).build().expect("the test pool starts");
    let (successors, in_degree, seeds) = no_dependencies(1024);
    let deepest = AtomicUsize::new(0);
    let work = |_: usize| {
        inner_pool().install(|| {
            let depth = RUNNING_HERE.with(|running| {
                running.set(running.get() + 1);
                running.get()
            });
            deepest.fetch_max(depth, Ordering::Relaxed);
            let frame = std::hint::black_box([depth as u8; 192 << 10]);
            rayon::join(|| std::thread::sleep(Duration::from_millis(1)), || std::thread::sleep(Duration::from_millis(20)));
            std::hint::black_box(&frame);
            RUNNING_HERE.with(|running| running.set(running.get() - 1));
        });
    };
    zone_threads.install(|| run_dag(&successors, &in_degree, &seeds, &work));
    eprintln!("deepest nesting on an inner pool thread: {}", deepest.load(Ordering::Relaxed));
}
