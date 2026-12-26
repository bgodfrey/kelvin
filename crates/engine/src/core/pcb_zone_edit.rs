// Port of KiCad 10.0.8 pcbnew/edit_zone_helpers.cpp (Edit_Zone_Params) and pcbnew/zone_settings.cpp (ExportSetting), with the checks of pcbnew/dialogs/panel_zone_properties.cpp (AcceptOptions) and pcbnew/dialogs/dialog_copper_zones.cpp.

use serde_json::Value;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::layer::{Lset, PcbLayerId};
use crate::pcb::trigo::EdaAngle;
use crate::pcb::units::mm_to_iu;
use crate::pcb::zone::{CornerSmoothing, HatchStyle, IslandRemovalMode, PlacementSource, ThievingPattern, ZoneConnection, ZoneFillMode};

use crate::core::pcb_edit::set_given;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_item::BoardItem;
use super::pcb_property::layer_by_name;
use super::pcb_zone_derived::unique_zone_name;
use super::CommandError;

pub(super) const ZONE_OVERRIDES: &[&str] = &["inherited", "full", "thermal", "none", "solid"];

pub(super) fn zone_connection(value: &str) -> ZoneConnection {
    match value {
        "inherited" => ZoneConnection::Inherited,
        "full" | "solid" => ZoneConnection::Full,
        "thermal" => ZoneConnection::Thermal,
        "tht_thermal" => ZoneConnection::ThtThermal,
        "none" => ZoneConnection::None,
        _ => unreachable!("unvalidated zone connection {value}"),
    }
}

const ZONE_CLEARANCE_MAX_VALUE_MM: f64 = 25.0;
const ZONE_THICKNESS_MIN_VALUE_MM: f64 = 0.025;
const ZONE_BORDER_HATCH_MINDIST_MM: f64 = 0.1;
const ZONE_BORDER_HATCH_MAXDIST_MM: f64 = 2.0;

pub(super) const EDIT_ZONE: CommandDef = CommandDef {
    name: "board.edit_zone",
    effects: &[],
    title: "Edit zone properties",
    description: "Sets the properties of the selected zones in one step, as KiCad's Copper Zone Properties and Non Copper Zone \
                  Properties dialogs do: the layers, the name, the net, locked, the fill mode and its hatch values, the clearance \
                  and minimum width, the pad connection with the thermal relief values, the island removal, the corner smoothing \
                  and the outline display with its hatch pitch. For a rule area it also sets, as KiCad's Rule Area Properties dialog does, \n                  what the area keeps out (keepout_tracks, keepout_vias, keepout_pads, keepout_zone_fills, keepout_footprints) and its \n                  placement source (placement and placement_source); a changed name is made unique. An argument that is absent leaves the value of the zone as it is. \
                  The checks are those of the dialog: at least one layer, a clearance up to 25 mm, a minimum width of 0.025 mm or \
                  more, a thermal spoke width of at least the minimum width, hatch width and gap of at least the minimum width in \
                  a hatched zone, and an outline hatch pitch from 0.1 mm to 2 mm.",
    args: &[
        ArgDef::new("selection", ArgKind::Ids, "Ids of the zones to edit; ids that are not zones are ignored, and at least one zone is required.").required(),
        ArgDef::new("layers", ArgKind::Texts, "The layer names the zone is on, such as [\"F.Cu\",\"B.Cu\"], replacing the present set; enabled layers only, not empty. Omit to keep the layers."),
        ArgDef::new("name", ArgKind::Text, "The zone name; a rule area name is made unique. Omit to keep the zone value."),
        ArgDef::new("net", ArgKind::Text, "The net of a copper zone: a net name, or empty text for no net; ignored for rule areas. Omit to keep the net."),
        ArgDef::new("locked", ArgKind::Bool, "Lock or unlock the zone. Omit to keep the zone value."),
        ArgDef::new("fill_mode", ArgKind::Text, "Solid, hatched or copper thieving fill; thieving is for a copper zone of a KiCad 11 board. Omit to keep the zone value.").values(&["solid", "hatched", "thieving"]),
        ArgDef::new("thieving_pattern", ArgKind::Text, "The stamps of a copper thieving zone. Omit to keep the zone value.").values(&["dots", "squares", "hatch"]),
        ArgDef::new("thieving_size", ArgKind::Integer, "Dot diameter or square side of a thieving zone in nanometres, above 0. Omit to keep the zone value."),
        ArgDef::new("thieving_gap", ArgKind::Integer, "Gap between thieving stamps or lines in nanometres, above 0. Omit to keep the zone value."),
        ArgDef::new("thieving_line_width", ArgKind::Integer, "Line width of the hatch thieving pattern in nanometres, above 0. Omit to keep the zone value."),
        ArgDef::new("thieving_stagger", ArgKind::Bool, "Offset every other row of thieving stamps by half. Omit to keep the zone value."),
        ArgDef::new("thieving_orientation", ArgKind::Number, "Angle of the thieving pattern in degrees. Omit to keep the zone value."),
        ArgDef::new("hatch_orientation", ArgKind::Number, "Angle of the hatch lines in degrees, stored in the range above -180 up to 180. Omit to keep it."),
        ArgDef::new("hatch_width", ArgKind::Integer, "The hatch line width in nanometres, at least min_width in a hatched zone. Omit to keep the zone value."),
        ArgDef::new("hatch_gap", ArgKind::Integer, "The hatch gap in nanometres, at least min_width in a hatched zone. Omit to keep the zone value."),
        ArgDef::new("hatch_offsets", ArgKind::Json, "Hatch offsets as {\"layer name\":[x,y]} in nanometres, such as {\"F.Cu\":[100000,0]}; enabled copper layers only. Layers of the zone that are not named lose their offset. Omit to keep all offsets."),
        ArgDef::new("smoothing_level", ArgKind::Integer, "The hatch smoothing level, 0 to 3. Omit to keep the zone value."),
        ArgDef::new("smoothing_value", ArgKind::Number, "The hatch smoothing amount, 0 to 1. Omit to keep the zone value."),
        ArgDef::new("clearance", ArgKind::Integer, "The zone clearance in nanometres, 0 to 25000000. Omit to keep the zone value."),
        ArgDef::new("min_width", ArgKind::Integer, "The minimum width in nanometres, at least 25000. Omit to keep the zone value."),
        ArgDef::new("pad_connection", ArgKind::Text, "How pads connect to the zone. Omit to keep the zone value.").values(&["full", "thermal", "tht_thermal", "none", "solid"]),
        ArgDef::new("thermal_gap", ArgKind::Integer, "The thermal relief gap in nanometres. Omit to keep the zone value."),
        ArgDef::new("spoke_width", ArgKind::Integer, "The thermal spoke width in nanometres, at least min_width. Omit to keep the zone value."),
        ArgDef::new("island_removal", ArgKind::Text, "Which unconnected fill islands are removed; area uses min_island_area. Omit to keep the zone value.").values(&["always", "never", "area"]),
        ArgDef::new("min_island_area", ArgKind::Number, "The island area limit in square millimetres. Omit to keep the zone value."),
        ArgDef::new("corner_smoothing", ArgKind::Text, "Corner smoothing of the outline; none also sets the radius to 0. Omit to keep the zone value.").values(&["none", "chamfer", "fillet"]),
        ArgDef::new("corner_radius", ArgKind::Integer, "The chamfer distance or fillet radius in nanometres. Omit to keep the zone value."),
        ArgDef::new("outline_style", ArgKind::Text, "How the zone outline is drawn. Omit to keep the zone value.").values(&["none", "edge", "full"]),
        ArgDef::new("outline_hatch_pitch", ArgKind::Integer, "The outline hatch pitch in nanometres, 100000 to 2000000. Omit to keep the zone value."),
        ArgDef::new("keepout_tracks", ArgKind::Bool, "Rule area only: forbid tracks. Omit to keep the zone value."),
        ArgDef::new("keepout_vias", ArgKind::Bool, "Rule area only: forbid vias. Omit to keep the zone value."),
        ArgDef::new("keepout_pads", ArgKind::Bool, "Rule area only: forbid pads. Omit to keep the zone value."),
        ArgDef::new("keepout_zone_fills", ArgKind::Bool, "Rule area only: forbid copper pour. Omit to keep the zone value."),
        ArgDef::new("keepout_footprints", ArgKind::Bool, "Rule area only: forbid footprints. Omit to keep the zone value."),
        ArgDef::new("placement", ArgKind::Text, "Rule area only: the kind of source that places footprints in it; none turns placement off and clears the source. Giving placement also replaces the source with placement_source. Omit to keep both.")
            .values(&["none", "sheet", "component_class", "group"]),
        ArgDef::new("placement_source", ArgKind::Text, "Rule area only, used with placement: the sheet name, component class or group name. Omit with placement set to clear the source. A source without placement sheet, component_class or group is refused."),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.properties"],
    run: edit_zone,
};

fn within(argument: &str, value: i64, least: i32, most: i32, what: &str) -> Result<i32, CommandError> {
    i32::try_from(value).ok().filter(|value| (least..=most).contains(value)).ok_or_else(|| CommandError::argument(argument, what.to_string()))
}

fn edit_zone(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let ids: Vec<Kiid> = args.opt_ids("selection").unwrap_or_default().iter().copied().filter(|id| board.zones.iter().any(|zone| zone.uuid == *id)).collect();
    if ids.is_empty() {
        return Err(CommandError::bad_argument("selection", "no zone is selected"));
    }
    edit_zones(commit, args, ids)
}

pub(super) fn layers_argument(board: &Board, args: &Args) -> Result<Option<Lset>, CommandError> {
    let Some(names) = args.opt_texts("layers") else { return Ok(None) };
    let mut set = Lset::EMPTY;
    for name in names {
        let layer: PcbLayerId = layer_by_name(board, name)
            .filter(|&layer| board.enabled_layers.contains(layer))
            .ok_or_else(|| CommandError::argument("layers", format!("{name:?} is not an enabled layer of the board")))?;
        set = set.or(Lset::of(&[layer]));
    }
    if !set.any() {
        return Err(CommandError::bad_argument("layers", "No layer selected."));
    }
    Ok(Some(set))
}

pub(super) fn net_argument(board: &Board, args: &Args) -> Result<Option<i32>, CommandError> {
    match args.opt_text("net") {
        None => Ok(None),
        Some("") => Ok(Some(0)),
        Some(name) => super::pcb_net_query::named_net(board, name).map(Some).ok_or_else(|| super::pcb_net_query::missing_net(board, "net", name)),
    }
}

pub(super) fn edit_zones(commit: &mut Commit, args: &Args, ids: Vec<Kiid>) -> Result<(), CommandError> {
    let sourced = args.opt_text("placement_source").is_some_and(|source| !source.is_empty());
    if sourced && !matches!(args.opt_text("placement"), Some("sheet" | "component_class" | "group")) {
        return Err(CommandError::bad_argument("placement_source", "give placement sheet, component_class or group with placement_source"));
    }
    let board = commit.design().pcb();
    let layers = layers_argument(board, args)?;
    let offsets = match args.opt_json("hatch_offsets") {
        None => None,
        Some(Value::Object(rows)) => {
            let mut offsets = Vec::new();
            for (name, point) in rows {
                let layer = layer_by_name(board, name).filter(|&layer| board.enabled_layers.contains(layer) && Lset::all_cu().contains(layer)).ok_or_else(|| CommandError::argument("hatch_offsets", format!("{name:?} is not an enabled copper layer of the board")))?;
                let [x, y] = point.as_array().and_then(|pair| Some([pair.first()?.as_i64()?, pair.get(1)?.as_i64()?])).ok_or_else(|| CommandError::argument("hatch_offsets", format!("the offset of {name:?} is [x, y] in nanometres")))?;
                let at = V2::new(i32::try_from(x).map_err(|_| CommandError::bad_argument("hatch_offsets", "an offset is out of range"))?, i32::try_from(y).map_err(|_| CommandError::bad_argument("hatch_offsets", "an offset is out of range"))?);
                offsets.push((layer, at));
            }
            Some(offsets)
        }
        Some(_) => return Err(CommandError::bad_argument("hatch_offsets", "an object from layer name to [x, y]")),
    };
    let net = net_argument(board, args)?;
    let clearance = args.opt_int("clearance").map(|value| within("clearance", value, 0, mm_to_iu(ZONE_CLEARANCE_MAX_VALUE_MM), "The clearance is from 0 to 25 mm.")).transpose()?;
    let min_width = args.opt_int("min_width").map(|value| within("min_width", value, mm_to_iu(ZONE_THICKNESS_MIN_VALUE_MM), i32::MAX, "The minimum width is at least 0.025 mm.")).transpose()?;
    let spoke_width = args.opt_int("spoke_width").map(|value| within("spoke_width", value, 0, i32::MAX, "The thermal spoke width is not negative.")).transpose()?;
    let corner_radius = args.opt_int("corner_radius").map(|value| within("corner_radius", value, 0, i32::MAX, "The corner radius is not negative.")).transpose()?;
    let pitch = args
        .opt_int("outline_hatch_pitch")
        .map(|value| within("outline_hatch_pitch", value, mm_to_iu(ZONE_BORDER_HATCH_MINDIST_MM), mm_to_iu(ZONE_BORDER_HATCH_MAXDIST_MM), "The outline hatch pitch is from 0.1 mm to 2 mm."))
        .transpose()?;
    let hatch_width = args.opt_int("hatch_width").map(|value| within("hatch_width", value, 0, i32::MAX, "The hatch width is a length from 0.")).transpose()?;
    let hatch_gap = args.opt_int("hatch_gap").map(|value| within("hatch_gap", value, 0, i32::MAX, "The hatch gap is a length from 0.")).transpose()?;
    let thermal_gap = args.opt_int("thermal_gap").map(|value| within("thermal_gap", value, 0, i32::MAX, "The thermal gap is a length from 0.")).transpose()?;
    let smoothing_level = args.opt_int("smoothing_level").map(|value| within("smoothing_level", value, 0, 3, "The smoothing level is 0 to 3.")).transpose()?;
    let smoothing_value = args
        .opt_number("smoothing_value")
        .map(|value| {
            if (0.0..=1.0).contains(&value) {
                Ok(value)
            } else {
                Err(CommandError::bad_argument("smoothing_value", "The smoothing value is from 0 to 1."))
            }
        })
        .transpose()?;
    let positive = |argument: &'static str| args.opt_int(argument).map(|value| within(argument, value, 1, i32::MAX, "The value is above 0.")).transpose();
    let (thieving_size, thieving_gap, thieving_line_width) = (positive("thieving_size")?, positive("thieving_gap")?, positive("thieving_line_width")?);
    for id in &ids {
        let current = board.zones.iter().find(|zone| zone.uuid == *id).expect("the zone was listed above");
        let minimum = min_width.unwrap_or(current.min_thickness);
        if spoke_width.unwrap_or(current.thermal_spoke_width) < minimum {
            return Err(CommandError::bad_argument("spoke_width", "Thermal spoke width cannot be smaller than the minimum width."));
        }
        if args.opt_text("fill_mode") == Some("thieving") && (current.is_rule_area || !current.first_layer().is_copper()) {
            return Err(CommandError::bad_argument("fill_mode", "Copper thieving is for a zone on a copper layer."));
        }
        let hatched = args.opt_text("fill_mode").map_or(current.fill_mode == ZoneFillMode::HatchPattern, |mode| mode == "hatched");
        if hatched {
            for (argument, held, given) in [("hatch_width", current.hatch_thickness, hatch_width), ("hatch_gap", current.hatch_gap, hatch_gap)] {
                if given.unwrap_or(held) < minimum {
                    return Err(CommandError::bad_argument(argument, "The hatch width and gap are at least the minimum width."));
                }
            }
        }
    }
    for id in ids {
        let name = args.opt_text("name").map(|name| {
            let board = commit.design().pcb();
            let zone = board.zones.iter().find(|zone| zone.uuid == id).expect("the zone was listed above");
            if zone.is_rule_area && zone.name != name { unique_zone_name(board, name) } else { name.to_string() }
        });
        commit.modify_changed(DocId::Board, id, |slot| {
            let Item::Board(BoardItem::Zone(zone)) = slot else { return };
            if let Some(layers) = layers {
                zone.set_layer_set(layers);
            }
            if let Some(name) = &name {
                zone.name.clone_from(name);
            }
            if let Some(offsets) = &offsets {
                for held in zone.layer_properties.values_mut() {
                    *held = None;
                }
                for &(layer, at) in offsets {
                    if zone.layers.contains(layer) {
                        zone.layer_properties.insert(layer, Some(at));
                    }
                }
            }
            set_given(&mut zone.net, net.filter(|_| !zone.is_rule_area));
            set_given(&mut zone.locked, args.opt_bool("locked"));
            if let Some(mode) = args.opt_text("fill_mode") {
                zone.fill_mode = match mode {
                    "hatched" => ZoneFillMode::HatchPattern,
                    "thieving" => ZoneFillMode::CopperThieving,
                    _ => ZoneFillMode::Polygons,
                };
            }
            if let Some(pattern) = args.opt_text("thieving_pattern") {
                zone.thieving.pattern = match pattern {
                    "squares" => ThievingPattern::Squares,
                    "hatch" => ThievingPattern::Hatch,
                    _ => ThievingPattern::Dots,
                };
            }
            set_given(&mut zone.thieving.element_size, thieving_size);
            set_given(&mut zone.thieving.gap, thieving_gap);
            set_given(&mut zone.thieving.line_width, thieving_line_width);
            set_given(&mut zone.thieving.stagger, args.opt_bool("thieving_stagger"));
            if let Some(angle) = args.opt_number("thieving_orientation") {
                zone.thieving.orientation = EdaAngle(angle).normalize180().0;
            }
            if let Some(angle) = args.opt_number("hatch_orientation") {
                zone.hatch_orientation = EdaAngle(angle).normalize180().0;
            }
            set_given(&mut zone.hatch_thickness, hatch_width);
            set_given(&mut zone.hatch_gap, hatch_gap);
            set_given(&mut zone.hatch_smoothing_level, smoothing_level);
            set_given(&mut zone.hatch_smoothing_value, smoothing_value);
            set_given(&mut zone.clearance, clearance);
            set_given(&mut zone.min_thickness, min_width);
            if let Some(connection) = args.opt_text("pad_connection") {
                zone.pad_connection = zone_connection(connection);
            }
            set_given(&mut zone.thermal_gap, thermal_gap);
            set_given(&mut zone.thermal_spoke_width, spoke_width);
            if zone.fill_mode == ZoneFillMode::CopperThieving {
                zone.make_thieving();
            }
            if let Some(mode) = args.opt_text("island_removal") {
                zone.island_removal_mode = match mode {
                    "never" => IslandRemovalMode::Never,
                    "area" => IslandRemovalMode::Area,
                    _ => IslandRemovalMode::Always,
                };
            }
            if let Some(area) = args.opt_number("min_island_area") {
                zone.min_island_area = (area * 1e12) as i64;
            }
            if let Some(smoothing) = args.opt_text("corner_smoothing") {
                zone.corner_smoothing = match smoothing {
                    "chamfer" => CornerSmoothing::Chamfer,
                    "fillet" => CornerSmoothing::Fillet,
                    _ => CornerSmoothing::None,
                };
            }
            set_given(&mut zone.corner_radius, corner_radius);
            if zone.is_rule_area {
                for (argument, held) in [
                    ("keepout_tracks", &mut zone.do_not_allow_tracks),
                    ("keepout_vias", &mut zone.do_not_allow_vias),
                    ("keepout_pads", &mut zone.do_not_allow_pads),
                    ("keepout_zone_fills", &mut zone.do_not_allow_zone_fills),
                    ("keepout_footprints", &mut zone.do_not_allow_footprints),
                ] {
                    if let Some(value) = args.opt_bool(argument) {
                        *held = value;
                    }
                }
                if let Some(placement) = args.opt_text("placement") {
                    zone.placement_enabled = placement != "none";
                    zone.placement_source = if zone.placement_enabled { args.opt_text("placement_source").unwrap_or_default().to_string() } else { String::new() };
                    match placement {
                        "sheet" => zone.placement_source_type = PlacementSource::Sheetname,
                        "component_class" => zone.placement_source_type = PlacementSource::ComponentClass,
                        "group" => zone.placement_source_type = PlacementSource::GroupPlacement,
                        _ => {}
                    }
                }
            }
            if zone.corner_smoothing == CornerSmoothing::None {
                zone.corner_radius = 0;
            }
            if let Some(style) = args.opt_text("outline_style") {
                zone.hatch_style = match style {
                    "edge" => HatchStyle::DiagonalEdge,
                    "full" => HatchStyle::DiagonalFull,
                    _ => HatchStyle::NoHatch,
                };
            }
            set_given(&mut zone.hatch_pitch, pitch);
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::pcb_tests::{FOOTPRINT, PAD, board, call, footprint};

    #[test]
    fn the_solid_choice_on_a_zone_footprint_and_pad_saves_as_full_copper() {
        use crate::core::DocId;
        let pad = format!(r#"(pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net "N2") (uuid "{PAD}"))"#);
        let mut engine = board("solid-zone", &footprint(&pad));
        engine.apply_batch(&[call("board.add_zone", json!({
            "net": "N2", "layer": "F.Cu",
            "points": [[0, 0], [20000000, 0], [20000000, 20000000], [0, 20000000]]
        }))]).unwrap();
        let zone = engine.design().pcb().zones[0].uuid.to_string();
        let set = |choice| [
            call("board.set_pad_properties", json!({"selection": [PAD], "zone_connection": choice})),
            call("board.set_footprint_properties", json!({"selection": [FOOTPRINT], "zone_connection": choice})),
            call("board.edit_zone", json!({"selection": [zone], "pad_connection": choice})),
        ];
        let before = engine.design().render(DocId::Board);
        engine.apply_batch(&set("solid")).unwrap();
        let edited = engine.design().render(DocId::Board);
        assert_eq!(edited.matches("(zone_connect 2)").count(), 2, "{edited}");
        assert!(edited.contains("(connect_pads yes"), "{edited}");
        engine.undo().unwrap();
        assert_eq!(engine.design().render(DocId::Board), before);
        assert!(engine.apply_batch(&set("solidish")).is_err());
        assert_eq!(engine.design().render(DocId::Board), before);
        engine.apply_batch(&set("full")).unwrap();
        assert_eq!(engine.design().render(DocId::Board), edited);
    }

    #[test]
    fn a_placement_source_that_would_be_dropped_is_refused() {
        let zone = "(zone (layers \"F.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000001\") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25) \
                    (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed)) \
                    (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 0 0) (xy 10 0) (xy 10 10) (xy 0 10))))";
        let mut engine = board("zone-source", zone);
        let id = engine.design().pcb().zones[0].uuid.to_string();
        for args in [json!({ "selection": [id], "placement_source": "/A/" }), json!({ "selection": [id], "placement": "none", "placement_source": "/A/" })] {
            let error = engine.apply_batch(&[call("board.edit_zone", args)]).unwrap_err().error.to_string();
            assert!(error.contains("'placement_source'"), "{error}");
        }
        engine.apply_batch(&[call("board.edit_zone", json!({ "selection": [id], "placement": "sheet", "placement_source": "/A/" }))]).unwrap();
        assert_eq!(engine.design().pcb().zones[0].placement_source, "/A/");
    }
}
