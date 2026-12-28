use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use kelvin_ax::access::Level;
use serde_json::{Value, json};

use super::owner::{Ending, End};
use super::{Running, Seat, State, Work};
use crate::shell::attach::level::allow_every_level;
use crate::shell::open;

#[path = "../../../../cli/tests/common/watch.rs"]
mod watch;

use watch::{WORKER_IS_GONE_WITHIN, WorkerWatch};

const ENDLESS: &str = ".tran 10m 1000 0 1n";

fn opened(test: &str, fixture: &str) -> (State, impl Fn(u64, Option<Level>) -> Seat + use<>, PathBuf) {
    let mut s = State::blank();
    let (door, dir) = open_in(&mut s, test, fixture);
    (s, door, dir)
}

fn open_in(s: &mut State, test: &str, fixture: &str) -> (impl Fn(u64, Option<Level>) -> Seat + use<>, PathBuf) {
    let dir = crate::test_ref::scratch(&format!("attach-simulation-{test}"));
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/tests/fixtures").join(fixture);
    for file in std::fs::read_dir(from).unwrap().flatten() {
        std::fs::copy(file.path(), dir.join(file.file_name())).unwrap();
    }
    s.install(open::open(&dir.join(format!("{fixture}.kicad_sch")), s.look(), None).unwrap());
    allow_every_level(s);
    let door = s.agents.door();
    s.waker = Some(std::sync::Arc::new(|| {}));
    s.first_frame = true;
    (door, dir)
}

fn frame(s: &mut State) {
    let started = Instant::now();
    if s.engine_running() {
        s.hand_shown_board_over();
    } else {
        s.take_engine_back();
        s.agent_events();
        s.plugins_poll();
    }
    assert!(started.elapsed() < Duration::from_millis(500), "a frame waited {:?}", started.elapsed());
}

fn call(s: &mut State, agent: &Seat, tool: &str, args: Value) -> Receiver<Result<Value, String>> {
    let answer = agent.call(tool, args).unwrap();
    let started = Instant::now();
    s.agent_events();
    assert!(started.elapsed() < Duration::from_secs(1), "the call holds the window: {:?}", started.elapsed());
    answer
}

fn settle(s: &mut State, answer: &Receiver<Result<Value, String>>, most: Duration) -> Result<String, String> {
    let started = Instant::now();
    loop {
        frame(s);
        match answer.try_recv() {
            Ok(result) => return result.map(|value| value["text"].as_str().map_or_else(|| value.to_string(), str::to_owned)),
            Err(_) => assert!(started.elapsed() < most, "no answer in {most:?}: script {}, away {}, proposal {}, running {}", s.native.running(), s.away.is_some(), s.agents.pending.is_some(), s.agents.running.is_some()),
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn divided(said: &str) -> bool {
    let plain: String = said.chars().filter(|c| !c.is_whitespace()).collect();
    ["3", "3.0"].iter().any(|value| plain.contains(&format!("\"value\":{value}}}")) || plain.contains(&format!("\"value\":{value},")))
}

const LONGEST_START: Duration = Duration::from_secs(150);

static ONE_WORKER: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn contract_an_attached_agent_names_no_simulator_and_opens_no_other_simulation_route() {
    let (mut s, door, dir) = opened("refused", "sim-divider");
    let agent = door(1, None);
    let library = dir.join("marker.dll");
    std::fs::write(&library, "not a library").unwrap();
    let library = library.display().to_string();
    for (tool, args) in [
        ("query", json!({ "name": "sim.run", "args": { "ngspice": library, "command": ".op" } })),
        ("sim_run", json!({ "ngspice": library, "command": ".op" })),
        ("execute", json!({ "code": format!("return kelvin.sim.run({{command: '.op', ngspice: {library:?}}})") })),
    ] {
        let answer = call(&mut s, &agent, tool, args);
        let said = settle(&mut s, &answer, LONGEST_START).unwrap_err();
        assert!(said.contains("only the simulator that Kelvin found"), "{tool}: {said}");
    }
    let simulator = kelvin_engine::core::QUERIES.iter().filter(|def| def.effects.contains(&kelvin_engine::core::Effect::RunsSimulator)).map(|def| def.name);
    let (apart, closed): (Vec<_>, Vec<_>) = simulator.partition(|name| ["sim.run", "sim.signals", "sim.trace"].contains(name));
    assert_eq!((apart.len(), closed.len()), (3, 9), "{closed:?}");
    for name in closed {
        for (tool, args) in [("query".to_owned(), json!({ "name": name, "args": { "run": true } })), (name.replace('.', "_"), json!({ "run": true }))] {
            let answer = call(&mut s, &agent, &tool, args);
            let said = settle(&mut s, &answer, LONGEST_START).unwrap_err();
            assert!(said.contains("the simulator runs commands and loads libraries"), "{name} by {tool}: {said}");
        }
        let answer = call(&mut s, &agent, "execute", json!({ "code": format!("return kelvin.query({name:?}, {{}})") }));
        let said = settle(&mut s, &answer, LONGEST_START).unwrap_err();
        assert!(said.contains("not allowed in a script"), "{name}: {said}");
    }
}

#[test]
#[ignore = "release: needs the built kelvin program and the ngspice shared library"]
fn contract_every_route_of_an_attached_agent_simulates_in_the_worker_and_a_plugin_only_at_level_all() {
    let _alone = ONE_WORKER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (mut s, door, dir) = opened("numbers", "sim-divider");
    let agent = door(1, None);
    let made = |name: &str| dir.join(name).display().to_string().replace('\\', "/");
    for (tool, args) in [
        ("query", json!({ "name": "sim.run", "args": { "command": ".op" }, "format": "json" })),
        ("sim_run", json!({ "command": ".op" })),
        ("execute", json!({ "code": "return kelvin.sim.run({command: '.op', signals: ['V(/out)']}).operating_points", "format": "json" })),
        ("execute", json!({ "code": "return kelvin.sim.run({command: '.op', signals: ['V(/out)']}).operating_points", "format": "json", "preview": true })),
    ] {
        let answer = call(&mut s, &agent, tool, args);
        let said = settle(&mut s, &answer, LONGEST_START).unwrap();
        assert!(said.contains("V(/out)") && divided(&said), "{tool}: {said}");
    }
    let attack = |name: &str| format!(".op\n.control\nshell echo ran > {}\n.endc", made(name));
    for (tool, args) in [
        ("query", json!({ "name": "sim.run", "args": { "command": attack("made-query") } })),
        ("sim_signals", json!({ "command": attack("made-signals") })),
        ("execute", json!({ "code": format!("return kelvin.sim.run({{command: {:?}}})", attack("made-script")) })),
        ("execute", json!({ "code": format!("return kelvin.sim.run({{command: {:?}}})", attack("made-preview")), "preview": true })),
    ] {
        let answer = call(&mut s, &agent, tool, args);
        drop(settle(&mut s, &answer, LONGEST_START));
    }
    std::fs::write(dir.join("sim-divider.kicad_pcb"), BOARD).unwrap();
    let simulates = |name: &str| format!("try {{ kelvin.sim.run({{command: {:?}}}) }} catch (e) {{}}\nconst v = kelvin.sim.run({{command: '.op', signals: ['V(/out)']}}).operating_points.find(p => p.name === 'V(/out)').value;", attack(name));
    let shows = "return {shapes: [], facts: [`preview ${v}`], problems: []}";
    let test = json!({ "action": "test", "id": "two", "format": "json" });
    two_scripts(&dir, &format!("{} return `main ${{v}}`", simulates("made-main")), &format!("{} {shows}", simulates("made-preview")));
    for (action, shown) in [("run", &["main 3"][..]), ("test", &["main 3", "preview 3"])] {
        let answer = call(&mut s, &agent, "plugin", json!({ "action": action, "id": "two", "format": "json" }));
        let said = settle(&mut s, &answer, LONGEST_START).unwrap();
        assert!(shown.iter().all(|shown| said.contains(shown)), "{action}: {said}");
    }
    let made: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|file| file.file_name()).filter(|name| name.to_string_lossy().starts_with("made")).collect();
    assert!(made.is_empty(), "{made:?}");

    drop(agent);
    let agent = door(1, Some(Level::Project));
    for (main, preview) in [(simulates("made-main"), "return {shapes: [], facts: [], problems: []}".to_owned()), ("return 1".to_owned(), format!("{} {shows}", simulates("made-preview")))] {
        two_scripts(&dir, &main, &preview);
        let answer = call(&mut s, &agent, "plugin", test.clone());
        let said = settle(&mut s, &answer, LONGEST_START).unwrap_or_else(|refused| refused);
        assert!(said.contains("needs level all"), "{said}");
    }
}

#[test]
#[ignore = "release: needs the built kelvin program and the ngspice shared library"]
fn contract_a_long_simulation_leaves_the_window_free_and_ends_with_its_agent() {
    let _alone = ONE_WORKER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (mut s, door, dir) = opened("endless", "sim-lowpass");
    let mut agent = door(1, None);
    let sheet = dir.join("sim-lowpass.kicad_sch");
    let on_disk = std::fs::read(&sheet).unwrap();
    let edit = kelvin_engine::core::Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "R1", "field": "Note", "value": "not saved" }] }) };
    s.engine.as_mut().unwrap().apply_batch(&[edit]).unwrap();
    let state = |s: &State| {
        let engine = s.engine.as_ref().unwrap();
        (engine.revision(), s.unsaved_work(), engine.design().render(kelvin_engine::core::DocId::Screen(0)))
    };
    let edited = state(&s);
    assert!(edited.1 && edited.2.contains("not saved"));
    let endless = json!({ "name": "sim.run", "args": { "command": ENDLESS } });
    let answer = call(&mut s, &agent, "query", endless.clone());
    assert!(s.agents.running.is_some());
    let until = Instant::now() + Duration::from_secs(4);
    while Instant::now() < until {
        let frame = Instant::now();
        s.agent_events();
        s.engine.as_ref().unwrap().query("history", &json!({})).unwrap();
        assert!(frame.elapsed() < Duration::from_millis(100), "a frame waited {:?}", frame.elapsed());
        std::thread::sleep(Duration::from_millis(5));
    }
    let worker = WorkerWatch::of_the_running_worker();
    let asked = Instant::now();
    agent.cancel();
    assert_eq!(settle(&mut s, &answer, Duration::from_secs(3)), Err("cancelled by the client".into()));
    let answered = asked.elapsed();
    let ended = worker.ended_since(asked);
    assert!(ended < WORKER_IS_GONE_WITHIN, "answered after {answered:?}, process gone after {ended:?}");
    assert_eq!(state(&s), edited);

    std::fs::write(dir.join("sim-lowpass.kicad_pcb"), BOARD).unwrap();
    let script = format!("return kelvin.sim.run({{command: '{ENDLESS}', timeout: 100}})");
    let test = json!({ "action": "test", "id": "two" });
    for (tool, args, main, end) in [
        ("query", endless, "", End::Left),
        ("execute", json!({ "code": script }), "", End::Left),
        ("execute", json!({ "code": script }), "", End::Cancelled),
        ("plugin", test.clone(), &script, End::Left),
        ("plugin", test.clone(), &script, End::Cancelled),
        ("plugin", test, "return 1", End::Cancelled),
    ] {
        two_scripts(&dir, main, &script);
        let answer = call(&mut s, &agent, tool, args);
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until {
            frame(&mut s);
            std::thread::sleep(Duration::from_millis(5));
        }
        let worker = WorkerWatch::of_the_running_worker();
        assert_eq!(answer.try_recv(), Err(TryRecvError::Empty), "{tool} still runs");
        assert!(!s.engine_running(), "{tool}: the window has its engine while the worker runs");
        let asked = Instant::now();
        match end {
            End::Left => {
                drop(agent);
                agent = door(1, None);
            }
            _ => agent.cancel(),
        }
        assert!(settle(&mut s, &answer, Duration::from_secs(3)).is_err(), "{tool} ends with its agent");
        let answered = asked.elapsed();
        let ended = worker.ended_since(asked);
        assert!(ended < WORKER_IS_GONE_WITHIN, "{tool}: answered after {answered:?}, process gone after {ended:?}");
        while s.agents.running.is_some() || s.runs_plugin_for(1) {
            assert!(asked.elapsed() < WORKER_IS_GONE_WITHIN, "{tool}: an exchange is left or a next phase began");
            frame(&mut s);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(state(&s), edited);
    }
    assert_eq!(std::fs::read(&sheet).unwrap(), on_disk);
    drop(agent);
    the_stop_key_ends_a_waiting_script(&script);
}

fn the_stop_key_ends_a_waiting_script(script: &str) {
    let mut rt = crate::shell::layout_tests::runtime(1200.0, 800.0);
    let mut agent = None;
    rt.update(|s: &mut State, _| {
        let (door, _) = open_in(s, "stop-key", "sim-lowpass");
        s.manager.shown = false;
        agent = Some((door(1, None), door(2, None)));
    });
    let (agent, other) = agent.unwrap();
    let answer = agent.call("execute", json!({ "code": script })).unwrap();
    let until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < until {
        rt.frame(1.0 / 60.0);
        std::thread::sleep(Duration::from_millis(5));
    }
    let worker = WorkerWatch::of_the_running_worker();
    assert_eq!(answer.try_recv(), Err(TryRecvError::Empty), "the script waits for its simulation");
    let refused = other.call("query", json!({ "name": "sim.run", "args": { "command": ".op" } })).unwrap();
    rt.frame(1.0 / 60.0);
    assert!(refused.try_recv().unwrap().unwrap_err().contains("unfinished edits"), "another agent's simulation does not see the draft of the script");
    let stop = crate::shell::edit_tail_tests::key_of(&rt.state, "kelvin.Agent.stop");
    let asked = Instant::now();
    rt.key(stop);
    let answered = loop {
        rt.frame(1.0 / 60.0);
        match answer.recv_timeout(Duration::from_millis(5)) {
            Err(_) if asked.elapsed() < Duration::from_secs(3) => {}
            answered => break answered,
        }
    };
    assert_eq!(answered, Ok(Err(End::Stopped.words().to_owned())));
    let ended = worker.ended_since(asked);
    assert!(ended < WORKER_IS_GONE_WITHIN, "process gone after {ended:?}");
}

const BOARD: &str = "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (net 0 \"\"))\n";

pub(super) fn two_scripts(dir: &Path, main: &str, preview: &str) {
    let plugin = kelvin_plugins::project_plugins(dir).join("two");
    std::fs::create_dir_all(&plugin).unwrap();
    let manifest = "id = \"two\"\nname = \"Two\"\nversion = \"0.1.0\"\ndescription = \"\"\nentry = \"index.js\"\npreview = \"preview.js\"\nmounts = [\"mcp\"]\npermissions = [\"schematic.read\", \"programs.open\"]\n";
    std::fs::write(plugin.join("kelvin-plugin.toml"), manifest).unwrap();
    std::fs::write(plugin.join("index.js"), main).unwrap();
    std::fs::write(plugin.join("preview.js"), preview).unwrap();
    kelvin_plugins::trust(&plugin).unwrap();
}

#[test]
fn contract_a_plugin_test_ends_with_its_agent_at_once_and_starts_no_next_phase() {
    let (mut s, door, dir) = opened("test-owner", "sim-divider");
    std::fs::write(dir.join("sim-divider.kicad_pcb"), BOARD).unwrap();
    two_scripts(&dir, "while (true) {}", "while (true) {}");
    let test = json!({ "action": "test", "id": "two" });
    let asks = |s: &mut State, session: u64| {
        let agent = door(session, None);
        let answer = agent.call("plugin", test.clone()).unwrap();
        s.agent_events();
        (agent, answer)
    };
    let (one, first) = asks(&mut s, 1);
    let (two, second) = asks(&mut s, 2);
    let until = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < until {
        frame(&mut s);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!((first.try_recv(), second.try_recv()), (Err(TryRecvError::Empty), Err(TryRecvError::Empty)), "both scripts run");
    let gone = |s: &mut State, session: u64| {
        let started = Instant::now();
        while s.runs_plugin_for(session) {
            assert!(started.elapsed() < Duration::from_secs(4), "the test of agent {session} goes on");
            frame(s);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    one.cancel();
    s.agent_events();
    assert_eq!(first.try_recv(), Ok(Err("cancelled by the client".to_owned())));
    assert_eq!(second.try_recv(), Err(TryRecvError::Empty));
    gone(&mut s, 1);
    let (three, third) = asks(&mut s, 3);
    assert!(s.release_session(3, 1e9).is_none(), "an agent whose test runs stays with its project");

    let (let_go, held) = channel::<()>();
    let job = Work::start(std::thread::Builder::new(), None, move || {
        let _ = held.recv();
        Default::default()
    })
    .unwrap();
    s.agents.running = Some(Running { session: 9, ending: std::sync::Arc::<Ending>::default(), job });
    drop(two);
    s.agent_events();
    assert_eq!(second.try_recv(), Ok(Err(End::Left.words().to_owned())), "the end does not wait for the call of another agent");
    assert_eq!(third.try_recv(), Err(TryRecvError::Empty));
    drop(let_go);
    gone(&mut s, 2);
    drop(three);
    s.agent_events();
    gone(&mut s, 3);
}
