// Port of KiCad 10.0.8 eeschema/symbol_editor/symbol_edit_frame.cpp (AddLibraryFile with an existing file, DdAddLibrary) and common/project.cpp (PinLibrary, UnpinLibrary).

use crate::core::FileArg;
use crate::core::Effect;

use serde_json::json;

use crate::sch::parse_symbol_lib;

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::CommandError;
use super::files::{added_table_entry, given_path, new_nickname, read_file};

pub(in crate::core) const SYMBOL_LIBRARY_ADD: CommandDef = CommandDef {
    name: "symbol_library.add",
    effects: &[Effect::StagesFiles],
    title: "Add symbol library",
    description: "Adds an existing .kicad_sym file to the project's or the user's symbol library table, named by its file \
                  name, as KiCad's Add Library does and as a library file dropped on the symbol editor does (the project \
                  table). A name that a library already has is refused. The table row is written at once and undo leaves it.",
    args: &[
        ArgDef::new("path", ArgKind::Text, "The .kicad_sym file, absolute or relative to the project directory.").file(FileArg::Path).required(),
        ArgDef::new("table", ArgKind::Text, "The table that gets the row.").default("\"project\"").values(&["project", "global"]),
    ],
    kicad_actions: &["common.Control.addLibrary", "common.Control.ddaddLibrary"],
    run: symbol_library_add,
};

pub(in crate::core) const LIBRARY_SET_PINNED: CommandDef = CommandDef {
    name: "library.set_pinned",
    effects: &[],
    title: "Pin library",
    description: "Pins or unpins a library of the project, as the tree's Pin Library and Unpin Library do: the nickname goes \
                  into or out of the pinned list of the project file, and the library tree lists pinned libraries first.",
    args: &[
        ArgDef::new("kind", ArgKind::Text, "The kind of library.").required().values(&["symbol", "footprint"]),
        ArgDef::new("nickname", ArgKind::Text, "The library nickname.").required(),
        ArgDef::new("pinned", ArgKind::Bool, "True pins the library, false unpins it.").required(),
    ],
    kicad_actions: &["common.Control.pinLibrary", "common.Control.unpinLibrary"],
    run: library_set_pinned,
};

fn symbol_library_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let file = given_path(commit.design(), args);
    new_nickname(commit.design(), &file)?;
    parse_symbol_lib(&read_file(&file)?).map_err(|_| CommandError::Refused("Could not open the library file.".to_string()))?;
    let row = added_table_entry(commit, &file, args.text("table") == "global")?;
    commit.stage_files(vec![row]);
    Ok(())
}

fn library_set_pinned(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let path = if args.text("kind") == "symbol" { "libraries.pinned_symbol_libs" } else { "libraries.pinned_footprint_libs" };
    let nickname = args.text("nickname").to_string();
    let pinned = args.bool("pinned");
    commit.edit_project(|file| {
        let mut list: Vec<String> = file.get(path).and_then(|value| value.as_array()).into_iter().flatten().filter_map(|item| item.as_str().map(str::to_string)).collect();
        if pinned {
            if !list.contains(&nickname) {
                list.push(nickname.clone());
            }
        } else {
            list.retain(|name| *name != nickname);
        }
        file.set(path, json!(list));
        Ok(())
    })
}
