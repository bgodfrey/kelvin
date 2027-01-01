// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) Serialize methods of eeschema/sch_bitmap.cpp, sch_table.cpp,
// sch_tablecell.cpp, sch_group.cpp and sch_rule_area.cpp.

use kelvin_engine::sch::items::{Bitmap, Group, RuleArea, Table};
use prost_types::Any;

use super::pack;
use crate::kiapi::common::types as ct;
use crate::kiapi::schematic::types as st;
use crate::utils::{locked_state, pack_any, pack_kiid};

fn mode(on: bool) -> i32 {
    (if on { st::TableStrokeMode::TsmEnabled } else { st::TableStrokeMode::TsmDisabled }) as i32
}

pub(super) fn image(image: &Bitmap) -> Any {
    pack_any(&st::SchematicImage {
        id: pack_kiid(image.uuid),
        position: pack::vector(image.position),
        transform_origin_offset: pack::vector(image.transform_origin_offset),
        image_scale: Some(ct::Ratio { value: image.scale }),
        image_data: image.data.clone(),
        locked: locked_state(false),
        orientation: Some(ct::Angle { value_degrees: image.rotation }),
        opacity: Some(image.opacity),
    })
}

pub(super) fn table(table: &Table) -> Any {
    let cells = table.cells.iter().map(|cell| {
        let (column_span, row_span) = cell.span.unwrap_or((1, 1));
        st::SchematicTableCell { text_box: Some(pack::text_box_message(cell)), column_span, row_span }
    });
    pack_any(&st::SchematicTable {
        id: pack_kiid(table.uuid),
        column_count: table.column_count,
        column_widths: (0..table.column_count).filter_map(|column| pack::distance(table.column_width(column))).collect(),
        row_heights: (0..table.row_count()).filter_map(|row| pack::distance(table.row_height(row))).collect(),
        locked: locked_state(false),
        cells: cells.collect(),
        external_border: mode(table.stroke_external),
        header_separator: mode(table.stroke_header_separator),
        border_stroke: pack::stroke(&table.border_stroke),
        row_separators: mode(table.stroke_rows),
        column_separators: mode(table.stroke_columns),
        separators_stroke: pack::stroke(&table.separators_stroke),
    })
}

pub(super) fn group(group: &Group) -> Any {
    let mut members = group.members.clone();
    members.sort();
    pack_any(&st::Group { id: pack_kiid(group.uuid), name: group.name.clone(), items: members.into_iter().filter_map(pack_kiid).collect(), locked: locked_state(false) })
}

pub(super) fn rule_area(area: &RuleArea) -> Any {
    pack_any(&st::SchematicRuleArea {
        id: pack_kiid(area.polyline.uuid),
        shape: Some(pack::graphic_shape(&area.polyline)),
        locked: locked_state(false),
        exclude_from_sim: area.excluded_from_sim,
        exclude_from_bom: area.excluded_from_bom,
        exclude_from_board: area.excluded_from_board,
        dnp: area.dnp,
    })
}
