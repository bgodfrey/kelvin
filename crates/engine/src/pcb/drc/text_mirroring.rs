// Port of KiCad 10.0.9 pcbnew/drc/drc_test_provider_text_mirroring.cpp.

use super::super::expr::item::ItemId;
use super::super::layer::{Lset, B_CU, B_FAB, B_MASK, B_SILKS, F_CU, F_FAB, F_MASK, F_SILKS};
use super::super::text::Text;
use super::code::DrcCode;
use super::describe::item_position;
use super::off_board::Outline;
use super::provider::DrcRun;
use super::text_dims::{text_of, ITEM_TYPES};

fn check_text_mirroring(run: &mut DrcRun, item: ItemId, text: &Text, is_mirrored: bool, code: DrcCode) {
    if run.is_error_limit_exceeded(code) {
        return;
    }
    let layer = item.layer(run.board.board);
    let top_layers = Lset::of(&[F_CU, F_SILKS, F_MASK, F_FAB]);
    let bottom_layers = Lset::of(&[B_CU, B_SILKS, B_MASK, B_FAB]);
    let layer_match = (is_mirrored && top_layers.contains(layer)) || (!is_mirrored && bottom_layers.contains(layer));
    if layer_match && text.base.mirrored == is_mirrored {
        let violation = run.item(code, &[item], item_position(run.board, item), layer);
        run.report_violation(violation);
    }
}

pub fn run(run: &mut DrcRun) -> bool {
    if run.is_error_limit_exceeded(DrcCode::MirroredTextOnFrontLayer) && run.is_error_limit_exceeded(DrcCode::NonmirroredTextOnBackLayer) {
        return true;
    }
    let layers = Lset::of(&[F_CU, F_SILKS, F_MASK, F_FAB, B_CU, B_SILKS, B_MASK, B_FAB]);
    let mut items = Vec::new();
    run.for_each_geometry_item(&ITEM_TYPES, layers, |item| {
        items.push(item);
        true
    });
    let board = run.board.board;
    let outline = Outline::of_kicad11(run.board);
    for (index, &item) in items.iter().enumerate() {
        if !run.report_progress_every(index, items.len(), 500) {
            break;
        }
        let Some(text) = text_of(board, item) else { continue };
        if !run.engine.examines_item(item.uuid(board)) {
            continue;
        }
        let layer = item.layer(board);
        if !text.base.visible || !board.is_layer_enabled(layer) || outline.as_ref().is_some_and(|outline| outline.excludes(run.board, item)) {
            continue;
        }
        check_text_mirroring(run, item, &text, true, DrcCode::MirroredTextOnFrontLayer);
        check_text_mirroring(run, item, &text, false, DrcCode::NonmirroredTextOnBackLayer);
    }
    true
}
