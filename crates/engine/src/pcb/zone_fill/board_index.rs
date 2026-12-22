// Port of KiCad 10.0.8 pcbnew/zone_filler.cpp (the item boxes and knockout drawings that ZONE_FILLER::Fill gathers once).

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
        let mut items: Vec<ItemId> = (0..board.tracks.len() as u32).map(ItemId::Track).collect();
        items.extend((0..board.drawings.len() as u32).map(ItemId::Drawing));
        for (f, fp) in board.footprints.iter().enumerate() {
            let footprint = f as u32;
            items.push(ItemId::Footprint(footprint));
            items.extend((0..fp.pads.len() as u32).map(|pad| ItemId::Pad { footprint, pad }));
            items.extend((0..fp.fields.len() as u32).map(|field| ItemId::Field { footprint, field }));
            items.extend((0..fp.drawings.len() as u32).map(|drawing| ItemId::FpDrawing { footprint, drawing }));
        }
        let boxes: Vec<Vec<(ItemId, Box2I)>> =
            items.par_chunks(64).map(|chunk| chunk.iter().map(|&item| (item, worker.expr.bounding_box(item))).collect()).collect();
        let knockout_layers: Vec<PcbLayerId> = Lset::all_cu().seq().into_iter().chain([EDGE_CUTS, MARGIN]).collect();
        let copper_drawings = board
            .footprints
            .par_iter()
            .enumerate()
            .map(|(f, fp)| {
                (0..fp.drawings.len() as u32)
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
