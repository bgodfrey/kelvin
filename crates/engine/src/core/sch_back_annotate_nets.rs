// Port of KiCad 10.0.8 eeschema/tools/backannotate.cpp (processNetNameChange, orientLabel, addConnections).

use std::collections::BTreeSet;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::font::strings::escape_html;
use crate::sch::annotate::Reference;
use crate::sch::connectivity::design::Design as Resolver;
use crate::sch::connectivity::graph::{ConnectionGraph, Priority};
use crate::sch::connectivity::items::{ItemId, ItemType};
use crate::sch::hierarchy::Schematic;
use crate::sch::screen::SchItem;
use crate::sch::label::{rotate_ccw, set_spin_style, Label, LabelKind, SpinStyle};
use crate::sch::transform::{spin_mirror_x, spin_mirror_y};
use crate::sch::lib_symbol::{LibItem, PinOrientation};
use crate::sch::symbol::{Symbol, SYM_MIRROR_X, SYM_MIRROR_Y, SYM_ORIENT_0, SYM_ORIENT_180, SYM_ORIENT_270, SYM_ORIENT_90};

use super::sch_back_annotate::{Reporter, Severity};

pub(super) enum NetEdit {
    LabelText { screen: usize, id: Kiid, text: String },
    SheetPinText { screen: usize, sheet: Kiid, pin: usize, text: String },
    SymbolValue { screen: usize, id: Kiid, text: String },
    AddLabel { screen: usize, label: Label },
}

pub(super) struct PinNet {
    pub name: String,
    pub id: ItemId,
    pub sheet: usize,
}

pub(super) enum Lookup {
    Missing,
    Unconnected,
    Net(PinNet),
}

pub(super) struct Nets<'a> {
    pub graph: ConnectionGraph<'a>,
    pub schematic: &'a Schematic,
    pub resolver: &'a Resolver<'a>,
    pub text_size: i32,
}

const ORIENTATIONS: [(i32, u32, bool, bool); 12] = [
    (SYM_ORIENT_0, 0, false, false),
    (SYM_ORIENT_90, 1, false, false),
    (SYM_ORIENT_180, 2, false, false),
    (SYM_ORIENT_270, 3, false, false),
    (SYM_MIRROR_X + SYM_ORIENT_0, 0, true, false),
    (SYM_MIRROR_X + SYM_ORIENT_90, 1, true, false),
    (SYM_MIRROR_Y, 0, false, true),
    (SYM_MIRROR_X + SYM_ORIENT_270, 3, true, false),
    (SYM_MIRROR_Y + SYM_ORIENT_0, 0, false, true),
    (SYM_MIRROR_Y + SYM_ORIENT_90, 1, false, true),
    (SYM_MIRROR_Y + SYM_ORIENT_180, 2, false, true),
    (SYM_MIRROR_Y + SYM_ORIENT_270, 3, false, true),
];

fn orient_label(orientation: PinOrientation, symbol_orientation: i32) -> SpinStyle {
    let mut spin = match orientation {
        PinOrientation::Right => SpinStyle::Left,
        PinOrientation::Up => SpinStyle::Bottom,
        PinOrientation::Down => SpinStyle::Up,
        PinOrientation::Left => SpinStyle::Right,
    };
    let (_, rotations, mirrored_x, mirrored_y) = ORIENTATIONS.iter().copied().find(|entry| entry.0 == symbol_orientation).unwrap_or(ORIENTATIONS[0]);
    for _ in 0..rotations {
        spin = rotate_ccw(spin);
    }
    if mirrored_x {
        spin = spin_mirror_x(spin);
    }
    if mirrored_y {
        spin = spin_mirror_y(spin);
    }
    spin
}

impl Nets<'_> {
    fn add_connections(&self, item: ItemId, sheet: usize, connected: &mut BTreeSet<ItemId>) {
        if connected.insert(item) {
            for &next in self.graph.connected_items(item, sheet) {
                self.add_connections(next, sheet, connected);
            }
        }
    }

    pub(super) fn pin_net(&self, symbol: &Symbol, reference: &Reference, number: &str) -> Lookup {
        let found = self.schematic.hierarchy.iter().position(|path| path.path == reference.sheet_path).zip(
            self.schematic.screens[reference.screen].screen.items.iter().position(|item| matches!(item, SchItem::Symbol(found) if found.uuid == symbol.uuid)),
        );
        let Some((sheet, index)) = found else { return Lookup::Unconnected };
        let Some(first) = self.graph.table.first[reference.screen][index] else { return Lookup::Unconnected };
        let unit = self.resolver.unit_selection(symbol, sheet);
        let sub = (0..symbol.pins.len()).find(|&sub| {
            let item = self.graph.item(first + sub);
            let pin_unit = item.pin.as_ref().map_or(0, |pin| pin.unit);
            symbol.pins[sub].number == number && !(unit != 0 && pin_unit != 0 && pin_unit != unit)
        });
        let Some(sub) = sub else {
            return if symbol.pins.iter().any(|pin| pin.number == number) { Lookup::Unconnected } else { Lookup::Missing };
        };
        let id = first + sub;
        match self.graph.connection(id, sheet) {
            Some(connection) => Lookup::Net(PinNet { name: self.graph.conns.name(connection, true).to_string(), id, sheet }),
            None => Lookup::Unconnected,
        }
    }

    fn pin_orientation(&self, driver: ItemId) -> PinOrientation {
        let item = self.graph.item(driver);
        let symbol = self.resolver.symbol(item.screen, item.index);
        let lib_pin = item
            .pin
            .as_ref()
            .and_then(|pin| pin.lib_pin_index)
            .and_then(|index| self.resolver.lib_symbol(item.screen, symbol).and_then(|lib| lib.items.get(index)));
        match lib_pin {
            Some(LibItem::Pin(pin)) => pin.orientation,
            _ => PinOrientation::Right,
        }
    }

    fn text_edit(&self, driver: ItemId, text: &str) -> NetEdit {
        let item = self.graph.item(driver);
        let screen = &self.schematic.screens[item.screen].screen;
        match item.ty {
            ItemType::SheetPin => NetEdit::SheetPinText { screen: item.screen, sheet: screen.items[item.index].uuid(), pin: item.sub, text: text.to_string() },
            ItemType::Pin => NetEdit::SymbolValue { screen: item.screen, id: self.resolver.symbol(item.screen, item.index).uuid, text: text.to_string() },
            _ => NetEdit::LabelText { screen: item.screen, id: screen.items[item.index].uuid(), text: text.to_string() },
        }
    }

    pub(super) fn net_name_change(&self, edits: &mut Vec<NetEdit>, reporter: &mut Reporter, described: &str, shown_number: &str, net: &PinNet, new_name: &str) -> usize {
        let shown_number = escape_html(shown_number);
        let mut connected = BTreeSet::new();
        self.add_connections(net.id, net.sheet, &mut connected);
        let mut driver = None;
        let mut driver_priority = Priority::None;
        for &item in &connected {
            let priority = self.graph.driver_priority(Some(item));
            if priority > driver_priority {
                driver = Some(item);
                driver_priority = priority;
            }
        }
        let Some(driver) = driver else { return 0 };
        let change = format!("Change {described} pin {shown_number} net label from '{}' to '{}'.", escape_html(&net.name), escape_html(new_name));
        match self.graph.item(driver).ty {
            ItemType::Label(LabelKind::Directive) => 0,
            ItemType::Label(_) | ItemType::SheetPin => {
                edits.push(self.text_edit(driver, new_name));
                reporter.head.push((Severity::Action, change));
                1
            }
            ItemType::Pin => {
                let item = self.graph.item(driver);
                if item.pin.as_ref().is_some_and(|pin| pin.is_power()) {
                    reporter.head.push((
                        Severity::Error,
                        format!("Net {} cannot be changed to {} because it is driven by a power pin.", escape_html(&net.name), escape_html(new_name)),
                    ));
                    return 0;
                }
                let resolved = self
                    .graph
                    .subgraph_for_item(net.id)
                    .and_then(|sg| self.graph.subgraphs[sg].driver)
                    .filter(|&found| self.graph.driver_priority(Some(found)) >= Priority::LocalLabel);
                if let Some(resolved) = resolved {
                    edits.push(self.text_edit(resolved, new_name));
                    reporter.head.push((Severity::Action, change));
                    return 1;
                }
                reporter.head.push((Severity::Action, format!("Add label '{}' to {described} pin {shown_number} net.", escape_html(new_name))));
                let mut label = Label::new(LabelKind::Local);
                label.text.text = new_name.to_string();
                label.text.pos = item.start;
                label.text.size = V2::new(self.text_size, self.text_size);
                let spin = orient_label(self.pin_orientation(driver), self.resolver.symbol(item.screen, item.index).transform.orientation());
                set_spin_style(&mut label.text, spin, false);
                edits.push(NetEdit::AddLabel { screen: item.screen, label });
                1
            }
            _ => 0,
        }
    }
}
