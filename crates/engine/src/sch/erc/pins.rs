// Port of KiCad 10.0.8 eeschema/erc/erc.cpp (TestPinToPin) with ERC_SCH_PIN_CONTEXT of
// eeschema/erc/erc_sch_pin_context.cpp.

use std::cmp::Ordering;

use crate::sch::connectivity::items::{ItemId, ItemType};
use crate::sch::lib_symbol::{PinType, str_num_cmp};
use crate::sch::std_sort;

use super::Erc;
use super::describe::pin_type_text;
use super::item::{ErcCode, ErcItem};
use super::settings::{ErcSettings, PinError};

fn driving(kind: PinType, power_net: bool) -> bool {
    if power_net {
        kind == PinType::PowerOut
    } else {
        matches!(kind, PinType::Output | PinType::PowerOut | PinType::Passive | PinType::TriState | PinType::Bidi)
    }
}

#[derive(Clone, Copy)]
struct PinContext {
    pin: ItemId,
    sheet: usize,
}

impl Erc<'_, '_> {
    pub(super) fn test_pin_to_pin(&mut self) {
        let graph = &self.netlist.graph;
        let design = self.netlist.design;
        let mut markers = Vec::new();
        for (_, subgraphs) in graph.net_map.iter() {
            let mut pins: Vec<PinContext> = Vec::new();
            let mut has_noconnect = false;
            for &sg in subgraphs {
                let subgraph = &graph.subgraphs[sg];
                if subgraph.no_connect.is_some() {
                    has_noconnect = true;
                }
                for &id in &subgraph.items {
                    if graph.table.items[id].ty == ItemType::Pin {
                        pins.push(PinContext { pin: id, sheet: subgraph.sheet });
                    }
                }
            }
            let reference = |context: &PinContext| {
                let item = &graph.table.items[context.pin];
                design.symbol_ref(item.screen, design.symbol(item.screen, item.index), context.sheet, false)
            };
            let number = |context: &PinContext| graph.table.items[context.pin].pin.as_ref().expect("a pin item has pin data").number.clone();
            let keys: Vec<(String, String)> = pins.iter().map(|p| (reference(p), number(p))).collect();
            let mut order: Vec<usize> = (0..pins.len()).collect();
            std_sort::sort_by(&mut order, |&a, &b| {
                let ordering = str_num_cmp(&keys[a].0, &keys[b].0).then_with(|| str_num_cmp(&keys[a].1, &keys[b].1));
                ordering == Ordering::Less
            });
            let pins: Vec<PinContext> = order.into_iter().map(|i| pins[i]).collect();
            let data = |context: &PinContext| graph.table.items[context.pin].pin.as_ref().expect("a pin item has pin data");
            let kind = |context: &PinContext| data(context).electrical;

            let mut needs_driver: Option<usize> = None;
            let mut needs_driver_type = PinType::Unspecified;
            let mut pins_needing_drivers = Vec::new();
            let mut non_power_pins_needing_drivers = Vec::new();
            let mut power_in_pins_needing_drivers = Vec::new();
            let power_net = pins.iter().any(|p| kind(p) == PinType::PowerIn);
            let mut mismatches: Vec<(usize, usize, PinError)> = Vec::new();
            let mut mismatch_counts: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();

            let warnings = self.enabled(ErcCode::PinToPinWarning);
            let errors = self.enabled(ErcCode::PinToPinError);
            let mut by_type: Vec<(PinType, Vec<usize>)> = Vec::new();
            for (index, pin) in pins.iter().enumerate() {
                let pin_type = kind(pin);
                match by_type.iter_mut().find(|(known, _)| *known == pin_type) {
                    Some((_, list)) => list.push(index),
                    None => by_type.push((pin_type, vec![index])),
                }
            }
            for ref_index in 0..pins.len() {
                let ref_pin = &pins[ref_index];
                let ref_type = kind(ref_pin);
                if matches!(ref_type, PinType::Input | PinType::PowerIn) {
                    pins_needing_drivers.push(ref_index);
                    if !data(ref_pin).is_power() {
                        non_power_pins_needing_drivers.push(ref_index);
                    }
                    if ref_type == PinType::PowerIn {
                        power_in_pins_needing_drivers.push(ref_index);
                    }
                    let upgrade = match needs_driver {
                        None => true,
                        Some(current) => {
                            (!data(&pins[current]).visible && data(ref_pin).visible)
                                || (power_net != (needs_driver_type == PinType::PowerIn) && power_net == (ref_type == PinType::PowerIn))
                        }
                    };
                    if upgrade {
                        needs_driver = Some(ref_index);
                        needs_driver_type = ref_type;
                    }
                }
                if warnings || errors {
                    let mut lists: Vec<&[usize]> = by_type
                        .iter()
                        .filter(|(test_type, _)| match self.settings.pin_map_value(ref_type, *test_type) {
                            PinError::Ok => false,
                            PinError::Warning => warnings,
                            PinError::Error | PinError::Unconnected => errors,
                        })
                        .map(|(_, list)| &list[list.partition_point(|&index| index <= ref_index)..])
                        .collect();
                    loop {
                        let Some(next) = lists.iter().filter_map(|list| list.first().copied()).min() else { break };
                        for list in lists.iter_mut().filter(|list| list.first() == Some(&next)) {
                            *list = &list[1..];
                        }
                        let test_pin = &pins[next];
                        if graph.is_stacked(ref_pin.pin, test_pin.pin) && ref_pin.sheet == test_pin.sheet {
                            continue;
                        }
                        let test_type = kind(test_pin);
                        let erc = self.settings.pin_map_value(ref_type, test_type);
                        mismatches.push((ref_index, next, erc));
                        mismatch_counts.insert(ref_index, ErcSettings::pin_type_weight(ref_type));
                        mismatch_counts.insert(next, ErcSettings::pin_type_weight(test_type));
                    }
                }
            }
            let has_driver = pins.iter().any(|pin| driving(kind(pin), power_net));

            let mut descending: Vec<(usize, usize)> = mismatch_counts.into_iter().map(|(index, count)| (count, index)).collect();
            descending.sort_by_key(|&(count, _)| std::cmp::Reverse(count));
            for (_, pin_index) in descending {
                if mismatches.is_empty() {
                    break;
                }
                let pin = &pins[pin_index];
                let position = graph.table.items[pin.pin].start;
                let mut nearest: Option<(usize, PinError)> = None;
                let mut smallest = f64::INFINITY;
                mismatches.retain(|&(a, b, erc)| {
                    let other = if a == pin_index {
                        b
                    } else if b == pin_index {
                        a
                    } else {
                        return true;
                    };
                    if pin.sheet != pins[other].sheet {
                        if smallest.is_infinite() {
                            nearest = Some((other, erc));
                        }
                    } else {
                        let other_position = graph.table.items[pins[other].pin].start;
                        let distance = f64::hypot(f64::from(other_position.x - position.x), f64::from(other_position.y - position.y));
                        if smallest.is_infinite() || distance < smallest {
                            smallest = distance;
                            nearest = Some((other, erc));
                        }
                    }
                    false
                });
                if let Some((other, erc)) = nearest {
                    let other = &pins[other];
                    let code = if erc == PinError::Warning { ErcCode::PinToPinWarning } else { ErcCode::PinToPinError };
                    let message = format!("Pins of type {} and {} are connected", pin_type_text(kind(pin)), pin_type_text(kind(other)));
                    let item = ErcItem::new(code)
                        .items(Some(graph.item_ref(pin.pin)), Some(graph.item_ref(other.pin)))
                        .sheet_specific(pin.sheet)
                        .sheets(pin.sheet, Some(other.sheet))
                        .message(message);
                    markers.push((item, position, design.sheets[pin.sheet].screen));
                }
            }

            if let Some(needs) = needs_driver
                && !has_driver
                && !has_noconnect
            {
                let code = if power_net { ErcCode::PowerpinNotDriven } else { ErcCode::PinNotDriven };
                if self.settings.is_test_enabled(code) {
                    let to_mark = if self.show_all_errors {
                        if power_net && !power_in_pins_needing_drivers.is_empty() {
                            power_in_pins_needing_drivers.clone()
                        } else if !non_power_pins_needing_drivers.is_empty() {
                            non_power_pins_needing_drivers.clone()
                        } else {
                            pins_needing_drivers.clone()
                        }
                    } else {
                        match power_in_pins_needing_drivers.first() {
                            Some(&first) if power_net => vec![first],
                            _ => vec![needs],
                        }
                    };
                    for mark in to_mark {
                        let context = &pins[mark];
                        let item = ErcItem::new(code).item(graph.item_ref(context.pin)).sheet_specific(context.sheet).sheets(context.sheet, None);
                        markers.push((item, graph.table.items[context.pin].start, design.sheets[context.sheet].screen));
                    }
                }
            }
        }
        for (item, position, screen) in markers {
            self.add_marker(item, position, screen);
        }
    }
}
