// Port of KiCad 10.0.8 the protobuf Serialize and Deserialize methods of pcbnew/zone.cpp, with the zone enum
// conversions of pcbnew/api/api_pcb_enums.cpp.

use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::layer::Lset;
use kelvin_engine::pcb::polyline::LineChain;
use kelvin_engine::pcb::trigo::EdaAngle;
use kelvin_engine::pcb::zone::{CornerSmoothing, HatchStyle, IslandRemovalMode, PlacementSource, TeardropType, Zone, ZoneConnection, ZoneFill, ZoneFillMode};

use super::{pack_layer_set, unpack_layer_set, BoardCtx, Nets};
use crate::enums::{layer_from_proto, layer_to_proto};
use crate::kiapi::board::types as bt;
use crate::kiapi::common::types as ct;
use crate::utils::*;

fn zone_connection_to_proto(value: ZoneConnection) -> bt::ZoneConnectionStyle {
    match value {
        ZoneConnection::Inherited => bt::ZoneConnectionStyle::ZcsInherited,
        ZoneConnection::None => bt::ZoneConnectionStyle::ZcsNone,
        ZoneConnection::Thermal => bt::ZoneConnectionStyle::ZcsThermal,
        ZoneConnection::Full => bt::ZoneConnectionStyle::ZcsFull,
        ZoneConnection::ThtThermal => bt::ZoneConnectionStyle::ZcsPthThermal,
    }
}

fn zone_connection_from_proto(value: bt::ZoneConnectionStyle) -> ZoneConnection {
    match value {
        bt::ZoneConnectionStyle::ZcsUnknown | bt::ZoneConnectionStyle::ZcsInherited => ZoneConnection::Inherited,
        bt::ZoneConnectionStyle::ZcsNone => ZoneConnection::None,
        bt::ZoneConnectionStyle::ZcsThermal => ZoneConnection::Thermal,
        bt::ZoneConnectionStyle::ZcsFull => ZoneConnection::Full,
        bt::ZoneConnectionStyle::ZcsPthThermal => ZoneConnection::ThtThermal,
    }
}

fn island_mode_to_proto(value: IslandRemovalMode) -> bt::IslandRemovalMode {
    match value {
        IslandRemovalMode::Always => bt::IslandRemovalMode::IrmAlways,
        IslandRemovalMode::Never => bt::IslandRemovalMode::IrmNever,
        IslandRemovalMode::Area => bt::IslandRemovalMode::IrmArea,
    }
}

fn island_mode_from_proto(value: bt::IslandRemovalMode) -> IslandRemovalMode {
    match value {
        bt::IslandRemovalMode::IrmNever => IslandRemovalMode::Never,
        bt::IslandRemovalMode::IrmArea => IslandRemovalMode::Area,
        _ => IslandRemovalMode::Always,
    }
}

fn corner_smoothing_to_proto(value: CornerSmoothing) -> bt::ZoneCornerSmoothingMode {
    match value {
        CornerSmoothing::None => bt::ZoneCornerSmoothingMode::ZcsmNone,
        CornerSmoothing::Chamfer => bt::ZoneCornerSmoothingMode::ZcsmChamfer,
        CornerSmoothing::Fillet => bt::ZoneCornerSmoothingMode::ZcsmFillet,
    }
}

fn corner_smoothing_from_proto(value: bt::ZoneCornerSmoothingMode) -> CornerSmoothing {
    match value {
        bt::ZoneCornerSmoothingMode::ZcsmChamfer => CornerSmoothing::Chamfer,
        bt::ZoneCornerSmoothingMode::ZcsmFillet => CornerSmoothing::Fillet,
        _ => CornerSmoothing::None,
    }
}

fn border_style_to_proto(value: HatchStyle) -> bt::ZoneBorderStyle {
    match value {
        HatchStyle::NoHatch => bt::ZoneBorderStyle::ZbsSolid,
        HatchStyle::DiagonalFull => bt::ZoneBorderStyle::ZbsDiagonalFull,
        HatchStyle::DiagonalEdge => bt::ZoneBorderStyle::ZbsDiagonalEdge,
    }
}

fn border_style_from_proto(value: bt::ZoneBorderStyle) -> HatchStyle {
    match value {
        bt::ZoneBorderStyle::ZbsSolid | bt::ZoneBorderStyle::ZbsInvisible => HatchStyle::NoHatch,
        bt::ZoneBorderStyle::ZbsDiagonalFull => HatchStyle::DiagonalFull,
        _ => HatchStyle::DiagonalEdge,
    }
}

fn placement_source_to_proto(value: PlacementSource) -> bt::PlacementRuleSourceType {
    match value {
        PlacementSource::Sheetname => bt::PlacementRuleSourceType::PrstSheetName,
        PlacementSource::ComponentClass => bt::PlacementRuleSourceType::PrstComponentClass,
        PlacementSource::GroupPlacement => bt::PlacementRuleSourceType::PrstGroup,
    }
}

fn placement_source_from_proto(value: bt::PlacementRuleSourceType) -> PlacementSource {
    match value {
        bt::PlacementRuleSourceType::PrstComponentClass => PlacementSource::ComponentClass,
        bt::PlacementRuleSourceType::PrstGroup | bt::PlacementRuleSourceType::PrstDesignBlock => PlacementSource::GroupPlacement,
        _ => PlacementSource::Sheetname,
    }
}

fn teardrop_type_to_proto(value: TeardropType) -> bt::ZoneTeardropType {
    match value {
        TeardropType::None => bt::ZoneTeardropType::ZtdtNone,
        TeardropType::Unspecified => bt::ZoneTeardropType::ZtdtUnspecified,
        TeardropType::ViaPad => bt::ZoneTeardropType::ZtdtViaPad,
        TeardropType::TrackEnd => bt::ZoneTeardropType::ZtdtTrackEnd,
    }
}

fn teardrop_type_from_proto(value: bt::ZoneTeardropType) -> TeardropType {
    match value {
        bt::ZoneTeardropType::ZtdtUnspecified => TeardropType::Unspecified,
        bt::ZoneTeardropType::ZtdtViaPad => TeardropType::ViaPad,
        bt::ZoneTeardropType::ZtdtTrackEnd => TeardropType::TrackEnd,
        _ => TeardropType::None,
    }
}

fn pack_outline(chains: &[LineChain]) -> ct::PolySet {
    pack_poly_set(&if chains.is_empty() { Vec::new() } else { vec![chains.to_vec()] })
}

fn unpack_outline(poly: &ct::PolySet) -> Result<Vec<LineChain>, OutOfRange> {
    Ok(unpack_poly_set(poly)?.into_iter().flatten().collect())
}

pub fn pack_zone(ctx: &BoardCtx, zone: &Zone, footprint: Option<Kiid>) -> bt::Zone {
    let zone_type = if zone.is_rule_area {
        bt::ZoneType::ZtRuleArea
    } else if zone.teardrop_type != TeardropType::None {
        bt::ZoneType::ZtTeardrop
    } else if zone.layers.seq().any(|layer| layer.is_copper()) {
        bt::ZoneType::ZtCopper
    } else {
        bt::ZoneType::ZtGraphical
    };
    let settings = if zone.is_rule_area {
        bt::zone::Settings::RuleAreaSettings(bt::RuleAreaSettings {
            keepout_copper: zone.do_not_allow_zone_fills,
            keepout_vias: zone.do_not_allow_vias,
            keepout_tracks: zone.do_not_allow_tracks,
            keepout_pads: zone.do_not_allow_pads,
            keepout_footprints: zone.do_not_allow_footprints,
            placement_enabled: zone.placement_enabled,
            placement_source_type: placement_source_to_proto(zone.placement_source_type) as i32,
            placement_source: zone.placement_source.clone(),
        })
    } else {
        let border_mode = if zone.hatch_border_algorithm == 1 {
            bt::ZoneHatchFillBorderMode::ZhfbmUseHatchThickness
        } else {
            bt::ZoneHatchFillBorderMode::ZhfbmUseMinZoneThickness
        };
        bt::zone::Settings::CopperSettings(bt::CopperZoneSettings {
            connection: Some(bt::ZoneConnectionSettings {
                zone_connection: zone_connection_to_proto(zone.pad_connection) as i32,
                thermal_spokes: Some(bt::ThermalSpokeSettings {
                    width: pack_distance(zone.thermal_spoke_width),
                    angle: None,
                    gap: pack_distance(zone.thermal_gap),
                }),
            }),
            clearance: pack_distance(zone.clearance),
            min_thickness: pack_distance(zone.min_thickness),
            island_mode: island_mode_to_proto(zone.island_removal_mode) as i32,
            min_island_area: zone.min_island_area as u64,
            fill_mode: match zone.fill_mode {
                ZoneFillMode::Polygons | ZoneFillMode::CopperThieving => bt::ZoneFillMode::ZfmSolid,
                ZoneFillMode::HatchPattern => bt::ZoneFillMode::ZfmHatched,
            } as i32,
            hatch_settings: Some(bt::HatchFillSettings {
                thickness: pack_distance(zone.hatch_thickness),
                gap: pack_distance(zone.hatch_gap),
                orientation: pack_angle(EdaAngle(zone.hatch_orientation)),
                hatch_smoothing_ratio: zone.hatch_smoothing_value,
                hatch_hole_min_area_ratio: zone.hatch_hole_min_area,
                border_mode: border_mode as i32,
            }),
            net: ctx.pack_net(zone.net),
            teardrop: Some(bt::ZoneTeardropSettings { r#type: teardrop_type_to_proto(zone.teardrop_type) as i32 }),
            corner_smoothing: corner_smoothing_to_proto(zone.corner_smoothing) as i32,
            corner_radius: if zone.corner_radius != 0 { pack_distance(zone.corner_radius) } else { None },
        })
    };
    let mut fill_layers = zone.layers;
    for layer in zone.fills.keys() {
        fill_layers.set(*layer);
    }
    let filled_polygons = fill_layers
        .seq()
        .map(|layer| {
            let outlines = zone.fills.get(&layer).map_or(Vec::new(), |fill| fill.outlines.iter().map(|chain| vec![chain.clone()]).collect());
            bt::ZoneFilledPolygons { layer: layer_to_proto(layer), shapes: Some(pack_poly_set(&outlines)) }
        })
        .collect();
    bt::Zone {
        id: pack_kiid(zone.uuid),
        r#type: zone_type as i32,
        layers: pack_layer_set(zone.layers),
        outline: Some(pack_outline(&zone.outline)),
        name: zone.name.clone(),
        priority: zone.priority,
        filled: zone.is_filled,
        filled_polygons,
        border: Some(bt::ZoneBorderSettings { style: border_style_to_proto(zone.hatch_style) as i32, pitch: pack_distance(zone.hatch_pitch) }),
        locked: locked_state(ctx.is_locked(zone.uuid, zone.locked)),
        layer_properties: zone
            .layer_properties
            .iter()
            .map(|(layer, offset)| bt::ZoneLayerProperties { layer: layer_to_proto(*layer), hatching_offset: offset.and_then(pack_vector2) })
            .collect(),
        parent: footprint.map_or_else(|| ctx.board_parent(), pack_kiid),
        settings: Some(settings),
    }
}

pub fn unpack_zone(msg: bt::Zone, in_footprint: bool, nets: &mut Nets) -> Result<Option<Zone>, UnpackError> {
    let mut zone = Zone { net: 0, is_rule_area: in_footprint, ..Zone::new() };
    zone.uuid = kiid_or_random(msg.id.as_ref());
    let layers = unpack_layer_set(&msg.layers);
    if layers != Lset::EMPTY && layers != zone.layers {
        zone.fills.clear();
        zone.is_filled = false;
        zone.layer_properties.retain(|layer, _| layers.contains(*layer));
        zone.layers = layers;
    }
    zone.locked = is_locked(msg.locked);
    zone.priority = msg.priority;
    if msg.r#type() == bt::ZoneType::ZtRuleArea {
        zone.is_rule_area = true;
    }
    zone.name = msg.name;
    zone.outline = unpack_outline(&msg.outline.unwrap_or_default())?;
    if zone.outline.is_empty() {
        return Ok(None);
    }
    if zone.is_rule_area {
        let rule_area = match msg.settings {
            Some(bt::zone::Settings::RuleAreaSettings(settings)) => settings,
            _ => bt::RuleAreaSettings::default(),
        };
        zone.do_not_allow_zone_fills = rule_area.keepout_copper;
        zone.do_not_allow_footprints = rule_area.keepout_footprints;
        zone.do_not_allow_pads = rule_area.keepout_pads;
        zone.do_not_allow_tracks = rule_area.keepout_tracks;
        zone.do_not_allow_vias = rule_area.keepout_vias;
        zone.placement_enabled = rule_area.placement_enabled;
        zone.placement_source_type = placement_source_from_proto(rule_area.placement_source_type());
        zone.placement_source = rule_area.placement_source;
    } else {
        let copper = match msg.settings {
            Some(bt::zone::Settings::CopperSettings(settings)) => settings,
            _ => bt::CopperZoneSettings::default(),
        };
        let connection = copper.connection.unwrap_or_default();
        let thermals = connection.thermal_spokes.unwrap_or_default();
        zone.pad_connection = zone_connection_from_proto(connection.zone_connection());
        zone.thermal_spoke_width = unpack_distance(thermals.width.as_ref(), "width")?;
        zone.thermal_gap = unpack_distance(thermals.gap.as_ref(), "gap")?;
        zone.clearance = unpack_distance(copper.clearance.as_ref(), "clearance")?;
        zone.min_thickness = unpack_distance(copper.min_thickness.as_ref(), "min_thickness")?;
        zone.island_removal_mode = island_mode_from_proto(copper.island_mode());
        zone.min_island_area = copper.min_island_area as i64;
        zone.fill_mode = match copper.fill_mode() {
            bt::ZoneFillMode::ZfmHatched => ZoneFillMode::HatchPattern,
            _ if zone.fill_mode == ZoneFillMode::CopperThieving => ZoneFillMode::CopperThieving,
            _ => ZoneFillMode::Polygons,
        };
        zone.corner_smoothing = corner_smoothing_from_proto(copper.corner_smoothing());
        zone.corner_radius = copper.corner_radius.as_ref().map(|radius| unpack_distance(Some(radius), "corner_radius")).transpose()?.unwrap_or_default();
        let hatch = copper.hatch_settings.unwrap_or_default();
        zone.hatch_thickness = unpack_distance(hatch.thickness.as_ref(), "thickness")?;
        zone.hatch_gap = unpack_distance(hatch.gap.as_ref(), "gap")?;
        zone.hatch_orientation = unpack_angle(hatch.orientation.as_ref()).degrees();
        zone.hatch_smoothing_value = hatch.hatch_smoothing_ratio;
        zone.hatch_hole_min_area = hatch.hatch_hole_min_area_ratio;
        zone.hatch_border_algorithm = if hatch.border_mode() == bt::ZoneHatchFillBorderMode::ZhfbmUseHatchThickness { 1 } else { 0 };
        zone.net = nets.unpack(copper.net.as_ref());
        zone.teardrop_type = teardrop_type_from_proto(copper.teardrop.unwrap_or_default().r#type());
        for properties in &msg.layer_properties {
            let offset = properties.hatching_offset.as_ref().map(|offset| unpack_vector2(Some(offset), "hatching_offset")).transpose()?;
            zone.layer_properties.insert(layer_from_proto(properties.layer), offset);
        }
    }
    let border = &msg.border.unwrap_or_default();
    zone.hatch_style = border_style_from_proto(border.style());
    zone.hatch_pitch = unpack_distance(border.pitch.as_ref(), "pitch")?;
    if msg.filled {
        zone.is_filled = true;
        for fill in msg.filled_polygons {
            let outlines: Vec<LineChain> = unpack_poly_set(&fill.shapes.unwrap_or_default())?.into_iter().flatten().collect();
            if !outlines.is_empty() {
                zone.fills.insert(layer_from_proto(fill.layer), ZoneFill { outlines, ..ZoneFill::default() });
            }
        }
    } else {
        zone.is_filled = false;
        zone.fills.clear();
    }
    Ok(Some(zone))
}
