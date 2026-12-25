// Port of KiCad 10.0.8 pcbnew/zone_filler.cpp (the item boxes and knockout drawings that ZONE_FILLER::Fill gathers once).

use crate::pcb::board::indices;
use std::collections::HashMap;

use rayon::prelude::*;

use crate::geom::box2::Box2I;

use super::super::board::Board;
use super::super::expr::item::ItemId;
use super::super::layer::{Lset, PcbLayerId, EDGE_CUTS, MARGIN};
use super::Worker;

pub(super) struct BoardIndex {
    pub(super) boxes: HashMap<ItemId, Box2I>,
    pub(super) copper_drawings: Vec<Vec<u32>>,
}

impl BoardIndex {
    pub(super) fn new(board: &Board, worker: &Worker) -> BoardIndex {
        let mut items: Vec<ItemId> = indices(&board.tracks).map(ItemId::Track).collect();
        items.extend(indices(&board.drawings).map(ItemId::Drawing));
        for (f, fp) in (0..).zip(board.footprints.iter()) {
            let footprint = f;
            items.push(ItemId::Footprint(footprint));
            items.extend(indices(&fp.pads).map(|pad| ItemId::Pad { footprint, pad }));
            items.extend(indices(&fp.fields).map(|field| ItemId::Field { footprint, field }));
            items.extend(indices(&fp.drawings).map(|drawing| ItemId::FpDrawing { footprint, drawing }));
        }
        let boxes: Vec<Vec<(ItemId, Box2I)>> =
            items.par_chunks(64).map(|chunk| chunk.iter().map(|&item| (item, worker.expr.bounding_box(item))).collect()).collect();
        let knockout_layers: Vec<PcbLayerId> = Lset::all_cu().seq().chain([EDGE_CUTS, MARGIN]).collect();
        let copper_drawings = board
            .footprints
            .par_iter()
            .enumerate()
            .map(|(f, fp)| {
                indices(&fp.drawings)
                    .filter(|&drawing| {
                        let item = ItemId::FpDrawing { footprint: f as u32, drawing };
                        knockout_layers.iter().any(|&layer| item.is_on_layer(board, layer))
                    })
                    .collect()
            })
            .collect();
        BoardIndex { boxes: boxes.into_iter().flatten().collect(), copper_drawings }
    }
}
