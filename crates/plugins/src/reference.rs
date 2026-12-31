use std::collections::BTreeMap;
use std::sync::LazyLock;

use kelvin_engine::ax::Doc;
use kelvin_engine::core::{ArgDef, ArgKind};
use serde::Serialize;
use serde_json::{Value, json};

use crate::policy::{self, Operation};

pub const TYPES: &str = include_str!("../kelvin.d.ts");
const GROUPS_SHOWN: usize = 24;
const COMMANDS_FOUND: usize = 8;
const COMMANDS_USAGE: usize = 3;
const TITLE_SHOWN: usize = 90;
const CALLS: &str = " Calls: ";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Named {
    pub name: String,
    pub kind: &'static str,
    pub title: String,
    #[serde(rename = "use", skip_serializing_if = "Option::is_none")]
    pub usage: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hit {
    pub kind: &'static str,
    pub name: String,
    pub text: String,
}

fn words(filter: &str) -> Vec<String> {
    filter.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_lowercase).collect()
}

fn score(words: &[String], name: &str, title: &str, body: &str) -> Option<u32> {
    let (name, title, body) = (name.to_lowercase(), title.to_lowercase(), body.to_lowercase());
    words.iter().try_fold(0, |total, word| {
        let found = if name.contains(word.as_str()) {
            8
        } else if title.contains(word.as_str()) {
            4
        } else if body.contains(word.as_str()) {
            1
        } else {
            return None;
        };
        Some(total + found)
    })
}

fn ranked(filter: &str) -> Vec<(u32, Operation)> {
    let words = words(filter);
    let mut found: Vec<(u32, Operation)> = policy::operations()
        .filter(|op| op.refusal().is_none())
        .filter_map(|op| score(&words, op.name, op.title, op.description).map(|score| (score, op)))
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.name.cmp(b.1.name)));
    found
}

fn kind(op: &Operation) -> &'static str {
    if op.command { "command" } else { "query" }
}

pub fn groups() -> Value {
    let mut sizes: BTreeMap<&str, usize> = BTreeMap::new();
    let (mut commands, mut queries) = (0, 0);
    for op in policy::operations().filter(|op| op.refusal().is_none()) {
        *sizes.entry(op.name.split(['.', '_']).next().unwrap_or(op.name)).or_default() += 1;
        if op.command { commands += 1 } else { queries += 1 }
    }
    let mut sizes: Vec<(&str, usize)> = sizes.into_iter().collect();
    sizes.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let shown: Vec<String> = sizes.iter().take(GROUPS_SHOWN).map(|(group, size)| format!("{group} {size}")).collect();
    json!({
        "commands": commands,
        "queries": queries,
        "groups": format!("{}, and {} smaller groups", shown.join(", "), sizes.len().saturating_sub(GROUPS_SHOWN)),
        "hint": "kelvin.commands(\"words\") finds the calls for a need, best first, with the arguments of the first ones; kelvin.help(name) gives every argument",
    })
}

pub(crate) fn spec_fields(name: &str) -> Option<String> {
    (name == "kelvin.parts.create").then(kelvin_engine::parts::spec_help)
}

pub(crate) fn usage_hint(name: &str) -> String {
    let Some(op) = policy::operation(name) else { return format!("kelvin.help({name:?}) lists the arguments") };
    let mut fields = Vec::new();
    let mut bytes = 0;
    for def in op.args.iter().filter(|a| a.required).chain(op.args.iter().filter(|a| !a.required)) {
        let arg = kelvin_engine::ax::argument_doc(name, def);
        let field = format!("{}{}: {}", arg.name, if def.required { "" } else { "?" }, arg.kind);
        bytes += field.len() + 2;
        if bytes > 480 {
            fields.push(format!("… see kelvin.help({name:?})"));
            break;
        }
        fields.push(field);
    }
    let method = if op.command { "apply" } else { "query" };
    let mut hint = format!("kelvin.{method}({name:?}, {{{}}})", fields.join(", "));
    if let Some(guide) = kelvin_engine::ax::operation_guide(name)
        && let Some(example) = guide.example.or(guide.call.as_deref())
        && example.len() <= 180 && example != hint
    {
        hint.push_str(&format!(" Example: {example}"));
    }
    hint
}

pub fn usage(name: &str) -> Option<String> {
    policy::operation(name).map(|op| signature(op.name, op.args))
}

pub(crate) fn kelvin_name(op: &str) -> &'static str {
    match op {
        "query" => "kelvin.query",
        "apply" => "kelvin.apply",
        "try_labels" => "kelvin.tryLabels",
        "try_copper" => "kelvin.tryCopper",
        "items" => "kelvin.items",
        "parts" => "kelvin.footprints",
        "pads" => "kelvin.pads",
        "properties" => "kelvin.properties",
        "report" => "kelvin.drc",
        "summary" => "kelvin.summary",
        "find" => "kelvin.find",
        "item" => "kelvin.item",
        "near" => "kelvin.near",
        "measure" => "kelvin.measure",
        "measure_neck" => "kelvin.measure.neck",
        "measure_coverage" => "kelvin.measure.coverage",
        "drc_local" => "kelvin.drc.local",
        "lib_find" => "kelvin.lib.find",
        "lib_symbol" => "kelvin.lib.symbol",
        "lib_footprint" => "kelvin.lib.footprint",
        "lib_pick" => "kelvin.lib.pick",
        "lib_libraries" => "kelvin.lib.libraries",
        "rules" => "kelvin.rules",
        "review" => "kelvin.review",
        "stitch_plan" => "kelvin.board.stitchPlan",
        "trace_plan" => "kelvin.board.tracePlan",
        "pours" => "kelvin.board.pours",
        "file_write" => "kelvin.write",
        "file_read" => "kelvin.read",
        "conflicts" => "kelvin.conflicts",
        "file_list" => "kelvin.files",
        "diff" => "kelvin.diff",
        "xray" => "kelvin.xray",
        "export_fab" => "kelvin.export.fab",
        "fab_check" => "kelvin.fab.check",
        "fab_read" => "kelvin.fab.read",
        "export_ibom" => "kelvin.export.ibom",
        "export_model" => "kelvin.export.model",
        "export_layers" => "kelvin.export.layers",
        "export_render3d" => "kelvin.export.render3d",
        "panel_plan" => "kelvin.panel.plan",
        "panel_write" => "kelvin.panel.write",
        "check_design" => "kelvin.check.design",
        "check_report" => "kelvin.check.report",
        "check_withdraw" => "kelvin.check.withdraw",
        "check_findings" => "kelvin.check.findings",
        "check_datasheets" => "kelvin.check.datasheets",
        "check_unchecked" => "kelvin.check.unchecked",
        "order_check" => "kelvin.order.check",
        "order_swap" => "kelvin.order.swap",
        "assembly_read" => "kelvin.assembly.read",
        "assembly_guide" => "kelvin.assembly.guide",
        "assembly_package" => "kelvin.assembly.package",
        "assembly_change" => "kelvin.assembly.change",
        "assembly_check" => "kelvin.assembly.check",
        "assembly_trace" => "kelvin.assembly.trace",
        "assembly_bom" => "kelvin.assembly.bom",
        "case_measure" => "kelvin.case.measure",
        "case_build" => "kelvin.case.build",
        "case_check" => "kelvin.case.check",
        "datasheet" => "kelvin.parts.specFromDatasheet",
        "datasheet_read" => "kelvin.datasheet",
        "part_import" => "kelvin.parts.import",
        "part_zip" => "kelvin.parts.importZip",
        "part_create" => "kelvin.parts.create",
        "blender_open" => "kelvin.blender.open",
        "sim_run" => "kelvin.sim.run",
        "zones_at" => "kelvin.board.zonesAt",
        "mark" | "release" | "rewind" => "kelvin.attempt",
        "commands" => "kelvin.commands",
        "intent" => "kelvin.intent",
        "help" => "kelvin.help",
        "import" => "kelvin.import",
        "outline" => "kelvin.board.outline",
        "selection" => "kelvin.selection",
        "plugins" => "kelvin.plugins",
        _ => "",
    }
}

pub(crate) fn doc_signature(doc: &Doc) -> Option<String> {
    let segment = doc.name.rsplit('.').next()?;
    let text = doc.about.split(CALLS).next()?;
    let start = text.rfind(&format!("function {segment}("))
        .or_else(|| text.rfind(&format!("function {segment}<")))
        .or_else(|| text.rfind(&format!("{segment}(")))
        .or_else(|| text.rfind(" ("))
        .or_else(|| text.starts_with('(').then_some(0))?;
    let (parameters, _) = split_parameters(&text[start..])?;
    Some(format!("{}{parameters}", doc.name))
}

fn split_parameters(declaration: &str) -> Option<(&str, &str)> {
    let parameters = &declaration[declaration.find('(')?..];
    let mut depth = 0;
    let end = parameters.char_indices().find_map(|(index, ch)| {
        depth += match ch {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        (ch == ')' && depth == 0).then_some(index + 1)
    })?;
    Some(parameters.split_at(end))
}

pub(crate) fn signature_of(name: &str) -> Option<String> {
    doc_signature(sdk_entry(&docs(), name)?)
}

pub fn sdk(name: &str) -> Option<Doc> {
    sdk_entry(&docs(), name).cloned()
}

pub(crate) fn sdk_entry<'d>(docs: &'d [Doc], name: &str) -> Option<&'d Doc> {
    if let Some(wanted) = name.strip_prefix("type:") {
        return docs.iter().find(|doc| doc.name.starts_with(char::is_uppercase) && doc.name.eq_ignore_ascii_case(wanted.trim()));
    }
    let wanted = name.strip_prefix("kelvin.").unwrap_or(name);
    docs.iter().find(|doc| doc.name == name).or_else(|| {
        docs.iter().find(|doc| doc.name.strip_prefix("kelvin.").is_some_and(|own| own.eq_ignore_ascii_case(wanted)))
    })
}

pub fn docs() -> Vec<Doc> {
    let mut docs: Vec<Doc> = Vec::new();
    let mut scopes: Vec<Scope> = Vec::new();
    let mut interfaces: Vec<Interface> = Vec::new();
    let mut comment: Vec<&str> = Vec::new();
    let mut declared: Vec<(String, &str)> = Vec::new();
    for line in TYPES.lines().map(str::trim) {
        if line.starts_with("/*") || line.starts_with('*') {
            comment.push(line.trim_start_matches("/**").trim_start_matches('*').trim_end_matches("*/").trim());
            comment.retain(|text| !text.is_empty() && *text != "/");
            continue;
        }
        if line.is_empty() {
            comment.clear();
            continue;
        }
        let mut text = std::mem::take(&mut comment);
        let declaration = line.strip_prefix("declare ").unwrap_or(line);
        let (keyword, rest) = declaration.split_once(' ').unwrap_or((declaration, ""));
        let name = identifier(if matches!(keyword, "namespace" | "function" | "const" | "interface" | "type") { rest } else { declaration });
        if line.starts_with('}') {
            if let Some(Scope::Interface) = scopes.pop() {
                interfaces.last_mut().expect("the interface was opened").body.push(line);
            }
        } else if let Some(Scope::Interface) = scopes.last() {
            let held = interfaces.last_mut().expect("the interface was opened");
            held.body.extend(text.iter().copied().chain([line]));
            text.push(line);
            declared.push((held.name.to_owned(), line));
            held.members.push((name, line, text.join(" ")));
        } else if let Some((from, to)) = line.strip_prefix("export { ").and_then(|pair| pair.strip_suffix(" };")?.split_once(" as ")) {
            let (from, to) = (path(&scopes, from), path(&scopes, to));
            declared.iter_mut().filter(|(name, _)| *name == from).for_each(|(name, _)| name.clone_from(&to));
            docs.iter_mut().filter(|doc| doc.name == from).for_each(|doc| doc.name.clone_from(&to));
        } else if keyword == "namespace" {
            scopes.push(Scope::Names(name));
        } else if keyword == "interface" && line.ends_with('{') {
            let mut body = text.clone();
            body.push(line);
            interfaces.push(Interface { name, header: text, body, members: Vec::new() });
            scopes.push(Scope::Interface);
        } else if matches!(keyword, "function" | "interface" | "type" | "const") {
            let group = path(&scopes, name);
            if line.ends_with('{') {
                add(&mut docs, group, text.join(" "));
                scopes.push(Scope::Names(name));
                continue;
            }
            let held = rest.split_once(": ").and_then(|(_, kind)| interfaces.iter().position(|held| held.name == kind.trim_end_matches(';')));
            if let Some(held) = held.filter(|_| keyword == "const" && !scopes.is_empty()) {
                let held = interfaces.remove(held);
                text.extend(held.header);
                for (member, declaration, about) in held.members {
                    if member.is_empty() {
                        declared.push((group.clone(), declaration));
                        add(&mut docs, group.clone(), format!("{} function {name}{declaration}", text.join(" ")));
                        text.clear();
                        continue;
                    }
                    declared.push((format!("{group}.{member}"), declaration));
                    add(&mut docs, format!("{group}.{member}"), about);
                }
            }
            text.push(line);
            declared.push((group.clone(), line));
            add(&mut docs, group, text.join(" "));
        } else if matches!(scopes.last(), Some(Scope::Names(_))) && keyword != "export" {
            text.push(line);
            let member = path(&scopes, name);
            declared.push((member.clone(), line));
            add(&mut docs, member, text.join(" "));
        }
    }
    for held in interfaces {
        add(&mut docs, held.name.to_owned(), held.body.join(" "));
    }
    list_members(&mut docs);
    name_returning_calls(&mut docs, &declared);
    docs
}

fn list_members(docs: &mut [Doc]) {
    let lists: Vec<(usize, String)> = docs
        .iter()
        .enumerate()
        .filter(|(_, space)| space.name.starts_with("kelvin.") && doc_signature(space).is_none())
        .filter_map(|(at, space)| {
            let prefix = format!("{}.", space.name);
            let members: Vec<String> = docs.iter().filter(|doc| doc.name.starts_with(&prefix)).map(|doc| format!("{}: {}", doc.name, first_sentence(&doc.about))).collect();
            (!members.is_empty()).then(|| (at, members.join(" ")))
        })
        .collect();
    for (at, list) in lists {
        docs[at].about.push_str(CALLS);
        docs[at].about.push_str(&list);
    }
}

fn name_returning_calls(docs: &mut [Doc], declared: &[(String, &str)]) {
    for doc in docs.iter_mut().filter(|doc| doc.name.starts_with(char::is_uppercase)) {
        let mut holders = vec![doc.name.as_str()];
        let mut next = 0;
        while let Some(&held) = holders.get(next) {
            for (owner, line) in declared {
                if owner.starts_with(char::is_uppercase) && !holders.contains(&owner.as_str()) && mentions(line, held) {
                    holders.push(owner);
                }
            }
            next += 1;
        }
        let mut calls: Vec<String> = Vec::new();
        for (owner, line) in declared {
            let call = format!("{owner}()");
            if owner.starts_with("kelvin.") && !calls.contains(&call) && return_type(line).is_some_and(|kind| holders.iter().any(|held| mentions(kind, held))) {
                calls.push(call);
            }
        }
        if !calls.is_empty() {
            doc.about = format!("Returned by {}. {}", calls.join(", "), doc.about);
        }
    }
}

fn return_type(declaration: &str) -> Option<&str> {
    split_parameters(declaration)?.1.strip_prefix(':')
}

fn mentions(text: &str, name: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(name).any(|(at, _)| {
        let after = &text[at + name.len()..];
        !text[..at].ends_with(word) && !after.starts_with(word) && !after.starts_with("[\"")
    })
}

fn first_sentence(text: &str) -> &str {
    text.split_inclusive(". ").next().unwrap_or(text).trim()
}

struct Interface<'a> {
    name: &'a str,
    header: Vec<&'a str>,
    body: Vec<&'a str>,
    members: Vec<(&'a str, &'a str, String)>,
}

enum Scope<'a> {
    Names(&'a str),
    Interface,
}

fn identifier(text: &str) -> &str {
    &text[..text.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(text.len())]
}

fn path(scopes: &[Scope], name: &str) -> String {
    let names = scopes.iter().filter_map(|scope| match scope {
        Scope::Names(name) => Some(*name),
        Scope::Interface => None,
    });
    let parts: Vec<&str> = names.chain([name]).map(|part| part.trim_start_matches('_')).filter(|part| !part.is_empty()).collect();
    parts.join(".")
}

fn add(docs: &mut Vec<Doc>, name: String, about: String) {
    match docs.iter_mut().find(|doc| doc.name == name) {
        Some(doc) => {
            doc.about.push(' ');
            doc.about.push_str(&about);
        }
        None => docs.push(Doc { name, via: "execute", about, args: Vec::new() }),
    }
}

fn short(text: &str) -> String {
    match text.char_indices().nth(TITLE_SHOWN) {
        Some((cut, _)) => format!("{}…", text[..cut].rsplit_once(' ').map_or(&text[..cut], |(head, _)| head)),
        None => text.to_owned(),
    }
}

pub fn operations(filter: &str, api: bool) -> Vec<Named> {
    static DOCS: LazyLock<Vec<Doc>> = LazyLock::new(|| {
        let engine = kelvin_engine::ax::engine_docs().into_iter().filter(|doc| policy::operation(&doc.name).is_some_and(|op| op.refusal().is_none()));
        engine.chain(docs().into_iter().filter(|doc| doc.name.starts_with("kelvin."))).collect()
    });
    let (_, found) = kelvin_engine::ax::search(&DOCS, filter, DOCS.len(), 0);
    let found = found.into_iter().filter_map(|doc| match policy::operation(&doc.name) {
        Some(op) => Some(Named { name: op.name.to_owned(), kind: kind(&op), title: op.title.to_owned(), usage: None }),
        None => api.then(|| Named { name: doc.name.clone(), kind: "api", title: short(first_sentence(&doc.about)), usage: None }),
    });
    let mut found: Vec<Named> = found.take(COMMANDS_FOUND).collect();
    for row in found.iter_mut().take(COMMANDS_USAGE) {
        row.usage = if row.kind == "api" { sdk(&row.name).and_then(|doc| doc.about.split_once("Example: ").map(|(_, example)| example.split(" function ").next().unwrap_or_default().to_owned())) } else { Some(usage_hint(&row.name)) };
    }
    found
}

fn type_name(def: &ArgDef) -> String {
    if !def.values.is_empty() && def.values.len() <= 8 {
        return def.values.iter().map(|value| format!("{value:?}")).collect::<Vec<_>>().join("|");
    }
    match def.kind {
        ArgKind::Id => "id",
        ArgKind::Ids => "id[]",
        ArgKind::Text => "string",
        ArgKind::Texts => "string[]",
        ArgKind::Integer | ArgKind::Length => "int",
        ArgKind::Number => "number",
        ArgKind::Box => "[x1,y1,x2,y2]",
        ArgKind::Json => "json",
        ArgKind::Bool => "bool",
        ArgKind::Point => "[x,y]",
        ArgKind::Points => "[x,y][]",
        ArgKind::Anchor => "[x,y]|\"REF:PIN\"",
        ArgKind::Anchors => "([x,y]|\"REF:PIN\")[]",
        ArgKind::Angle => "0|90|180|270",
        ArgKind::FieldEdits => "{reference,field,value}[]",
    }.to_owned()
}

pub fn signature(name: &str, args: &[ArgDef]) -> String {
    let args: Vec<String> = args.iter().map(|def| format!("{}{}: {}", def.name, if def.required { "" } else { "?" }, type_name(def))).collect();
    format!("{name}({{{}}})", args.join(", "))
}

fn api_blocks() -> impl Iterator<Item = (&'static str, &'static str)> {
    TYPES.split("\n\n").filter_map(|block| {
        let declaration = block.lines().map(str::trim_start).find(|line| !line.starts_with("/*") && !line.starts_with('*') && !line.is_empty())?;
        let declaration = declaration.strip_prefix("declare ").unwrap_or(declaration);
        let mut parts = declaration.splitn(2, ' ');
        let (keyword, rest) = (parts.next()?, parts.next()?);
        if !matches!(keyword, "function" | "interface" | "type" | "const") {
            return None;
        }
        let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len());
        Some((&rest[..end], block.trim_matches('\n')))
    })
}

pub fn search(query: &str, limit: usize) -> Vec<Hit> {
    let wanted = words(query);
    let mut api: Vec<(u32, Hit)> = api_blocks()
        .filter_map(|(name, block)| score(&wanted, name, "", block).map(|score| (score, Hit { kind: "api", name: name.to_owned(), text: block.to_owned() })))
        .collect();
    api.sort_by(|a, b| b.0.cmp(&a.0));
    let operations = ranked(query).into_iter().map(|(score, op)| {
        (score, Hit { kind: kind(&op), name: op.name.to_owned(), text: format!("{} — {}", signature(op.name, op.args), first_sentence(op.description)) })
    });
    api.truncate(limit.div_ceil(2));
    let mut hits: Vec<Hit> = api.into_iter().map(|(_, hit)| hit).collect();
    hits.extend(operations.take(limit.saturating_sub(hits.len())).map(|(_, hit)| hit));
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_docs_name_every_member_of_the_prelude_and_no_other() {
        let prelude = include_str!("prelude.js");
        let object = &prelude[prelude.find("const kelvin = Object.freeze({").unwrap()..prelude.find("Object.defineProperties").unwrap()];
        let mut wanted = vec!["kelvin.drc.local".to_string(), "kelvin.measure.coverage".to_string(), "kelvin.measure.neck".to_string()];
        let mut group = None;
        for line in object.lines().skip(1) {
            let indent = line.len() - line.trim_start().len();
            let (name, rest) = line.trim().split_once([':', ',']).unwrap_or((line.trim(), ""));
            if name == "...units" {
                let units = prelude.split_once("const units = {").unwrap().1.split_once("};").unwrap().0;
                for key in units.lines().filter_map(|line| line.trim().split_once(':').map(|(key, _)| key)) {
                    wanted.push(format!("kelvin.{key}"));
                }
                group = None;
            } else if name.starts_with('}') {
                if indent <= 4 {
                    group = None;
                }
            } else if let (6, Some(group)) = (indent, group) {
                wanted.push(format!("kelvin.{group}.{name}"));
            } else if indent == 4 {
                wanted.push(format!("kelvin.{name}"));
                group = ["({", ", {"].iter().any(|open| rest.trim_end().ends_with(open)).then_some(name);
                if name == "blender" {
                    wanted.push("kelvin.blender.open".to_string());
                }
            }
        }
        wanted.retain(|name| name != "kelvin.board" && name != "kelvin.shape" && name != "kelvin.lib");
        wanted.sort();
        let docs = docs();
        let mut named: Vec<String> = docs.iter().map(|doc| doc.name.clone()).filter(|name| name.starts_with("kelvin.")).collect();
        named.sort();
        assert_eq!(named, wanted);
        let about = |name: &str| docs.iter().find(|doc| doc.name == name).unwrap_or_else(|| panic!("no doc {name}")).about.clone();
        assert!(about("kelvin.export.fab").contains("fab(options: { house: string"), "{}", about("kelvin.export.fab"));
        assert!(about("kelvin.export").starts_with("File outputs") && about("kelvin.export").contains("a link must not lead out of it"));
        assert!(about("kelvin.export.fab").starts_with("Gerbers"));
        assert!(about("kelvin.parts").contains("undo does not remove them"));
        assert!(signature_of("kelvin.parts").unwrap().starts_with("kelvin.parts(filter?: string"));
        assert!(docs.iter().filter(|doc| doc.name.starts_with("kelvin.")).all(|doc| !doc.about.starts_with("kelvin.")), "a text that starts with its own name is cut to that name in a list");
        assert!(about("kelvin.panel.write").contains("write(options: KelvinPanelOptions)"));
        assert!(about("kelvin.drc").contains("Runs the whole DRC") && about("kelvin.drc").contains("(options?: { parity?: boolean; all_track_errors?: boolean;"));
        assert!(about("kelvin.commands").contains("Without words") && about("kelvin.commands").contains("best first"));
        assert!(about("Footprint").contains("reference: string;"));
        assert!(about("KelvinPanelOptions").contains("rows?: number"));
        assert!(!docs.iter().any(|doc| doc.name == "KelvinExport" || doc.name == "KelvinParts" || doc.name.contains("._")));
        for global in ["params", "mm", "mil", "toMm", "toMil", "Place", "Row", "Net"] {
            about(global);
        }
    }

    #[test]
    fn every_call_a_recipe_names_exists() {
        let recipes = include_str!("../../engine/src/ax/recipes.tsv");
        let docs = docs();
        let engine = kelvin_engine::ax::engine_docs();
        let script: Vec<&str> = docs.iter().map(|doc| doc.name.as_str()).collect();
        let runs = |name: &str, via: &[&str]| engine.iter().any(|doc| doc.name == name && via.contains(&doc.via));
        let name_at = |text: &str| text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_')).next().unwrap_or_default().trim_end_matches('.').to_owned();
        for line in recipes.lines() {
            let calls = line.split('\t').nth(2).unwrap_or_default();
            assert!(["do {", "render {", "kelvin sch sim "].iter().any(|start| calls.contains(start)), "no runnable call in {line:?}");
            for (at, _) in calls.match_indices(" {") {
                let word = calls[..at].rsplit([' ', '.']).next().unwrap_or_default();
                let tool = calls[..at].rsplit(' ').next().unwrap_or_default();
                if word.chars().next().is_some_and(|c| c.is_ascii_lowercase()) && (runs(tool, &["query"]) || ["check", "summary", "setup", "find", "save", "undo"].contains(&tool)) {
                    panic!("{tool:?} is not a tool to call in {line:?}");
                }
            }
            for (at, _) in calls.match_indices("kelvin.") {
                let name = name_at(&calls[at..]);
                assert!(script.contains(&name.as_str()), "recipe names {name:?} in {line:?}");
            }
            for (mark, via) in [("kelvin.apply('", &["edit"][..]), ("kelvin.query('", &["query"][..]), ("command:\"", &["edit", "plan"][..])] {
                for (at, _) in calls.match_indices(mark) {
                    let name = name_at(&calls[at + mark.len()..]);
                    assert!(runs(&name, via), "{mark}{name} does not run in {line:?}");
                }
            }
            for (facade, op) in [("kelvin.sim.run", "sim.run"), ("kelvin.parts.search", "part.search"), ("kelvin.parts.import", "part.import")] {
                let needs_all = crate::policy::level_for(&crate::policy::operation(op).expect(op), &serde_json::Value::Null) == crate::policy::Level::All;
                assert!(!(needs_all && calls.contains(facade) && !line.contains("level all")), "{facade} needs level all: {line:?}");
            }
        }
        assert!(docs.iter().any(|doc| doc.name == "kelvin.lib.find" && doc.about.contains("function find(")), "the lib.find typed block");
        assert!(docs.iter().any(|doc| doc.name == "kelvin.rules" && doc.about.contains("function rules()")), "the rules typed block");
    }
}
