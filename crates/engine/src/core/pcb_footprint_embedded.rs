// Port of KiCad 10.0.8 common/tool/embed_tool.cpp (EMBED_TOOL::AddFile, RemoveFile, ExtractFile) and common/embedded_files.cpp for the embedded files page of the Footprint Properties dialog of a footprint on the board.

use crate::core::FileArg;
use std::path::Path;

use crate::kiid::Kiid;
use crate::pcb::embedded::add_file;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_embedded::{extract_file, read_file};
use super::pcb_item::BoardItem;
use super::{CommandError, Engine};

pub(super) const ADD_FOOTPRINT_EMBEDDED_FILE: CommandDef = CommandDef {
    name: "board.add_footprint_embedded_file",
    effects: &[],
    title: "Embed a file in a footprint of the board",
    description: "Reads a file, compresses it and adds it to the embedded files of a footprint of the board under its file name. The type comes \
                  from the extension as for board.add_embedded_file. A file with the same name stays as it is.",
    args: &[
        ArgDef::new("selection", ArgKind::Ids, "The footprint to edit.").required(),
        ArgDef::new("file", ArgKind::Text, "The file, absolute or relative to the project directory.").file(FileArg::Path).required(),
    ],
    kicad_actions: &[],
    run: add_embedded_file,
};

pub(super) const REMOVE_FOOTPRINT_EMBEDDED_FILE: CommandDef = CommandDef {
    name: "board.remove_footprint_embedded_file",
    effects: &[],
    title: "Remove an embedded file from a footprint of the board",
    description: "Removes the embedded file of that name from a footprint of the board. A name that no file has changes nothing.",
    args: &[
        ArgDef::new("selection", ArgKind::Ids, "The footprint to edit.").required(),
        ArgDef::new("name", ArgKind::Text, "The name of the embedded file.").required(),
    ],
    kicad_actions: &[],
    run: remove_embedded_file,
};

pub(super) const SET_FOOTPRINT_EMBEDDED_FONTS: CommandDef = CommandDef {
    name: "board.set_footprint_embedded_fonts",
    effects: &[],
    title: "Embed the fonts of a footprint of the board",
    description: "Turns the embedding of fonts on or off for a footprint of the board, as the check box Embed fonts of the Embedded Files page does.",
    args: &[
        ArgDef::new("selection", ArgKind::Ids, "The footprint to edit.").required(),
        ArgDef::new("embed", ArgKind::Bool, "Whether the fonts are embedded.").required(),
    ],
    kicad_actions: &[],
    run: set_embedded_fonts,
};

fn set_embedded_fonts(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = selected_footprint(commit, args)?;
    let embed = args.bool("embed");
    commit.modify_changed(DocId::Board, id, |slot| {
        let Item::Board(BoardItem::Footprint(footprint)) = slot else { return };
        footprint.embedded_fonts = embed;
    })
}

fn selected_footprint(commit: &Commit, args: &Args) -> Result<Kiid, CommandError> {
    args.ids("selection")
        .iter()
        .copied()
        .find(|id| commit.design().pcb().footprints.iter().any(|footprint| footprint.uuid == *id))
        .ok_or_else(|| CommandError::argument("selection", "no footprint is selected".to_string()))
}

fn add_embedded_file(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = selected_footprint(commit, args)?;
    let file = read_file(commit.design(), args.text("file"))?;
    commit.modify_changed(DocId::Board, id, |slot| {
        let Item::Board(BoardItem::Footprint(footprint)) = slot else { return };
        add_file(&mut footprint.embedded_files, file);
    })
}

fn remove_embedded_file(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = selected_footprint(commit, args)?;
    let name = args.text("name").to_string();
    commit.modify_changed(DocId::Board, id, |slot| {
        let Item::Board(BoardItem::Footprint(footprint)) = slot else { return };
        footprint.embedded_files.remove(&name);
    })
}

impl Engine {
    pub fn extract_board_footprint_embedded_file(&self, footprint: Kiid, name: &str, path: &Path) -> Result<(), String> {
        let held = self.design.pcb().footprints.iter().find(|held| held.uuid == footprint).ok_or("The footprint is not on the board.")?;
        extract_file(&held.embedded_files, "footprint", name, path)
    }
}
