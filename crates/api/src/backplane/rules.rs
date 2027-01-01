// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/api/api_handler_pcb.cpp (handleGetCustomDesignRules,
// handleSetCustomDesignRules, handleEditCustomRules, canonicalRules, writeMergedRules).

use std::collections::BTreeMap;

use kelvin_engine::backplane::merge::{Insert, edit_rules, merge_rules, order_rules, rule_key, rule_name, split_rules};
use kelvin_engine::core::{Engine, actor_for_client};
use kelvin_engine::pcb::drc::rule_editor::parse_rules_text;

use super::rule_text::{format_rule, rules_message};
use crate::kiapi::backplane::coedit;
use crate::kiapi::board as kb;
use crate::kiapi::board::commands as bc;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;

use bc::CustomRulesStatus as Status;

fn invalid(error_text: impl Into<String>) -> bc::CustomRulesResponse {
    bc::CustomRulesResponse { status: Status::CrsInvalid as i32, rules: Vec::new(), error_text: error_text.into() }
}

fn read_file(engine: &Engine) -> Option<String> {
    let file = engine.design().drc_rules_file()?;
    std::fs::read(file).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

pub(super) fn status(engine: &Engine) -> Status {
    match read_file(engine) {
        None => Status::CrsNone,
        Some(text) if parse_rules_text(&text, "File").is_ok() => Status::CrsValid,
        Some(_) => Status::CrsInvalid,
    }
}

pub(crate) fn get(engine: &Engine) -> (bc::CustomRulesResponse, Option<String>) {
    let Some(text) = read_file(engine) else {
        return (bc::CustomRulesResponse { status: Status::CrsNone as i32, ..Default::default() }, None);
    };
    match parse_rules_text(&text, "File") {
        Ok(rules) => (bc::CustomRulesResponse { status: Status::CrsValid as i32, rules: rules_message(&text, &rules), error_text: String::new() }, Some(text)),
        Err(error) => (invalid(error.to_string()), None),
    }
}

fn canonical(text: &str) -> BTreeMap<String, String> {
    let rules = parse_rules_text(text, "File").unwrap_or_default();
    rules_message(text, &rules).iter().filter_map(|rule| Some((rule.name.clone(), format_rule(rule).ok()?))).collect()
}

fn write(engine: &mut Engine, client: &str, what: &str, [base, ours, before]: [&str; 3]) -> Result<Option<bc::CustomRulesResponse>, ApiResponseStatus> {
    let mut conflicts = Vec::new();
    let text = &merge_rules(base, ours, before, &mut conflicts);
    if let Err(error) = parse_rules_text(text, "EditCustomRules") {
        return Ok(Some(invalid(error.to_string())));
    }
    if text != before {
        let with_the_person = engine.write_drc_rules(text).map_err(|error| bad_request(format!("Failed to write custom rules file: {error}")))?;
        engine.post_conflicts("rules_conflict", "rules", "", &with_the_person);
    }
    engine.post_conflicts("rules_conflict", "rules", client, &conflicts);
    engine.record_settings_change("rules", actor_for_client(client), what, &conflicts);
    Ok(None)
}

pub(crate) fn set(engine: &mut Engine, client: &str, read: &mut BTreeMap<String, String>, rules: &[kb::CustomRule]) -> Result<bc::CustomRulesResponse, ApiResponseStatus> {
    let given: Vec<String> = match rules.iter().map(format_rule).collect() {
        Ok(given) => given,
        Err(error) => return Ok(invalid(error)),
    };
    let disk = read_file(engine).unwrap_or_default();
    let base = read.get(client).unwrap_or(&disk).clone();
    let known = canonical(&base);
    let removed: Vec<String> = known.keys().filter(|name| !rules.iter().any(|rule| rule.name == **name)).cloned().collect();
    let changed: Vec<String> = given.into_iter().filter(|text| known.get(&rule_name(text)) != Some(text)).collect();
    let names: Vec<&str> = rules.iter().map(|rule| rule.name.as_str()).collect();
    let ours = order_rules(&edit_rules(&base, &changed, &removed, Insert::Last), &names);
    if let Some(refused) = write(engine, client, "Set custom rules", [&base, &ours, &disk])? {
        return Ok(refused);
    }
    read.insert(client.to_owned(), ours);
    Ok(get(engine).0)
}

pub(crate) fn edit(engine: &mut Engine, client: &str, read: &mut BTreeMap<String, String>, request: &coedit::EditCustomRules) -> Result<bc::CustomRulesResponse, ApiResponseStatus> {
    let mut upserts = Vec::new();
    for rule in &request.upsert {
        match format_rule(rule) {
            Ok(text) => upserts.push(text),
            Err(error) => return Ok(invalid(format!("rule '{}': {error}", rule.name))),
        }
    }
    let disk = read_file(engine).unwrap_or_default();
    let before = &request.insert_before;
    let insert = match request.insert() {
        coedit::RuleInsertPosition::RipLast => Insert::Last,
        coedit::RuleInsertPosition::RipFirst => Insert::First,
        coedit::RuleInsertPosition::RipBefore => {
            let in_file = split_rules(&disk).iter().any(|part| part.key == rule_key(before));
            if !in_file || request.remove.contains(before) {
                let removed = if in_file { " after this request's removals" } else { "" };
                return Ok(invalid(format!("insert_before: no rule '{before}' in the rules file{removed}")));
            }
            Insert::Before(before)
        }
    };
    let ours = edit_rules(&disk, &upserts, &request.remove, insert);
    if let Some(refused) = write(engine, client, "Edit custom rules", [&disk, &ours, &disk])? {
        return Ok(refused);
    }
    let known = edit_rules(read.get(client).unwrap_or(&disk), &upserts, &request.remove, insert);
    read.insert(client.to_owned(), known);
    Ok(get(engine).0)
}
