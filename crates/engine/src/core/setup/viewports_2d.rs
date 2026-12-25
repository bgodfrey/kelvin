// Port of KiCad 10.0.8 common/project/board_project_settings.cpp (PARAM_VIEWPORT::viewportsToJson, the "board.viewports" list of the project file) and pcbnew/widgets/appearance_controls.cpp (GetUserViewports: the viewports in the order of their names).

use serde_json::{Value, json};

use crate::project::project_file::{ProjectFile, Viewport2d};

use super::super::CommandError;
use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::{first_of_each_name, refuse_unknown};

pub const PATH: &str = "board.viewports";

pub fn read_viewports(file: &ProjectFile) -> Value {
    viewports_to_json(file.viewports_2d())
}

fn viewports_to_json(viewports: Vec<Viewport2d>) -> Value {
    let viewports = first_of_each_name(viewports, |viewport| &viewport.name);
    viewports.iter().map(|viewport| json!({ "name": viewport.name, "x": viewport.x, "y": viewport.y, "w": viewport.w, "h": viewport.h })).collect()
}

pub const VIEWPORTS_2D: CommandDef = CommandDef {
    name: "viewports_2d.set",
    effects: &[],
    title: "Set the board viewports",
    description: "Replaces the project's saved view locations of the PCB editor, as the Viewports choice of the \
                  appearance panel does with Save viewport and Delete viewport. `viewports` is a list of objects \
                  with a `name` and the rectangle of the view in board units (nm): `x`, `y`, `w`, `h`. A name that \
                  a viewport has already is ignored (the first wins). The viewports are written in the order of \
                  their names.",
    args: &[ArgDef::new("viewports", ArgKind::Json, "List of {\"name\" (required), \"x\", \"y\", \"w\", \"h\"}: the top-left corner and size of the view in nm; absent numbers are 0. [] removes all. Example: [{\"name\":\"Connector\",\"x\":0,\"y\":0,\"w\":20000000,\"h\":10000000}].").required()],
    kicad_actions: &[],
    run: viewports_2d_set,
};

fn viewports_2d_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let refused = || CommandError::argument("viewports", "is a list of objects with a name and the rectangle x, y, w and h".to_string());
    let Some(Value::Array(items)) = args.opt_json("viewports") else { return Err(refused()) };
    let mut viewports: Vec<Viewport2d> = Vec::new();
    for (row, item) in items.iter().enumerate() {
        refuse_unknown(item, &["name", "x", "y", "w", "h"], &format!("viewports[{row}]"))?;
        viewports.push(serde_json::from_value(item.clone()).map_err(|_| refused())?);
    }
    let value = viewports_to_json(viewports);
    commit.edit_project(|file| {
        file.set(PATH, value);
        Ok(())
    })
}
