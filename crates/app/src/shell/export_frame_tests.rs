use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kelvin_engine::frame_guard::watching;

use super::keymap::Action;
use super::palette::{form, form_export};
use super::{State, View};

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

fn files_in(directory: &Path) -> usize {
    std::fs::read_dir(directory).map_or(0, |entries| entries.count())
}

fn exporting(tag: &str) -> (PathBuf, State) {
    let (directory, mut s) = super::plot_board_tests::board_copy(tag);
    s.waker = Some(Arc::new(|| {}));
    (directory, s)
}

const TINY_BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6)) (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0)) (net 0 "") (net 1 "N1")
  (footprint "R" (layer "F.Cu") (uuid "cccccccc-0000-4000-8000-000000000001") (at 10 10)
    (property "Reference" "R1" (at 0 -2 0) (layer "F.Fab") (uuid "cccccccc-0000-4000-8000-000000000004") (effects (font (size 1 1) (thickness 0.15))))
    (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu") (net 1 "N1") (uuid "cccccccc-0000-4000-8000-000000000002")))
  (gr_rect (start 0 0) (end 30 20) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "dddddddd-0000-4000-8000-000000000003")))
"#;

fn exporting_tiny(tag: &str) -> (PathBuf, State) {
    let directory = crate::test_ref::scratch(tag);
    std::fs::write(directory.join("b.kicad_pcb"), TINY_BOARD).unwrap();
    std::fs::write(directory.join("b.kicad_pro"), "{}").unwrap();
    let mut s = crate::shell::test_support::opened(directory.join("b.kicad_pro"));
    s.set_view(View::Board);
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
    let (directory, mut s) = exporting_tiny("same-file");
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
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn an_export_goes_on_when_its_project_is_closed_and_writes_the_whole_file() {
    let (directory, mut s) = exporting_tiny("closed-project");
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
