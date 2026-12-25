// Port of KiCad 10.0.8 pcbnew/widgets/pcb_net_inspector_panel.cpp (netFilterMatches, calculateNets) as a query: one row for each net with the counts and lengths of its pads, vias and tracks.

use crate::core::ReadScope;
use std::collections::BTreeMap;

use serde_json::{Value as Json, json};

use crate::pcb::item::{PCB_ARC_T, PCB_PAD_T, PCB_TRACE_T, PCB_VIA_T};
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::length_delay::length_delay_calculation::{LengthDelayCalculation, LengthDelayDomainOpt, LengthDelayLayerOpt, PathOptimisations};
use crate::pcb::length_delay::length_delay_calculation_item::ItemType;
use crate::pcb::length_delay::tuning_profiles::read_tuning_profiles;
use crate::pcb::net_settings::NetSettings;
use crate::project::project_file::NetClass as ProjectNetClass;
use crate::router::pns_kicad_iface::{length_board, length_calculation_item, tuning_board_items};

use super::args::{ArgDef, ArgKind, Args};
use super::queries::QueryDef;
use super::{CommandError, Engine};

pub(super) const NET_INSPECTOR: QueryDef = QueryDef {
    name: "board.net_inspector",
    effects: &[],
    scope: ReadScope::Board,
    title: "Net inspector",
    description: "Lists the nets of the board as the net inspector shows them: for each net its code, name and net class, \
                  the number of pads and vias, the length of its vias, tracks and pad-to-die lengths, the total, and the \
                  length on each copper layer (nanometres); with delay the same in picoseconds. filter keeps the nets \
                  whose name or net class contains the text, ignoring case; zero_pad_nets keeps the nets without a \
                  pad; unconnected_nets keeps the nets that start with UNCONNECTED-(.",
    args: &[
        ArgDef::new("filter", ArgKind::Text, "Only nets whose name or net class contains this text, case ignored. Omit, or give empty text, for every net."),
        ArgDef::new("delay", ArgKind::Bool, "Add the delays of each net in picoseconds. Omit for false."),
        ArgDef::new("zero_pad_nets", ArgKind::Bool, "Also list nets that have no pad. Omit for false (they are left out)."),
        ArgDef::new("unconnected_nets", ArgKind::Bool, "Also list the automatically named UNCONNECTED-( nets. Omit for false (they are left out)."),
    ],
    run: net_inspector,
};

fn net_inspector(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let design = engine.design();
    let data = design.open_connectivity()?;
    let board = design.pcb();
    let project = engine.project.as_ref().map(|project| &project.file);
    let settings = BoardDesignSettings::load(project, board);
    let net_settings = NetSettings::load(project, &board.legacy);
    let mut calculation = LengthDelayCalculation::new(length_board(board, &settings));
    if let Some(project) = project {
        calculation.synchronize_tuning_profile_properties(&read_tuning_profiles(project));
    }
    let tuning = tuning_board_items(board, Some(data), settings.max_error);
    let delay = args.opt_bool("delay").unwrap_or(false);
    let zero_pad_nets = args.opt_bool("zero_pad_nets").unwrap_or(false);
    let unconnected_nets = args.opt_bool("unconnected_nets").unwrap_or(false);
    let filter = args.opt_text("filter").unwrap_or_default().to_uppercase();
    let optimisations = PathOptimisations { optimise_vias: true, merge_tracks: true, optimise_traces_in_pads: true, infer_via_in_pad: false };
    let domain = if delay { LengthDelayDomainOpt::WithDelayDetail } else { LengthDelayDomainOpt::NoDelayDetail };
    let types = [PCB_PAD_T, PCB_TRACE_T, PCB_ARC_T, PCB_VIA_T];
    let mut rows: BTreeMap<i32, Json> = BTreeMap::new();
    for code in 1..board.net_count() as i32 {
        let name = board.net_name(code);
        let effective = net_settings.effective_net_class(&name);
        let class_name = effective.name();
        let shown = if filter.is_empty() { true } else { name.to_uppercase().contains(&filter) || class_name.to_uppercase().contains(&filter) };
        if !shown || (!unconnected_nets && name.starts_with("UNCONNECTED-(")) {
            continue;
        }
        let net_class = ProjectNetClass {
            name: class_name.clone(),
            tuning_profile: effective.has_tuning_profile().then(|| effective.tuning_profile.clone()),
            ..ProjectNetClass::default()
        };
        let mut items: Vec<_> = data
            .net_items(code, &types)
            .into_iter()
            .map(|item| length_calculation_item(board, &tuning, data, item, Some(&net_class)))
            .filter(|item| item.type_() != ItemType::Unknown)
            .collect();
        let details = calculation.calculate_length_details(&mut items, optimisations, None, None, LengthDelayLayerOpt::WithLayerDetail, domain);
        if details.num_pads == 0 && !zero_pad_nets {
            continue;
        }
        let layers = |lengths: &Option<BTreeMap<crate::pcb::layer::PcbLayerId, i64>>| {
            lengths.iter().flatten().map(|(&layer, &value)| (board.layer_name(layer), json!(value))).collect::<serde_json::Map<String, Json>>()
        };
        let mut row = json!({
            "code": code,
            "name": name,
            "netclass": class_name,
            "pads": details.num_pads,
            "vias": details.num_vias,
            "via_length": details.via_length,
            "track_length": details.track_length,
            "die_length": details.pad_to_die_length,
            "total_length": details.total_length(),
            "layers": layers(&details.layer_lengths),
        });
        if delay {
            row["via_delay"] = json!(details.via_delay);
            row["track_delay"] = json!(details.track_delay);
            row["die_delay"] = json!(details.pad_to_die_delay);
            row["total_delay"] = json!(details.total_delay());
            row["layer_delays"] = json!(layers(&details.layer_delays));
        }
        rows.insert(code, row);
    }
    Ok(json!({ "nets": rows.into_values().collect::<Vec<_>>(), "copper_layers": board.copper_layer_count }))
}
