use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::drc::dp_suffix::match_dp_suffix;
use crate::pcb::net_settings::NetSettings;
use crate::pcb::netlist_reader::{Component, Netlist};
use crate::pcb::pad::Pad;
use crate::sch::common::KiidPath;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin};
use crate::sch::netlist::xml::{lib_pins, unit_pin_info};
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;

use super::CommandError;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::pcb_route::RouterInputs;
use super::pcb_route_guard::Guard;
use super::sch_back_annotate_swaps::{apply_pin_swaps, symbol_has_sheet_instances};
use super::sync::schematic_netlist;

const DECLARED: &str = "Swap Pairs";
const NO_NET: [&str; 2] = ["Net-(", "unconnected-("];

pub(super) fn refuse(message: impl Into<String>) -> CommandError {
    CommandError::Refused(message.into())
}

pub(super) struct Placed<'a> {
    pub(super) screen: usize,
    pub(super) symbol: &'a Symbol,
}

pub(super) struct Chip<'a> {
    pub(super) reference: &'a str,
    pub(super) board: &'a Board,
    pub(super) component: &'a Component,
    pub(super) footprint: usize,
    pub(super) units: Vec<Placed<'a>>,
    pub(super) lib: &'a LibSymbol,
    data: &'a ConnectivityData,
}

pub(super) struct PinUse<'a> {
    pub(super) number: &'a str,
    pub(super) net: String,
    pub(super) function: String,
    alternate: bool,
    base: &'a Pin,
}

#[derive(Clone, Debug)]
pub(super) struct Move {
    pub(super) kind: &'static str,
    pub(super) names: [String; 2],
    pub(super) pins: Vec<[String; 2]>,
    pub(super) basis: &'static str,
    alternates: Vec<(String, String)>,
    functions: bool,
    pub(super) units: Option<[(usize, Kiid, i32); 2]>,
}

impl<'a> Chip<'a> {
    pub(super) fn open(design: &'a Design, netlist: &'a Netlist, reference: &'a str) -> Result<Chip<'a>, CommandError> {
        let (sch, board) = (design.loaded_schematic()?, design.loaded_board()?);
        let mut chips = netlist.components.iter().filter(|component| component.reference == reference);
        let component = chips.next().filter(|_| chips.next().is_none()).ok_or_else(|| refuse(format!("Choose one annotated chip. {reference} names none or several.")))?;
        let place = |&id: &Kiid| (0..sch.screens.len()).find_map(|screen| design.sch_symbol(DocId::Screen(screen), id).map(|symbol| Placed { screen, symbol }));
        let units: Vec<Placed> = component.kiids.iter().filter_map(place).collect();
        let first = units.first().filter(|_| units.len() == component.kiids.len()).ok_or_else(|| refuse("Cannot locate the placed chip."))?;
        let lib = design.lib_symbol(DocId::Screen(first.screen), &first.symbol.sch_symbol_library_name()).ok_or_else(|| refuse("Missing library symbol."))?;
        if units.iter().any(|unit| unit.symbol.sch_symbol_library_name() != first.symbol.sch_symbol_library_name()) {
            return Err(refuse("All placed units must use the same library symbol."));
        }
        if units.iter().any(|unit| symbol_has_sheet_instances(unit.symbol, &sch.project_name).shared) {
            return Err(refuse("Choose a chip on an unshared sheet."));
        }
        let linked = |path: &str| {
            let path = KiidPath::parse(path);
            path.0.split_last().is_some_and(|(id, sheet)| component.kiids.contains(id) && sheet == component.path.0)
        };
        let mut footprints = board.footprints.iter().enumerate().filter(|(_, footprint)| footprint.reference() == reference);
        let (footprint, placed) = footprints.next().filter(|(_, footprint)| footprints.next().is_none() && linked(&footprint.path)).ok_or_else(|| refuse("Update the board from the schematic to link the chip."))?;
        if placed.locked || board.group_locked_items().contains(&placed.uuid) {
            return Err(refuse("The chip is locked."));
        }
        Ok(Chip { reference, board, component, footprint, units, lib, data: design.open_connectivity()? })
    }

    fn pad(&self, number: &str) -> Result<(usize, &'a Pad), CommandError> {
        let mut pads = self.board.footprints[self.footprint].pads.iter().enumerate().filter(|(_, pad)| pad.number == number);
        pads.next().filter(|_| pads.next().is_none()).ok_or_else(|| refuse("Each pin needs exactly one board pad."))
    }

    pub(super) fn free(&self, number: &str) -> Result<&'a Pad, CommandError> {
        let (index, pad) = self.pad(number)?;
        let source = self.component.net(number).ok_or_else(|| refuse("Each pin needs an assigned net."))?;
        if pad.net <= 0 || self.board.net_name(pad.net) != source.net_name || pad.pin_function != source.pin_function || pad.pin_type != source.pin_type {
            return Err(refuse("Update the board first. Its pad assignments differ from the schematic."));
        }
        let item = ItemRef::Pad { footprint: self.footprint as u32, pad: index as u32 };
        let (list, entries) = (&self.data.algo.list, self.data.algo.item_entry(item));
        let touches = |&entry: &usize| !list.items[entry].valid() || list.items[entry].connected_items().iter().any(|&other| list.items[other].parent != item);
        if list.is_dirty() || entries.is_empty() || entries.iter().any(touches) {
            return Err(refuse(format!("Choose an unrouted pad. {} pad {number} may already touch copper.", self.reference)));
        }
        Ok(pad)
    }

    pub(super) fn pin<'n>(&'n self, number: &'n str) -> Result<PinUse<'n>, CommandError> {
        let [unit] = self.units.as_slice() else { return Err(refuse("Choose a single-unit chip.")) };
        if self.lib.unit_count > 1 {
            return Err(refuse("Choose a single-unit chip."));
        }
        let mut pins = unit.symbol.pins.iter().filter(|pin| pin.number == number);
        let pin = pins.next().filter(|_| pins.next().is_none()).ok_or_else(|| refuse("Each number must identify exactly one pin."))?;
        let Some(LibItem::Pin(base)) = pin.lib_pin.and_then(|index| self.lib.items.get(index)) else { return Err(refuse("Missing library pin.")) };
        let source = self.component.net(number).ok_or_else(|| refuse("Each pin needs an assigned net."))?;
        let function = if pin.alt.is_empty() { base.name.clone() } else { pin.alt.clone() };
        if function.is_empty() || function == "~" || source.pin_function != format!("{function}_{number}") || (!pin.alt.is_empty() && !base.alternates.contains_key(&pin.alt)) {
            return Err(refuse("The active pin function is missing or ambiguous."));
        }
        Ok(PinUse { number, net: source.net_name.clone(), function, alternate: !pin.alt.is_empty(), base })
    }

    fn takes(&self, pin: &PinUse, incoming: &PinUse) -> Result<(String, String), CommandError> {
        let listed = incoming.function == pin.base.name || pin.base.alternates.contains_key(&incoming.function);
        if !listed {
            return Err(refuse(format!("{} pin {} does not list {}.", self.reference, pin.number, incoming.function)));
        }
        let alternate = if incoming.function == pin.base.name { String::new() } else { incoming.function.clone() };
        Ok((pin.number.to_owned(), alternate))
    }

    pub(super) fn pins(&self, first: &str, second: &str) -> Result<Move, CommandError> {
        let (a, b) = (self.pin(first)?, self.pin(second)?);
        for pin in [&a, &b] {
            let (sign, mate, _) = match_dp_suffix(&pin.net);
            if sign != 0 && self.board.find_net_by_name(&mate).is_some() {
                return Err(refuse("Swap both sides of a differential pair together."));
            }
        }
        let alternates = vec![self.takes(&a, &b)?, self.takes(&b, &a)?];
        self.free(first)?;
        self.free(second)?;
        if a.net == b.net || a.function == b.function {
            return Err(refuse("Choose two distinct nets and functions."));
        }
        let names = [first.to_owned(), second.to_owned()];
        Ok(Move { kind: "pins", pins: vec![names.clone()], names, basis: "Each pin lists the function of the other.", alternates, functions: true, units: None })
    }

    fn declared(&self) -> Result<Vec<Vec<[String; 2]>>, CommandError> {
        let symbol = self.units[0].symbol;
        let Some(field) = symbol.field_by_name(DECLARED).map(|index| symbol.fields[index].text.text.clone()) else { return Ok(Vec::new()) };
        let wrong = || refuse(format!("The field {DECLARED} of {} cannot be read. Write the positive pin first, such as 1/2 3/4; 7/8 9/10.", self.reference));
        let mut seen = BTreeSet::new();
        let pair = |text: &str| {
            let (positive, negative) = text.split_once('/').filter(|(a, b)| !a.is_empty() && !b.is_empty() && !b.contains('/')).ok_or_else(wrong)?;
            if !seen.insert(positive.to_owned()) || !seen.insert(negative.to_owned()) {
                return Err(wrong());
            }
            Ok([positive.to_owned(), negative.to_owned()])
        };
        let words: Vec<(usize, &str)> = field.split(';').enumerate().flat_map(|(group, text)| text.split_whitespace().map(move |word| (group, word))).collect();
        let pairs = words.iter().map(|(_, word)| *word).map(pair).collect::<Result<Vec<_>, _>>()?;
        let mut groups: BTreeMap<usize, Vec<[String; 2]>> = BTreeMap::new();
        words.into_iter().zip(pairs).for_each(|((group, _), pair)| groups.entry(group).or_default().push(pair));
        Ok(groups.into_values().collect())
    }

    fn polarity(&self, pair: &[String; 2], ends: &[PinUse; 2]) -> Result<(), CommandError> {
        let named = format!("{} pins {}/{}", self.reference, pair[0], pair[1]);
        let (sign, mate, _) = match_dp_suffix(&ends[0].net);
        if sign == 0 || mate != ends[1].net {
            return Err(refuse(format!("{named} do not carry a differential pair. Their nets are {} and {}.", ends[0].net, ends[1].net)));
        }
        if sign < 0 {
            return Err(refuse(format!("Polarity: {} is the negative net. Name the pin of the positive net first.", ends[0].net)));
        }
        Ok(())
    }

    pub(super) fn pairs(&self, first: &[String; 2], second: &[String; 2]) -> Result<Move, CommandError> {
        if first.iter().chain(second).collect::<BTreeSet<_>>().len() != 4 {
            return Err(refuse("Two pairs need four different pins."));
        }
        let one = [self.pin(&first[0])?, self.pin(&first[1])?];
        let other = [self.pin(&second[0])?, self.pin(&second[1])?];
        self.polarity(first, &one)?;
        self.polarity(second, &other)?;
        let groups = self.declared()?;
        let side = |pair: &[String; 2]| {
            groups.iter().enumerate().find_map(|(group, pairs)| {
                pairs.iter().find(|held| held.contains(&pair[0]) || held.contains(&pair[1])).map(|held| (group, held == pair, held))
            })
        };
        let mut alternates = Vec::new();
        let functions = match (side(first), side(second)) {
            (Some((_, false, held)), _) | (_, Some((_, false, held))) => {
                return Err(refuse(format!("Polarity: the part declares pin {} as positive and pin {} as negative, and the nets are the other way round.", held[0], held[1])));
            }
            (Some((a, ..)), Some((b, ..))) if a == b => false,
            (Some(_), Some(_)) => return Err(refuse(format!("{} declares these pairs in different groups of {DECLARED}.", self.reference))),
            (Some(_), None) | (None, Some(_)) => return Err(refuse("Only one pair belongs to a declared swap group.")),
            (None, None) => {
                for (pair, ends) in [(first, &one), (second, &other)] {
                    if function_sign(&ends[0].function, &ends[1].function) != Some(1) {
                        return Err(refuse(format!("Polarity: {} on pin {} and {} on pin {} do not name a positive and a negative side. Declare the pairs in the field {DECLARED}.", ends[0].function, pair[0], ends[1].function, pair[1])));
                    }
                }
                for side in 0..2 {
                    alternates.push(self.takes(&one[side], &other[side])?);
                    alternates.push(self.takes(&other[side], &one[side])?);
                }
                true
            }
        };
        if !functions && one.iter().chain(&other).any(|pin| pin.alternate) {
            return Err(refuse("A declared pair has an alternate function selected. Clear it, or let both pairs list the functions."));
        }
        for number in first.iter().chain(second) {
            self.free(number)?;
        }
        let basis = if functions { "Each pair lists the functions of the other." } else { "The part declares the two pairs equal." };
        let pins = vec![[first[0].clone(), second[0].clone()], [first[1].clone(), second[1].clone()]];
        Ok(Move { kind: "pairs", names: [first.join("/"), second.join("/")], pins, basis, alternates, functions, units: None })
    }

    pub(super) fn unit_names(&self) -> Vec<String> {
        unit_pin_info(self.lib).into_iter().map(|(name, _)| name).collect()
    }

    pub(super) fn gates(&self, first: &str, second: &str) -> Result<Move, CommandError> {
        if self.lib.units_locked {
            return Err(refuse("The library symbol does not allow its units to be interchanged."));
        }
        let names = self.unit_names();
        if names.len() < 2 {
            return Err(refuse(format!("{} has one unit, so there is no gate to swap.", self.reference)));
        }
        let unit = |name: &str| (1i32..).zip(&names).find(|(_, held)| held.as_str() == name).map(|(unit, _)| unit).ok_or_else(|| refuse(format!("{} has no unit {name}. Its units are {}.", self.reference, names.join(", "))));
        let (a, b) = (unit(first)?, unit(second)?);
        if a == b {
            return Err(refuse("Choose two different units."));
        }
        let placed = |unit: i32, name: &str| {
            let mut found = self.units.iter().filter(|placed| placed.symbol.unit == unit);
            found.next().filter(|_| found.next().is_none()).ok_or_else(|| refuse(format!("Unit {name} of {} is not placed once on the schematic.", self.reference)))
        };
        let (one, other) = (placed(a, first)?, placed(b, second)?);
        if one.symbol.body_style != other.symbol.body_style || drawing(self.lib, a) != drawing(self.lib, b) {
            return Err(refuse(format!("Units {first} and {second} of {} are not equal. Their pins or drawings differ.", self.reference)));
        }
        let own = |unit: i32| lib_pins(self.lib, unit).into_iter().filter(move |pin| pin.unit == unit);
        let pins: Vec<[String; 2]> = own(a)
            .filter_map(|pin| Some([pin.number.clone(), own(b).find(|other| same_pin(pin, other))?.number.clone()]))
            .collect();
        if pins.is_empty() || pins.len() != own(a).count() || pins.len() != own(b).count()
            || pins.iter().flatten().collect::<BTreeSet<_>>().len() != 2 * pins.len()
        {
            return Err(refuse(format!("Units {first} and {second} of {} do not have the same pins.", self.reference)));
        }
        let chosen = |placed: &Placed| placed.symbol.pins.iter().any(|pin| !pin.alt.is_empty());
        if chosen(one) || chosen(other) {
            return Err(refuse("A pin of these units has an alternate function selected. Clear it first."));
        }
        for number in pins.iter().flatten() {
            self.free(number)?;
        }
        let basis = "The part declares its units interchangeable, and these two have the same pins.";
        let units = Some([(one.screen, one.symbol.uuid, b), (other.screen, other.symbol.uuid, a)]);
        Ok(Move { kind: "gates", names: [first.to_owned(), second.to_owned()], pins, basis, alternates: Vec::new(), functions: false, units })
    }

    pub(super) fn effects(&self, swap: &Move) -> Value {
        let rows: Vec<Value> = swap
            .pins
            .iter()
            .flat_map(|[a, b]| [(a, b), (b, a)])
            .filter_map(|(from, to)| {
                let net = self.component.net(from)?;
                let bare = |pin: &str| self.component.net(pin).map(|net| net.pin_function.strip_suffix(&format!("_{pin}")).unwrap_or(&net.pin_function).to_owned()).unwrap_or_default();
                Some(json!({ "net": net.net_name, "from": from, "to": to, "function": bare(from), "pin_at_to": bare(to) }))
            })
            .collect();
        json!(rows)
    }

    pub(super) fn firmware(&self, swap: &Move) -> Vec<String> {
        if swap.units.is_some() {
            return vec![format!("No firmware change. Units {} and {} of {} do the same job, and every other chip keeps its pins.", swap.names[0], swap.names[1], self.reference)];
        }
        swap.pins
            .iter()
            .flat_map(|[a, b]| [(a, b), (b, a)])
            .filter_map(|(from, to)| {
                let (here, there) = (self.pin(from).ok()?, self.pin(to).ok()?);
                Some(if swap.functions { format!("Move {} from pin {from} to pin {to}.", here.function) } else { format!("Move {} from {} (pin {from}) to {} (pin {to}).", here.net, here.function, there.function) })
            })
            .collect()
    }
}

pub(super) fn function_sign(first: &str, second: &str) -> Option<i32> {
    let (a, b): (Vec<char>, Vec<char>) = (first.chars().collect(), second.chars().collect());
    let mut differing = a.iter().zip(&b).filter(|(a, b)| a != b);
    let (one, other) = differing.next().filter(|_| a.len() == b.len() && differing.next().is_none())?;
    match (one.to_ascii_uppercase(), other.to_ascii_uppercase()) {
        ('P', 'N' | 'M') | ('+', '-') => Some(1),
        ('N' | 'M', 'P') | ('-', '+') => Some(-1),
        _ => None,
    }
}

fn same_pin(a: &Pin, b: &Pin) -> bool {
    (a.position, a.orientation, a.length, a.shape, a.kind, a.visible, a.body_style) == (b.position, b.orientation, b.length, b.shape, b.kind, b.visible, b.body_style) && a.name == b.name && a.alternates == b.alternates
}

fn drawing(lib: &LibSymbol, unit: i32) -> Vec<String> {
    let mut shapes: Vec<String> = lib
        .items
        .iter()
        .filter(|item| item.unit() == unit)
        .filter_map(|item| {
            let mut item = item.clone();
            match &mut item {
                LibItem::Shape(shape) => (shape.unit, shape.uuid) = (0, Kiid::NIL),
                LibItem::Text(text) => (text.unit, text.uuid) = (0, Kiid::NIL),
                LibItem::TextBox(text) => (text.unit, text.uuid) = (0, Kiid::NIL),
                LibItem::Pin(_) => return None,
            }
            Some(format!("{item:?}"))
        })
        .collect();
    shapes.sort();
    shapes
}

fn generated(name: &str) -> bool {
    NO_NET.iter().any(|start| name.starts_with(start))
}

fn prove(before: &Netlist, after: &Netlist, reference: &str, swap: &Move) -> Result<BTreeMap<String, String>, CommandError> {
    let changed = || refuse("Swap would change other connections, generated net names or pin types.");
    let now: BTreeMap<&String, &String> = swap.pins.iter().flat_map(|[a, b]| [(a, b), (b, a)]).collect();
    let mut renamed: BTreeMap<String, String> = BTreeMap::new();
    if before.components.len() != after.components.len() {
        return Err(refuse("Swap changed the component list."));
    }
    for held in &before.components {
        let next = after.component_by_reference(&held.reference).ok_or_else(|| refuse("Swap changed the component list."))?;
        if next.nets.len() != held.nets.len() {
            return Err(changed());
        }
        for net in &held.nets {
            let to = now.get(&net.pin_name).filter(|_| held.reference == reference).map_or(&net.pin_name, |to| *to);
            let found = next.net(to).ok_or_else(changed)?;
            let stays = held.net(to).ok_or_else(changed)?;
            let (function, kind) = match net.pin_function.strip_suffix(&format!("_{}", net.pin_name)).filter(|_| swap.functions && to != &net.pin_name) {
                Some(function) => (format!("{function}_{to}"), &net.pin_type),
                None => (stays.pin_function.clone(), &stays.pin_type),
            };
            if found.pin_function != function || &found.pin_type != kind || renamed.entry(net.net_name.clone()).or_insert_with(|| found.net_name.clone()) != &found.net_name {
                return Err(changed());
            }
        }
    }
    renamed.retain(|old, new| old != new);
    if renamed.iter().any(|(old, new)| !generated(old) || !generated(new)) {
        return Err(changed());
    }
    Ok(renamed)
}

fn renamed_nets(commit: &Commit, board: &Board, renamed: &BTreeMap<String, String>) -> Result<Vec<String>, CommandError> {
    let settings = NetSettings::load(commit.project().map(|project| &project.file), &board.legacy);
    if let Some((old, _)) = renamed.iter().find(|(old, new)| settings.effective_net_class(old).name() != settings.effective_net_class(new).name()) {
        return Err(refuse(format!("The swap renames {old}, and the new name would take another net class. Give the net a label first.")));
    }
    let nets: Vec<String> = board.nets.iter().map(|net| renamed.get(net).unwrap_or(net).clone()).collect();
    if nets.iter().filter(|net| !net.is_empty()).collect::<BTreeSet<_>>().len() != nets.iter().filter(|net| !net.is_empty()).count() {
        return Err(refuse("The swap would give two nets of the board one name."));
    }
    Ok(nets)
}

pub(super) fn apply(commit: &mut Commit, reference: &str, swap: &Move) -> Result<(), CommandError> {
    let design = commit.design();
    let before = schematic_netlist(design, commit.project())?;
    let chip = Chip::open(design, &before, reference)?;
    let footprint = &chip.board.footprints[chip.footprint];
    let id = footprint.uuid;
    let pads = swap.pins.iter().map(|[a, b]| Ok([chip.pad(a)?.0, chip.pad(b)?.0])).collect::<Result<Vec<_>, CommandError>>()?;
    let (screen, symbol) = (chip.units[0].screen, chip.units[0].symbol.uuid);
    let job = commit.run_job_arc();
    let inputs = RouterInputs::of(design, commit.project(), None, None);
    let guard = Guard::new(inputs.board_file(), &inputs, chip.board, &job).ok_or_else(|| refuse("Could not check the original board."))?;
    if let Some(units) = swap.units {
        for (screen, id, unit) in units {
            commit.modify(DocId::Screen(screen), id, |slot| {
                if let Item::Sch(SchItem::Symbol(symbol)) = slot {
                    symbol.unit = unit;
                    symbol.instances.iter_mut().for_each(|instance| instance.unit = unit);
                }
            })?;
        }
    } else {
        let pairs: Vec<(String, String)> = swap.pins.iter().map(|[a, b]| (a.clone(), b.clone())).collect();
        apply_pin_swaps(commit, screen, symbol, &pairs)?;
        commit.modify(DocId::Screen(screen), symbol, |slot| {
            if let Item::Sch(SchItem::Symbol(symbol)) = slot {
                for pin in &mut symbol.pins {
                    if let Some((_, alternate)) = swap.alternates.iter().find(|(number, _)| number == &pin.number) {
                        pin.alt.clone_from(alternate);
                    }
                }
            }
        })?;
    }
    let after = schematic_netlist(commit.design(), commit.project())?;
    let renamed = prove(&before, &after, reference, swap)?;
    let updated = after.component_by_reference(reference).ok_or_else(|| refuse("Cannot verify swapped chip."))?;
    if !renamed.is_empty() {
        let nets = renamed_nets(commit, commit.design().pcb(), &renamed)?;
        commit.set_nets(nets);
    }
    let link = updated.footprint_path().as_string();
    super::pcb_delete::modify_footprint(commit, id, |footprint| {
        for [a, b] in &pads {
            let (one, other) = (footprint.pads[*a].net, footprint.pads[*b].net);
            (footprint.pads[*a].net, footprint.pads[*b].net) = (other, one);
        }
        for pad in pads.iter().flatten() {
            let pad = &mut footprint.pads[*pad];
            if let Some(net) = updated.net(&pad.number) {
                pad.pin_function.clone_from(&net.pin_function);
                pad.pin_type.clone_from(&net.pin_type);
            }
        }
        if swap.units.is_some() {
            footprint.path = link;
        }
    })?;
    if !guard.harms(commit.design().pcb(), &job).is_some_and(|harms| harms.is_empty()) {
        return Err(refuse("The swap could break a connection or violate a board rule after the copper areas refill."));
    }
    Ok(())
}
