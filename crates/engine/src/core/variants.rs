// Port of KiCad 10.0.8 eeschema/toolbars_sch_editor.cpp (the checks of the new-variant dialog), eeschema/sch_edit_frame.cpp
// (RemoveVariant, EditVariantDescription), eeschema/schematic.cpp and pcbnew/board.cpp (the variant lists), and the
// variant writes of eeschema/sch_symbol.cpp, sch_sheet.cpp and pcbnew/dialogs/dialog_footprint_properties.cpp, as
// commands and queries.

use serde_json::{Map, Value, json};

use crate::pcb::board::Board;
use crate::pcb::footprint::{FP_DNP, FP_EXCLUDE_FROM_BOM, FP_EXCLUDE_FROM_POS_FILES, Footprint};
use crate::pcb::footprint_variant::cmp_no_case;
use crate::sch::common::KiidPath;
use crate::sch::field::strip_whitespace;
use crate::sch::screen::SchItem;
use crate::sch::variants::{Attribute, DEFAULT_VARIANT_NAME, SchematicVariants, copy_item_variant, delete_item_variant, rename_item_variant};

use super::args::Args;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::pcb_item::BoardItem;
use super::{CommandError, Engine};

pub const EDITORS: &[&str] = &["schematic", "board"];
pub const ATTRIBUTES: &[&str] = &["dnp", "exclude_from_bom", "exclude_from_sim", "exclude_from_board", "exclude_from_pos_files"];

#[derive(Clone, Copy, PartialEq)]
enum Editor {
    Schematic,
    Board,
}

fn editor(design: &Design, args: &Args) -> Result<Editor, CommandError> {
    match args.text("editor") {
        "schematic" if design.schematic.is_some() => Ok(Editor::Schematic),
        "board" if design.board.is_some() => Ok(Editor::Board),
        other => Err(CommandError::argument("editor", format!("the design has no {other}"))),
    }
}

fn is_default(name: &str) -> bool {
    name.is_empty() || cmp_no_case(name, DEFAULT_VARIANT_NAME).is_eq()
}

fn names(design: &Design, editor: Editor) -> Vec<String> {
    match editor {
        Editor::Schematic => design.schematic().variants.names.iter().cloned().collect(),
        Editor::Board => design.pcb().variants.iter().map(|variant| variant.name.clone()).collect(),
    }
}

fn existing(design: &Design, editor: Editor, name: &str) -> Option<String> {
    names(design, editor).into_iter().find(|known| cmp_no_case(known, name).is_eq())
}

fn known(design: &Design, editor: Editor, arg: &str, name: &str) -> Result<String, CommandError> {
    let found = match editor {
        Editor::Schematic => design.schematic().variants.names.contains(name).then(|| name.to_string()),
        Editor::Board => existing(design, editor, name),
    };
    found.ok_or_else(|| CommandError::argument(arg, format!("the {} has no variant {name:?}", label(editor))))
}

fn label(editor: Editor) -> &'static str {
    match editor {
        Editor::Schematic => "schematic",
        Editor::Board => "board",
    }
}

fn prepared(args: &Args, text: &str) -> String {
    if args.opt_bool("verbatim").unwrap_or(false) { text.to_string() } else { strip_whitespace(text).to_string() }
}

fn new_name(design: &Design, editor: Editor, arg: &str, args: &Args, renamed: Option<&str>) -> Result<String, CommandError> {
    let name = prepared(args, args.text(arg));
    if name.is_empty() {
        return Err(CommandError::argument(arg, "a variant name cannot be empty".to_string()));
    }
    if cmp_no_case(&name, DEFAULT_VARIANT_NAME).is_eq() {
        return Err(CommandError::argument(arg, format!("{DEFAULT_VARIANT_NAME:?} is a reserved variant name")));
    }
    if let Some(found) = existing(design, editor, &name).filter(|found| renamed != Some(found.as_str())) {
        return Err(CommandError::argument(arg, format!("variant {found:?} already exists")));
    }
    Ok(name)
}

fn edit_list(commit: &mut Commit, editor: Editor, schematic: impl FnOnce(&mut SchematicVariants), board: impl FnOnce(&mut Board)) {
    match editor {
        Editor::Schematic => {
            let mut list = commit.design().schematic().variants.clone();
            schematic(&mut list);
            commit.set_sch_variants(list);
        }
        Editor::Board => {
            let current = commit.design().pcb();
            let mut list = Board { variants: current.variants.clone(), current_variant: current.current_variant.clone(), ..Board::default() };
            board(&mut list);
            commit.set_board_variants(list.variants, list.current_variant);
        }
    }
}

fn change_items(commit: &mut Commit, editor: Editor, item: impl Fn(&mut SchItem) -> bool, footprint: impl Fn(&mut Footprint) -> bool) -> Result<(), CommandError> {
    match editor {
        Editor::Schematic => change_sch_items(commit, item),
        Editor::Board => change_footprints(commit, footprint),
    }
}

fn change_sch_items(commit: &mut Commit, change: impl Fn(&mut SchItem) -> bool) -> Result<(), CommandError> {
    let mut targets = Vec::new();
    for doc in commit.design().documents() {
        if let DocId::Screen(_) = doc {
            for item in &commit.design().screen(doc).items {
                let mut probe = item.clone();
                if matches!(item, SchItem::Symbol(_) | SchItem::Sheet(_)) && change(&mut probe) {
                    targets.push((doc, item.uuid()));
                }
            }
        }
    }
    for (doc, id) in targets {
        commit.modify(doc, id, |item| {
            if let Item::Sch(item) = item {
                change(item);
            }
        })?;
    }
    Ok(())
}

fn change_footprints(commit: &mut Commit, change: impl Fn(&mut Footprint) -> bool) -> Result<(), CommandError> {
    let targets: Vec<_> = commit
        .design()
        .pcb()
        .footprints
        .iter()
        .filter(|fp| change(&mut (*fp).clone()))
        .map(|fp| fp.uuid)
        .collect();
    for id in targets {
        commit.modify(DocId::Board, id, |item| {
            if let Item::Board(BoardItem::Footprint(fp)) = item {
                change(fp);
            }
        })?;
    }
    Ok(())
}

pub fn variant_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let editor = editor(commit.design(), args)?;
    let name = new_name(commit.design(), editor, "name", args, None)?;
    let description = prepared(args, args.opt_text("description").unwrap_or_default());
    let makes_current = !args.opt_bool("verbatim").unwrap_or(false);
    let schematic = |list: &mut SchematicVariants| {
        list.add_variant(&name);
        if !description.is_empty() {
            list.set_variant_description(&name, &description);
        }
        if makes_current {
            list.set_current_variant(&name);
        }
    };
    let board = |list: &mut Board| {
        list.add_variant(&name);
        list.set_variant_description(&name, &description);
        if makes_current {
            list.set_current_variant(&name);
        }
    };
    edit_list(commit, editor, schematic, board);
    Ok(())
}

pub fn variant_delete(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let editor = editor(commit.design(), args)?;
    let name = known(commit.design(), editor, "name", args.text("name"))?;
    let delete_from_footprint = |fp: &mut Footprint| {
        let had = fp.has_variant(&name);
        fp.delete_variant(&name);
        had
    };
    change_items(commit, editor, |item| delete_item_variant(item, &name), delete_from_footprint)?;
    let schematic = |list: &mut SchematicVariants| {
        list.delete_variant(&name);
        if list.get_current_variant() == name {
            list.set_current_variant("");
        }
    };
    edit_list(commit, editor, schematic, |list| list.delete_variant(&name));
    Ok(())
}

pub fn variant_rename(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let editor = editor(commit.design(), args)?;
    let old = known(commit.design(), editor, "name", args.text("name"))?;
    let new = new_name(commit.design(), editor, "new_name", args, Some(&old))?;
    if new == old {
        return Ok(());
    }
    let rename_in_footprint = |fp: &mut Footprint| {
        let had = fp.has_variant(&old);
        fp.rename_variant(&old, &new);
        had
    };
    change_items(commit, editor, |item| rename_item_variant(item, &old, &new), rename_in_footprint)?;
    let schematic = |list: &mut SchematicVariants| {
        list.rename_variant(&old, &new);
    };
    edit_list(commit, editor, schematic, |list| list.rename_variant(&old, &new));
    Ok(())
}

pub fn variant_copy(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let editor = editor(commit.design(), args)?;
    let source = known(commit.design(), editor, "name", args.text("name"))?;
    let new = new_name(commit.design(), editor, "new_name", args, None)?;
    let description = prepared(args, args.opt_text("description").unwrap_or_default());
    let copy_in_footprint = |fp: &mut Footprint| {
        let Some(mut copied) = fp.variant(&source).cloned() else { return false };
        copied.name = new.clone();
        fp.set_variant(copied);
        true
    };
    change_items(commit, editor, |item| copy_item_variant(item, &source, &new), copy_in_footprint)?;
    let schematic = |list: &mut SchematicVariants| {
        list.copy_variant(&source, &new);
        if !description.is_empty() {
            list.set_variant_description(&new, &description);
        }
    };
    edit_list(commit, editor, schematic, |list| list.copy_variant(&source, &new, &description));
    Ok(())
}

pub fn variant_set_description(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let editor = editor(commit.design(), args)?;
    let name = known(commit.design(), editor, "name", args.text("name"))?;
    let description = prepared(args, args.text("description"));
    edit_list(commit, editor, |list| list.set_variant_description(&name, &description), |list| list.set_variant_description(&name, &description));
    Ok(())
}

pub fn variant_set_current(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let editor = editor(commit.design(), args)?;
    let requested = args.text("name");
    let name = if is_default(requested) { String::new() } else { known(commit.design(), editor, "name", requested)? };
    edit_list(commit, editor, |list| list.set_current_variant(&name), |list| list.set_current_variant(&name));
    Ok(())
}

fn item_variant(design: &Design, doc: DocId, args: &Args) -> Result<String, CommandError> {
    let requested = args.opt_text("variant").unwrap_or_default();
    if is_default(requested) {
        return Ok(String::new());
    }
    let editor = if doc == DocId::Board { Editor::Board } else { Editor::Schematic };
    known(design, editor, "variant", requested)
}

pub(super) fn instance_path(design: &Design, doc: DocId, args: &Args) -> Result<KiidPath, CommandError> {
    let DocId::Screen(screen) = doc else { unreachable!("a board item has no sheet path") };
    let schematic = design.schematic();
    match args.opt_text("sheet_path") {
        Some(text) => {
            let path = KiidPath::parse(text);
            if schematic.hierarchy.iter().any(|entry| entry.path == path && entry.screen == screen) {
                Ok(path)
            } else {
                Err(CommandError::argument("sheet_path", format!("{text} is not a sheet path of the item's sheet")))
            }
        }
        None => schematic
            .hierarchy
            .iter()
            .find(|entry| entry.screen == screen)
            .map(|entry| entry.path.clone())
            .ok_or_else(|| CommandError::Refused("the item's sheet is not in the hierarchy".to_string())),
    }
}

fn attribute_arg(args: &Args) -> Attribute {
    Attribute::from_name(args.text("attribute")).expect("the argument table lists the attribute names")
}

fn footprint_flag(attribute: Attribute) -> Option<i32> {
    match attribute {
        Attribute::Dnp => Some(FP_DNP),
        Attribute::ExcludedFromBom => Some(FP_EXCLUDE_FROM_BOM),
        Attribute::ExcludedFromPosFiles => Some(FP_EXCLUDE_FROM_POS_FILES),
        Attribute::ExcludedFromSim | Attribute::ExcludedFromBoard => None,
    }
}

pub fn variant_set_attribute(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let doc = commit.find(id)?;
    let variant = item_variant(commit.design(), doc, args)?;
    let attribute = attribute_arg(args);
    let value = args.json("value").as_bool().ok_or_else(|| CommandError::argument("value", "expected true or false".to_string()))?;
    let slot = commit.design().locate(doc, id).ok_or(CommandError::UnknownItem(id))?;
    let mut item = commit.design().get(doc, slot);
    match &mut item {
        Item::Sch(SchItem::Symbol(symbol)) => {
            let path = instance_path(commit.design(), doc, args)?;
            if !symbol.set_attribute(attribute, value, Some(&path), &variant) {
                return Err(CommandError::Refused(format!("the symbol has no instance at {}", path.as_string())));
            }
        }
        Item::Sch(SchItem::Sheet(sheet)) => {
            let path = instance_path(commit.design(), doc, args)?;
            if !sheet.set_attribute(attribute, value, Some(&path), &variant) {
                return Err(CommandError::Refused(format!("a sheet has no {} attribute, or no instance at {}", attribute.name(), path.as_string())));
            }
        }
        Item::Board(BoardItem::Footprint(fp)) => {
            let flag = footprint_flag(attribute).ok_or_else(|| CommandError::argument("attribute", format!("a footprint has no {} attribute", attribute.name())))?;
            if variant.is_empty() {
                fp.attributes = if value { fp.attributes | flag } else { fp.attributes & !flag };
            } else {
                let added = fp.add_variant(&variant).expect("a known variant name is not the default one");
                match attribute {
                    Attribute::Dnp => added.dnp = value,
                    Attribute::ExcludedFromBom => added.excluded_from_bom = value,
                    _ => added.excluded_from_pos_files = value,
                }
            }
        }
        other => return Err(CommandError::Refused(format!("a {} has no variant attributes", other.kind()))),
    }
    commit.modify(doc, id, |slot| *slot = item)
}

pub fn variant_set_field(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let doc = commit.find(id)?;
    let variant = item_variant(commit.design(), doc, args)?;
    let (field, text) = (args.text("field"), args.text("text"));
    let slot = commit.design().locate(doc, id).ok_or(CommandError::UnknownItem(id))?;
    let mut item = commit.design().get(doc, slot);
    let refused = |what: &str| CommandError::Refused(format!("{what} has no field {field:?} that a variant sets, or no instance at that sheet path"));
    match &mut item {
        Item::Sch(SchItem::Symbol(symbol)) => {
            let path = instance_path(commit.design(), doc, args)?;
            if !symbol.set_field_text(field, text, Some(&path), &variant) {
                return Err(refused("the symbol"));
            }
        }
        Item::Sch(SchItem::Sheet(sheet)) => {
            let path = instance_path(commit.design(), doc, args)?;
            if !sheet.set_field_text(field, text, Some(&path), &variant) {
                return Err(refused("the sheet"));
            }
        }
        Item::Board(BoardItem::Footprint(fp)) => {
            if variant.is_empty() {
                return Err(CommandError::argument("variant", "a footprint's own field text is set with item.set".to_string()));
            }
            if !fp.fields.iter().any(|f| f.name() == field) {
                return Err(refused("the footprint"));
            }
            fp.add_variant(&variant).expect("a known variant name is not the default one").set_field_value(field, text);
        }
        other => return Err(CommandError::Refused(format!("a {} has no variant fields", other.kind()))),
    }
    commit.modify(doc, id, |slot| *slot = item)
}

pub fn variants(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let mut out = Map::new();
    if let Some(schematic) = &design.schematic {
        let list = &schematic.variants;
        let names: Vec<String> = list.get_variant_names_for_ui().into_iter().skip(1).collect();
        let descriptions: Map<String, Value> = names.iter().map(|name| (name.clone(), json!(list.get_variant_description(name)))).collect();
        out.insert("schematic".to_string(), json!({ "names": names, "descriptions": descriptions, "current": list.get_current_variant() }));
    }
    if let Some((_, board)) = &design.board {
        let names: Vec<&str> = board.variants.iter().map(|variant| variant.name.as_str()).collect();
        let descriptions: Map<String, Value> = board.variants.iter().map(|variant| (variant.name.clone(), json!(variant.description))).collect();
        out.insert("board".to_string(), json!({ "names": names, "descriptions": descriptions, "current": board.get_current_variant() }));
    }
    Ok(Value::Object(out))
}

pub fn variant_item(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let id = args.id("id");
    let (doc, slot) = design.find_one(id)?;
    let variant = item_variant(design, doc, args)?;
    let flags = |get: &dyn Fn(Attribute) -> Option<bool>| -> Map<String, Value> {
        Attribute::ALL.into_iter().filter_map(|attribute| Some((attribute.name().to_string(), json!(get(attribute)?)))).collect()
    };
    let (path, attributes, fields): (Option<String>, Map<String, Value>, Vec<Value>) = match design.get(doc, slot) {
        Item::Sch(SchItem::Symbol(symbol)) => {
            let path = instance_path(design, doc, args)?;
            let attributes = flags(&|attribute| Some(symbol.get_attribute(attribute, Some(&path), &variant)));
            let fields = symbol
                .ordered_fields()
                .into_iter()
                .filter(|field| field.id != crate::sch::field::FieldId::Reference)
                .map(|field| {
                    let name = field.display_name();
                    json!({ "name": name, "text": symbol.get_field_text(&name, Some(&path), &variant) })
                })
                .collect();
            (Some(path.as_string()), attributes, fields)
        }
        Item::Sch(SchItem::Sheet(sheet)) => {
            let path = instance_path(design, doc, args)?;
            let attributes = flags(&|attribute| {
                (attribute != Attribute::ExcludedFromPosFiles).then(|| sheet.get_attribute(attribute, Some(&path), &variant))
            });
            let fields = sheet
                .fields
                .iter()
                .map(|field| {
                    let name = field.display_name();
                    json!({ "name": name, "text": sheet.get_field_text(&name, Some(&path), &variant) })
                })
                .collect();
            (Some(path.as_string()), attributes, fields)
        }
        Item::Board(BoardItem::Footprint(fp)) => {
            let attributes = flags(&|attribute| match attribute {
                Attribute::Dnp => Some(fp.dnp_for_variant(&variant)),
                Attribute::ExcludedFromBom => Some(fp.excluded_from_bom_for_variant(&variant)),
                Attribute::ExcludedFromPosFiles => Some(fp.excluded_from_pos_files_for_variant(&variant)),
                _ => None,
            });
            let fields = fp
                .fields
                .iter()
                .map(|field| {
                    let name = field.name();
                    json!({ "name": name, "text": fp.field_value_for_variant(&variant, &name) })
                })
                .collect();
            (None, attributes, fields)
        }
        other => return Err(CommandError::Refused(format!("a {} has no variants", other.kind()))),
    };
    Ok(json!({ "id": id.to_string(), "variant": variant, "sheet_path": path, "attributes": attributes, "fields": fields }))
}
