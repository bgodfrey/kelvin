// Port of KiCad 10.0.8 eeschema/annotate.cpp (SCH_EDIT_FRAME::CheckAnnotate with ANNOTATE_ALL), the annotation
// error handler of DIALOG_ERC::OnRunERCClick in eeschema/dialogs/dialog_erc.cpp, and the warnings of JobExportNetlist
// and JobExportPythonBom in eeschema/eeschema_jobs_handler.cpp.

use std::collections::HashSet;

use crate::sch::annotate::{AnnotationErrorKind, AnnotationSettings, Reference, SymbolFilter, check_annotation, sheet_symbols};
use crate::sch::field::FieldId;
use crate::sch::netlist::Netlist;
use crate::sch::screen::SchItem;

use super::describe::shown_text;
use super::item::{ErcCode, ErcItem, ItemRef, Marker};

pub fn project_annotation_settings(netlist: &Netlist) -> AnnotationSettings {
    AnnotationSettings::from_project(|key| netlist.loaded.project.as_ref().and_then(|project| project.get(key)).and_then(|value| value.as_i64()))
}

pub fn annotation_markers(netlist: &Netlist, settings: &AnnotationSettings, filter: SymbolFilter) -> Vec<Marker> {
    let mut references = hierarchy_symbols(netlist, filter);
    if references.is_empty() {
        return Vec::new();
    }
    let symbol_ref = |reference: &Reference| {
        let items = &netlist.design.screen(reference.screen).items;
        let index = items.iter().position(|item| item.uuid() == reference.symbol).expect("a reference names a symbol of its screen");
        ItemRef::whole(reference.screen, index)
    };
    check_annotation(&mut references, settings)
        .into_iter()
        .map(|error| {
            let code = match error.kind {
                AnnotationErrorKind::Unannotated => ErcCode::Unannotated,
                AnnotationErrorKind::ExtraUnits => ErcCode::ExtraUnits,
                AnnotationErrorKind::DuplicateReference => ErcCode::DuplicateReference,
                AnnotationErrorKind::DifferentUnitValue => ErcCode::DifferentUnitValue,
            };
            let item = ErcItem::new(code).message(error.message).items(Some(symbol_ref(&error.first)), error.second.as_ref().map(symbol_ref));
            Marker { item, position: error.first.position, screen: error.first.screen, excluded: false, comment: String::new() }
        })
        .collect()
}

fn hierarchy_symbols(netlist: &Netlist, filter: SymbolFilter) -> Vec<Reference> {
    let schematic = &netlist.loaded.schematic;
    let mut references = Vec::new();
    for &sheet in &netlist.loaded.hierarchy {
        sheet_symbols(&mut references, schematic, &schematic.hierarchy[sheet], filter, false);
    }
    references
}

pub fn export_job_warnings(netlist: &mut Netlist) -> Vec<&'static str> {
    let mut warnings = Vec::new();
    let mut references = hierarchy_symbols(netlist, SymbolFilter::All);
    if !references.is_empty() && !check_annotation(&mut references, &project_annotation_settings(netlist)).is_empty() {
        warnings.push("Warning: schematic has annotation errors, please use the schematic editor to fix them");
    }
    if has_duplicate_sheet_names(netlist) {
        warnings.push("Warning: duplicate sheet names.");
    }
    warnings
}

pub fn has_duplicate_sheet_names(netlist: &Netlist) -> bool {
    let design = netlist.design;
    (0..design.schematic.screens.len()).any(|screen| {
        let Some(text_sheet) = (0..design.sheets.len()).find(|&sheet| design.sheets[sheet].screen == screen) else { return false };
        let mut names = HashSet::new();
        design.screen(screen).items.iter().enumerate().filter(|(_, item)| matches!(item, SchItem::Sheet(_))).any(|(index, _)| {
            let sheet = design.sheet_item(screen, index);
            let name = sheet.field(FieldId::SheetName).map_or(String::new(), |field| shown_text(design, &field.text.text, text_sheet));
            !names.insert(name.to_lowercase())
        })
    })
}
