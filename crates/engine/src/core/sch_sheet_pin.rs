// Port of KiCad 10.0.8 the creation of sheet pins in eeschema/tools/sch_drawing_tools.cpp (createNewSheetPin) and
// eeschema/dialogs/dialog_sheet_pin_properties.cpp.

use std::collections::HashSet;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::common::KiidPath;
use crate::sch::connectivity::design::ref_des_prefix;
use crate::sch::label::LabelKind;
use crate::sch::screen::SchItem;
use crate::sch::sheet::SheetSide;

use super::CommandError;
use super::args::{ArgDef, ArgKind, Args, set_if_given};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::sch_create::{PinAt, parse_shape, to_iu};

pub(super) const SHEET_PIN_ADD: CommandDef = CommandDef {
    name: "sheet_pin.add",
    effects: &[],
    title: "Add sheet pin",
    description: "Adds a pin to a sheet on one side. `offset` is the distance along that side from the top or left \
                  corner; left out, the pin goes below or right of the last pin on that side.",
    args: &[
        ArgDef::new("sheet", ArgKind::Id, "The sheet.").required(),
        ArgDef::new("name", ArgKind::Text, "The pin name, which names the hierarchical label inside the sheet.").required(),
        ArgDef::new("side", ArgKind::Text, "The side of the sheet.").values(&["left", "right", "top", "bottom"]).default("\"left\""),
        ArgDef::new("shape", ArgKind::Text, "The electrical shape.")
            .values(&["input", "output", "bidirectional", "tri_state", "passive"])
            .default("\"input\""),
        ArgDef::new("offset", ArgKind::Integer, "Distance in nanometres (a multiple of 100) from the top of a left or right side, or from the left of a top or bottom side. Keep it within that side's length; a larger value can land on an adjacent side. Omitted: 2.54 mm past the last pin on the side or from the corner, half that near the end of the side."),
        ArgDef::new("net", ArgKind::Text, "Also puts a label with this net name on the outside of the pin, which connects it on the parent sheet."),
        ArgDef::new("global", ArgKind::Bool, "With net: a global label instead of a local one.").default("false"),
    ],
    kicad_actions: &["eeschema.InteractiveDrawing.placeSheetPin"],
    run: sheet_pin_add,
};

pub(super) const SHEET_PIN_SET: CommandDef = CommandDef {
    name: "sheet_pin.set",
    effects: &[],
    title: "Edit sheet pin",
    description: "Changes the name, the electrical shape, the text size, the font, the bold and italic style or the text color of a sheet pin, as KiCad's Sheet Pin Properties dialog does. Arguments that are left out stay as they are.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The sheet pin.").required(),
        ArgDef::new("name", ArgKind::Text, "New pin name; refused when empty or already used by another pin of the sheet. Omitted: unchanged."),
        ArgDef::new("shape", ArgKind::Text, "The electrical shape. Omitted: unchanged.").values(&["input", "output", "bidirectional", "tri_state", "passive"]),
        ArgDef::new("size", ArgKind::Integer, "Text height and width in nanometres, positive, a multiple of 100. Omitted: unchanged."),
        ArgDef::new("font", ArgKind::Text, "Font name; empty or \"Default Font\" selects the default font. Omitted: unchanged."),
        ArgDef::new("bold", ArgKind::Bool, "Bold text. Omitted: unchanged."),
        ArgDef::new("italic", ArgKind::Bool, "Italic text. Omitted: unchanged."),
        ArgDef::new("color", ArgKind::Text, "Text color as #rrggbb, #rrggbbaa or default. Omitted: unchanged."),
    ],
    kicad_actions: &[],
    run: sheet_pin_set,
};

fn numbered(reference: &str) -> Option<(&str, i64)> {
    let prefix = ref_des_prefix(reference);
    reference[prefix.len()..].parse().ok().map(|number| (&reference[..prefix.len()], number))
}

pub(super) fn references_of_uses(design: &Design, doc: DocId, paths: &[KiidPath], reference: &str) -> Vec<String> {
    let same = vec![reference.to_string(); paths.len()];
    let Some((prefix, number)) = numbered(reference).filter(|_| paths.len() > 1 && !reference.starts_with('#')) else { return same };
    let symbols = |doc: DocId| design.screen(doc).items.iter().filter_map(|item| if let SchItem::Symbol(symbol) = item { Some(symbol) } else { None });
    let rows: Vec<Vec<&str>> = symbols(doc)
        .filter_map(|symbol| paths.iter().map(|path| symbol.instance(path).map(|instance| instance.reference.as_str())).collect())
        .collect();
    if let Some(row) = rows.iter().find(|row| row.contains(&reference)) {
        return row.iter().map(|own| own.to_string()).collect();
    }
    let numbers: Vec<Vec<i64>> = rows.iter().filter(|row| !row[0].starts_with('#')).filter_map(|row| row.iter().map(|own| Some(numbered(own)?.1)).collect()).collect();
    let home = (0..paths.len()).min_by_key(|at| numbers.iter().map(|row| row[*at].abs_diff(number)).min().unwrap_or(0)).unwrap_or(0);
    let mut taken: HashSet<String> = design.documents().into_iter().filter(|doc| matches!(doc, DocId::Screen(_)))
        .flat_map(|doc| symbols(doc).flat_map(|symbol| symbol.instances.iter().map(|instance| instance.reference.clone())))
        .collect();
    taken.insert(reference.to_string());
    let mut references = same;
    for (at, own) in references.iter_mut().enumerate().filter(|(at, _)| *at != home) {
        let steps: Vec<i64> = numbers.iter().map(|row| row[at] - row[home]).collect();
        let step = steps.iter().copied().max_by_key(|step| (steps.iter().filter(|other| *other == step).count(), -step.abs())).unwrap_or(0);
        *own = (0..).map(|more| format!("{prefix}{}", (number + step).max(1) + more)).find(|candidate| !taken.contains(candidate)).expect("some number is free");
        taken.insert(own.clone());
    }
    references
}

fn sheet_side(name: &str) -> SheetSide {
    match name {
        "right" => SheetSide::Right,
        "top" => SheetSide::Top,
        "bottom" => SheetSide::Bottom,
        _ => SheetSide::Left,
    }
}

fn sheet_pin_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let sheet = match commit.design().find_one(id) {
        Err(CommandError::InsideItem { parent, .. }) => parent,
        Ok(_) => return Err(CommandError::argument("id", format!("item {id} is not a sheet pin"))),
        Err(error) => return Err(error),
    };
    let doc = commit.find(sheet)?;
    let slot = commit.design().locate(doc, sheet).ok_or(CommandError::UnknownItem(sheet))?;
    let Item::Sch(SchItem::Sheet(item)) = commit.design().get(doc, slot) else {
        return Err(CommandError::argument("id", format!("item {id} is not a sheet pin")));
    };
    if !item.pins.iter().any(|pin| pin.uuid == id) {
        return Err(CommandError::argument("id", format!("item {id} is not a sheet pin")));
    }
    let name = args.opt_text("name");
    if let Some(name) = name
        && (name.is_empty() || item.pins.iter().any(|pin| pin.uuid != id && pin.text.text == name))
    {
        return Err(CommandError::argument("name", format!("the sheet already has another pin {name:?}, or the name is empty")));
    }
    let size = match args.opt_int("size") {
        Some(size) if size <= 0 => return Err(CommandError::argument("size", "the text size must be positive".to_string())),
        Some(size) => Some(to_iu("size", size)?),
        None => None,
    };
    let shape = args.opt_text("shape").map(parse_shape);
    let name = name.map(str::to_owned);
    let font = args.opt_text("font").map(str::to_owned);
    let (bold, italic) = (args.opt_bool("bold"), args.opt_bool("italic"));
    let color = super::sch_global_edit::parse_color(args, "color")?;
    commit.modify(doc, sheet, |item| {
        if let Item::Sch(SchItem::Sheet(sheet)) = item
            && let Some(pin) = sheet.pins.iter_mut().find(|pin| pin.uuid == id)
        {
            set_if_given(&mut pin.text.text, name);
            if let Some(font) = font {
                pin.text.font.clear();
                if !font.is_empty() && font != super::sch_field_text::DEFAULT_FONT_NAME {
                    pin.text.resolve_font(&font);
                }
            }
            if let Some(size) = size {
                pin.text.size = V2::new(size, size);
            }
            set_if_given(&mut pin.text.bold, bold);
            set_if_given(&mut pin.text.italic, italic);
            set_if_given(&mut pin.text.color, color);
            set_if_given(&mut pin.shape, shape);
        }
    })?;
    Ok(())
}

const SHEET_PIN_STEP: i32 = 25_400;

fn sheet_pin_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("sheet");
    let doc = commit.find(id)?;
    let slot = commit.design().locate(doc, id).ok_or(CommandError::UnknownItem(id))?;
    let Item::Sch(SchItem::Sheet(sheet)) = commit.design().get(doc, slot) else {
        return Err(CommandError::argument("sheet", format!("item {id} is not a sheet")));
    };
    let name = args.text("name");
    if name.is_empty() || sheet.pins.iter().any(|pin| pin.text.text == name) {
        return Err(CommandError::argument("name", format!("the sheet already has a pin {name:?}, or the name is empty")));
    }
    let side = sheet_side(args.text("side"));
    let mut pin = sheet.new_pin(name);
    pin.shape = parse_shape(args.text("shape"));
    sheet.set_side(&mut pin, side);
    let along = match args.opt_int("offset") {
        Some(offset) => to_iu("offset", offset)?,
        None => {
            let on_side = sheet.pins.iter().filter(|other| other.side == side);
            let last = on_side
                .map(|other| match side {
                    SheetSide::Left | SheetSide::Right => other.text.pos.y - sheet.position.y,
                    SheetSide::Top | SheetSide::Bottom => other.text.pos.x - sheet.position.x,
                })
                .max();
            let length = match side {
                SheetSide::Left | SheetSide::Right => sheet.size.y,
                SheetSide::Top | SheetSide::Bottom => sheet.size.x,
            };
            let last = last.unwrap_or(0);
            last + if last + SHEET_PIN_STEP < length { SHEET_PIN_STEP } else { SHEET_PIN_STEP / 2 }
        }
    };
    let target = match side {
        SheetSide::Left => V2::new(sheet.position.x, sheet.position.y + along),
        SheetSide::Right => V2::new(sheet.position.x + sheet.size.x, sheet.position.y + along),
        SheetSide::Top => V2::new(sheet.position.x + along, sheet.position.y),
        SheetSide::Bottom => V2::new(sheet.position.x + along, sheet.position.y + sheet.size.y),
    };
    sheet.constrain_on_edge(&mut pin, target);
    let used = commit.design().reader_ids(doc);
    while used.contains(&pin.uuid) {
        pin.uuid = Kiid::random();
    }
    let outward = match side {
        SheetSide::Left => V2::new(-1, 0),
        SheetSide::Right => V2::new(1, 0),
        SheetSide::Top => V2::new(0, -1),
        SheetSide::Bottom => V2::new(0, 1),
    };
    let outside = PinAt { doc, position: pin.text.pos, outward };
    commit.modify(doc, id, |item| {
        if let Item::Sch(SchItem::Sheet(sheet)) = item {
            sheet.pins.push(pin);
        }
    })?;
    match args.opt_text("net") {
        Some(net) => super::sch_pin_connect::put_label(commit, &outside, if args.bool("global") { LabelKind::Global } else { LabelKind::Local }, net),
        None => Ok(()),
    }
}
