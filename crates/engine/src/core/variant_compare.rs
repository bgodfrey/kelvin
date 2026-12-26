use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::kiid::Kiid;
use crate::pcb::footprint_variant::cmp_no_case;
use crate::sch::field::FieldId;
use crate::sch::lib_symbol::str_num_cmp_ignore_case;
use crate::sch::screen::SchItem;
use crate::sch::variants::{Attribute, DEFAULT_VARIANT_NAME};

use super::args::Args;
use super::design::{Design, DocId};
use super::{CommandError, Engine};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum What {
    Fitted,
    PartsList,
    Positions,
    Field(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Only {
    Schematic,
    Board,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub what: What,
    pub from: String,
    pub to: String,
    pub only: Option<Only>,
}

impl Change {
    pub fn said(&self) -> String {
        let yes = |text: &str| text == "true";
        match &self.what {
            What::Fitted => if yes(&self.to) { "fitted" } else { "not fitted" }.to_owned(),
            What::PartsList => if yes(&self.to) { "back in the parts list" } else { "left out of the parts list" }.to_owned(),
            What::Positions => if yes(&self.to) { "back in the position file" } else { "left out of the position file" }.to_owned(),
            What::Field(name) => {
                let shown = |text: &str| if text.is_empty() { "empty".to_owned() } else { text.to_owned() };
                format!("{name}: {} becomes {}", shown(&self.from), shown(&self.to))
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Part {
    pub reference: String,
    pub symbols: Vec<(Kiid, usize, String)>,
    pub footprints: Vec<Kiid>,
    pub changes: Vec<Change>,
}

#[derive(Default)]
struct State {
    values: BTreeMap<What, (String, String)>,
}

#[derive(Default)]
struct Found {
    part: Part,
    schematic: Option<State>,
    board: Option<State>,
}

pub fn version_names(design: &Design) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    if let Some(schematic) = &design.schematic {
        names = schematic.variants.get_variant_names_for_ui().into_iter().skip(1).collect();
    }
    if let Some((_, board)) = &design.board {
        for variant in &board.variants {
            if !names.iter().any(|known| cmp_no_case(known, &variant.name).is_eq()) {
                names.push(variant.name.clone());
            }
        }
    }
    names
}

fn resolve(design: &Design, arg: &str, name: &str) -> Result<String, CommandError> {
    if name.is_empty() || cmp_no_case(name, DEFAULT_VARIANT_NAME).is_eq() {
        return Ok(String::new());
    }
    version_names(design).into_iter().find(|known| cmp_no_case(known, name).is_eq()).ok_or_else(|| {
        let known = version_names(design);
        let have = if known.is_empty() { "the design has no versions".to_owned() } else { format!("its versions: {}", known.join(", ")) };
        CommandError::argument(arg, format!("there is no version {name:?}; {have}"))
    })
}

fn put(state: &mut State, what: What, from: String, to: String) {
    let slot = state.values.entry(what).or_insert_with(|| (from.clone(), to.clone()));
    if slot.0 == slot.1 {
        *slot = (from, to);
    }
}

fn flags(state: &mut State, fitted: (bool, bool), parts_list: (bool, bool), positions: (bool, bool)) {
    for (what, (from, to)) in [(What::Fitted, fitted), (What::PartsList, parts_list), (What::Positions, positions)] {
        put(state, what, (!from).to_string(), (!to).to_string());
    }
}

fn schematic_parts(design: &Design, from: &str, to: &str, found: &mut BTreeMap<String, Found>) {
    let Some(schematic) = &design.schematic else { return };
    let own = |name: &str| schematic.variants.names.iter().find(|known| cmp_no_case(known, name).is_eq()).cloned().unwrap_or_else(|| name.to_owned());
    let (from, to) = (own(from), own(to));
    for entry in &schematic.hierarchy {
        for item in &design.screen(DocId::Screen(entry.screen)).items {
            let SchItem::Symbol(symbol) = item else { continue };
            let Some(reference) = symbol.instance(&entry.path).map(|instance| instance.reference.clone()) else { continue };
            if reference.starts_with('#') {
                continue;
            }
            let part = found.entry(reference.clone()).or_default();
            part.part.reference = reference;
            part.part.symbols.push((symbol.uuid, entry.screen, entry.path.as_string()));
            let state = part.schematic.get_or_insert_default();
            let is = |attribute, variant: &str| symbol.get_attribute(attribute, Some(&entry.path), variant) || schematic.sheet_path_attribute(&entry.path, attribute, variant);
            let both = |attribute| (is(attribute, &from), is(attribute, &to));
            flags(state, both(Attribute::Dnp), both(Attribute::ExcludedFromBom), both(Attribute::ExcludedFromPosFiles));
            for field in &symbol.fields {
                if field.id == FieldId::Reference || field.private {
                    continue;
                }
                let name = field.display_name().into_owned();
                let text = |variant: &str| symbol.get_field_text(&name, Some(&entry.path), variant).unwrap_or_default();
                let (a, b) = (text(&from), text(&to));
                put(state, What::Field(name.clone()), a, b);
            }
        }
    }
}

fn board_parts(design: &Design, from: &str, to: &str, found: &mut BTreeMap<String, Found>) {
    let Some((_, board)) = &design.board else { return };
    for footprint in &board.footprints {
        let reference = footprint.reference().to_owned();
        let part = found.entry(reference.clone()).or_default();
        part.part.reference = reference;
        part.part.footprints.push(footprint.uuid);
        let state = part.board.get_or_insert_default();
        flags(
            state,
            (footprint.dnp_for_variant(from), footprint.dnp_for_variant(to)),
            (footprint.excluded_from_bom_for_variant(from), footprint.excluded_from_bom_for_variant(to)),
            (footprint.excluded_from_pos_files_for_variant(from), footprint.excluded_from_pos_files_for_variant(to)),
        );
        for field in &footprint.fields {
            let name = field.name();
            if name == "Reference" {
                continue;
            }
            let (a, b) = (footprint.field_value_for_variant(from, &name), footprint.field_value_for_variant(to, &name));
            put(state, What::Field(name.clone()), a.to_string(), b.to_string());
        }
    }
}

fn merged(found: Found) -> Option<Part> {
    let Found { mut part, schematic, board } = found;
    let both = schematic.is_some() && board.is_some();
    let schematic = schematic.unwrap_or_default().values;
    let board = board.unwrap_or_default().values;
    let differs = |values: &BTreeMap<What, (String, String)>, what: &What| values.get(what).filter(|(a, b)| a != b).cloned();
    let mut whats: Vec<&What> = schematic.keys().chain(board.keys()).collect();
    whats.sort();
    whats.dedup();
    for what in whats {
        let (in_schematic, in_board) = (differs(&schematic, what), differs(&board, what));
        let only = match (&in_schematic, &in_board) {
            (Some(_), None) if both && board.contains_key(what) => Some(Only::Schematic),
            (None, Some(_)) if both && schematic.contains_key(what) => Some(Only::Board),
            (Some(a), Some(b)) if a.1 != b.1 => Some(Only::Schematic),
            _ => None,
        };
        if let Some((from, to)) = in_schematic.or(in_board) {
            part.changes.push(Change { what: what.clone(), from, to, only });
        }
    }
    part.changes.sort_by_key(|change| match &change.what {
        What::Fitted => 0,
        What::Field(name) if name == "Value" => 1,
        _ => 2,
    });
    (!part.changes.is_empty()).then_some(part)
}

pub fn compare(design: &Design, from: &str, to: &str) -> Result<Vec<Part>, CommandError> {
    let (from, to) = (resolve(design, "from", from)?, resolve(design, "to", to)?);
    let mut found = BTreeMap::new();
    if from != to {
        schematic_parts(design, &from, &to, &mut found);
        board_parts(design, &from, &to, &mut found);
    }
    let mut parts: Vec<Part> = found.into_values().filter_map(merged).collect();
    parts.sort_by(|a, b| str_num_cmp_ignore_case(&a.reference, &b.reference));
    Ok(parts)
}

pub fn changed_fields(design: &Design) -> Vec<String> {
    let mut fields = Vec::new();
    for name in version_names(design) {
        for part in compare(design, "", &name).unwrap_or_default() {
            for change in part.changes {
                if let What::Field(field) = change.what
                    && !fields.contains(&field)
                {
                    fields.push(field);
                }
            }
        }
    }
    fields
}

pub fn variant_compare(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let (from, to) = (args.opt_text("from").unwrap_or_default(), args.opt_text("to").unwrap_or_default());
    let parts: Vec<Value> = compare(design, from, to)?
        .into_iter()
        .map(|part| {
            let changes: Vec<Value> = part
                .changes
                .iter()
                .map(|change| {
                    let what = match &change.what {
                        What::Fitted => "fitted",
                        What::PartsList => "parts_list",
                        What::Positions => "position_file",
                        What::Field(name) => name,
                    };
                    let mut row = json!({ "what": what, "from": change.from, "to": change.to, "said": change.said() });
                    if let Some(only) = change.only {
                        row["only_in"] = json!(if only == Only::Board { "board" } else { "schematic" });
                    }
                    row
                })
                .collect();
            let ids: Vec<Kiid> = part.symbols.iter().map(|symbol| symbol.0).chain(part.footprints.iter().copied()).collect();
            json!({ "reference": part.reference, "ids": ids, "changes": changes })
        })
        .collect();
    Ok(json!({ "from": from, "to": to, "versions": version_names(design), "parts": parts }))
}
