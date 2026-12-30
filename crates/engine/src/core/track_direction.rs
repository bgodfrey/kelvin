use serde_json::json;

use crate::pcb::layer_direction::{TrackDirection, TrackDirections};
use crate::pcb::route_costs::{MOST_ACROSS_PERCENT, MOST_VIA_MM, RouteCosts};

use super::CommandError;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;

pub(super) const SET_TRACK_DIRECTION: CommandDef = CommandDef {
    name: "board_layers.set_track_direction",
    effects: &[],
    title: "Set track direction",
    description: "Sets the direction that tracks prefer on one copper layer. The autorouter and the suggested \
                  completion of a track pay more for travel across it. Tracks drawn by hand and differential \
                  pairs ignore it. The project file keeps the choice under kelvin.track_directions.",
    args: &[
        ArgDef::new("layer", ArgKind::Text, "A copper layer such as F.Cu.").required(),
        ArgDef::new("direction", ArgKind::Text, "horizontal, vertical, or none to clear the choice.").values(&["none", "horizontal", "vertical"]).required(),
    ],
    kicad_actions: &[],
    run: set_track_direction,
};

pub(super) const SET_ROUTE_COSTS: CommandDef = CommandDef {
    name: "board_layers.set_route_costs",
    effects: &[],
    title: "Set route costs",
    description: "Sets what the autorouter weighs against track length. An omitted value returns to its default. \
                  The project file keeps the choice under kelvin.route_costs.",
    args: &[
        ArgDef::new("via_mm", ArgKind::Number, "The millimetres of track that one via is worth, 0 to 200. By default 30, or 10 when a layer has a track direction."),
        ArgDef::new("across_percent", ArgKind::Integer, "The extra cost of travel across a layer's track direction, in percent of its length, 0 to 1000. By default 100. The suggested completion of a track always uses 100."),
    ],
    kicad_actions: &[],
    run: set_route_costs,
};

fn set_route_costs(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let via_mm = args.opt_number("via_mm");
    if via_mm.is_some_and(|mm| !(0.0..=MOST_VIA_MM).contains(&mm)) {
        return Err(CommandError::argument("via_mm", format!("give 0 to {MOST_VIA_MM} mm")));
    }
    let across_percent = args.opt_int("across_percent").map(|percent| {
        u32::try_from(percent).ok().filter(|percent| *percent <= MOST_ACROSS_PERCENT)
            .ok_or_else(|| CommandError::argument("across_percent", format!("give 0 to {MOST_ACROSS_PERCENT} percent")))
    }).transpose()?;
    commit.edit_project(|file| {
        RouteCosts { via_mm, across_percent }.write(file);
        Ok(())
    })?;
    commit.output(json!({ "via_mm": via_mm, "across_percent": across_percent }));
    Ok(())
}

fn set_track_direction(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let layer = super::pcb_route::copper_layer(commit.design().open_board()?, args.text("layer"))?;
    let direction = TrackDirection::of_name(args.text("direction"));
    commit.edit_project(|file| {
        let mut directions = TrackDirections::read(Some(file));
        directions.set(layer, direction);
        directions.write(file);
        Ok(())
    })?;
    commit.output(json!({ "layer": layer.name(), "direction": args.text("direction") }));
    Ok(())
}
