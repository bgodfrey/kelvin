use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::bounding_box::{shape_bbox, symbol_body_bbox, text_bbox};
use crate::sch::common::Color;
use crate::sch::connectivity::design::Design as Resolver;
use crate::sch::connectivity::items::{ItemType, is_point_on_segment};
use crate::sch::field::FieldId;
use crate::sch::items::LineLayer;
use crate::sch::label::{Label, LabelKind, LabelShape};
use crate::sch::lib_symbol::{LibItem, LibSymbol, PinType, PowerKind};
use crate::sch::screen::{SchItem, Screen};
use crate::sch::symbol::{Symbol, Transform};
use crate::sch::wires;

use super::GRID;
use super::hues::{Hue, hue};
use super::beside::{Read, Surroundings};
use super::layout::{self, Net, NetKind, Part, Role};
use super::shapes::{Turned, Turner};
use super::world::Pt;
use crate::core::CommandError;
use crate::core::commit::Commit;
use crate::core::design::{Design, DocId, Item};
use crate::core::sch_connection::recalculate;
use crate::core::sch_create::shown_reference;
use crate::core::sch_pin_connect::{add_power, power_template, seat_power_text};

const WIRED_PINS: usize = 6;

#[derive(Debug, Clone)]
pub(super) struct PinNet {
    pub symbol: Kiid,
    pub number: String,
    pub net: String,
    pub sheet: usize,
    pub output: bool,
}

fn auto_named(net: &str) -> bool {
    let bare = net.rsplit('/').next().unwrap_or(net);
    bare.starts_with("Net-(") || bare.starts_with("unconnected-(") || net.contains("Net-(") || net.contains("unconnected-(")
}

pub(super) fn power_lib<'a>(screen: &'a Screen, symbol: &Symbol) -> Option<&'a LibSymbol> {
    screen.lib_symbols.get(&symbol.sch_symbol_library_name()).filter(|lib| lib.power != PowerKind::Normal)
}

pub(super) fn connectivity(commit: &Commit) -> Vec<PinNet> {
    let design = commit.design();
    let resolver = Resolver::new(design.schematic(), Vec::new(), design.text_vars.clone());
    let graph = recalculate(design, &resolver);
    let mut pins = Vec::new();
    for (sheet, info) in resolver.sheets.iter().enumerate() {
        let screen = resolver.screen(info.screen);
        for (id, item) in graph.table.items.iter().enumerate() {
            if item.screen != info.screen || item.ty != ItemType::Pin {
                continue;
            }
            let SchItem::Symbol(symbol) = &screen.items[item.index] else { continue };
            if power_lib(screen, symbol).is_some() {
                continue;
            }
            let Some(connection) = graph.connection(id, sheet) else { continue };
            let held = &symbol.pins[item.sub];
            let output = item.pin.as_ref().is_some_and(|pin| matches!(pin.electrical, PinType::Output | PinType::PowerOut));
            pins.push(PinNet { symbol: symbol.uuid, number: held.number.clone(), net: graph.conns.name(connection, false).to_string(), sheet, output });
        }
    }
    pins
}

type PinKey = (usize, Kiid, String);

fn grouped(pins: &[PinNet]) -> BTreeMap<PinKey, (String, BTreeSet<PinKey>)> {
    let mut nets: BTreeMap<&str, BTreeSet<PinKey>> = BTreeMap::new();
    for pin in pins {
        nets.entry(&pin.net).or_default().insert((pin.sheet, pin.symbol, pin.number.clone()));
    }
    nets.into_iter().flat_map(|(name, set)| set.clone().into_iter().map(move |key| (key, (name.to_string(), set.clone())))).collect()
}

pub(super) fn difference(before: &[PinNet], after: &[PinNet]) -> Option<String> {
    let after = grouped(after);
    grouped(before).into_iter().find_map(|(key, (name, set))| {
        let Some((now, members)) = after.get(&key) else { return Some(format!("pin {} of {name} is gone", key.2)) };
        if let Some(lost) = set.difference(members).next() {
            return Some(format!("pin {} would leave the net {name}", lost.2));
        }
        if let Some(joined) = members.difference(&set).next() {
            return Some(format!("pin {} would join the net {name}", joined.2));
        }
        (*now != name).then(|| format!("the net {name} would be named {now}"))
    })
}

#[derive(Debug, Clone)]
pub(super) struct Name {
    pub kind: LabelKind,
    pub text: String,
    pub shape: LabelShape,
}

#[derive(Debug, Clone)]
struct NetData {
    net: String,
    name: Name,
    power: Option<(Symbol, LibSymbol)>,
    angles: [i64; 4],
    extra: Vec<Name>,
}

#[derive(Debug, Clone)]
pub(super) struct Anchor {
    pub at: V2,
    pub label: Option<Name>,
    net: usize,
}

struct PartData {
    unit: Option<i32>,
    pins: Vec<Vec<String>>,
    library: String,
    inputs: Vec<usize>,
    symbol_name: String,
    reference: Option<String>,
    value: String,
    symbol: Option<Kiid>,
    flag: Option<(Symbol, LibSymbol)>,
    turned: Vec<Turned>,
}

pub(super) struct Sheetwork {
    pub parts: Vec<Part>,
    pub nets: Vec<Net>,
    pub added_parts: usize,
    pub removed: Vec<Kiid>,
    pub reused: Vec<Kiid>,
    pub anchors: Vec<Anchor>,
    pub around: Option<Surroundings>,
    pub fixed_bottom: Option<i32>,
    pub left: Vec<String>,
    data: Vec<PartData>,
    net_data: Vec<NetData>,
    texts: Vec<Kiid>,
}

struct MovablePin {
    uuid: Kiid,
    at: V2,
    net: Option<String>,
}

struct Movable {
    symbol: Symbol,
    lib: LibSymbol,
    reference: String,
    pins: Vec<MovablePin>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    Moving,
    Fixed,
}

pub(super) type Turns = BTreeMap<String, (i64, String)>;

pub(super) fn unit_name(reference: &str, unit: Option<i32>) -> String {
    let letter = unit.and_then(|unit| u8::try_from(unit - 1).ok()).filter(|unit| *unit < 26).map(|unit| char::from(b'A' + unit));
    letter.map_or_else(|| reference.to_owned(), |letter| format!("{reference}{letter}"))
}

fn natural(reference: &str) -> (String, u64) {
    let stem = reference.trim_end_matches(|c: char| c.is_ascii_digit());
    (stem.to_owned(), reference[stem.len()..].parse().unwrap_or(0))
}

fn value_of(symbol: &Symbol) -> String {
    symbol.fields.iter().find(|field| field.id == FieldId::Value).map(|field| field.text.text.clone()).unwrap_or_default()
}

fn place_power(commit: &mut Commit, doc: DocId, spare: &mut Vec<Kiid>, at: V2, held: &Symbol, lib: &LibSymbol, transform: Transform) -> Result<(), CommandError> {
    let value = value_of(held);
    let same = |id: &Kiid| commit.design().screen(doc).items.iter().find_map(|item| match item {
        SchItem::Symbol(symbol) if item.uuid() == *id && value_of(symbol) == value && symbol.lib_id == held.lib_id => Some(symbol.clone()),
        _ => None,
    });
    let Some((index, mut symbol)) = spare.iter().enumerate().find_map(|(index, id)| same(id).map(|symbol| (index, symbol))) else {
        return add_power(commit, doc, at, &value, held, lib.clone(), transform);
    };
    let id = spare.remove(index);
    let moved = at - symbol.position;
    symbol.position = at;
    for field in &mut symbol.fields {
        field.text.pos += moved;
    }
    symbol.transform = transform;
    seat_power_text(commit.design(), doc, &mut symbol, lib);
    commit.replace(doc, id, Item::Sch(SchItem::Symbol(symbol)))
}

fn ground(name: &str) -> bool {
    let upper = name.rsplit('/').next().unwrap_or(name).to_ascii_uppercase();
    upper == "0" || upper.starts_with('-') || upper == "EARTH" || ["GND", "VSS", "VEE"].iter().any(|word| upper.contains(word))
}

fn supply(name: &str) -> bool {
    let upper = name.rsplit('/').next().unwrap_or(name).to_ascii_uppercase();
    upper.starts_with('+') || ["VCC", "VDD", "VBUS", "VBAT", "VIN"].iter().any(|word| upper == *word)
}

fn feeds_in(pin: &str) -> bool {
    matches!(pin.to_ascii_uppercase().trim_end_matches(|c: char| c.is_ascii_digit()), "IN" | "VIN" | "VI" | "PVIN" | "AVIN" | "VCC" | "VBAT" | "VSUP" | "SUP")
}

fn port(reference: &str, symbol: &Symbol) -> bool {
    let library = symbol.lib_id.lib_nickname.as_str();
    let item = symbol.lib_id.item_name.as_str();
    if item.contains("TestPoint") || item.contains("MountingHole") {
        return false;
    }
    matches!(natural(reference).0.as_str(), "J" | "P" | "CN" | "TB" | "BT" | "CON" | "USB") || library.starts_with("Connector") || source(symbol)
}

fn source(symbol: &Symbol) -> bool {
    let item = symbol.lib_id.item_name.as_str();
    symbol.lib_id.lib_nickname == "Simulation_SPICE" && (item.starts_with('V') || item.starts_with('I'))
}

struct Elements {
    parent: Vec<usize>,
    at: HashMap<(i32, i32), Vec<usize>>,
    wires: Vec<(usize, V2, V2)>,
}

impl Elements {
    fn add(&mut self) -> usize {
        self.parent.push(self.parent.len());
        self.parent.len() - 1
    }

    fn root(&mut self, mut at: usize) -> usize {
        while self.parent[at] != at {
            self.parent[at] = self.parent[self.parent[at]];
            at = self.parent[at];
        }
        at
    }

    fn join(&mut self, one: usize, other: usize) {
        let (a, b) = (self.root(one), self.root(other));
        self.parent[a.max(b)] = a.min(b);
    }

    fn touch(&mut self, element: usize, at: V2) {
        let through: Vec<usize> = self.wires.iter().filter(|(_, a, b)| is_point_on_segment(*a, *b, at)).map(|(wire, _, _)| *wire).collect();
        for wire in through {
            self.join(element, wire);
        }
        self.put(element, at);
    }

    fn put(&mut self, element: usize, at: V2) {
        let others = self.at.entry((at.x, at.y)).or_default().clone();
        for other in others {
            self.join(element, other);
        }
        self.at.entry((at.x, at.y)).or_default().push(element);
    }
}

pub(super) fn clusters(commit: &Commit, doc: DocId, refs: Option<&BTreeSet<String>>) -> Vec<BTreeSet<String>> {
    let design = commit.design();
    let screen = design.screen(doc);
    let mut elements = Elements { parent: Vec::new(), at: HashMap::new(), wires: Vec::new() };
    for item in &screen.items {
        if let SchItem::Line(line) = item
            && line.layer == LineLayer::Wire
        {
            let element = elements.add();
            elements.put(element, line.start);
            elements.put(element, line.end);
            elements.wires.push((element, line.start, line.end));
        }
    }
    for item in &screen.items {
        if let SchItem::Junction(junction) = item {
            let element = elements.add();
            elements.touch(element, junction.position);
        }
    }
    let mut held: Vec<(String, usize)> = Vec::new();
    for item in &screen.items {
        let SchItem::Symbol(symbol) = item else { continue };
        let reference = shown_reference(design, doc, symbol);
        if power_lib(screen, symbol).is_some() || reference.starts_with('#') || refs.is_some_and(|refs| !refs.contains(&reference)) {
            continue;
        }
        let own = elements.add();
        if let Some(&(_, other)) = held.iter().find(|(known, _)| *known == reference) {
            elements.join(own, other);
        }
        for pin in wires::symbol_pins(symbol, screen.lib_symbols.get(&symbol.sch_symbol_library_name())) {
            elements.touch(own, pin.position);
        }
        held.push((reference, own));
    }
    held.sort_by_key(|(reference, _)| natural(reference));
    let mut groups: Vec<(usize, BTreeSet<String>)> = Vec::new();
    for (reference, element) in held {
        let root = elements.root(element);
        match groups.iter_mut().find(|(known, _)| *known == root) {
            Some((_, group)) => {
                group.insert(reference);
            }
            None => groups.push((root, BTreeSet::from([reference]))),
        }
    }
    groups.into_iter().map(|(_, group)| group).collect()
}

impl Sheetwork {
    pub(super) fn read(commit: &Commit, doc: DocId, refs: Option<&BTreeSet<String>>, added: &BTreeSet<Kiid>, asked: &Turns) -> Result<Sheetwork, CommandError> {
        let design = commit.design();
        let screen = design.screen(doc);
        let DocId::Screen(screen_index) = doc else { return Err(CommandError::argument("document", "give a schematic document".to_owned())) };
        let pins = connectivity(commit);
        let Some(sheet) = design.schematic().hierarchy.iter().position(|path| path.screen == screen_index) else {
            return Err(CommandError::Refused("the sheet is not part of the design".to_owned()));
        };
        let net_of: HashMap<(Kiid, &str), &str> = pins.iter().filter(|pin| pin.sheet == sheet).map(|pin| ((pin.symbol, pin.number.as_str()), pin.net.as_str())).collect();

        let mut left = Vec::new();
        let mut movable: Vec<Movable> = Vec::new();
        let mut unmoved = Vec::new();
        let mut known = BTreeSet::new();
        let attached: BTreeSet<(i32, i32)> = screen
            .items
            .iter()
            .flat_map(|item| match item {
                SchItem::NoConnect(flag) => vec![flag.position],
                SchItem::Label(label) => vec![label.text.pos],
                SchItem::Line(line) if line.layer == LineLayer::Wire => vec![line.start, line.end],
                SchItem::Symbol(symbol) if power_lib(screen, symbol).is_some() => wires::connection_points(item, &screen.lib_symbols),
                _ => Vec::new(),
            })
            .map(|at| (at.x, at.y))
            .collect();
        for item in &screen.items {
            let SchItem::Symbol(symbol) = item else { continue };
            if power_lib(screen, symbol).is_some() {
                continue;
            }
            let reference = shown_reference(design, doc, symbol);
            known.insert(reference.clone());
            let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name());
            if refs.is_some_and(|refs| !refs.contains(&reference)) || reference.starts_with('#') {
                unmoved.push(symbol);
                continue;
            }
            let Some(lib) = lib else {
                left.push(format!("{reference}: its library symbol is not in the schematic"));
                unmoved.push(symbol);
                continue;
            };
            let placed = wires::symbol_pins(symbol, Some(lib));
            if placed.iter().any(|pin| (pin.position.x - symbol.position.x) % GRID != 0 || (pin.position.y - symbol.position.y) % GRID != 0) {
                left.push(format!("{reference}: its pins are off the 1.27 mm grid"));
                unmoved.push(symbol);
                continue;
            }
            let held = placed
                .iter()
                .filter(|pin| {
                    let index = symbol.pins.iter().find(|one| one.uuid == pin.uuid).and_then(|one| one.lib_pin);
                    !matches!(index.and_then(|index| lib.items.get(index)), Some(crate::sch::lib_symbol::LibItem::Pin(lib_pin)) if !lib_pin.visible && !attached.contains(&(pin.position.x, pin.position.y)))
                })
                .map(|pin| {
                    let net = net_of.get(&(symbol.uuid, pin.number.as_str())).filter(|net| !net.contains("unconnected-(")).map(|net| (*net).to_owned());
                    MovablePin { uuid: pin.uuid, at: pin.position, net }
                })
                .collect();
            let mut next = symbol.clone();
            if added.contains(&symbol.uuid) {
                for field in next.fields.iter_mut().filter(|field| matches!(field.id, FieldId::Footprint | FieldId::Datasheet | FieldId::Description)) {
                    field.text.visible = false;
                }
            }
            movable.push(Movable { symbol: next, lib: lib.clone(), reference, pins: held });
        }
        if let Some(missing) = refs.and_then(|refs| refs.iter().find(|reference| !known.contains(*reference))) {
            return Err(CommandError::argument("refs", format!("this sheet has no symbol {missing}")));
        }
        movable.sort_by_key(|one| (natural(&one.reference), one.symbol.unit));
        let whole = unmoved.is_empty() && !screen.items.iter().any(|item| matches!(item, SchItem::Sheet(_)));

        let mut elements = Elements { parent: Vec::new(), at: HashMap::new(), wires: Vec::new() };
        let mut items: Vec<(usize, usize, V2)> = Vec::new();
        for (index, item) in screen.items.iter().enumerate() {
            if let SchItem::Line(line) = item
                && line.layer == LineLayer::Wire
            {
                let element = elements.add();
                elements.put(element, line.start);
                elements.put(element, line.end);
                elements.wires.push((element, line.start, line.end));
                items.push((element, index, line.start));
            }
        }
        let mut pin_points: Vec<(usize, Spot, V2, Option<String>)> = Vec::new();
        for (index, item) in screen.items.iter().enumerate() {
            let points: Vec<V2> = match item {
                SchItem::Junction(junction) => vec![junction.position],
                SchItem::NoConnect(flag) => vec![flag.position],
                SchItem::Label(label) => vec![label.text.pos],
                SchItem::Symbol(symbol) if power_lib(screen, symbol).is_some() => wires::connection_points(item, &screen.lib_symbols),
                _ => continue,
            };
            for at in points {
                let element = elements.add();
                elements.touch(element, at);
                items.push((element, index, at));
            }
        }
        for one in &movable {
            for pin in &one.pins {
                let element = elements.add();
                elements.put(element, pin.at);
                pin_points.push((element, Spot::Moving, pin.at, pin.net.clone()));
            }
        }
        for symbol in &unmoved {
            let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name());
            for pin in wires::symbol_pins(symbol, lib) {
                let element = elements.add();
                elements.put(element, pin.position);
                let net = net_of.get(&(symbol.uuid, pin.number.as_str())).map(|net| (*net).to_owned());
                pin_points.push((element, Spot::Fixed, pin.position, net));
            }
        }
        for item in &screen.items {
            let points = match item {
                SchItem::Sheet(_) | SchItem::BusEntry(_) => wires::connection_points(item, &screen.lib_symbols),
                _ => continue,
            };
            for at in points {
                let element = elements.add();
                elements.put(element, at);
                pin_points.push((element, Spot::Fixed, at, None));
            }
        }

        let mut touched: BTreeMap<usize, Option<String>> = BTreeMap::new();
        for (element, spot, _, net) in &pin_points {
            if *spot == Spot::Moving {
                let root = elements.root(*element);
                let slot = touched.entry(root).or_default();
                if slot.is_none() {
                    slot.clone_from(net);
                }
            }
        }
        let fixed_roots: BTreeSet<usize> = pin_points.iter().filter(|(_, spot, _, _)| *spot == Spot::Fixed).map(|(element, _, _, _)| *element).collect::<Vec<_>>().into_iter().map(|element| elements.root(element)).collect();
        if whole {
            for (element, index, _) in &items {
                if matches!(&screen.items[*index], SchItem::Symbol(_)) {
                    let root = elements.root(*element);
                    if !fixed_roots.contains(&root) {
                        touched.entry(root).or_default();
                    }
                }
            }
        }
        let fixed_at: BTreeSet<(i32, i32)> = pin_points.iter().filter(|(_, spot, _, _)| *spot == Spot::Fixed).map(|(_, _, at, _)| (at.x, at.y)).collect();
        let moving_at: BTreeSet<(i32, i32)> = pin_points.iter().filter(|(_, spot, _, _)| *spot == Spot::Moving).map(|(_, _, at, _)| (at.x, at.y)).collect();

        let mut removed: Vec<Kiid> = Vec::new();
        let mut reused: Vec<Kiid> = Vec::new();
        let mut named: BTreeSet<(i32, i32)> = BTreeSet::new();
        let mut labels: BTreeMap<String, Vec<Name>> = BTreeMap::new();
        let mut powers: BTreeMap<String, (Symbol, LibSymbol)> = BTreeMap::new();
        let mut flags: BTreeMap<String, (Symbol, LibSymbol)> = BTreeMap::new();
        let mut open: BTreeSet<(i32, i32)> = BTreeSet::new();
        let mut net_at: BTreeMap<usize, String> = BTreeMap::new();
        for (element, _, _, net) in &pin_points {
            if let Some(net) = net {
                net_at.entry(elements.root(*element)).or_insert_with(|| net.clone());
            }
        }
        let mut lost: Vec<V2> = Vec::new();
        for (element, index, at) in &items {
            let root = elements.root(*element);
            let item = &screen.items[*index];
            let fresh = added.contains(&item.uuid());
            let net = match touched.get(&root) {
                Some(net) => net.clone(),
                None if fresh => net_at.get(&root).cloned(),
                None => continue,
            };
            let held = !fresh && fixed_at.contains(&(at.x, at.y));
            if fresh && fixed_at.contains(&(at.x, at.y)) && matches!(item, SchItem::Label(_)) {
                lost.push(*at);
            }
            match item {
                SchItem::Label(label) => {
                    if held {
                        named.insert((at.x, at.y));
                        continue;
                    }
                    if let Some(net) = net {
                        let list = labels.entry(net).or_default();
                        if !list.iter().any(|one| one.kind == label.kind && one.text == label.text.text) {
                            list.push(Name { kind: label.kind, text: label.text.text.clone(), shape: label.shape });
                        }
                    }
                }
                SchItem::Symbol(symbol) => {
                    let Some(lib) = power_lib(screen, symbol) else { continue };
                    let drives = wires::symbol_pins(symbol, Some(lib)).first().is_some_and(|pin| pin.kind == PinType::PowerIn);
                    if held {
                        named.insert((at.x, at.y));
                        continue;
                    }
                    let carried = net.clone().unwrap_or_else(|| value_of(symbol));
                    let held = (symbol.clone(), lib.clone());
                    if drives { powers.entry(carried).or_insert(held) } else { flags.entry(carried).or_insert(held) };
                }
                SchItem::NoConnect(_) => {
                    if !moving_at.contains(&(at.x, at.y)) {
                        continue;
                    }
                    open.insert((at.x, at.y));
                }
                _ => {}
            }
            let list = if matches!(item, SchItem::Symbol(_) | SchItem::Label(_)) { &mut reused } else { &mut removed };
            if !list.contains(&item.uuid()) {
                list.push(item.uuid());
            }
        }

        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for one in &movable {
            for pin in &one.pins {
                if let Some(net) = &pin.net {
                    *counts.entry(net).or_default() += 1;
                }
            }
        }
        let mut totals: BTreeMap<&str, usize> = BTreeMap::new();
        for pin in pins.iter().filter(|pin| pin.sheet == sheet) {
            *totals.entry(&pin.net).or_default() += 1;
        }
        let elsewhere: BTreeSet<&str> = pins.iter().filter(|pin| pin.sheet != sheet).map(|pin| pin.net.as_str()).collect();
        let driven: BTreeSet<&str> = pins.iter().filter(|pin| pin.output).map(|pin| pin.net.as_str()).collect();

        let mut powered: BTreeSet<&str> = driven.clone();
        for one in movable.iter().filter(|one| matches!(natural(&one.reference).0.as_str(), "L" | "F" | "FB" | "FL")) {
            let held: Vec<&str> = one.pins.iter().filter_map(|pin| pin.net.as_deref()).collect();
            if held.iter().any(|net| driven.contains(net)) {
                powered.extend(pins.iter().filter(|pin| held.contains(&pin.net.as_str())).map(|pin| pin.net.as_str()));
            }
        }
        let turner = Turner { design, doc };
        let mut nets = Vec::new();
        let mut net_data = Vec::new();
        let mut index_of: BTreeMap<String, usize> = BTreeMap::new();
        let mut used: BTreeSet<String> = screen.items.iter().filter_map(|item| match item { SchItem::Label(label) => Some(label.text.text.clone()), _ => None }).collect();
        let names: BTreeSet<String> = movable.iter().flat_map(|one| one.pins.iter().filter_map(|pin| pin.net.clone())).chain(flags.keys().cloned()).collect();
        for net in names {
            let moving = counts.get(net.as_str()).copied().unwrap_or(0);
            let external = totals.get(net.as_str()).copied().unwrap_or(0) > moving || elsewhere.contains(net.as_str());
            let carried = labels.remove(&net).unwrap_or_default();
            let auto = auto_named(&net);
            let bare = net.rsplit('/').next().unwrap_or(&net).to_owned();
            let power = powers.get(&net).cloned().or_else(|| {
                (!net.starts_with('/') && !auto).then(|| screen.items.iter().find_map(|item| match item {
                    SchItem::Symbol(symbol) if value_of(symbol) == net => power_lib(screen, symbol).map(|lib| (symbol.clone(), lib.clone())),
                    _ => None,
                })).flatten()
            });
            if auto && moving < 2 && !external && power.is_none() && carried.is_empty() && !flags.contains_key(&net) {
                continue;
            }
            let rank = |name: &Name| match name.kind {
                LabelKind::Global => 0,
                LabelKind::Hierarchical => 1,
                LabelKind::Local => 2,
                LabelKind::Directive => 3,
            };
            let mut carried = carried;
            carried.sort_by_key(|name| (rank(name), name.text.clone()));
            let primary = carried.iter().find(|name| name.kind != LabelKind::Directive).cloned().unwrap_or_else(|| {
                if power.is_some() {
                    Name { kind: LabelKind::Global, text: net.clone(), shape: LabelShape::Bidi }
                } else if !auto {
                    Name { kind: if net.starts_with('/') { LabelKind::Local } else { LabelKind::Global }, text: bare.clone(), shape: LabelShape::Bidi }
                } else {
                    let first = movable.iter().find_map(|one| one.pins.iter().find(|pin| pin.net.as_deref() == Some(net.as_str())).and_then(|pin| one.symbol.pins.iter().find(|held| held.uuid == pin.uuid)).map(|held| format!("{}_{}", one.reference, held.number)));
                    let mut text: String = first.unwrap_or_else(|| "NET".to_owned()).chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
                    while used.contains(&text) {
                        text.push('_');
                    }
                    Name { kind: LabelKind::Local, text, shape: LabelShape::Bidi }
                }
            });
            used.insert(primary.text.clone());
            let kind = match &power {
                Some(_) if ground(&net) => NetKind::Ground,
                Some(_) => NetKind::Supply,
                None if ground(&net) && !auto => NetKind::Ground,
                None if supply(&net) && primary.kind == LabelKind::Global => NetKind::Supply,
                None => NetKind::Signal,
            };
            let extra: Vec<Name> = carried
                .iter()
                .filter(|name| name.kind == LabelKind::Directive || (name.text != primary.text && !(power.is_some() && name.text == net)) || (power.is_some() && name.kind == LabelKind::Hierarchical))
                .cloned()
                .collect();
            let (marks, angles) = match &power {
                Some((symbol, lib)) => turner.power_marks(symbol, lib, kind, &value_of(symbol)),
                None => (turner.label_marks(primary.kind, &primary.text, primary.shape), [0; 4]),
            };
            let tagged = power.is_some() || kind != NetKind::Signal || moving > WIRED_PINS;
            let named = external || !auto || carried.iter().any(|name| name.kind != LabelKind::Directive);
            let negative = net.rsplit('/').next().is_some_and(|name| name.starts_with('-'));
            nets.push(Net { kind, tagged, named, crosses: external, negative, driven: powered.contains(net.as_str()), marks });
            index_of.insert(net.clone(), nets.len() - 1);
            net_data.push(NetData { net, name: primary, power, angles, extra });
        }

        let mut parts = Vec::new();
        let mut data = Vec::new();
        for one in &movable {
            let mut order: Vec<Kiid> = Vec::new();
            let mut nets_of = Vec::new();
            let mut opened = Vec::new();
            let mut spelled: Vec<Vec<String>> = Vec::new();
            let mut index_at: BTreeMap<(i32, i32), usize> = BTreeMap::new();
            let mut seen: BTreeSet<(i32, i32)> = BTreeSet::new();
            for pin in &one.pins {
                let number = one.symbol.pins.iter().find(|held| held.uuid == pin.uuid).map(|held| held.number.clone()).unwrap_or_default();
                let name = one.lib.items.iter().find_map(|item| match item {
                    LibItem::Pin(own) if own.number == number => Some(own.name.clone()),
                    _ => None,
                });
                let words = std::iter::once(number).chain(name);
                if !seen.insert((pin.at.x, pin.at.y)) {
                    spelled[index_at[&(pin.at.x, pin.at.y)]].extend(words);
                    continue;
                }
                index_at.insert((pin.at.x, pin.at.y), spelled.len());
                spelled.push(words.collect());
                if open.contains(&(pin.at.x, pin.at.y)) {
                    opened.push(order.len());
                }
                order.push(pin.uuid);
                nets_of.push(pin.net.as_ref().and_then(|net| index_of.get(net).copied()));
            }
            let inputs = one
                .pins
                .iter()
                .filter(|pin| one.symbol.pins.iter().find(|held| held.uuid == pin.uuid).is_some_and(|held| one.lib.items.iter().any(|item| matches!(item, LibItem::Pin(own) if own.number == held.number && feeds_in(&own.name)))))
                .filter_map(|pin| index_of.get(pin.net.as_ref()?).copied())
                .collect();
            let is_port = port(&one.reference, &one.symbol);
            let unit = one.lib.unit_count > 1;
            let role = if is_port { Role::Port } else if order.len() >= 3 || unit { Role::Chip } else { Role::Small };
            let series = matches!(natural(&one.reference).0.as_str(), "L" | "F" | "FB" | "FL");
            let input = is_port && (source(&one.symbol) || !one.pins.iter().filter_map(|pin| pin.net.as_deref()).any(|net| {
                let kind = index_of.get(net).map(|&index| nets[index].kind);
                kind == Some(NetKind::Signal) && (driven.contains(net) || net.to_ascii_uppercase().contains("OUT"))
            }));
            let turns: &[(i64, &str, i32)] = match role {
                Role::Small => &[(0, "", 0), (90, "", 0), (180, "", 1), (270, "", 1)],
                Role::Port if source(&one.symbol) => &[(0, "", 0)],
                Role::Port => &[(0, "", 0), (0, "y", 1)],
                Role::Chip if order.len() == 3 => &[(0, "", 0), (0, "y", 6), (0, "x", 7)],
                Role::Chip => &[(0, "", 0)],
            };
            let own_unit = unit.then_some(one.symbol.unit);
            let chosen = asked.get(&unit_name(&one.reference, own_unit)).or_else(|| asked.get(&one.reference).filter(|_| own_unit.is_none_or(|unit| unit == 1)));
            let turns: Vec<(i64, &str, i32)> = chosen.map_or_else(|| turns.to_vec(), |(angle, mirror)| vec![(*angle, mirror.as_str(), 0)]);
            let turned: Vec<Turned> = turns
                .into_iter()
                .filter_map(|(angle, mirror, penalty)| {
                    let mut turned = turner.shape(&one.symbol, &one.lib, angle, mirror, &one.reference, &order, penalty)?;
                    turned.open = opened.clone();
                    Some(turned)
                })
                .collect();
            if turned.is_empty() {
                return Err(CommandError::Refused(format!("{} has pins that no orientation puts on the grid", one.reference)));
            }
            parts.push(Part { shapes: turned.iter().map(|turned| turned.shape.clone()).collect(), nets: nets_of, role, input, series });
            data.push(PartData { unit: own_unit, pins: spelled, library: one.symbol.lib_id.lib_nickname.as_str().to_owned(), inputs, symbol_name: one.symbol.lib_id.item_name.as_str().to_owned(), reference: Some(one.reference.clone()), value: value_of(&one.symbol), symbol: Some(one.symbol.uuid), flag: None, turned });
        }
        let mut added_parts = 0;
        for (net, (symbol, lib)) in flags {
            let Some(&index) = index_of.get(&net) else { continue };
            let order: Vec<Kiid> = symbol.pins.iter().map(|pin| pin.uuid).collect();
            let mut template = power_template(&symbol, &lib, V2::ZERO, &value_of(&symbol));
            template.transform = symbol.transform;
            template.pins.clone_from(&symbol.pins);
            let turned: Vec<Turned> = [0, 90, 180, 270].iter().filter_map(|&angle| turner.shape(&template, &lib, angle, "", "", &order, 0)).collect();
            if turned.is_empty() || order.len() != 1 {
                continue;
            }
            parts.push(Part { shapes: turned.iter().map(|turned| turned.shape.clone()).collect(), nets: vec![Some(index)], role: Role::Small, input: false, series: false });
            data.push(PartData { unit: None, pins: Vec::new(), library: String::new(), inputs: Vec::new(), symbol_name: String::new(), reference: None, value: value_of(&symbol), symbol: None, flag: Some((symbol, lib)), turned });
            added_parts += 1;
        }

        let mut anchors = Vec::new();
        for (element, spot, at, net) in &pin_points {
            let root = elements.root(*element);
            if *spot != Spot::Fixed || !touched.contains_key(&root) || named.contains(&(at.x, at.y)) {
                continue;
            }
            let Some(&index) = net.as_ref().or(touched[&root].as_ref()).and_then(|net| index_of.get(net)) else { continue };
            if anchors.iter().any(|anchor: &Anchor| anchor.at == *at) {
                continue;
            }
            let held: &NetData = &net_data[index];
            anchors.push(Anchor { at: *at, label: held.power.is_none().then(|| held.name.clone()), net: index });
        }

        let gone: BTreeSet<Kiid> = removed.iter().chain(&reused).copied().chain(movable.iter().map(|one| one.symbol.uuid)).collect();
        let fixed_bottom = screen.items.iter().filter(|item| !whole && !gone.contains(&item.uuid())).filter_map(|item| match item {
            SchItem::Text(text) => Some(text_bbox(&text.text, &text.text.text).bottom()),
            SchItem::Symbol(symbol) => Some(symbol_body_bbox(symbol, screen.lib_symbols.get(&symbol.sch_symbol_library_name()), true, design.drawing.max_error).bottom()),
            SchItem::Sheet(sheet) => Some(sheet.position.y + sheet.size.y + 2 * GRID),
            SchItem::Line(line) => Some(line.start.y.max(line.end.y)),
            SchItem::Label(label) => Some(label.text.pos.y + GRID),
            SchItem::Shape(shape) => Some(shape_bbox(shape, design.drawing.max_error).bottom()),
            SchItem::TextBox(held) => Some(held.start.y.max(held.end.y)),
            _ => None,
        }).max();
        let around = if whole || refs.is_none() {
            None
        } else {
            anchors.retain(|anchor| {
                if anchor.label.is_some() {
                    lost.push(anchor.at);
                }
                anchor.label.is_none()
            });
            let found = Read { design, doc, screen, gone: &gone, index_of: &index_of, net_of: &net_of, names: net_data.iter().map(|held| (held.name.kind as u8, held.name.text.as_str())).collect() };
            let mut around = found.surroundings();
            around.lost = lost.iter().filter_map(|at| super::beside::cell(*at)).collect();
            Some(around)
        };
        let texts: Vec<Kiid> = screen.items.iter().filter(|item| whole && matches!(item, SchItem::Text(_))).map(SchItem::uuid).collect();
        Ok(Sheetwork { parts, nets, added_parts, removed, reused, anchors, around, fixed_bottom, left, data, net_data, texts })
    }

    pub(super) fn reference(&self, part: usize) -> Option<&str> {
        self.data[part].reference.as_deref()
    }

    pub(super) fn unit_name(&self, part: usize) -> String {
        unit_name(self.reference(part).unwrap_or("PWR_FLAG"), self.data[part].unit)
    }

    pub(super) fn answers(&self, part: usize, name: &str) -> bool {
        self.unit_name(part) == name || (self.reference(part) == Some(name) && self.data[part].unit.is_none_or(|unit| unit == 1))
    }

    pub(super) fn pin_number(&self, part: usize, index: usize) -> &str {
        self.data[part].pins.get(index).and_then(|words| words.first()).map_or("1", String::as_str)
    }

    pub(super) fn find_pin(&self, name: &str) -> Option<(usize, usize)> {
        let (owner, pin) = name.split_once('.')?;
        let held = || (0..self.parts.len()).filter(|&part| self.reference(part) == Some(owner) || self.unit_name(part) == owner);
        let by_number = held().find_map(|part| self.data[part].pins.iter().position(|words| words.iter().step_by(2).any(|word| word == pin)).map(|index| (part, index)));
        by_number.or_else(|| {
            let named: Vec<(usize, usize)> = held().flat_map(|part| self.data[part].pins.iter().enumerate().filter(|(_, words)| words.iter().any(|word| word == pin)).map(move |(index, _)| (part, index))).collect();
            named.first().copied().filter(|_| named.len() == 1)
        })
    }

    pub(super) fn value(&self, part: usize) -> String {
        self.data[part].value.clone()
    }

    pub(super) fn library(&self, part: usize) -> &str {
        &self.data[part].library
    }

    pub(super) fn is_crystal(&self, part: usize) -> bool {
        ["Crystal", "Resonator"].iter().any(|word| self.data[part].symbol_name.starts_with(word))
    }

    pub(super) fn makes(&self, part: usize) -> Option<usize> {
        let supplies = |part: usize| self.parts[part].nets.iter().flatten().copied().filter(|&net| self.nets[net].kind == NetKind::Supply);
        if layout::is_feeder(&self.parts[part], &self.nets) {
            return supplies(part).find(|&net| self.nets[net].driven);
        }
        if !self.library(part).starts_with("Regulator_") {
            return None;
        }
        let switched = |other: usize| self.parts[other].series && self.parts[other].nets.iter().flatten().any(|net| self.nets[*net].kind == NetKind::Signal && self.parts[part].nets.contains(&Some(*net)));
        let made: BTreeSet<usize> = supplies(part).chain((0..self.parts.len()).filter(|&other| switched(other)).flat_map(supplies)).filter(|net| !self.data[part].inputs.contains(net)).collect();
        made.first().copied().filter(|_| made.len() == 1)
    }

    pub(super) fn is_led(&self, part: usize) -> bool {
        self.parts[part].nets.len() == 2 && self.data[part].symbol_name.contains("LED")
    }

    pub(super) fn is_input(&self, part: usize) -> bool {
        let held = &self.parts[part];
        held.role == Role::Port && (self.data[part].symbol_name.contains("USB") || held.nets.iter().flatten().all(|&net| self.nets[net].kind != NetKind::Signal))
    }

    pub(super) fn is_button(&self, part: usize) -> bool {
        self.reference(part).is_some_and(|reference| natural(reference).0 == "SW")
    }

    pub(super) fn hues(&self) -> Vec<Option<Hue>> {
        self.nets.iter().zip(&self.net_data).map(|(net, held)| hue(&held.net, net.kind)).collect()
    }

    pub(super) fn net_name(&self, net: usize) -> &str {
        let name = &self.net_data[net].net;
        name.rsplit('/').next().unwrap_or(name)
    }

    pub(super) fn open_pins(&self, part: usize, shape: usize) -> Vec<(Pt, usize)> {
        let turned = &self.data[part].turned[shape];
        turned.open.iter().map(|&pin| (turned.shape.pins[pin].0, pin)).collect()
    }

    pub(super) fn move_symbol(&self, commit: &mut Commit, doc: DocId, spare: &mut Vec<Kiid>, part: usize, shape: usize, at: V2) -> Result<(), CommandError> {
        let held = &self.data[part];
        let turned = &held.turned[shape];
        if let Some((symbol, lib)) = &held.flag {
            return place_power(commit, doc, spare, at, symbol, lib, turned.symbol.transform);
        }
        let Some(id) = held.symbol else { return Ok(()) };
        let mut next = turned.symbol.clone();
        next.position = at;
        for field in &mut next.fields {
            field.text.pos += at;
        }
        commit.replace(doc, id, Item::Sch(SchItem::Symbol(next)))
    }

    pub(super) fn label_at(&self, commit: &Commit, doc: DocId, kind: LabelKind, text: &str, shape: LabelShape, spin: usize, at: V2) -> Label {
        let turner = Turner { design: commit.design(), doc };
        let mut label = turner.label(kind, text, shape, spin, at);
        label.uuid = Kiid::random();
        label
    }

    pub(super) fn put_label(&self, commit: &mut Commit, doc: DocId, spare: &mut Vec<Kiid>, mut label: Label) -> Result<(), CommandError> {
        let found = spare.iter().position(|id| commit.design().screen(doc).items.iter().any(|item| matches!(item, SchItem::Label(old) if old.uuid == *id && old.kind == label.kind && old.text.text == label.text.text)));
        match found {
            Some(index) => {
                label.uuid = spare.remove(index);
                commit.replace(doc, label.uuid, Item::Sch(SchItem::Label(label)))
            }
            None => commit.add(doc, Item::Sch(SchItem::Label(label))),
        }
    }

    pub(super) fn put_mark(&self, commit: &mut Commit, doc: DocId, spare: &mut Vec<Kiid>, net: usize, side: usize, at: V2, tint: Color) -> Result<bool, CommandError> {
        let held = &self.net_data[net];
        if let Some((symbol, lib)) = &held.power {
            let mut transform = symbol.transform;
            transform.set_orientation(crate::core::sch_create::orientation(held.angles[side], ""));
            place_power(commit, doc, spare, at, symbol, lib, transform)?;
            return Ok(true);
        }
        let mut label = self.label_at(commit, doc, held.name.kind, &held.name.text, held.name.shape, side, at);
        label.text.color = tint;
        self.put_label(commit, doc, spare, label)?;
        Ok(false)
    }

    pub(super) fn put_anchor_power(&self, commit: &mut Commit, doc: DocId, spare: &mut Vec<Kiid>, anchor: &Anchor) -> Result<(), CommandError> {
        if let Some((symbol, lib)) = &self.net_data[anchor.net].power {
            place_power(commit, doc, spare, anchor.at, symbol, lib, symbol.transform)?;
        }
        Ok(())
    }

    pub(super) fn extra_names(&self) -> Vec<(usize, Name)> {
        self.net_data.iter().enumerate().flat_map(|(net, held)| held.extra.iter().map(move |name| (net, name.clone()))).collect()
    }

    pub(super) fn moved(&self) -> impl Iterator<Item = Kiid> + '_ {
        self.data.iter().filter_map(|held| held.symbol)
    }

    pub(super) fn move_texts(&self, commit: &mut Commit, doc: DocId, from: i32) -> Result<(), CommandError> {
        let design: &Design = commit.design();
        let mut texts: Vec<(V2, Kiid)> = design.screen(doc).items.iter().filter_map(|item| match item {
            SchItem::Text(text) if self.texts.contains(&text.uuid) => Some((text.text.pos, text.uuid)),
            _ => None,
        }).collect();
        texts.sort_by_key(|(at, _)| (at.y, at.x));
        let mut y = from;
        for (at, id) in texts {
            let Some(SchItem::Text(text)) = commit.design().screen(doc).items.iter().find(|item| item.uuid() == id) else { continue };
            let bbox = text_bbox(&text.text, &text.text.text);
            let grid = |value: i32| (value + GRID - 1).div_euclid(GRID) * GRID;
            let next = V2::new(grid(20 * GRID - bbox.left().min(at.x) + at.x), grid(y + at.y - bbox.top()));
            y = next.y - at.y + bbox.bottom() + GRID;
            commit.modify(doc, id, |item| {
                if let Item::Sch(SchItem::Text(text)) = item {
                    text.text.pos = next;
                }
            })?;
        }
        Ok(())
    }
}
