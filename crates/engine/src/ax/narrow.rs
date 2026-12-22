use std::collections::HashSet;
use std::sync::Arc;

use crate::core::checks::Narrowing;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_bbox::zone_bbox;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::drc::engine::ERROR_LIMIT;
use crate::pcb::expr::item::ItemId;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::{drawing_bbox, pad_bbox, text_bbox};
use crate::pcb::layer::{B_ADHES, B_CRTYD, B_CU, B_FAB, B_MASK, B_PASTE, B_SILKS, EDGE_CUTS, F_ADHES, F_CRTYD, F_CU, F_FAB, F_MASK, F_PASTE, F_SILKS, Lset, MARGIN, PcbLayerId};
use crate::pcb::track::BoardTrack;

use super::check::Found;
use super::names::Names;
use super::region::EXACT_REACH;
use super::sought::Sought;

const TRACK_CODES: [DrcCode; 4] = [DrcCode::DanglingTrack, DrcCode::DanglingVia, DrcCode::TrackOnPostMachinedLayer, DrcCode::TrackNotCenteredOnVia];
const SILK_AND_MASK_CODES: [DrcCode; 3] = [DrcCode::SilkClearance, DrcCode::SilkMaskClearance, DrcCode::SoldermaskBridge];
const COPPER_CODES: [DrcCode; 2] = [DrcCode::StarvedThermal, DrcCode::ConnectionWidth];
const SILK_AND_MASK_LAYERS: [PcbLayerId; 4] = [F_SILKS, B_SILKS, F_MASK, B_MASK];
const SILK_TARGET_LAYERS: [PcbLayerId; 16] = [F_CU, F_SILKS, F_MASK, F_ADHES, F_PASTE, F_CRTYD, F_FAB, B_CU, B_SILKS, B_MASK, B_ADHES, B_PASTE, B_CRTYD, B_FAB, EDGE_CUTS, MARGIN];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum SilkMask {
    Never,
    Near,
    Always,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Touch {
    copper: bool,
    silk_mask: SilkMask,
}

impl Touch {
    pub(super) const NOTHING: Touch = Touch { copper: false, silk_mask: SilkMask::Never };
    pub(super) const ANYTHING: Touch = Touch { copper: true, silk_mask: SilkMask::Always };

    pub(super) fn and(self, other: Touch) -> Touch {
        Touch { copper: self.copper || other.copper, silk_mask: self.silk_mask.max(other.silk_mask) }
    }

    pub(super) fn track(board: &Board, track: &BoardTrack) -> Touch {
        let layers = track.layer_set(board.copper_layer_count, board.design.tent_vias_front, board.design.tent_vias_back);
        let silk_mask = if meets_silk_or_mask(layers) {
            SilkMask::Always
        } else if layers.contains(F_CU) || layers.contains(B_CU) {
            SilkMask::Near
        } else {
            SilkMask::Never
        };
        Touch { copper: true, silk_mask }
    }

    pub(super) fn drawing(drawing: &Drawing) -> Touch {
        let layer = drawing.layer();
        let silk_mask = if SILK_TARGET_LAYERS.contains(&layer) { SilkMask::Always } else { SilkMask::Never };
        Touch { copper: layer.is_copper(), silk_mask }
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Narrowed {
    pub(super) skipped: Vec<DrcCode>,
    pub(super) tracks: Option<Arc<HashSet<Kiid>>>,
    pub(super) nets: Option<Arc<HashSet<i32>>>,
    pub(super) zones_hidden: (usize, usize),
}

impl Narrowed {
    pub(super) fn narrowing(&self) -> Narrowing {
        Narrowing { ignored: self.skipped.clone(), tracks: self.tracks.clone(), nets: self.nets.clone(), items: None, courtyards: Vec::new(), layers: None, near: None, hidden_zones: Vec::new() }
    }

    pub(super) fn skips(&self, code: DrcCode) -> bool {
        self.skipped.contains(&code)
    }

    pub(super) fn carries(&self, found: &Found, net_of: impl Fn(&Kiid) -> Option<i32>) -> bool {
        let is = |code: &DrcCode| code.settings_key() == found.code;
        let unexamined = |tracks: &Arc<HashSet<Kiid>>| found.uuids.first().is_some_and(|track| !tracks.contains(track));
        let unaffected = |nets: &Arc<HashSet<i32>>| !replaced(&listed_nets(found, &net_of), nets);
        self.skipped.iter().any(is) || (TRACK_CODES.iter().any(is) && self.tracks.as_ref().is_some_and(unexamined)) || (COPPER_CODES.iter().any(is) && self.nets.as_ref().is_some_and(unaffected))
    }
}

fn is_copper(found: &Found) -> bool {
    COPPER_CODES.iter().any(|code| code.settings_key() == found.code)
}

fn listed_nets(found: &Found, net_of: &impl Fn(&Kiid) -> Option<i32>) -> Vec<Option<i32>> {
    found.uuids.iter().map(net_of).collect()
}

fn replaced(listed: &[Option<i32>], nets: &HashSet<i32>) -> bool {
    listed.is_empty() || listed.iter().any(|net| net.is_none_or(|net| nets.contains(&net)))
}

pub(super) struct Edit<'a> {
    pub(super) boxes: Vec<Box2I>,
    pub(super) items: &'a HashSet<Kiid>,
    pub(super) renetted: &'a [&'a (Kiid, Box2I)],
    pub(super) touch: Touch,
    pub(super) nets: Option<HashSet<i32>>,
    pub(super) margin: i32,
    pub(super) base: &'a [Found],
    pub(super) board_uuid: Kiid,
    pub(super) net_reach: i32,
    pub(super) sought: &'a Sought,
}

pub(super) fn narrowed(edit: Edit, board: &Board, names: &Names) -> Narrowed {
    let Edit { mut boxes, items, renetted, mut touch, nets, margin, base, board_uuid, net_reach, sought } = edit;
    let renetted_ids: HashSet<Kiid> = renetted.iter().map(|(id, _)| *id).collect();
    let renets = !renetted_ids.is_empty();
    if !renetted_ids.is_empty() {
        let tracks: Vec<&BoardTrack> = board.tracks.iter().filter(|track| renetted_ids.contains(&track.uuid())).collect();
        if tracks.len() < renetted_ids.len() {
            touch = Touch::ANYTHING;
        }
        touch = tracks.iter().fold(touch, |touch, track| touch.and(Touch::track(board, track)));
        boxes.extend(renetted.iter().map(|(_, bbox)| *bbox));
    }
    let mut tracks: HashSet<Kiid> = items.iter().copied().chain(renetted_ids).collect();
    let mut reach = Vec::new();
    if touch.copper {
        reach = boxes.iter().map(|bbox| bbox.inflated_by(EXACT_REACH)).collect();
        let joints = joints_meeting(board, names, &reach);
        reach.extend(joints);
        tracks.extend(board.tracks.iter().zip(names.track_boxes(board)).filter(|(_, bbox)| meets(&reach, bbox)).map(|(track, _)| track.uuid()));
    }
    let within_limit = TRACK_CODES.iter().all(|code| base.iter().filter(|found| found.code == code.settings_key()).count() + 2 * tracks.len() <= ERROR_LIMIT as usize);
    let outline_named = base.iter().any(|found| found.code == DrcCode::InvalidOutline.settings_key() && (found.uuids.is_empty() || found.uuids.contains(&board_uuid)));
    let mut skipped = Vec::new();
    if !outline_named {
        skipped.push(DrcCode::InvalidOutline);
    }
    if !touch.copper {
        skipped.extend(COPPER_CODES);
    }
    let silk_and_mask_unreached = match touch.silk_mask {
        SilkMask::Never => true,
        SilkMask::Near => !reaches_silk_or_mask(board, names, &reach.iter().map(|bbox| bbox.inflated_by(margin)).collect::<Vec<_>>()),
        SilkMask::Always => false,
    };
    if silk_and_mask_unreached {
        skipped.extend(SILK_AND_MASK_CODES);
    }
    let nets = nets.filter(|_| touch.copper && !renets).map(|edited| Arc::new(examined_nets(edited, board, names, &boxes, net_reach, base, sought)));
    Narrowed { skipped, tracks: within_limit.then(|| Arc::new(tracks)), nets, zones_hidden: (0, board.zones.len()) }
}

fn examined_nets(edited: HashSet<i32>, board: &Board, names: &Names, boxes: &[Box2I], net_reach: i32, base: &[Found], sought: &Sought) -> HashSet<i32> {
    let mut nets = edited;
    if net_reach > 0 {
        let near: Vec<Box2I> = boxes.iter().map(|bbox| bbox.inflated_by(EXACT_REACH.saturating_add(net_reach))).collect();
        nets.extend(nets_near(board, names, &near));
    }
    let findings: Vec<&Found> = base.iter().filter(|found| is_copper(found)).collect();
    sought.prime(&findings.iter().flat_map(|found| found.uuids.iter().copied()).collect::<Vec<_>>());
    let net_of = |uuid: &Kiid| sought.net_of(uuid, board);
    let listed: Vec<Vec<Option<i32>>> = findings.iter().map(|found| listed_nets(found, &net_of)).collect();
    loop {
        let more: HashSet<i32> = listed.iter().filter(|nets_of| replaced(nets_of, &nets)).flatten().flatten().copied().filter(|net| !nets.contains(net)).collect();
        if more.is_empty() {
            return nets;
        }
        nets.extend(more);
    }
}

fn nets_near(board: &Board, names: &Names, near: &[Box2I]) -> HashSet<i32> {
    let max_error = board.design.max_error;
    let mut nets = HashSet::new();
    nets.extend(board.tracks.iter().zip(names.track_boxes(board)).filter(|(_, bbox)| meets(near, bbox)).map(|(track, _)| track.net()));
    nets.extend(board.zones.iter().filter(|zone| !zone.is_rule_area && meets(near, &zone_bbox(zone))).map(|zone| zone.net));
    nets.extend(board.drawings.iter().filter_map(|drawing| shape_net(drawing).filter(|_| drawing_bbox(board, None, drawing).is_none_or(|bbox| meets(near, &bbox)))));
    for (footprint, whole) in board.footprints.iter().zip(names.whole_boxes(board)) {
        if !meets(near, whole) {
            continue;
        }
        nets.extend(footprint.pads.iter().filter(|pad| meets(near, &pad_bbox(pad, max_error))).map(|pad| pad.net));
        nets.extend(footprint.zones.iter().filter(|zone| !zone.is_rule_area && meets(near, &zone_bbox(zone))).map(|zone| zone.net));
        nets.extend(footprint.drawings.iter().filter_map(|drawing| shape_net(drawing).filter(|_| drawing_bbox(board, Some(footprint), drawing).is_none_or(|bbox| meets(near, &bbox)))));
    }
    nets
}

fn shape_net(drawing: &Drawing) -> Option<i32> {
    match drawing {
        Drawing::Shape(shape) => Some(shape.net),
        _ => None,
    }
}

fn meets(reach: &[Box2I], bbox: &Box2I) -> bool {
    reach.iter().any(|rect| rect.intersects(bbox))
}

fn meets_silk_or_mask(layers: Lset) -> bool {
    SILK_AND_MASK_LAYERS.iter().any(|&layer| layers.contains(layer))
}

fn joints_meeting(board: &Board, names: &Names, reach: &[Box2I]) -> Vec<Box2I> {
    let max_error = board.design.max_error;
    let near = board.footprints.iter().zip(names.whole_boxes(board)).filter(|(_, whole)| meets(reach, whole));
    let pads = near.flat_map(|(footprint, _)| footprint.pads.iter().map(move |pad| pad_bbox(pad, max_error)));
    let vias = board.tracks.iter().zip(names.track_boxes(board)).filter(|(track, _)| matches!(track, BoardTrack::Via(_))).map(|(_, bbox)| *bbox);
    pads.chain(vias).filter(|bbox| meets(reach, bbox)).map(|bbox| bbox.inflated_by(EXACT_REACH)).collect()
}

fn reaches_silk_or_mask(board: &Board, names: &Names, reach: &[Box2I]) -> bool {
    let max_error = board.design.max_error;
    let on_them = |item: ItemId| SILK_AND_MASK_LAYERS.iter().any(|&layer| item.is_on_layer(board, layer));
    let boxed = |bbox: Option<Box2I>| bbox.is_none_or(|bbox| meets(reach, &bbox));
    let drawings = board.drawings.iter().enumerate().any(|(index, drawing)| on_them(ItemId::Drawing(index as u32)) && boxed(drawing_bbox(board, None, drawing)));
    let zones = || board.zones.iter().any(|zone| meets_silk_or_mask(zone.layers) && meets(reach, &zone_bbox(zone)));
    let tracks = || {
        board.tracks.iter().zip(names.track_boxes(board)).any(|(track, bbox)| meets_silk_or_mask(track.layer_set(board.copper_layer_count, board.design.tent_vias_front, board.design.tent_vias_back)) && meets(reach, bbox))
    };
    let footprints = || {
        board.footprints.iter().zip(names.whole_boxes(board)).enumerate().any(|(f, (footprint, whole))| {
            let index = f as u32;
            let masked_field = footprint.fields.iter().any(|field| field.text.layer == F_MASK || field.text.layer == B_MASK);
            if !meets(reach, whole) && !masked_field {
                return false;
            }
            footprint.pads.iter().enumerate().any(|(pad, data)| on_them(ItemId::Pad { footprint: index, pad: pad as u32 }) && meets(reach, &pad_bbox(data, max_error)))
                || footprint.fields.iter().enumerate().any(|(field, data)| on_them(ItemId::Field { footprint: index, field: field as u32 }) && meets(reach, &text_bbox(board, Some(footprint), &data.text)))
                || footprint.drawings.iter().enumerate().any(|(drawing, data)| on_them(ItemId::FpDrawing { footprint: index, drawing: drawing as u32 }) && boxed(drawing_bbox(board, Some(footprint), data)))
                || footprint.zones.iter().any(|zone| meets_silk_or_mask(zone.layers) && meets(reach, &zone_bbox(zone)))
        })
    };
    drawings || zones() || tracks() || footprints()
}
