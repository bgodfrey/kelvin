
use super::parse_footprint_text;
use super::properties::{orphaned_footprint_layers, used_footprint_layers};
use crate::pcb::layer::{B_CU, F_CU, IN1_CU, RESCUE, Lset, PcbLayerId, USER_1};

fn footprint_on(layer: &str) -> crate::pcb::footprint::Footprint {
    parse_footprint_text(&format!(
        "(footprint \"x\" (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (layer \"F.Cu\") (fp_line (start 0 0) (end 1 0) (stroke (width 0.1) (type default)) (layer \"{layer}\")))"
    ))
    .unwrap()
}

fn user_layers(count: i32) -> Lset {
    Lset::of(&(0..count).map(|index| PcbLayerId(USER_1.0 + 2 * index)).collect::<Vec<_>>())
}

fn defaults() -> Lset {
    Lset::of(&[F_CU, B_CU]).or(Lset::internal_cu()).or(user_layers(4))
}

#[test]
fn an_inner_copper_layer_outside_the_custom_set_is_orphaned() {
    let copper = footprint_on("In1.Cu");
    assert!(orphaned_footprint_layers(&copper, Lset::of(&[F_CU, B_CU])).contains(IN1_CU));
}

fn corpus_footprint(relative: &str) -> crate::pcb::footprint::Footprint {
    let text = std::fs::read_to_string(crate::test_ref::reference(&format!("kicad/{relative}"))).expect("the footprint is read");
    parse_footprint_text(&text).unwrap()
}

#[test]
fn the_footprints_of_issue_24045_and_issue_25608_pass_the_orphan_check() {
    let footprint = corpus_footprint("qa/data/pcbnew/issue24045/QFN-24_L4.0-W4.0-P0.50-BL-EP2.6.kicad_mod");
    assert!(used_footprint_layers(&footprint).contains(RESCUE));
    assert_eq!(orphaned_footprint_layers(&footprint, defaults()), Lset::EMPTY);
    let footprint = corpus_footprint("qa/data/pcbnew/prettifier/Reverb_BTDR-1V.kicad_mod");
    let through_hole = footprint.pads.iter().fold(Lset::EMPTY, |layers, pad| layers.or(pad.padstack.layer_set));
    assert_eq!(through_hole.and(Lset::all_cu()), Lset::all_cu());
    assert_eq!(orphaned_footprint_layers(&footprint, Lset::all_cu_mask(2).or(Lset::of(&[USER_1]))), Lset::EMPTY);
}
