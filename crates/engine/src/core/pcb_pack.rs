// Port of KiCad 10.0.8 pcbnew/tools/edit_tool_move_fct.cpp (PackAndMoveFootprints) and
// pcbnew/autorouter/spread_footprints.cpp (SpreadFootprints, spreadRectangles and compareFootprintsbyRef) with
// GetTrailingInt (common/string_utils.cpp) as a command.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use crate::geom::{COORD_LIMIT, V2};
use crate::geom::box2::Box2I;
use crate::geom::rectpack2d::{RectXywhf, find_best_packing};
use crate::kiid::Kiid;
use crate::pcb::item_bbox::footprint_bbox;
use crate::pcb::footprint_editor::trailing_int;
use crate::pcb::units::ki_round;
use crate::sch::connectivity::design::ref_des_prefix;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::DocId;
use super::pcb_align::{Children, hierarchy, parent_footprint, refuse_locked};
use super::CommandError;

pub(super) const PACK_FOOTPRINTS: CommandDef = CommandDef {
    name: "board_item.pack_footprints",
    effects: &[],
    title: "Pack footprints",
    description: "Packs footprints together, as KiCad's Pack and Move Footprints does: footprints of one size are laid \
                  out in rows or columns in reference order, the blocks are packed tightly from the top-left corner of \
                  the footprints' box, and then all move by the offset of KiCad's interactive move that follows. A pad \
                  stands for its footprint; other items are left out. A locked footprint makes KiCad pack nothing, so \
                  it is refused.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The footprints.").required(),
        ArgDef::new("dx", ArgKind::Length, "The offset of the move after the packing, to the right, in nanometres.")
            .default("0"),
        ArgDef::new("dy", ArgKind::Length, "The offset of the move after the packing, down, in nanometres.").default("0"),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.packAndMoveFootprints"],
    run: pack_footprints,
};

const SCALE: i32 = 10_000;
const COMPONENT_GAP: i32 = 1_000_000;
const GROUP_GAP: i32 = 1_500_000;
const SINGLE_LINE_RATIO: u64 = 5;

fn compare_by_ref(a: &str, b: &str) -> Ordering {
    let (a_prefix, b_prefix) = (ref_des_prefix(a), ref_des_prefix(b));
    if a_prefix != b_prefix {
        return a_prefix.cmp(b_prefix);
    }
    trailing_int(a).cmp(&trailing_int(b))
}

fn spread_rectangles(rects: &mut [RectXywhf], area_size_x: i32, area_size_y: i32) {
    let mut max_side = (area_size_x / SCALE).max(area_size_y / SCALE);
    for _ in 0..2000 {
        let (result, any_unsuccessful) = find_best_packing(rects, max_side, 1);
        if result.is_none() || any_unsuccessful {
            max_side = (f64::from(max_side) * 1.2) as i32;
            continue;
        }
        break;
    }
}

fn squared_length(v: V2) -> i64 {
    i64::from(v.x) * i64::from(v.x) + i64::from(v.y) * i64::from(v.y)
}

fn packed_rect(bbox: &Box2I) -> RectXywhf {
    RectXywhf::new(0, 0, (bbox.width() / i64::from(SCALE)) as i32, (bbox.height() / i64::from(SCALE)) as i32, false)
}

fn packed_target(rect: RectXywhf, origin: V2) -> V2 {
    let mut target_pos = V2::new(rect.x.wrapping_mul(SCALE).wrapping_add(origin.x), rect.y.wrapping_mul(SCALE).wrapping_add(origin.y));
    let target_size = V2::new(rect.w.wrapping_mul(SCALE), rect.h.wrapping_mul(SCALE));
    if i64::from(target_pos.x) + i64::from(target_size.x) > i64::from(COORD_LIMIT) {
        target_pos.x -= COORD_LIMIT;
    }
    if i64::from(target_pos.y) + i64::from(target_size.y) > i64::from(COORD_LIMIT) {
        target_pos.y -= COORD_LIMIT;
    }
    target_pos
}

struct Block {
    fp_size: V2,
    bbox: Box2I,
    footprints: Vec<usize>,
}

pub(super) fn spread_footprints(footprints: &[(String, String, Box2I)], target_box_position: V2) -> Vec<V2> {
    let mut offsets = vec![V2::default(); footprints.len()];
    let mut sheets: BTreeMap<&str, (Box2I, Vec<Block>)> = BTreeMap::new();
    for (index, (sheet, _, bbox)) in footprints.iter().enumerate() {
        let size = bbox.size();
        let size = V2::new(size.x as i32 + COMPONENT_GAP, size.y as i32 + COMPONENT_GAP);
        let blocks = &mut sheets.entry(sheet.as_str()).or_insert_with(|| (Box2I::default(), Vec::new())).1;
        match blocks.iter_mut().find(|block| squared_length(block.fp_size) == squared_length(size)) {
            Some(block) => block.footprints.push(index),
            None => blocks.push(Block { fp_size: size, bbox: Box2I::default(), footprints: vec![index] }),
        }
    }
    for (sheet_bbox, blocks) in sheets.values_mut() {
        spread_sheet(footprints, &mut offsets, sheet_bbox, blocks);
    }
    let mut sheet_rects: Vec<RectXywhf> = sheets
        .values()
        .map(|(sheet_bbox, _)| {
            let mut rect = *sheet_bbox;
            rect.inflate_by(GROUP_GAP);
            packed_rect(&rect)
        })
        .collect();
    let sheets_area: i64 = sheets.values().map(|(sheet_bbox, _)| sheet_bbox.area()).sum();
    let area_side = (sheets_area as f64).sqrt() as i32;
    spread_rectangles(&mut sheet_rects, area_side, area_side);
    for ((sheet_bbox, blocks), rect) in sheets.values().zip(&sheet_rects) {
        let target_pos = packed_target(*rect, target_box_position);
        for &index in blocks.iter().flat_map(|block| &block.footprints) {
            offsets[index] = offsets[index] + (target_pos - sheet_bbox.position());
        }
    }
    offsets
}

fn spread_sheet(footprints: &[(String, String, Box2I)], offsets: &mut [V2], sheet_bbox: &mut Box2I, blocks: &mut Vec<Block>) {
    let moved = |index: usize, offsets: &[V2]| {
        let mut bbox = footprints[index].2;
        bbox.move_by(offsets[index]);
        bbox
    };
    blocks.sort_by_key(|block| squared_length(block.fp_size));
    for block in blocks.iter_mut() {
        let fp_size = block.fp_size;
        let count = block.footprints.len();
        let initial_side = (f64::from(fp_size.x) * f64::from(fp_size.y) * count as f64).sqrt();
        let vertical = fp_size.x >= fp_size.y;
        let mut initial_count_per_line = count as i32;
        if vertical {
            if fp_size.y as u64 * count as u64 / fp_size.x as u64 > SINGLE_LINE_RATIO {
                initial_count_per_line = (initial_side / f64::from(fp_size.y)) as i32;
            }
        } else if fp_size.x as u64 * count as u64 / fp_size.y as u64 > SINGLE_LINE_RATIO {
            initial_count_per_line = (initial_side / f64::from(fp_size.x)) as i32;
        }
        let mut optimal_count_per_line = initial_count_per_line;
        let mut optimal_remainder = count % optimal_count_per_line as usize;
        if optimal_remainder != 0 {
            for i in 2.max(initial_count_per_line - 2)..=(count as i32 - 2).min(initial_count_per_line + 2) {
                let r = count % i as usize;
                if r == 0 || r >= optimal_remainder {
                    optimal_count_per_line = i;
                    optimal_remainder = r;
                }
            }
        }
        block.footprints.sort_by(|&a, &b| compare_by_ref(&footprints[a].1, &footprints[b].1));
        let per_line = optimal_count_per_line as usize;
        for (i, &index) in block.footprints.iter().enumerate() {
            let mut position = fp_size / 2.0;
            let (along, across) = ((i / per_line) as i32, (i % per_line) as i32);
            if vertical {
                position.x = position.x.wrapping_add(fp_size.x.wrapping_mul(along));
                position.y = position.y.wrapping_add(fp_size.y.wrapping_mul(across));
            } else {
                position.x = position.x.wrapping_add(fp_size.x.wrapping_mul(across));
                position.y = position.y.wrapping_add(fp_size.y.wrapping_mul(along));
            }
            offsets[index] = offsets[index] + (position - moved(index, &offsets).origin());
            let mut new_bbox = moved(index, &offsets);
            new_bbox.inflate_by(COMPONENT_GAP / 2);
            block.bbox.merge(&new_bbox);
        }
    }
    let mut block_rects: Vec<RectXywhf> = blocks.iter().map(|block| packed_rect(&block.bbox)).collect();
    let blocks_area: i64 = blocks.iter().map(|block| block.bbox.area()).sum();
    let area_side = ki_round((blocks_area as f64).sqrt());
    spread_rectangles(&mut block_rects, area_side, area_side);
    for (block, rect) in blocks.iter().zip(&block_rects) {
        let target_pos = packed_target(*rect, V2::default());
        for &index in &block.footprints {
            offsets[index] = offsets[index] + (target_pos - block.bbox.position());
            sheet_bbox.merge(&moved(index, offsets));
        }
    }
}

fn pack_footprints(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let design = commit.design();
    let (mut footprints, mut promoted) = (Vec::new(), Vec::new());
    for id in hierarchy(design, args.ids("ids"), Children::Keep)? {
        match parent_footprint(design, id) {
            Some(footprint) if footprint.pads.iter().any(|pad| pad.uuid == id) => promoted.push(footprint.uuid),
            Some(_) => {}
            None if design.pcb().footprints.iter().any(|footprint| footprint.uuid == id) => footprints.push(id),
            None => {}
        }
    }
    let mut selection: Vec<Kiid> = Vec::new();
    for id in footprints.into_iter().chain(promoted) {
        if !selection.contains(&id) {
            selection.push(id);
        }
    }
    refuse_locked(commit, &selection)?;
    if selection.is_empty() {
        return Err(CommandError::bad_argument("ids", "no footprint among the ids"));
    }
    let board = commit.design().pcb();
    let mut items = Vec::new();
    let mut footprints_bbox = Box2I::default();
    for &id in &selection {
        let footprint = board.footprints.iter().find(|footprint| footprint.uuid == id).expect("a selected footprint");
        let bbox = footprint_bbox(board, footprint, false)
            .ok_or_else(|| CommandError::Refused(format!("the box of footprint {id} is not ported")))?;
        footprints_bbox.merge(&bbox);
        items.push((String::new(), footprint.reference().to_string(), bbox));
    }
    let offsets = spread_footprints(&items, footprints_bbox.normalize().origin());
    let delta = commit.design().offset(DocId::Board, i64::from(args.length("dx")), i64::from(args.length("dy")))?;
    for (id, offset) in selection.into_iter().zip(offsets) {
        let total = V2::new(
            i32::try_from(i64::from(offset.x) + i64::from(delta.x))
                .map_err(|_| CommandError::bad_argument("dx", "the item would leave the board range of about 1 m; move it less"))?,
            i32::try_from(i64::from(offset.y) + i64::from(delta.y))
                .map_err(|_| CommandError::bad_argument("dy", "the item would leave the board range of about 1 m; move it less"))?,
        );
        commit.translate(DocId::Board, id, total)?;
    }
    Ok(())
}
