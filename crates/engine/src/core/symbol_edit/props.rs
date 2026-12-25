// Port of KiCad 10.0.8 eeschema/dialogs/dialog_lib_symbol_properties.cpp (Validate, TransferDataFromWindow,
// OnAddField, OnDeleteField), eeschema/dialogs/dialog_update_symbol_fields.cpp (onOkButtonClicked) with
// LIB_SYMBOL::SyncFieldsFromParent and LIB_SYMBOL::HasPinNumber (eeschema/lib_symbol.cpp), and UTIL::GetRefDesPrefix
// (common/refdes_utils.cpp).

use std::collections::{BTreeMap, BTreeSet};

use crate::font::strings::{EscapeContext, escape_string};
use crate::geom::V2;
use crate::sch::connectivity::items::expand_stacked_pin_notation;
use crate::sch::field::{Field, FieldId, MANDATORY_FIELDS};
use crate::sch::format::mils_to_iu;
use crate::sch::lib_symbol::{LibItem, LibSymbol, PowerKind};
use crate::sch::symbol_editor::derived_symbol_names;
use crate::sch::connectivity::design::letter_sub_reference;

use super::super::args::{ArgDef, ArgKind, Args, set_if_given};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::sch_create::{point_iu, to_iu};
use super::super::sch_draw::{h_align, v_align};
use super::super::CommandError;
use super::{Edit, LIBRARY, SYMBOL};

pub(in crate::core) const LIB_SYMBOL_SET_PROPERTIES: CommandDef = CommandDef {
    name: "lib_symbol.set_properties",
    effects: &[],
    title: "Symbol properties",
    description: "Sets the properties of a library symbol as KiCad's Symbol Properties dialog applies them; an argument \
                  that is left out keeps its value. Fewer units delete the draw items of the units above the count; \
                  more units copy the items of unit A. A De Morgan body style copies the pins of the standard one, \
                  custom body styles copy every item; fewer body styles delete the items above the count. A derived \
                  symbol takes its units and body styles from its parent, so those arguments are refused for it. A \
                  power symbol's value becomes its name. Pin names inside the body need an offset: an offset of 0 \
                  becomes 20 internal units (2 micrometres), as KiCad's dialog makes it.",
    args: &[
        LIBRARY,
        SYMBOL,
        ArgDef::new("keywords", ArgKind::Text, "Keywords. Omitted: unchanged."),
        ArgDef::new("parent", ArgKind::Text, "For a derived symbol: another symbol of the library, not derived from it, to derive from. Omitted: unchanged."),
        ArgDef::new("unit_count", ArgKind::Integer, "Number of units, 1 to 64. Omitted: unchanged."),
        ArgDef::new("units_interchangeable", ArgKind::Bool, "All units are interchangeable. Omitted: unchanged."),
        ArgDef::new("unit_names", ArgKind::Texts, "Display names of the units from A on, e.g. [\"A\",\"B\"]; an empty name shows the letter. Omitted: unchanged."),
        ArgDef::new("body_styles", ArgKind::Text, "One body style, the standard and alternate De Morgan styles, or custom styles. Omitted: unchanged.")
            .values(&["single", "demorgan", "custom"]),
        ArgDef::new("body_style_names", ArgKind::Texts, "Names of custom body styles; empty names are dropped and at least two remain. Omitted: unchanged."),
        ArgDef::new("power", ArgKind::Text, "Whether the symbol is a power symbol, and of which kind. Omitted: unchanged.").values(&["no", "global", "local"]),
        ArgDef::new("exclude_from_sim", ArgKind::Bool, "Exclude the symbol from simulation. Omitted: unchanged."),
        ArgDef::new("exclude_from_bom", ArgKind::Bool, "Exclude the symbol from the bill of materials. Omitted: unchanged."),
        ArgDef::new("exclude_from_board", ArgKind::Bool, "Exclude the symbol from the board. Omitted: unchanged."),
        ArgDef::new("exclude_from_pos_files", ArgKind::Bool, "Exclude the symbol from position files. Omitted: unchanged."),
        ArgDef::new("show_pin_numbers", ArgKind::Bool, "Show pin numbers. Omitted: unchanged."),
        ArgDef::new("show_pin_names", ArgKind::Bool, "Show pin names. Omitted: unchanged."),
        ArgDef::new("pin_names_inside", ArgKind::Bool, "Place pin names inside the body, at the offset. Omitted: unchanged."),
        ArgDef::new("pin_name_offset", ArgKind::Integer, "Offset of pin names inside the body in nanometres, a multiple of 100. Omitted: unchanged."),
        ArgDef::new("footprint_filters", ArgKind::Texts, "Footprint filter patterns, e.g. [\"R_*\"]; replaces the list. Omitted: unchanged."),
        ArgDef::new("duplicate_pins_are_jumpers", ArgKind::Bool, "All pins with duplicate numbers are jumpers. Omitted: unchanged."),
        ArgDef::new(
            "jumper_pin_groups",
            ArgKind::Texts,
            "Explicit jumper pin groups, one string for each group with pin numbers separated by commas or white space, e.g. [\"1,2\",\"3 4\"]; replaces the groups, and an unknown pin number is refused. Omitted: unchanged.",
        ),
    ],
    kicad_actions: &["eeschema.InteractiveEdit.symbolProperties"],
    run: lib_symbol_set_properties,
};

pub(in crate::core) const LIB_FIELD_SET: CommandDef = CommandDef {
    name: "lib_field.set",
    effects: &[],
    title: "Edit symbol field",
    description: "Edits a field of a library symbol as a row of KiCad's Symbol Properties dialog; an argument that is \
                  left out keeps its value. A field that the symbol lacks is added as Add Field adds one: hidden, at \
                  the origin, 50 mils high. A derived symbol that changes a field of its parent gets its own copy. The \
                  reference of a root symbol must start with a letter; a user field with text needs a name; a power \
                  symbol's value is its name.",
    args: &[
        LIBRARY,
        SYMBOL,
        ArgDef::new("field", ArgKind::Text, "The field name: Reference, Value, Footprint, Datasheet, Description, or a user field.").required(),
        ArgDef::new("text", ArgKind::Text, "Field text. Omitted: unchanged."),
        ArgDef::new("name", ArgKind::Text, "New name for a user field. Omitted: unchanged."),
        ArgDef::new("visible", ArgKind::Bool, "Show the field. Omitted: unchanged."),
        ArgDef::new("show_name", ArgKind::Bool, "Show the field name before the text. Omitted: unchanged."),
        ArgDef::new("at", ArgKind::Point, "Text position [x, y] in nanometres in symbol coordinates, multiples of 100. Omitted: unchanged."),
        ArgDef::new("h_align", ArgKind::Text, "Horizontal justification of the text. Omitted: unchanged.").values(&["left", "center", "right"]),
        ArgDef::new("v_align", ArgKind::Text, "Vertical justification of the text. Omitted: unchanged.").values(&["top", "center", "bottom"]),
        ArgDef::new("italic", ArgKind::Bool, "Italic text. Omitted: unchanged."),
        ArgDef::new("bold", ArgKind::Bool, "Bold text. Omitted: unchanged."),
        ArgDef::new("size", ArgKind::Integer, "Text height and width in nanometres, positive, a multiple of 100. Omitted: unchanged."),
        ArgDef::new("orientation", ArgKind::Text, "Direction of the text. Omitted: unchanged.").values(&["horizontal", "vertical"]),
    ],
    kicad_actions: &[],
    run: lib_field_set,
};

pub(in crate::core) const LIB_SYMBOL_UPDATE_FIELDS: CommandDef = CommandDef {
    name: "lib_symbol.update_fields",
    effects: &[],
    title: "Update symbol fields",
    description: "Updates the fields of a derived symbol from its parent, as KiCad's Update Symbol Fields dialog does: \
                  each selected field that the parent has takes the parent's text (an empty parent text only with \
                  reset_empty), visibility, sizes and styles, and position, as the options say; a selected field that \
                  the parent lacks is removed with remove_extra; a selected parent field that the symbol lacks is \
                  added as the parent has it.",
    args: &[
        LIBRARY,
        SYMBOL,
        ArgDef::new("fields", ArgKind::Texts, "The field names to update; without it, every field of the symbol and its parent."),
        ArgDef::new("remove_extra", ArgKind::Bool, "Removes selected fields that the parent lacks.").default("false"),
        ArgDef::new("reset_empty", ArgKind::Bool, "Takes the parent's text when it is empty.").default("false"),
        ArgDef::new("reset_text", ArgKind::Bool, "Takes the parent's text when it is not empty.").default("true"),
        ArgDef::new("reset_visibility", ArgKind::Bool, "Takes the parent's visibility and name visibility.").default("true"),
        ArgDef::new("reset_effects", ArgKind::Bool, "Takes the parent's text sizes and styles.").default("true"),
        ArgDef::new("reset_positions", ArgKind::Bool, "Takes the parent's field positions.").default("true"),
    ],
    kicad_actions: &["eeschema.SymbolLibraryControl.updateSymbolFields"],
    run: lib_symbol_update_fields,
};

pub(in crate::core) const LIB_FIELD_MOVE: CommandDef = CommandDef {
    name: "lib_field.move",
    effects: &[],
    title: "Move symbol field",
    description: "Moves a user field of a library symbol one row up or down among the user fields, as the Move Up and                   Move Down buttons of KiCad's Symbol Properties dialog do. The mandatory fields stay where they are,                   and a field at the end of its direction stays.",
    args: &[
        LIBRARY,
        SYMBOL,
        ArgDef::new("field", ArgKind::Text, "Name of a user field that this symbol holds itself (not inherited), e.g. \"MPN\".").required(),
        ArgDef::new("direction", ArgKind::Text, "Up or down.").required().values(&["up", "down"]),
    ],
    kicad_actions: &[],
    run: lib_field_move,
};

pub(in crate::core) const LIB_FIELD_REMOVE: CommandDef = CommandDef {
    name: "lib_field.remove",
    effects: &[],
    title: "Delete symbol field",
    description: "Removes a user field from a library symbol, as Delete Field in KiCad's Symbol Properties dialog. The \
                  five mandatory fields stay. A derived symbol removes only a field of its own; its parent's field then \
                  shows again.",
    args: &[LIBRARY, SYMBOL, ArgDef::new("field", ArgKind::Text, "Name of a user field that this symbol holds itself (not inherited), e.g. \"MPN\".").required()],
    kicad_actions: &[],
    run: lib_field_remove,
};

fn ref_des_prefix(reference: &str) -> &str {
    reference.trim_end_matches(|c: char| c == '?' || c.is_ascii_digit())
}

fn has_pin_number(symbol: &LibSymbol, number: &str) -> bool {
    symbol.items.iter().any(|item| match item {
        LibItem::Pin(pin) => pin.number == number || expand_stacked_pin_notation(&pin.number).0.iter().any(|logical| logical == number),
        _ => false,
    })
}

fn lib_symbol_set_properties(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open(commit, args)?;
    let lib = commit.design().lib(edit.doc);
    let flat = lib.flatten(&edit.symbol);
    let symbol = &mut edit.symbol;
    let derived = symbol.is_derived;

    let drawing_args = [
        ("unit_count", args.opt_int("unit_count").is_some()),
        ("units_interchangeable", args.opt_bool("units_interchangeable").is_some()),
        ("unit_names", args.opt_texts("unit_names").is_some()),
        ("body_styles", args.opt_text("body_styles").is_some()),
        ("body_style_names", args.opt_texts("body_style_names").is_some()),
    ];
    if derived && let Some((arg, _)) = drawing_args.iter().find(|(_, given)| *given) {
        return Err(CommandError::argument(
            arg,
            format!("symbol {} derives from {}; its units and body styles are the parent's", symbol.name, symbol.parent_name),
        ));
    }
    if let Some(parent) = args.opt_text("parent") {
        if !derived {
            return Err(CommandError::argument("parent", format!("symbol {} is a root symbol; it has no parent", symbol.name)));
        }
        if parent.is_empty() {
            return Err(CommandError::argument("parent", "Derived symbol must have a parent selected".to_string()));
        }
        let parent = escape_string(parent, EscapeContext::LibId);
        if parent == symbol.name || lib.symbol(&parent).is_none() || derived_symbol_names(lib, &symbol.name).contains(&parent) {
            return Err(CommandError::argument(
                "parent",
                format!("{parent:?} is not a symbol of the library other than {} and the symbols derived from it", symbol.name),
            ));
        }
        symbol.parent_name = parent;
    }

    let unit_count = match args.opt_int("unit_count") {
        Some(count @ 1..=64) => count as i32,
        Some(count) => return Err(CommandError::argument("unit_count", format!("{count} is outside 1 to 64"))),
        None => symbol.unit_count,
    };
    let interchangeable = args.opt_bool("units_interchangeable").unwrap_or(!symbol.units_locked || symbol.unit_count == 1);
    let unit_names: Vec<String> = match args.opt_texts("unit_names") {
        Some(names) if names.len() > unit_count as usize => {
            return Err(CommandError::argument("unit_names", format!("{} names for {unit_count} units", names.len())));
        }
        Some(names) => names.to_vec(),
        None => (1..=unit_count).map(|unit| symbol.unit_display_names.get(&unit).cloned().unwrap_or_default()).collect(),
    };
    let mut seen_sub_refs = BTreeSet::new();
    for (row, name) in unit_names.iter().enumerate() {
        let sub_ref = if name.is_empty() { letter_sub_reference(row as i32 + 1, u32::from(b'A')) } else { name.clone() };
        if !seen_sub_refs.insert(sub_ref.to_uppercase()) {
            return Err(CommandError::argument("unit_names", format!("The unit name '{sub_ref}' is already in use.")));
        }
    }

    let current_style = if symbol.demorgan {
        "demorgan"
    } else if symbol.body_style_names.len() > 1 {
        "custom"
    } else {
        "single"
    };
    let body_styles = args.opt_text("body_styles").unwrap_or(current_style);
    let body_style_names: Vec<String> = args
        .opt_texts("body_style_names")
        .map(<[String]>::to_vec)
        .unwrap_or_else(|| symbol.body_style_names.clone())
        .into_iter()
        .filter(|name| !name.is_empty())
        .collect();
    if body_styles == "custom" && body_style_names.len() < 2 {
        return Err(CommandError::argument("body_style_names", "Custom body styles must have at least 2 entries".to_string()));
    }

    let mut jumper_pin_groups = symbol.jumper_pin_groups.clone();
    if let Some(cells) = args.opt_texts("jumper_pin_groups") {
        jumper_pin_groups.clear();
        for (row, cell) in cells.iter().enumerate() {
            let mut group = BTreeSet::new();
            for token in cell.split([',', ' ', '\t', '\r', '\n']).filter(|token| !token.is_empty()) {
                if !has_pin_number(&flat, token) {
                    return Err(CommandError::argument(
                        "jumper_pin_groups",
                        format!("Pin '{token}' in jumper pin group {} does not exist in this symbol.", row + 1),
                    ));
                }
                group.insert(token.to_string());
            }
            jumper_pin_groups.push(group);
        }
    }

    if let Some(keywords) = args.opt_text("keywords") {
        symbol.keywords = keywords.to_string();
    }
    if !derived {
        symbol.set_unit_count(unit_count, true);
        symbol.units_locked = symbol.unit_count > 1 && !interchangeable;
        symbol.unit_display_names = unit_names
            .into_iter()
            .enumerate()
            .filter(|(_, name)| !name.is_empty())
            .map(|(row, name)| (row as i32 + 1, name))
            .collect::<BTreeMap<i32, String>>();
        match body_styles {
            "single" => {
                symbol.set_body_style_count(1, false, false);
                symbol.demorgan = false;
                symbol.body_style_names.clear();
            }
            "demorgan" => {
                symbol.set_body_style_count(2, false, true);
                symbol.demorgan = true;
                symbol.body_style_names.clear();
            }
            _ => {
                symbol.set_body_style_count(body_style_names.len() as i32, true, true);
                symbol.demorgan = false;
                symbol.body_style_names = body_style_names;
            }
        }
    }

    symbol.power = match args.opt_text("power") {
        Some("global") => PowerKind::Global,
        Some("local") => PowerKind::Local,
        Some(_) => PowerKind::Normal,
        None => symbol.power,
    };
    if symbol.power != PowerKind::Normal {
        let name = symbol.name.clone();
        symbol.field_mut(FieldId::Value).expect("a library symbol has every mandatory field").set_text(&name);
    }
    for (arg, flag) in [
        ("exclude_from_sim", &mut symbol.excluded_from_sim),
        ("exclude_from_bom", &mut symbol.excluded_from_bom),
        ("exclude_from_board", &mut symbol.excluded_from_board),
        ("exclude_from_pos_files", &mut symbol.excluded_from_pos_files),
        ("show_pin_numbers", &mut symbol.show_pin_numbers),
        ("show_pin_names", &mut symbol.show_pin_names),
        ("duplicate_pins_are_jumpers", &mut symbol.duplicate_pin_numbers_are_jumpers),
    ] {
        set_if_given(flag, args.opt_bool(arg));
    }
    let inside = args.opt_bool("pin_names_inside").unwrap_or(symbol.pin_name_offset != 0);
    let offset = match args.opt_int("pin_name_offset") {
        Some(offset) => to_iu("pin_name_offset", offset)?,
        None => symbol.pin_name_offset,
    };
    symbol.pin_name_offset = match (inside, offset) {
        (false, _) => 0,
        (true, 0) => 20,
        (true, offset) => offset,
    };
    if let Some(filters) = args.opt_texts("footprint_filters") {
        symbol.fp_filters = filters.to_vec();
    }
    symbol.jumper_pin_groups = jumper_pin_groups;
    edit.store(commit);
    Ok(())
}

fn field_index(symbol: &LibSymbol, name: &str) -> Option<usize> {
    symbol.fields.iter().position(|field| field.display_name() == name)
}

fn user_field_order(symbol: &LibSymbol) -> Vec<usize> {
    let mut order: Vec<usize> = (0..symbol.fields.len()).filter(|&index| !symbol.fields[index].id.is_mandatory()).collect();
    order.sort_by_key(|&index| symbol.fields[index].ordinal());
    order
}

fn renumber_user_fields(symbol: &mut LibSymbol) {
    for (ordinal, index) in (42..).zip(user_field_order(symbol)) {
        symbol.fields[index].ordinal = ordinal;
    }
}

fn lib_field_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open(commit, args)?;
    let flat = commit.design().lib(edit.doc).flatten(&edit.symbol);
    let symbol = &mut edit.symbol;
    let name = args.text("field");
    let inherited = flat.fields.iter().find(|field| field.display_name() == name).cloned();
    let existing = field_index(symbol, name);
    let owned_before = existing.is_some();
    let index = match existing {
        Some(index) => index,
        None => {
            let field = match inherited.clone().filter(|_| symbol.is_derived) {
                Some(field) => field,
                None => {
                    let mut field = Field::new(FieldId::User, name, symbol.next_field_ordinal());
                    field.text.size = V2::new(mils_to_iu(50.0), mils_to_iu(50.0));
                    field.text.visible = false;
                    field
                }
            };
            symbol.fields.push(field);
            symbol.fields.len() - 1
        }
    };
    let id = symbol.fields[index].id;
    if id == FieldId::Value && symbol.power != PowerKind::Normal && args.opt_text("text").is_some() {
        return Err(CommandError::argument("text", format!("{} is a power symbol: its value is its name", symbol.name)));
    }
    if let Some(new_name) = args.opt_text("name") {
        if id.is_mandatory() {
            return Err(CommandError::argument("name", format!("{name} is a mandatory field; its name is fixed")));
        }
        if new_name != name && symbol.fields.iter().any(|other| other.display_name() == new_name) {
            return Err(CommandError::argument("name", format!("the symbol has a field {new_name:?} already")));
        }
        symbol.fields[index].set_name(new_name);
    }
    let field = &mut symbol.fields[index];
    if let Some(text) = args.opt_text("text") {
        field.set_text(text);
    }
    set_if_given(&mut field.text.visible, args.opt_bool("visible"));
    set_if_given(&mut field.show_name, args.opt_bool("show_name"));
    if let Some(at) = args.opt_point("at") {
        field.text.pos = point_iu("at", at)?;
    }
    set_if_given(&mut field.text.h_align, args.opt_text("h_align").map(h_align));
    set_if_given(&mut field.text.v_align, args.opt_text("v_align").map(v_align));
    set_if_given(&mut field.text.italic, args.opt_bool("italic"));
    set_if_given(&mut field.text.bold, args.opt_bool("bold"));
    if let Some(size) = args.opt_int("size") {
        let size = to_iu("size", size)?;
        if size <= 0 {
            return Err(CommandError::argument("size", "The text size must be above 0.".to_string()));
        }
        field.text.size = V2::new(size, size);
    }
    match args.opt_text("orientation") {
        Some("horizontal") => field.text.angle = 0.0,
        Some("vertical") => field.text.angle = 90.0,
        _ => {}
    }
    if !field.id.is_mandatory() && field.name.is_empty() && !field.text.text.is_empty() {
        return Err(CommandError::argument("name", "Fields must have a name.".to_string()));
    }
    if field.id == FieldId::Reference && !symbol.is_derived && ref_des_prefix(&field.text.text).is_empty() {
        return Err(CommandError::argument("text", "References must start with a letter.".to_string()));
    }
    if symbol.is_derived && !owned_before && inherited.as_ref() == Some(&symbol.fields[index]) {
        symbol.fields.remove(index);
    }
    renumber_user_fields(symbol);
    edit.store(commit);
    Ok(())
}

fn lib_field_move(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open(commit, args)?;
    let name = args.text("field");
    let symbol = &mut edit.symbol;
    let Some(index) = field_index(symbol, name).filter(|&index| !symbol.fields[index].id.is_mandatory()) else {
        return Err(CommandError::argument("field", format!("symbol {} has no user field {name:?} of its own", symbol.name)));
    };
    let order = user_field_order(symbol);
    let at = order.iter().position(|&candidate| candidate == index).expect("the field is a user field");
    let other = match args.text("direction") {
        "up" => at.checked_sub(1),
        _ => Some(at + 1).filter(|&next| next < order.len()),
    };
    let Some(other) = other else { return Ok(()) };
    let (a, b) = (order[at], order[other]);
    let ordinal = symbol.fields[a].ordinal;
    symbol.fields[a].ordinal = symbol.fields[b].ordinal;
    symbol.fields[b].ordinal = ordinal;
    renumber_user_fields(symbol);
    edit.store(commit);
    Ok(())
}

fn lib_field_remove(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open(commit, args)?;
    let name = args.text("field");
    if MANDATORY_FIELDS.iter().any(|id| id.canonical_name() == name) {
        return Err(CommandError::argument("field", format!("The first {} fields are mandatory.", MANDATORY_FIELDS.len())));
    }
    let Some(index) = field_index(&edit.symbol, name) else {
        return Err(CommandError::argument("field", format!("symbol {} has no field {name:?} of its own", edit.symbol.name)));
    };
    edit.symbol.fields.remove(index);
    renumber_user_fields(&mut edit.symbol);
    edit.store(commit);
    Ok(())
}

fn set_attributes(field: &mut Field, source: &Field) {
    let (text, pos, hyperlink) = (std::mem::take(&mut field.text.text), field.text.pos, std::mem::take(&mut field.text.hyperlink));
    field.text = source.text.clone();
    field.text.text = text;
    field.text.pos = pos;
    field.text.hyperlink = hyperlink;
}

fn field_order(a: &Field, b: &Field) -> std::cmp::Ordering {
    a.id.cmp(&b.id)
        .then_with(|| a.text.text.cmp(&b.text.text))
        .then(a.text.pos.x.cmp(&b.text.pos.x))
        .then(a.text.pos.y.cmp(&b.text.pos.y))
        .then_with(|| a.display_name().cmp(&b.display_name()))
}

fn lib_symbol_update_fields(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open(commit, args)?;
    if !edit.symbol.is_derived {
        return Err(CommandError::Refused(format!("symbol {} has no parent to update its fields from", edit.symbol.name)));
    }
    let lib = commit.design().lib(edit.doc);
    let Some(parent) = lib.symbol(&edit.symbol.parent_name) else { return Ok(()) };
    let flattened_parent = lib.flatten(parent);
    let names = args.opt_texts("fields");
    let selected = |name: &str| names.is_none_or(|names| names.iter().any(|selected| selected == name));
    let (remove_extra, reset_empty, reset_text) = (args.bool("remove_extra"), args.bool("reset_empty"), args.bool("reset_text"));
    let (reset_visibility, reset_effects, reset_positions) =
        (args.bool("reset_visibility"), args.bool("reset_effects"), args.bool("reset_positions"));
    let symbol = &mut edit.symbol;
    let new_ordinal = symbol.next_field_ordinal();
    let mut result: Vec<Field> = Vec::new();
    for mut field in symbol.fields.clone() {
        let mut copy = true;
        if selected(&field.display_name()) {
            let parent_field = if field.id.is_mandatory() {
                flattened_parent.field(field.id)
            } else {
                flattened_parent.field_by_name(&field.display_name())
            };
            match parent_field {
                Some(parent_field) => {
                    if if parent_field.text.text.is_empty() { reset_empty } else { reset_text } {
                        field.set_text(&parent_field.text.text);
                    }
                    if reset_visibility {
                        field.text.visible = parent_field.text.visible;
                        field.show_name = parent_field.show_name;
                    }
                    if reset_effects {
                        let visible = field.text.visible;
                        set_attributes(&mut field, parent_field);
                        field.text.visible = visible;
                    }
                    if reset_positions {
                        field.text.pos = parent_field.text.pos;
                    }
                }
                None => copy = !remove_extra,
            }
        }
        if copy {
            result.push(field);
        }
    }
    for parent_field in flattened_parent.ordered_fields() {
        if !selected(&parent_field.display_name()) || symbol.field_by_name(&parent_field.display_name()).is_some() {
            continue;
        }
        let mut field = Field::new(FieldId::User, &parent_field.display_name(), new_ordinal);
        field.set_text(&parent_field.text.text);
        set_attributes(&mut field, parent_field);
        field.text.pos = parent_field.text.pos;
        result.push(field);
    }
    result.sort_by(field_order);
    symbol.fields = result;
    edit.store(commit);
    Ok(())
}
