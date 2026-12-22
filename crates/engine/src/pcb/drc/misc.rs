// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_misc.cpp.

use std::path::Path;

use crate::drawing_sheet::{build_draw_items, DrawItem, SheetContext};
use crate::geom::vector2d::V2;
use crate::libeval::drc_rule::DrcConstraintType;
use crate::project::env_vars::Environment;
use crate::properties::ItemRef;

use super::super::board::Board;
use super::super::expr::item::ItemId;
use super::super::item::{
    PCB_ARC_T, PCB_BARCODE_T, PCB_DIMENSION_T, PCB_FIELD_T, PCB_PAD_T, PCB_SHAPE_T, PCB_TABLECELL_T, PCB_TABLE_T, PCB_TARGET_T,
    PCB_TEXTBOX_T, PCB_TEXT_T, PCB_TRACE_T, PCB_VIA_T, PCB_ZONE_T,
};
use super::super::layer::{Lset, UNDEFINED_LAYER};
use super::super::pad::PadAttrib;
use super::super::text_vars::shown_text;
use super::code::DrcCode;
use super::describe::item_position;
use super::provider::DrcRun;
use super::report::{MarkerLayer, Violation};
use super::text_dims::{text_of, ITEM_TYPES};

pub const ALL_BASIC_ITEMS: [i32; 14] = [
    PCB_TRACE_T,
    PCB_VIA_T,
    PCB_ARC_T,
    PCB_SHAPE_T,
    PCB_TEXT_T,
    PCB_TEXTBOX_T,
    PCB_TARGET_T,
    PCB_BARCODE_T,
    PCB_DIMENSION_T,
    PCB_TABLE_T,
    PCB_TABLECELL_T,
    PCB_ZONE_T,
    PCB_FIELD_T,
    PCB_PAD_T,
];

pub fn run(run: &mut DrcRun) -> bool {
    if !run.is_error_limit_exceeded(DrcCode::InvalidOutline) {
        let _outline = super::phase::phase("misc: outline");
        super::misc_outline::test_outline(run);
    }
    if !run.is_error_limit_exceeded(DrcCode::DisabledLayerItem) {
        let _disabled = super::phase::phase("misc: disabled layers");
        test_disabled_layers(run);
    }
    if !run.is_error_limit_exceeded(DrcCode::UnresolvedVariable) {
        let _vars = super::phase::phase("misc: text vars");
        test_text_vars(run);
    }
    if !run.is_error_limit_exceeded(DrcCode::AssertionFailure)
        || !run.is_error_limit_exceeded(DrcCode::GenericWarning)
        || !run.is_error_limit_exceeded(DrcCode::GenericError)
    {
        let _assertions = super::phase::phase("misc: assertions");
        test_assertions(run);
    }
    if !run.is_error_limit_exceeded(DrcCode::MissingTuningProfile) {
        test_missing_tuning_profiles(run);
    }
    !run.cancelled
}

fn examined_items_of(run: &DrcRun, types: &[i32]) -> Vec<ItemId> {
    let (engine, pcb) = (run.engine, run.board.board);
    let mut items = Vec::new();
    run.for_each_geometry_item(types, Lset(u128::MAX), |item| {
        if engine.examines_local_item(item.uuid(pcb)) {
            items.push(item);
        }
        true
    });
    items
}

fn test_disabled_layers(run: &mut DrcRun) {
    let pcb = run.board.board;
    let disabled = Lset::all_cu().without(pcb.enabled_layers);
    let items = examined_items_of(run, &ALL_BASIC_ITEMS);
    for (index, &item) in items.iter().enumerate() {
        if run.is_error_limit_exceeded(DrcCode::DisabledLayerItem) || !run.report_progress_every(index, items.len(), 2000) {
            return;
        }
        let bad_layer = match item.view(pcb) {
            ItemRef::Pad(pad) => {
                let principal = matches!(pad.attribute, PadAttrib::Smd | PadAttrib::Conn) || !pad.padstack.layer_set.any();
                if principal && disabled.contains(item.layer(pcb)) { item.layer(pcb) } else { UNDEFINED_LAYER }
            }
            ItemRef::Via(via) => {
                let (top, bottom) = via.layer_pair();
                if disabled.contains(top) {
                    top
                } else if disabled.contains(bottom) {
                    bottom
                } else {
                    UNDEFINED_LAYER
                }
            }
            ItemRef::Zone(_) => UNDEFINED_LAYER,
            _ => disabled.and(item.layer_set(pcb)).seq().first().copied().unwrap_or(UNDEFINED_LAYER),
        };
        if bad_layer != UNDEFINED_LAYER {
            let mut violation = run.item(DrcCode::DisabledLayerItem, &[item], item_position(run.board, item), UNDEFINED_LAYER);
            violation.set_error_detail(&format!("(layer {})", bad_layer.name()));
            run.report_violation(violation);
        }
    }
}

fn drc_markers(text: &str, token: &str) -> Vec<String> {
    let pattern = format!("${{{token}");
    let mut found = Vec::new();
    let mut remaining = text;
    'outer: loop {
        let mut from = 0;
        while let Some(offset) = remaining[from..].find(&pattern) {
            let at = from + offset;
            let escaped = remaining[..at].ends_with('\\');
            let body = &remaining[at + pattern.len()..];
            if !escaped {
                if let Some(close) = body.find('}') {
                    let message = body[..close].trim_start_matches(|c: char| c.is_whitespace());
                    found.push(message.to_string());
                    remaining = &body[close + 1..];
                    continue 'outer;
                }
            }
            from = at + 1;
        }
        break;
    }
    found
}

fn test_assertion(run: &mut DrcRun, item: Option<ItemId>, text: &str, position: V2, layer: MarkerLayer) -> bool {
    let mut matched = false;
    for (token, code) in [("DRC_WARNING", DrcCode::GenericWarning), ("DRC_ERROR", DrcCode::GenericError)] {
        for message in drc_markers(text, token) {
            matched = true;
            if !run.is_error_limit_exceeded(code) {
                let uuids = item.map(|item| item.uuid(run.board.board)).into_iter().collect();
                let mut violation = Violation::new(code, uuids, position, layer);
                violation.message = message;
                run.report_violation(violation);
            }
        }
    }
    matched
}

fn can_hold_variable(raw: &str) -> bool {
    raw.contains(['$', '%', '{']) || raw.contains(crate::font::strings::ESCAPED_DOLLAR)
}

fn has_unresolved_variable(text: &str) -> bool {
    text.find("${").is_some_and(|at| text[at..].contains('}'))
}

fn test_text_vars(run: &mut DrcRun) {
    let pcb = run.board.board;
    let mut environment = Environment::from_process();
    if let Some(folder) = Path::new(&pcb.file_name).parent() {
        let display = folder.to_string_lossy();
        environment.set("KIPRJMOD", &if cfg!(windows) { display.replace('/', "\\") } else { display.into_owned() });
    }
    let items = examined_items_of(run, &ITEM_TYPES);
    for (index, &item) in items.iter().enumerate() {
        if run.is_error_limit_exceeded(DrcCode::UnresolvedVariable) || !run.report_progress_every(index, items.len(), 2000) {
            return;
        }
        let Some(text) = text_of(pcb, item) else { continue };
        if !can_hold_variable(&text.base.text) {
            continue;
        }
        let position = item_position(run.board, item);
        let layer = item.layer(pcb);
        if test_assertion(run, Some(item), &text.base.text, position, MarkerLayer::Board(layer)) {
            continue;
        }
        let footprint = item.parent_footprint().map(|fp| &*pcb.footprints[fp]);
        if has_unresolved_variable(&environment.expand(&shown_text(pcb, footprint, &text, 0), false)) {
            let violation = run.item(DrcCode::UnresolvedVariable, &[item], position, layer);
            run.report_violation(violation);
        }
    }
    let state = run.state;
    let Some(sheet) = &state.drawing_sheet else { return };
    if run.is_error_limit_exceeded(DrcCode::UnresolvedVariable) {
        return;
    }
    for item in build_draw_items(sheet, &pcb.sheet_page_info(), &pcb.sheet_title_block(), &sheet_context(pcb)) {
        if run.is_error_limit_exceeded(DrcCode::UnresolvedVariable) {
            break;
        }
        let DrawItem::Text(text) = item else { continue };
        if !test_assertion(run, None, &text.text, text.position, MarkerLayer::DrawingSheet) && has_unresolved_variable(&text.text) {
            let violation = Violation::new(DrcCode::UnresolvedVariable, Vec::new(), text.position, MarkerLayer::DrawingSheet);
            run.report_violation(violation);
        }
    }
}

fn sheet_context(pcb: &Board) -> SheetContext {
    let mut context = SheetContext::board();
    context.file_name = "dummyFilename".into();
    context.sheet_name = "dummySheet".into();
    context.sheet_layer = "dummyLayer".into();
    context.kicad_version = Some("10.0.8".into());
    context.flags.for_erc_drc = true;
    context.project = pcb.project.as_ref().map(|project| project.vars.clone()).unwrap_or_default();
    context
}

fn test_assertions(run: &mut DrcRun) {
    if !run.engine.has_rules_for_constraint_type(DrcConstraintType::Assertion) {
        return;
    }
    let pcb = run.board.board;
    for item in examined_items_of(run, &[]) {
        if run.is_error_limit_exceeded(DrcCode::AssertionFailure) {
            continue;
        }
        let mut failures: Vec<Violation> = Vec::new();
        run.engine.process_assertions(run.board, item, |constraint| {
            let mut violation = run.item(DrcCode::AssertionFailure, &[item], item_position(run.board, item), item.layer(pcb));
            violation.set_error_detail(&format!("({})", constraint.name(run.engine)));
            violation.rule = run.violating_rule(constraint);
            failures.push(violation);
        });
        for violation in failures {
            run.report_violation(violation);
        }
    }
}

fn test_missing_tuning_profiles(run: &mut DrcRun) {
    for (name, netclass) in &run.board.net_settings.net_classes {
        if run.is_error_limit_exceeded(DrcCode::MissingTuningProfile) {
            return;
        }
        if netclass.has_tuning_profile() && !run.state.tuning_profile_names.contains(&netclass.tuning_profile) {
            let mut violation = Violation::new(DrcCode::MissingTuningProfile, Vec::new(), V2::default(), super::report::MarkerLayer::Board(UNDEFINED_LAYER));
            violation.set_error_detail(&format!("(Net Class: {name}, Tuning Profile: {})", netclass.tuning_profile));
            run.report_violation(violation);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::drc_markers;

    #[test]
    fn drc_markers_follow_the_regex() {
        assert_eq!(drc_markers("${DRC_ERROR  start}", "DRC_ERROR"), vec!["start"]);
        assert_eq!(drc_markers("a ${DRC_ERROR x} b ${DRC_ERROR y}", "DRC_ERROR"), vec!["x", "y"]);
        assert!(drc_markers("\\${DRC_ERROR x}", "DRC_ERROR").is_empty());
        assert!(drc_markers("${DRC_ERROR x", "DRC_ERROR").is_empty());
    }
}
