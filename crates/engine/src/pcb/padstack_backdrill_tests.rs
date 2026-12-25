use crate::geom::V2;

use super::layer::{B_CU, F_CU, IN1_CU, PcbLayerId, UNDEFINED_LAYER};
use super::padstack::{DrillProps, DrillShape, Padstack};
use super::padstack_backdrill::BackdrillMode;
use super::units::mm_to_iu;

const IN2_CU: PcbLayerId = PcbLayerId(6);

fn square(mm: f64) -> V2 {
    V2 { x: mm_to_iu(mm), y: mm_to_iu(mm) }
}

fn stack_with_drill() -> Padstack {
    let mut stack = Padstack::new();
    stack.drill.size = square(0.4);
    stack
}

fn drill(mm: f64, start: PcbLayerId, end: PcbLayerId) -> DrillProps {
    DrillProps { size: square(mm), shape: DrillShape::Circle, start, end, is_filled: None, is_capped: None }
}

#[test]
fn backdrill_slot_mapping_cases() {
    let cases: [(&str, fn()); 5] = [
        ("a_top_backdrill_uses_the_secondary_drill_and_starts_on_the_front_layer", || {
            let mut stack = stack_with_drill();
            stack.set_backdrill_mode(BackdrillMode::BackdrillTop);
            stack.set_backdrill_size(true, Some(mm_to_iu(0.7)));
            stack.set_backdrill_end_layer(true, IN1_CU);
            assert!(stack.secondary_drill.size.x > 0);
            assert_eq!((stack.secondary_drill.start, stack.secondary_drill.end), (F_CU, IN1_CU));
            assert_eq!(stack.tertiary_drill.size.x, 0);
            assert_eq!(stack.backdrill_mode(), BackdrillMode::BackdrillTop);
            assert_eq!(stack.backdrill_size(true), Some(mm_to_iu(0.7)));
            assert_eq!(stack.backdrill_end_layer(true), IN1_CU);
        }),
        ("a_bottom_backdrill_uses_the_tertiary_drill_and_starts_on_the_back_layer", || {
            let mut stack = stack_with_drill();
            stack.set_backdrill_mode(BackdrillMode::BackdrillBottom);
            stack.set_backdrill_size(false, Some(mm_to_iu(0.7)));
            stack.set_backdrill_end_layer(false, IN2_CU);
            assert!(stack.tertiary_drill.size.x > 0);
            assert_eq!((stack.tertiary_drill.start, stack.tertiary_drill.end), (B_CU, IN2_CU));
            assert_eq!(stack.secondary_drill.size.x, 0);
            assert_eq!(stack.backdrill_mode(), BackdrillMode::BackdrillBottom);
            assert_eq!(stack.backdrill_size(false), Some(mm_to_iu(0.7)));
            assert_eq!(stack.backdrill_end_layer(false), IN2_CU);
        }),
        ("the_getters_read_the_slots_that_a_dialog_wrote_without_a_swap", || {
            let mut stack = Padstack::new();
            stack.secondary_drill = drill(0.9, F_CU, IN1_CU);
            stack.tertiary_drill = drill(0.7, B_CU, IN2_CU);
            assert_eq!(stack.backdrill_mode(), BackdrillMode::BackdrillBoth);
            assert_eq!((stack.backdrill_size(true), stack.backdrill_end_layer(true)), (Some(mm_to_iu(0.9)), IN1_CU));
            assert_eq!((stack.backdrill_size(false), stack.backdrill_end_layer(false)), (Some(mm_to_iu(0.7)), IN2_CU));
        }),
        ("the_slot_layout_of_kicad_10_reads_each_side_from_the_slot_with_the_matching_start_layer", || {
            let mut stack = Padstack::new();
            stack.secondary_drill = drill(0.8, B_CU, IN2_CU);
            stack.tertiary_drill = drill(0.6, F_CU, IN1_CU);
            assert_eq!(stack.backdrill_mode(), BackdrillMode::BackdrillBoth);
            assert_eq!((stack.backdrill_size(true), stack.backdrill_end_layer(true)), (Some(mm_to_iu(0.6)), IN1_CU));
            assert_eq!((stack.backdrill_size(false), stack.backdrill_end_layer(false)), (Some(mm_to_iu(0.8)), IN2_CU));
        }),
        ("a_top_backdrill_in_the_tertiary_slot_reads_as_a_top_backdrill", || {
            let mut stack = Padstack::new();
            stack.tertiary_drill = drill(0.6, F_CU, IN1_CU);
            assert_eq!(stack.backdrill_mode(), BackdrillMode::BackdrillTop);
            assert_eq!((stack.backdrill_size(true), stack.backdrill_end_layer(true)), (Some(mm_to_iu(0.6)), IN1_CU));
            assert_eq!(stack.backdrill_size(false), None);
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn backdrill_editing_cases() {
    let cases: [(&str, fn()); 5] = [
        ("editing_a_size_keeps_the_slot_and_the_value", || {
            let mut stack = stack_with_drill();
            stack.set_backdrill_mode(BackdrillMode::BackdrillBottom);
            stack.set_backdrill_size(false, Some(mm_to_iu(0.7)));
            stack.set_backdrill_end_layer(false, IN2_CU);
            stack.set_backdrill_size(false, Some(mm_to_iu(0.8)));
            assert_eq!(stack.backdrill_mode(), BackdrillMode::BackdrillBottom);
            assert_eq!(stack.backdrill_size(false), Some(mm_to_iu(0.8)));
            assert_eq!(stack.backdrill_end_layer(false), IN2_CU);
            assert_eq!(stack.secondary_drill.size.x, 0);
        }),
        ("clearing_the_mode_removes_both_backdrills", || {
            let mut stack = stack_with_drill();
            stack.set_backdrill_mode(BackdrillMode::BackdrillTop);
            stack.set_backdrill_size(true, Some(mm_to_iu(0.7)));
            stack.set_backdrill_mode(BackdrillMode::NoBackdrill);
            assert_eq!(stack.backdrill_mode(), BackdrillMode::NoBackdrill);
            assert_eq!((stack.secondary_drill.size.x, stack.tertiary_drill.size.x), (0, 0));
        }),
        ("editing_a_backdrill_of_kicad_10_stays_in_its_slot_and_keeps_the_start_layer", || {
            let mut stack = Padstack::new();
            stack.tertiary_drill = drill(0.6, F_CU, IN1_CU);
            stack.set_backdrill_size(true, Some(mm_to_iu(0.75)));
            assert_eq!((stack.tertiary_drill.size.x, stack.tertiary_drill.start), (mm_to_iu(0.75), F_CU));
            assert_eq!(stack.secondary_drill.size.x, 0);
            assert_eq!(stack.backdrill_mode(), BackdrillMode::BackdrillTop);
            assert_eq!(stack.backdrill_size(true), Some(mm_to_iu(0.75)));
        }),
        ("clearing_the_end_layer_removes_the_backdrill", || {
            let mut stack = stack_with_drill();
            stack.set_backdrill_mode(BackdrillMode::BackdrillTop);
            stack.set_backdrill_size(true, Some(mm_to_iu(0.7)));
            stack.set_backdrill_end_layer(true, IN1_CU);
            stack.set_backdrill_end_layer(true, UNDEFINED_LAYER);
            assert_eq!(stack.backdrill_mode(), BackdrillMode::NoBackdrill);
            assert_eq!(stack.backdrill_size(true), None);
            assert_eq!(stack.secondary_drill.size.x, 0);
        }),
        ("clearing_a_side_collapses_a_duplicate_of_that_side_in_both_slots", || {
            let mut stack = Padstack::new();
            stack.secondary_drill = drill(0.7, F_CU, IN1_CU);
            stack.tertiary_drill = drill(0.6, F_CU, IN1_CU);
            stack.set_backdrill_size(true, None);
            assert_eq!((stack.secondary_drill.size.x, stack.tertiary_drill.size.x), (0, 0));
            assert_eq!(stack.backdrill_mode(), BackdrillMode::NoBackdrill);
        }),
    ];
    crate::test_ref::run_cases(&cases);
}
