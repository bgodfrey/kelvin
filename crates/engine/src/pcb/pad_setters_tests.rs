use super::layer::F_CU;
use super::pad::Pad;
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
