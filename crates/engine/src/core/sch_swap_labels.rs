// Port of KiCad 10.0.8 eeschema/tools/sch_edit_tool.cpp (findSingleNetLabelForPin, SwapPinLabels, SwapUnitLabels)
// and eeschema/tools/sch_tool_utils.cpp (GetSameSymbolMultiUnitSelection).

use crate::kiid::Kiid;
use crate::sch::connectivity::design::Design as Resolver;
use crate::sch::connectivity::graph::ConnectionGraph;
use crate::sch::connectivity::items::{ItemId, ItemType, symbol_pins};
use crate::sch::label::LabelKind;
use crate::sch::screen::SchItem;
use crate::sch::std_sort;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::sch_connection::recalculate;
use super::CommandError;

pub(super) const PIN_SWAP_LABELS: CommandDef = CommandDef {
    name: "pin.swap_labels",
    effects: &[],
    title: "Swap pin labels",
    description: "Swaps the texts of the net labels attached to symbol pins, as KiCad's Swap Pin Labels command does: \
                  in the given order, each pin's label takes the text of the next pin's label, and the last pin's \
                  label takes the first one's. Each pin must have exactly one net label on its connection and no \
                  other pin there.",
    args: &[ArgDef::new("pins", ArgKind::Ids, "The symbol pins, at least two, in selection order, on one sheet.").required()],
    kicad_actions: &["eeschema.InteractiveEdit.swapPinLabels"],
    run: pin_swap_labels,
};

pub(super) const SYMBOL_SWAP_UNIT_LABELS: CommandDef = CommandDef {
    name: "symbol.swap_unit_labels",
    effects: &[],
    title: "Swap unit labels",
    description: "Swaps the net labels of whole units of one multi-unit symbol, as KiCad's Swap Unit Labels command \
                  does. The labels of each unit are paired by pin position (X, then Y); for each pin position, each \
                  unit takes the label text of the unit before it in the given order, and the first unit takes the \
                  last one's. The units must share the reference, the library symbol, and the pin count, and each of \
                  their pins must have exactly one net label on its connection and no other pin there.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "The units, at least two, in selection order, on one sheet.").required()],
    kicad_actions: &["eeschema.InteractiveEdit.swapUnitLabels"],
    run: symbol_swap_unit_labels,
};

const SINGLE_LABEL: &str = "Each selected pin must have exactly one attached net label and no other pin connections.";

fn single_net_label(graph: &ConnectionGraph, pin: ItemId, sheet: usize) -> Option<ItemId> {
    let sg = graph.subgraph_for_item(pin)?;
    let mut pin_count = 0;
    let mut label = None;
    for &item in &graph.subgraphs[sg].items {
        match graph.item(item).ty {
            ItemType::Pin => pin_count += 1,
            ItemType::Label(LabelKind::Local | LabelKind::Global | LabelKind::Hierarchical) => {
                if graph.connection(item, sheet).is_some_and(|conn| graph.conns.is_net(conn)) {
                    if label.is_some() {
                        return None;
                    }
                    label = Some(item);
                }
            }
            _ => {}
        }
    }
    if pin_count != 1 {
        return None;
    }
    label
}

fn current_sheet(design: &Design, doc: DocId) -> Result<(usize, usize), CommandError> {
    let DocId::Screen(screen) = doc else {
        return Err(CommandError::bad_argument("ids", "the items are not on a schematic sheet"));
    };
    let sheet = design.schematic().hierarchy.iter().position(|path| path.screen == screen);
    let sheet = sheet.ok_or_else(|| CommandError::Refused("the sheet is on no sheet path".to_string()))?;
    Ok((screen, sheet))
}

fn one_screen(found: &mut Option<DocId>, doc: DocId) -> Result<(), CommandError> {
    if found.is_some_and(|found| found != doc) {
        return Err(CommandError::bad_argument("ids", "the items are on more than one sheet"));
    }
    *found = Some(doc);
    Ok(())
}

fn set_texts(commit: &mut Commit, doc: DocId, texts: Vec<(Kiid, String)>) -> Result<(), CommandError> {
    for (id, text) in texts {
        commit.modify(doc, id, |slot| {
            if let Item::Sch(SchItem::Label(label)) = slot {
                label.text.text = text;
            }
        })?;
    }
    Ok(())
}

fn label_id(graph: &ConnectionGraph, design: &Design, doc: DocId, label: ItemId) -> Kiid {
    design.screen(doc).items[graph.item(label).index].uuid()
}

fn label_text(graph: &ConnectionGraph, label: ItemId) -> String {
    graph.item(label).text.clone()
}

fn pin_swap_labels(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let design = commit.design();
    let mut doc = None;
    let mut pins = Vec::new();
    for &id in args.ids("pins") {
        let found = design.documents().into_iter().filter(|doc| matches!(doc, DocId::Screen(_))).find_map(|candidate| {
            design.screen(candidate).items.iter().enumerate().find_map(|(index, item)| match item {
                SchItem::Symbol(symbol) => symbol.pins.iter().position(|pin| pin.uuid == id).map(|pin| (candidate, index, pin)),
                _ => None,
            })
        });
        let (found_doc, index, pin) = found.ok_or(CommandError::UnknownItem(id))?;
        one_screen(&mut doc, found_doc)?;
        pins.push((index, pin));
    }
    if pins.len() < 2 {
        return Err(CommandError::bad_argument("pins", "at least two pins are needed"));
    }
    let doc = doc.expect("two pins were found");
    let (screen, sheet) = current_sheet(design, doc)?;
    let resolver = Resolver::new(design.schematic(), Vec::new(), design.text_vars.clone());
    let graph = recalculate(design, &resolver);
    let mut labels = Vec::new();
    for (index, pin) in pins {
        let id = graph.table.first[screen][index].map(|first| first + pin);
        let label = id.and_then(|id| single_net_label(&graph, id, sheet)).ok_or_else(|| CommandError::Refused(SINGLE_LABEL.to_string()))?;
        labels.push(label);
    }
    let mut texts: Vec<String> = labels.iter().map(|&label| label_text(&graph, label)).collect();
    for i in 0..labels.len() - 1 {
        texts.swap(i, i + 1);
    }
    let changes = labels.iter().map(|&label| label_id(&graph, design, doc, label)).zip(texts).collect();
    set_texts(commit, doc, changes)
}

fn same_symbol_units(design: &Design, resolver: &Resolver, graph: &ConnectionGraph, screen: usize, sheet: usize, indices: &[usize]) -> Result<Vec<Vec<ItemId>>, CommandError> {
    let refused = || CommandError::Refused("the selection is not two or more units of one multi-unit symbol".to_string());
    let items = &design.schematic().screens[screen].screen.items;
    let mut root = None;
    let mut units = Vec::new();
    for &index in indices {
        let SchItem::Symbol(symbol) = &items[index] else { return Err(refused()) };
        if resolver.lib_symbol(screen, symbol).is_none_or(|lib| lib.unit_count < 2) {
            return Err(refused());
        }
        let pins = symbol_pins(&graph.table, resolver, screen, index, symbol, sheet);
        let key = (resolver.symbol_ref(screen, symbol, sheet, false), symbol.lib_id.clone(), pins.len());
        match &root {
            None => root = Some(key),
            Some(root) if *root != key => return Err(refused()),
            Some(_) => {}
        }
        units.push(pins);
    }
    Ok(units)
}

fn symbol_swap_unit_labels(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let design = commit.design();
    let mut doc = None;
    let mut indices = Vec::new();
    for &id in args.ids("ids") {
        let found = commit.find(id)?;
        one_screen(&mut doc, found)?;
        if !matches!(found, DocId::Screen(_)) {
            return Err(CommandError::argument("ids", format!("{id} is not a schematic symbol")));
        }
        let index = design.screen(found).items.iter().position(|item| item.uuid() == id).ok_or(CommandError::UnknownItem(id))?;
        if !indices.contains(&index) {
            indices.push(index);
        }
    }
    let doc = doc.ok_or_else(|| CommandError::bad_argument("ids", "no item is given"))?;
    let (screen, sheet) = current_sheet(design, doc)?;
    let resolver = Resolver::new(design.schematic(), Vec::new(), design.text_vars.clone());
    let graph = recalculate(design, &resolver);
    let units = same_symbol_units(design, &resolver, &graph, screen, sheet, &indices)?;
    if units.len() < 2 {
        return Err(CommandError::Refused("the selection is not two or more units of one multi-unit symbol".to_string()));
    }
    let mut label_vectors: Vec<Vec<ItemId>> = Vec::new();
    for pins in units {
        let mut by_pos = Vec::new();
        for pin in pins {
            let label = single_net_label(&graph, pin, sheet).ok_or_else(|| {
                CommandError::Refused("Each pin of selected units must have exactly one attached net label and no other pin connections.".to_string())
            })?;
            by_pos.push((graph.item(pin).position(), label));
        }
        std_sort::sort_by(&mut by_pos, |a, b| if a.0.x != b.0.x { a.0.x < b.0.x } else { a.0.y < b.0.y });
        label_vectors.push(by_pos.into_iter().map(|(_, label)| label).collect());
    }
    let mut texts: Vec<Vec<String>> = label_vectors.iter().map(|labels| labels.iter().map(|&label| label_text(&graph, label)).collect()).collect();
    for pin in 0..label_vectors[0].len() {
        let mut carry = texts.last().expect("two units")[pin].clone();
        for unit in texts.iter_mut() {
            carry = std::mem::replace(&mut unit[pin], carry);
        }
    }
    let changes = label_vectors
        .iter()
        .flatten()
        .map(|&label| label_id(&graph, design, doc, label))
        .zip(texts.into_iter().flatten())
        .collect();
    set_texts(commit, doc, changes)
}
