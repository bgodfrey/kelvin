use super::*;
use crate::pcb::layer::{B_CU, F_CU, IN1_CU, Lset, PcbLayerId};
use crate::pcb::polyline::LineChain;
use crate::pcb::track::{BoardTrack, Track};
use crate::pcb::zone::Zone;

const MM: i32 = 1_000_000;

fn board(plane_to: i32, tracks: &[(i32, [i32; 4], i32, PcbLayerId)]) -> Board {
    let mut board = Board { nets: ["", "GND", "CLK", "ADC", "SDA"].map(String::from).to_vec(), ..Board::default() };
    let mut plane = Zone::new();
    plane.net = 1;
    plane.layers = Lset::of(&[B_CU]);
    plane.outline = vec![LineChain { points: vec![V2::new(-9 * MM, -9 * MM), V2::new(plane_to, -9 * MM), V2::new(plane_to, 99 * MM), V2::new(-9 * MM, 99 * MM)], closed: true, ..LineChain::default() }];
    board.zones.push(plane.into());
    board.tracks = tracks.iter().map(|&(net, [ax, ay, bx, by], width, layer)| BoardTrack::Track(Track { start: V2::new(ax, ay), end: V2::new(bx, by), width, layer, net, mid: None, has_solder_mask: false, local_solder_mask_margin: None, locked: false, uuid: crate::kiid::Kiid::random() })).collect::<Vec<_>>().into();
    board
}

fn near(found: f64, expected: f64, share: f64) -> bool {
    (found - expected).abs() <= share * expected
}

#[test]
fn loosely_coupled_traces_have_the_mutual_capacitance_of_a_fine_field_solution() {
    for (gap, inductance, mutual_inductance, capacitance, mutual_capacitance) in [(0.6, 321.82, 21.857, 108.32, 1.961), (0.2, 317.78, 65.595, 100.76, 11.338)] {
        let line = field::line(&Shape { width_nm: [300_000.0; 2], gap_nm: gap * 1e6, copper_nm: 35_000.0, height_nm: 200_000.0, epsilon_r: 4.5 });
        assert!(near(line.henry_per_m[0], inductance * 1e-9, 0.005) && near(line.mutual_henry_per_m, mutual_inductance * 1e-9, 0.005), "{gap}: {line:?}");
        assert!(near(line.farad_per_m[1], capacitance * 1e-12, 0.01) && near(line.mutual_farad_per_m, mutual_capacitance * 1e-12, 0.01), "{gap}: {line:?}");
    }
}

#[test]
fn the_noise_equals_what_ngspice_gives_for_the_same_model() {
    let clock = [(2, [0, 0, 30 * MM, 0], 200_000, F_CU), (2, [30 * MM, 0, 50 * MM, 20 * MM], 200_000, F_CU)];
    let quiet = [(3, [32 * MM, 1_600_000, 5 * MM, 1_600_000], 200_000, F_CU), (3, [31 * MM, 400_000, 51 * MM, 20_400_000], 200_000, F_CU)];
    let found = between(&board(200 * MM, &[clock, quiet].concat()), 2, 3).expect("two stretches side by side");
    let sharp = Drive { rise_ns: 0.2, driver_ohm: 20.0, victim_ohm: 1000.0, load_pf: 2.0, ..Drive::default() };
    for (drive, ngspice) in [(Drive::default(), 0.473325), (sharp, 1.087228), (Drive { rise_ns: 5.0, victim_ohm: 10_000.0, ..Drive::default() }, 0.356453)] {
        let noise = found.noise(&drive).expect("the drive is in range");
        assert!(near(noise.volts, ngspice, 0.005), "{drive:?}: {noise:?}, ngspice {ngspice}");
    }
}

#[test]
fn only_the_stretch_that_the_solver_covers_is_estimated() {
    let clock = (2, [0, 0, 40 * MM, 0], 200_000, F_CU);
    let quiet = (3, [50 * MM, 400_000, 10 * MM, 400_000], 200_000, F_CU);
    let length = |board: &Board| between(board, 2, 3).map(|found| (found.totals().length_mm * 100.0).round() / 100.0);
    assert_eq!(length(&board(99 * MM, &[clock, quiet])), Ok(30.0));
    let cut = between(&board(25 * MM, &[clock, quiet]), 2, 3).expect("the plane reaches half way");
    assert!((cut.totals().length_mm - 15.0).abs() < 0.3 && cut.skipped.contains_key(&Skipped::NoPlane), "{cut:?}");
    assert!((cut.totals().least_gap_mm - 0.2).abs() < 1e-9);
    let guard = (4, [0, 200_000, 40 * MM, 200_000], 50_000, F_CU);
    let turned = (3, [10 * MM, 400_000, 40 * MM, 8 * MM], 200_000, F_CU);
    for (tracks, why) in [(vec![clock, quiet, guard], "other copper between"), (vec![clock, turned], "side by side nowhere")] {
        let refused = length(&board(99 * MM, &tracks)).expect_err("nothing here is covered");
        assert!(refused.contains(why), "{refused}");
    }
    let inner = |(net, at, width, _): (i32, [i32; 4], i32, PcbLayerId)| (net, at, width, IN1_CU);
    let mut four = board(99 * MM, &[inner(clock), inner(quiet)]);
    four.set_copper_layer_count(4);
    assert!(length(&four).expect_err("an inner layer is not covered").contains("inner layer"));
}
