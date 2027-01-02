use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde_json::{Value, json};

use crate::font::strings::{EscapeContext, escape_string, unescape_string};
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::connectivity::design::Design as Resolver;
use crate::sch::connectivity::items::{ItemType, test_segment_hit};
use crate::sch::field::FieldId;
use crate::sch::items::{LineLayer, NoConnect};
use crate::sch::label::{Label, LabelKind, SpinStyle, set_spin_style};
use crate::sch::lib_symbol::{LibSymbol, PowerKind};
use crate::sch::screen::SchItem;
use crate::sch::symbol::{Symbol, Transform};
use crate::sch::wires;

use super::CommandError;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::sch_connection::recalculate;
use super::sch_item::move_item;
use super::sch_create::{PinAt, find_pins, new_symbol, orientation, pin_outward, set_reference_on_paths, sheet_paths, spin_for};
use super::sync::top_names;

pub(super) const PIN_CONNECT: CommandDef = CommandDef {
    name: "pin.connect",
    effects: &[],
    title: "Connect pins to nets",
    description: "Moves symbol pins to named nets in one step. Each pin first loses its present connection: the wires, labels, power symbols and no-connect flags that serve only this pin go, and wires that also serve other pins are cut at the first branch, where a label or power symbol of this pin stays with them. Then it gets the power symbol of the net when the schematic has one, else a label. A net name that no label or power symbol carries starts a new net. A sheet path in front, as in /Buck/EN, is taken off, and a pin of another sheet is refused when its label does not reach that net (the path / of the root sheet alone is not checked); any other slash is part of the name. null leaves the pin unconnected with a no-connect flag.",
    args: &[ArgDef::new("pins", ArgKind::Json, "An object from pin to net: {\"J2.1\": \"GND\", \"U1.EN\": \"+3V3\", \"U1.7\": null}. A net can also be another pin, such as \"R4.2\". {net, keep: true} names the net that the pin is on and leaves its wires; global: true asks for a global label.").required()],
    kicad_actions: &[],
    run: pin_connect,
};

#[derive(Clone)]
enum Goal {
    Net { name: String, keep: bool, global: bool },
    Open,
}

struct Pin {
    name: String,
    at: PinAt,
    goal: Goal,
}

pub(super) fn is_power(symbol: &Symbol, libs: &BTreeMap<String, LibSymbol>) -> bool {
    libs.get(&symbol.sch_symbol_library_name()).is_some_and(|lib| lib.power != PowerKind::Normal)
}

pub(super) fn is_wire(item: &SchItem) -> Option<(V2, V2)> {
    match item {
        SchItem::Line(line) if line.layer == LineLayer::Wire => Some((line.start, line.end)),
        _ => None,
    }
}

pub(super) fn on(point: V2, (start, end): (V2, V2)) -> bool {
    test_segment_hit(point, start, end, 0)
}

struct Island {
    items: HashSet<Kiid>,
    shared: bool,
    crowd: usize,
}

fn island(commit: &Commit, doc: DocId, from: V2) -> Island {
    let screen = commit.design().screen(doc);
    let mut island = Island { items: HashSet::new(), shared: false, crowd: 0 };
    let mut points = vec![from];
    let mut seen = HashSet::from([(from.x, from.y)]);
    while let Some(point) = points.pop() {
        for item in &screen.items {
            let mut reach = Vec::new();
            if let Some(ends) = is_wire(item) {
                if on(point, ends) && island.items.insert(item.uuid()) {
                    reach.extend([ends.0, ends.1]);
                    reach.extend(screen.items.iter().filter(|other| !matches!(other, SchItem::Line(_))).flat_map(|other| wires::connection_points(other, &screen.lib_symbols)).filter(|point| on(*point, ends)));
                    reach.extend(screen.items.iter().filter_map(is_wire).flat_map(|(a, b)| [a, b]).filter(|point| on(*point, ends)));
                }
            } else if wires::connection_points(item, &screen.lib_symbols).contains(&point) {
                match item {
                    SchItem::Label(_) | SchItem::Junction(_) | SchItem::NoConnect(_) => {
                        island.items.insert(item.uuid());
                    }
                    SchItem::Symbol(symbol) if is_power(symbol, &screen.lib_symbols) => {
                        island.items.insert(item.uuid());
                    }
                    _ if point == from => island.crowd += 1,
                    _ => island.shared = true,
                }
            }
            points.extend(reach.into_iter().filter(|point| seen.insert((point.x, point.y))));
        }
    }
    island
}

fn names_a_net(item: &SchItem, libs: &BTreeMap<String, LibSymbol>) -> bool {
    match item {
        SchItem::Label(_) => true,
        SchItem::Symbol(symbol) => is_power(symbol, libs),
        _ => false,
    }
}

pub(super) fn same_name(a: &SchItem, b: &SchItem) -> bool {
    match (a, b) {
        (SchItem::Label(a), SchItem::Label(b)) => a.kind != LabelKind::Directive && a.kind == b.kind && a.text.text == b.text.text,
        (SchItem::Symbol(a), SchItem::Symbol(b)) => {
            let value = |symbol: &Symbol| symbol.fields.iter().find(|field| field.id == FieldId::Value).map(|field| field.text.text.clone());
            a.sch_symbol_library_name() == b.sch_symbol_library_name() && value(a) == value(b)
        }
        _ => false,
    }
}

fn cut_off(commit: &mut Commit, doc: DocId, pin: &Pin) -> Result<usize, CommandError> {
    let screen = commit.design().screen(doc);
    let names: Vec<SchItem> = screen.items.iter().filter(|item| names_a_net(item, &screen.lib_symbols) && wires::connection_points(item, &screen.lib_symbols).contains(&pin.at.position)).cloned().collect();
    let (mut removed, end) = cut(commit, doc, pin)?;
    if names.is_empty() {
        return Ok(removed);
    }
    let rest = island(commit, doc, end).items;
    for name in names {
        if commit.design().screen(doc).items.iter().any(|item| rest.contains(&item.uuid()) && same_name(item, &name)) {
            commit.remove(doc, name.uuid())?;
            removed += 1;
        } else {
            commit.modify(doc, name.uuid(), |item| {
                if let Item::Sch(item) = item {
                    move_item(item, end - pin.at.position);
                }
            })?;
        }
    }
    Ok(removed)
}

fn cut(commit: &mut Commit, doc: DocId, pin: &Pin) -> Result<(usize, V2), CommandError> {
    let mut removed = super::sch_leftovers::drop_dead_branches(commit, doc, pin.at.position)?;
    let mut here = pin.at.position;
    loop {
        let screen = commit.design().screen(doc);
        let touching: Vec<&SchItem> = screen.items.iter().filter(|item| is_wire(item).map_or_else(|| wires::connection_points(item, &screen.lib_symbols).contains(&here), |ends| on(here, ends))).collect();
        let lines: Vec<_> = touching.iter().filter_map(|item| is_wire(item).map(|ends| (item.uuid(), ends))).collect();
        let first = here == pin.at.position;
        if first {
            let loose: Vec<Kiid> = touching.iter().filter(|item| matches!(item, SchItem::Junction(_) | SchItem::NoConnect(_))).map(|item| item.uuid()).collect();
            if lines.len() > 1 {
                return Err(CommandError::argument("pins", format!("{} is where {} wires meet; delete the wire that should go, then connect the pin", pin.name, lines.len())));
            }
            if lines.iter().any(|(_, (a, b))| here != *a && here != *b) {
                return Err(CommandError::argument("pins", format!("{} lies in the middle of a wire. Move the pin off the wire before reconnecting it.", pin.name)));
            }
            for id in loose {
                commit.remove(doc, id)?;
                removed += 1;
            }
        } else if lines.len() != 1 || touching.len() != 1 {
            return Ok((removed, here));
        }
        let screen = commit.design().screen(doc);
        let Some(&(id, ends)) = lines.first() else { return Ok((removed, here)) };
        let far = if ends.0 == here { ends.1 } else { ends.0 };
        let span = |point: V2| (i64::from(point.x - here.x).abs()) + i64::from(point.y - here.y).abs();
        let stop = screen
            .items
            .iter()
            .filter(|item| item.uuid() != id)
            .flat_map(|item| if let Some((a, b)) = is_wire(item) { vec![a, b] } else { wires::connection_points(item, &screen.lib_symbols) })
            .filter(|point| *point != here && *point != far && on(*point, ends))
            .min_by_key(|point| span(*point));
        removed += 1;
        match stop {
            Some(stop) => {
                commit.modify(doc, id, |item| {
                    if let Item::Sch(SchItem::Line(line)) = item {
                        if line.start == here { line.start = stop } else { line.end = stop }
                    }
                })?;
                return Ok((removed, stop));
            }
            None => commit.remove(doc, id)?,
        }
        here = far;
    }
}

fn detach(commit: &mut Commit, pin: &Pin) -> Result<usize, CommandError> {
    let found = island(commit, pin.at.doc, pin.at.position);
    if found.crowd > 1 {
        return Err(CommandError::argument("pins", format!("{} touches another part's pin directly; move one of the parts apart first", pin.name)));
    }
    if found.shared {
        return cut_off(commit, pin.at.doc, pin);
    }
    for id in &found.items {
        commit.remove(pin.at.doc, *id)?;
    }
    Ok(found.items.len())
}

fn power_symbol(commit: &Commit, name: &str) -> Option<(Symbol, LibSymbol)> {
    let design = commit.design();
    design.documents().into_iter().filter(|doc| matches!(doc, DocId::Screen(_))).find_map(|doc| {
        let screen = design.screen(doc);
        screen.items.iter().find_map(|item| match item {
            SchItem::Symbol(symbol) if is_power(symbol, &screen.lib_symbols) && symbol.fields.iter().any(|field| field.id == FieldId::Value && field.text.text == name) => {
                Some((symbol.clone(), screen.lib_symbols.get(&symbol.sch_symbol_library_name())?.clone()))
            }
            _ => None,
        })
    })
}

fn labels(commit: &Commit) -> Vec<(DocId, LabelKind, String)> {
    let design = commit.design();
    design.documents().into_iter().filter(|doc| matches!(doc, DocId::Screen(_))).flat_map(|doc| design.screen(doc).items.iter().filter_map(move |item| match item {
        SchItem::Label(label) if label.kind != LabelKind::Directive => Some((doc, label.kind, escape_string(&label.text.text, EscapeContext::NetName))),
        _ => None,
    })).collect()
}

pub(super) fn put_label(commit: &mut Commit, at: &PinAt, kind: LabelKind, name: &str) -> Result<(), CommandError> {
    let mut label = Label::new(kind);
    label.uuid = Kiid::random();
    label.text.pos = at.position;
    let size = commit.design().drawing.default_text_size;
    label.text.size = V2::new(size, size);
    label.text.text = name.to_owned();
    let show = commit.design().drawing.intersheets_ref_show;
    for field in label.fields.iter_mut().filter(|field| field.id == FieldId::IntersheetRefs) {
        field.text.visible = show;
    }
    let spin = if at.outward == V2::ZERO { SpinStyle::Right } else { spin_for(at.outward) };
    let centers = label.centers_vertically();
    set_spin_style(&mut label.text, spin, centers);
    super::sch_edit::autoplace_placed_label(commit.design(), at.doc, &mut label);
    commit.add(at.doc, Item::Sch(SchItem::Label(label)))
}

fn put_power(commit: &mut Commit, at: &PinAt, name: &str, held: &Symbol, lib: LibSymbol) -> Result<(), CommandError> {
    let mut symbol = new_symbol(&lib, &held.lib_id, at.position, 1, 1);
    for angle in [0, 90, 180, 270] {
        symbol.transform.set_orientation(orientation(angle, ""));
        if symbol.pins.first().is_none_or(|pin| pin_outward(&symbol, Some(&lib), pin.uuid) == V2::ZERO - at.outward) {
            break;
        }
    }
    add_power(commit, at.doc, at.position, name, held, lib, symbol.transform)
}

pub(super) fn power_template(held: &Symbol, lib: &LibSymbol, position: V2, name: &str) -> Symbol {
    let mut symbol = new_symbol(lib, &held.lib_id, position, 1, 1);
    symbol.field_mut(FieldId::Value).set_text(name);
    symbol
}

pub(super) fn add_power(commit: &mut Commit, doc: DocId, position: V2, name: &str, held: &Symbol, lib: LibSymbol, transform: Transform) -> Result<(), CommandError> {
    let mut symbol = power_template(held, &lib, position, name);
    let lib = super::sch_change_symbols::append_lib_symbol(commit, doc, &mut symbol, lib)?;
    symbol.uuid = Kiid::random();
    symbol.transform = transform;
    let paths = sheet_paths(commit.design(), doc);
    let project = commit.design().schematic().project_name.clone();
    let reference = format!("{}?", symbol.prefix);
    set_reference_on_paths(&mut symbol, &paths, &reference, &project);
    let tracker = super::sch_annotate::annotate_placed(commit.design(), doc, &mut symbol, &lib);
    commit.set_refdes_tracker(tracker);
    seat_power_text(commit.design(), doc, &mut symbol, &lib);
    commit.add(doc, Item::Sch(SchItem::Symbol(symbol)))
}

const SIDEWAYS_LIFT: i32 = 6_350;

pub(super) fn seat_power_text(design: &Design, doc: DocId, symbol: &mut Symbol, lib: &LibSymbol) {
    if symbol.transform != Transform::IDENTITY {
        super::sch_edit::autoplace_placed_symbol(design, doc, symbol);
        if symbol.transform.x1 == 0 {
            for field in symbol.fields.iter_mut().filter(|field| field.id == FieldId::Value) {
                field.text.pos.y -= SIDEWAYS_LIFT;
            }
        }
        return;
    }
    let fresh = power_template(symbol, lib, symbol.position, "");
    for field in &mut symbol.fields {
        if let Some(own) = fresh.fields.iter().find(|own| own.id == field.id) {
            (field.text.pos, field.text.angle, field.text.h_align, field.text.v_align) = (own.text.pos, own.text.angle, own.text.h_align, own.text.v_align);
        }
    }
}

fn places_of(commit: &Commit, name: &str) -> Result<Vec<PinAt>, CommandError> {
    let (symbol, number) = name.split_once('.').filter(|(symbol, number)| !symbol.is_empty() && !number.is_empty()).ok_or_else(|| CommandError::argument("pins", format!("{name:?} is not a pin such as \"J2.1\"")))?;
    find_pins(commit.design(), None, symbol, number)
}

fn pin_connect(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let given = args.opt_json("pins").and_then(Value::as_object).filter(|pins| !pins.is_empty()).cloned().ok_or_else(|| CommandError::argument("pins", "give an object such as {\"J2.1\": \"GND\"}".to_owned()))?;
    let mut pins = Vec::new();
    for (name, net) in given {
        let goal = match net {
            Value::Null => Goal::Open,
            Value::String(net) if !net.trim().is_empty() => Goal::Net { name: net.trim().to_owned(), keep: false, global: false },
            Value::Object(wish) if wish.get("net").and_then(Value::as_str).is_some_and(|net| !net.trim().is_empty()) && wish.iter().all(|(key, value)| key == "net" || (matches!(key.as_str(), "keep" | "global") && value.is_boolean())) => {
                let flag = |key: &str| wish.get(key).and_then(Value::as_bool).unwrap_or(false);
                Goal::Net { name: wish["net"].as_str().unwrap_or_default().trim().to_owned(), keep: flag("keep"), global: flag("global") }
            }
            other => return Err(CommandError::argument("pins", format!("{name} is set to {other}; give a net name or null"))),
        };
        pins.extend(places_of(commit, &name)?.into_iter().map(|at| Pin { name: name.clone(), at, goal: goal.clone() }));
    }
    let known = labels(commit);
    let design = commit.design();
    let resolver = Resolver::new(design.schematic(), top_names(design, commit.project(), design.schematic()), design.text_vars.clone());
    let sheets: Vec<(DocId, String)> = resolver.sheets.iter().enumerate().flat_map(|(sheet, info)| {
        let path = resolver.path_human_readable(sheet, false, true);
        [(DocId::Screen(info.screen), unescape_string(&path)), (DocId::Screen(info.screen), path)]
    }).collect();
    let mut removed = 0;
    let powers: Vec<Option<(Symbol, LibSymbol)>> = pins.iter().map(|pin| match &pin.goal { Goal::Net { name, .. } => power_symbol(commit, name), Goal::Open => None }).collect();
    for pin in &pins {
        if !matches!(pin.goal, Goal::Net { keep: true, .. }) {
            removed += detach(commit, pin)?;
        }
    }
    let mut rows = Vec::new();
    let mut elsewhere = Vec::new();
    for (pin, power) in pins.iter().zip(powers) {
        let Goal::Net { name: net, global: wide, .. } = &pin.goal else {
            commit.add(pin.at.doc, Item::Sch(SchItem::NoConnect(NoConnect { position: pin.at.position, uuid: Kiid::random() })))?;
            rows.push(json!({ "pin": pin.name, "net": null, "by": "no-connect flag" }));
            continue;
        };
        if let Some((held, lib)) = power {
            put_power(commit, &pin.at, net, &held, lib)?;
            rows.push(json!({ "pin": pin.name, "net": net, "by": "power symbol" }));
            continue;
        }
        let path = if net.starts_with('/') { net.clone() } else { format!("/{net}") };
        let prefix = sheets.iter().filter(|(doc, sheet)| path.starts_with(sheet) && (net.starts_with('/') || *doc == pin.at.doc)).map(|(_, sheet)| sheet.len()).max().unwrap_or(1);
        let bare = &escape_string(&path[prefix..], EscapeContext::NetName);
        if let Some(other) = pins_named(commit, net) {
            let global = other.doc != pin.at.doc;
            let name = net.replace('.', "_");
            let kind = if global { LabelKind::Global } else { LabelKind::Local };
            put_label(commit, &other, kind, &name)?;
            put_label(commit, &pin.at, kind, &name)?;
            rows.push(json!({ "pin": pin.name, "net": name, "by": "label at both pins" }));
            continue;
        }
        let carried = |kind: LabelKind| known.iter().any(|(_, held, text)| *held == kind && text == bare);
        let here = known.iter().any(|(doc, _, text)| *doc == pin.at.doc && text == bare);
        let kind = if *wide || carried(LabelKind::Global) {
            LabelKind::Global
        } else if here || !known.iter().any(|(_, _, text)| text == bare) {
            LabelKind::Local
        } else {
            return Err(CommandError::argument("pins", format!("{net} is a local label on another sheet than {}; turn it into a global label with label.convert first", pin.name)));
        };
        put_label(commit, &pin.at, kind, bare)?;
        if prefix > 1 && sheets.iter().any(|(doc, sheet)| *doc == pin.at.doc && path[..prefix] != *sheet) {
            elsewhere.push((pin, path));
        }
        rows.push(json!({ "pin": pin.name, "net": net, "by": if kind == LabelKind::Global { "global label" } else { "label" } }));
    }
    if !elsewhere.is_empty() {
        refuse_another_net(commit, &elsewhere)?;
    }
    rows.dedup();
    commit.output(json!({ "connected": rows, "removed": removed }));
    Ok(())
}

fn refuse_another_net(commit: &Commit, wanted: &[(&Pin, String)]) -> Result<(), CommandError> {
    let design = commit.design();
    let resolver = Resolver::new(design.schematic(), top_names(design, commit.project(), design.schematic()), design.text_vars.clone());
    let graph = &recalculate(design, &resolver);
    for (pin, net) in wanted {
        let asked = unescape_string(net);
        let symbol = pin.name.split_once('.').map_or("", |(symbol, _)| symbol);
        let uuid = Kiid::parse(symbol).filter(|_| symbol.len() == 36);
        let mut joined = false;
        let mut others = BTreeSet::new();
        for (name, subgraphs) in &graph.net_name_to_subgraphs {
            let items = || subgraphs.iter().map(|&at| &graph.subgraphs[at]).flat_map(|subgraph| subgraph.items.iter().map(|&item| (subgraph.sheet, graph.item(item))));
            if !items().any(|(sheet, item)| item.ty == ItemType::Pin && DocId::Screen(item.screen) == pin.at.doc && item.start == pin.at.position && match &resolver.screen(item.screen).items[item.index] {
                SchItem::Symbol(part) => uuid.map_or_else(|| resolver.symbol_ref(item.screen, part, sheet, false) == symbol, |id| part.uuid == id),
                _ => false,
            }) {
                continue;
            }
            let name = unescape_string(name);
            joined |= name == asked || items().any(|(sheet, item)| item.is_label() && unescape_string(&format!("{}{}", resolver.path_human_readable(sheet, false, true), resolver.field_shown_text(&item.text, sheet))) == asked);
            others.insert(name);
        }
        if !joined {
            let Some(other) = others.first() else {
                return Err(CommandError::argument("pins", format!("cannot verify that {} reaches {net}", pin.name)));
            };
            return Err(CommandError::argument("pins", format!("{} is on another sheet than {net}, and a label there makes it {other}; to join pins of two sheets, use pin.connect with one plain name that no other net has and global: true on each, and keep: true on a pin that stays on its wires", pin.name)));
        }
    }
    Ok(())
}

fn pins_named(commit: &Commit, net: &str) -> Option<PinAt> {
    let (symbol, _) = net.split_once('.')?;
    let referenced = symbol.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    (!symbol.is_empty() && referenced.len() < symbol.len() && !referenced.is_empty() && referenced.chars().all(|c| c.is_ascii_digit())).then(|| places_of(commit, net).ok()?.into_iter().next()).flatten()
}
