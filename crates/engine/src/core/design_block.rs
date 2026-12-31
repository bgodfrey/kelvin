// Port of KiCad 10.0.8 common/widgets/design_block_pane.cpp (CreateNewDesignBlockLibrary,
// DeleteDesignBlockFromLibrary, EditDesignBlockProperties), common/dialogs/dialog_design_block_properties.cpp, the
// actions of eeschema/tools/sch_design_block_control.cpp and pcbnew/tools/pcb_design_block_control.cpp, and the
// library listing of common/design_block_info.cpp.

mod apply;
pub(in crate::core) mod pcb;
pub(super) use pcb::appended_items;
pub(super) mod sch;
#[cfg(test)]
mod apply_qa_tests;
#[cfg(test)]
mod tests;

use crate::io_error::IoError;
use crate::core::FileArg;
use crate::core::{Effect, ReadScope};
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::design_block::library::{self, Libraries};
use crate::design_block::{self as io, DesignBlock};
use crate::kiid::Kiid;
use crate::project::LibraryScope;
use crate::sch::common::LibId;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::DocId;
use super::queries::QueryDef;
use super::{CommandError, Engine};

pub(super) const BLOCK: ArgDef = ArgDef::new("block", ArgKind::Text, "The design block as Library:Name.").required();
pub(super) const LIBRARY: ArgDef = ArgDef::new("library", ArgKind::Text, "The nickname of the library to save into.").required();
pub(super) const NAME: ArgDef =
    ArgDef::new("name", ArgKind::Text, "Block name. Omitted: set_properties keeps the current name, save_sheet uses the sheet name (the root sheet: its file name), save_selection uses the name of a single selected named group, else the selected sheet name or the schematic or board file name, and save_board uses the board file name.");
pub(super) const DESCRIPTION: ArgDef = ArgDef::new("description", ArgKind::Text, "The description; left out, the block's own.");
pub(super) const KEYWORDS: ArgDef = ArgDef::new("keywords", ArgKind::Text, "Search keywords separated by spaces; left out, the block's own.");
pub(super) const FIELDS: ArgDef = ArgDef::new(
    "fields",
    ArgKind::Json,
    "Default fields as [name, value] pairs, e.g. [[\"MPN\",\"RC0402\"]], replacing the whole list. Omitted or null: kept (save_sheet and update_from_sheet first take fields of the sheet itself, and other new blocks have none).",
);
pub(super) const OVERWRITE: ArgDef =
    ArgDef::new("overwrite", ArgKind::Bool, "true allows replacing an existing block of that name (save and rename) or the existing schematic or layout of a block (update and save_to_linked). Omitted: false, and such a call is refused.").default("false");

pub(super) const CREATE_LIBRARY: CommandDef = CommandDef {
    name: "design_block.create_library",
    effects: &[Effect::StagesFiles],
    title: "Create design block library",
    description: "Creates a design block library folder and adds it to the project's or the global design block \
                  library table, as the New Library action of the design blocks panel does. The nickname is the \
                  folder name without its .kicad_blocks extension.",
    args: &[
        ArgDef::new("path", ArgKind::Text, "The library folder; relative to the project folder unless absolute.").file(FileArg::Path).required(),
        ArgDef::new("scope", ArgKind::Text, "The table that gets the library.").values(&["project", "global"]).default("\"project\""),
        ArgDef::new("description", ArgKind::Text, "The library description in the table.").default("\"\""),
        ArgDef::new("overwrite", ArgKind::Bool, "Replace an existing library folder.").default("false"),
    ],
    kicad_actions: &[],
    run: create_library,
};

pub(super) const DELETE: CommandDef = CommandDef {
    name: "design_block.delete",
    effects: &[Effect::StagesFiles],
    title: "Delete design block",
    description: "Removes a design block and its folder from its library, as the panel's Delete Design Block does.",
    args: &[BLOCK],
    kicad_actions: &["eeschema.SchDesignBlockControl.deleteDesignBlock", "pcbnew.PcbDesignBlockControl.deleteDesignBlock"],
    run: delete,
};

pub(super) const SET_PROPERTIES: CommandDef = CommandDef {
    name: "design_block.set_properties",
    effects: &[Effect::StagesFiles],
    title: "Edit design block properties",
    description: "Changes the name, description, keywords, and default fields of a design block, as its Properties \
                  dialog does. A new name moves the block's files to a folder of that name.",
    args: &[BLOCK, NAME, DESCRIPTION, KEYWORDS, FIELDS, OVERWRITE],
    kicad_actions: &[
        "eeschema.SchDesignBlockControl.editDesignBlockProperties",
        "pcbnew.PcbDesignBlockControl.editDesignBlockProperties",
    ],
    run: set_properties,
};

pub(super) const SAVE_SHEET: CommandDef = sch::SAVE_SHEET;
pub(super) const UPDATE_FROM_SHEET: CommandDef = sch::UPDATE_FROM_SHEET;
pub(super) const PLACE_AS_SHEET: CommandDef = sch::PLACE_AS_SHEET;
pub(super) const APPLY_LAYOUT: CommandDef = apply::APPLY_LAYOUT;
pub(super) const SAVE_BOARD: CommandDef = pcb::SAVE_BOARD;
pub(super) const UPDATE_FROM_BOARD: CommandDef = pcb::UPDATE_FROM_BOARD;

pub(super) const SAVE_SELECTION: CommandDef = CommandDef {
    name: "design_block.save_selection",
    effects: &[Effect::StagesFiles],
    title: "Save selection as design block",
    description: "Saves the items as a new design block, as Save Selection as Design Block does in the schematic and \
                  the board editors, then puts them in a group linked to the block. One named group gives the block its \
                  name, and its members are saved; it gets the link if it has none. One sheet saves that sheet.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The selected items, all in one document.").required(),
        LIBRARY,
        NAME,
        DESCRIPTION,
        KEYWORDS,
        FIELDS,
        OVERWRITE,
    ],
    kicad_actions: &["eeschema.SchDesignBlockControl.saveSelectionAsDesignBlock", "pcbnew.PcbDesignBlockControl.saveSelectionAsDesignBlock"],
    run: save_selection,
};

pub(super) const UPDATE_FROM_SELECTION: CommandDef = CommandDef {
    name: "design_block.update_from_selection",
    effects: &[Effect::StagesFiles],
    title: "Update design block from selection",
    description: "Replaces the schematic or the layout of a design block with the items, as Update Design Block from \
                  Selection does. A group linked to the block among the items is replaced by its members and gets the \
                  other items; without one, the items go into a new group linked to the block.",
    args: &[BLOCK, ArgDef::new("ids", ArgKind::Ids, "The selected items, all in one document.").required(), OVERWRITE],
    kicad_actions: &[
        "eeschema.SchDesignBlockControl.updateDesignBlockFromSelection",
        "pcbnew.PcbDesignBlockControl.updateDesignBlockFromSelection",
    ],
    run: update_from_selection,
};

pub(super) const SAVE_TO_LINKED: CommandDef = CommandDef {
    name: "design_block.save_to_linked",
    effects: &[Effect::StagesFiles],
    title: "Save to linked design block",
    description: "Saves a group into the design block that it is linked to, as Save to Linked Design Block does.",
    args: &[ArgDef::new("group", ArgKind::Id, "A group with a design block link.").required(), OVERWRITE],
    kicad_actions: &["eeschema.InteractiveDrawing.saveToLinkedDesignBlock", "pcbnew.InteractiveDrawing.saveToLinkedDesignBlock"],
    run: save_to_linked,
};

pub(super) const PLACE: CommandDef = CommandDef {
    name: "design_block.place",
    effects: &[Effect::StagesFiles],
    title: "Place design block",
    description: "Adds a copy of a design block to a schematic sheet or to the board, as Place Design Block does, \
                  moved so that its anchor lands on `at`: on a sheet the top-left connection point (else the top-left \
                  item position), on the board the position of the top-left item. The copy gets new uuids where the \
                  document already uses them, and a group linked to the block unless place_as_group is false.",
    args: &[
        BLOCK,
        ArgDef::new("document", ArgKind::Text, "The schematic document or the board, as summary names it; leave it out when the design has one."),
        ArgDef::new("page", ArgKind::Text, "Schematic only: page number or sheet path (/uuid/uuid) when several sheets use the document's file. Omitted: the first sheet path."),
        ArgDef::new("at", ArgKind::Point, "Where the anchor goes, in nanometres; left out, the block stays where it was saved."),
        ArgDef::new("place_as_group", ArgKind::Bool, "Put the placed items in a group linked to the block.").default("true"),
        ArgDef::new("keep_annotations", ArgKind::Bool, "Keep the references that the block's symbols have.").default("false"),
        ArgDef::new("auto_annotate", ArgKind::Bool, "Annotate the placed symbols, as the automatic annotation setting does.").default("true"),
    ],
    kicad_actions: &["eeschema.InteractiveDrawing.placeDesignBlock", "pcbnew.InteractiveDrawing.placeDesignBlock"],
    run: place,
};

pub(super) const PLACE_LINKED: CommandDef = CommandDef {
    name: "design_block.place_linked",
    effects: &[Effect::StagesFiles],
    title: "Place linked design block",
    description: "Places another copy of the design block that a group is linked to, in the group's document, as \
                  Place Linked Design Block does.",
    args: &[
        ArgDef::new("group", ArgKind::Id, "A group with a design block link.").required(),
        ArgDef::new("page", ArgKind::Text, "Schematic only: page number or sheet path (/uuid/uuid) when several sheets use the document's file. Omitted: the first sheet path."),
        ArgDef::new("at", ArgKind::Point, "Where the anchor goes, [x, y] in nanometres. Omitted: the block stays where it was saved."),
        ArgDef::new("place_as_group", ArgKind::Bool, "Put the placed items in a group linked to the block.").default("true"),
        ArgDef::new("keep_annotations", ArgKind::Bool, "Keep the references that the block's symbols have.").default("false"),
        ArgDef::new("auto_annotate", ArgKind::Bool, "Annotate the placed symbols.").default("true"),
    ],
    kicad_actions: &["eeschema.InteractiveDrawing.placeLinkedDesignBlock", "pcbnew.InteractiveDrawing.placeLinkedDesignBlock"],
    run: place_linked,
};

pub(super) const LIBRARIES: QueryDef = QueryDef {
    name: "design_block.libraries",
    effects: &[],
    scope: ReadScope::Any,
    title: "List design block libraries",
    description: "Lists the enabled design block libraries of the project's and the global tables: nickname, folder, \
                  description, table, whether the folder is writable, and the number of blocks, with the table errors.",
    args: &[],
    run: libraries_query,
};

pub(super) const LIST: QueryDef = QueryDef {
    name: "design_block.list",
    effects: &[],
    scope: ReadScope::Any,
    title: "List design blocks",
    description: "Lists the design blocks of one library or of all, sorted by library and name: identifier, \
                  description, keywords, and whether the block has a schematic and a layout.",
    args: &[ArgDef::new("library", ArgKind::Text, "Only this library; an unknown nickname is an error. Omitted: every library.")],
    run: list_query,
};

pub(super) const INFO: QueryDef = QueryDef {
    name: "design_block.info",
    effects: &[],
    scope: ReadScope::Any,
    title: "Show design block",
    description: "Returns one design block: identifier, description, keywords, default fields in order, and the paths \
                  of its schematic and board files.",
    args: &[BLOCK],
    run: info_query,
};

pub(super) const LAYOUT: QueryDef = QueryDef {
    name: "design_block.layout",
    effects: &[],
    scope: ReadScope::Any,
    title: "Show design block layout extent",
    description: "Returns where the items of a design block's layout lie before the block is placed: `reference`, the point \
                  that lands on `at` (the position of the top-left item that no group holds), and `boxes`, one \
                  [x, y, width, height] in nanometres for each item that no group holds, relative to the saved layout.",
    args: &[BLOCK],
    run: layout_query,
};

fn layout_query(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let id = parse_block_id(args, "block")?;
    let block = library::libraries(engine.project.as_ref()).load(&id.lib_nickname, &id.item_name).map_err(refused)?;
    pcb::layout(&block)
}

pub(super) fn refused(error: IoError) -> CommandError {
    CommandError::Refused(error.into())
}

pub(super) fn libraries_of(commit: &Commit) -> Libraries {
    library::libraries(commit.project())
}

pub(super) fn parse_block_id(args: &Args, name: &str) -> Result<LibId, CommandError> {
    let text = args.text(name);
    let id = LibId::parse(text).map_err(|_| CommandError::argument(name, format!("{text:?} is not a design block identifier")))?;
    if id.lib_nickname.is_empty() || id.item_name.is_empty() {
        return Err(CommandError::argument(name, format!("{text:?} needs the form Library:Name")));
    }
    Ok(id)
}

pub(super) fn apply_properties(block: &mut DesignBlock, args: &Args) -> Result<(), CommandError> {
    if let Some(name) = args.opt_text("name") {
        io::check_name(name).map_err(refused)?;
        block.lib_id.item_name = name.to_string();
    }
    apply_details(block, args)
}

pub(super) fn apply_details(block: &mut DesignBlock, args: &Args) -> Result<(), CommandError> {
    if let Some(description) = args.opt_text("description") {
        block.lib_description = description.to_string();
    }
    if let Some(keywords) = args.opt_text("keywords") {
        block.keywords = keywords.to_string();
    }
    if let Some(value) = args.opt_json("fields").filter(|value| !value.is_null()) {
        let rows = field_rows(value)?;
        block.fields = io::fields_from_grid(&rows).map_err(refused)?;
    }
    Ok(())
}

fn field_rows(value: &Value) -> Result<Vec<(String, String)>, CommandError> {
    let bad = || CommandError::bad_argument("fields", "a list of [name, value] pairs of strings");
    let rows = value.as_array().ok_or_else(bad)?;
    rows.iter()
        .map(|row| match row.as_array().map(Vec::as_slice) {
            Some([Value::String(name), Value::String(value)]) => Ok((name.clone(), value.clone())),
            _ => Err(bad()),
        })
        .collect()
}

pub(super) fn stage_new_block(
    commit: &mut Commit,
    block: &DesignBlock,
    schematic: Option<String>,
    board: Option<String>,
    overwrite: bool,
) -> Result<(), CommandError> {
    let libraries = libraries_of(commit);
    let library = libraries.find(&block.lib_id.lib_nickname).map_err(refused)?;
    if io::exists(&library.path, block.name()) && !overwrite {
        return Err(CommandError::Refused(format!(
            "Design block '{}' already exists in library '{}'.",
            block.name(),
            block.lib_id.lib_nickname
        )));
    }
    let ops = io::save(&library.path, block, schematic, board).map_err(refused)?;
    commit.stage_files(ops);
    Ok(())
}

pub(super) fn stage_block_update(commit: &mut Commit, block: &DesignBlock, schematic: Option<String>, board: Option<String>) -> Result<(), CommandError> {
    let libraries = libraries_of(commit);
    let library = libraries.find(&block.lib_id.lib_nickname).map_err(refused)?;
    let ops = io::save(&library.path, block, schematic, board).map_err(refused)?;
    commit.stage_files(ops);
    Ok(())
}

pub(super) fn linked_block(commit: &Commit, lib_id: &LibId) -> Result<DesignBlock, CommandError> {
    libraries_of(commit)
        .load(&lib_id.lib_nickname, &lib_id.item_name)
        .map_err(|_| CommandError::Refused(format!("Could not find design block {}.", lib_id.format())))
}

fn create_library(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let path = PathBuf::from(args.text("path"));
    let path = if path.is_absolute() { path } else { commit.design().dir.join(path) };
    let scope = if args.text("scope") == "global" { LibraryScope::Global } else { LibraryScope::Project };
    let ops = library::create_library(commit.project(), &path, scope, args.text("description"), args.bool("overwrite")).map_err(refused)?;
    commit.stage_files(ops);
    Ok(())
}

fn writable_library<'a>(libraries: &'a Libraries, nickname: &str) -> Result<&'a library::Library, CommandError> {
    let library = libraries.find(nickname).map_err(refused)?;
    if !io::is_library_writable(&library.path) {
        return Err(CommandError::Refused(format!("Library '{nickname}' is read only.")));
    }
    Ok(library)
}

fn delete(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = parse_block_id(args, "block")?;
    let libraries = libraries_of(commit);
    let library = writable_library(&libraries, &id.lib_nickname)?;
    let op = io::delete(&library.path, &id.item_name).map_err(refused)?;
    commit.stage_files(vec![op]);
    Ok(())
}

fn set_properties(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = parse_block_id(args, "block")?;
    let libraries = libraries_of(commit);
    let library = writable_library(&libraries, &id.lib_nickname)?;
    let mut block = libraries.load(&id.lib_nickname, &id.item_name).map_err(refused)?;
    apply_properties(&mut block, args)?;
    let mut ops = Vec::new();
    if block.name() != id.item_name {
        let old_dir = io::block_dir(&library.path, &id.item_name);
        let new_dir = io::block_dir(&library.path, block.name());
        if crate::same_file_on_disk(&new_dir, &old_dir) {
            ops.push(io::FileOp::Rename { from: old_dir.clone(), to: new_dir.clone() });
            for extension in ["kicad_sch", "kicad_pcb", "json"] {
                if old_dir.join(format!("{}.{extension}", id.item_name)).is_file() {
                    ops.push(io::FileOp::Rename {
                        from: new_dir.join(format!("{}.{extension}", id.item_name)),
                        to: new_dir.join(format!("{}.{extension}", block.name())),
                    });
                }
            }
            ops.push(io::FileOp::Write { path: new_dir.join(format!("{}.json", block.name())), text: io::metadata_json(&block) });
        } else {
            if io::exists(&library.path, block.name()) && !args.bool("overwrite") {
                return Err(CommandError::Refused(format!("Design block '{}' already exists in library '{}'.", block.name(), id.lib_nickname)));
            }
            ops.extend(io::save(&library.path, &block, None, None).map_err(refused)?);
            ops.push(io::delete(&library.path, &id.item_name).map_err(refused)?);
        }
    } else {
        ops.extend(io::save(&library.path, &block, None, None).map_err(refused)?);
    }
    commit.stage_files(ops);
    Ok(())
}

fn selection_document(commit: &Commit, ids: &[Kiid]) -> Result<DocId, CommandError> {
    let Some(&first) = ids.first() else {
        return Err(CommandError::Refused("Select some items to save as a design block.".to_string()));
    };
    let doc = commit.find(first)?;
    for &id in ids {
        if commit.find(id)? != doc {
            return Err(CommandError::bad_argument("ids", "the items must be in one document"));
        }
    }
    Ok(doc)
}

fn save_selection(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    if args.text("library").is_empty() {
        return Err(CommandError::Refused("Select a library to save the design block to.".to_string()));
    }
    match selection_document(commit, args.ids("ids"))? {
        DocId::Board => pcb::save_selection(commit, args),
        doc => sch::save_selection(commit, args, doc),
    }
}

fn update_from_selection(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = parse_block_id(args, "block")?;
    let ids = args.ids("ids").to_vec();
    match selection_document(commit, &ids)? {
        DocId::Board => pcb::update_from_selection(commit, &id, &ids, args.bool("overwrite")),
        doc => sch::update_from_selection(commit, &id, doc, &ids, args.bool("overwrite")),
    }
}

fn group_link(commit: &Commit, group: Kiid) -> Result<(DocId, LibId), CommandError> {
    let (doc, slot) = commit.design().find_one(group)?;
    let link = match commit.design().get(doc, slot) {
        super::design::Item::Sch(crate::sch::screen::SchItem::Group(group)) => group.design_block,
        super::design::Item::Board(super::pcb_item::BoardItem::Group(group)) => {
            group.lib_id.as_deref().and_then(|text| LibId::parse(text).ok())
        }
        _ => return Err(CommandError::argument("group", format!("{group} is not a group"))),
    };
    match link.filter(|id| !id.lib_nickname.is_empty() && !id.item_name.is_empty()) {
        Some(link) => Ok((doc, link)),
        None => Err(CommandError::argument("group", format!("group {group} has no design block link"))),
    }
}

fn save_to_linked(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let group = args.id("group");
    let (doc, link) = group_link(commit, group)?;
    linked_block(commit, &link)?;
    match doc {
        DocId::Board => pcb::update_from_selection(commit, &link, &[group], args.bool("overwrite")),
        doc => sch::update_from_selection(commit, &link, doc, &[group], args.bool("overwrite")),
    }
}

pub(super) struct Placement {
    pub doc: DocId,
    pub page: Option<String>,
    pub at: Option<[i64; 2]>,
    pub place_as_group: bool,
    pub keep_annotations: bool,
    pub auto_annotate: bool,
}

fn placement(args: &Args, doc: DocId) -> Placement {
    Placement {
        doc,
        page: args.opt_text("page").map(str::to_string),
        at: args.opt_point("at"),
        place_as_group: args.bool("place_as_group"),
        keep_annotations: args.bool("keep_annotations"),
        auto_annotate: args.bool("auto_annotate"),
    }
}

fn place(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = parse_block_id(args, "block")?;
    let doc = super::args::document_for_commit(commit, args)?;
    let block = linked_block(commit, &id)?;
    let placement = placement(args, doc);
    match doc {
        DocId::Board => pcb::place(commit, &block, &placement),
        DocId::Screen(_) => sch::place(commit, &block, &placement),
        DocId::DrawingSheet | DocId::Footprint(_) | DocId::SymbolLib(_) => Err(CommandError::bad_argument("document", "a design block goes on a schematic or the board; name one of those documents")),
    }
}

fn place_linked(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (doc, link) = group_link(commit, args.id("group"))?;
    let block = linked_block(commit, &link)?;
    let placement = placement(args, doc);
    match doc {
        DocId::Board => {
            if block.board_file.is_none() {
                return Err(CommandError::Refused(format!("Design block {} does not have a board file.", link.format())));
            }
            pcb::place(commit, &block, &placement)
        }
        _ => {
            if block.schematic_file.is_none() {
                return Err(CommandError::Refused(format!("Design block {} does not have a schematic file.", link.format())));
            }
            sch::place(commit, &block, &placement)
        }
    }
}

fn scope_name(scope: LibraryScope) -> &'static str {
    match scope {
        LibraryScope::Project => "project",
        LibraryScope::Global => "global",
    }
}

fn block_json(block: &DesignBlock) -> Value {
    json!({
        "id": block.lib_id.format(),
        "library": block.lib_id.lib_nickname,
        "name": block.name(),
        "description": block.lib_description,
        "keywords": block.keywords,
        "has_schematic": block.schematic_file.is_some(),
        "has_board": block.board_file.is_some(),
    })
}

fn libraries_query(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let found = library::libraries(engine.project.as_ref());
    let rows: Vec<Value> = found
        .libraries
        .iter()
        .map(|library| {
            json!({
                "nickname": library.nickname,
                "path": library.path.to_string_lossy(),
                "description": library.description,
                "scope": scope_name(library.scope),
                "writable": io::is_library_writable(&library.path),
                "blocks": io::enumerate(&library.path).map_or(0, |names| names.len()),
            })
        })
        .collect();
    Ok(json!({ "libraries": rows, "errors": found.errors }))
}

fn list_query(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let found = library::libraries(engine.project.as_ref());
    let only = args.opt_text("library");
    if let Some(nickname) = only {
        found.find(nickname).map_err(refused)?;
    }
    let mut blocks = Vec::new();
    let mut errors = found.errors.clone();
    for library in found.libraries.iter().filter(|library| only.is_none_or(|nickname| nickname == library.nickname)) {
        match io::enumerate(&library.path) {
            Ok(names) => {
                for name in names {
                    match found.load(&library.nickname, &name) {
                        Ok(block) => blocks.push(block_json(&block)),
                        Err(error) => errors.push(error.into()),
                    }
                }
            }
            Err(error) => errors.push(error.into()),
        }
    }
    Ok(json!({ "blocks": blocks, "errors": errors }))
}

fn info_query(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let id = parse_block_id(args, "block")?;
    let block = library::libraries(engine.project.as_ref()).load(&id.lib_nickname, &id.item_name).map_err(refused)?;
    let mut entry = block_json(&block);
    entry["fields"] = Value::Array(block.fields.iter().map(|(name, value)| json!([name, value])).collect());
    entry["schematic_file"] = json!(block.schematic_file.as_ref().map(|path| path.to_string_lossy()));
    entry["board_file"] = json!(block.board_file.as_ref().map(|path| path.to_string_lossy()));
    Ok(entry)
}
