// Port of KiCad 10.0.8 DIALOG_FOOTPRINT_CHECKER::runChecks (pcbnew/dialogs/dialog_footprint_checker.cpp) with
// FOOTPRINT::CheckShortingPads, CheckClippedSilk and GetNetTiePads (pcbnew/footprint.cpp),
// PAD::SameLogicalPadAs (pcbnew/pad.h) and PADSTACK::RelevantShapeLayers (pcbnew/padstack.cpp). The attribute, pad
// and net-tie checks are the DRC port's (pcbnew/drc/drc_test_provider_footprint_checks.cpp).

use crate::pcb::board::indices;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::libeval::units::EdaUnits;

use super::super::drc::cache::DrcCaches;
use super::super::drc::code::DrcCode;
use super::super::drc::describe::item_description;
use super::super::drc::footprint_checks::{check_footprint_attributes, check_net_tie_pad_groups, check_net_ties, check_pad};
use super::super::drc::geometry::Courtyard;
use super::super::drc::item_props::map_pad_numbers_to_net_tie_groups;
use super::super::drc::job::DrcBoard;
use super::super::drc::provider::{DrcRun, RunOptions};
use super::super::expr::ExprBoard;
use super::super::expr::item::ItemId;
use super::super::footprint::Footprint;
use super::super::item::Drawing;
use super::super::layer::{B_CRTYD, B_MASK, B_SILKS, F_CRTYD, F_CU, F_MASK, F_SILKS, Lset, PcbLayerId};
use super::super::padstack::PadstackMode;
use super::{EditorDesignSettings, holder_board};

#[derive(Debug, Clone, PartialEq)]
pub struct Marker {
    pub code: DrcCode,
    pub detail: String,
    pub items: Vec<Kiid>,
    pub descriptions: Vec<String>,
    pub position: V2,
}

fn uuid(footprint: &Footprint, item: ItemId) -> Kiid {
    match item {
        ItemId::Pad { pad, .. } => footprint.pads[pad as usize].uuid,
        ItemId::FpDrawing { drawing, .. } => footprint.drawings[drawing as usize].uuid(),
        ItemId::FpZone { zone, .. } => footprint.zones[zone as usize].uuid,
        ItemId::Field { field, .. } => footprint.fields[field as usize].text.uuid,
        _ => footprint.uuid,
    }
}

pub fn run_checks(footprint: &Footprint, original: Option<&Footprint>, settings: &EditorDesignSettings) -> Vec<Marker> {
    let drc = DrcBoard::from_board(holder_board(footprint, original, settings));
    let board = drc.expr_board();
    let engine = drc.engine(&board);
    let caches = DrcCaches::generate(&engine, &board);
    let options = RunOptions { units: EdaUnits::Mm, report_all_track_errors: false, test_footprints: false };
    let run = DrcRun::new(&engine, &board, &caches, &drc.state, options, None);
    let fp = &drc.board.footprints[0];
    let mut markers = Vec::new();
    let mut mark = |code: DrcCode, detail: String, items: &[ItemId], position: V2| {
        let descriptions = items.iter().map(|&item| item_description(&drc.board, item, EdaUnits::Mm)).collect();
        markers.push(Marker { code, detail, items: items.iter().map(|&item| uuid(fp, item)).collect(), descriptions, position });
    };
    let courtyard = Courtyard::build(fp, drc.board.design.max_error);
    for (malformed, layer) in [(courtyard.malformed_front, F_CRTYD), (courtyard.malformed_back, B_CRTYD)] {
        if malformed {
            let shape = fp.drawings.iter().position(|drawing| matches!(drawing, Drawing::Shape(shape) if shape.layer == layer));
            let items: Vec<ItemId> = shape.map(|drawing| ItemId::FpDrawing { footprint: 0, drawing: drawing as u32 }).into_iter().collect();
            mark(DrcCode::MalformedCourtyard, String::new(), &items, V2::default());
        }
    }
    if !fp.allow_missing_courtyard && courtyard.front.outline_count() == 0 && courtyard.back.outline_count() == 0 {
        mark(DrcCode::MissingCourtyard, String::new(), &[ItemId::Footprint(0)], V2::default());
    }
    if let Some(detail) = check_footprint_attributes(fp) {
        mark(DrcCode::FootprintTypeMismatch, detail, &[ItemId::Footprint(0)], V2::default());
    }
    for index in indices(&fp.pads) {
        for (code, detail) in check_pad(&run, 0, index) {
            mark(code, detail.into_owned(), &[ItemId::Pad { footprint: 0, pad: index }], fp.pads[index as usize].pos);
        }
    }
    for (a, b, code, position) in shorting_pads(&board, fp) {
        mark(code, String::new(), &[a, b], position);
    }
    if fp.is_net_tie() {
        for detail in check_net_tie_pad_groups(fp) {
            mark(DrcCode::Footprint, detail, &[ItemId::Footprint(0)], V2::default());
        }
        for (items, position) in check_net_ties(&board, 0) {
            mark(DrcCode::ShortingItems, String::new(), &items, position);
        }
    }
    for (a, b, position) in clipped_silk(&board, fp) {
        mark(DrcCode::SilkMaskClearance, String::new(), &[a, b], position);
    }
    markers
}

fn net_tie_pads(fp: &Footprint, pad: usize) -> Vec<usize> {
    let map = map_pad_numbers_to_net_tie_groups(fp);
    let group = map.get(&fp.pads[pad].number).copied().unwrap_or(-1);
    if group < 0 {
        return Vec::new();
    }
    (0..fp.pads.len()).filter(|&other| map.get(&fp.pads[other].number).copied().unwrap_or(-1) == group).collect()
}

fn relevant_shape_layers(board: &ExprBoard, a: ItemId, b: ItemId) -> Vec<PcbLayerId> {
    let pad = |item: ItemId| match item {
        ItemId::Pad { pad, .. } => &board.board.footprints[0].pads[pad as usize],
        _ => unreachable!("only pads have padstacks here"),
    };
    let (a, b) = (pad(a), pad(b));
    if a.padstack.mode == PadstackMode::Normal && b.padstack.mode == PadstackMode::Normal {
        return vec![F_CU];
    }
    let mut layers = Lset::EMPTY;
    for layer in a.padstack.unique_layers().into_iter().chain(b.padstack.unique_layers()) {
        layers.set(layer);
    }
    layers.seq().collect()
}

fn shorting_pads(board: &ExprBoard, fp: &Footprint) -> Vec<(ItemId, ItemId, DrcCode, V2)> {
    let mut out = Vec::new();
    let item = |pad: usize| ItemId::Pad { footprint: 0, pad: pad as u32 };
    for (i, pad) in fp.pads.iter().enumerate() {
        let ties = net_tie_pads(fp, i);
        for (j, other) in fp.pads.iter().enumerate().skip(i + 1) {
            let (a, b) = (item(i), item(j));
            if let (Some(hole_a), Some(hole_b)) = (board.effective_hole_shape(a), board.effective_hole_shape(b))
                && has_hole(pad)
                && has_hole(other)
            {
                if pad.pos == other.pos {
                    out.push((a, b, DrcCode::DrilledHolesColocated, pad.pos));
                } else if hole_a.collide_seg(hole_b.get_seg(), 0, None, None) {
                    out.push((a, b, DrcCode::DrilledHolesTooClose, pad.pos));
                }
            }
            let same_logical_pad = !pad.number.is_empty() && pad.number == other.number;
            if same_logical_pad || ties.contains(&j) {
                continue;
            }
            if !pad.padstack.layer_set.and(other.padstack.layer_set).and(Lset::all_cu()).any() {
                continue;
            }
            if board.bounding_box(a).intersects(&board.bounding_box(b)) {
                for layer in relevant_shape_layers(board, a, b) {
                    let (shape_a, shape_b) = (board.effective_shape(a, layer), board.effective_shape(b, layer));
                    let mut position = V2::default();
                    if shape_a.as_ref().collide(&shape_b.as_ref(), 0, None, Some(&mut position)) {
                        out.push((a, b, DrcCode::ShortingItems, position));
                    }
                }
            }
        }
    }
    out
}

fn has_hole(pad: &super::super::pad::Pad) -> bool {
    let drill = pad.padstack.drill.size;
    drill.x > 0 && drill.y > 0
}

fn clipped_silk(board: &ExprBoard, fp: &Footprint) -> Vec<(ItemId, ItemId, V2)> {
    let mut out = Vec::new();
    let drawings: Vec<ItemId> = indices(&fp.drawings).map(|drawing| ItemId::FpDrawing { footprint: 0, drawing }).collect();
    let pads: Vec<ItemId> = indices(&fp.pads).map(|pad| ItemId::Pad { footprint: 0, pad }).collect();
    for &item in &drawings {
        let others = drawings.iter().copied().filter(|&other| other != item).chain(pads.iter().copied());
        for other in others {
            for (silk, mask) in [(F_SILKS, F_MASK), (B_SILKS, B_MASK)] {
                if !item.is_on_layer(board.board, silk) || !other.is_on_layer(board.board, mask) {
                    continue;
                }
                let (a, b) = (board.effective_shape(item, silk), board.effective_shape(other, mask));
                let (mut actual, mut position) = (0, V2::default());
                if a.as_ref().collide(&b.as_ref(), 0, Some(&mut actual), Some(&mut position)) {
                    out.push((item, other, position));
                }
            }
        }
    }
    out
}
