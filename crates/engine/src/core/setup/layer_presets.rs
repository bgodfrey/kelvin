// Port of KiCad 10.0.8 common/project/board_project_settings.cpp (PARAM_LAYER_PRESET::presetsToJson, the "board.layer_presets" list of the project file) and pcbnew/widgets/appearance_controls.cpp (GetUserLayerPresets: the user presets in the order of their names).

use serde_json::{Value, json};

use crate::project::project_file::{LayerPreset, ProjectFile};
use crate::settings::layer_settings_utils::render_layer_from_visibility_string;

use super::super::CommandError;
use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::{first_of_each_name, refuse_unknown};

pub const PATH: &str = "board.layer_presets";

pub fn read_layer_presets(file: &ProjectFile) -> Value {
    json!({ "presets": presets_to_json(file.layer_presets()) })
}

fn presets_to_json(presets: Vec<LayerPreset>) -> Value {
    let presets = first_of_each_name(presets, |preset| &preset.name);
    presets
        .iter()
        .map(|preset| json!({ "name": preset.name, "activeLayer": preset.active_layer, "flipBoard": preset.flip_board, "layers": preset.layers, "renderLayers": preset.render_layers }))
        .collect()
}

pub const LAYER_PRESETS: CommandDef = CommandDef {
    name: "layer_presets.set",
    effects: &[],
    title: "Set the layer presets",
    description: "Replaces the project's saved layer presets, as the Presets choice of the PCB editor's appearance panel does with \
                  Save preset and Delete preset. `presets` is a list of objects with a `name`, `activeLayer` (-2 for none), \
                  `flipBoard`, `layers` (layer numbers) and `renderLayers` (names of the visibility layers, for example \
                  `tracks`). A name that a preset has already is ignored (the first wins). The presets are written in the order \
                  of their names.",
    args: &[ArgDef::new("presets", ArgKind::Json, "List of {\"name\", \"activeLayer\" (layer number, -2 for none), \"flipBoard\" (true or false), \"layers\" (layer numbers, F.Cu 0, B.Cu 2), \"renderLayers\" (visibility names such as tracks, vias, pads, zones)}, all required; unknown visibility names are dropped. [] removes all. Example: [{\"name\":\"Front\",\"activeLayer\":0,\"flipBoard\":false,\"layers\":[0],\"renderLayers\":[\"tracks\",\"pads\"]}].").required()],
    kicad_actions: &[],
    run: layer_presets_set,
};

fn layer_presets_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let refused = || CommandError::argument("presets", "is a list of objects with a name, an active layer, a flip, layers and render layers".to_string());
    let Some(Value::Array(items)) = args.opt_json("presets") else { return Err(refused()) };
    let mut presets: Vec<LayerPreset> = Vec::new();
    for (row, item) in items.iter().enumerate() {
        refuse_unknown(item, &["name", "activeLayer", "flipBoard", "layers", "renderLayers"], &format!("presets[{row}]"))?;
        let mut preset: LayerPreset = serde_json::from_value(item.clone()).map_err(|_| refused())?;
        preset.render_layers.retain(|name| render_layer_from_visibility_string(name).is_some());
        presets.push(preset);
    }
    let value = presets_to_json(presets);
    commit.edit_project(|file| {
        file.set(PATH, value);
        Ok(())
    })
}
