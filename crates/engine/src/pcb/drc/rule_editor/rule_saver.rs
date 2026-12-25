// Port of KiCad 10.0.8 pcbnew/drc/rule_editor/drc_re_rule_saver.cpp and drc_re_rule_saver.h.

use std::collections::HashMap;
use std::io;
use std::path::Path;

use super::constraint_data::format_rule_name;
use super::enums::{ConstraintName, RuleGenerationContext};
use super::rule_loader::LoadedPanelEntry;
use crate::font::strings::{EscapeContext, escape_string};
use crate::libeval::drc_rule::Severity;
use crate::libeval::layers::{LayerSet, PCB_LAYER_ID_COUNT};
use crate::pcb::board::Board;
use crate::pcb::layer::{B_SILKS, F_SILKS, PcbLayerId};
use crate::atomic_file::write as atomic_write;

fn format_layer_clause(layer_source: &str) -> String {
    if layer_source.is_empty() {
        return String::new();
    }
    if layer_source == "outer" || layer_source == "inner" {
        return format!("(layer {layer_source})");
    }
    format!("(layer \"{}\")", escape_string(layer_source, EscapeContext::QuotedStr))
}

fn generate_layer_clause(layers: LayerSet, board: Option<&Board>) -> String {
    let Some(board) = board else {
        return String::new();
    };
    if !layers.any() {
        return String::new();
    }

    let copper = layers.0 & LayerSet::all_cu_mask().0;
    if copper == LayerSet::external_cu_mask().0 {
        return "(layer outer)".to_string();
    }
    if copper == LayerSet::internal_cu_mask().0 {
        return "(layer inner)".to_string();
    }

    (0..PCB_LAYER_ID_COUNT)
        .find(|&layer| layers.contains(layer))
        .map_or(String::new(), |layer| format!("(layer \"{}\")", board.layer_name(PcbLayerId(layer))))
}

fn generate_severity_clause(severity: Severity) -> &'static str {
    match severity {
        Severity::Ignore => "(severity ignore)",
        Severity::Warning => "(severity warning)",
        Severity::Error => "(severity error)",
        Severity::Exclusion => "(severity exclusion)",
        _ => "",
    }
}

fn silk_condition(entry: &LoadedPanelEntry, front: &str, back: &str) -> String {
    let has_front = entry.layer_condition.contains(F_SILKS.0);
    let has_back = entry.layer_condition.contains(B_SILKS.0);
    if has_front && !has_back {
        format!("L == '{front}'")
    } else if has_back && !has_front {
        format!("L == '{back}'")
    } else {
        format!("L == '{front}' || L == '{back}'")
    }
}

#[derive(Default)]
pub struct DrcRuleSaver;

impl DrcRuleSaver {
    pub fn new() -> DrcRuleSaver {
        DrcRuleSaver
    }

    pub fn save_file(&self, path: &Path, entries: &[LoadedPanelEntry], board: Option<&Board>) -> io::Result<()> {
        atomic_write(path, self.generate_rules_text(entries, board).as_bytes())
    }

    pub fn generate_rules_text(&self, entries: &[LoadedPanelEntry], board: Option<&Board>) -> String {
        let mut result = "(version 1)\n".to_string();

        let mut grouped_entries: Vec<Vec<&LoadedPanelEntry>> = Vec::new();
        let mut group_index: HashMap<(&str, &str, &str, Option<usize>), usize> = HashMap::new();

        for entry in entries {
            let key = (entry.rule_name.as_str(), entry.condition.as_str(), entry.layer_source.as_str(), entry.source_rule);
            match group_index.get(&key) {
                Some(&index) => grouped_entries[index].push(entry),
                None => {
                    group_index.insert(key, grouped_entries.len());
                    grouped_entries.push(vec![entry]);
                }
            }
        }

        for group in &grouped_entries {
            let rule_text =
                if group.len() == 1 { self.generate_rule_text(group[0], board) } else { self.generate_merged_rule_text(group, board) };

            if !rule_text.is_empty() {
                result.push_str(&rule_text);
                result.push('\n');
            }
        }

        result
    }

    fn generate_rule_text(&self, entry: &LoadedPanelEntry, board: Option<&Board>) -> String {
        if !entry.was_edited && !entry.original_rule_text.is_empty() && entry.original_entry_count == 1 {
            return entry.original_rule_text.clone();
        }

        let Some(data) = &entry.constraint_data else {
            return String::new();
        };

        let mut rule_text = data.base.generated_rule.clone();

        if rule_text.is_empty()
            || entry.panel_type == ConstraintName::SilkToSoldermaskClearance
            || entry.panel_type == ConstraintName::SilkToSilkClearance
        {
            let mut context = RuleGenerationContext {
                rule_name: entry.rule_name.clone(),
                condition_expression: entry.condition.clone(),
                constraint_code: data.base.constraint_code,
                comment: data.base.comment.clone(),
                ..RuleGenerationContext::default()
            };

            let silk = match entry.panel_type {
                ConstraintName::SilkToSoldermaskClearance => Some(silk_condition(entry, "F.Mask", "B.Mask")),
                ConstraintName::SilkToSilkClearance => Some(silk_condition(entry, "F.SilkS", "B.SilkS")),
                _ => None,
            };

            if let Some(silk_cond) = silk {
                context.condition_expression = if context.condition_expression.is_empty() {
                    silk_cond
                } else {
                    format!("({silk_cond}) && {}", context.condition_expression)
                };
            } else if board.is_some() {
                context.layer_clause = if !entry.layer_source.is_empty() {
                    format_layer_clause(&entry.layer_source)
                } else {
                    generate_layer_clause(entry.layer_condition, board)
                };
            }

            rule_text = data.generate_rule(&context);
        }

        if entry.severity != Severity::Undefined && entry.severity != Severity::Error {
            let severity_clause = generate_severity_clause(entry.severity);
            if !severity_clause.is_empty() && !rule_text.contains("(severity") {
                if let Some(last_paren) = rule_text.rfind(')') {
                    rule_text = format!("{}\n\t{severity_clause})", &rule_text[..last_paren]);
                }
            }
        }

        rule_text
    }

    fn generate_merged_rule_text(&self, entries: &[&LoadedPanelEntry], board: Option<&Board>) -> String {
        let Some(first_entry) = entries.first() else {
            return String::new();
        };

        let all_unedited = entries.iter().all(|entry| !entry.was_edited);
        if all_unedited && !first_entry.original_rule_text.is_empty() && entries.len() as i32 == first_entry.original_entry_count {
            return first_entry.original_rule_text.clone();
        }

        let mut layer_clause = String::new();
        if let Some(entry) = entries.iter().find(|entry| entry.layer_condition.any() && board.is_some()) {
            layer_clause = if !entry.layer_source.is_empty() {
                format_layer_clause(&entry.layer_source)
            } else {
                generate_layer_clause(entry.layer_condition, board)
            };
        }

        let all_clauses: Vec<String> = entries
            .iter()
            .filter_map(|entry| entry.constraint_data.as_ref())
            .flat_map(|data| data.constraint_clauses())
            .filter(|clause| !clause.is_empty())
            .collect();

        let mut rule = format!("(rule {}\n", format_rule_name(&first_entry.rule_name));

        if !layer_clause.is_empty() {
            rule.push_str(&format!("\t{layer_clause}\n"));
        }

        for clause in &all_clauses {
            rule.push_str(&format!("\t{clause}\n"));
        }

        if !first_entry.condition.is_empty() {
            rule.push_str(&format!("\t(condition \"{}\")\n", escape_string(&first_entry.condition, EscapeContext::QuotedStr)));
        }

        if let Some(entry) = entries.iter().find(|entry| entry.severity != Severity::Undefined && entry.severity != Severity::Error) {
            rule.push_str(&format!("\t{}\n", generate_severity_clause(entry.severity)));
        }

        rule.push(')');
        rule
    }
}
