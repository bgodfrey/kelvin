use std::f64::consts::PI;

use crate::pcb::parse_board;

use super::*;

const COPPER_MM: f64 = 0.035;

fn board(layers: usize, items: &str) -> crate::pcb::board::Board {
    board_of_thickness(layers, 1.6, items)
}

fn board_of_thickness(layers: usize, thickness: f64, items: &str) -> crate::pcb::board::Board {
    let inner = if layers == 4 { "(4 \"In1.Cu\" signal) (6 \"In2.Cu\" signal)" } else { "" };
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (general (thickness {thickness}))
         (layers (0 \"F.Cu\" signal) {inner} (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))
         (net 0 \"\") (net 1 \"A\")
         {items})"
    );
    parse_board(&text).expect("test board parses")
}

fn pad(reference: &str, x: f64, y: f64, body: &str) -> String {
    format!("(footprint \"t:p\" (layer \"F.Cu\") (at {x} {y}) (property \"Reference\" \"{reference}\" (at 0 0) (layer \"F.Fab\")) {body})")
}

fn smd(reference: &str, x: f64, y: f64, width: f64, height: f64, layer: &str) -> String {
    pad(reference, x, y, &format!("(pad \"1\" smd rect (at 0 0) (size {width} {height}) (layers \"{layer}\") (net 1 \"A\"))"))
}

fn zone(layer: &str, points: &[(f64, f64)]) -> String {
    let points: String = points.iter().map(|(x, y)| format!("(xy {x} {y})")).collect();
    format!(
        "(zone (net 1) (net_name \"A\") (layer \"{layer}\") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.1)
         (filled_areas_thickness no) (fill yes) (polygon (pts {points})) (filled_polygon (layer \"{layer}\") (pts {points})))"
    )
}

fn rect(layer: &str, x0: f64, y0: f64, x1: f64, y1: f64) -> String {
    zone(layer, &[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

fn via(x: f64, y: f64, size: f64, drill: f64) -> String {
    format!("(via (at {x} {y}) (size {size}) (drill {drill}) (layers \"F.Cu\" \"B.Cu\") (net 1))")
}

fn one_amp(arc_error_mm: f64) -> Setup {
    Setup {
        supplies: vec![Supply { pins: vec![PinRef::new("IN", "1")], volts: 1.0, return_pins: Vec::new(), sense: None, guessed: None, source: String::new() }],
        loads: vec![Load { pin: PinRef::new("OUT", "1"), amps: 1.0, guessed: None, source: String::new() }],
        mesh: MeshOptions { arc_error_mm, ..MeshOptions::default() },
        ..Setup::default()
    }
}

fn resistivity_25c() -> f64 {
    1.724e-8 * (1.0 + 0.00393 * 5.0)
}

fn sheet_ohms() -> f64 {
    resistivity_25c() / (COPPER_MM * 1e-3)
}

fn barrel_ohms(length_mm: f64, drill_mm: f64) -> f64 {
    let plating = 0.018;
    resistivity_25c() * length_mm * 1e-3 / (PI * plating * (drill_mm + plating) * 1e-6)
}

fn drop_volts(board: &crate::pcb::board::Board, setup: &Setup) -> f64 {
    let result = solve_dc(board, setup).expect("the board solves");
    let load = result.pins.iter().find(|pin| pin.role == PinRole::Load).expect("a load");
    1.0 - load.volts.expect("the load is connected")
}

fn close(found: f64, expected: f64) {
    let error = (found - expected).abs() / expected;
    assert!(error < 0.005, "found {found:.9}, expected {expected:.9}, off by {:.3} %", error * 100.0);
}

#[test]
fn straight_strip_matches_resistivity_times_length_over_area() {
    let items = [rect("F.Cu", 0.0, 0.0, 52.0, 2.0), smd("IN", 0.5, 1.0, 1.0, 2.0, "F.Cu"), smd("OUT", 51.5, 1.0, 1.0, 2.0, "F.Cu")];
    let board = board(2, &items.concat());
    let found = drop_volts(&board, &one_amp(0.005));
    close(found, sheet_ohms() * 50.0 / 2.0);
    let field = &solve_dc(&board, &one_amp(0.005)).expect("the board solves").layers[0];
    let middle = |corners: &[u32; 3]| corners.iter().all(|&at| (20_000_000..30_000_000).contains(&field.points[at as usize][0]));
    let densities: Vec<f64> = field.triangles.iter().zip(&field.amps_per_mm2).filter(|(corners, _)| middle(corners)).map(|(_, &value)| value).collect();
    assert!(!densities.is_empty());
    densities.iter().for_each(|&value| close(value, 1.0 / (2.0 * COPPER_MM)));
}

#[test]
fn ring_between_two_radii_matches_the_logarithm_formula() {
    let steps = 360;
    let circle = |radius: f64, turn: i32| {
        let angle = 2.0 * PI * f64::from(turn) / f64::from(steps);
        (radius * angle.cos(), radius * angle.sin())
    };
    let mut outline: Vec<(f64, f64)> = (0..=steps).map(|turn| circle(10.2, turn)).collect();
    outline.extend((0..=steps).rev().map(|turn| circle(1.9, turn)));
    let inner = pad("IN", 0.0, 0.0, "(pad \"1\" thru_hole circle (at 0 0) (size 4.01 4.01) (drill 4) (layers \"*.Cu\") (net 1 \"A\"))");
    let outer = pad(
        "OUT",
        0.0,
        0.0,
        "(pad \"1\" smd custom (at 10.1 0) (size 0.1 0.1) (layers \"F.Cu\") (net 1 \"A\")
          (options (clearance outline) (anchor circle))
          (primitives (gr_circle (center -10.1 0) (end 0 0) (width 0.2) (fill no))))",
    );
    let items = [zone("F.Cu", &outline), inner, outer];
    let found = drop_volts(&board(2, &items.concat()), &one_amp(0.001));
    close(found, sheet_ohms() * (10.0f64 / 2.005).ln() / (2.0 * PI));
}

#[test]
fn via_stack_matches_the_plated_barrel_formula() {
    let items = [via(10.0, 10.0, 0.6, 0.3), smd("IN", 10.0, 10.0, 1.0, 1.0, "F.Cu"), smd("OUT", 10.0, 10.0, 1.0, 1.0, "B.Cu")];
    let found = drop_volts(&board(4, &items.concat()), &one_amp(0.001));
    let dielectric = (1.6 - 4.0 * 0.035) / 3.0;
    close(found, barrel_ohms(3.0 * (dielectric + 0.035), 0.3));
}

#[test]
fn two_layer_strip_joined_by_a_via_array_shares_current() {
    let mut items = [rect("F.Cu", 0.0, 0.0, 102.0, 2.0), rect("B.Cu", 0.75, 0.0, 101.25, 2.0)].concat();
    items += &smd("IN", 0.5, 1.0, 1.0, 2.0, "F.Cu");
    items += &smd("OUT", 101.5, 1.0, 1.0, 2.0, "F.Cu");
    for row in 0..8 {
        let y = 0.125 + 0.25 * f64::from(row);
        items += &via(0.9, y, 0.2, 0.1);
        items += &via(101.1, y, 0.2, 0.1);
    }
    let found = drop_volts(&board(2, &items), &one_amp(0.005));
    let top = sheet_ohms() * 100.0 / 2.0;
    let height = 1.6 - 0.035;
    let bottom = sheet_ohms() * 100.2 / 2.0 + 2.0 * barrel_ohms(height, 0.1) / 8.0;
    close(found, top * bottom / (top + bottom));
}

#[test]
#[ignore = "release: two minutes in a debug build"]
fn a_long_thin_trace_in_still_air_heats_as_the_ipc_2152_data_says() {
    for (width_mm, amps) in [(0.5f64, 1.0f64), (1.0, 2.0), (2.5, 4.0)] {
        let trace = format!("(segment (start 12 30) (end 162 30) (width {width_mm}) (layer \"F.Cu\") (net 1))");
        let edge = |a: (f64, f64), b: (f64, f64)| format!("(gr_line (start {} {}) (end {} {}) (layer \"Edge.Cuts\") (stroke (width 0.1)))", a.0, a.1, b.0, b.1);
        let outline = [edge((0.0, 0.0), (175.0, 0.0)), edge((175.0, 0.0), (175.0, 60.0)), edge((175.0, 60.0), (0.0, 60.0)), edge((0.0, 60.0), (0.0, 0.0))].concat();
        let items = [outline, trace, smd("IN", 12.0, 30.0, 3.0, 3.0, "F.Cu"), smd("OUT", 162.0, 30.0, 3.0, 3.0, "F.Cu")].concat();
        let mut setup = one_amp(0.005);
        setup.loads[0].amps = amps;
        let result = solve_thermal(&board_of_thickness(2, 1.78, &items), &setup, &ThermalOptions { board_w_per_mk: 0.54, part_heat: false, ..ThermalOptions::default() }).expect("the board solves");
        let rise = f64::from(at_mm(&result, 0, 87.0, 30.0)) - 25.0;
        let width_mil = width_mm / 0.0254;
        let thickness_mil = COPPER_MM / 0.0254;
        let published = 215.3 * amps * amps * width_mil.powf(-1.15) / thickness_mil;
        assert!((rise - published).abs() / published < 0.10, "w={width_mm} mm: solver {rise:.2} K, published {published:.2} K");
    }
}

#[test]
fn a_connector_fed_regulator_and_its_chip_are_found_from_pin_types() {
    let part = |reference: &str, value: &str, pads: &str| {
        format!(
            "(footprint \"t:p\" (layer \"F.Cu\") (at 0 0) (property \"Reference\" \"{reference}\" (at 0 0) (layer \"F.Fab\"))
             (property \"Value\" \"{value}\" (at 0 0) (layer \"F.Fab\")) {pads})"
        )
    };
    let pad = |number: &str, net: &str, kind: &str| {
        format!("(pad \"{number}\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net {net}) (pintype \"{kind}\"))")
    };
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (general (thickness 1.6))
         (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal))
         (net 0 \"\") (net 1 \"GND\") (net 2 \"/VBUS\") (net 3 \"+5V\") (net 4 \"+3V3\") {} {} {} {})",
        part("J1", "USB_C", &[pad("1", "2 \"/VBUS\"", "passive"), pad("2", "1 \"GND\"", "passive")].concat()),
        part("F1", "fuse", &[pad("1", "2 \"/VBUS\"", "passive"), pad("2", "3 \"+5V\"", "passive")].concat()),
        part("U1", "LDO", &[pad("1", "3 \"+5V\"", "power_in"), pad("2", "1 \"GND\"", "power_in"), pad("3", "4 \"+3V3\"", "power_out")].concat()),
        part("U2", "chip", &[pad("1", "4 \"+3V3\"", "power_in"), pad("2", "1 \"GND\"", "power_in")].concat()),
    );
    let setup = guess_setup(&parse_board(&text).expect("test board parses"));
    let supplies: Vec<(String, f64)> = setup.supplies.iter().map(|supply| (supply.pins[0].to_string(), supply.volts)).collect();
    assert_eq!(supplies, [("J1.1".to_string(), 5.0), ("U1.3".to_string(), 3.3), ("J1.2".to_string(), 0.0)]);
    let loads: Vec<(String, f64)> = setup.loads.iter().map(|load| (load.pin.to_string(), load.amps)).collect();
    assert_eq!(loads, [("U1.1".to_string(), 0.002), ("U2.1".to_string(), 0.002), ("U2.2".to_string(), -0.002)]);
    assert_eq!(setup.links.iter().map(|link| (link.part.as_str(), link.ohms)).collect::<Vec<_>>(), [("F1", 0.1)]);
    assert!(setup.loads.iter().all(|load| load.guessed.is_some()), "a guess carries its reason");
}

#[test]
fn a_switch_carries_current_from_its_supply_pin_to_its_output_and_not_through_enable() {
    let part = |reference: &str, pads: &[(&str, i32, &str)]| {
        let nets = ["", "GND", "/VBUS", "+5V"];
        let pads: String = pads
            .iter()
            .map(|(number, net, kind)| format!("(pad \"{number}\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net {net} \"{}\") (pintype \"{kind}\"))", nets[*net as usize]))
            .collect();
        format!(
            "(footprint \"t:p\" (layer \"F.Cu\") (at 0 0) (property \"Reference\" \"{reference}\" (at 0 0) (layer \"F.Fab\"))
             (property \"Value\" \"x\" (at 0 0) (layer \"F.Fab\")) {pads})"
        )
    };
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (general (thickness 1.6))
         (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal))
         (net 0 \"\") (net 1 \"GND\") (net 2 \"/VBUS\") (net 3 \"+5V\") {} {} {})",
        part("J1", &[("1", 2, "passive"), ("2", 1, "passive")]),
        part("U1", &[("1", 2, "input"), ("2", 1, "power_in"), ("3", 2, "power_in"), ("4", 3, "passive"), ("5", 3, "input")]),
        part("U2", &[("1", 3, "power_in"), ("2", 1, "power_in")]),
    );
    let setup = guess_setup(&parse_board(&text).expect("test board parses"));
    let link = &setup.links[0];
    assert_eq!((link.part.as_str(), &link.a, &link.b), ("U1", &vec![PinRef::new("U1", "3")], &vec![PinRef::new("U1", "4")]));
}

#[test]
fn a_saved_setup_marks_each_guess_and_reads_back_the_same() {
    let setup = Setup {
        loads: vec![Load { pin: PinRef::new("U1", "3"), amps: 0.5, guessed: Some("no current is written on it".to_string()), source: String::new() }, Load { pin: PinRef::new("U2", "1"), amps: 0.1, guessed: None, source: String::new() }],
        ..Setup::default()
    };
    let value = serde_json::to_value(&setup).unwrap();
    assert_eq!(value["loads"][0]["guessed"], true);
    assert_eq!(value["loads"][0]["reason"], "no current is written on it");
    assert!(value["loads"][1].get("guessed").is_none());
    assert_eq!(serde_json::from_value::<Setup>(value).unwrap(), setup);
}

fn at_mm(result: &ThermalResult, layer: usize, x: f64, y: f64) -> f32 {
    let index = |edges: &[i32], value: f64| edges.partition_point(|&edge| f64::from(edge) * 1e-6 <= value) - 1;
    result.layers[layer].celsius[index(&result.y_edges, y) * (result.x_edges.len() - 1) + index(&result.x_edges, x)].expect("on the board")
}

fn guessed_one_amp(amps: f64) -> Setup {
    let mut setup = one_amp(0.005);
    setup.loads[0] = Load { pin: PinRef::new("OUT", "1"), amps, guessed: Some("made up".to_string()), source: String::new() };
    setup
}

fn strip_board() -> crate::pcb::board::Board {
    board(2, &[rect("F.Cu", 0.0, 0.0, 30.0, 1.0), smd("IN", 0.1, 0.5, 0.2, 1.0, "F.Cu"), smd("OUT", 29.9, 0.5, 0.2, 1.0, "F.Cu")].concat())
}

#[test]
fn a_guessed_current_is_never_the_headline_and_the_copper_resistance_needs_none() {
    let by_hand = resistivity_25c() * 0.0297 / (0.001 * 0.000035);
    for amps in [0.05, 2.0] {
        let report = analyze(&strip_board(), &guessed_one_amp(amps), None).expect("solves");
        assert!((report.paths[0].ohms - by_hand).abs() / by_hand < 0.02, "{} ohm, by hand {by_hand}", report.paths[0].ohms);
        let text = report.text();
        let example = text.find("Example only").expect("the drop is labelled an example");
        assert!(text.find("Worst voltage drop").expect("the example is shown") > example, "{text}");
        assert!(text[..example].contains("How much current does OUT draw from A? Not in the design."), "{text}");
    }
    let given = analyze(&strip_board(), &one_amp(0.005), None).expect("solves");
    assert!(given.text().starts_with("Worst voltage drop"), "{}", given.text());
}

#[test]
fn a_saved_setup_leaves_guesses_blank_and_keeps_what_was_filled_in() {
    let mut setup = guessed_one_amp(0.25);
    setup.loads.push(Load { pin: PinRef::new("IN", "1"), amps: 0.1, guessed: None, source: "data sheet page 3".to_string() });
    let text = to_file(&setup).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(value["loads"][0]["amps"].is_null() && value["loads"][0]["source"] == "", "{text}");
    assert_eq!((value["loads"][1]["amps"].as_f64(), value["loads"][1]["source"].as_str()), (Some(0.1), Some("data sheet page 3")));
    let filled = text.replacen("\"amps\": null", "\"amps\": 0.5", 1);
    let read = from_file(&filled, &strip_board(), &Schematic::default()).expect("a filled file reads");
    assert_eq!((read.loads[0].amps, read.loads[0].guessed.clone()), (0.5, None));
    assert!(from_file(&text, &strip_board(), &Schematic::default()).is_err(), "a blank with nothing to assume is refused");
}

#[test]
fn one_build_answers_new_currents_on_another_thread_and_a_stopped_build_ends() {
    let by_hand = resistivity_25c() * 0.0297 / (0.001 * 0.000035);
    let board = strip_board();
    let mut xray = Xray::build(&board, &one_amp(0.005), &Stop::default()).expect("builds");
    std::thread::spawn(move || {
        let path = xray.paths().remove(0);
        for amps in [0.25, 3.0] {
            let fields = xray.field(&path, amps).expect("the chip is known");
            let volts = fields[0].volts.iter().copied();
            let across = volts.clone().fold(f64::NEG_INFINITY, f64::max) - volts.fold(f64::INFINITY, f64::min);
            assert!((across - amps * by_hand).abs() / (amps * by_hand) < 0.03, "{across} V at {amps} A");
            let mut loads = xray.setup().loads.clone();
            loads[0].amps = amps;
            xray.set_loads(loads).expect("the pin is known");
            let drop = xray.solve().expect("solves").pins[0].drop.expect("reached");
            assert!((drop - amps * by_hand).abs() / (amps * by_hand) < 0.02, "{drop} V at {amps} A");
        }
    })
    .join()
    .expect("the thread passes");
    let stop = Stop::default();
    stop.stop();
    assert_eq!(Xray::build(&board, &one_amp(0.005), &stop).err(), Some(XrayError::Stopped));
}

#[test]
fn an_unclear_supply_is_asked_for_and_the_answer_is_used() {
    let part = |reference: &str, pads: &[(&str, i32)]| {
        let nets = ["", "GND", "/RAIL", "/SIG"];
        let pads: String = pads.iter().map(|(number, net)| format!("(pad \"{number}\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net {net} \"{}\"))", nets[*net as usize])).collect();
        format!(
            "(footprint \"t:p\" (layer \"F.Cu\") (at 0 0) (property \"Reference\" \"{reference}\" (at 0 0) (layer \"F.Fab\"))
             (property \"Value\" \"x\" (at 0 0) (layer \"F.Fab\")) {pads})"
        )
    };
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (general (thickness 1.6))
         (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal))
         (net 0 \"\") (net 1 \"GND\") (net 2 \"/RAIL\") (net 3 \"/SIG\") {} {})",
        part("J1", &[("1", 2), ("2", 1), ("3", 3)]),
        part("U1", &[("1", 2), ("2", 1), ("3", 3)]),
    );
    let board = parse_board(&text).expect("test board parses");
    let marked = Schematic { power_nets: ["/RAIL".to_string()].into(), ..Schematic::default() };

    let unsure = guess_setup_with(&board, &marked, &[]).unwrap();
    assert!(unsure.supplies.is_empty(), "a header with signals on it is not taken for the supply");
    assert_eq!((unsure.questions[0].net.as_str(), unsure.questions[0].candidates.as_slice()), ("/RAIL", &["J1".to_string()][..]));
    let report = analyze(&board, &unsure, None).unwrap();
    assert_eq!(report.nothing.as_deref(), Some("Nothing is routed on this board yet, so there is no copper to measure."));
    assert_eq!(report.missing, [unsure.questions[0].text.clone()]);

    let told = guess_setup_with(&board, &marked, &["J1=12".parse().unwrap()]).unwrap();
    assert!(told.questions.is_empty());
    let supply = &told.supplies[0];
    assert_eq!((&supply.pins, supply.volts, &supply.guessed), (&vec![PinRef::new("J1", "1")], 12.0, &None));
    assert_eq!(told.loads[0].pin, PinRef::new("U1", "1"));
    assert!(guess_setup_with(&board, &marked, &["J9".parse().unwrap()]).is_err());
    assert!(guess_setup_with(&board, &Schematic::default(), &[]).unwrap().supplies.is_empty());
}

#[test]
fn a_fixed_regulator_states_its_voltage_in_its_part_number() {
    let part = |reference: &str, value: &str, pads: &[(&str, i32, &str)]| {
        let nets = ["", "GND", "VIN", "VCC"];
        let pads: String = pads.iter().map(|(number, net, kind)| format!("(pad \"{number}\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net {net} \"{}\") (pintype \"{kind}\"))", nets[*net as usize])).collect();
        format!("(footprint \"t:p\" (layer \"F.Cu\") (at 0 0) (property \"Reference\" \"{reference}\" (at 0 0) (layer \"F.Fab\")) (property \"Value\" \"{value}\" (at 0 0) (layer \"F.Fab\")) {pads})")
    };
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (general (thickness 1.6))
         (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal))
         (net 0 \"\") (net 1 \"GND\") (net 2 \"VIN\") (net 3 \"VCC\") {} {})",
        part("U3", "LM78L05", &[("1", 3, "power_out"), ("2", 1, "power_in"), ("3", 2, "power_in")]),
        part("U4", "chip", &[("1", 3, "power_in"), ("2", 1, "power_in")]),
    );
    let setup = guess_setup(&parse_board(&text).expect("test board parses"));
    let supply = setup.supplies.iter().find(|supply| supply.pins[0] == PinRef::new("U3", "1")).expect("the regulator output is a supply");
    assert_eq!((supply.volts, &supply.guessed), (5.0, &None));
}

#[test]
fn a_switching_regulator_is_known_by_marked_up_pin_names_and_a_bypass_pin_is_no_supply() {
    let nets = ["", "GND", "+5V", "SW_NODE", "+1V8", "BYP"];
    let part = |reference: &str, pads: &[(&str, usize, &str, &str)]| {
        let pads: String = pads.iter().map(|(number, net, name, kind)| format!("(pad \"{number}\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net {net} \"{}\") (pinfunction \"{name}\") (pintype \"{kind}\"))", nets[*net])).collect();
        format!("(footprint \"t:p\" (layer \"F.Cu\") (at 0 0) (property \"Reference\" \"{reference}\" (at 0 0) (layer \"F.Fab\")) (property \"Value\" \"chip\" (at 0 0) (layer \"F.Fab\")) {pads})")
    };
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (general (thickness 1.6))
         (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal))
         (net 0 \"\") (net 1 \"GND\") (net 2 \"+5V\") (net 3 \"SW_NODE\") (net 4 \"+1V8\") (net 5 \"BYP\") {} {} {} {})",
        part("U2", &[("1", 2, "V_{IN}", "power_in"), ("2", 3, "SW", "passive"), ("3", 1, "GND", "power_in"), ("4", 4, "V_{OUT}", "passive")]),
        part("L1", &[("1", 3, "1", "passive"), ("2", 4, "2", "passive")]),
        part("U1", &[("1", 4, "VDD", "power_in"), ("2", 1, "GND", "power_in")]),
        part("U3", &[("1", 2, "IN", "power_in"), ("2", 5, "BYP", "power_out"), ("3", 1, "GND", "power_in")]),
    );
    let setup = guess_setup(&parse_board(&text).expect("test board parses"));
    let output = setup.supplies.iter().find(|supply| supply.pins[0] == PinRef::new("U2", "2")).expect("the switching output is a supply");
    assert_eq!(output.volts, 1.8);
    assert!(setup.supplies.iter().all(|supply| !supply.pins.contains(&PinRef::new("U2", "4"))), "the sense pin of a switching regulator feeds nothing");
    assert!(setup.supplies.iter().all(|supply| supply.pins[0] != PinRef::new("U3", "2")));
    assert!(setup.questions.iter().all(|question| question.net != "BYP"));
}

#[test]
fn a_shunt_and_a_jumper_named_like_their_footprints_carry_a_supply_and_an_unfitted_one_does_not() {
    let nets = ["", "GND", "OUT", "+3V3", "+1V8", "+2V5"];
    let part = |reference: &str, value: &str, attributes: &str, pads: &[(usize, &str)]| {
        let pads: String = pads.iter().enumerate().map(|(at, (net, kind))| format!("(pad \"{}\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net {net} \"{}\") (pintype \"{kind}\"))", at + 1, nets[*net])).collect();
        format!("(footprint \"t:p\" (layer \"F.Cu\") (at 0 0) (property \"Reference\" \"{reference}\" (at 0 0) (layer \"F.Fab\")) (property \"Value\" \"{value}\" (at 0 0) (layer \"F.Fab\")) {attributes} {pads})")
    };
    let chip = |reference: &str, net: usize| part(reference, "chip", "", &[(net, "power_in"), (1, "power_in")]);
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (general (thickness 1.6))
         (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal))
         (net 0 \"\") (net 1 \"GND\") (net 2 \"OUT\") (net 3 \"+3V3\") (net 4 \"+1V8\") (net 5 \"+2V5\") {} {} {} {} {} {} {})",
        part("U9", "LDO", "", &[(2, "power_out"), (1, "power_in")]),
        part("R1", "R_0R001_0805", "", &[(2, "passive"), (3, "passive")]),
        part("R2", "R_0R_0402", "", &[(3, "passive"), (4, "passive")]),
        part("R3", "0R", "(attr smd dnp)", &[(3, "passive"), (5, "passive")]),
        chip("U1", 3),
        chip("U2", 4),
        chip("U3", 5),
    );
    let setup = guess_setup(&parse_board(&text).expect("test board parses"));
    let links: Vec<(&str, f64)> = setup.links.iter().map(|link| (link.part.as_str(), link.ohms)).collect();
    assert_eq!(links, [("R1", 0.001), ("R2", 0.01)]);
}

#[test]
fn a_path_through_two_tracks_and_a_resistor_is_split_and_allowed_as_worked_out_by_hand() {
    let pad_on = |reference: &str, x: f64, net: &str| pad(reference, x, 0.0, &format!("(pad \"1\" smd rect (at 0 0) (size 0.2 0.2) (layers \"F.Cu\") (net {net}))"));
    let resistor = pad("R1", 11.0, 0.0, "(pad \"1\" smd rect (at -1 0) (size 0.2 0.2) (layers \"F.Cu\") (net 1 \"A\")) (pad \"2\" smd rect (at 1 0) (size 0.2 0.2) (layers \"F.Cu\") (net 2 \"B\"))");
    let items = [
        "(net 2 \"B\")".to_string(),
        "(segment (start 0 0) (end 10 0) (width 1) (layer \"F.Cu\") (net 1))".to_string(),
        "(segment (start 12 0) (end 22 0) (width 0.5) (layer \"F.Cu\") (net 2))".to_string(),
        pad_on("IN", 0.0, "1 \"A\""),
        resistor,
        pad_on("OUT", 22.0, "2 \"B\""),
    ];
    let mut setup = one_amp(0.005);
    setup.links = vec![Link { part: "R1".to_string(), a: vec![PinRef::new("R1", "1")], b: vec![PinRef::new("R1", "2")], ohms: 0.05, guessed: None, source: String::new() }];
    let report = analyze(&board(2, &items.concat()), &setup, None).unwrap();
    let path = &report.paths[0];
    let by_hand = |width_mm: f64| resistivity_25c() * 10e-3 / (width_mm * 1e-3 * 35e-6);
    let near = |found: f64, expected: f64, allowed: f64| assert!((found - expected).abs() <= expected * allowed, "{found} against {expected}");

    near(path.pieces.iter().map(|piece| piece.ohms).sum(), path.ohms, 0.01);
    near(path.ohms, by_hand(1.0) + 0.05 + by_hand(0.5), 0.05);
    let order: Vec<(PieceKind, Option<f64>)> = path.pieces.iter().filter(|piece| piece.share > 0.05).map(|piece| (piece.kind, piece.width_mm)).collect();
    assert_eq!(order, [(PieceKind::Part, None), (PieceKind::Track, Some(0.5)), (PieceKind::Track, Some(1.0))]);
    near(path.pieces[0].ohms, 0.05, 0.01);
    near(path.pieces[1].ohms, by_hand(0.5), 0.08);
    near(path.pieces[1].length_mm, 10.0, 0.05);
    near(path.pieces[2].millivolts, by_hand(1.0) * 1e3, 0.08);
    near(path.copper_limit_amps.unwrap(), 0.05 / (by_hand(1.0) + by_hand(0.5)), 0.08);
    near(path.limit_amps.unwrap(), 0.05 / (by_hand(1.0) + 0.05 + by_hand(0.5)), 0.05);
}

#[test]
fn a_voltage_no_name_states_is_asked_for_and_gives_no_current_limit() {
    let part = |reference: &str, value: &str, x: f64| {
        format!(
            "(footprint \"t:p\" (layer \"F.Cu\") (at {x} 0) (property \"Reference\" \"{reference}\" (at 0 0) (layer \"F.Fab\")) (property \"Value\" \"{value}\" (at 0 0) (layer \"F.Fab\"))
             (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net 2 \"VCC\") (pintype \"power_in\")) (pad \"2\" smd rect (at 0 2) (size 1 1) (layers \"F.Cu\") (net 1 \"GND\") (pintype \"power_in\")))"
        )
    };
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (general (thickness 1.6))
         (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal))
         (net 0 \"\") (net 1 \"GND\") (net 2 \"VCC\") {} {}
         (segment (start 0 0) (end 10 0) (width 1) (layer \"F.Cu\") (net 2)) (segment (start 0 2) (end 10 2) (width 1) (layer \"F.Cu\") (net 1)))",
        part("J1", "PWR", 0.0),
        part("U1", "chip", 10.0),
    );
    let board = parse_board(&text).expect("test board parses");
    let unsure = guess_setup(&board);
    assert_eq!((unsure.questions[0].net.as_str(), unsure.questions[0].candidates.as_slice()), ("VCC", &["J1".to_string()][..]));
    let path = &analyze(&board, &unsure, None).unwrap().paths[0];
    assert_eq!((path.supply_volts, path.limit_amps, path.copper_limit_amps), (None, None, None));

    let told = guess_setup_with(&board, &Schematic::default(), &["J1=12".parse().unwrap()]).unwrap();
    assert!(told.questions.is_empty());
    assert_eq!(analyze(&board, &told, None).unwrap().paths[0].supply_volts, Some(12.0));
}

#[test]
fn a_rebuild_redoes_only_the_changed_net_and_answers_as_a_fresh_build_does() {
    let two_nets = |width: f64| {
        let pads = |reference: &str, x: f64, y: f64, net: &str| pad(reference, x, y, &format!("(pad \"1\" smd rect (at 0 0) (size 0.2 0.2) (layers \"F.Cu\") (net {net}))"));
        let items = [
            "(net 2 \"B\")".to_string(),
            "(segment (start 0 0) (end 10 0) (width 1) (layer \"F.Cu\") (net 1) (uuid \"00000000-0000-0000-0000-000000000001\"))".to_string(),
            format!("(segment (start 0 5) (end 10 5) (width {width}) (layer \"F.Cu\") (net 2) (uuid \"00000000-0000-0000-0000-000000000002\"))"),
            pads("IN", 0.0, 0.0, "1 \"A\""),
            pads("OUT", 10.0, 0.0, "1 \"A\""),
            pads("IN2", 0.0, 5.0, "2 \"B\""),
            pads("OUT2", 10.0, 5.0, "2 \"B\""),
        ];
        board(2, &items.concat())
    };
    let mut setup = one_amp(0.005);
    setup.supplies.push(Supply { pins: vec![PinRef::new("IN2", "1")], ..setup.supplies[0].clone() });
    setup.loads.push(Load { pin: PinRef::new("OUT2", "1"), ..setup.loads[0].clone() });
    let ohms = |xray: &Xray| xray.paths().iter().map(|path| (path.net.clone(), path.ohms)).collect::<Vec<_>>();
    let stop = Stop::default();

    let before = Xray::build(&two_nets(1.0), &setup, &stop).unwrap();
    before.paths();
    let after = before.rebuild(&two_nets(0.5), &setup, &stop).unwrap();
    assert_eq!((after.network.reused_meshes, after.factored.reused), (1, 1));
    assert_eq!(after.unchanged_paths(), 1);
    assert_eq!(ohms(&after), ohms(&Xray::build(&two_nets(0.5), &setup, &stop).unwrap()));
    assert_ne!(ohms(&after), ohms(&before));
}

#[test]
fn a_chip_with_a_stated_current_heats_with_the_power_it_takes_in_and_a_guessed_one_does_not() {
    let items = [
        "(gr_rect (start -5 -5) (end 25 5) (layer \"Edge.Cuts\") (stroke (width 0.1)))".to_string(),
        "(segment (start 0 0) (end 20 0) (width 2) (layer \"F.Cu\") (net 1))".to_string(),
        smd("IN", 0.0, 0.0, 1.0, 1.0, "F.Cu"),
        smd("U1", 20.0, 0.0, 1.0, 1.0, "F.Cu"),
    ];
    let board = board(2, &items.concat());
    let mut setup = one_amp(0.005);
    setup.loads[0].pin = PinRef::new("U1", "1");
    let watts = |setup: &Setup| solve_thermal(&board, setup, &ThermalOptions::default()).unwrap().heat_watts;
    let known = watts(&setup);
    assert!((known - 1.0).abs() < 0.002, "all 1 W from the source ends as heat, not {known}");
    setup.loads[0].guessed = Some("a guess".to_string());
    assert!(watts(&setup) < 0.01);
}

#[test]
fn the_report_names_the_chips_heated_those_that_may_pass_power_on_and_those_left_out() {
    let nets = ["", "A", "GND", "OUT"];
    let part = |reference: &str, x: f64, pads: &[(usize, &str)]| {
        let pads: String = pads.iter().enumerate().map(|(at, (net, kind))| format!("(pad \"{}\" smd rect (at 0 {at}) (size 0.5 0.5) (layers \"F.Cu\") (net {net} \"{}\") (pintype \"{kind}\"))", at + 1, nets[*net])).collect();
        format!("(footprint \"t:p\" (layer \"F.Cu\") (at {x} 0) (property \"Reference\" \"{reference}\" (at 0 0) (layer \"F.Fab\")) {pads})")
    };
    let items = [
        "(gr_rect (start -5 -5) (end 35 5) (layer \"Edge.Cuts\") (stroke (width 0.1)))".to_string(),
        "(net 2 \"GND\") (net 3 \"OUT\")".to_string(),
        "(segment (start 0 0) (end 30 0) (width 2) (layer \"F.Cu\") (net 1))".to_string(),
        smd("IN", 0.0, 0.0, 1.0, 1.0, "F.Cu"),
        part("U1", 10.0, &[(1, "power_in"), (2, "power_in")]),
        part("U2", 20.0, &[(1, "power_in"), (3, "output")]),
        part("U3", 30.0, &[(1, "power_in")]),
    ];
    let board = board(2, &items.concat());
    let mut setup = one_amp(0.005);
    setup.loads = ["U1", "U2", "U3"].iter().map(|reference| Load { pin: PinRef::new(reference, "1"), ..setup.loads[0].clone() }).collect();
    setup.loads[2].guessed = Some("a guess".to_string());
    let report = analyze(&board, &setup, Some(&ThermalOptions::default())).unwrap();
    assert_eq!(
        report.heat_basis.as_deref(),
        Some("Chip heat included, as all the power each takes in: U1, U2. May be overstated, because power can leave through their other pins: U2. Left out, because their current is not stated or cannot be worked out: U3. The hottest spot is an estimate, not a measurement.")
    );
    assert_eq!((report.heat_overstated, report.heat_left_out), (vec!["U2".to_string()], vec!["U3".to_string()]));
}

#[test]
fn a_chain_of_rebuilds_over_random_edits_answers_bit_for_bit_as_a_fresh_build_does() {
    struct Net {
        width: u32,
        branches: Vec<(u32, u32, u32)>,
    }
    let text = |nets: &[Net]| {
        let pads = |reference: &str, x: f64, y: f64, net: usize, name: &str| pad(reference, x, y, &format!("(pad \"1\" smd rect (at 0 0) (size 0.2 0.2) (layers \"F.Cu\") (net {net} \"{name}\"))"));
        let mut items = vec!["(net 2 \"B\") (net 3 \"C\") (net 4 \"GND\")".to_string()];
        let mut uuid = 0;
        let mut segment = |from: (f64, f64), to: (f64, f64), width: u32, net: usize| {
            uuid += 1;
            format!("(segment (start {} {}) (end {} {}) (width {}) (layer \"F.Cu\") (net {net}) (uuid \"00000000-0000-0000-0000-{uuid:012}\"))", from.0, from.1, to.0, to.1, f64::from(width) / 10.0)
        };
        for (at, net) in nets.iter().enumerate() {
            let y = 5.0 * at as f64;
            items.push(segment((0.0, y), (20.0, y), net.width, at + 1));
            for &(x, length, width) in &net.branches {
                items.push(segment((f64::from(x), y), (f64::from(x), y + f64::from(length) / 10.0), width, at + 1));
            }
        }
        items.push(segment((0.0, -3.0), (20.0, -3.0), 10, 4));
        for (reference, x, y, net, name) in [("S1", 0.0, 0.0, 1, "A"), ("R1", 20.0, 0.0, 1, "A"), ("R2", 0.0, 5.0, 2, "B"), ("L2", 20.0, 5.0, 2, "B"), ("S3", 0.0, 10.0, 3, "C"), ("L3", 20.0, 10.0, 3, "C"), ("G0", 0.0, -3.0, 4, "GND"), ("G1", 20.0, -3.0, 4, "GND")] {
            items.push(pads(reference, x, y, net, name));
        }
        board(2, &items.concat())
    };
    let pin = |reference: &str| PinRef::new(reference, "1");
    let mut setup = one_amp(0.005);
    let supply = setup.supplies[0].clone();
    setup.supplies = vec![
        Supply { pins: vec![pin("S1")], return_pins: vec![pin("G0")], ..supply.clone() },
        Supply { pins: vec![pin("S3")], ..supply.clone() },
        Supply { pins: vec![pin("G0")], volts: 0.0, return_pins: Vec::new(), ..supply },
    ];
    let load = setup.loads[0].clone();
    setup.loads = [("L2", 1.0), ("L3", 0.5), ("G1", -1.5)].map(|(reference, amps)| Load { pin: pin(reference), amps, ..load.clone() }).to_vec();
    setup.links = vec![Link { part: "R".to_string(), a: vec![pin("R1")], b: vec![pin("R2")], ohms: 0.05, guessed: None, source: String::new() }];

    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = move |below: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % u64::from(below)) as u32
    };
    let mut nets: Vec<Net> = (0..3).map(|_| Net { width: 10, branches: Vec::new() }).collect();
    let stop = Stop::default();
    let answers = |xray: &Xray| format!("{:?} {:?}", xray.paths(), xray.solve().unwrap());
    let mut chain = Xray::build(&text(&nets), &setup, &stop).unwrap();
    chain.paths();
    let (mut reused, mut carried) = (0, 0);
    for step in 0..60 {
        let net = &mut nets[random(3) as usize];
        match random(4) {
            0 => net.width = 3 + random(20),
            1 => net.branches.push((1 + random(19), 3 + random(15), 2 + random(10))),
            2 => drop(net.branches.pop()),
            _ => {}
        }
        let board = text(&nets);
        chain = chain.rebuild(&board, &setup, &stop).unwrap();
        reused += chain.factored.reused;
        carried += chain.unchanged_paths();
        assert!(answers(&chain) == answers(&Xray::build(&board, &setup, &stop).unwrap()), "step {step} differs from a fresh build");
    }
    assert!(reused > 30 && carried > 30, "the chain reused {reused} factorisations and {carried} paths");
}
