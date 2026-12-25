// Port of KiCad 10.0.8 pcbnew/widgets/appearance_controls.cpp (NET_GRID_TABLE::SetValueAsColor and the Set Net Color and Clear Net Color entries of the net context menu): the colour that the project assigns to a net, kept in "net_settings.net_colors".

use crate::settings::color4d::Color4d;

use super::super::CommandError;
use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;

pub const NET_COLOR: CommandDef = CommandDef {
    name: "net_color.set",
    effects: &[],
    title: "Set a net colour",
    description: "Assigns a colour to a net of the board for the net colour mode, as the colour column of the Nets tab of the appearance manager does, \
                  or clears the assignment when the colour is empty or transparent. The colour is a CSS colour such as rgb(230, 60, 60) or #e63c3c; it is stored as KiCad's CSS string.",
    args: &[
        ArgDef::new("net", ArgKind::Text, "The name of the net.").required(),
        ArgDef::new("color", ArgKind::Text, "The colour of the net; empty or transparent clears it.").default("\"\""),
    ],
    kicad_actions: &[],
    run: net_color_set,
};

fn net_color_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let net = args.text("net").to_owned();
    if net.is_empty() {
        return Err(CommandError::bad_argument("net", "names a net"));
    }
    let wanted = args.text("color").trim().to_owned();
    let color = Color4d::from_string(&wanted);
    let cleared = wanted.is_empty() || color == Color4d::UNSPECIFIED || color.a <= 0.0;
    commit.edit_project(|file| {
        let mut settings = file.net_settings();
        if cleared {
            settings.net_colors.remove(&net);
        } else {
            settings.net_colors.insert(net, color.to_css_string());
        }
        file.set_net_settings(&settings);
        Ok(())
    })
}
