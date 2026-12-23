use kelvin_engine::pcb::layer::F_CU;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::xray::{DcResult, LayerField, Link, PinRef, PinResult, PinRole, Setup, Supply};

use super::answers;
use super::picture::{Unit, board_picture};
use crate::shell::State;

fn triangle(net: &str, volts: [f64; 3]) -> LayerField {
    LayerField {
        net: net.to_string(),
        layer: "F.Cu".to_string(),
        layer_id: F_CU,
        points: vec![[0, 0], [1000, 0], [0, 1000]],
        triangles: vec![[0, 1, 2]],
        volts: volts.to_vec(),
        amps_per_mm2: vec![1.0],
        watts: vec![0.0],
    }
}

fn pin(reference: &str, pad: &str, net: &str, role: PinRole, volts: f64, drop: Option<f64>) -> PinResult {
    PinResult { pin: PinRef::new(reference, pad), net: net.to_string(), role, at: [0, 0], volts: Some(volts), amps: 0.1, drop }
}

#[test]
fn a_net_behind_a_series_part_is_measured_from_the_supply_that_feeds_the_part() {
    let dc = DcResult {
        layers: vec![triangle("+5V", [5.0, 4.99, 4.98]), triangle("+5V_SW", [4.95, 4.94, 4.93]), triangle("GND", [0.0, 0.002, 0.004])],
        pins: vec![
            pin("J1", "1", "+5V", PinRole::Supply, 5.0, None),
            pin("FB1", "1", "+5V", PinRole::Link, 4.98, None),
            pin("FB1", "2", "+5V_SW", PinRole::Link, 4.95, None),
            pin("U1", "1", "+5V_SW", PinRole::Load, 4.93, Some(0.07)),
        ],
        ..DcResult::default()
    };
    let setup = Setup {
        supplies: vec![Supply { pins: vec![PinRef::new("J1", "1")], volts: 5.0, return_pins: Vec::new(), sense: None, guessed: None, source: String::new() }],
        links: vec![Link { part: "FB1".to_string(), a: vec![PinRef::new("FB1", "1")], b: vec![PinRef::new("FB1", "2")], ohms: 0.1, guessed: None, source: String::new() }],
        ..Setup::default()
    };
    let picture = board_picture(&dc, &setup);
    let value = |net: &str| picture.patches.iter().find(|patch| patch.net == net).and_then(|patch| patch.values.get(2).copied());
    let close = |found: Option<f64>, wanted: f64| assert!(found.is_some_and(|found| (found - wanted).abs() < 1e-6), "{found:?} is not {wanted}");
    close(value("+5V"), 20.0);
    close(value("+5V_SW"), 70.0);
    assert_eq!(value("GND"), None);
    assert_eq!(picture.unit, Unit::Millivolts);
    let limit = |net: &str| picture.patches.iter().find(|patch| patch.net == net).map(|patch| patch.limit);
    close(limit("+5V_SW"), 250.0);
}

#[test]
fn a_saved_file_that_was_rejected_is_copied_aside_before_it_is_replaced() {
    let project = std::env::temp_dir().join(format!("kelvin-xray-answers-{}", std::process::id()));
    let file = answers::file_in(&project);
    std::fs::create_dir_all(project.join(".kelvin")).expect("folder");
    std::fs::write(&file, "typed by hand").expect("old file");
    let written = answers::save(&project, &Setup::default(), true).expect("saved");
    assert_eq!(std::fs::read_to_string(file.with_extension("json.old")).expect("kept"), "typed by hand");
    assert_eq!(std::fs::read_to_string(&file).expect("new file"), written);
    std::fs::remove_dir_all(&project).expect("cleanup");
}

#[test]
fn x_ray_stays_open_while_the_engine_is_away_with_an_edit_and_then_says_it_is_out_of_date() {
    let (directory, mut s) = crate::shell::plot_board_tests::board_copy("xray-away");
    super::scenes::found(&mut s);
    s.waker = Some(std::sync::Arc::new(|| {}));
    s.first_frame = true;
    s.defer_refresh = true;
    let footprint = s.engine.as_ref().expect("open").design().pcb().footprints[0].uuid.to_string();
    s.engine_call(kelvin_engine::core::Call { command: "item.move".into(), args: serde_json::json!({ "ids": [footprint], "dx": 1_270_000 }) });
    assert!(s.engine.is_none(), "the edit runs beside the frame, so the engine is away");
    s.poll_xray();
    assert!(s.xray_open(), "a busy engine does not close X-ray");
    s.take_engine_back();
    s.finish_edit();
    s.finish_board_rebuild();
    s.poll_xray();
    assert!(s.xray_open() && s.xray.stale, "open, and marked out of date");
    let _ = std::fs::remove_dir_all(&directory);
}

const CROWD: usize = 20_000;

fn widen_by_its_button(tag: &str, stop: bool) {
    let (directory, _) = crate::shell::plot_board_tests::board_copy(tag);
    let file = directory.join("pic_programmer.kicad_pcb");
    let crowd: String = (0..CROWD).map(|at| {
        let (x, y) = (400 + at % 100 * 2, 100 + at / 100);
        format!("(segment (start {x} {y}) (end {} {y}) (width 0.25) (layer \"B.Cu\") (uuid \"ffffffff-0000-4000-8000-{at:012}\"))\n", x + 1)
    }).collect();
    let text = std::fs::read_to_string(&file).expect("the board");
    let body = text.trim_end().strip_suffix(')').expect("a closed board");
    std::fs::write(&file, format!("{body}{crowd})\n")).expect("the crowded board");
    let mut rt = crate::shell::layout_tests::runtime(1440.0, 900.0);
    rt.update(|s: &mut State, _| {
        s.install(crate::shell::open::open(&directory.join("pic_programmer.kicad_pro"), s.look(), None).unwrap());
        s.manager.shown = false;
        super::scenes::found(s);
    });
    let widths = |s: &State| {
        let tracks = &s.engine.as_ref().expect("open").design().pcb().tracks;
        tracks.iter().filter_map(|item| match item { BoardTrack::Track(track) => Some(track.width), _ => None }).collect::<Vec<_>>()
    };
    let click = |rt: &mut rune::Runtime<State>, key: &str| {
        let [x, y, w, h] = crate::shell::layout_tests::rect_of(rt, key);
        rt.pointer_move(x + w / 2.0, y + h / 2.0);
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
    };
    (0..60).for_each(|_| { rt.frame(1.0 / 60.0); });
    rt.state.first_frame = true;
    let mut before = Vec::new();
    rt.update(|s: &mut State, _| before = widths(s));
    click(&mut rt, "xray-widen");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.away.is_none() && rt.state.xray.widening.is_some(), "the search runs beside the app, which keeps taking clicks");
    if stop {
        click(&mut rt, "xray-widen-stop");
    }
    for _ in 0..120_000 {
        rt.frame(1.0e-6);
        if rt.state.away.is_none() && rt.state.xray.widening.as_ref().is_none_or(|widening| widening.done) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let (mut after, mut said, mut undone) = (Vec::new(), None, Vec::new());
    rt.update(|s: &mut State, _| (after, said) = (widths(s), s.xray.widened.clone()));
    if stop {
        assert_eq!(said.as_deref(), Some("Stopped. The board was not changed."));
        assert_eq!(after, before);
    } else {
        assert_ne!(after, before, "{said:?}");
        rt.update(|s: &mut State, _| {
            s.engine.as_mut().expect("open").undo();
            undone = widths(s);
        });
        assert_eq!(undone, before, "one Undo puts every track back");
    }
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_stop_button_ends_a_widening_and_leaves_the_board_as_it_was() {
    widen_by_its_button("xray-stop-button", true);
}
