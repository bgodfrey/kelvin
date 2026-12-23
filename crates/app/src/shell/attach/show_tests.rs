use serde_json::{Value, json};

use super::tests::{ask, pic_programmer};
use crate::shell::layout_tests::runtime;
use crate::shell::{BOARD, SHEET, State, View, open};

fn opened(project: &std::path::Path, view: View) -> rune::Runtime<State> {
    let mut rt = runtime(1440.0, 900.0);
    rt.update(|s: &mut State, _| {
        s.install(open::open(project, s.look(), None).unwrap());
        s.manager.shown = false;
        s.agents.sessions.push((1, "Probe".into(), 0.0));
        for canvas in [BOARD, SHEET] {
            s.canvases[canvas].set_viewport([1440.0, 900.0]);
        }
        s.set_view(view);
    });
    settle(&mut rt);
    rt
}

fn settle(rt: &mut rune::Runtime<State>) {
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
}

fn call(rt: &mut rune::Runtime<State>, args: Value) -> String {
    let mut answer = None;
    rt.update(|s: &mut State, _| answer = Some(ask(s, "render", args)));
    settle(rt);
    match answer.unwrap().recv().unwrap() {
        Ok(value) => value["text"].as_str().unwrap_or_default().to_owned(),
        Err(error) => error,
    }
}

fn element(rt: &rune::Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect)
}

fn u1_mm(rt: &rune::Runtime<State>) -> [f64; 2] {
    let engine = rt.state.engine.as_ref().unwrap();
    let at = engine.design().board.as_ref().unwrap().1.footprints[engine.ax().names().part("U1").unwrap() as usize].pos;
    [f64::from(at.x) / 1e6, f64::from(at.y) / 1e6]
}

#[test]
fn a_show_to_the_window_frames_the_part_draws_its_marks_and_leaves_the_design_untouched() {
    let project = pic_programmer("show-window");
    let file = std::fs::read(project.with_extension("kicad_pcb")).unwrap();
    let mut rt = opened(&project, View::Schematic);
    let (revision, depth, [x, y]) = (rt.state.engine.as_ref().unwrap().revision(), rt.state.engine.as_ref().unwrap().undo_depth(), u1_mm(&rt));
    let said = call(&mut rt, json!({ "to": "window", "focus": "U1", "marks": [{ "at": [x, y], "label": "U1 pin 1" }, { "box": [x - 4.0, y - 4.0, x + 4.0, y + 4.0], "label": "keepout" }] }));
    assert!(said.contains("view: board") && said.contains("marks: 2"), "{said}");
    assert_eq!(rt.state.ui.view, View::Board);
    let [bx1, by1, bx2, by2]: [f64; 4] = said.lines().find_map(|line| line.strip_prefix("box_mm[4]: ")).map(|nums| nums.split(',').map(|n| n.trim().parse().unwrap()).collect::<Vec<f64>>().try_into().unwrap()).unwrap();
    let canvas = &rt.state.canvases[BOARD];
    let (center, scale) = canvas.destination();
    let [width, height] = canvas.viewport();
    let on_screen = |mx: f64, my: f64| [width / 2.0 + (mx * 1e6 - center[0]) * scale, height / 2.0 + (my * 1e6 - center[1]) * scale];
    let (low, high) = (on_screen(bx1, by1), on_screen(bx2, by2));
    assert!(low[0] >= 0.0 && low[1] >= 0.0 && high[0] <= width && high[1] <= height, "the framed box {low:?} {high:?} is inside the {width}x{height} window");
    assert!((high[0] - low[0]).max(high[1] - low[1]) >= 0.4 * height, "the framed box fills the window instead of the whole board: {low:?} {high:?}");
    for key in ["agent-mark-0", "agent-mark-1", "agent-marks-clear"] {
        let [left, top, w, h] = element(&rt, key).unwrap_or_else(|| panic!("{key} is on screen"));
        assert!(w > 0.0 && h > 0.0 && left >= 0.0 && top >= 0.0 && left + w <= 1440.0 && top + h <= 900.0, "{key} {:?}", [left, top, w, h]);
    }
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("U1 pin 1")), "the label is readable text");
    let engine = rt.state.engine.as_ref().unwrap();
    assert_eq!((engine.revision(), engine.undo_depth(), engine.modified().is_empty()), (revision, depth, true));
    assert_eq!(std::fs::read(project.with_extension("kicad_pcb")).unwrap(), file);
}
