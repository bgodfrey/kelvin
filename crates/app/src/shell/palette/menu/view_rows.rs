// Port of KiCad 10.0.8 common/tool/grid_menu.cpp and common/tool/zoom_menu.cpp, with the highlight entries of
// gerbview/tools/gerbview_selection_tool.cpp.

use kelvin_engine::libeval::units::{EdaDataType, EdaUnits, PCB_IU_SCALE, SCH_IU_SCALE};
use kelvin_engine::properties::units::message_text_from_value;

use super::super::super::model::Units;
use super::{Pick, Row, action_item};
use crate::shell::{State, View};
use crate::theme::space;

fn grid_label(s: &State, nm: i64) -> String {
    let (scale, value) = match s.ui.view {
        View::Board | View::Board3d | View::Gerber | View::Footprint => (&PCB_IU_SCALE, nm as f64),
        View::Schematic | View::Symbol => (&SCH_IU_SCALE, nm as f64 / 100.0),
    };
    let (primary, secondary) = match s.doc.cursor.units {
        Units::Mm => (EdaUnits::Mm, EdaUnits::Mils),
        Units::Mil => (EdaUnits::Mils, EdaUnits::Mm),
        Units::Inch => (EdaUnits::Inch, EdaUnits::Mm),
    };
    let text = |units| message_text_from_value(scale, units, value, true, EdaDataType::Distance);
    format!("{} ({})", text(primary), text(secondary))
}

pub(super) fn grid_rows(s: &State) -> Vec<Row> {
    let view = crate::shell::grid_slot(s.ui.view);
    let current = s.ui.grid[view];
    s.ui.grids[view]
        .iter()
        .enumerate()
        .map(|(i, &nm)| Row::Item { label: grid_label(s, nm), keys: Vec::new(), pick: Pick::Grid(i), disabled: None, checked: Some(i == current) })
        .collect()
}

fn zoom_label(factor: f64) -> String {
    let pct = factor * 100.0;
    if (pct - pct.round()).abs() < 0.05 { format!("{pct:.0}%") } else { format!("{pct:.1}%") }
}

pub(super) fn zoom_rows(s: &State) -> Vec<Row> {
    let zoom = s.zoom_indicator();
    let factors = s.zoom_factors();
    let nearest = factors.iter().enumerate().min_by(|a, b| {
        let score = |factor: &f64| (factor - zoom).abs() / zoom.max(f64::MIN_POSITIVE);
        score(a.1).total_cmp(&score(b.1)).then(a.0.cmp(&b.0))
    }).map(|(i, _)| i);
    factors
        .into_iter()
        .enumerate()
        .map(|(i, factor)| Row::Item { label: zoom_label(factor), keys: Vec::new(), pick: Pick::ZoomPreset(i), disabled: None, checked: Some(nearest == Some(i)) })
        .collect()
}

pub(super) fn gerber_rows(s: &State) -> Vec<Row> {
    let entries = s.highlight_menu_entries();
    let mut sub: Vec<Row> = entries
        .into_iter()
        .filter_map(|(action, label)| {
            let Some(Row::Item { keys, pick, disabled, checked, .. }) = action_item(s, s.keymap.binding(action).id, None) else { return None };
            Some(Row::Item { label, keys, pick, disabled, checked })
        })
        .collect();
    if !sub.is_empty() {
        sub.push(Row::Separator);
    }
    sub.extend(action_item(s, "gerbview.Control.highlightClear", None));
    vec![Row::Submenu { title: "Highlight", rows: sub }, Row::Separator, Row::Submenu { title: "Zoom", rows: zoom_rows(s) }, Row::Separator, Row::Submenu { title: "Grid", rows: grid_rows(s) }]
}

const GAP: f32 = 6.0;

pub(super) fn popup_room([left, top, right, bottom]: [f32; 4], width: f32, window: [f32; 2]) -> f32 {
    if left.max(window[0] - right) >= width + space::EDGE + GAP {
        window[1] - 2.0 * space::EDGE
    } else {
        top.max(window[1] - bottom) - space::EDGE - GAP
    }
}

pub(crate) fn place_popup(anchor: [f32; 4], size: [f32; 2], avoid: Option<[f32; 4]>, window: [f32; 2]) -> [f32; 2] {
    let edge = space::EDGE;
    let max_x = (window[0] - size[0] - edge).max(edge);
    let max_y = (window[1] - size[1] - edge).max(edge);
    let below = anchor[3] + GAP;
    let above = anchor[1] - GAP - size[1];
    let beside_right = anchor[2] + GAP;
    let beside_left = anchor[0] - GAP - size[0];
    let mut at = if below + size[1] <= window[1] - edge {
        [anchor[0], below]
    } else if above >= edge {
        [anchor[0], above]
    } else if beside_right + size[0] <= window[0] - edge {
        [beside_right, anchor[1]]
    } else if beside_left >= edge {
        [beside_left, anchor[1]]
    } else {
        [anchor[0], below]
    };
    at[0] = at[0].clamp(edge, max_x);
    at[1] = at[1].clamp(edge, max_y);
    if let Some(avoid) = avoid
        && at[0] < avoid[2]
        && at[0] + size[0] > avoid[0]
        && at[1] < avoid[3]
        && at[1] + size[1] > avoid[1]
    {
        let y = anchor[1].clamp(edge, max_y);
        let right = avoid[2] + GAP;
        let left = avoid[0] - GAP - size[0];
        let below = avoid[3] + GAP;
        let above = avoid[1] - GAP - size[1];
        if right <= max_x {
            at = [right.max(edge), y];
        } else if left >= edge {
            at = [left.min(max_x), y];
        } else if below <= max_y {
            at[1] = below.max(edge);
        } else if above >= edge {
            at[1] = above.min(max_y);
        }
    }
    at
}
