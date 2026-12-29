// Port of KiCad 10.0.8 eeschema/eeschema_jobs_handler.cpp (JobExportBom).

use std::collections::BTreeSet;
use std::path::Path;

use crate::pcb::export::jobs::{ERR_INVALID_INPUT_FILE, ERR_INVALID_OUTPUT_CONFLICT, ERR_UNKNOWN, JobOutcome, OK, ensure_path_exists};
use crate::pcb::export::{Reporter, Severity};
use crate::sch::field::{FieldId, MANDATORY_FIELDS, is_generated_field};
use crate::sch::netlist::{self, Netlist};
use crate::settings::bom_settings::{BomField, BomFmtPreset, BomPreset};
use crate::settings::params::ParamValue;

use super::bom_model::{DataModel, ITEM_NUMBER_VARIABLE, QUANTITY_VARIABLE, Reference, check_annotation, generated_field_display_name};
use super::{ExportSchBom, Job};

pub fn run(job: &Job) -> Option<JobOutcome> {
    let Job::ExportSchBom(job) = job else { return None };
    let mut reporter = Reporter::default();
    let code = export_bom(job, &mut reporter);
    Some(JobOutcome { code, reporter })
}

fn export_bom(job: &ExportSchBom, reporter: &mut Reporter) -> i32 {
    let outcome = netlist::with_variant_netlist(Path::new(&job.filename), &job.variant_names, |netlist| Ok(build_bom(job, netlist, reporter)));
    outcome.unwrap_or_else(|error| {
        if error.message().starts_with("Kelvin ") {
            reporter.report(format!("{error}\n"), Severity::Error);
        }
        reporter.report("Failed to load schematic\n", Severity::Error);
        ERR_INVALID_INPUT_FILE
    })
}

fn duplicate_sheet_names(netlist: &Netlist) -> usize {
    let design = netlist.design;
    let mut count = 0;
    for screen in 0..design.schematic.screens.len() {
        let Some(text_sheet) = (0..design.sheets.len()).find(|&sheet| design.sheets[sheet].screen == screen) else { continue };
        let names: Vec<String> = design
            .screen(screen)
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| match item {
                crate::sch::screen::SchItem::Sheet(_) => {
                    let sheet = design.sheet_item(screen, index);
                    Some(sheet.field(FieldId::SheetName).map_or(String::new(), |f| design.field_shown_text(&f.text.text, text_sheet)).to_lowercase())
                }
                _ => None,
            })
            .collect();
        for (i, name) in names.iter().enumerate() {
            count += names[i + 1..].iter().filter(|other| *other == name).count();
        }
    }
    count
}

fn named_preset(job_name: &str, project_presets: Vec<BomPreset>) -> Option<BomPreset> {
    let mut found = BomPreset::built_in_presets().into_iter().find(|preset| preset.name == job_name);
    if let Some(preset) = project_presets.into_iter().find(|preset| preset.name == job_name) {
        found = Some(preset);
    }
    found
}

fn named_format_preset(job_name: &str, project_presets: Vec<BomFmtPreset>) -> Option<BomFmtPreset> {
    let mut found = BomFmtPreset::built_in_presets().into_iter().find(|preset| preset.name == job_name);
    if let Some(preset) = project_presets.into_iter().find(|preset| preset.name == job_name) {
        found = Some(preset);
    }
    found
}

fn project_list<T: ParamValue>(netlist: &Netlist, key: &str) -> Vec<T> {
    let Some(serde_json::Value::Array(entries)) = netlist.loaded.project.as_ref().and_then(|project| project.get(key)) else { return Vec::new() };
    entries.iter().filter_map(T::from_json).collect()
}

fn template_field_names(netlist: &Netlist) -> Vec<String> {
    let Some(serde_json::Value::Array(entries)) = netlist.loaded.project.as_ref().and_then(|project| project.get("schematic.drawing.field_names")) else {
        return Vec::new();
    };
    let mut names: Vec<String> = Vec::new();
    for entry in entries {
        let (Some(name), Some(_), Some(_)) = (entry.get("name").and_then(|v| v.as_str()), entry.get("url"), entry.get("visible")) else { continue };
        let mandatory = MANDATORY_FIELDS.iter().any(|id| id.canonical_name().to_lowercase() == name.to_lowercase());
        if mandatory || names.iter().any(|existing| existing == name) {
            continue;
        }
        names.push(name.to_string());
    }
    names
}

fn build_bom(job: &ExportSchBom, netlist: &Netlist, reporter: &mut Reporter) -> i32 {
    let current_variant = job.variant_names.first().cloned().unwrap_or_default();
    let design = netlist.design;
    let mut references: Vec<Reference> = Vec::new();
    for sheet in netlist.hierarchy() {
        for symbol_ref in netlist.sheet_symbols(sheet) {
            let (screen, _, symbol) = symbol_ref;
            if design.symbol_ref(screen, symbol, sheet, false).starts_with('#') || design.lib_symbol(screen, symbol).is_none() {
                continue;
            }
            references.push(Reference::new(design, sheet, screen, symbol));
        }
    }
    if !references.is_empty() && check_annotation(&references) > 0 {
        reporter.report("Warning: schematic has annotation errors, please use the schematic editor to fix them\n", Severity::Warning);
    }
    if duplicate_sheet_names(netlist) > 0 {
        reporter.report("Warning: duplicate sheet names.\n", Severity::Warning);
    }

    let mut model = DataModel::new(netlist, references);
    model.set_current_variant(&current_variant);
    for id in MANDATORY_FIELDS {
        let name = id.canonical_name();
        model.add_column(name, name);
    }
    for variable in [QUANTITY_VARIABLE, ITEM_NUMBER_VARIABLE, "${DNP}", "${EXCLUDE_FROM_BOM}", "${EXCLUDE_FROM_BOARD}", "${EXCLUDE_FROM_SIM}"] {
        model.add_column(variable, &generated_field_display_name(variable));
    }
    let mut user_field_names: BTreeSet<String> = BTreeSet::new();
    for symbol in model.symbols() {
        for field in &symbol.fields {
            if !field.id.is_mandatory() && !field.private {
                user_field_names.insert(field.display_name().into_owned());
            }
        }
    }
    for name in &user_field_names {
        model.add_column(name, &generated_field_display_name(name));
    }
    for name in template_field_names(netlist) {
        if !user_field_names.contains(&name) {
            model.add_column(&name, &generated_field_display_name(&name));
        }
    }

    let preset = if !job.bom_preset_name.is_empty() {
        match named_preset(&job.bom_preset_name, project_list(netlist, "schematic.bom_presets")) {
            Some(preset) => preset,
            None => {
                reporter.report(format!("BOM preset '{}' not found\n", job.bom_preset_name), Severity::Error);
                return ERR_UNKNOWN;
            }
        }
    } else {
        job_preset(job, &model)
    };

    let format = if !job.bom_fmt_preset_name.is_empty() {
        match named_format_preset(&job.bom_fmt_preset_name, project_list(netlist, "schematic.bom_fmt_presets")) {
            Some(preset) => preset,
            None => {
                reporter.report(format!("BOM format preset '{}' not found\n", job.bom_fmt_preset_name), Severity::Error);
                return ERR_UNKNOWN;
            }
        }
    } else {
        BomFmtPreset {
            field_delimiter: job.field_delimiter.clone(),
            string_delimiter: job.string_delimiter.clone(),
            ref_delimiter: job.ref_delimiter.clone(),
            ref_range_delimiter: job.ref_range_delimiter.clone(),
            keep_tabs: job.keep_tabs,
            keep_line_breaks: job.keep_line_breaks,
            ..BomFmtPreset::default()
        }
    };

    let configured = if job.base.output_path.is_empty() {
        let stem = Path::new(&job.filename).file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        format!("{stem}.csv")
    } else {
        job.base.output_path.clone()
    };
    let has_variant_placeholder = configured.contains("${VARIANT}");
    let variants: Vec<String> = if job.variant_names.len() > 1 && has_variant_placeholder { job.variant_names.clone() } else { vec![current_variant] };
    for variant in variants {
        model.set_variant_names(vec![variant.clone()]);
        model.set_current_variant(&variant);
        model.update_references();
        model.apply_bom_preset(&preset);
        let chosen = if !job.base.working_output_path.is_empty() { &job.base.working_output_path } else { &configured };
        let out_path = job.base.resolve_output_path(&chosen.replace("${VARIANT}", &variant));
        if !ensure_path_exists(Path::new(&out_path), true) {
            reporter.report("Failed to create output directory\n", Severity::Error);
            return ERR_INVALID_OUTPUT_CONFLICT;
        }
        if crate::atomic_file::write_output(Path::new(&out_path), model.export(&format).as_bytes()).is_err() {
            reporter.report(format!("Unable to open destination '{out_path}'"), Severity::Error);
            return ERR_INVALID_INPUT_FILE;
        }
        reporter.report(format!("Wrote bill of materials to '{out_path}'."), Severity::Action);
    }
    OK
}

fn job_preset(job: &ExportSchBom, model: &DataModel) -> BomPreset {
    let normalize = |name: &str| -> String {
        if name.is_empty() {
            return String::new();
        }
        if is_generated_field(name) {
            return name.to_string();
        }
        let wrapped = format!("${{{name}}}");
        if is_generated_field(&wrapped) && model.get_field_name_col(&wrapped).is_some() { wrapped } else { name.to_string() }
    };
    let mut preset = BomPreset::default();
    let mut i = 0;
    for raw in &job.fields_ordered {
        let field_name = normalize(raw);
        if field_name.is_empty() {
            i += 1;
            continue;
        }
        if field_name == "*" {
            for model_field in model.fields_ordered() {
                let already_present = preset.fields_ordered.iter().any(|field| field.name == model_field.name);
                let later_in_list = job.fields_ordered.iter().any(|listed| normalize(listed) == model_field.name);
                if !already_present && !later_in_list {
                    preset.fields_ordered.push(BomField { name: model_field.name.clone(), label: model_field.name, show: true, group_by: false });
                }
            }
            continue;
        }
        let (name, show) = match field_name.strip_prefix("__") {
            Some(rest) => (rest.to_string(), false),
            None => (field_name, true),
        };
        let group_by = job.fields_group_by.contains(&name) || job.fields_group_by.contains(raw);
        let label = match job.fields_labels.get(i) {
            Some(label) if !label.is_empty() => label.clone(),
            _ if is_generated_field(&name) => generated_field_display_name(&name),
            _ => name.clone(),
        };
        preset.fields_ordered.push(BomField { name, label, show, group_by });
        i += 1;
    }
    preset.sort_asc = job.sort_asc;
    preset.sort_field = normalize(&job.sort_field);
    preset.filter_string = job.filter_string.clone();
    preset.group_symbols = job.group_symbols;
    preset.exclude_dnp = job.exclude_dnp;
    preset
}
