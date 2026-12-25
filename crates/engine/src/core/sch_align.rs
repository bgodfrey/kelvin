// Port of KiCad 10.0.8 eeschema/tools/sch_align_tool.cpp.

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::sch::screen::SchItem;
use crate::sch::std_sort;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::sch_edit::{Target, Work, apply, clean_up_selection, move_by, selection};
use super::sch_grid::{Grid, GridSizes, align, item_grid};
use super::{CommandError, sch_item};

const EDGES: &[&str] = &["left", "center_x", "right", "top", "center_y", "bottom"];

pub(super) const ITEM_ALIGN: CommandDef = CommandDef {
    name: "item.align",
    effects: &[],
    title: "Align items",
    description: "Aligns schematic items by their bounding boxes, as KiCad's align commands do: each item moves so \
                  that its left, right, top, or bottom edge, or its centre, equals the target item's. Without a target, \
                  the target is the leftmost, rightmost, topmost, or bottommost item, or for a centre the item with \
                  the smallest centre. A symbol, sheet, label, no-connect, or rule area then snaps its position to \
                  the 50 mil grid; other items move by the exact difference. Connected wires do not follow; wires \
                  are trimmed, junctions added, and wires cleaned up. Sheet pins are refused.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The items to align, all on one sheet.").required(),
        ArgDef::new("edge", ArgKind::Text, "The edge or centre to align.").values(EDGES).required(),
        ArgDef::new("target", ArgKind::Id, "Uuid, one of ids, of the item that stays put. Omitted: the leftmost, rightmost, topmost or bottommost item by `edge`; for a centre edge, the item with the smallest centre."),
        ArgDef::new("grid_current", ArgKind::Length, "Size in nanometres of the current grid. Accepted as grid.snap takes it; item.align does not read it. Omitted: no effect."),
        ArgDef::new("grid_connectable", ArgKind::Length, "Grid of connectable items in nanometres, rounded to 100 nm: the only grid item.align snaps to. Omitted: 1270000 (50 mils)."),
        ArgDef::new("grid_wires", ArgKind::Length, "Size in nanometres of the wire grid. Accepted as grid.snap takes it; item.align does not read it. Omitted: no effect."),
        ArgDef::new("grid_text", ArgKind::Length, "Size in nanometres of the text grid. Accepted as grid.snap takes it; item.align does not read it. Omitted: no effect."),
        ArgDef::new("grid_graphics", ArgKind::Length, "Size in nanometres of the graphics grid. Accepted as grid.snap takes it; item.align does not read it. Omitted: no effect."),
    ],
    kicad_actions: &[
        "eeschema.Align.alignLeft",
        "eeschema.Align.alignCenterX",
        "eeschema.Align.alignRight",
        "eeschema.Align.alignTop",
        "eeschema.Align.alignCenterY",
        "eeschema.Align.alignBottom",
    ],
    run: item_align,
};

fn adjust_delta_for_grid(work: &Work, item: &SchItem, delta: V2, sizes: &GridSizes) -> V2 {
    if delta == V2::ZERO || item_grid(work, item) != Grid::Connectable {
        return delta;
    }
    let position = match item {
        SchItem::Group(_) => work.bbox(item).centre(),
        _ => sch_item::position(item).unwrap_or(V2::ZERO),
    };
    let desired = position + delta;
    align(desired, sizes.of_kind(Grid::Connectable), true) - position
}

fn edge_value(edge: &str, bbox: &Box2I) -> i32 {
    match edge {
        "left" => bbox.left(),
        "right" => bbox.right(),
        "top" => bbox.top(),
        "bottom" => bbox.bottom(),
        "center_x" => bbox.centre().x,
        _ => bbox.centre().y,
    }
}

fn item_align(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let edge = args.text("edge");
    let sizes = GridSizes::of(args);
    let (doc, targets) = selection(commit, args.ids("ids"))?;
    let mut work = Work::new(commit.design(), doc);
    let mut boxes: Vec<(Kiid, Box2I)> = Vec::new();
    for target in targets {
        let Target::Item(id) = target else {
            return Err(CommandError::bad_argument("ids", "a sheet pin is not aligned by this command"));
        };
        let item = work.get(id).ok_or(CommandError::UnknownItem(id))?;
        boxes.push((id, work.bbox(&item)));
    }
    let descending = matches!(edge, "right" | "bottom");
    std_sort::sort_by(&mut boxes, |a, b| {
        if descending { edge_value(edge, &a.1) > edge_value(edge, &b.1) } else { edge_value(edge, &a.1) < edge_value(edge, &b.1) }
    });
    let target_value = match args.opt_id("target") {
        Some(id) => boxes
            .iter()
            .find(|(item, _)| *item == id)
            .map(|(_, bbox)| edge_value(edge, bbox))
            .ok_or_else(|| CommandError::argument("target", format!("{id} is not one of the items")))?,
        None => edge_value(edge, &boxes[0].1),
    };
    let horizontal = matches!(edge, "left" | "center_x" | "right");
    for (id, bbox) in &boxes {
        let difference = target_value - edge_value(edge, bbox);
        let delta = if horizontal { V2::new(difference, 0) } else { V2::new(0, difference) };
        if delta == V2::ZERO {
            continue;
        }
        let Some(item) = work.get(*id) else { continue };
        let delta = adjust_delta_for_grid(&work, &item, delta, &sizes);
        if delta != V2::ZERO {
            move_by(&mut work, *id, delta);
        }
    }
    let edited = std::mem::take(&mut work.edited);
    apply(commit, doc, edited)?;
    let aligned: Vec<Target> = boxes.iter().map(|(id, _)| Target::Item(*id)).collect();
    clean_up_selection(commit, doc, &aligned)
}
