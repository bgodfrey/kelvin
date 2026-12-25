// Port of KiCad 10.0.8 pagelayout_editor, the commands and queries of the drawing sheet editor: items are addressed by their index in the sheet, because a drawing sheet item has no uuid.

mod geometry;
mod properties;
mod unnamed;
#[cfg(test)]
mod tests;

use crate::core::FileArg;
use crate::core::ReadScope;
use serde_json::{Value, json};

use crate::drawing_sheet::{PageInfo, PageSizeType, PngHeader, TitleBlock};
use crate::project::drawing_sheet::{DsBitmap, DsItem, DsItemKind, DsText, Xy};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DsState};
use super::queries::QueryDef;
use super::{CommandError, Engine};

pub use geometry::{Corners, WS_UNITS_TO_IU, end_pos, move_end_point_to, move_start_point_to, move_to_iu, quantize, start_pos, start_pos_iu};
pub use properties::class_name;

const KINDS: &[&str] = &["line", "rectangle", "text", "bitmap"];

const INDEXES: ArgDef = ArgDef::new("indexes", ArgKind::Json, "The positions of the items in the sheet, counted from 0, as a list of integers.").required();

pub const ITEM_ADD: CommandDef = CommandDef {
    name: "ds_item.add",
    effects: &[],
    title: "Add drawing sheet item",
    description: "Appends a line, rectangle, text, or bitmap to the drawing sheet, as the drawing tools place it: the start \
                  is at x, y on the page, from the page's upper left corner and inside the margins as the \
                  corner anchors see them. A line or rectangle ends at end_x, end_y (the start if absent). A bitmap reads a \
                  PNG file.",
    args: &[
        ArgDef::new("kind", ArgKind::Text, "The item kind.").required().values(KINDS),
        ArgDef::new("x", ArgKind::Json, "The start x on the page, in millimetres, a number.").required(),
        ArgDef::new("y", ArgKind::Json, "The start y on the page, in millimetres, a number.").required(),
        ArgDef::new("end_x", ArgKind::Json, "The end x of a line or rectangle, in millimetres; give it with end_y. Left out, the end is at the start. Other kinds refuse it."),
        ArgDef::new("end_y", ArgKind::Json, "The end y of a line or rectangle, in millimetres; give it with end_x. Left out, the end is at the start. Other kinds refuse it."),
        ArgDef::new("text", ArgKind::Text, "The text of a text item; left out, \"Text\". Other kinds ignore it."),
        ArgDef::new("file", ArgKind::Text, "The path of the PNG file. Required for a bitmap; omit it for other kinds, which ignore it.").file(FileArg::Path),
    ],
    kicad_actions: &[
        "plEditor.InteractiveDrawing.drawLine",
        "plEditor.InteractiveDrawing.drawRectangle",
        "plEditor.InteractiveDrawing.placeText",
        "plEditor.InteractiveDrawing.placeImage",
    ],
    run: item_add,
};

pub const ITEM_DELETE: CommandDef = CommandDef {
    name: "ds_item.delete",
    effects: &[],
    title: "Delete drawing sheet items",
    description: "Deletes drawing sheet items with all their repeats.",
    args: &[INDEXES],
    kicad_actions: &["common.Interactive.delete"],
    run: item_delete,
};

pub const ITEM_MOVE: CommandDef = CommandDef {
    name: "ds_item.move",
    effects: &[],
    title: "Move drawing sheet items",
    description: "Moves drawing sheet items on the page by dx, dy, rounded to whole micrometres as the move tool \
                  does. Each point keeps its corner anchor, so a point from a right or bottom corner changes its distance \
                  the other way.",
    args: &[
        INDEXES,
        ArgDef::new("dx", ArgKind::Json, "The offset to the right on the page, in millimetres, a number. Left out, 0.").default("0"),
        ArgDef::new("dy", ArgKind::Json, "The offset down on the page, in millimetres, a number. Left out, 0.").default("0"),
    ],
    kicad_actions: &["plEditor.InteractiveMove.move"],
    run: item_move,
};

pub const ITEM_SET: CommandDef = CommandDef {
    name: "ds_item.set",
    effects: &[],
    title: "Set drawing sheet item property",
    description: "Sets one property of a drawing sheet item as the properties panel does. The ds_item query lists the \
                  properties of the item with their choices. A length is in millimetres and is rounded to whole \
                  micrometres, an angle is in degrees, a choice is its label or its number, a colour is {r, g, b, a} \
                  between 0 and 1 or null.",
    args: &[
        ArgDef::new("index", ArgKind::Integer, "The position of the item in the sheet, counted from 0.").required(),
        ArgDef::new("property", ArgKind::Text, "The property name, as the ds_item query lists it.").required(),
        ArgDef::new("value", ArgKind::Json, "The new value, by the property's type as ds_item lists it: a bare number of mm for a length or of degrees for an angle, an integer, true or false, text, a choice label or its number from 0, or {\"r\":1,\"g\":0,\"b\":0,\"a\":1} (or null) for a colour. For example 0.2, true or \"Upper Left\".").required(),
    ],
    kicad_actions: &[],
    run: item_set,
};

pub const POINT_SET: CommandDef = CommandDef {
    name: "ds_item.set_point",
    effects: &[],
    title: "Move drawing sheet item point",
    description: "Puts the start or the end of a drawing sheet item at x, y on the page, as dragging a handle \
                  does. Only a line or a rectangle has an end.",
    args: &[
        ArgDef::new("index", ArgKind::Integer, "The position of the item in the sheet, counted from 0.").required(),
        ArgDef::new("point", ArgKind::Text, "The point to move.").required().values(&["start", "end"]),
        ArgDef::new("x", ArgKind::Json, "The new x on the page, in millimetres, a number.").required(),
        ArgDef::new("y", ArgKind::Json, "The new y on the page, in millimetres, a number.").required(),
    ],
    kicad_actions: &[],
    run: point_set,
};

pub const SETTINGS_SET: CommandDef = CommandDef {
    name: "ds_settings.set",
    effects: &[],
    title: "Set drawing sheet option",
    description: "Sets a default value or a page margin of the drawing sheet: default_text_width, \
                  default_text_height, default_line_width, default_text_thickness, left_margin, right_margin, \
                  top_margin, or bottom_margin. The ds_settings query lists them.",
    args: &[
        ArgDef::new("property", ArgKind::Text, "The option name.").required(),
        ArgDef::new("value", ArgKind::Json, "The new value, a number in millimetres. Text sizes take 0.01 to 100 mm, the line width 0 to 10 mm, the text thickness 0 to 5 mm.").required(),
    ],
    kicad_actions: &[],
    run: settings_set,
};

pub const APPEND: CommandDef = CommandDef {
    name: "ds_sheet.append",
    effects: &[],
    title: "Append drawing sheet file",
    description: "Appends the items of a drawing sheet file to the open drawing sheet. The setup entries that the file names \n                  replace the ones of the open sheet.",
    args: &[ArgDef::new("file", ArgKind::Text, "The path of the .kicad_wks file.").file(FileArg::Path).required()],
    kicad_actions: &["plEditor.InteractiveEdit.appendWorksheet"],
    run: append,
};

pub const SETTINGS_RESET: CommandDef = CommandDef {
    name: "ds_settings.reset",
    effects: &[],
    title: "Set drawing sheet defaults",
    description: "Sets the default text size to 1.5 mm, the default line width to 0.15 mm, and the default text thickness to 0.15 mm.",
    args: &[],
    kicad_actions: &[],
    run: settings_reset,
};

pub const PREVIEW_SET: CommandDef = CommandDef {
    name: "ds_preview.set",
    effects: &[],
    title: "Set drawing sheet preview data",
    description: "Sets the page and the title block that the editor shows the sheet on. They are not part of the file. A \
                  user page takes width_mm and height_mm.",
    args: &[
        ArgDef::new("page", ArgKind::Text, "The page type: A5 to A0, A to E, USLetter, USLegal, USLedger, GERBER, or User. Left out, it stays."),
        ArgDef::new("portrait", ArgKind::Json, "A JSON boolean: true for portrait, false for landscape. Left out, it stays."),
        ArgDef::new("width_mm", ArgKind::Json, "The page width in millimetres, a number. A new width makes the page a User page. Left out, it stays."),
        ArgDef::new("height_mm", ArgKind::Json, "The page height in millimetres, a number. A new height makes the page a User page. Left out, it stays."),
        ArgDef::new("title", ArgKind::Text, "The title. Left out, it stays."),
        ArgDef::new("date", ArgKind::Text, "The issue date. Left out, it stays."),
        ArgDef::new("revision", ArgKind::Text, "The revision. Left out, it stays."),
        ArgDef::new("company", ArgKind::Text, "The company. Left out, it stays."),
        ArgDef::new("comments", ArgKind::Json, "An object from the comment number 1 to 9 to its text, such as {\"1\":\"Draft\"}. Left out, or for a number that it does not name, the comment stays."),
    ],
    kicad_actions: &["plEditor.EditorControl.PreviewSettings"],
    run: preview_set,
};

pub const QUERY_ITEMS: QueryDef = QueryDef {
    name: "ds_items",
    effects: &[],
    scope: ReadScope::Any,
    title: "List drawing sheet items",
    description: "Lists the drawing sheet as the design inspector does: a layout row with the page, then each item with \
                  index, type, repeat count, comment, and text.",
    args: &[],
    run: items_query,
};

pub const QUERY_ITEM: QueryDef = QueryDef {
    name: "ds_item",
    effects: &[],
    scope: ReadScope::Any,
    title: "Show drawing sheet item",
    description: "Returns the rows of the item panel for one drawing sheet item: name, label, group, type, unit, choices, value, \
                  and whether ds_item.set takes it. Lengths are in millimetres.",
    args: &[ArgDef::new("index", ArgKind::Integer, "The position of the item in the sheet, counted from 0.").required()],
    run: item_query,
};

pub const QUERY_SETTINGS: QueryDef = QueryDef {
    name: "ds_settings",
    effects: &[],
    scope: ReadScope::Any,
    title: "Show drawing sheet options",
    description: "Returns the default values and the page margins of the drawing sheet, in millimetres.",
    args: &[],
    run: settings_query,
};

pub const QUERY_PREVIEW: QueryDef = QueryDef {
    name: "ds_preview",
    effects: &[],
    scope: ReadScope::Any,
    title: "Show drawing sheet preview data",
    description: "Returns the page and the title block that the editor shows the sheet on.",
    args: &[],
    run: preview_query,
};

fn open_state(design: &Design) -> Result<&DsState, CommandError> {
    design.drawing_sheet_doc.as_ref().map(|document| &document.state).ok_or_else(|| CommandError::UnknownDocument("drawing sheet".to_string()))
}

fn require_open(commit: &Commit) -> Result<(), CommandError> {
    open_state(commit.design()).map(|_| ())
}

fn millimetres(name: &str, value: &Value) -> Result<f64, CommandError> {
    value.as_f64().ok_or_else(|| CommandError::argument(name, format!("expected a number in millimetres, found {value}")))
}

fn optional_millimetres(args: &Args, name: &str) -> Result<Option<f64>, CommandError> {
    match args.opt_json(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => millimetres(name, value).map(Some),
    }
}

fn indexes(args: &Args, state: &DsState) -> Result<Vec<usize>, CommandError> {
    let list = args.json("indexes").as_array().filter(|list| !list.is_empty());
    let list = list.ok_or_else(|| CommandError::bad_argument("indexes", "expected a list of item positions"))?;
    let mut found = Vec::new();
    for value in list {
        let index = value.as_u64().map(|index| index as usize).filter(|index| *index < state.sheet.items.len());
        let index = index.ok_or_else(|| CommandError::argument("indexes", format!("{value} is not the position of an item")))?;
        if !found.contains(&index) {
            found.push(index);
        }
    }
    Ok(found)
}

fn item_index(args: &Args, state: &DsState) -> Result<usize, CommandError> {
    let index = args.int("index");
    usize::try_from(index)
        .ok()
        .filter(|index| *index < state.sheet.items.len())
        .ok_or_else(|| CommandError::argument("index", format!("the sheet has {} items; {index} is not the position of one", state.sheet.items.len())))
}

pub fn new_item(kind: &str, text: Option<&str>, file: Option<&str>) -> Result<DsItem, CommandError> {
    Ok(match kind {
        "line" => DsItem::new(DsItemKind::Segment),
        "rectangle" => DsItem::new(DsItemKind::Rect),
        "text" => DsItem::new(DsItemKind::Text(DsText::new(text.unwrap_or("Text").to_string()))),
        _ => {
            let file = file.ok_or_else(|| CommandError::bad_argument("file", "a bitmap needs a PNG file"))?;
            let image = std::fs::read(file).map_err(|error| CommandError::argument("file", format!("{file}: {error}")))?;
            if PngHeader::read(&image).is_none() {
                return Err(CommandError::argument("file", format!("{file} is not a PNG file")));
            }
            DsItem::new(DsItemKind::Bitmap(DsBitmap { scale: 1.0, image, from_pngdata: false }))
        }
    })
}

fn item_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    require_open(commit)?;
    let mut item = new_item(args.text("kind"), args.opt_text("text"), args.opt_text("file"))?;
    let at = Xy { x: millimetres("x", args.json("x"))?, y: millimetres("y", args.json("y"))? };
    let end = match (optional_millimetres(args, "end_x")?, optional_millimetres(args, "end_y")?) {
        (None, None) => None,
        (Some(x), Some(y)) => Some(Xy { x, y }),
        _ => return Err(CommandError::bad_argument("end_x", "end_x and end_y come together")),
    };
    if end.is_some() && !matches!(item.kind, DsItemKind::Segment | DsItemKind::Rect) {
        return Err(CommandError::bad_argument("end_x", "only a line or a rectangle has an end"));
    }
    commit.edit_drawing_sheet(|state| {
        let corners = Corners::new(&state.sheet, &state.page);
        let iu = |value: f64| (value * WS_UNITS_TO_IU).round() as i32;
        geometry::move_to_iu(&mut item, (iu(at.x), iu(at.y)), corners);
        if let Some(end) = end {
            geometry::move_end_point_to(&mut item, Xy { x: f64::from(iu(end.x)) / WS_UNITS_TO_IU, y: f64::from(iu(end.y)) / WS_UNITS_TO_IU }, corners);
        }
        state.sheet.items.push(item);
        Ok(())
    })
}

fn item_delete(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doomed = indexes(args, open_state(commit.design())?)?;
    commit.edit_drawing_sheet(|state| {
        let mut position = 0;
        state.sheet.items.retain(|_| {
            position += 1;
            !doomed.contains(&(position - 1))
        });
        Ok(())
    })
}

fn item_move(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let moved = indexes(args, open_state(commit.design())?)?;
    let (dx, dy) = (millimetres("dx", args.json("dx"))?, millimetres("dy", args.json("dy"))?);
    let delta = ((dx * WS_UNITS_TO_IU).round() as i32, (dy * WS_UNITS_TO_IU).round() as i32);
    commit.edit_drawing_sheet(|state| {
        let corners = Corners::new(&state.sheet, &state.page);
        for &index in &moved {
            let item = &mut state.sheet.items[index];
            let (x, y) = start_pos_iu(item, 0, corners);
            geometry::move_to_iu(item, (x + delta.0, y + delta.1), corners);
        }
        Ok(())
    })
}

fn item_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let index = item_index(args, open_state(commit.design())?)?;
    commit.edit_drawing_sheet(|state| properties::set_item_property(&mut state.sheet.items[index], args.text("property"), args.json("value")))
}

fn point_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let index = item_index(args, open_state(commit.design())?)?;
    let at = Xy { x: millimetres("x", args.json("x"))?, y: millimetres("y", args.json("y"))? };
    let end = args.text("point") == "end";
    commit.edit_drawing_sheet(|state| {
        let corners = Corners::new(&state.sheet, &state.page);
        let item = &mut state.sheet.items[index];
        if end && !matches!(item.kind, DsItemKind::Segment | DsItemKind::Rect) {
            return Err(CommandError::PropertyNotAvailable("end".to_string()));
        }
        let iu = |value: f64| f64::from((value * WS_UNITS_TO_IU).round() as i32) / WS_UNITS_TO_IU;
        let at = Xy { x: iu(at.x), y: iu(at.y) };
        if end {
            geometry::move_end_point_to(item, at, corners);
        } else {
            geometry::move_start_point_to(item, at, corners);
        }
        Ok(())
    })
}

fn settings_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    require_open(commit)?;
    commit.edit_drawing_sheet(|state| properties::set_setting(&mut state.sheet, args.text("property"), args.json("value")))
}

fn append(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    require_open(commit)?;
    let file = args.text("file");
    let bytes = std::fs::read(file).map_err(|error| CommandError::argument("file", format!("{file}: {error}")))?;
    let text = String::from_utf8_lossy(&bytes);
    commit.edit_drawing_sheet(|state| state.sheet.append(&text).map_err(|error| CommandError::argument("file", format!("{file}: {error}"))))
}

fn settings_reset(commit: &mut Commit, _: &Args) -> Result<(), CommandError> {
    require_open(commit)?;
    commit.edit_drawing_sheet(|state| {
        properties::set_default_values(&mut state.sheet);
        Ok(())
    })
}

fn preview_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    require_open(commit)?;
    let page_type = match args.opt_text("page") {
        Some(name) => Some(PageSizeType::from_name(name).ok_or_else(|| CommandError::argument("page", format!("{name:?} is not a page type")))?),
        None => None,
    };
    let portrait = match args.opt_json("portrait") {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.as_bool().ok_or_else(|| CommandError::bad_argument("portrait", "expected true or false"))?),
    };
    let (width, height) = (optional_millimetres(args, "width_mm")?, optional_millimetres(args, "height_mm")?);
    let comments = match args.opt_json("comments") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Object(object)) => {
            let mut comments = Vec::new();
            for (key, text) in object {
                let number = key.parse::<usize>().ok().filter(|number| (1..=9).contains(number));
                let number = number.ok_or_else(|| CommandError::argument("comments", format!("{key:?} is not a comment number from 1 to 9")))?;
                let text = text.as_str().ok_or_else(|| CommandError::bad_argument("comments", "a comment is a string"))?;
                comments.push((number - 1, text.to_string()));
            }
            comments
        }
        Some(_) => return Err(CommandError::bad_argument("comments", "expected an object")),
    };
    commit.edit_drawing_sheet(|state| {
        let mut page = state.page;
        if let Some(page_type) = page_type {
            let user = (page.width_mils, page.height_mils);
            page = PageInfo::new(page_type, portrait.unwrap_or(page.portrait), user);
        } else if let Some(portrait) = portrait {
            page.set_portrait(portrait);
        }
        if let Some(width) = width {
            page.set_width_mils(width * 1000.0 / 25.4);
        }
        if let Some(height) = height {
            page.set_height_mils(height * 1000.0 / 25.4);
        }
        state.page = page;
        let block = &mut state.title_block;
        for (field, name) in [(&mut block.title, "title"), (&mut block.date, "date"), (&mut block.revision, "revision"), (&mut block.company, "company")] {
            if let Some(text) = args.opt_text(name) {
                *field = text.to_string();
            }
        }
        for (index, text) in comments {
            block.comments[index] = text;
        }
        Ok(())
    })
}

fn item_label(item: &DsItem) -> String {
    match &item.kind {
        DsItemKind::Text(text) => text.text_base.clone(),
        _ => String::new(),
    }
}

fn items_query(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let state = open_state(design)?;
    let name = design.drawing_sheet_doc().path.file_stem().map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    let size = (state.page.width_mm(), state.page.height_mm());
    let mut rows = vec![json!({
        "index": null,
        "type": "Layout",
        "count": "-",
        "comment": state.page.type_as_string(),
        "text": format!("Size: {:.1}x{:.1}mm", size.0, size.1),
    })];
    for (index, item) in state.sheet.items.iter().enumerate() {
        rows.push(json!({
            "index": index,
            "kind": match &item.kind {
                DsItemKind::Segment => "line",
                DsItemKind::Rect => "rectangle",
                DsItemKind::Text(_) => "text",
                DsItemKind::Polygons(_) => "polygon",
                DsItemKind::Bitmap(_) => "bitmap",
            },
            "type": class_name(&item.kind),
            "count": item.repeat_count.to_string(),
            "comment": item.info,
            "text": item_label(item),
        }));
    }
    Ok(json!({ "title": if name.is_empty() { "<default drawing sheet>".to_string() } else { name }, "rows": rows }))
}

fn item_query(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let state = open_state(engine.design())?;
    let index = item_index(args, state)?;
    let item = &state.sheet.items[index];
    Ok(json!({ "index": index, "type": class_name(&item.kind), "properties": properties::describe(item) }))
}

fn settings_query(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    Ok(json!({ "properties": properties::describe_settings(&open_state(engine.design())?.sheet) }))
}

fn preview_query(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let state = open_state(engine.design())?;
    let (page, block) = (&state.page, &state.title_block);
    Ok(json!({
        "page": page.type_as_string(),
        "portrait": page.portrait,
        "width_mm": page.width_mm(),
        "height_mm": page.height_mm(),
        "page_types": crate::drawing_sheet::PageSizeType::names(),
        "title": block.title,
        "date": block.date,
        "revision": block.revision,
        "company": block.company,
        "comments": block.comments,
    }))
}

impl DsState {
    pub fn new(sheet: crate::project::drawing_sheet::DrawingSheet) -> DsState {
        DsState { sheet, page: PageInfo::standard(PageSizeType::A4, false), title_block: TitleBlock::default() }
    }
}
