use crate::geom::V2;
use crate::pcb::layer::{Lset, PcbLayerId, B_CU, F_CU, IN1_CU};
use crate::pcb::polyline::LineChain;
use crate::pcb::setup::StackupItemType;
use crate::pcb::zone::Zone;

use super::*;

const HERE: V2 = V2 { x: 5_000_000, y: 5_000_000 };
const IN2_CU: PcbLayerId = PcbLayerId(IN1_CU.0 + 2);

fn four_layers() -> Board {
    let mut board = Board::default();
    board.set_enabled_layers(Lset::all_cu_mask(4));
    board.set_copper_layer_count(4);
    board
}

fn plane(layer: PcbLayerId, from: i32, to: i32) -> Zone {
    let mut zone = Zone::new();
    zone.net = 1;
    zone.layers = Lset::of(&[layer]);
    zone.outline = vec![LineChain { points: vec![V2::new(from, from), V2::new(to, from), V2::new(to, to), V2::new(from, to)], closed: true, ..LineChain::default() }];
    zone
}

#[test]
fn the_default_two_layer_board_reads_as_microstrip_over_the_other_side() {
    let board = Board::default();
    let track = track_impedance(&board, F_CU, 2_900_000, None, HERE).expect("two copper layers");
    assert_eq!((track.model, track.references.as_slice(), track.stackup_from_board, track.planes_assumed), (LineModel::Microstrip, [B_CU].as_slice(), false, true));
    assert!((45.0..55.0).contains(&track.ohms), "a 2.9 mm track over 1.5 mm of FR4 is about 50 ohm, got {}", track.ohms);
    let narrow = track_impedance(&board, F_CU, 250_000, None, HERE).expect("two copper layers");
    assert!(narrow.ohms > 100.0, "a 0.25 mm track over 1.5 mm is far above 50 ohm, got {}", narrow.ohms);
}

#[test]
fn an_inner_layer_reads_as_stripline_between_its_neighbours_and_a_pair_reads_differential() {
    let board = four_layers();
    let single = track_impedance(&board, IN1_CU, 200_000, None, HERE).expect("an inner layer of four");
    assert_eq!((single.model, single.references.as_slice()), (LineModel::Stripline, [F_CU, IN2_CU].as_slice()));
    assert!((20.0..120.0).contains(&single.ohms), "got {}", single.ohms);
    let pair = track_impedance(&board, IN1_CU, 200_000, Some(200_000), HERE).expect("a pair on the same layer");
    assert!(pair.ohms > single.ohms && pair.ohms < 2.1 * single.ohms, "single {} differential {}", single.ohms, pair.ohms);
    let outer = track_impedance(&board, F_CU, 200_000, Some(200_000), HERE).expect("an outer pair");
    assert_eq!((outer.model, outer.references.as_slice()), (LineModel::Microstrip, [IN1_CU].as_slice()));
}

#[test]
fn once_a_board_has_planes_only_a_layer_with_a_plane_here_is_a_reference() {
    let mut board = four_layers();
    board.zones.push(plane(B_CU, 0, 10_000_000).into());
    let over_signal_layer = track_impedance(&board, IN1_CU, 200_000, None, HERE).expect("the plane two layers down");
    assert_eq!((over_signal_layer.model, over_signal_layer.references.as_slice(), over_signal_layer.planes_assumed), (LineModel::BuriedMicrostrip, [B_CU].as_slice(), false));
    let farther = track_impedance(&board, F_CU, 200_000, None, HERE).expect("the plane on the far side");
    assert_eq!(farther.references, vec![B_CU]);
    assert!(farther.ohms > track_impedance(&four_layers(), F_CU, 200_000, None, HERE).unwrap().ohms, "a farther plane raises the impedance");
    assert_eq!(track_impedance(&board, F_CU, 200_000, None, V2::new(50_000_000, 0)), Err(NoImpedance::NoPlaneHere), "off the plane there is no number");
}

#[test]
fn an_off_centre_stripline_pair_is_not_computed_as_a_centred_one() {
    let mut board = four_layers();
    let centred = track_impedance(&board, IN1_CU, 150_000, Some(150_000), HERE).unwrap();
    let mut stackup = board_stackup(&board);
    let dielectric = stackup.items.iter().position(|item| item.item_type == StackupItemType::Dielectric).unwrap();
    for prms in &mut stackup.items[dielectric].sublayers {
        prms.thickness *= 3;
    }
    board.design.stackup = stackup;
    board.design.has_stackup = true;
    let lopsided = track_impedance(&board, IN1_CU, 150_000, Some(150_000), HERE).unwrap();
    let single = track_impedance(&board, IN1_CU, 150_000, None, HERE).unwrap();
    assert!(lopsided.ohms > centred.ohms, "more dielectric on one side raises it: {} then {}", centred.ohms, lopsided.ohms);
    assert!(lopsided.ohms < 2.0 * single.ohms, "the pair stays below twice the single line: {} against {}", lopsided.ohms, single.ohms);
}

#[test]
fn a_layer_outside_the_stackup_has_no_impedance() {
    assert_eq!(track_impedance(&Board::default(), IN1_CU, 200_000, None, HERE), Err(NoImpedance::LayerOutsideStackup));
}
