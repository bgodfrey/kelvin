// Port of KiCad 10.0.8 pcbnew/pad.cpp (GetSolderMaskExpansion, GetSolderPasteMargin), without the DRC rule
// overrides.

use crate::geom::V2;

use super::board::Board;
use super::footprint::Footprint;
use super::layer::*;
use super::pad::Pad;
use super::padstack::{is_back_layer, is_front_layer, PadShape};
use super::units::ki_round;

impl Pad {
    pub fn solder_mask_expansion(&self, board: &Board, footprint: Option<&Footprint>, layer: PcbLayerId) -> i32 {
        if !self.padstack.layer_set.and(Lset::all_cu()).any() {
            return 0;
        }
        let cu_layer = if is_front_layer(layer) {
            F_CU
        } else if is_back_layer(layer) {
            B_CU
        } else {
            return 0;
        };
        let mut margin = self
            .padstack
            .solder_mask_margin
            .or_else(|| footprint.and_then(|fp| fp.solder_mask_margin))
            .unwrap_or(board.design.solder_mask_expansion);
        if margin < 0 {
            let size = self.size(cu_layer);
            margin = margin.max(-size.x.min(size.y) / 2);
        }
        margin
    }

    pub fn solder_paste_margin(&self, board: &Board, footprint: Option<&Footprint>, layer: PcbLayerId) -> V2 {
        if !self.padstack.layer_set.and(Lset::all_cu()).any() {
            return V2::ZERO;
        }
        let cu_layer = if is_front_layer(layer) {
            F_CU
        } else if is_back_layer(layer) {
            B_CU
        } else {
            return V2::ZERO;
        };
        let margin = self
            .padstack
            .solder_paste_margin
            .or_else(|| footprint.and_then(|fp| fp.solder_paste_margin))
            .unwrap_or(board.design.solder_paste_margin);
        let ratio = self
            .padstack
            .solder_paste_margin_ratio
            .or_else(|| footprint.and_then(|fp| fp.solder_paste_margin_ratio))
            .unwrap_or(board.design.solder_paste_margin_ratio);
        let size = self.size(cu_layer);
        let mut pad_margin = V2::new(margin + ki_round(f64::from(size.x) * ratio), margin + ki_round(f64::from(size.y) * ratio));
        if self.shape(cu_layer) != PadShape::Custom {
            pad_margin.x = pad_margin.x.max(-size.x / 2);
            pad_margin.y = pad_margin.y.max(-size.y / 2);
        }
        pad_margin
    }
}
