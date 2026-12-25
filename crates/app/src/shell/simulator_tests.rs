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
    crate::shell::scene_dir::copy_files(source, &directory).unwrap();
    let mut s = crate::shell::test_support::opened(directory.join("sallen_key.kicad_pro"));
    s.set_view(View::Schematic);
    (directory, s)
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
