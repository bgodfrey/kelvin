// Port of KiCad 10.0.8 pcbnew/pcb_painter.cpp (PCB_RENDER_SETTINGS::UpdateColors: the colour of a net, else the pcb colour of its net class) and pcbnew/ratsnest/ratsnest_view_item.cpp (the same choice for the ratsnest lines) as a query: the colour that each net takes when the net colour mode is on.

use crate::core::ReadScope;
use serde_json::{Value as Json, json};

use crate::pcb::net_settings::NetSettings;
use crate::settings::color4d::Color4d;

use super::args::Args;
use super::queries::QueryDef;
use super::{CommandError, Engine};

pub(super) const NET_COLORS: QueryDef = QueryDef {
    name: "board.net_colors",
    effects: &[],
    scope: ReadScope::Board,
    title: "Net colours",
    description: "Lists the nets that have a colour when the net colour mode is on (code 0 is the net of the items without a net: it takes the colour of the default net class): the colour that the project assigns to the net, \
                  else the pcb colour of its net class (red, green, blue and alpha from 0 to 1, and which of the two it is).",
    args: &[],
    run: net_colors,
};

fn net_colors(engine: &Engine, _args: &Args) -> Result<Json, CommandError> {
    let design = engine.design();
    design.open_connectivity()?;
    let board = design.pcb();
    let project = engine.project.as_ref().map(|project| &project.file);
    let net_settings = NetSettings::load(project, &board.legacy);
    let assigned = project.map(|file| file.net_settings().net_colors).unwrap_or_default();
    let mut rows = Vec::new();
    for code in 0..board.net_count() as i32 {
        let name = board.net_name(code);
        let by_net = assigned.get(name).map(|text| Color4d::from_string(text)).filter(|color| *color != Color4d::UNSPECIFIED);
        let (color, source) = match by_net {
            Some(color) => (color, "net"),
            None => {
                let class_color = net_settings.effective_net_class(&name).pcb_color;
                if class_color == Color4d::UNSPECIFIED {
                    continue;
                }
                (class_color, "netclass")
            }
        };
        rows.push(json!({ "code": code, "name": name, "color": [color.r, color.g, color.b, color.a], "source": source }));
    }
    Ok(json!({ "nets": rows }))
}
