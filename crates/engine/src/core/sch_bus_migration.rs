// Port of KiCad 10.0.8 eeschema/dialogs/dialog_migrate_buses.cpp (loadGraphData, getProposedLabels with the range of the real vectors, onAcceptClicked), CONNECTION_GRAPH::GetBusesNeedingMigration and CONNECTION_SUBGRAPH::GetVectorBusLabels (eeschema/connection_graph.cpp).

use crate::core::ReadScope;
use serde_json::{Value, json};

use crate::kiid::Kiid;
use crate::sch::common::unescape_string;
use crate::sch::connectivity::connection::{ConnectionType, parse_bus_vector};
use crate::sch::connectivity::design::Design as Resolver;
use crate::sch::connectivity::graph::{ConnectionGraph, Subgraph};
use crate::sch::connectivity::items::ItemType;
use crate::sch::screen::SchItem;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::queries::QueryDef;
use super::sch_connection::recalculate;
use super::{CommandError, Engine};

pub(super) const BUS_MIGRATIONS: QueryDef = QueryDef {
    name: "schematic.bus_migrations",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Buses that need migration",
    description: "Returns the buses of the schematic that KiCad's Migrate Buses dialog lists: each bus whose driver is a \
                  bus and that carries more than one vector bus label with different shown texts, as the schematics \
                  of KiCad before version 6 allowed. Each entry has the sheet, its human readable path, the labels \
                  (id and text), the proposed new labels, one for each label, and the position of the driver. A \
                  proposal is the vector prefix of its label with the highest end and the lowest start of the \
                  vectors of all the labels, as [end..start]. KiCad 10.0.8 meant this and proposes [0..0] for every \
                  bus, because it reads the range from fields that stay 0; Kelvin computes the real range.",
    args: &[],
    run: bus_migrations,
};

pub(super) const BUS_MIGRATION_APPLY: CommandDef = CommandDef {
    name: "bus_migration.apply",
    effects: &[],
    title: "Accept a bus migration",
    description: "Sets the text of every given label of one migrated bus to the accepted name, as the Accept Name \
                  button of KiCad's Migrate Buses dialog does.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The vector bus labels of the entry.").required(),
        ArgDef::new("text", ArgKind::Text, "The accepted label.").required(),
    ],
    kicad_actions: &[],
    run: bus_migration_apply,
};

struct Entry {
    sheet: usize,
    labels: Vec<(Kiid, String)>,
    at: [i32; 2],
}

fn vector_bus_labels(graph: &ConnectionGraph, resolver: &Resolver, subgraph: &Subgraph) -> Vec<(Kiid, String, String)> {
    let mut labels = Vec::new();
    for &id in &subgraph.drivers {
        let item = graph.item(id);
        if !matches!(item.ty, ItemType::Label(_)) {
            continue;
        }
        let is_bus = graph.connection(id, subgraph.sheet).is_some_and(|conn| graph.conns.kind(conn) == ConnectionType::Bus);
        if !is_bus {
            continue;
        }
        if let SchItem::Label(label) = &resolver.screen(item.screen).items[item.index] {
            labels.push((label.uuid, label.text.text.clone(), resolver.field_shown_text(&label.text.text, subgraph.sheet)));
        }
    }
    labels
}

fn entries(graph: &ConnectionGraph, resolver: &Resolver) -> Vec<Entry> {
    let mut found = Vec::new();
    for subgraph in &graph.subgraphs {
        let Some(driver) = subgraph.driver.filter(|_| !subgraph.absorbed) else { continue };
        if !graph.connection(driver, subgraph.sheet).is_some_and(|conn| graph.conns.is_bus(conn)) {
            continue;
        }
        let labels = vector_bus_labels(graph, resolver, subgraph);
        if labels.len() < 2 || labels.iter().all(|(_, _, shown)| *shown == labels[0].2) {
            continue;
        }
        let at = graph.item(driver).start;
        found.push(Entry { sheet: subgraph.sheet, labels: labels.into_iter().map(|(id, text, _)| (id, text)).collect(), at: [at.x, at.y] });
    }
    found
}

fn vector_range(text: &str) -> Option<(String, i64, i64)> {
    let (prefix, members) = parse_bus_vector(&unescape_string(text))?;
    let number = |member: &String| member[prefix.len()..].chars().take_while(char::is_ascii_digit).collect::<String>().parse::<i64>().ok();
    Some((prefix.clone(), number(members.first()?)?, number(members.last()?)?))
}

fn proposals(labels: &[(Kiid, String)]) -> Vec<String> {
    let ranges: Vec<(String, i64, i64)> = labels.iter().filter_map(|(_, text)| vector_range(text)).collect();
    let lowest_start = ranges.iter().map(|(_, start, _)| *start).min().unwrap_or(0);
    let highest_end = ranges.iter().map(|(_, _, end)| *end).max().unwrap_or(0);
    ranges.into_iter().map(|(prefix, _, _)| format!("{prefix}[{highest_end}..{lowest_start}]")).collect()
}

fn listing(design: &super::design::Design) -> Result<Vec<Value>, CommandError> {
    let schematic = design.loaded_schematic()?;
    let resolver = Resolver::new(schematic, Vec::new(), design.text_vars.clone());
    let graph = recalculate(design, &resolver);
    Ok(entries(&graph, &resolver)
        .into_iter()
        .map(|entry| {
            json!({
                "sheet": entry.sheet,
                "path": resolver.path_human_readable(entry.sheet, false, false),
                "labels": entry.labels.iter().map(|(id, text)| json!({ "id": id, "text": text })).collect::<Vec<_>>(),
                "proposals": proposals(&entry.labels),
                "driver_at": entry.at,
            })
        })
        .collect())
}

fn bus_migrations(engine: &Engine, _args: &Args) -> Result<Value, CommandError> {
    Ok(json!({ "migrations": listing(engine.design())? }))
}

fn details(remaining: &[Value], updated: &str) -> Value {
    let rows: Vec<Value> = remaining
        .iter()
        .map(|entry| {
            let labels: Vec<&str> = entry["labels"].as_array().into_iter().flatten().filter_map(|label| label["text"].as_str()).collect();
            json!({ "value": format!("{}: {}  \u{2192}  {}", entry["path"].as_str().unwrap_or_default(), labels.join(", "), entry["proposals"][0].as_str().unwrap_or_default()) })
        })
        .collect();
    json!({ "title": "Buses that need migration", "groups": [{ "name": "Updated", "rows": [{ "value": updated }] }, { "name": format!("{} to go", remaining.len()), "rows": rows }] })
}

fn bus_migration_apply(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let text = args.text("text").to_string();
    for &id in args.ids("ids") {
        let doc = commit.find(id)?;
        let is_label = match doc {
            DocId::Screen(_) => commit.design().screen(doc).items.iter().any(|item| item.uuid() == id && matches!(item, SchItem::Label(_))),
            DocId::Board | DocId::DrawingSheet | DocId::Footprint(_) | DocId::SymbolLib(_) => false,
        };
        if !is_label {
            return Err(CommandError::argument("ids", format!("{id} is not a label")));
        }
        let text = text.clone();
        commit.modify(doc, id, |item| {
            if let Item::Sch(SchItem::Label(label)) = item {
                label.text.text = text;
            }
        })?;
    }
    let remaining = listing(commit.design())?;
    commit.output(json!({ "messages": [{ "severity": "info", "message": format!("{text}: Updated") }], "details": details(&remaining, &text) }));
    Ok(())
}
