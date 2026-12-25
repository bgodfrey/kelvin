use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::font::strings::{EscapeContext, escape_string};
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::common::unescape_string;
use crate::sch::connectivity::connection::is_bus_label;
use crate::sch::connectivity::design::Design as Resolver;
use crate::sch::connectivity::graph::{ConnectionGraph, SgId};
use crate::sch::connectivity::items::ItemType;
use crate::sch::field::FieldId;
use crate::sch::label::LabelKind;
use crate::sch::lib_symbol::PowerKind;
use crate::sch::screen::SchItem;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::sch_connection::recalculate;
use super::CommandError;

pub(super) const NET_RENAME: CommandDef = CommandDef {
    name: "net.rename",
    effects: &[],
    title: "Rename a net everywhere",
    description: "Renames the net named by `from` (as find prints it, without escapes) to `to` on every sheet in one undo \
                  step: every label, power symbol and sheet pin that carries the name is set. A sheet pin and its \
                  hierarchical label are renamed together, on every instance of a reused sheet. A carrier with another \
                  name on the same net is left and listed in `warnings`; what cannot be renamed (a power flag, a \
                  hidden power pin) is listed in `left`. The board is not touched; when the design has a board the \
                  reply's `next` is board.update_from_schematic. Refuses when `to` already names another net, unless \
                  `merge` is true, which joins the nets.",
    args: &[
        ArgDef::new("from", ArgKind::Text, "The net name, as find prints it.").required(),
        ArgDef::new("to", ArgKind::Text, "The new net name.").required(),
        ArgDef::new("merge", ArgKind::Bool, "Join the renamed net with the net that already has the new name.").default("false"),
    ],
    kicad_actions: &[],
    run: net_rename,
};

enum Edit {
    Label { holder: Kiid, stored: String },
    SheetPin { holder: Kiid, pin: Kiid, stored: String },
    PowerSymbol { holder: Kiid, stored: String },
}

struct Carrier {
    doc: DocId,
    edit: Edit,
    sheet: String,
    kind: &'static str,
    at: V2,
    id: Kiid,
    old: String,
    local: String,
    screen: usize,
    child_screen: Option<usize>,
}

fn sheet_prefix(resolver: &Resolver, sheet: usize) -> String {
    resolver.path_human_readable(sheet, false, false)
}

fn sheet_text(resolver: &Resolver, sheet: usize) -> String {
    let prefix = sheet_prefix(resolver, sheet);
    let trimmed = prefix.trim_end_matches('/');
    if trimmed.is_empty() { "/".to_string() } else { trimmed.to_string() }
}

fn local_part(to: &str, prefix: &str) -> String {
    if let Some(rest) = to.strip_prefix(prefix) {
        return rest.to_string();
    }
    if to.starts_with('/') {
        return to.rsplit('/').next().unwrap_or(to).to_string();
    }
    to.to_string()
}

fn global_part(to: &str) -> String {
    if to.starts_with('/') { to.rsplit('/').next().unwrap_or(to).to_string() } else { to.to_string() }
}

fn pads(graph: &ConnectionGraph, resolver: &Resolver, sgs: &[SgId]) -> usize {
    let mut seen = std::collections::BTreeSet::new();
    let mut count = 0;
    for &sg in sgs {
        let sheet = graph.subgraphs[sg].sheet;
        for &item in &graph.subgraphs[sg].items {
            let pin = graph.item(item);
            if pin.ty != ItemType::Pin || !seen.insert(item) {
                continue;
            }
            let symbol = resolver.symbol(pin.screen, pin.index);
            if !resolver.symbol_ref(pin.screen, symbol, sheet, false).starts_with('#') {
                count += 1;
            }
        }
    }
    count
}

fn sg_is_global(graph: &ConnectionGraph, sg: SgId) -> bool {
    let Some(driver) = graph.subgraphs[sg].driver else { return false };
    match graph.item(driver).ty {
        ItemType::Label(LabelKind::Global) => true,
        ItemType::Pin => graph.item(driver).pin.as_ref().is_some_and(|pin| pin.is_global_power()),
        _ => false,
    }
}

fn in_mm(at: V2) -> [f64; 2] {
    [f64::from(at.x) / 10_000.0, f64::from(at.y) / 10_000.0]
}

fn row(carrier: &Carrier) -> Value {
    json!({
        "sheet": carrier.sheet,
        "kind": carrier.kind,
        "at": in_mm(carrier.at),
        "id": carrier.id.to_string(),
    })
}

fn other_name(sheet: &str, kind: &str, at: [f64; 2], id: Kiid, text: &str, reason: &str) -> Value {
    json!({ "sheet": sheet, "kind": kind, "at": at, "id": id.to_string(), "text": text, "reason": reason })
}

fn net_rename(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let from = args.text("from").to_string();
    let to = args.text("to").to_string();
    let merge = args.bool("merge");
    if from.is_empty() {
        return Err(CommandError::argument("from", "the name is empty".to_string()));
    }
    if to.is_empty() {
        return Err(CommandError::argument("to", "the name is empty".to_string()));
    }
    if from == to {
        return Err(CommandError::argument("to", format!("the net is already named {from:?}")));
    }
    if commit.design().schematic.is_none() {
        return Err(CommandError::Refused("the project has no schematic".to_string()));
    }
    let design = commit.design();
    let resolver = Resolver::new(design.schematic(), Vec::new(), design.text_vars.clone());
    let graph = recalculate(design, &resolver);

    let mut names: BTreeMap<String, Vec<SgId>> = BTreeMap::new();
    for (key, sgs) in &graph.net_name_to_subgraphs {
        names.entry(unescape_string(key)).or_default().extend(sgs.iter().copied());
    }
    let Some(matched_names) = names.get(&from).cloned() else {
        return Err(CommandError::argument("from", format!("no net named {from:?}")));
    };
    let matched: BTreeSet<SgId> = matched_names.iter().copied().collect();

    let mut candidates: BTreeSet<String> = BTreeSet::new();
    candidates.insert(to.clone());
    for &sg in &matched {
        let prefix = sheet_prefix(&resolver, graph.subgraphs[sg].sheet);
        if sg_is_global(&graph, sg) {
            candidates.insert(global_part(&to));
        } else {
            candidates.insert(format!("{}{}", prefix, local_part(&to, &prefix)));
        }
    }
    let mut hit: Option<(String, usize)> = None;
    for (name, sgs) in &names {
        if candidates.contains(name) && !sgs.iter().all(|sg| matched.contains(sg)) {
            hit = Some((name.clone(), pads(&graph, &resolver, sgs)));
            break;
        }
    }
    let near: Vec<String> = names
        .keys()
        .filter(|name| name.as_str() != to.as_str() && !candidates.contains(*name) && name.to_lowercase() == to.to_lowercase())
        .cloned()
        .collect();
    let mut joined: Option<Value> = None;
    if let Some((hit_name, hit_pads)) = &hit {
        if merge {
            joined = Some(json!({ "with": hit_name, "pads": hit_pads }));
        } else {
            let mut message = format!("net {hit_name} exists with {hit_pads} pads; rename would join it with {from} ({} pads)", pads(&graph, &resolver, &matched_names));
            if let Some(other) = near.first() {
                message.push_str(&format!("; {other} differs only by case and is a different net"));
            }
            message.push_str("; pass merge: true to join them, or pick another name");
            return Err(CommandError::Refused(message));
        }
    }

    let mut carriers: BTreeMap<String, Carrier> = BTreeMap::new();
    let mut warnings: Vec<Value> = Vec::new();
    let mut left: Vec<Value> = Vec::new();
    let mut seen_power: BTreeSet<Kiid> = BTreeSet::new();
    let mut seen_hidden: BTreeSet<(Kiid, usize)> = BTreeSet::new();
    let mut seen_warning: BTreeSet<Kiid> = BTreeSet::new();

    for &sg in &matched {
        let subgraph = &graph.subgraphs[sg];
        let sheet = subgraph.sheet;
        let sheet_name = sheet_text(&resolver, sheet);
        let prefix = sheet_prefix(&resolver, sheet);
        let Some(conn) = subgraph.driver_connection else { continue };
        let match_name = unescape_string(graph.conns.name(conn, true));
        if subgraph.is_bus_member {
            warnings.push(json!({ "sheet": sheet_name, "kind": "bus_member", "at": [0.0, 0.0], "id": serde_json::Value::Null, "text": from, "reason": "bus names are not renamed" }));
            continue;
        }
        for &item_id in &subgraph.items {
            let item = graph.item(item_id);
            let doc = DocId::Screen(item.screen);
            match item.ty {
                ItemType::Label(kind) if kind != LabelKind::Directive => {
                    let SchItem::Label(label) = &resolver.screen(item.screen).items[item.index] else { continue };
                    let shown = unescape_string(&label.text.text);
                    let at = in_mm(label.text.pos);
                    let kind_name = match kind {
                        LabelKind::Local => "label",
                        LabelKind::Global => "global_label",
                        LabelKind::Hierarchical => "hierarchical_label",
                        _ => "label",
                    };
                    if is_bus_label(&label.text.text) {
                        if seen_warning.insert(label.uuid) {
                            warnings.push(other_name(&sheet_name, kind_name, at, label.uuid, &shown, "bus label; bus names are not renamed"));
                        }
                    } else if shown == match_name {
                        let local = if kind == LabelKind::Global { global_part(&to) } else { local_part(&to, &prefix) };
                        let stored = escape_string(&local, EscapeContext::NetName);
                        carriers.insert(
                            label.uuid.to_string(),
                            Carrier {
                                doc,
                                edit: Edit::Label { holder: label.uuid, stored },
                                sheet: sheet_name.clone(),
                                kind: kind_name,
                                at: label.text.pos,
                                id: label.uuid,
                                old: shown.clone(),
                                local,
                                screen: item.screen,
                                child_screen: None,
                            },
                        );
                    } else if seen_warning.insert(label.uuid) {
                        warnings.push(other_name(&sheet_name, kind_name, at, label.uuid, &shown, "another name on the same net"));
                    }
                }
                ItemType::SheetPin => {
                    let SchItem::Sheet(sheet_item) = &resolver.screen(item.screen).items[item.index] else { continue };
                    let pin = &sheet_item.pins[item.sub];
                    let shown = unescape_string(&pin.text.text);
                    let at = in_mm(pin.text.pos);
                    if shown == match_name {
                        let child = resolver.child_sheet(sheet, (item.screen, item.index));
                        let child_prefix = child.map_or_else(|| "/".to_string(), |child| sheet_prefix(&resolver, child));
                        let local = local_part(&to, &child_prefix);
                        let stored = escape_string(&local, EscapeContext::NetName);
                        carriers.insert(
                            pin.uuid.to_string(),
                            Carrier {
                                doc,
                                edit: Edit::SheetPin { holder: sheet_item.uuid, pin: pin.uuid, stored },
                                sheet: sheet_name.clone(),
                                kind: "sheet_pin",
                                at: pin.text.pos,
                                id: pin.uuid,
                                old: shown.clone(),
                                local,
                                screen: item.screen,
                                child_screen: child.map(|child| resolver.sheets[child].screen),
                            },
                        );
                    } else if seen_warning.insert(pin.uuid) {
                        warnings.push(other_name(&sheet_name, "sheet_pin", at, pin.uuid, &shown, "another name on the same net"));
                    }
                }
                ItemType::Pin => {
                    let Some(pin_data) = item.pin.as_ref() else { continue };
                    if !pin_data.is_power() {
                        continue;
                    }
                    let symbol = resolver.symbol(item.screen, item.index);
                    let at = in_mm(item.start);
                    let lib = resolver.lib_symbol(item.screen, symbol).filter(|lib| lib.power != PowerKind::Normal);
                    let Some(lib) = lib else {
                        if pin_data.is_global_power() && seen_hidden.insert((symbol.uuid, item.sub)) {
                            let reference = resolver.symbol_ref(item.screen, symbol, sheet, false);
                            let pin_uuid = match &resolver.screen(item.screen).items[item.index] {
                                SchItem::Symbol(placed) => placed.pins[item.sub].uuid,
                                _ => symbol.uuid,
                            };
                            left.push(json!({
                                "sheet": sheet_name,
                                "kind": "pin",
                                "at": at,
                                "id": pin_uuid.to_string(),
                                "what": format!("hidden power pin {reference}:{}", pin_data.number),
                                "why": "its name is the library pin's",
                                "fix": "rename the pin in the library symbol",
                            }));
                        }
                        continue;
                    };
                    if !seen_power.insert(symbol.uuid) {
                        continue;
                    }
                    let value = symbol
                        .fields
                        .iter()
                        .find(|field| field.id == FieldId::Value)
                        .map_or_else(String::new, |field| unescape_string(&field.text.text));
                    if symbol.lib_id.item_name.eq_ignore_ascii_case("PWR_FLAG") {
                        left.push(json!({
                            "sheet": sheet_name,
                            "kind": "power_symbol",
                            "at": at,
                            "id": symbol.uuid.to_string(),
                            "what": format!("power flag {value}"),
                            "why": "its name is the library's",
                            "fix": "rename the flag in its library symbol",
                        }));
                        continue;
                    }
                    if value == match_name {
                        let local = if lib.power == PowerKind::Global { global_part(&to) } else { local_part(&to, &prefix) };
                        carriers.insert(
                            symbol.uuid.to_string(),
                            Carrier {
                                doc,
                                edit: Edit::PowerSymbol { holder: symbol.uuid, stored: local.clone() },
                                sheet: sheet_name.clone(),
                                kind: "power_symbol",
                                at: item.start,
                                id: symbol.uuid,
                                old: value,
                                local,
                                screen: item.screen,
                                child_screen: None,
                            },
                        );
                    } else if seen_warning.insert(symbol.uuid) {
                        warnings.push(other_name(&sheet_name, "power_symbol", at, symbol.uuid, &value, "another name on the same net"));
                    }
                }
                _ => {}
            }
        }
    }

    let mut hier_by_screen_text: BTreeMap<(usize, String), Vec<(Kiid, V2)>> = BTreeMap::new();
    let mut pins_by_child_text: BTreeMap<(usize, String), Vec<(usize, Kiid, Kiid, V2, usize)>> = BTreeMap::new();
    for (screen_idx, loaded) in resolver.schematic.screens.iter().enumerate() {
        for (index, item) in loaded.screen.items.iter().enumerate() {
            match item {
                SchItem::Label(label) if label.kind == LabelKind::Hierarchical => {
                    hier_by_screen_text.entry((screen_idx, unescape_string(&label.text.text))).or_default().push((label.uuid, label.text.pos));
                }
                SchItem::Sheet(sheet_item) => {
                    let Some(parent) = resolver.sheets.iter().position(|sheet| sheet.screen == screen_idx) else { continue };
                    let Some(child) = resolver.child_sheet(parent, (screen_idx, index)) else { continue };
                    let child_screen = resolver.sheets[child].screen;
                    for pin in &sheet_item.pins {
                        pins_by_child_text
                            .entry((child_screen, unescape_string(&pin.text.text)))
                            .or_default()
                            .push((screen_idx, sheet_item.uuid, pin.uuid, pin.text.pos, parent));
                    }
                }
                _ => {}
            }
        }
    }
    loop {
        let mut found: Vec<Carrier> = Vec::new();
        for carrier in carriers.values() {
            let (old, local) = (&carrier.old, &carrier.local);
            let stored = || escape_string(local, EscapeContext::NetName);
            if carrier.kind == "hierarchical_label" {
                for &(parent_screen, holder, pin, at, parent_sheet) in pins_by_child_text.get(&(carrier.screen, old.clone())).into_iter().flatten() {
                    found.push(Carrier {
                        doc: DocId::Screen(parent_screen),
                        edit: Edit::SheetPin { holder, pin, stored: stored() },
                        sheet: sheet_text(&resolver, parent_sheet),
                        kind: "sheet_pin",
                        at,
                        id: pin,
                        old: old.clone(),
                        local: local.clone(),
                        screen: parent_screen,
                        child_screen: Some(carrier.screen),
                    });
                }
            }
            if carrier.kind == "sheet_pin"
                && let Some(child_screen) = carrier.child_screen
            {
                let sheet_idx = resolver.sheets.iter().position(|sheet| sheet.screen == child_screen).unwrap_or(0);
                for &(holder, at) in hier_by_screen_text.get(&(child_screen, old.clone())).into_iter().flatten() {
                    found.push(Carrier {
                        doc: DocId::Screen(child_screen),
                        edit: Edit::Label { holder, stored: stored() },
                        sheet: sheet_text(&resolver, sheet_idx),
                        kind: "hierarchical_label",
                        at,
                        id: holder,
                        old: old.clone(),
                        local: local.clone(),
                        screen: child_screen,
                        child_screen: None,
                    });
                }
            }
        }
        let known = carriers.len();
        for carrier in found {
            carriers.entry(carrier.id.to_string()).or_insert(carrier);
        }
        if carriers.len() == known {
            break;
        }
    }
    let mut warned_screens: BTreeSet<usize> = BTreeSet::new();
    for carrier in carriers.values() {
        if carrier.kind != "hierarchical_label" || !warned_screens.insert(carrier.screen) {
            continue;
        }
        let instances = resolver.sheets.iter().filter(|sheet| sheet.screen == carrier.screen).count();
        if instances > 1 {
            warnings.push(json!({
                "sheet": carrier.sheet,
                "kind": "hierarchical_label",
                "at": in_mm(carrier.at),
                "id": carrier.id.to_string(),
                "text": carrier.old,
                "reason": format!("the sheet is used by {instances} sheet instances; the pair was renamed on every instance"),
            }));
        }
    }

    if hit.is_none() {
        for other in &near {
            warnings.push(json!({ "text": other, "reason": "differs only by case; the names are different nets" }));
        }
    }

    for carrier in carriers.values() {
        match &carrier.edit {
            Edit::Label { holder, stored } => {
                let stored = stored.clone();
                commit.modify(carrier.doc, *holder, |item| {
                    if let Item::Sch(SchItem::Label(label)) = item {
                        label.text.text = stored;
                    }
                })?;
            }
            Edit::SheetPin { holder, pin, stored } => {
                let (pin, stored) = (*pin, stored.clone());
                commit.modify(carrier.doc, *holder, |item| {
                    if let Item::Sch(SchItem::Sheet(sheet)) = item
                        && let Some(found) = sheet.pins.iter_mut().find(|candidate| candidate.uuid == pin)
                    {
                        found.text.text = stored;
                    }
                })?;
            }
            Edit::PowerSymbol { holder, stored } => {
                let stored = stored.clone();
                commit.modify(carrier.doc, *holder, |item| {
                    if let Item::Sch(SchItem::Symbol(symbol)) = item
                        && let Some(field) = symbol.fields.iter_mut().find(|field| field.id == FieldId::Value)
                    {
                        field.set_text(&stored);
                    }
                })?;
            }
        }
    }

    let mut ordered: Vec<&Carrier> = carriers.values().collect();
    ordered.sort_by(|a, b| (a.sheet.as_str(), a.kind, a.at.x, a.at.y, a.id).cmp(&(b.sheet.as_str(), b.kind, b.at.x, b.at.y, b.id)));
    let mut rows: Vec<Value> = ordered.into_iter().map(row).collect();
    let total = rows.len();
    rows.truncate(40);
    let mut reply = json!({
        "from": from,
        "to": to,
        "changed": rows,
        "warnings": warnings,
        "left": left,
    });
    if total > 40 {
        reply["more"] = json!(total - 40);
    }
    if let Some(joined) = joined {
        reply["joined"] = joined;
    }
    if commit.design().board.is_some() {
        reply["next"] = json!("board.update_from_schematic");
    }
    commit.output(reply);
    Ok(())
}
