// Port of KiCad 10.0.8 eeschema/tools/sch_edit_tool.cpp (SetAttribute, editFieldText), with CollectOtherUnits
// (eeschema/sch_collectors.cpp), SCH_SYMBOL::IsAnnotated, SetFieldText and SetRef (eeschema/sch_symbol.cpp), the
// attribute getters and setters of SCH_SYMBOL, SCH_SHEET and SCH_RULE_AREA with the current variant,
// DIALOG_FIELD_PROPERTIES::UpdateField (eeschema/dialogs/dialog_field_properties.cpp), SCHEMATIC::ConvertRefsToKIIDs
// (eeschema/schematic.cpp), and the path test of ConvertPathToFileUri (common/string_utils.cpp).

use serde_json::json;

use crate::kiid::Kiid;
use crate::properties::symbol_view::Owner;
use crate::sch::annotate::{Reference, SymbolFilter, set_ref, set_unit_selection, sheet_symbols, symbol_ref};
use crate::sch::bounding_box::{field_drawn_pos, field_text_pos};
use crate::sch::connectivity::design::Design as TextResolver;
use crate::sch::field::{Field, FieldId, FieldParent};
use crate::sch::hierarchy::SheetPath;
use crate::sch::label::LabelKind;
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;
use crate::sch::variants::Attribute;

use super::sch_item::placed_symbol;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::sch_field_text::FieldText;
use super::sch_fields::new_field;
use super::{CommandError, sch_create, sch_edit};

const ATTRIBUTES: &[&str] = &["dnp", "exclude_from_bom", "exclude_from_board", "exclude_from_sim", "exclude_from_pos_files"];

pub(super) const ITEM_SET_ATTRIBUTE: CommandDef = CommandDef {
    name: "item.set_attribute",
    effects: &[],
    title: "Set an attribute",
    description: "Sets or clears do-not-populate or an exclusion on symbols, sheets, and rule areas, as KiCad's \
                  attribute toggles do; a text or a text box takes the exclusion from simulation only, as the checkbox of KiCad's text dialog does. The other units of an annotated symbol follow it on every sheet. Without a \
                  value, the attribute is set when one of the items lacks it, and cleared otherwise. The exclusion \
                  from position files takes symbols only. When a variant is current, symbols and sheets change that \
                  variant on the sheet path that the document is edited on (a sheet's board exclusion has no \
                  variant); rule areas have no variants.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The symbols, sheets, rule areas, texts, and text boxes.").required(),
        ArgDef::new("attribute", ArgKind::Text, "The attribute.").values(ATTRIBUTES).required(),
        ArgDef::new("value", ArgKind::Bool, "true sets the attribute and false clears it; without it, the toggle rule decides."),
    ],
    kicad_actions: &[
        "eeschema.EditorControl.setDNP",
        "eeschema.EditorControl.setExcludeFromBOM",
        "eeschema.EditorControl.setExcludeFromBoard",
        "eeschema.EditorControl.setExcludeFromSimulation",
        "eeschema.EditorControl.setExcludeFromPosFiles",
    ],
    run: item_set_attribute,
};

pub(super) const FIELD_SET: CommandDef = CommandDef {
    name: "field.set",
    effects: &[],
    title: "Edit a field",
    description: "Changes the text, the position, the visibility, or the text attributes (name display, justification, italic, bold, size, orientation, font, color, autoplace, private) of one field of a symbol, a sheet, or a label, as \
                  KiCad's field dialog does. A reference changes on the sheet path that the document is edited on. \
                  The value, footprint, and datasheet of an annotated symbol change on its other units as well. A \
                  moved field turns off the item's field autoplace; otherwise autoplaced fields are placed again. A \
                  reference to another symbol's field, ${REF:FIELD}, is stored by identifier. A UNC path, or a path to something that \
                  exists (absolute, ${VAR}, ./ or drive form), is stored as a file:// link. The sheet file field is \
                  refused.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The symbol, sheet, or label; or a footprint of the board, for the text as the board shows it.").required(),
        ArgDef::new("field", ArgKind::Text, "The field name: Reference, Value, Footprint, Datasheet, Description, Sheetname, or a user field.")
            .required(),
        ArgDef::new("text", ArgKind::Text, "New text, e.g. \"10k\". Omitted: unchanged."),
        ArgDef::new("at", ArgKind::Point, "New drawn position [x, y] in nanometres, a multiple of 100, of this field's text; a move turns off autoplace for the item. Omitted: unchanged."),
        ArgDef::new("visible", ArgKind::Bool, "true shows this field, false hides it. Omitted: unchanged."),
        ArgDef::new("show_name", ArgKind::Bool, "Show the field name before its text. Omitted: unchanged."),
        ArgDef::new("can_autoplace", ArgKind::Bool, "Let autoplace move this field. Omitted: unchanged."),
        ArgDef::new("autoplace_fields", ArgKind::Bool, "After the change, re-place the fields of a symbol or label that is still autoplaced. A sheet that is still autoplaced always re-places them.").default("true"),
        ArgDef::new("private", ArgKind::Bool, "Mark the field private. Omitted: unchanged."),
        ArgDef::new("h_align", ArgKind::Text, "Horizontal justification as seen on the sheet. Omitted: unchanged.").values(&["left", "center", "right"]),
        ArgDef::new("v_align", ArgKind::Text, "Vertical justification as seen on the sheet. Omitted: unchanged.").values(&["top", "center", "bottom"]),
        ArgDef::new("italic", ArgKind::Bool, "Italic text. Omitted: unchanged."),
        ArgDef::new("bold", ArgKind::Bool, "Bold text. Omitted: unchanged."),
        ArgDef::new("size", ArgKind::Integer, "Text height and width in nanometres, a multiple of 100, from 1 mil to 10 inches. Omitted: unchanged."),
        ArgDef::new("orientation", ArgKind::Text, "Text direction. Omitted: unchanged.").values(&["horizontal", "vertical"]),
        ArgDef::new("font", ArgKind::Text, "Font name; empty or \"Default Font\" selects the default font. Omitted: unchanged."),
        ArgDef::new("color", ArgKind::Text, "Text color as #rrggbb, #rrggbbaa or default. Omitted: unchanged."),
        ArgDef::new("unit", ArgKind::Integer, "New unit of a multi-unit symbol, from 1; allowed only when field is Reference. Omitted: unchanged."),
        ArgDef::new("page", ArgKind::Text, "Sheet instance to edit when several sheets show the document: its page number, or its sheet path (/uuid/uuid). Omitted: the first sheet path of the document."),
    ],
    kicad_actions: &["eeschema.InteractiveEdit.editReference", "eeschema.InteractiveEdit.editValue", "eeschema.InteractiveEdit.editFootprint"],
    run: field_set,
};

pub(super) fn current_sheet(design: &Design, doc: DocId) -> Option<&SheetPath> {
    let DocId::Screen(index) = doc else { return None };
    design.schematic().hierarchy.iter().find(|path| path.screen == index)
}

fn is_annotated(symbol: &Symbol, sheet: &SheetPath) -> bool {
    symbol.instance(&sheet.path).is_some_and(|instance| !instance.reference.is_empty() && !instance.reference.ends_with('?'))
}

pub(super) fn other_units(design: &Design, symbol: &Symbol, sheet: &SheetPath) -> Vec<(DocId, Kiid)> {
    let reference = symbol_ref(symbol, &sheet.path);
    let unit = symbol.instance(&sheet.path).map_or(symbol.unit, |instance| instance.unit);
    let schematic = design.schematic();
    let mut out = Vec::new();
    for path in &schematic.hierarchy {
        let mut symbols: Vec<Reference> = Vec::new();
        sheet_symbols(&mut symbols, schematic, path, SymbolFilter::All, false);
        for other in symbols {
            let Some(SchItem::Symbol(item)) = schematic.screens[other.screen].screen.items.iter().find(|item| item.uuid() == other.symbol)
            else {
                continue;
            };
            if other.reference == reference && item.lib_id == symbol.lib_id && other.unit != unit {
                out.push((DocId::Screen(other.screen), other.symbol));
            }
        }
    }
    out
}

fn flag<'a>(item: &'a mut SchItem, attribute: &str) -> Option<&'a mut bool> {
    match (item, attribute) {
        (SchItem::Symbol(symbol), "dnp") => Some(&mut symbol.dnp),
        (SchItem::Symbol(symbol), "exclude_from_bom") => Some(&mut symbol.excluded_from_bom),
        (SchItem::Symbol(symbol), "exclude_from_board") => Some(&mut symbol.excluded_from_board),
        (SchItem::Symbol(symbol), "exclude_from_sim") => Some(&mut symbol.excluded_from_sim),
        (SchItem::Symbol(symbol), "exclude_from_pos_files") => Some(&mut symbol.excluded_from_pos_files),
        (SchItem::Sheet(sheet), "dnp") => Some(&mut sheet.dnp),
        (SchItem::Sheet(sheet), "exclude_from_bom") => Some(&mut sheet.excluded_from_bom),
        (SchItem::Sheet(sheet), "exclude_from_board") => Some(&mut sheet.excluded_from_board),
        (SchItem::Sheet(sheet), "exclude_from_sim") => Some(&mut sheet.excluded_from_sim),
        (SchItem::Text(text), "exclude_from_sim") => Some(&mut text.excluded_from_sim),
        (SchItem::TextBox(text_box), "exclude_from_sim") => Some(&mut text_box.excluded_from_sim),
        (SchItem::RuleArea(area), "dnp") => Some(&mut area.dnp),
        (SchItem::RuleArea(area), "exclude_from_bom") => Some(&mut area.excluded_from_bom),
        (SchItem::RuleArea(area), "exclude_from_board") => Some(&mut area.excluded_from_board),
        (SchItem::RuleArea(area), "exclude_from_sim") => Some(&mut area.excluded_from_sim),
        _ => None,
    }
}

fn item_set_attribute(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let attribute = args.text("attribute");
    let design = commit.design();
    let mut collected: Vec<(DocId, Kiid)> = Vec::new();
    for &id in args.ids("ids") {
        let doc = commit.find(id)?;
        let item = design.sch_item(doc, id).cloned();
        let Some(mut item) = item.filter(|item| matches!(item, SchItem::Symbol(_) | SchItem::Sheet(_) | SchItem::RuleArea(_) | SchItem::Text(_) | SchItem::TextBox(_))) else {
            return Err(CommandError::argument("ids", format!("{id} is not a schematic symbol, sheet, rule area, text, or text box")));
        };
        if flag(&mut item, attribute).is_none() {
            return Err(CommandError::argument("ids", format!("{id} has no attribute {attribute}")));
        }
        collected.push((doc, id));
        if let SchItem::Symbol(symbol) = &item
            && let Some(sheet) = current_sheet(design, doc)
            && is_annotated(symbol, sheet)
        {
            collected.extend(other_units(design, symbol, sheet));
        }
    }
    let mut unique: Vec<(DocId, Kiid)> = Vec::new();
    for pair in collected {
        if !unique.contains(&pair) {
            unique.push(pair);
        }
    }
    let variant_attribute = Attribute::from_name(attribute).expect("the argument takes the attribute names");
    let sheet = unique.first().and_then(|&(doc, _)| current_sheet(design, doc)).map(|sheet| sheet.path.clone());
    let variant = design.schematic().variants.get_current_variant().to_string();
    let lacks = |&(doc, id): &(DocId, Kiid)| {
        let Some(mut item) = design.sch_item(doc, id).cloned() else { return false };
        match &item {
            SchItem::Symbol(symbol) => !symbol.get_attribute(variant_attribute, sheet.as_ref(), &variant),
            SchItem::Sheet(sch_sheet) => !sch_sheet.get_attribute(variant_attribute, sheet.as_ref(), &variant),
            _ => flag(&mut item, attribute).is_some_and(|value| !*value),
        }
    };
    let new_state = args.opt_bool("value").unwrap_or_else(|| unique.iter().any(lacks));
    for (doc, id) in unique {
        commit.modify(doc, id, |item| match item {
            Item::Sch(SchItem::Symbol(symbol)) => {
                symbol.set_attribute(variant_attribute, new_state, sheet.as_ref(), &variant);
            }
            Item::Sch(SchItem::Sheet(sch_sheet)) => {
                sch_sheet.set_attribute(variant_attribute, new_state, sheet.as_ref(), &variant);
            }
            Item::Sch(other) => {
                if let Some(value) = flag(other, attribute) {
                    *value = new_state;
                }
            }
            _ => {}
        })?;
    }
    Ok(())
}

fn escaped_reference_end(chars: &[char], at: usize) -> Option<usize> {
    if !matches!(chars[at..], ['\\', '$' | '@', '{', ..]) {
        return None;
    }
    let mut depth = 1;
    let mut end = at + 3;
    while end < chars.len() && depth > 0 {
        match chars[end] {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        end += 1;
    }
    Some(end)
}

fn reference_resolver(design: &Design) -> TextResolver<'_> {
    let mut resolver = TextResolver::new(design.schematic(), Vec::new(), design.text_vars.clone());
    resolver.subpart_id_separator = design.annotation.subpart_id_separator;
    resolver.subpart_first_id = design.annotation.subpart_first_id;
    resolver
}

fn rewrite_references(source: &str, token_end: fn(&[char], usize) -> usize, rewrite: impl Fn(&str) -> Option<String>) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if let Some(end) = escaped_reference_end(&chars, i) {
            out.extend(&chars[i..end]);
            i = end;
            continue;
        }
        if chars[i..].starts_with(&['$', '{']) {
            let end = token_end(&chars, i + 2);
            let token: String = chars[i + 2..end].iter().collect();
            let rewritten = token.split_once(':').and_then(|(target, remainder)| Some(format!("{}:{remainder}", rewrite(target)?)));
            out.push_str(&format!("${{{}}}", rewritten.unwrap_or(token)));
            i = end + 1;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

pub(super) fn convert_refs_to_kiids(design: &Design, source: &str) -> String {
    let nested_end = |chars: &[char], start: usize| {
        let mut nesting = 0;
        for i in start..chars.len() {
            match chars[i] {
                '{' if matches!(chars[i - 1], '_' | '^' | '~') => nesting += 1,
                '}' if nesting == 0 => return i,
                '}' => nesting -= 1,
                _ => {}
            }
        }
        chars.len()
    };
    rewrite_references(source, nested_end, |reference| Some(symbol_path_of_reference(design, reference)?.as_string()))
}

pub fn convert_kiids_to_refs(design: &Design, source: &str) -> String {
    let first_end = |chars: &[char], start: usize| (start..chars.len()).find(|&i| chars[i] == '}').unwrap_or(chars.len());
    rewrite_references(source, first_end, |path| symbol_reference_of_path(design, path))
}

fn symbol_reference_of_path(design: &Design, text: &str) -> Option<String> {
    let schematic = design.schematic();
    let path = crate::sch::common::KiidPath::parse(text);
    let (&uuid, parent) = path.0.split_last()?;
    let symbol_at = |sheet: usize| placed_symbol(&schematic.screens[schematic.hierarchy[sheet].screen].screen, uuid);
    let holds = |sheet: usize| symbol_at(sheet).is_some();
    let sheet = (0..schematic.hierarchy.len())
        .find(|&sheet| !parent.is_empty() && schematic.hierarchy[sheet].path.0 == parent && holds(sheet))
        .or_else(|| (0..schematic.hierarchy.len()).find(|&sheet| holds(sheet)))?;
    Some(reference_resolver(design).symbol_ref(schematic.hierarchy[sheet].screen, symbol_at(sheet)?, sheet, true))
}

fn symbol_path_of_reference(design: &Design, reference: &str) -> Option<crate::sch::common::KiidPath> {
    let schematic = design.schematic();
    let resolver = reference_resolver(design);
    for (sheet, path) in schematic.hierarchy.iter().enumerate() {
        let screen = &schematic.screens[path.screen].screen;
        for item in &screen.items {
            let SchItem::Symbol(symbol) = item else { continue };
            if !screen.lib_symbols.contains_key(&symbol.sch_symbol_library_name()) {
                continue;
            }
            if resolver.symbol_ref(path.screen, symbol, sheet, true) == reference {
                let mut found = path.path.clone();
                found.0.push(symbol.uuid);
                return Some(found);
            }
        }
    }
    None
}

fn resolve_variables(text_vars: &std::collections::BTreeMap<String, String>, text: &str) -> String {
    let mut resolved = text.to_string();
    for _ in 0..10 {
        let Some(open) = resolved.find("${") else { break };
        let Some(length) = resolved[open..].find('}') else { break };
        let name = resolved[open + 2..open + length].to_string();
        let Some(value) = text_vars.get(&name).cloned().or_else(|| std::env::var(&name).ok()) else { break };
        resolved.replace_range(open..=open + length, &value);
    }
    resolved
}

fn convert_path_to_file_uri(project_dir: &std::path::Path, text_vars: &std::collections::BTreeMap<String, String>, text: &str) -> String {
    if text.is_empty() || text == "~" {
        return text.to_string();
    }
    let first: Vec<char> = text.chars().take(2).collect();
    let drive = first.len() == 2 && first[0].is_alphabetic() && first[1] == ':';
    let unc = text.starts_with("\\\\");
    let relative = ["./", "../", ".\\", "..\\"].iter().any(|prefix| text.starts_with(prefix));
    if !(text.starts_with('/') || text.starts_with("${") || relative || drive || unc) {
        return text.to_string();
    }
    let expanded = resolve_variables(text_vars, text);
    let path = std::path::Path::new(&expanded);
    let resolved = if path.is_absolute() { path.to_path_buf() } else { project_dir.join(path) };
    if !unc && !resolved.exists() {
        return text.to_string();
    }
    if text.starts_with('/') || text.starts_with("${") || text.starts_with("./") || text.starts_with("../") {
        format!("file://{text}")
    } else if unc {
        format!("file://{}", text[2..].replace('\\', "/"))
    } else if drive {
        format!("file:///{}", text.replace('\\', "/"))
    } else if text.starts_with(".\\") || text.starts_with("..\\") {
        format!("file://{}", text.replace('\\', "/"))
    } else {
        text.to_string()
    }
}

pub(super) fn field_parent(item: &SchItem) -> Option<FieldParent> {
    match item {
        SchItem::Symbol(_) => Some(FieldParent::Symbol),
        SchItem::Sheet(_) => Some(FieldParent::Sheet),
        SchItem::Label(label) if label.kind == LabelKind::Global => Some(FieldParent::GlobalLabel),
        SchItem::Label(_) => Some(FieldParent::Label),
        _ => None,
    }
}

pub(super) fn field_index(item: &mut SchItem, parent: FieldParent, name: &str) -> Option<usize> {
    fields_mut(item).iter().position(|field| match parent {
        FieldParent::Symbol => field.display_name() == name,
        _ => field.canonical_name(parent) == name,
    })
}

pub(super) fn fields_mut(item: &mut SchItem) -> &mut Vec<Field> {
    match item {
        SchItem::Symbol(symbol) => &mut symbol.fields,
        SchItem::Sheet(sheet) => &mut sheet.fields,
        SchItem::Label(label) => &mut label.fields,
        _ => unreachable!("field_parent admits symbols, sheets and labels only"),
    }
}

fn board_field_set(commit: &mut Commit, id: Kiid, args: &Args) -> Result<(), CommandError> {
    let name = args.text("field");
    let footprint = commit.design().pcb().footprints.iter().find(|footprint| footprint.uuid == id);
    let field = footprint.and_then(|footprint| footprint.fields.iter().find(|field| field.name() == name)).map(|field| field.text.uuid);
    let Some(field) = field else {
        return Err(CommandError::argument("field", format!("no footprint {id} with a field named {name:?} is on the board; a loose board text takes item.set")));
    };
    let only_sheet = ["show_name", "can_autoplace", "private", "font", "color", "unit", "page"].iter().find(|key| args.gives(key));
    if let Some(key) = only_sheet {
        return Err(CommandError::argument("field", format!("{key} is for schematic fields; on the board give text, at, visible, size, orientation, h_align, v_align, italic or bold")));
    }
    let at = args.opt_point("at");
    let titled = |word: &str| json!(format!("{}{}", word[..1].to_uppercase(), &word[1..]));
    let changes = [
        ("Text", args.opt_text("text").map(|text| json!(text))),
        ("Position X", at.map(|at| json!(at[0]))),
        ("Position Y", at.map(|at| json!(at[1]))),
        ("Visible", args.opt_bool("visible").map(|shown| json!(shown))),
        ("Width", args.opt_int("size").map(|size| json!(size))),
        ("Height", args.opt_int("size").map(|size| json!(size))),
        ("Orientation", args.opt_text("orientation").map(|way| json!(if way == "vertical" { 90.0 } else { 0.0 }))),
        ("Italic", args.opt_bool("italic").map(|on| json!(on))),
        ("Bold", args.opt_bool("bold").map(|on| json!(on))),
        ("Horizontal Justification", args.opt_text("h_align").map(titled)),
        ("Vertical Justification", args.opt_text("v_align").map(titled)),
    ];
    for (property, value) in changes.into_iter().filter_map(|(property, value)| Some((property, value?))) {
        super::commands::set_item_property(commit, field, None, property, &value)?;
    }
    Ok(())
}

fn field_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let doc = commit.find(id)?;
    if doc == DocId::Board {
        return board_field_set(commit, id, args);
    }
    let design = commit.design();
    let found = design.sch_item(doc, id).cloned();
    let Some((mut item, parent)) = found.and_then(|item| field_parent(&item).map(|parent| (item, parent))) else {
        return Err(CommandError::argument("id", format!("{id} is not a schematic symbol, sheet, or label")));
    };
    let name = args.text("field");
    if field_index(&mut item, parent, name).is_none()
        && let SchItem::Symbol(symbol) = &mut item
        && design.drawing.template_field_names.iter().any(|(template, _)| template == name)
    {
        let mut field = new_field(design, symbol, name);
        field.text.angle = 0.0;
        symbol.fields.push(field);
    }
    let Some(index) = field_index(&mut item, parent, name) else {
        return Err(CommandError::argument("field", format!("{id} has no field named {name:?}")));
    };
    let field_id = fields_mut(&mut item)[index].id;
    if field_id == FieldId::SheetFilename {
        return Err(CommandError::bad_argument("field", "the sheet file changes with the sheet's own edit, which loads the file"));
    }
    let sheet = match args.opt_text("page") {
        Some(page) => Some(super::sch_clipboard::current_sheet(design, doc, Some(page))?),
        None => current_sheet(design, doc).cloned(),
    };
    let initial = match (&item, field_id, &sheet) {
        (SchItem::Symbol(symbol), FieldId::Reference, Some(sheet)) => symbol_ref(symbol, &sheet.path),
        _ => fields_mut(&mut item)[index].text.text.clone(),
    };
    let text = convert_refs_to_kiids(design, args.opt_text("text").unwrap_or(&initial));
    let text = convert_path_to_file_uri(&design.dir, &design.text_vars, &text);
    let at = args.opt_point("at").map(|point| sch_create::point_iu("at", point)).transpose()?;
    let attributes = FieldText::from_args(args)?;
    let unit = args.opt_int("unit").map(|unit| i32::try_from(unit).map_err(|_| CommandError::bad_argument("unit", "the value is too large"))).transpose()?;
    let mut synced_units = Vec::new();
    let mut positioning_modified = false;
    match &mut item {
        SchItem::Symbol(symbol) => {
            let sheet = sheet.as_ref().ok_or_else(|| CommandError::Refused("the document is on no sheet path".to_string()))?;
            if field_id == FieldId::Reference {
                set_ref(symbol, &sheet.path, &text, true);
            } else if symbol.fields[index].text.text != text {
                symbol.fields[index].set_text(&text);
            }
            if let Some(at) = at {
                positioning_modified = field_drawn_pos(symbol, symbol.fields[index].text.pos) != at;
                symbol.fields[index].text.pos = field_text_pos(symbol, at);
            }
            if let Some(unit) = unit {
                let count = design.screen(doc).lib_symbols.get(&symbol.sch_symbol_library_name()).map_or(1, |lib| lib.unit_count);
                if field_id != FieldId::Reference || !(1..=count).contains(&unit) {
                    return Err(CommandError::argument("unit", format!("the unit is set with the reference field of a symbol with {count} units")));
                }
                set_unit_selection(symbol, &sheet.path, unit);
                symbol.unit = unit;
            }
            if is_annotated(symbol, sheet) && matches!(field_id, FieldId::Value | FieldId::Footprint | FieldId::Datasheet) {
                synced_units = other_units(design, symbol, sheet);
            }
        }
        _ => {
            let field = &mut fields_mut(&mut item)[index];
            field.set_text(&text);
            if let Some(at) = at {
                positioning_modified = field.text.pos != at;
                field.text.pos = at;
            }
        }
    }
    if let Some(visible) = args.opt_bool("visible") {
        fields_mut(&mut item)[index].text.visible = visible;
    }
    let owner = match &item {
        SchItem::Symbol(symbol) => Owner { position: symbol.position, transform: symbol.transform },
        _ => Owner::default(),
    };
    positioning_modified |= attributes.apply(&mut fields_mut(&mut item)[index], &owner);
    match &mut item {
        SchItem::Symbol(symbol) => {
            symbol.fields_autoplaced &= !positioning_modified;
            if symbol.fields_autoplaced && args.bool("autoplace_fields") {
                sch_edit::autoplace_placed_symbol(design, doc, symbol);
            }
        }
        SchItem::Sheet(sheet) => {
            sheet.fields_autoplaced &= !positioning_modified;
            if sheet.fields_autoplaced {
                crate::sch::transform::sheet_autoplace_fields(sheet, &design.drawing);
            }
        }
        SchItem::Label(label) => {
            label.fields_autoplaced &= !positioning_modified;
            if label.fields_autoplaced && args.bool("autoplace_fields") {
                sch_edit::autoplace_placed_label(design, doc, label);
            }
        }
        _ => {}
    }
    commit.modify(doc, id, |slot| *slot = Item::Sch(item))?;
    for (unit_doc, unit) in synced_units {
        let text = text.clone();
        commit.modify(unit_doc, unit, |slot| {
            if let Item::Sch(SchItem::Symbol(symbol)) = slot {
                symbol.field_mut(field_id).set_text(&text);
            }
        })?;
    }
    Ok(())
}
