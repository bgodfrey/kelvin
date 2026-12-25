use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use super::lockfile::{Lockfile, lock_info, lock_path};
use super::platform::{host_name, user_id};

const CLAIMANT: &str = "KELVIN_LOCK_CLAIMANT";
const ROUNDS: usize = 1500;

struct Claimant {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Claimant {
    fn start() -> Claimant {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "project::lock_race_tests::claimant_process", "--nocapture", "--test-threads=1"])
            .env(CLAIMANT, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Claimant { input: child.stdin.take().unwrap(), output: BufReader::new(child.stdout.take().unwrap()), child }
    }

    fn send(&mut self, line: &str) {
        writeln!(self.input, "{line}").unwrap();
    }

    fn report(&mut self, marker: &str) -> bool {
        let mut line = String::new();
        while !line.contains(marker) {
            line.clear();
            assert_ne!(self.output.read_line(&mut line).unwrap(), 0, "the claimant process ended without a report");
        }
        line.trim_end().ends_with("true")
    }

    fn claim(&mut self, file: &Path, start: Option<u128>) -> &mut Claimant {
        match start {
            Some(nanos) => self.send(&format!("claim {} {nanos}", file.display())),
            None => self.send(&format!("claim {}", file.display())),
        }
        self
    }

    fn finish(mut self) {
        drop(self.input);
        std::io::copy(&mut self.output, &mut std::io::sink()).unwrap();
        self.child.wait().unwrap();
    }
}

fn now_nanos() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
}

fn take_over(lock: &mut Lockfile) {
    lock.reclaim(true);
}

#[test]
fn claimant_process() {
    if std::env::var_os(CLAIMANT).is_none() {
        return;
    }
    let mut held = Vec::new();
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut words = line.split(' ');
        match words.next() {
            Some("claim") => {
                let file = PathBuf::from(words.next().unwrap());
                if let Some(start) = words.next() {
                    let start: u128 = start.parse().unwrap();
                    while now_nanos() < start {
                        std::hint::spin_loop();
                    }
                }
                let mut lock = Lockfile::new(&file);
                if !lock.valid() && lock.is_locked_by_me() && !lock.held_by_other_process() {
                    take_over(&mut lock);
                }
                writeln!(std::io::stdout(), "claimant valid={}", lock.valid()).unwrap();
                held.push(lock);
            }
            Some("release") => {
                held.clear();
                writeln!(std::io::stdout(), "claimant released=true").unwrap();
            }
            _ => {}
        }
    }
}

fn stale_lock(file: &Path) {
    std::fs::write(file, "(kicad_pcb)").unwrap();
    std::fs::write(lock_path(file), lock_info(&user_id(), &host_name())).unwrap();
}

#[test]
fn two_claimants_that_both_passed_the_probe_do_not_both_take_a_dead_owners_lock() {
    let root = crate::test_ref::scratch("lock-race");
    let file = root.join("board.kicad_pcb");
    stale_lock(&file);
    let mut first = Lockfile::new(&file);
    assert!(!first.valid() && first.is_locked_by_me() && !first.held_by_other_process());
    let mut second = Claimant::start();
    assert!(second.claim(&file, None).report("claimant valid="), "the second process takes the lock while the first is between its probe and its takeover");
    take_over(&mut first);
    let both_own_it = first.valid();
    second.finish();
    assert!(!both_own_it, "the first process also owns the lock the second one holds");
}

#[test]
fn processes_that_claim_one_project_lock_at_the_same_instant_never_both_own_it() {
    let root = crate::test_ref::scratch("lock-stress");
    let (mut first, mut second) = (Claimant::start(), Claimant::start());
    let mut both = Vec::new();
    for round in 0..ROUNDS {
        let file = root.join(format!("board{round}.kicad_pcb"));
        if round % 2 == 1 {
            stale_lock(&file);
        } else {
            std::fs::write(&file, "(kicad_pcb)").unwrap();
        }
        let start = Some(now_nanos() + 1_000_000);
        first.claim(&file, start);
        second.claim(&file, start);
        if first.report("claimant valid=") && second.report("claimant valid=") {
            both.push(round);
        }
        first.send("release");
        second.send("release");
        first.report("claimant released=");
        second.report("claimant released=");
    }
    first.finish();
    second.finish();
    let from_no_lock = both.iter().filter(|round| *round % 2 == 0).count();
    assert!(both.is_empty(), "both processes owned the lock in {} of {ROUNDS} rounds: {from_no_lock} that started with no lock file, {} that started from a dead owner's lock", both.len(), both.len() - from_no_lock);
}
