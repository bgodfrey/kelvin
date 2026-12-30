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
fn a_panic_in_one_zone_reaches_the_caller_and_no_zone_that_reads_it_runs() {
    use crate::pcb::board::Board;
    use crate::pcb::connectivity::algo::cache_zone_fill_triangulation;
    use crate::pcb::layer::F_CU;

    let board = Board::default();
    let waiting = std::sync::OnceLock::new();
    let successors = vec![vec![1], Vec::new(), Vec::new(), Vec::new()];
    let in_degree: Vec<AtomicUsize> = [0, 1, 0, 0].into_iter().map(AtomicUsize::new).collect();
    let finished = Mutex::new(Vec::new());
    let work = |item: usize| {
        if item == 0 {
            cache_zone_fill_triangulation(&board, item, F_CU, Vec::new(), |_| {
                waiting.get_or_init(|| board.zone_triangulations.pending_triangulation(&[]).unwrap());
                panic!("zone 0 fails");
            });
        }
        finished.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(item);
    };
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_dag(&successors, &in_degree, &[0, 2, 3], &work)));
    assert!(outcome.is_err());
    assert!(matches!(waiting.get().unwrap().get(), Some(None)));
    assert!(board.zone_triangulations.pending_triangulation(&[]).is_none());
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

#[test]
fn a_pool_thread_that_steals_a_zone_with_the_outlines_it_already_triangulates_finishes() {
    use crate::pcb::board::Board;
    use crate::pcb::connectivity::algo::cache_zone_fill_triangulation;
    use crate::pcb::layer::F_CU;

    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let board = Board::default();
        let mut stolen = false;
        inner_pool().install(|| {
            cache_zone_fill_triangulation(&board, 0, F_CU, Vec::new(), |_| {
                cache_zone_fill_triangulation(&board, 1, F_CU, Vec::new(), |_| stolen = true);
            });
        });
        sender.send((stolen, board.zone_triangulations.entries().len())).unwrap();
    });
    assert_eq!(receiver.recv_timeout(Duration::from_secs(10)), Ok((true, 2)));
}
