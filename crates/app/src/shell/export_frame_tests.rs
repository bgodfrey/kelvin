use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kelvin_engine::frame_guard::watching;

use super::keymap::Action;
use super::palette::{form, form_export};
use super::{State, View};

const FRAME_MS: f64 = 16.0;
const HELD_MS: f64 = 250.0;

#[cfg(unix)]
fn thread_cpu_ms() -> f64 {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    assert_eq!(unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) }, 0);
    time.tv_sec as f64 * 1000.0 + time.tv_nsec as f64 / 1e6
}

#[cfg(windows)]
fn thread_cpu_ms() -> f64 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> isize;
        fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32;
    }
    let cycles = || {
        let mut cycles = 0u64;
        assert_ne!(unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut cycles) }, 0);
        cycles as f64
    };
    static PER_MS: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    let per_ms = PER_MS.get_or_init(|| {
        let round = |_| {
            let (started, before) = (Instant::now(), cycles());
            while started.elapsed() < Duration::from_millis(20) {
                std::hint::spin_loop();
            }
            (cycles() - before) / (started.elapsed().as_secs_f64() * 1000.0)
        };
        (0..5).map(round).fold(1.0, f64::max)
    });
    cycles() / per_ms
}

#[derive(Clone, Copy, Default)]
pub(super) struct Took {
    wall: f64,
    cpu: f64,
}

pub(super) fn timed(work: impl FnOnce()) -> Took {
    let (wall, cpu) = (Instant::now(), thread_cpu_ms());
    work();
    Took { cpu: thread_cpu_ms() - cpu, wall: wall.elapsed().as_secs_f64() * 1000.0 }
}

#[derive(Clone, Copy)]
struct Case {
    name: &'static str,
    view: View,
    action: Action,
    output: &'static str,
    choose: &'static [(&'static str, &'static str)],
}

const fn board(name: &'static str, action: Action, output: &'static str) -> Case {
    Case { name, view: View::Board, action, output, choose: &[] }
}

const fn sheet(name: &'static str, action: Action, output: &'static str, choose: &'static [(&'static str, &'static str)]) -> Case {
    Case { name, view: View::Schematic, action, output, choose }
}

const fn model(name: &'static str, output: &'static str, choose: &'static [(&'static str, &'static str)]) -> Case {
    Case { name, view: View::Board, action: Action::ExportStep, output, choose }
}

const VRML: Case = board("vrml", Action::ExportVrml, "board.wrl");

const CASES: [Case; 20] = [
    VRML,
    board("idf", Action::ExportIdf, "board.emn"),
    board("hyperlynx", Action::ExportHyperlynx, "board.hyp"),
    board("dsn", Action::ExportSpecctraDsn, "board.dsn"),
    board("report", Action::GenerateReport, ""),
    board("cmp", Action::ExportCmp, "board.cmp"),
    board("board-bom", Action::GeneratePcbBom, "board.csv"),
    model("step", "board.step", &[]),
    model("glb", "board.glb", &[("format", "GLB (Binary glTF)")]),
    model("stl", "board.stl", &[("format", "STL")]),
    model("studio-glb", "studio.glb", &[("format", super::export_studio::STUDIO_GLB)]),
    model("pcb3d", "board.pcb3d", &[("format", super::export_studio::PCB3D)]),
    sheet("sch-pdf", Action::Plot, "", &[("format", "pdf")]),
    sheet("sch-svg", Action::Plot, "", &[("format", "svg")]),
    sheet("sch-dxf", Action::Plot, "", &[("format", "dxf")]),
    sheet("sch-ps", Action::Plot, "", &[("format", "post")]),
    sheet("sch-print", Action::Print, "", &[]),
    sheet("sch-bom", Action::GenerateBom, "bom.csv", &[]),
    sheet("netlist-plugin", Action::ExportNetlist, "", &[("format", "plugin")]),
    sheet("netlist", Action::ExportNetlist, "", &[]),
];

fn open_case(s: &mut State, case: &Case, directory: &Path) {
    s.palette.form = None;
    s.set_view(case.view);
    s.run(case.action);
    let form = s.palette.form.as_mut().unwrap_or_else(|| panic!("{}: the export form opens", case.name));
    for (name, value) in case.choose {
        form.choose(name, value);
    }
    form::check(s);
    let output = if case.output.is_empty() { directory.to_path_buf() } else { directory.join(case.output) };
    let export = s.palette.form.as_mut().and_then(|form| form.export.as_mut()).expect("an export form");
    export.path = rune::TextEdit::new(output.to_string_lossy().into_owned());
    form::check(s);
}

fn said(s: &State) -> String {
    s.ui.toasts.iter().map(|toast| format!("{}: {}", toast.title, toast.detail)).collect::<Vec<_>>().join(" | ")
}

fn outcome(s: &State) -> String {
    match s.palette.form.as_ref().map(|form| &form.outcome) {
        Some(form::Outcome::Failed(message)) => message.clone(),
        _ => said(s),
    }
}

fn drain(s: &mut State) {
    let started = Instant::now();
    while !s.palette.exports.is_empty() {
        form_export::poll(s);
        assert!(started.elapsed().as_secs() < 3600, "the export did not end");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn move_something(s: &mut State) {
    let engine = s.engine.as_mut().unwrap();
    let footprint = engine.design().pcb().footprints[0].uuid.to_string();
    engine.apply_batch(&[kelvin_engine::core::Call { command: "item.move".into(), args: serde_json::json!({ "ids": [footprint], "dx": 1_270_000 }) }]).unwrap();
    let screen = &engine.design().schematic().screens[0].screen;
    let symbol = screen.items.iter().find_map(|item| match item {
        kelvin_engine::sch::screen::SchItem::Symbol(symbol) => Some(symbol.uuid.to_string()),
        _ => None,
    });
    if let Some(symbol) = symbol {
        engine.apply_batch(&[kelvin_engine::core::Call { command: "item.move".into(), args: serde_json::json!({ "ids": [symbol], "dx": 25_400 }) }]).unwrap();
    }
}

fn files_in(directory: &Path) -> usize {
    std::fs::read_dir(directory).map_or(0, |entries| entries.count())
}

fn exporting(tag: &str) -> (PathBuf, State) {
    let (directory, mut s) = super::plot_board_tests::board_copy(tag);
    s.waker = Some(Arc::new(|| {}));
    (directory, s)
}

fn folder(directory: &Path, name: &str) -> PathBuf {
    let folder = directory.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
#[ignore = "release: Every export format must leave the frame thread untouched and report"]
fn each_export_runs_beside_the_frame_asks_the_engine_nothing_on_it_and_says_what_it_wrote() {
    let (directory, mut s) = exporting("beside-the-frame");
    for case in &CASES {
        let out = folder(&directory, case.name);
        open_case(&mut s, case, &out);
        s.ui.toasts.clear();
        let ((), touched) = watching(|| form::apply(&mut s));
        assert_eq!(s.palette.exports.len(), 1, "{}: the export runs beside the frame: {}", case.name, outcome(&s));
        assert!(s.ui.toasts.is_empty() && touched.is_empty(), "{}: the frame took the result or asked the engine: {} {touched:?}", case.name, said(&s));
        drain(&mut s);
        assert!(files_in(&out) > 0, "{}: nothing was written: {}", case.name, outcome(&s));
        let reported = s.palette.form.as_ref().and_then(|form| form.export.as_ref()).is_some_and(|export| export.log.is_some());
        assert!(reported || said(&s).contains("Wrote "), "{}: {}", case.name, outcome(&s));
    }
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_second_export_to_a_file_that_is_being_written_is_refused_and_another_file_of_the_folder_is_not() {
    let (directory, mut s) = exporting("same-file");
    let out = folder(&directory, "out");
    open_case(&mut s, &VRML, &out);
    form::apply(&mut s);
    open_case(&mut s, &VRML, &out);
    form::apply(&mut s);
    assert_eq!(s.palette.exports.len(), 1, "the second export does not start");
    let refusal = outcome(&s);
    assert!(refusal.starts_with("Export VRML is still writing") && refusal.contains("board.wrl"), "{refusal}");
    open_case(&mut s, &CASES[3], &out);
    form::apply(&mut s);
    assert_eq!(s.palette.exports.len(), 2, "another file of the same folder is written meanwhile: {}", outcome(&s));
    drain(&mut s);
    assert!(out.join("board.wrl").is_file() && out.join("board.dsn").is_file());
    assert_eq!(files_in(&out), 2, "no temporary file is left");
    open_case(&mut s, &VRML, &out);
    form::apply(&mut s);
    form::apply(&mut s);
    assert_eq!(s.palette.exports.len(), 1, "the file is free again: {}", outcome(&s));
    drain(&mut s);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn an_export_goes_on_when_its_project_is_closed_and_writes_the_whole_file() {
    let (directory, mut s) = exporting("closed-project");
    let (first, second) = (folder(&directory, "first"), folder(&directory, "second"));
    open_case(&mut s, &VRML, &first);
    form::apply(&mut s);
    drain(&mut s);
    open_case(&mut s, &VRML, &second);
    form::apply(&mut s);
    form::close(&mut s);
    s.ui.toasts.clear();
    s.switch_project(None);
    assert!(s.engine.is_none() && s.palette.exports.len() == 1, "the export belongs to the window");
    drain(&mut s);
    assert!(said(&s).starts_with("Export VRML: Wrote "), "{}", said(&s));
    assert_eq!(std::fs::read(first.join("board.wrl")).unwrap(), std::fs::read(second.join("board.wrl")).unwrap());
    assert_eq!(files_in(&second), 1);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
#[ignore = "generator: cargo test -p kelvin-app --bin kelvin-app the_files_of_each_export_for_a_byte_comparison -- --ignored: writes the files of each export for a byte comparison: run it by name with KELVIN_EXPORT_OUT"]
fn the_files_of_each_export_for_a_byte_comparison() {
    let out = PathBuf::from(std::env::var("KELVIN_EXPORT_OUT").expect("KELVIN_EXPORT_OUT names the output folder"));
    let _ = std::fs::remove_dir_all(&out);
    let boards = std::env::var("KELVIN_EXPORT_BOARDS").unwrap_or_else(|_| "pic_programmer,video,jetson-agx-thor-baseboard".into());
    for (index, board) in boards.split(',').enumerate() {
        let project = crate::test_ref::demo(&format!("{board}/{board}.kicad_pro"));
        let work = out.join("work").join(board);
        crate::test_ref::copy_dir(Path::new(project).parent().unwrap(), &work);
        let cases: &[Case] = if index == 0 { &CASES } else { std::slice::from_ref(&VRML) };
        for edited in [false, true] {
            if edited && index != 0 {
                continue;
            }
            let mut s = State::blank();
            s.open_for_test(&work.join(format!("{board}.kicad_pro")));
            s.waker = Some(Arc::new(|| {}));
            if edited {
                move_something(&mut s);
            }
            for case in cases {
                let directory = out.join(board).join(if edited { "edited" } else { "saved" }).join(case.name);
                std::fs::create_dir_all(&directory).unwrap();
                let started = Instant::now();
                open_case(&mut s, case, &directory);
                s.ui.toasts.clear();
                form::apply(&mut s);
                drain(&mut s);
                let written = std::fs::read_dir(&directory).map_or(0, |entries| entries.count());
                eprintln!("EXPORT {board} {} edited={edited}: {written} files in {:.2} s: {}", case.name, started.elapsed().as_secs_f64(), outcome(&s));
                assert!(written > 0, "{board} {}: nothing was written: {}", case.name, outcome(&s));
            }
        }
    }
}

struct Run {
    press: Took,
    running: Vec<Took>,
    result: Took,
}

fn frames_of(rt: &mut rune::Runtime<State>, case: &Case, directory: &Path, edit_meanwhile: bool) -> Run {
    rt.update(|s: &mut State, _| open_case(s, case, directory));
    for _ in 0..20 {
        rt.frame(1.0 / 60.0);
    }
    rt.state.ui.toasts.clear();
    thread_cpu_ms();
    let started = Instant::now();
    let press = timed(|| rt.update(|s: &mut State, _| form::apply(s)));
    let mut running = Vec::new();
    let mut edit = None;
    let result = loop {
        let took = timed(|| {
            rt.frame(1.0 / 60.0);
        });
        if rt.state.palette.exports.is_empty() {
            break took;
        }
        running.push(took);
        if edit_meanwhile && running.len() == 3 {
            edit = Some(timed(|| move_something(&mut rt.state)));
        }
        assert!(started.elapsed().as_secs() < 3600, "the export did not end");
        std::thread::sleep(Duration::from_millis(8));
    };
    let total = started.elapsed().as_secs_f64();
    let worst = |of: fn(&Took) -> f64| running.iter().map(of).fold(0.0, f64::max);
    let late = |of: fn(&Took) -> f64| running.iter().filter(|took| of(took) >= FRAME_MS).count();
    eprintln!(
        "FRAME-BLOCK {}: press {:.2} ms cpu {:.2} ms wall; {} frames while it runs: worst {:.2} ms cpu ({} over {FRAME_MS}), {:.2} ms wall ({} over); result frame {:.2} ms cpu {:.2} ms wall; done after {total:.2} s: {}",
        case.name,
        press.cpu,
        press.wall,
        running.len(),
        worst(|took| took.cpu),
        late(|took| took.cpu),
        worst(|took| took.wall),
        late(|took| took.wall),
        result.cpu,
        result.wall,
        outcome(&rt.state)
    );
    if let Some(edit) = edit {
        eprintln!("FRAME-BLOCK {}: an edit of the board and the schematic while it runs: {:.2} ms", case.name, edit.wall);
    }
    Run { press, running, result }
}

pub(super) fn held(what: &str, took: Took) -> Option<String> {
    (took.cpu >= FRAME_MS || took.wall >= HELD_MS).then(|| format!("{what}: {:.2} ms of work, {:.2} ms of time", took.cpu, took.wall))
}

fn over(case: &Case, run: &Run) -> Vec<String> {
    let press = held(&format!("{} press", case.name), run.press);
    press.into_iter().chain(run.running.iter().filter_map(|took| held(&format!("{} frame", case.name), *took))).collect()
}

fn fields_table_press(s: &mut State, output: &Path) -> Option<String> {
    let ms = |started: Instant| started.elapsed().as_secs_f64() * 1000.0;
    s.palette.form = None;
    s.set_view(View::Schematic);
    s.open_fields_table();
    let preview = Instant::now();
    s.fields_table_tab(crate::fields_table::Tab::Export);
    eprintln!("FRAME-BLOCK fields-table: the preview of the Export tab costs {:.2} ms", ms(preview));
    crate::fields_table::table(s).export.output = rune::TextEdit::new(output.to_string_lossy().into_owned());
    let press = timed(|| s.fields_table_export());
    let started = Instant::now();
    drain(s);
    eprintln!("FRAME-BLOCK fields-table: press {:.2} ms cpu {:.2} ms wall, done after {:.2} s", press.cpu, press.wall, started.elapsed().as_secs_f64());
    assert!(output.is_file());
    s.close_fields_table();
    held("fields-table press", press)
}

pub(super) fn open_in_runtime(project: &str) -> rune::Runtime<State> {
    let mut rt = super::layout_tests::runtime(1440.0, 900.0);
    rt.update(|s: &mut State, _| {
        s.open_for_test(Path::new(project));
        s.manager.shown = false;
        s.set_view(View::Board);
        s.waker = Some(Arc::new(|| {}));
    });
    for _ in 0..120 {
        rt.frame(1.0 / 60.0);
    }
    rt
}

#[test]
#[ignore = "release: generator: cargo test -p kelvin-app --bin kelvin-app frames_keep_arriving_while_the_jetson_board_is_exported_as_vrml -- --ignored: opens the jetson board: run it by name"]
fn frames_keep_arriving_while_the_jetson_board_is_exported_as_vrml() {
    let directory = crate::test_ref::scratch("jetson-vrml");
    let mut rt = open_in_runtime(crate::test_ref::demo("jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pro"));
    let run = frames_of(&mut rt, &VRML, &directory, false);
    assert!(directory.join("board.wrl").is_file(), "{}", outcome(&rt.state));
    let mut slow = over(&VRML, &run);
    slow.extend(held("vrml result frame", run.result));
    assert!(slow.is_empty(), "the interface thread was held:\n{}", slow.join("\n"));
    let _ = std::fs::remove_dir_all(&directory);
}


#[test]
#[ignore = "release: generator: cargo test -p kelvin-app --bin kelvin-app what_the_frame_waits_for_during_each_export_on_the_jetson_board -- --ignored: opens the jetson board: run it by name"]
fn what_the_frame_waits_for_during_each_export_on_the_jetson_board() {
    let directory = crate::test_ref::scratch("jetson-all");
    let mut rt = open_in_runtime(crate::test_ref::demo("jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pro"));
    let wanted = std::env::var("KELVIN_EXPORT_CASES").unwrap_or_default();
    let engine = rt.state.engine.as_ref().unwrap();
    for (name, copy) in [("board", kelvin_engine::core::Engine::board_aside as fn(&kelvin_engine::core::Engine) -> kelvin_engine::core::Engine), ("whole design", kelvin_engine::core::Engine::aside)] {
        let started = Instant::now();
        let held = copy(engine);
        eprintln!("FRAME-BLOCK snapshot of the {name}: {:.2} ms", started.elapsed().as_secs_f64() * 1000.0);
        drop(held);
    }
    let mut slow = Vec::new();
    for case in CASES.iter().filter(|case| wanted.is_empty() || wanted.split(',').any(|name| name == case.name)) {
        let out = directory.join(case.name);
        std::fs::create_dir_all(&out).unwrap();
        let run = frames_of(&mut rt, case, &out, false);
        slow.extend(over(case, &run));
    }
    if wanted.is_empty() || wanted.split(',').any(|name| name == "fields-table") {
        slow.extend(fields_table_press(&mut rt.state, &directory.join("fields.csv")));
    }
    assert!(slow.is_empty(), "the interface thread was held:\n{}", slow.join("\n"));
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
#[ignore = "generator: cargo test -p kelvin-app --bin kelvin-app what_an_edit_costs_while_the_jetson_board_is_exported -- --ignored: opens the jetson board: run it by name"]
fn what_an_edit_costs_while_the_jetson_board_is_exported() {
    let directory = crate::test_ref::scratch("jetson-edit");
    let mut rt = open_in_runtime(crate::test_ref::demo("jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pro"));
    let alone = Instant::now();
    move_something(&mut rt.state);
    eprintln!("FRAME-BLOCK an edit of the board and the schematic with no export: {:.2} ms", alone.elapsed().as_secs_f64() * 1000.0);
    frames_of(&mut rt, &VRML, &directory, true);
    let _ = std::fs::remove_dir_all(&directory);
}
