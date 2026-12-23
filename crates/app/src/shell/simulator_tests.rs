use std::path::{Path, PathBuf};

use super::{State, View};
use crate::simulator::sim;

fn demo_path() -> &'static str {
    crate::test_ref::demo("simulation/sallen_key")
}

fn demo_copy(name: &str) -> (PathBuf, State) {
    let source = Path::new(demo_path());
    kelvin_engine::sim::simulator::ngspice::Ngspice::locate().expect("the simulator tests need libngspice: KELVIN_NGSPICE names it");
    let directory = crate::test_ref::scratch(&format!("simulator-test-{name}"));
    for entry in std::fs::read_dir(source).unwrap().filter_map(Result::ok).filter(|e| e.path().is_file()) {
        std::fs::copy(entry.path(), directory.join(entry.file_name())).unwrap();
    }
    let mut s = State::blank();
    s.install(super::open::open(&directory.join("sallen_key.kicad_pro"), s.look(), None).unwrap());
    s.set_view(View::Schematic);
    (directory, s)
}

#[test]
fn a_run_that_cannot_plot_reports_its_cause_once_and_keeps_the_ngspice_log() {
    let (directory, mut s) = demo_copy("bogus");
    s.open_simulator();
    sim(&mut s).command = rune::TextEdit::new(".bogus");
    s.simulator_run();
    let simulator = s.simulator.as_ref().unwrap();
    assert!(simulator.error.is_none() && simulator.missing.is_none());
    let run = simulator.run.as_ref().unwrap();
    assert_eq!(run.problems, vec!["A Custom analysis has no plot.".to_string()]);
    assert!(!run.log.is_empty() && run.traces.is_empty());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
#[ignore = "release: each case spawns a real ngspice run on a copied demo; numeric traces are independently checked but far too costly per edit"]
fn a_long_run_stops_on_request_and_keeps_the_plot_that_the_run_had_reached() {
    let (directory, mut s) = demo_copy("stop");
    s.open_simulator();
    s.simulator_run();
    let before = s.simulator.as_ref().unwrap().run.clone();
    assert!(before.is_some());
    sim(&mut s).command = rune::TextEdit::new(".tran 1 1001 1000 1n");
    s.simulator_start();
    assert!(s.simulator.as_ref().unwrap().running.is_some());
    std::thread::sleep(std::time::Duration::from_millis(300));
    s.simulator_stop();
    s.simulator_wait();
    let simulator = s.simulator.as_ref().unwrap();
    assert!(simulator.running.is_none() && simulator.stopped && simulator.error.is_none(), "running {}, stopped {}, error {:?}", simulator.running.is_some(), simulator.stopped, simulator.error);
    assert!(simulator.run == before || simulator.run.as_ref().is_some_and(|run| run.command == ".tran 1 1001 1000 1n"), "the plot is the earlier one or the part of the stopped run");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_compatibility_mode_of_the_form_is_kept_and_reaches_the_run() {
    let (directory, mut s) = demo_copy("compat");
    s.open_simulator();
    s.simulator_run();
    s.simulator_analysis_open(false);
    assert_eq!(sim(&mut s).analysis.as_ref().unwrap().choice("options.compat"), "4", "PSpice and LTSpice is the default of KiCad");
    s.simulator_analysis_choose("options.compat", "5");
    s.simulator_analysis_apply();
    assert_eq!(sim(&mut s).compat, 5);
    let simulator = s.simulator.as_ref().unwrap();
    assert!(simulator.error.is_none(), "{:?}", simulator.error);
    assert!(simulator.run.as_ref().unwrap().log.iter().any(|line| line == "Note: Compatibility modes selected: hs a"), "{:?}", simulator.run.as_ref().unwrap().log);
    s.simulator_analysis_open(false);
    assert_eq!(sim(&mut s).analysis.as_ref().unwrap().choice("options.compat"), "5");
    let _ = std::fs::remove_dir_all(&directory);
}

fn schematic_copy(name: &str) -> (PathBuf, State) {
    let source = Path::new(demo_path());
    let directory = crate::test_ref::scratch(&format!("simulator-test-{name}"));
    for entry in std::fs::read_dir(source).unwrap().filter_map(Result::ok).filter(|e| e.path().is_file()) {
        std::fs::copy(entry.path(), directory.join(entry.file_name())).unwrap();
    }
    let mut s = State::blank();
    s.install(super::open::open(&directory.join("sallen_key.kicad_pro"), s.look(), None).unwrap());
    s.set_view(View::Schematic);
    (directory, s)
}

#[test]
fn the_user_signals_are_written_into_the_workbook_and_come_back_with_open_workbook() {
    let (directory, mut s) = schematic_copy("usersignal-file");
    s.open_simulator();
    for expression in ["V(/out) * 2", "abs(V(/out))"] {
        sim(&mut s).signal_input = rune::TextEdit::new(expression);
        s.simulator_add_user_signal();
    }
    s.simulator_remove_user_signal(1);
    sim(&mut s).signal_input = rune::TextEdit::new("sqrt(V(/out))");
    s.simulator_add_user_signal();
    s.simulator_save_workbook();
    let saved = std::fs::read_to_string(directory.join("sallen_key.wbk")).unwrap();
    let at = saved.find("\"user_defined_signals\"").expect("the workbook holds the signals");
    let list = &saved[at..at + saved[at..].find(']').unwrap()];
    assert!(list.contains("V(/out) * 2") && list.contains("sqrt(V(/out))") && !list.contains("abs("), "{list}");
    sim(&mut s).user_signals.clear();
    s.simulator_open_workbook();
    assert_eq!(sim(&mut s).user_signals, ["V(/out) * 2", "sqrt(V(/out))"]);
    let _ = std::fs::remove_dir_all(&directory);
}
