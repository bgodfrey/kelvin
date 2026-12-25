use super::layer::{F_CU, F_PASTE};
use super::pad::{Pad, PadAttrib};
use super::padstack::PadShape;
use super::trigo::EdaAngle;
use super::units::mm_to_iu;
use crate::geom::V2;

fn round_pad(pos: V2, offset: V2, orientation: f64) -> Pad {
    let mut pad = Pad::new(pos, 2);
    pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Circle;
    pad.padstack.set_size(V2::new(mm_to_iu(2.0), mm_to_iu(2.0)), F_CU);
    pad.padstack.drill.size = V2::new(mm_to_iu(0.8), mm_to_iu(0.8));
    pad.set_orientation(EdaAngle(orientation));
    pad.padstack.copper_layer_mut(F_CU).shape.offset = offset;
    pad
}

#[test]
fn pad_set_size_cases() {
    let cases: [(&str, fn()); 2] = [
        ("the_size_of_a_circle_pad_keeps_both_dimensions_equal", || {
            let mut pad = Pad::new(V2::default(), 2);
            pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Circle;
            pad.padstack.set_size(V2::new(mm_to_iu(1.0), mm_to_iu(1.0)), F_CU);
            pad.set_size_x(mm_to_iu(1.5));
            assert_eq!(pad.size(F_CU), V2::new(mm_to_iu(1.5), mm_to_iu(1.5)));
            pad.set_size_y(mm_to_iu(2.0));
            assert_eq!(pad.size(F_CU), V2::new(mm_to_iu(2.0), mm_to_iu(2.0)));
            pad.set_size_x(0);
            assert_eq!(pad.size(F_CU), V2::new(mm_to_iu(2.0), mm_to_iu(2.0)));
        }),
        ("the_size_of_a_rectangle_pad_changes_one_dimension", || {
            let mut pad = Pad::new(V2::default(), 2);
            pad.set_attribute(PadAttrib::Smd);
            pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Rectangle;
            pad.padstack.set_size(V2::new(mm_to_iu(1.0), mm_to_iu(0.5)), F_CU);
            pad.set_size_x(mm_to_iu(1.5));
            assert_eq!(pad.size(F_CU), V2::new(mm_to_iu(1.5), mm_to_iu(0.5)));
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn only_a_pad_with_copper_and_plating_can_have_a_number() {
    let mut npth = Pad::new(V2::default(), 2);
    npth.set_attribute(PadAttrib::Npth);
    assert!(!npth.can_have_number());
    let mut aperture = Pad::new(V2::default(), 2);
    aperture.padstack.layer_set = crate::pcb::layer::Lset::of(&[F_PASTE]);
    assert!(!aperture.can_have_number());
    let mut smd = Pad::new(V2::default(), 2);
    smd.set_attribute(PadAttrib::Smd);
    assert!(smd.can_have_number());
}

#[test]
fn swapped_pads_exchange_the_centres_of_their_shapes_and_keep_offset_and_orientation() {
    for (a_pos, a_offset, a_angle, b_pos, b_offset, b_angle) in [
        (V2::new(mm_to_iu(-1.5), 0), V2::default(), 0.0, V2::new(0, 0), V2::default(), 0.0),
        (V2::new(mm_to_iu(-1.5), mm_to_iu(0.6)), V2::new(mm_to_iu(0.6), 0), 90.0, V2::new(0, 0), V2::default(), 0.0),
        (
            V2::new(mm_to_iu(-2.0), mm_to_iu(0.5)),
            V2::new(mm_to_iu(0.3), mm_to_iu(0.1)),
            45.0,
            V2::new(mm_to_iu(2.0), mm_to_iu(-0.5)),
            V2::new(mm_to_iu(-0.2), mm_to_iu(0.4)),
            -30.0,
        ),
    ] {
        let mut a = round_pad(a_pos, a_offset, a_angle);
        let mut b = round_pad(b_pos, b_offset, b_angle);
        let (shape_a, shape_b) = (a.shape_pos(F_CU), b.shape_pos(F_CU));
        Pad::swap_shape_positions(&mut a, &mut b);
        assert_eq!((a.shape_pos(F_CU), b.shape_pos(F_CU)), (shape_b, shape_a));
        assert_eq!((a.padstack.copper_layer(F_CU).shape.offset, b.padstack.copper_layer(F_CU).shape.offset), (a_offset, b_offset));
        Pad::swap_shape_positions(&mut a, &mut b);
        assert_eq!((a.pos, b.pos), (a_pos, b_pos));
    }
}

#[test]
fn the_default_ipc_rounding_ratio_follows_the_smaller_side() {
    let mut pad = Pad::new(V2::default(), 2);
    pad.padstack.set_size(V2::new(mm_to_iu(4.0), mm_to_iu(1.0)), F_CU);
    assert_eq!(pad.default_ipc_rounding_ratio(F_CU), 0.25);
    pad.padstack.set_size(V2::new(mm_to_iu(4.0), mm_to_iu(2.0)), F_CU);
    assert_eq!(pad.default_ipc_rounding_ratio(F_CU), 0.125);
    assert!(!pad.has_meaningful_rounding_radius(F_CU));
    pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::RoundRect;
    assert!(pad.has_meaningful_rounding_radius(F_CU));
}

#[test]
fn repeated_router_probes_match_single_pad_hits_at_drill_edges_and_via_clearances() {
    let origin = V2::new(-3_200_000, 7_000_000);
    for shape in [PadShape::Circle, PadShape::Rectangle, PadShape::RoundRect, PadShape::Oval] {
        let mut pad = round_pad(origin, V2::new(1_400_000, -300_000), 37.);
        pad.padstack.copper_layer_mut(F_CU).shape.shape = shape;
        let hit = pad.hit_tester(5_000);
        assert!(hit(origin, 0));
        for accuracy in [0, 175_000] {
            for x in -8..=28 {
                for y in -25..=15 {
                    let at = origin + V2::new(x * 100_000, y * 100_000);
                    assert_eq!(hit(at, accuracy), pad.hit_test(at, accuracy, 5_000), "{shape:?} at {at:?}, tolerance {accuracy}");
                }
            }
        }
    }
}
