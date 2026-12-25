// Port of KiCad 10.0.8 eeschema/tools/backannotate.cpp (BACK_ANNOTATE), eeschema/dialogs/dialog_update_from_pcb.cpp and pcbnew/cross-probing.cpp
// (MAIL_PCB_GET_NETLIST, as data instead of the netlist text that crosses between the two programs of KiCad).

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use serde_json::{json, Value};

use crate::kiid::Kiid;
use crate::sch::connectivity::design::Design as Resolver;
use crate::pcb::board::Board;
use crate::font::strings::escape_html;
use crate::pcb::drc::engine::describe_ref;
use crate::pcb::footprint::{FP_BOARD_ONLY, FP_DNP, FP_EXCLUDE_FROM_BOM, FP_EXCLUDE_FROM_POS_FILES};
use crate::sch::annotate::{self, MultiUnitMap, Reference, SymbolFilter};
use crate::sch::common::KiidPath;
use crate::sch::field::{Field, FieldId};
use crate::sch::hierarchy::Schematic;
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;

use super::sch_item::placed_symbol;
use super::args::{ArgDef, ArgKind, Args, set_if_given};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::sch_annotate::update_all_screen_references;
use super::sch_back_annotate_nets::{Lookup, NetEdit, Nets};
use super::sch_back_annotate_swaps::{UnitSwap, apply_pin_swaps, plan_pin_swaps, plan_unit_swaps};
use super::sch_connection::recalculate;
use super::CommandError;

pub(super) const UPDATE_FROM_BOARD: CommandDef = CommandDef {
    name: "schematic.update_from_board",
    effects: &[],
    title: "Update schematic from PCB",
    description: "Back-annotates the schematic from the board, as the Update Schematic from PCB dialog of KiCad does with the Update Schematic \
                  button: each footprint is matched to its symbol by the unique id of the symbol, or by reference designator with \
                  relink_footprints, and the symbol takes the reference designator, the footprint assignment, the value, the fabrication \
                  attributes (do not populate, exclude from bill of materials, exclude from position files) and the other fields of its \
                  footprint; fields the footprint does not have are deleted from the symbol. With net_names the label, hierarchical label, or sheet pin that drives the net of a pin takes the net name of the pad, or a new label is added at the driving pin. With relink_footprints the reference designators \
                  are not updated. The output holds the count of changes and the report rows of the dialog (heads before tails), each with \
                  its severity (info, action, warning, error). With dry_run the design does not change. With net_names and prefer_unit_swaps, \
                  symbols that are the units of one footprint swap their units where the pad nets of the footprint show a gate swap, and \
                  they take no other change; with prefer_pin_swaps two pins of a symbol swap their place in the library symbol where the pad \
                  nets of the footprint show a pin swap, when the preference allow_unconstrained_pin_swaps is on and the symbol is not shared.",
    args: &[
        ArgDef::new("relink_footprints", ArgKind::Bool, "Match footprints to symbols by reference designator instead of by the unique id of the symbol.").default("false"),
        ArgDef::new("footprints", ArgKind::Bool, "Update footprint assignments.").default("true"),
        ArgDef::new("values", ArgKind::Bool, "Update values.").default("true"),
        ArgDef::new("references", ArgKind::Bool, "Update reference designators; off whenever relink_footprints is on.").default("true"),
        ArgDef::new("net_names", ArgKind::Bool, "Update the net labels to the net names of the pads.").default("true"),
        ArgDef::new("attributes", ArgKind::Bool, "Update the fabrication attributes.").default("true"),
        ArgDef::new("other_fields", ArgKind::Bool, "Copy footprint fields other than Reference and Value onto symbols (add or change), and delete symbol user fields that the footprint lacks.").default("true"),
        ArgDef::new("prefer_unit_swaps", ArgKind::Bool, "With net_names: when the footprint swapped gates, swap the units of the symbols instead of changing net labels.").default("true"),
        ArgDef::new("prefer_pin_swaps", ArgKind::Bool, "With net_names: when the footprint swapped pad nets, swap the pins of the symbol instead of changing net labels.").default("true"),
        ArgDef::new(
            "allow_unconstrained_pin_swaps",
            ArgKind::Bool,
            "The schematic preference of that name: without it a pin swap is reported and not made.",
        )
        .default("false"),
        ArgDef::new("dry_run", ArgKind::Bool, "Report what the update would do and change nothing.").default("false"),
    ],
    kicad_actions: &["common.Control.updateSchematicFromPCB"],
    run: update_from_board,
};

#[derive(Debug)]
pub(super) struct PcbFootprint {
    pub(super) order: usize,
    reference: String,
    footprint: String,
    value: String,
    dnp: bool,
    exclude_from_bom: bool,
    exclude_from_pos_files: bool,
    fields: BTreeMap<String, String>,
    pub(super) pin_map: BTreeMap<String, String>,
}

#[derive(Clone, Copy)]
pub(super) enum Severity {
    Info,
    Action,
    Warning,
    Error,
}

impl Severity {
    fn name(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Action => "action",
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }
}

#[derive(Default)]
pub(super) struct Reporter {
    pub(super) head: Vec<(Severity, String)>,
    pub(super) tail: Vec<(Severity, String)>,
}

impl Reporter {
    fn rows(self) -> Vec<Value> {
        self.head.into_iter().chain(self.tail).map(|(severity, message)| json!({ "severity": severity.name(), "message": message })).collect()
    }
}

struct Options {
    match_by_reference: bool,
    footprints: bool,
    values: bool,
    references: bool,
    net_names: bool,
    attributes: bool,
    other_fields: bool,
    prefer_unit_swaps: bool,
    prefer_pin_swaps: bool,
    allow_pin_swaps: bool,
    dry_run: bool,
}

fn full_path(reference: &Reference) -> String {
    let mut path = String::from("/");
    for step in reference.sheet_path.0.iter().skip(1) {
        path.push_str(&step.to_string());
        path.push('/');
    }
    path.push_str(&reference.symbol.to_string());
    path
}

fn pcb_footprints(board: &Board, match_by_reference: bool, reporter: &mut Reporter) -> BTreeMap<String, Rc<PcbFootprint>> {
    let mut found: BTreeMap<String, Rc<PcbFootprint>> = BTreeMap::new();
    for (order, footprint) in board.footprints.iter().enumerate() {
        if footprint.attributes & FP_BOARD_ONLY != 0 {
            continue;
        }
        let reference = footprint.reference().to_string();
        let path = if match_by_reference { reference.clone() } else { footprint.path.clone() };
        if path.is_empty() {
            reporter.head.push((Severity::Warning, format!("Footprint '{}' has no assigned symbol.", describe_ref(&reference))));
            continue;
        }
        let fields = footprint.fields.iter().map(|field| (if field.is_mandatory() { field.name() } else { field.name.clone() }, field.text.base.text.clone())).collect();
        let data = PcbFootprint {
            order,
            reference: reference.clone(),
            footprint: footprint.fpid.format(),
            value: footprint.value().to_string(),
            dnp: footprint.attributes & FP_DNP != 0,
            exclude_from_bom: footprint.attributes & FP_EXCLUDE_FROM_BOM != 0,
            exclude_from_pos_files: footprint.attributes & FP_EXCLUDE_FROM_POS_FILES != 0,
            fields,
            pin_map: footprint
                .pads
                .iter()
                .filter_map(|pad| {
                    let name = board.net_name(pad.net);
                    let short = name.rsplit('/').next().unwrap_or(name);
                    (!short.is_empty()).then(|| (pad.number.clone(), short.to_string()))
                })
                .collect(),
        };
        match found.get(&path) {
            Some(existing) => reporter.head.push((
                Severity::Error,
                format!("Footprints '{}' and '{}' linked to same symbol.", describe_ref(&existing.reference), describe_ref(&reference)),
            )),
            None => {
                found.insert(path, Rc::new(data));
            }
        }
    }
    found
}

pub(super) fn symbol_of<'a>(schematic: &'a Schematic, reference: &Reference) -> Option<&'a Symbol> {
    placed_symbol(&schematic.screens[reference.screen].screen, reference.symbol)
}

fn find_ref(list: &[Reference], match_by_reference: bool, path: &str) -> Option<usize> {
    list.iter().position(|reference| if match_by_reference { reference.reference == path } else { full_path(reference) == path })
}

fn change_list(
    pcb: &BTreeMap<String, Rc<PcbFootprint>>,
    refs: &[Reference],
    multi_unit: &MultiUnitMap,
    match_by_reference: bool,
    reporter: &mut Reporter,
) -> Vec<(Reference, Rc<PcbFootprint>)> {
    let mut changes = Vec::new();
    for (path, data) in pcb {
        if let Some(units) = multi_unit.values().find(|units| find_ref(units, match_by_reference, path).is_some()) {
            changes.extend(units.iter().map(|unit| (unit.clone(), data.clone())));
            continue;
        }
        match find_ref(refs, match_by_reference, path) {
            Some(index) => changes.push((refs[index].clone(), data.clone())),
            None => reporter.tail.push((Severity::Error, format!("Cannot find symbol for footprint '{}'.", describe_ref(&data.reference)))),
        }
    }
    changes
}

fn sort_by_time_stamp(a: &Reference, b: &Reference) -> std::cmp::Ordering {
    a.sheet_path.cmp(&b.sheet_path).then_with(|| a.symbol.cmp(&b.symbol))
}

fn check_for_unused_symbols(
    schematic: &Schematic,
    refs: &mut [Reference],
    changes: &mut [(Reference, Rc<PcbFootprint>)],
    annotated: bool,
    reporter: &mut Reporter,
) {
    refs.sort_by(sort_by_time_stamp);
    changes.sort_by(|a, b| sort_by_time_stamp(&a.0, &b.0));
    let mut index = 0;
    for (item, _) in changes.iter() {
        while index < refs.len() && refs[index].sheet_path != item.sheet_path {
            if symbol_of(schematic, &refs[index]).is_some_and(|symbol| symbol.excluded_from_board) {
                reporter.tail.push((
                    Severity::Warning,
                    format!(
                        "Footprint '{}' is not present on PCB. Corresponding symbols in schematic must be manually deleted (if desired).",
                        describe_ref(&refs[index].reference)
                    ),
                ));
            }
            index += 1;
        }
        index += 1;
    }
    if !annotated {
        reporter.tail.push((Severity::Error, "Footprint re-linking canceled by user.".to_string()));
    }
}

fn has_text_vars(text: &str) -> bool {
    text.contains("${")
}

fn field_text(symbol: &Symbol, id: FieldId) -> &str {
    symbol.fields.iter().find(|field| field.id == id).map_or("", |field| field.text.text.as_str())
}

struct SymbolChanges {
    screen: usize,
    id: Kiid,
    sheet_path: KiidPath,
    reference: Option<String>,
    footprint: Option<String>,
    value: Option<String>,
    dnp: Option<bool>,
    exclude_from_bom: Option<bool>,
    exclude_from_pos_files: Option<bool>,
    field_texts: Vec<(String, String)>,
    new_fields: Vec<(String, String)>,
    deleted_fields: Vec<String>,
    net_edits: Vec<NetEdit>,
    pin_swaps: Vec<(String, String)>,
}

fn bool_text(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

fn plan_changes(
    schematic: &Schematic,
    changes: &[(Reference, Rc<PcbFootprint>)],
    options: &Options,
    nets: Option<&Nets>,
    skipped: &BTreeSet<(KiidPath, Kiid)>,
    reporter: &mut Reporter,
) -> (Vec<SymbolChanges>, usize) {
    let mut count = 0;
    let mut planned = Vec::new();
    for (reference, data) in changes {
        let Some(symbol) = symbol_of(schematic, reference) else { continue };
        let described = describe_ref(&reference.reference);
        let old_footprint = field_text(symbol, FieldId::Footprint).to_string();
        let skip = skipped.contains(&(reference.sheet_path.clone(), reference.symbol));
        let mut plan = SymbolChanges {
            screen: reference.screen,
            id: reference.symbol,
            sheet_path: reference.sheet_path.clone(),
            reference: None,
            footprint: None,
            value: None,
            dnp: None,
            exclude_from_bom: None,
            exclude_from_pos_files: None,
            field_texts: Vec::new(),
            new_fields: Vec::new(),
            deleted_fields: Vec::new(),
            net_edits: Vec::new(),
            pin_swaps: Vec::new(),
        };
        if options.references && !skip && reference.reference != data.reference && !has_text_vars(field_text(symbol, FieldId::Reference)) {
            count += 1;
            reporter.head.push((Severity::Action, format!("Change {described} reference designator to '{}'.", data.reference)));
            plan.reference = Some(data.reference.clone());
        }
        if options.footprints && !skip && old_footprint != data.footprint && !has_text_vars(&old_footprint) {
            count += 1;
            reporter.head.push((
                Severity::Action,
                format!("Change {described} footprint assignment from '{}' to '{}'.", escape_html(&old_footprint), escape_html(&data.footprint)),
            ));
            plan.footprint = Some(data.footprint.clone());
        }
        if options.values && !skip && reference.value != data.value && !has_text_vars(field_text(symbol, FieldId::Value)) {
            count += 1;
            reporter.head.push((
                Severity::Action,
                format!("Change {described} value from '{}' to '{}'.", escape_html(&reference.value), escape_html(&data.value)),
            ));
            plan.value = Some(data.value.clone());
        }
        if options.attributes && !skip {
            for (old, new, name, slot) in [
                (symbol.dnp, data.dnp, "Do not populate", &mut plan.dnp),
                (symbol.excluded_from_bom, data.exclude_from_bom, "Exclude from bill of materials", &mut plan.exclude_from_bom),
                (symbol.excluded_from_pos_files, data.exclude_from_pos_files, "Exclude from position files", &mut plan.exclude_from_pos_files),
            ] {
                if old != new {
                    count += 1;
                    reporter.head.push((Severity::Action, format!("Change {described} '{name}' from '{}' to '{}'.", bool_text(old), bool_text(new))));
                    *slot = Some(new);
                }
            }
        }
        let mut swapped_pins = BTreeSet::new();
        if let Some(nets) = nets.filter(|_| options.prefer_pin_swaps && !skip) {
            let swaps = plan_pin_swaps(nets, reference, symbol, data, options.allow_pin_swaps, reporter);
            count += swaps.count;
            swapped_pins = swaps.swapped;
            plan.pin_swaps = swaps.pairs;
        }
        if let Some(nets) = nets.filter(|_| !skip) {
            for (number, short_name) in data.pin_map.iter().filter(|(number, _)| !swapped_pins.contains(*number)) {
                match nets.pin_net(symbol, reference, number) {
                    Lookup::Missing => reporter.head.push((Severity::Error, format!("Cannot find {described} pin '{}'.", escape_html(number)))),
                    Lookup::Net(net) if net.name != *short_name => {
                        count += nets.net_name_change(&mut plan.net_edits, reporter, &described, number, &net, short_name);
                    }
                    Lookup::Net(_) | Lookup::Unconnected => {}
                }
            }
        }
        if options.other_fields {
            for (name, value) in &data.fields {
                if name == "Reference" || name == "Value" {
                    continue;
                }
                match symbol.fields.iter().find(|field| field.display_name() == *name) {
                    Some(field) => {
                        if !has_text_vars(&field.text.text) && field.text.text != *value {
                            count += 1;
                            reporter.head.push((
                                Severity::Action,
                                format!("Change {described} field '{}' value to '{}'.", escape_html(&field.display_name()), escape_html(value)),
                            ));
                            plan.field_texts.push((name.clone(), value.clone()));
                        }
                    }
                    None => {
                        count += 1;
                        reporter.head.push((
                            Severity::Action,
                            format!("Add {described} field '{}' with value '{}'.", escape_html(name), escape_html(value)),
                        ));
                        plan.new_fields.push((name.clone(), value.clone()));
                    }
                }
            }
            for field in symbol.fields.iter().filter(|field| !field.id.is_mandatory()) {
                if !data.fields.contains_key(field.display_name().as_ref()) {
                    count += 1;
                    reporter.head.push((Severity::Action, format!("Delete {described} field '{}.'", escape_html(&field.name))));
                    plan.deleted_fields.push(field.name.clone());
                }
            }
        }
        planned.push(plan);
    }
    (planned, count)
}

fn apply_net_edit(commit: &mut Commit, edit: NetEdit) -> Result<(), CommandError> {
    match edit {
        NetEdit::LabelText { screen, id, text } => commit.modify(DocId::Screen(screen), id, |item| {
            if let Item::Sch(SchItem::Label(label)) = item {
                label.text.text = text;
            }
        }),
        NetEdit::SheetPinText { screen, sheet, pin, text } => commit.modify(DocId::Screen(screen), sheet, |item| {
            if let Item::Sch(SchItem::Sheet(sheet)) = item {
                sheet.pins[pin].text.text = text;
            }
        }),
        NetEdit::SymbolValue { screen, id, text } => commit.modify(DocId::Screen(screen), id, |item| {
            if let Item::Sch(SchItem::Symbol(symbol)) = item {
                symbol.field_mut(FieldId::Value).set_text(&text);
            }
        }),
        NetEdit::AddLabel { screen, label } => commit.add(DocId::Screen(screen), Item::Sch(SchItem::Label(label))),
    }
}

fn apply_unit_swap(commit: &mut Commit, swap: UnitSwap) -> Result<(), CommandError> {
    commit.modify(DocId::Screen(swap.screen), swap.id, |item| {
        let Item::Sch(SchItem::Symbol(symbol)) = item else { return };
        symbol.unit = swap.unit;
        annotate::set_unit_selection(symbol, &swap.sheet_path, swap.unit);
    })
}

fn apply_plan(commit: &mut Commit, plan: SymbolChanges) -> Result<(), CommandError> {
    for edit in plan.net_edits {
        apply_net_edit(commit, edit)?;
    }
    commit.modify(DocId::Screen(plan.screen), plan.id, |item| {
        let Item::Sch(SchItem::Symbol(symbol)) = item else { return };
        if let Some(reference) = &plan.reference {
            annotate::set_ref(symbol, &plan.sheet_path, reference, false);
        }
        if let Some(footprint) = &plan.footprint {
            symbol.field_mut(FieldId::Footprint).set_text(footprint);
        }
        if let Some(value) = &plan.value {
            symbol.field_mut(FieldId::Value).set_text(value);
        }
        set_if_given(&mut symbol.dnp, plan.dnp);
        set_if_given(&mut symbol.excluded_from_bom, plan.exclude_from_bom);
        set_if_given(&mut symbol.excluded_from_pos_files, plan.exclude_from_pos_files);
        for (name, value) in &plan.field_texts {
            if let Some(at) = symbol.field_by_name(name) {
                symbol.fields[at].set_text(value);
            }
        }
        for (name, value) in &plan.new_fields {
            let mut field = Field::new(FieldId::User, name, symbol.next_field_ordinal());
            field.set_text(value);
            field.text.pos = symbol.position;
            field.text.visible = false;
            symbol.fields.push(field);
        }
        for name in &plan.deleted_fields {
            if let Some(at) = symbol.fields.iter().position(|field| &field.name == name) {
                symbol.fields.remove(at);
            }
        }
    })?;
    if plan.pin_swaps.is_empty() { Ok(()) } else { apply_pin_swaps(commit, plan.screen, plan.id, &plan.pin_swaps) }
}

fn update_from_board(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    if commit.design().board.is_none() {
        return Err(CommandError::Refused("the project has no board".to_string()));
    }
    let Some(schematic) = commit.design().schematic.clone() else {
        return Err(CommandError::Refused("the project has no schematic".to_string()));
    };
    let match_by_reference = args.bool("relink_footprints");
    let options = Options {
        match_by_reference,
        footprints: args.bool("footprints"),
        values: args.bool("values"),
        references: args.bool("references") && !match_by_reference,
        net_names: args.bool("net_names"),
        attributes: args.bool("attributes"),
        other_fields: args.bool("other_fields"),
        prefer_unit_swaps: args.bool("prefer_unit_swaps"),
        prefer_pin_swaps: args.bool("prefer_pin_swaps"),
        allow_pin_swaps: args.bool("allow_unconstrained_pin_swaps"),
        dry_run: args.bool("dry_run"),
    };
    if !(options.match_by_reference || options.values || options.footprints || options.references || options.net_names || options.attributes || options.other_fields) {
        return Err(CommandError::Refused("Select at least one property to back annotate.".to_string()));
    }
    let mut reporter = Reporter::default();
    let pcb = pcb_footprints(commit.design().pcb(), options.match_by_reference, &mut reporter);

    let mut refs = Vec::new();
    let mut multi_unit = MultiUnitMap::new();
    for path in &schematic.hierarchy {
        annotate::sheet_symbols(&mut refs, &schematic, path, SymbolFilter::NonPower, false);
        annotate::sheet_multi_unit_symbols(&mut multi_unit, &schematic, path, SymbolFilter::All);
    }
    let mut changes = change_list(&pcb, &refs, &multi_unit, options.match_by_reference, &mut reporter);
    let annotated = !options.match_by_reference || {
        let mut all = super::sch_annotate::all_references(&schematic);
        annotate::check_annotation(&mut all, &commit.design().annotation).is_empty()
    };
    check_for_unused_symbols(&schematic, &mut refs, &mut changes, annotated, &mut reporter);

    let resolver = Resolver::new(&schematic, Vec::new(), commit.design().text_vars.clone());
    let nets = options.net_names.then(|| Nets {
        graph: recalculate(commit.design(), &resolver),
        schematic: &schematic,
        resolver: &resolver,
        text_size: commit.design().drawing.default_text_size,
    });
    let unit_swaps = match nets.as_ref().filter(|_| options.prefer_unit_swaps) {
        Some(nets) => plan_unit_swaps(nets, &changes, options.dry_run, &mut reporter),
        None => Default::default(),
    };
    let (plans, planned) = plan_changes(&schematic, &changes, &options, nets.as_ref(), &unit_swaps.skipped, &mut reporter);
    let count = planned + unit_swaps.count;
    drop(nets);
    if !options.dry_run {
        for swap in unit_swaps.swaps {
            apply_unit_swap(commit, swap)?;
        }
        for plan in plans {
            apply_plan(commit, plan)?;
        }
        for sheet in &schematic.hierarchy {
            update_all_screen_references(commit, sheet)?;
        }
        if options.match_by_reference {
            super::sync::push_new_links(commit)?;
        }
    }
    commit.output(json!({ "changes": count, "messages": reporter.rows() }));
    Ok(())
}
